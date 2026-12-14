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
}

impl Catalog {
    pub fn empty(agent: AgentKind, status: CatalogStatus) -> Self {
        Catalog { agent, status, models: vec![], commands: vec![], skills: vec![], fetched_at: 0 }
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

struct Probe {
    child: Child,
    rx: UnboundedReceiver<Value>,
    /// Messages seen while waiting for a reply (notifications).
    seen: Vec<Value>,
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

    async fn rpc(&mut self, id: u64, method: &str, params: Value, jsonrpc: bool) -> Option<Value> {
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if jsonrpc {
            msg["jsonrpc"] = json!("2.0");
        }
        self.send(msg).await?;
        let r = self.wait(|v| v.get("method").is_none() && v.get("id").and_then(Value::as_u64) == Some(id)).await?;
        r.get("result").cloned()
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
    p.rpc(1, "initialize", json!({ "clientInfo": { "name": "edgemate", "version": env!("CARGO_PKG_VERSION") }, "capabilities": null }), false).await?;
    p.send(json!({ "method": "initialized" })).await?;
    let acct = p.rpc(2, "account/read", json!({}), false).await?;
    if acct.get("account").is_none_or(Value::is_null) && acct.get("requiresOpenaiAuth").and_then(Value::as_bool) == Some(true) {
        return Some(Catalog::empty(AgentKind::Codex, CatalogStatus::SignedOut));
    }
    let models = p.rpc(3, "model/list", json!({}), false).await?;
    let skills = p.rpc(4, "skills/list", json!({ "cwds": [cwd.display().to_string()] }), false).await?;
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
    Some(Catalog { agent: AgentKind::Codex, status: CatalogStatus::Ready, models, commands: vec![], skills, fetched_at: now_secs() })
}

async fn claude(p: &mut Probe) -> Option<Catalog> {
    p.send(json!({ "type": "control_request", "request_id": "init", "request": { "subtype": "initialize" } })).await?;
    let r = p.wait(|v| v.get("type").and_then(Value::as_str) == Some("control_response") && v.pointer("/response/request_id").and_then(Value::as_str) == Some("init")).await?;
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
    Some(Catalog { agent: AgentKind::Claude, status: CatalogStatus::Ready, models, commands, skills: vec![], fetched_at: now_secs() })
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
    let sess = p.rpc(2, "session/new", json!({ "cwd": cwd.display().to_string(), "mcpServers": [] }), true).await?;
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
    Some(Catalog { agent: AgentKind::Agy, status: CatalogStatus::Ready, models, commands: commands.unwrap_or_default(), skills: vec![], fetched_at: now_secs() })
}

/// Probe the CLI of `spec.kind` in `cwd`; never longer than `timeout`, the process is gone after.
pub async fn fetch(spec: &LaunchSpec, cwd: &Path, timeout: Duration) -> Catalog {
    let kind = spec.kind;
    let Ok((program, args)) = resolve(spec) else { return Catalog::empty(kind, CatalogStatus::NotFound) };
    let Ok((child, rx)) = Child::spawn(&program, &args, &spec.envs, cwd).await else { return Catalog::empty(kind, CatalogStatus::Failed) };
    let mut p = Probe { child, rx, seen: vec![] };
    let work = async {
        match kind {
            AgentKind::Codex => codex(&mut p, cwd).await,
            AgentKind::Claude => claude(&mut p).await,
            AgentKind::Agy => agy(&mut p, cwd).await,
        }
    };
    let out = tokio::time::timeout(timeout, work).await.ok().flatten();
    p.child.kill_and_wait().await;
    out.unwrap_or_else(|| Catalog::empty(kind, CatalogStatus::Failed))
}

const FILE: &str = "catalog.json";
/// A cached catalog older than this is refreshed in the background.
pub const STALE_SECS: u64 = 600;

/// Catalogs in memory and on disk; tells the caller when a refresh is due.
pub struct CatalogStore {
    dir: PathBuf,
    map: Mutex<HashMap<AgentKind, Catalog>>,
    inflight: Mutex<HashSet<AgentKind>>,
    now: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl CatalogStore {
    pub fn new(dir: PathBuf, now: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        let map: HashMap<AgentKind, Catalog> = std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Catalog>>(&b).ok())
            .map(|v| v.into_iter().map(|c| (c.agent, c)).collect())
            .unwrap_or_default();
        CatalogStore { dir, map: Mutex::new(map), inflight: Mutex::new(HashSet::new()), now: Arc::new(now) }
    }

    /// The cached catalog (Loading if none) and whether a refresh is due.
    pub fn get(&self, agent: AgentKind) -> (Catalog, bool) {
        match self.map.lock().unwrap().get(&agent) {
            Some(c) => (c.clone(), c.status != CatalogStatus::Ready || (self.now)().saturating_sub(c.fetched_at) >= STALE_SECS),
            None => (Catalog::empty(agent, CatalogStatus::Loading), true),
        }
    }

    pub fn put(&self, c: Catalog) {
        let all: Vec<Catalog> = {
            let mut m = self.map.lock().unwrap();
            // A probe that failed (CLI busy, slow start) does not erase what we knew.
            if c.status == CatalogStatus::Failed && m.get(&c.agent).is_some_and(|o| o.status == CatalogStatus::Ready) {
                return;
            }
            m.insert(c.agent, c);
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
    pub fn begin(&self, agent: AgentKind) -> bool {
        self.inflight.lock().unwrap().insert(agent)
    }

    pub fn end(&self, agent: AgentKind) {
        self.inflight.lock().unwrap().remove(&agent);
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
        let (c, due) = store.get(AgentKind::Codex);
        assert_eq!((c.status, due), (CatalogStatus::Loading, true));
        store.put(ready(AgentKind::Codex, 1_000));
        assert_eq!(store.get(AgentKind::Codex).1, false);
        clock.store(1_000 + STALE_SECS, SeqCst);
        let (c, due) = store.get(AgentKind::Codex);
        assert_eq!((c.status, due), (CatalogStatus::Ready, true), "stale cache is still served");
        // Survives a restart.
        let again = CatalogStore::new(dir.path().to_path_buf(), || 1_000);
        assert_eq!(again.get(AgentKind::Codex).0.status, CatalogStatus::Ready);
    }

    #[test]
    fn failed_refresh_keeps_last_good() {
        let store = CatalogStore::new(tempfile::tempdir().unwrap().path().to_path_buf(), || 5);
        store.put(ready(AgentKind::Codex, 5));
        store.put(Catalog { fetched_at: 9, ..Catalog::empty(AgentKind::Codex, CatalogStatus::Failed) });
        assert_eq!(store.get(AgentKind::Codex).0.status, CatalogStatus::Ready);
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
        assert!(store.get(AgentKind::Claude).1);
    }
}
