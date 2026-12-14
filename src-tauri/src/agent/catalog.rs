//! What each agent offers — models, efforts, `/` commands, `$` skills — read from the CLI with a
//! short-lived process that never sends a prompt. Cached in memory and in catalog.json.
use super::jsonl::Child;
use super::launch::{resolve, LaunchSpec};
use super::CommandInfo;
use crate::config::AgentKind;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CatalogStatus {
    Ready,
    Loading,
    NotFound,
    SignedOut,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub is_default: bool,
    pub images: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Catalog {
    pub agent: AgentKind,
    pub status: CatalogStatus,
    pub models: Vec<ModelInfo>,
    pub commands: Vec<CommandInfo>,
    pub skills: Vec<SkillInfo>,
    /// Unix seconds.
    pub fetched_at: u64,
    /// The folder the probe ran in (project commands and skills depend on it).
    #[serde(default)]
    pub cwd: String,
    /// The account's plan as the CLI names it (agy: `tier.name` of `session/new`); None when not known.
    #[serde(default)]
    pub plan: Option<String>,
}

impl Catalog {
    pub fn empty(agent: AgentKind, status: CatalogStatus) -> Self {
        Catalog { agent, status, models: vec![], commands: vec![], skills: vec![], fetched_at: 0, cwd: String::new(), plan: None }
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The account behind a Codex login: only these fields are read (no email, no ids).
#[derive(Clone, Debug, PartialEq)]
pub struct AccountInfo {
    pub signed_in: bool,
    /// `chatgpt`, `apiKey`, ...
    pub kind: Option<String>,
    pub plan_type: Option<String>,
}

/// What a Codex probe learns besides the catalog: the account and the raw `account/rateLimits/read`
/// result. `account: None` means it could not be read; a signed-out account is `signed_in: false`.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CodexExtras {
    pub account: Option<AccountInfo>,
    pub rate_limits: Option<Value>,
}

/// Who hears about the extras of a finished Codex probe.
pub type ExtrasSink = Arc<dyn Fn(CodexExtras) + Send + Sync>;

pub(crate) struct Probe {
    pub(crate) child: Child,
    pub(crate) rx: UnboundedReceiver<Value>,
    /// Messages seen while waiting for a reply (notifications).
    pub(crate) seen: Vec<Value>,
    /// Set by a Codex probe once it has read them.
    pub(crate) extras: Option<CodexExtras>,
}

/// `initialize` + `initialized` of a Codex app-server.
pub(crate) async fn codex_handshake(p: &mut Probe) -> Option<()> {
    p.rpc(1, "initialize", json!({ "clientInfo": { "name": "edgemate", "version": env!("CARGO_PKG_VERSION") }, "capabilities": null }), false).await?;
    p.send(json!({ "method": "initialized" })).await
}

/// The account behind an `account/read` result: only its kind and plan are kept.
pub(crate) fn account_from(result: &Value) -> AccountInfo {
    let account = result.get("account").filter(|a| a.is_object());
    AccountInfo {
        signed_in: account.is_some(),
        kind: account.and_then(|a| a.get("type")).and_then(Value::as_str).map(String::from),
        plan_type: account.and_then(|a| a.get("planType")).and_then(Value::as_str).map(String::from),
    }
}

/// The account and, if signed in, the rate limits (ids 2 and 3). A refused limits read is just
/// absent. The flag is the server's `requiresOpenaiAuth`. None only when the process stops answering.
pub(crate) async fn codex_extras(p: &mut Probe) -> Option<(CodexExtras, bool)> {
    let acct = p.rpc(2, "account/read", json!({}), false).await?;
    let info = account_from(&acct);
    let rate_limits = if info.signed_in {
        let r = p.call(3, "account/rateLimits/read", json!({ "excludeResetCreditDetails": true }), false).await?;
        r.get("result").cloned()
    } else {
        None
    };
    let requires_auth = acct.get("requiresOpenaiAuth").and_then(Value::as_bool) == Some(true);
    Some((CodexExtras { account: Some(info), rate_limits }, requires_auth))
}

impl Probe {
    async fn send(&self, v: Value) -> Option<()> {
        self.child.send(&v).await.ok()
    }

    /// Wait for the message `pick` accepts; others are kept in `seen`.
    async fn wait(&mut self, pick: impl Fn(&Value) -> bool) -> Option<Value> {
        loop {
            let v = self.rx.recv().await?;
            if pick(&v) {
                return Some(v);
            }
            self.seen.push(v);
        }
    }

    /// The whole response (result or error) to a request.
    async fn call(&mut self, id: u64, method: &str, params: Value, jsonrpc: bool) -> Option<Value> {
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if jsonrpc {
            msg["jsonrpc"] = json!("2.0");
        }
        self.send(msg).await?;
        self.wait(|v| v.get("method").is_none() && v.get("id").and_then(Value::as_u64) == Some(id)).await
    }

    async fn rpc(&mut self, id: u64, method: &str, params: Value, jsonrpc: bool) -> Option<Value> {
        self.call(id, method, params, jsonrpc).await?.get("result").cloned()
    }
}

fn strings(v: Option<&Value>, field: Option<&str>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| field.map_or(Some(x), |f| x.get(f)).and_then(Value::as_str).map(String::from)).collect())
        .unwrap_or_default()
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

async fn codex(p: &mut Probe, cwd: &Path) -> Option<Catalog> {
    codex_handshake(p).await?;
    let (extras, requires_auth) = codex_extras(p).await?;
    let signed_in = extras.account.as_ref().is_some_and(|a| a.signed_in);
    // The account is reported even when the rest fails.
    p.extras = Some(extras);
    // No account on a server that wants one: signed out (a custom provider needs none).
    if !signed_in && requires_auth {
        return Some(Catalog::empty(AgentKind::Codex, CatalogStatus::SignedOut));
    }
    let models = p.rpc(4, "model/list", json!({}), false).await?;
    let skills = p.rpc(5, "skills/list", json!({ "cwds": [cwd.display().to_string()] }), false).await?;
    let models = models.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
    let models = models
        .iter()
        .filter(|m| m.get("hidden").and_then(Value::as_bool) != Some(true))
        .map(|m| ModelInfo {
            id: s(m, "id"),
            name: s(m, "displayName"),
            efforts: strings(m.get("supportedReasoningEfforts"), Some("reasoningEffort")),
            default_effort: m.get("defaultReasoningEffort").and_then(Value::as_str).map(String::from),
            is_default: m.get("isDefault").and_then(Value::as_bool).unwrap_or(false),
            images: strings(m.get("inputModalities"), None).iter().any(|x| x == "image"),
        })
        .collect();
    let mut seen = HashSet::new();
    let skills = skills
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|e| e.get("skills").and_then(Value::as_array).cloned().unwrap_or_default())
        .filter(|k| k.get("enabled").and_then(Value::as_bool) != Some(false))
        .map(|k| SkillInfo { name: s(&k, "name"), description: s(&k, "description"), path: s(&k, "path") })
        .filter(|k| seen.insert(k.name.clone()))
        .collect();
    Some(Catalog { agent: AgentKind::Codex, status: CatalogStatus::Ready, models, commands: vec![], skills, fetched_at: now_secs(), cwd: String::new(), plan: None })
}

async fn claude(p: &mut Probe) -> Option<Catalog> {
    p.send(json!({ "type": "control_request", "request_id": "init", "request": { "subtype": "initialize" } })).await?;
    let r = p.wait(|v| v.get("type").and_then(Value::as_str) == Some("control_response") && v.pointer("/response/request_id").and_then(Value::as_str) == Some("init")).await?;
    if r.pointer("/response/subtype").and_then(Value::as_str) != Some("success") {
        return Some(Catalog::empty(AgentKind::Claude, CatalogStatus::Failed));
    }
    let r = r.pointer("/response/response").cloned().unwrap_or(Value::Null);
    if r.get("account").is_some_and(Value::is_null) {
        return Some(Catalog::empty(AgentKind::Claude, CatalogStatus::SignedOut));
    }
    let models = r
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|m| m.get("overflow").and_then(Value::as_bool) != Some(true))
        .map(|m| ModelInfo {
            id: s(m, "value"),
            name: s(m, "displayName"),
            efforts: strings(m.get("supportedEffortLevels"), None),
            default_effort: None,
            is_default: m.get("value").and_then(Value::as_str) == Some("default"),
            images: true,
        })
        .collect();
    let commands = r
        .get("commands")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| CommandInfo { name: s(c, "name"), description: s(c, "description") })
        .collect();
    Some(Catalog { agent: AgentKind::Claude, status: CatalogStatus::Ready, models, commands, skills: vec![], fetched_at: now_secs(), cwd: String::new(), plan: None })
}

fn acp_commands(v: &Value) -> Option<Vec<CommandInfo>> {
    let u = v.pointer("/params/update")?;
    if u.get("sessionUpdate").and_then(Value::as_str) != Some("available_commands_update") {
        return None;
    }
    Some(u.get("availableCommands").and_then(Value::as_array).into_iter().flatten().map(|c| CommandInfo { name: s(c, "name"), description: s(c, "description") }).collect())
}

async fn agy(p: &mut Probe, cwd: &Path) -> Option<Catalog> {
    let init = p.rpc(1, "initialize", json!({ "protocolVersion": 1, "clientCapabilities": {} }), true).await?;
    let images = init.pointer("/agentCapabilities/promptCapabilities/image").and_then(Value::as_bool).unwrap_or(false);
    let resp = p.call(2, "session/new", json!({ "cwd": cwd.display().to_string(), "mcpServers": [] }), true).await?;
    if let Some(e) = resp.get("error") {
        // ACP AUTH_REQUIRED: the agent is not signed in.
        let status = if e.get("code").and_then(Value::as_i64) == Some(-32000) { CatalogStatus::SignedOut } else { CatalogStatus::Failed };
        return Some(Catalog::empty(AgentKind::Agy, status));
    }
    let sess = resp.get("result").cloned()?;
    let opts = sess.get("configOptions").and_then(Value::as_array).cloned().unwrap_or_default();
    let opt = |id: &str| opts.iter().find(|o| o.get("id").and_then(Value::as_str) == Some(id)).cloned();
    let (model_opt, level_opt) = (opt("model"), opt("thought_level"));
    let efforts = strings(level_opt.as_ref().and_then(|o| o.get("options")), Some("value"));
    let default_effort = level_opt.as_ref().and_then(|o| o.get("currentValue")).and_then(Value::as_str).map(String::from);
    let current = model_opt.as_ref().and_then(|o| o.get("currentValue")).and_then(Value::as_str).map(String::from);
    let models = model_opt
        .as_ref()
        .and_then(|o| o.get("options"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|m| ModelInfo {
            id: s(m, "value"),
            name: s(m, "name"),
            efforts: efforts.clone(),
            default_effort: default_effort.clone(),
            is_default: Some(s(m, "value")) == current,
            images,
        })
        .collect();
    // The command list arrives as a notification right after session/new.
    let mut commands = p.seen.iter().find_map(acp_commands);
    if commands.is_none() {
        let waited = tokio::time::timeout(Duration::from_secs(3), p.wait(|v| acp_commands(v).is_some())).await;
        commands = waited.ok().flatten().and_then(|v| acp_commands(&v));
    }
    // Only the tier's display name is read (the rest of `_meta` may name the account).
    let plan = sess.pointer("/_meta/antigravity/tier/name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).map(String::from);
    Some(Catalog { agent: AgentKind::Agy, status: CatalogStatus::Ready, models, commands: commands.unwrap_or_default(), skills: vec![], fetched_at: now_secs(), cwd: String::new(), plan })
}

/// Probe the CLI of `spec.kind` in `cwd`; never longer than `timeout`, the process is gone after.
pub async fn fetch(spec: &LaunchSpec, cwd: &Path, timeout: Duration) -> Catalog {
    fetch_tracked(spec, cwd, timeout, None).await.0
}

/// As `fetch`, recording the probe's pid in `live` while it runs (so Quit can end it).
async fn fetch_tracked(spec: &LaunchSpec, cwd: &Path, timeout: Duration, live: Option<&Mutex<HashSet<u32>>>) -> (Catalog, Option<CodexExtras>) {
    let kind = spec.kind;
    let here = |s| Catalog { cwd: cwd.display().to_string(), fetched_at: now_secs(), ..Catalog::empty(kind, s) };
    let Ok((program, args)) = resolve(spec) else { return (here(CatalogStatus::NotFound), None) };
    let Ok((child, rx)) = Child::spawn(&program, &args, &spec.envs, cwd).await else { return (here(CatalogStatus::Failed), None) };
    let pid = child.pid();
    if let (Some(l), Some(pid)) = (live, pid) {
        l.lock().unwrap().insert(pid);
    }
    let mut p = Probe { child, rx, seen: vec![], extras: None };
    let work = async {
        match kind {
            AgentKind::Codex => codex(&mut p, cwd).await,
            AgentKind::Claude => claude(&mut p).await,
            AgentKind::Agy => agy(&mut p, cwd).await,
        }
    };
    let out = tokio::time::timeout(timeout, work).await.ok().flatten();
    p.child.kill_and_wait().await;
    if let (Some(l), Some(pid)) = (live, pid) {
        l.lock().unwrap().remove(&pid);
    }
    let mut c = out.unwrap_or_else(|| Catalog::empty(kind, CatalogStatus::Failed));
    c.cwd = cwd.display().to_string();
    // Every outcome is stamped, so a later "signed out" or "not found" replaces an older list.
    c.fetched_at = now_secs();
    (c, p.extras.take())
}

/// What a Codex process says about the account and its limits, nothing else (no catalog): used when
/// no catalog probe covers it. Never longer than `timeout`; the process is gone after. None when the
/// CLI is missing, does not answer or fails.
pub(crate) async fn read_codex_extras(spec: &LaunchSpec, cwd: &Path, timeout: Duration, live: &Mutex<HashSet<u32>>) -> Option<CodexExtras> {
    let (program, args) = resolve(spec).ok()?;
    let (child, rx) = Child::spawn(&program, &args, &spec.envs, cwd).await.ok()?;
    let pid = child.pid();
    if let Some(pid) = pid {
        live.lock().unwrap().insert(pid);
    }
    let mut p = Probe { child, rx, seen: vec![], extras: None };
    let out = tokio::time::timeout(timeout, async {
        codex_handshake(&mut p).await?;
        codex_extras(&mut p).await.map(|(x, _)| x)
    })
    .await
    .ok()
    .flatten();
    p.child.kill_and_wait().await;
    if let Some(pid) = pid {
        live.lock().unwrap().remove(&pid);
    }
    out
}

const FILE: &str = "catalog.json";
/// A cached catalog older than this is refreshed in the background.
pub const STALE_SECS: u64 = 600;
/// A probe that failed (missing CLI, signed out, error) is not tried again sooner than this.
pub const RETRY_SECS: u64 = 60;

struct PendingProbe {
    spec: LaunchSpec,
    cwd: PathBuf,
    timeout: Duration,
    done: Box<dyn FnOnce(Catalog) + Send>,
}

/// Catalogs in memory and on disk; tells the caller when a refresh is due and owns the probes
/// it starts, so Quit can stop them.
const MAX_FOLDERS: usize = 64;

pub struct CatalogStore {
    dir: PathBuf,
    /// By agent and folder: project commands and skills differ between folders.
    map: Mutex<HashMap<(AgentKind, String), Catalog>>,
    inflight: Mutex<HashSet<AgentKind>>,
    /// The running probe of each agent (so a sign-out can stop it).
    aborts: Mutex<HashMap<AgentKind, tokio::task::AbortHandle>>,
    /// Last probe started per agent: when, and in which folder (the folder results must match).
    tries: Mutex<HashMap<AgentKind, (u64, String)>>,
    closing: std::sync::atomic::AtomicBool,
    tasks: Mutex<Vec<tauri::async_runtime::JoinHandle<()>>>,
    /// Pids of running probes.
    live: Arc<Mutex<HashSet<u32>>>,
    /// Probes asked for while one of the same agent ran or no slot was free: by agent and folder
    /// (the latest ask for a folder wins), run when the agent and a slot are free.
    pending: Mutex<HashMap<(AgentKind, String), PendingProbe>>,
    disk: Mutex<()>,
    now: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// A process slot for each probe (shared with the chats); none free: the probe waits.
    gate: Mutex<Option<Gate>>,
    /// Hears the account and limits a Codex probe read along with the catalog.
    extras: Option<ExtrasSink>,
    /// Agents being signed out: no probe of theirs starts and none reports.
    sealed: Mutex<HashSet<AgentKind>>,
    /// Bumped on every seal, unseal and forget: a probe started under an older number reports nothing.
    epochs: Mutex<HashMap<AgentKind, u64>>,
}

/// Gives a probe its process slot (dropped when the probe ends), or None when none is free.
pub type Gate = Arc<dyn Fn() -> Option<Box<dyn std::any::Any + Send>> + Send + Sync>;

impl CatalogStore {
    pub fn new(dir: PathBuf, now: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        let map: HashMap<(AgentKind, String), Catalog> = std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Catalog>>(&b).ok())
            .map(|v| v.into_iter().map(|c| ((c.agent, c.cwd.clone()), c)).collect())
            .unwrap_or_default();
        CatalogStore {
            dir,
            map: Mutex::new(map),
            inflight: Mutex::new(HashSet::new()),
            aborts: Mutex::new(HashMap::new()),
            tries: Mutex::new(HashMap::new()),
            closing: Default::default(),
            tasks: Mutex::new(vec![]),
            live: Default::default(),
            pending: Mutex::new(HashMap::new()),
            disk: Mutex::new(()),
            now: Arc::new(now),
            gate: Mutex::new(None),
            extras: None,
            sealed: Mutex::default(),
            epochs: Mutex::default(),
        }
    }

    /// Where the account and rate limits of a Codex probe go (a Codex catalog probe always reads all three).
    pub fn with_extras(mut self, f: ExtrasSink) -> Self {
        self.extras = Some(f);
        self
    }

    /// Hand what a Codex probe read to the sink (not after Quit, and not when the agent was signed
    /// out or sealed since the probe started under `epoch`).
    pub fn report_extras(&self, epoch: u64, x: CodexExtras) {
        if let (Some(f), false) = (&self.extras, self.closing()) {
            if self.current(AgentKind::Codex, epoch) {
                f(x);
            }
        }
    }

    /// The agent is being signed out: nothing of it starts or reports until `unseal`, and what is
    /// running now no longer counts.
    pub fn seal(&self, agent: AgentKind) {
        self.sealed.lock().unwrap().insert(agent);
        self.bump(agent);
    }

    pub fn unseal(&self, agent: AgentKind) {
        self.sealed.lock().unwrap().remove(&agent);
        self.bump(agent);
    }

    pub fn is_sealed(&self, agent: AgentKind) -> bool {
        self.sealed.lock().unwrap().contains(&agent)
    }

    fn bump(&self, agent: AgentKind) {
        *self.epochs.lock().unwrap().entry(agent).or_default() += 1;
    }

    /// The number a probe of `agent` takes when it starts.
    pub fn epoch(&self, agent: AgentKind) -> u64 {
        self.epochs.lock().unwrap().get(&agent).copied().unwrap_or(0)
    }

    /// A probe that started under `epoch` may still deliver: no sign-out since, none going on.
    pub fn current(&self, agent: AgentKind, epoch: u64) -> bool {
        !self.is_sealed(agent) && self.epoch(agent) == epoch
    }

    /// A probe of `agent` is running or waiting (a Codex one carries the account and limits too).
    pub fn probing(&self, agent: AgentKind) -> bool {
        self.inflight.lock().unwrap().contains(&agent) || self.pending.lock().unwrap().keys().any(|(a, _)| *a == agent)
    }

    fn closing(&self) -> bool {
        self.closing.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The cached catalog (Loading if none) and whether a probe in `cwd` is due: when stale, for
    /// another folder, or after a failure once RETRY_SECS have passed since the last try.
    pub fn get(&self, agent: AgentKind, cwd: &str) -> (Catalog, bool) {
        let now = (self.now)();
        let recently = self.tries.lock().unwrap().get(&agent).is_some_and(|(t, d)| d == cwd && now.saturating_sub(*t) < RETRY_SECS);
        let entry = self.map.lock().unwrap().get(&(agent, cwd.to_string())).cloned();
        let (c, due) = match entry {
            Some(c) if c.cwd == cwd && c.status == CatalogStatus::Ready => {
                let stale = now.saturating_sub(c.fetched_at) >= STALE_SECS;
                (c, stale && !recently)
            }
            Some(c) => (c, !recently),
            None => (Catalog::empty(agent, CatalogStatus::Loading), !recently),
        };
        (c, due && !self.closing())
    }

    /// The plan named by the newest ready catalog of `agent` (any folder).
    pub fn plan_of(&self, agent: AgentKind) -> Option<String> {
        let m = self.map.lock().unwrap();
        m.values().filter(|c| c.agent == agent && c.status == CatalogStatus::Ready).max_by_key(|c| c.fetched_at).and_then(|c| c.plan.clone())
    }

    /// Record that a probe of `agent` in `cwd` started (results for other folders are dropped).
    pub fn note_attempt(&self, agent: AgentKind, cwd: &str) {
        self.tries.lock().unwrap().insert(agent, ((self.now)(), cwd.to_string()));
    }

    pub fn put(&self, c: Catalog) {
        let _disk = self.disk.lock().unwrap();
        let all: Vec<Catalog> = {
            let mut m = self.map.lock().unwrap();
            // A probe that failed (CLI busy, slow start) does not erase what we knew.
            let key = (c.agent, c.cwd.clone());
            if c.status == CatalogStatus::Failed && m.get(&key).is_some_and(|o| o.status == CatalogStatus::Ready) {
                return;
            }
            m.insert(key, c);
            // A bounded number of folders: the oldest answers go first.
            while m.len() > MAX_FOLDERS {
                let Some(old) = m.iter().min_by_key(|(_, c)| c.fetched_at).map(|(k, _)| k.clone()) else { break };
                m.remove(&old);
            }
            m.values().cloned().collect()
        };
        if std::fs::create_dir_all(&self.dir).is_ok() {
            if let Ok(b) = serde_json::to_vec(&all) {
                let tmp = self.dir.join(format!(".{FILE}.tmp"));
                if std::fs::write(&tmp, b).is_ok() {
                    let _ = std::fs::rename(tmp, self.dir.join(FILE));
                }
            }
        }
    }

    /// Claim the refresh of `agent`; false if one is already running.
    pub fn set_gate(&self, g: Gate) {
        *self.gate.lock().unwrap() = Some(g);
    }

    /// Start the probes that waited for a slot (called when a chat turn ends).
    pub fn kick(self: &Arc<Self>) {
        let keys: Vec<(AgentKind, String)> = self.pending.lock().unwrap().keys().cloned().collect();
        for k in keys {
            if self.inflight.lock().unwrap().contains(&k.0) {
                continue;
            }
            let next = self.pending.lock().unwrap().remove(&k);
            if let Some(p) = next {
                if !self.refresh_boxed(p.spec, p.cwd, p.timeout, p.done) && self.gate.lock().unwrap().is_some() && !self.inflight.lock().unwrap().contains(&k.0) {
                    break; // no slot now: the next room asks again
                }
            }
        }
    }

    pub fn begin(&self, agent: AgentKind) -> bool {
        self.inflight.lock().unwrap().insert(agent)
    }

    pub fn end(&self, agent: AgentKind) {
        self.inflight.lock().unwrap().remove(&agent);
    }

    /// Probe `spec.kind` in `cwd` in the background; `done` gets the stored result. False when a
    /// probe is already running or the app is quitting.
    pub fn refresh(self: &Arc<Self>, spec: LaunchSpec, cwd: PathBuf, timeout: Duration, done: impl FnOnce(Catalog) + Send + 'static) -> bool {
        self.refresh_boxed(spec, cwd, timeout, Box::new(done))
    }

    fn refresh_boxed(self: &Arc<Self>, spec: LaunchSpec, cwd: PathBuf, timeout: Duration, done: Box<dyn FnOnce(Catalog) + Send>) -> bool {
        let agent = spec.kind;
        let dir = cwd.display().to_string();
        // Admission and registration under one lock with Quit: no probe can slip past shutdown.
        let mut tasks = self.tasks.lock().unwrap();
        if self.closing() || self.is_sealed(agent) {
            return false;
        }
        // One probe per agent at a time; a busy agent probes this folder next (no slot is taken,
        // and no idle chat is stopped, for a probe that would only wait).
        if !self.begin(agent) {
            let running_same = self.tries.lock().unwrap().get(&agent).is_some_and(|(_, d)| *d == dir);
            if !running_same {
                self.pending.lock().unwrap().insert((agent, dir), PendingProbe { spec, cwd, timeout, done });
            }
            return false;
        }
        let gate = self.gate.lock().unwrap().clone();
        let permit = match gate {
            Some(g) => match g() {
                Some(p) => Some(p),
                None => {
                    // Every process slot is in use: probe when room appears (the manager says so).
                    self.end(agent);
                    self.pending.lock().unwrap().insert((agent, dir), PendingProbe { spec, cwd, timeout, done });
                    return false;
                }
            },
            None => None,
        };
        self.note_attempt(agent, &dir);
        let epoch = self.epoch(agent);
        let me = self.clone();
        let live = self.live.clone();
        let h = tauri::async_runtime::spawn(async move {
            let (c, extras) = fetch_tracked(&spec, &cwd, timeout, Some(&live)).await;
            if !me.closing() && me.current(agent, epoch) {
                if let Some(x) = extras {
                    me.report_extras(epoch, x);
                }
                me.put(c);
                done(me.get(agent, &dir).0);
            }
            me.end(agent);
            // The slot goes back first (that wakes waiting probes); then anything queued here.
            drop(permit);
            me.kick();
        });
        tasks.retain(|t| !t.inner().is_finished());
        self.aborts.lock().unwrap().insert(agent, h.inner().abort_handle());
        tasks.push(h);
        true
    }

    /// Sign-out: stop the probe of `agent` and drop what waits, and erase every catalog of that
    /// agent (memory and disk) so nothing of the old account stays. Other agents are untouched.
    pub async fn forget_agent(&self, agent: AgentKind) {
        self.bump(agent);
        self.pending.lock().unwrap().retain(|(a, _), _| *a != agent);
        let running = self.aborts.lock().unwrap().remove(&agent);
        if let Some(h) = running {
            h.abort();
            // Its process group is killed when the probe is dropped, which happens as it ends.
            for _ in 0..100 {
                if h.is_finished() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        self.end(agent);
        self.tries.lock().unwrap().remove(&agent);
        let _disk = self.disk.lock().unwrap();
        let all: Vec<Catalog> = {
            let mut m = self.map.lock().unwrap();
            m.retain(|(a, _), _| *a != agent);
            m.values().cloned().collect()
        };
        if std::fs::create_dir_all(&self.dir).is_ok() {
            if let Ok(b) = serde_json::to_vec(&all) {
                let tmp = self.dir.join(format!(".{FILE}.tmp"));
                if std::fs::write(&tmp, b).is_ok() {
                    let _ = std::fs::rename(tmp, self.dir.join(FILE));
                }
            }
        }
    }

    /// Quit: no new probes; running ones are stopped (their process group is killed on drop).
    pub async fn shutdown(&self) {
        let tasks: Vec<_> = {
            let mut g = self.tasks.lock().unwrap();
            self.closing.store(true, std::sync::atomic::Ordering::SeqCst);
            std::mem::take(&mut *g)
        };
        for t in &tasks {
            t.abort();
        }
        for t in tasks {
            let _ = t.await;
        }
        // Aborting dropped each probe (which signals its group); wait until they are really gone.
        let pids: Vec<u32> = self.live.lock().unwrap().drain().collect();
        for _ in 0..100 {
            if !pids.iter().any(|p| process_running(*p)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// A process exists and is not a zombie (Linux /proc; elsewhere assume gone).
pub(crate) fn process_running(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

    fn ready(agent: AgentKind, at: u64) -> Catalog {
        Catalog { fetched_at: at, ..Catalog::empty(agent, CatalogStatus::Ready) }
    }

    #[test]
    fn store_serves_cache_and_refreshes_when_stale() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(AtomicU64::new(1_000));
        let c2 = clock.clone();
        let store = CatalogStore::new(dir.path().to_path_buf(), move || c2.load(SeqCst));
        let (c, due) = store.get(AgentKind::Codex, "");
        assert_eq!((c.status, due), (CatalogStatus::Loading, true));
        store.put(ready(AgentKind::Codex, 1_000));
        assert_eq!(store.get(AgentKind::Codex, "").1, false);
        clock.store(1_000 + STALE_SECS, SeqCst);
        let (c, due) = store.get(AgentKind::Codex, "");
        assert_eq!((c.status, due), (CatalogStatus::Ready, true), "stale cache is still served");
        // Survives a restart.
        let again = CatalogStore::new(dir.path().to_path_buf(), || 1_000);
        assert_eq!(again.get(AgentKind::Codex, "").0.status, CatalogStatus::Ready);
    }

    #[test]
    fn failed_refresh_keeps_last_good() {
        let store = CatalogStore::new(tempfile::tempdir().unwrap().path().to_path_buf(), || 5);
        store.put(ready(AgentKind::Codex, 5));
        store.put(Catalog { fetched_at: 9, ..Catalog::empty(AgentKind::Codex, CatalogStatus::Failed) });
        assert_eq!(store.get(AgentKind::Codex, "").0.status, CatalogStatus::Ready);
    }

    #[test]
    fn failed_probe_is_not_retried_immediately() {
        let clock = Arc::new(AtomicU64::new(100));
        let c2 = clock.clone();
        let store = CatalogStore::new(tempfile::tempdir().unwrap().path().to_path_buf(), move || c2.load(SeqCst));
        store.note_attempt(AgentKind::Codex, "/w");
        store.put(Catalog { cwd: "/w".into(), fetched_at: 100, ..Catalog::empty(AgentKind::Codex, CatalogStatus::NotFound) });
        assert!(!store.get(AgentKind::Codex, "/w").1, "a missing CLI must not be probed again at once");
        clock.store(100 + RETRY_SECS, SeqCst);
        assert!(store.get(AgentKind::Codex, "/w").1);
    }

    #[test]
    fn another_folder_makes_the_catalog_due() {
        let store = CatalogStore::new(tempfile::tempdir().unwrap().path().to_path_buf(), || 5);
        store.put(Catalog { cwd: "/a".into(), ..ready(AgentKind::Codex, 5) });
        assert!(!store.get(AgentKind::Codex, "/a").1);
        assert!(store.get(AgentKind::Codex, "/b").1);
    }

    #[test]
    fn a_late_result_for_an_old_folder_is_dropped() {
        let store = CatalogStore::new(tempfile::tempdir().unwrap().path().to_path_buf(), || 5);
        store.note_attempt(AgentKind::Codex, "/new");
        store.put(Catalog { cwd: "/old".into(), ..ready(AgentKind::Codex, 5) });
        assert_eq!(store.get(AgentKind::Codex, "/new").0.status, CatalogStatus::Loading);
    }

    #[test]
    fn concurrent_saves_leave_a_readable_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 5));
        let hs: Vec<_> = [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude]
            .into_iter()
            .map(|a| {
                let s = store.clone();
                std::thread::spawn(move || {
                    for i in 0..50 {
                        s.put(Catalog { cwd: "/w".into(), fetched_at: i, ..Catalog::empty(a, CatalogStatus::Ready) });
                    }
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        let again = CatalogStore::new(dir.path().to_path_buf(), || 5);
        for a in [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude] {
            let c = again.get(a, "/w").0;
            assert_eq!((c.status, c.fetched_at), (CatalogStatus::Ready, 49), "{a:?}");
        }
    }

    #[test]
    fn only_one_refresh_at_a_time() {
        let store = CatalogStore::new(std::env::temp_dir().join("edgemate-none"), || 0);
        assert!(store.begin(AgentKind::Agy));
        assert!(!store.begin(AgentKind::Agy));
        store.end(AgentKind::Agy);
        assert!(store.begin(AgentKind::Agy));
    }

    #[test]
    fn failed_or_signed_out_is_retried() {
        let store = CatalogStore::new(tempfile::tempdir().unwrap().path().to_path_buf(), || 5);
        store.put(Catalog { fetched_at: 5, ..Catalog::empty(AgentKind::Claude, CatalogStatus::SignedOut) });
        assert!(store.get(AgentKind::Claude, "").1);
    }
}
