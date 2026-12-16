//! What the Settings page shows about each CLI: version, sign-in state, account kind.
//!
//! Only exit codes and the fields named here are read: `claude auth status` gives `loggedIn`,
//! `authMethod` and `subscriptionType` (its email and organization are never kept), `agy login
//! --status` gives an exit code, Codex's state arrives with its account probe (`CodexExtras`).
//! Nothing a CLI prints is logged or forwarded. One-shot commands run outside `MAX_LIVE` (they hold
//! no `probe_permit`), in their own process group, and are cut off after a few seconds.
use crate::agent::catalog::{account_from, AccountInfo, CatalogStore};
use crate::agent::jsonl::Child;
use crate::agent::launch::{default_spec, find_program, resolve, LaunchSpec};
use crate::agent::manager::SessionManager;
use crate::agent::probe::ProbeHub;
use crate::config::AgentKind;
use crate::quota::QuotaStore;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::Notify;

/// A one-shot command is cut off after this long.
pub const ONESHOT_LIMIT: Duration = Duration::from_secs(5);
/// A Codex status that has not arrived by now is shown as unknown (it may still arrive later).
pub const CODEX_WAIT: Duration = Duration::from_secs(25);
/// A sign-in is waited for this long (the user is in a browser or a terminal).
pub const LOGIN_LIMIT: Duration = Duration::from_secs(600);
/// A sign-in command that fails within this long is run in a terminal instead.
pub const FAST_FAIL: Duration = Duration::from_secs(10);
/// How often the sign-in state is read while a terminal is open.
pub const TERMINAL_POLL: Duration = Duration::from_secs(3);
/// At most this much of a command's output is read.
const MAX_OUT: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OneShot {
    Version,
    AuthStatus,
    Login,
    Logout,
}

/// Which command runs for an agent: the one place a test swaps in a script.
pub type OneShotFor = Arc<dyn Fn(AgentKind, OneShot) -> LaunchSpec + Send + Sync>;

/// The official commands. Codex signs in and out through its app-server (not these), and its status
/// comes from the account probe; its entries below exist only so the table is complete.
pub fn default_oneshot(kind: AgentKind, what: OneShot) -> LaunchSpec {
    let (program, args): (&str, &[&str]) = match (kind, what) {
        (AgentKind::Claude, OneShot::Version) => ("claude", &["--version"]),
        (AgentKind::Claude, OneShot::AuthStatus) => ("claude", &["auth", "status"]),
        (AgentKind::Claude, OneShot::Login) => ("claude", &["auth", "login", "--claudeai"]),
        (AgentKind::Claude, OneShot::Logout) => ("claude", &["auth", "logout"]),
        (AgentKind::Codex, OneShot::Version) => ("codex", &["--version"]),
        (AgentKind::Codex, OneShot::AuthStatus) => ("codex", &["login", "status"]),
        (AgentKind::Codex, OneShot::Login) => ("codex", &["login"]),
        (AgentKind::Codex, OneShot::Logout) => ("codex", &["logout"]),
        (AgentKind::Agy, OneShot::Version) => ("agy", &["--version"]),
        (AgentKind::Agy, OneShot::AuthStatus) => ("agy", &["login", "--status"]),
        (AgentKind::Agy, OneShot::Login) => ("agy", &["login"]),
        (AgentKind::Agy, OneShot::Logout) => ("agy", &["logout"]),
    };
    LaunchSpec { permission: Default::default(), kind, program: program.into(), args: args.iter().map(|s| s.to_string()).collect(), envs: vec![] }
}

/// The first dotted number with three parts (`2.1.346`) in the first line of `out`
/// (`2.1.346 (Claude Code)`, `codex-cli 0.177.4`).
pub fn parse_version(out: &str) -> Option<String> {
    let line = out.lines().next()?;
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        // A run of digits and dots starting here.
        let start = i;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
            i += 1;
        }
        let run = line[start..i].trim_end_matches('.');
        let parts: Vec<&str> = run.split('.').collect();
        if parts.len() >= 3 && parts[..3].iter().all(|p| !p.is_empty()) {
            return Some(parts[..3].join("."));
        }
    }
    None
}

/// `claude auth status` JSON: (signed in, plan code). The plan is `subscriptionType`, else the kind
/// of API login (`api_key`, `bedrock`, `gcp`). None when the JSON has no `loggedIn`.
pub fn claude_account(v: &Value) -> Option<(bool, Option<String>)> {
    let logged_in = v.get("loggedIn")?.as_bool()?;
    if !logged_in {
        return Some((false, None));
    }
    let sub = v.get("subscriptionType").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    let plan = match sub {
        Some(s) => Some(s.to_string()),
        None => v.get("authMethod").and_then(Value::as_str).and_then(|m| plan_of_method(&m.to_ascii_lowercase())),
    };
    Some((true, plan))
}

fn plan_of_method(m: &str) -> Option<String> {
    let code = if m.contains("bedrock") {
        "bedrock"
    } else if m.contains("gcp") || m.contains("vertex") {
        "gcp"
    } else if m.replace(['_', '-'], "").contains("apikey") {
        "api_key"
    } else {
        return None;
    };
    Some(code.into())
}

/// The plan code of a Codex account: ChatGPT logins have `planType`; API-style logins are named by kind.
fn codex_plan(a: &AccountInfo) -> Option<String> {
    match a.kind.as_deref() {
        Some("chatgpt") => a.plan_type.clone(),
        Some(k) => plan_of_method(&k.to_ascii_lowercase()),
        None => None,
    }
}

/// The URL a Codex sign-in asks us to open: only `https` (any case of the scheme), with no
/// whitespace or control character, and a host. Anything else is refused.
pub fn validate_auth_url(s: &str) -> Option<String> {
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = s.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    // A host must follow (not an empty one, not a path or query straight away).
    match rest.chars().next() {
        None | Some('/') | Some('?') | Some('#') | Some('@') => None,
        Some(_) => Some(s.to_string()),
    }
}

#[derive(Debug, PartialEq)]
pub enum OneShotResult {
    /// It ran to its end with this exit code (stdout not asked for).
    Exit(i32),
    /// It ran to its end; what it printed (at most 64 KiB, any exit code).
    Stdout(String),
    TimedOut,
    NotFound,
    Failed,
}

/// Kills the command's whole process group when dropped.
struct Group(crate::agent::process::TreeHandle);

impl Drop for Group {
    fn drop(&mut self) {
        self.0.kill();
    }
}

/// Run `spec` to its end (or `timeout`). stdin is closed, stderr discarded, stdout read only when
/// `want_stdout`; the command leads its own process group, which is killed when it ends or is
/// dropped. Nothing it prints is logged.
pub async fn run_oneshot(spec: &LaunchSpec, timeout: Duration, want_stdout: bool) -> OneShotResult {
    run_oneshot_in(spec, timeout, want_stdout, None).await
}

/// `run_oneshot` that lists its process in `live` while it runs: the pid is unlisted when the
/// command ended by itself, and stays listed when it was cut off (timeout, dropped), so Quit can
/// wait until it is really gone.
pub async fn run_oneshot_in(spec: &LaunchSpec, timeout: Duration, want_stdout: bool, live: Option<&Mutex<HashSet<u32>>>) -> OneShotResult {
    let Ok((program, args)) = resolve(spec) else { return OneShotResult::NotFound };
    use crate::agent::process::{self, Pipe, SpawnSpec};
    let Ok(mut child) = process::spawn(SpawnSpec {
        program,
        args,
        envs: spec.envs.clone(),
        cwd: None,
        stdin: Pipe::Null,
        stdout: if want_stdout { Pipe::Piped } else { Pipe::Null },
        stderr: Pipe::Null,
    }) else {
        return OneShotResult::Failed;
    };
    let pid = child.id();
    let _group = Group(child.tree());
    if let (Some(l), Some(p)) = (live, pid) {
        l.lock().unwrap().insert(p);
    }
    let stdout = child.stdout.take();
    let ended = {
        let work = async {
            let mut out = Vec::new();
            let read = async {
                if let Some(s) = stdout {
                    let _ = s.take(MAX_OUT).read_to_end(&mut out).await;
                }
            };
            let (status, _) = tokio::join!(child.wait(), read);
            (status, out)
        };
        tokio::time::timeout(timeout, work).await
    };
    if ended.is_err() {
        child.kill_and_wait().await;
    }
    if let (Some(l), Some(p)) = (live, pid) {
        l.lock().unwrap().remove(&p);
    }
    match ended {
        Err(_) => OneShotResult::TimedOut,
        Ok((Err(_), _)) => OneShotResult::Failed,
        Ok((Ok(st), out)) => {
            if want_stdout {
                OneShotResult::Stdout(String::from_utf8_lossy(&out).into_owned())
            } else {
                st.code().map_or(OneShotResult::Failed, OneShotResult::Exit)
            }
        }
    }
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum AuthStatus {
    Loading,
    NotFound,
    SignedIn,
    SignedOut,
    Unknown,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum LoginState {
    Idle,
    Waiting,
    LoggingOut,
    Failed,
    ManualRequired,
}

/// What the dock gets: codes only (it translates), nothing about the account.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct ProviderStatus {
    pub agent: AgentKind,
    pub auth_status: AuthStatus,
    pub version: Option<String>,
    /// A plan code (`team`, `pro`, `api_key`, ...) or agy's tier name.
    pub plan: Option<String>,
    pub login: LoginState,
}

impl ProviderStatus {
    fn new(agent: AgentKind) -> Self {
        Self { agent, auth_status: AuthStatus::Loading, version: None, plan: None, login: LoginState::Idle }
    }
}

/// What the manager needs from the rest of the app (all optional so tests set only what they use).
#[derive(Clone, Default)]
pub struct Hooks {
    /// A status changed (the app sends `provider-updated`).
    pub emit: Option<Arc<dyn Fn(&ProviderStatus) + Send + Sync>>,
    /// agy's plan, from the catalog.
    pub plan_of: Option<Arc<dyn Fn(AgentKind) -> Option<String> + Send + Sync>>,
    /// Ask for a Codex account probe (its answer comes back through `on_codex_account`).
    pub probe_codex: Option<Arc<dyn Fn() + Send + Sync>>,
    /// A sign-in or sign-out finished: the catalog and the quota of that agent should be read again.
    pub changed: Option<Arc<dyn Fn(AgentKind) + Send + Sync>>,
}

/// What a sign-out has to stop and erase besides the CLI's own state.
pub struct AgentControl {
    pub mgr: Arc<SessionManager>,
    pub hub: Arc<ProbeHub>,
    pub catalogs: Arc<CatalogStore>,
    pub quotas: Arc<QuotaStore>,
    /// How long the chats of the agent get to stop (None: the manager's own limit).
    pub stop_wait: Option<Duration>,
    /// The quota of the agent is gone (the dock is told with an empty `quota-updated`).
    pub on_cleared: Arc<dyn Fn(AgentKind) + Send + Sync>,
}

impl AgentControl {
    /// No new send for `agent`, its chats and probes stopped. False (and sending open again) when
    /// the chats did not stop in time.
    async fn stop(&self, agent: AgentKind) -> bool {
        self.mgr.block_agent(agent);
        // From here no probe of the agent starts or reports, until sending is open again.
        self.catalogs.seal(agent);
        let stopped = match self.stop_wait {
            Some(w) => self.mgr.discard_agent_within(agent, w).await,
            None => self.mgr.discard_agent(agent).await,
        };
        if !stopped {
            self.mgr.unblock_agent(agent);
            self.catalogs.unseal(agent);
            return false;
        }
        self.hub.cancel_agent(agent).await;
        self.catalogs.forget_agent(agent).await;
        true
    }

    /// The account is gone: nothing of it stays.
    async fn clear(&self, agent: AgentKind) {
        self.quotas.clear(agent);
        self.catalogs.forget_agent(agent).await;
        (self.on_cleared)(agent);
    }

    fn resume(&self, agent: AgentKind) {
        self.catalogs.unseal(agent);
        self.mgr.unblock_agent(agent);
    }
}

type Opener = Arc<dyn Fn(&str) + Send + Sync>;
type Terminal = Arc<dyn Fn(&Path, &[String]) -> bool + Send + Sync>;
type CodexSpec = Arc<dyn Fn() -> LaunchSpec + Send + Sync>;

/// What sign-in uses (all replaceable by tests).
#[derive(Clone)]
struct Auth {
    opener: Opener,
    terminal: Terminal,
    codex_spec: CodexSpec,
    limit: Duration,
    fast_fail: Duration,
    poll: Duration,
    control: Option<Arc<AgentControl>>,
}

impl Default for Auth {
    fn default() -> Self {
        Auth {
            opener: Arc::new(|_| {}),
            terminal: Arc::new(crate::terminal::launch),
            codex_spec: Arc::new(|| default_spec(AgentKind::Codex)),
            limit: LOGIN_LIMIT,
            fast_fail: FAST_FAIL,
            poll: TERMINAL_POLL,
            control: None,
        }
    }
}

/// One running sign-in of an agent.
struct Flow {
    id: u64,
    cancel: Arc<Notify>,
    handle: tauri::async_runtime::JoinHandle<()>,
}

pub struct ProviderManager {
    oneshot: OneShotFor,
    limit: Duration,
    codex_wait: Duration,
    state: Mutex<HashMap<AgentKind, ProviderStatus>>,
    hooks: Mutex<Hooks>,
    refreshing: Mutex<HashSet<AgentKind>>,
    auth: Mutex<Auth>,
    flows: Mutex<HashMap<AgentKind, Flow>>,
    logging_out: Mutex<HashSet<AgentKind>>,
    /// Pids of sign-in processes that are ours to stop at Quit.
    live: Arc<Mutex<HashSet<u32>>>,
    closing: AtomicBool,
    /// Turns true at Quit: running reads and sign-outs stop at once.
    quit: tokio::sync::watch::Sender<bool>,
    next_flow: AtomicU64,
}

impl ProviderManager {
    pub fn new(oneshot: OneShotFor) -> Arc<Self> {
        Self::with_limits(oneshot, ONESHOT_LIMIT, CODEX_WAIT)
    }

    pub fn with_limits(oneshot: OneShotFor, limit: Duration, codex_wait: Duration) -> Arc<Self> {
        let state = [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude].into_iter().map(|a| (a, ProviderStatus::new(a))).collect();
        Arc::new(Self { oneshot, limit, codex_wait, state: Mutex::new(state), hooks: Mutex::default(), refreshing: Mutex::default(), auth: Mutex::default(), flows: Mutex::default(), logging_out: Mutex::default(), live: Default::default(), closing: AtomicBool::new(false), quit: tokio::sync::watch::channel(false).0, next_flow: AtomicU64::new(1) })
    }

    /// One short command of ours: listed for Quit, and cut off by it.
    async fn run(&self, spec: &LaunchSpec, timeout: Duration, want_stdout: bool) -> OneShotResult {
        let mut quit = self.quit.subscribe();
        tokio::select! {
            r = run_oneshot_in(spec, timeout, want_stdout, Some(&self.live)) => r,
            _ = quit.wait_for(|q| *q) => OneShotResult::Failed,
        }
    }

    /// Replace the hooks that are set in `h` (the others stay).
    pub fn set_hooks(&self, h: Hooks) {
        let mut cur = self.hooks.lock().unwrap();
        if h.emit.is_some() {
            cur.emit = h.emit;
        }
        if h.plan_of.is_some() {
            cur.plan_of = h.plan_of;
        }
        if h.probe_codex.is_some() {
            cur.probe_codex = h.probe_codex;
        }
        if h.changed.is_some() {
            cur.changed = h.changed;
        }
    }

    fn tune(self: Arc<Self>, f: impl FnOnce(&mut Auth)) -> Arc<Self> {
        f(&mut self.auth.lock().unwrap());
        self
    }

    /// How a sign-in URL is opened (production: the OS browser, from Rust only).
    pub fn with_opener(self: Arc<Self>, f: Arc<dyn Fn(&str) + Send + Sync>) -> Arc<Self> {
        self.tune(|a| a.opener = f)
    }

    /// How a terminal is opened for a sign-in command that needs one.
    pub fn with_terminal(self: Arc<Self>, f: Arc<dyn Fn(&Path, &[String]) -> bool + Send + Sync>) -> Arc<Self> {
        self.tune(|a| a.terminal = f)
    }

    /// The Codex app-server that signs in and out.
    pub fn with_codex_spec(self: Arc<Self>, f: Arc<dyn Fn() -> LaunchSpec + Send + Sync>) -> Arc<Self> {
        self.tune(|a| a.codex_spec = f)
    }

    /// How long a sign-in is waited for, how soon a failure counts as "needs a terminal", and how
    /// often the state is read while a terminal is open.
    pub fn with_login_timing(self: Arc<Self>, limit: Duration, fast_fail: Duration, poll: Duration) -> Arc<Self> {
        self.tune(|a| {
            a.limit = limit;
            a.fast_fail = fast_fail;
            a.poll = poll;
        })
    }

    /// What a sign-out stops and erases.
    pub fn set_control(&self, c: Arc<AgentControl>) {
        self.auth.lock().unwrap().control = Some(c);
    }

    pub fn status(&self, agent: AgentKind) -> ProviderStatus {
        self.state.lock().unwrap().get(&agent).cloned().unwrap_or_else(|| ProviderStatus::new(agent))
    }

    /// Agy, Codex, Claude, in that order.
    pub fn all(&self) -> Vec<ProviderStatus> {
        [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude].into_iter().map(|a| self.status(a)).collect()
    }

    /// Change one agent's status; announced only when something differs.
    fn update(&self, agent: AgentKind, f: impl FnOnce(&mut ProviderStatus)) -> ProviderStatus {
        let (new, changed) = {
            let mut m = self.state.lock().unwrap();
            let cur = m.entry(agent).or_insert_with(|| ProviderStatus::new(agent));
            let before = cur.clone();
            f(cur);
            (cur.clone(), *cur != before)
        };
        if changed {
            let emit = self.hooks.lock().unwrap().emit.clone();
            if let Some(e) = emit {
                e(&new);
            }
        }
        new
    }

    /// Read the status of `agent` in the background; each change arrives through the `emit` hook.
    pub fn refresh(self: &Arc<Self>, agent: AgentKind) {
        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            me.refresh_now(agent).await;
        });
    }

    /// Read the status of `agent` (a refresh already running for it is not doubled: the current
    /// status is returned). Claude and agy: two short commands, in parallel, each cut off at the
    /// limit (a failure gives `unknown`/no version, never a wait). Codex: its version, and the
    /// account from the probe (`probe_codex` hook), shown as `unknown` if it does not come in time.
    pub async fn refresh_now(&self, agent: AgentKind) -> ProviderStatus {
        if !self.refreshing.lock().unwrap().insert(agent) {
            return self.status(agent);
        }
        self.read_status(agent).await
    }

    /// Like `refresh_now`, but for after a sign-in or sign-out: a read that began before the change
    /// may hold the old state, so it is waited out and a read of our own follows.
    pub async fn refresh_fresh(&self, agent: AgentKind) -> ProviderStatus {
        for _ in 0..3000 {
            if self.refreshing.lock().unwrap().insert(agent) {
                return self.read_status(agent).await;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.status(agent)
    }

    /// The read itself; the caller has marked `agent` as refreshing.
    async fn read_status(&self, agent: AgentKind) -> ProviderStatus {
        let _done = Done(&self.refreshing, agent);
        self.update(agent, |s| s.auth_status = AuthStatus::Loading);
        match agent {
            AgentKind::Codex => self.refresh_codex().await,
            _ => self.refresh_cli(agent).await,
        }
    }

    async fn refresh_cli(&self, agent: AgentKind) -> ProviderStatus {
        let version = async {
            match self.run(&(self.oneshot)(agent, OneShot::Version), self.limit, true).await {
                OneShotResult::Stdout(s) => parse_version(&s),
                _ => None,
            }
        };
        let auth = self.read_auth(agent);
        let (version, (auth_status, mut plan)) = tokio::join!(version, auth);
        if agent == AgentKind::Agy && auth_status == AuthStatus::SignedIn {
            let plan_of = self.hooks.lock().unwrap().plan_of.clone();
            plan = plan_of.and_then(|f| f(agent));
        }
        let (version, plan) = if auth_status == AuthStatus::NotFound { (None, None) } else { (version, plan) };
        self.update(agent, |s| {
            s.auth_status = auth_status;
            s.version = version;
            s.plan = plan;
        })
    }

    /// The sign-in state of a Claude or agy CLI (one short command) and the plan Claude names.
    async fn read_auth(&self, agent: AgentKind) -> (AuthStatus, Option<String>) {
        let spec = (self.oneshot)(agent, OneShot::AuthStatus);
        match agent {
            AgentKind::Claude => match self.run(&spec, self.limit, true).await {
                OneShotResult::Stdout(s) => match serde_json::from_str::<Value>(s.trim()).ok().and_then(|v| claude_account(&v)) {
                    Some((true, plan)) => (AuthStatus::SignedIn, plan),
                    Some((false, _)) => (AuthStatus::SignedOut, None),
                    None => (AuthStatus::Unknown, None),
                },
                OneShotResult::NotFound => (AuthStatus::NotFound, None),
                _ => (AuthStatus::Unknown, None),
            },
            _ => match self.run(&spec, self.limit, false).await {
                OneShotResult::Exit(0) => (AuthStatus::SignedIn, None),
                OneShotResult::Exit(1) => (AuthStatus::SignedOut, None),
                OneShotResult::NotFound => (AuthStatus::NotFound, None),
                _ => (AuthStatus::Unknown, None),
            },
        }
    }

    async fn refresh_codex(&self) -> ProviderStatus {
        let spec = (self.oneshot)(AgentKind::Codex, OneShot::Version);
        let version = match self.run(&spec, self.limit, true).await {
            OneShotResult::Stdout(s) => parse_version(&s),
            OneShotResult::NotFound => {
                return self.update(AgentKind::Codex, |s| {
                    s.auth_status = AuthStatus::NotFound;
                    s.version = None;
                    s.plan = None;
                });
            }
            _ => None,
        };
        self.update(AgentKind::Codex, |s| s.version = version);
        let probe = self.hooks.lock().unwrap().probe_codex.clone();
        if let Some(p) = probe {
            p();
        }
        let deadline = tokio::time::Instant::now() + self.codex_wait;
        while self.status(AgentKind::Codex).auth_status == AuthStatus::Loading && tokio::time::Instant::now() < deadline && !self.closing.load(SeqCst) {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        self.update(AgentKind::Codex, |s| {
            if s.auth_status == AuthStatus::Loading {
                s.auth_status = AuthStatus::Unknown;
            }
        })
    }

    /// A Codex probe read the account: the status follows it.
    pub fn on_codex_account(&self, a: &AccountInfo) {
        self.update(AgentKind::Codex, |s| {
            if a.signed_in {
                s.auth_status = AuthStatus::SignedIn;
                s.plan = codex_plan(a);
            } else {
                s.auth_status = AuthStatus::SignedOut;
                s.plan = None;
            }
        });
    }

    /// agy's catalog may name its plan: shown while signed in.
    pub fn on_agy_plan(&self, plan: Option<String>) {
        self.update(AgentKind::Agy, |s| {
            if s.auth_status == AuthStatus::SignedIn && plan.is_some() {
                s.plan = plan;
            }
        });
    }
}


/// A Codex app-server spoken to for a sign-in or sign-out: requests with ids, and the one
/// notification we care about (`account/login/completed`) kept when it comes early.
struct CodexRpc {
    child: Child,
    rx: tokio::sync::mpsc::UnboundedReceiver<Value>,
    completed: Option<(Option<String>, bool)>,
}

fn completed_of(v: &Value) -> Option<(Option<String>, bool)> {
    if v.get("method").and_then(Value::as_str) != Some("account/login/completed") {
        return None;
    }
    let p = v.get("params")?;
    Some((p.get("loginId").and_then(Value::as_str).map(String::from), p.get("success").and_then(Value::as_bool).unwrap_or(false)))
}

impl CodexRpc {
    /// Start the server and do the handshake, within `wait`. None when it cannot be started, does
    /// not answer in time or the future is dropped (the process is then gone and not listed).
    async fn open(spec: &LaunchSpec, live: &Mutex<HashSet<u32>>, wait: Duration) -> Option<CodexRpc> {
        let (program, args) = resolve(spec).ok()?;
        let (child, rx) = Child::spawn(&program, &args, &spec.envs, &crate::private_dir::neutral_dir()?).await.ok()?;
        let listed = child.pid().map(|pid| {
            live.lock().unwrap().insert(pid);
            ListedPid(live, pid)
        });
        let mut me = CodexRpc { child, rx, completed: None };
        let hello = async {
            me.request(1, "initialize", json!({ "clientInfo": { "name": "edgemate", "version": env!("CARGO_PKG_VERSION") }, "capabilities": null })).await?;
            me.child.send(&json!({ "method": "initialized" })).await.ok()
        };
        if tokio::time::timeout(wait, hello).await.ok().flatten().is_none() {
            // `me` is dropped here: its process group is killed, `listed` unlists the pid.
            return None;
        }
        // From now on `close` unlists it.
        if let Some(l) = listed {
            std::mem::forget(l);
        }
        Some(me)
    }

    /// The result of request `id` (None for an error answer or when the process ends).
    async fn request(&mut self, id: u64, method: &str, params: Value) -> Option<Value> {
        self.child.send(&json!({ "id": id, "method": method, "params": params })).await.ok()?;
        loop {
            let v = self.rx.recv().await?;
            if let Some(c) = completed_of(&v) {
                self.completed = Some(c);
                continue;
            }
            if v.get("method").is_none() && v.get("id").and_then(Value::as_u64) == Some(id) {
                return v.get("result").cloned();
            }
        }
    }

    async fn close(self, live: &Mutex<HashSet<u32>>) {
        self.child.kill_and_wait().await;
        if let Some(pid) = self.child.pid() {
            live.lock().unwrap().remove(&pid);
        }
    }
}

/// A pid in the manager's `live` list, removed again when this is dropped.
struct ListedPid<'a>(&'a Mutex<HashSet<u32>>, u32);

impl Drop for ListedPid<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

enum CodexEnd {
    Completed(bool),
    Cancelled,
    TimedOut,
    BadUrl,
    Died,
}

/// Ends a flow's entry however its task ends, and gives its sign-in state.
impl ProviderManager {
    fn auth(&self) -> Auth {
        self.auth.lock().unwrap().clone()
    }

    fn changed(&self, agent: AgentKind) {
        let f = self.hooks.lock().unwrap().changed.clone();
        if let Some(f) = f {
            f(agent);
        }
    }

    /// Start signing in to `agent`. Errors: `busy` (signing out, or Quit), `not_found` (no CLI),
    /// `already_waiting` (a sign-in of this agent is running; it is kept).
    pub fn login(self: &Arc<Self>, agent: AgentKind) -> Result<(), String> {
        if self.closing.load(SeqCst) || self.logging_out.lock().unwrap().contains(&agent) {
            return Err("busy".into());
        }
        let auth = self.auth();
        let spec = match agent {
            AgentKind::Codex => (auth.codex_spec)(),
            _ => (self.oneshot)(agent, OneShot::Login),
        };
        if find_program(&spec.program).is_none() {
            return Err("not_found".into());
        }
        // Held until the flow is registered, so a flow that ends at once finds its entry.
        let mut flows = self.flows.lock().unwrap();
        // Looked at again under the lock a sign-out reads the flows with: it cancels this flow or
        // this call sees the sign-out.
        if self.closing.load(SeqCst) || self.logging_out.lock().unwrap().contains(&agent) {
            return Err("busy".into());
        }
        if flows.contains_key(&agent) {
            return Err("already_waiting".into());
        }
        self.update(agent, |s| s.login = LoginState::Waiting);
        let id = self.next_flow.fetch_add(1, SeqCst);
        let cancel = Arc::new(Notify::new());
        let (me, c2) = (self.clone(), cancel.clone());
        let handle = tauri::async_runtime::spawn(async move {
            let end = match agent {
                AgentKind::Codex => me.codex_login(spec, c2).await,
                _ => me.cli_login(agent, spec, c2).await,
            };
            me.update(agent, |s| s.login = end);
            let mut flows = me.flows.lock().unwrap();
            if flows.get(&agent).is_some_and(|f| f.id == id) {
                flows.remove(&agent);
            }
        });
        flows.insert(agent, Flow { id, cancel, handle });
        Ok(())
    }

    /// Stop waiting for a sign-in (nothing to cancel is fine). Returns once the flow has ended.
    pub async fn cancel_login(&self, agent: AgentKind) -> Result<(), String> {
        let cancel = self.flows.lock().unwrap().get(&agent).map(|f| f.cancel.clone());
        let Some(c) = cancel else { return Ok(()) };
        c.notify_one();
        for _ in 0..300 {
            if !self.flows.lock().unwrap().contains_key(&agent) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok(())
    }

    /// Claude or agy: their sign-in command (stdin null, output dropped; it opens the browser
    /// itself). A quick failure means it needs a terminal.
    async fn cli_login(&self, agent: AgentKind, spec: LaunchSpec, cancel: Arc<Notify>) -> LoginState {
        let auth = self.auth();
        let started = tokio::time::Instant::now();
        let res = tokio::select! {
            r = self.run(&spec, auth.limit, false) => r,
            _ = cancel.notified() => return LoginState::Idle,
        };
        match res {
            OneShotResult::Exit(0) => {
                self.refresh_fresh(agent).await;
                self.changed(agent);
                LoginState::Idle
            }
            OneShotResult::Exit(_) if started.elapsed() < auth.fast_fail => self.in_terminal(agent, &spec, &auth, cancel).await,
            _ => LoginState::Failed,
        }
    }

    /// Run the sign-in command in a terminal and read the sign-in state until it says signed in
    /// (the terminal's own exit code is not trusted).
    async fn in_terminal(&self, agent: AgentKind, spec: &LaunchSpec, auth: &Auth, cancel: Arc<Notify>) -> LoginState {
        let Some(bin) = find_program(&spec.program) else { return LoginState::Failed };
        if !(auth.terminal)(&bin, &spec.args) {
            return LoginState::ManualRequired;
        }
        struct CleanupGuard;
        impl Drop for CleanupGuard {
            fn drop(&mut self) {
                crate::terminal::cleanup_command_files();
            }
        }
        let _cleanup = CleanupGuard;
        let deadline = tokio::time::Instant::now() + auth.limit;
        loop {
            tokio::select! {
                _ = cancel.notified() => return LoginState::Idle,
                _ = tokio::time::sleep(auth.poll) => {}
            }
            if self.read_auth(agent).await.0 == AuthStatus::SignedIn {
                self.refresh_fresh(agent).await;
                self.changed(agent);
                return LoginState::Idle;
            }
            if tokio::time::Instant::now() >= deadline {
                return LoginState::Failed;
            }
        }
    }

    /// Codex: `account/login/start` on an app-server of its own; the `https` URL it names is
    /// opened from here; then wait for `account/login/completed`.
    async fn codex_login(&self, spec: LaunchSpec, cancel: Arc<Notify>) -> LoginState {
        let auth = self.auth();
        // Starting the server is part of the wait: Cancel and the limit also end a server that never answers.
        let opened = tokio::select! {
            r = CodexRpc::open(&spec, &self.live, self.limit.max(Duration::from_secs(1))) => Some(r),
            _ = cancel.notified() => None,
            _ = tokio::time::sleep(auth.limit) => Some(None),
        };
        let mut rpc = match opened {
            None => return LoginState::Idle,
            Some(None) => return LoginState::Failed,
            Some(Some(r)) => r,
        };
        let login_id: Mutex<Option<String>> = Mutex::new(None);
        let work = async {
            let r = rpc.request(2, "account/login/start", json!({ "type": "chatgpt" })).await;
            let Some(r) = r else { return CodexEnd::Died };
            *login_id.lock().unwrap() = r.get("loginId").and_then(Value::as_str).map(String::from);
            // The URL goes to the opener and nowhere else.
            match r.get("authUrl").and_then(Value::as_str).and_then(validate_auth_url) {
                Some(url) => (auth.opener)(&url),
                None => return CodexEnd::BadUrl,
            }
            loop {
                if let Some((_, ok)) = rpc.completed.take() {
                    return CodexEnd::Completed(ok);
                }
                match rpc.rx.recv().await {
                    None => return CodexEnd::Died,
                    Some(v) => rpc.completed = completed_of(&v),
                }
            }
        };
        let end = tokio::select! {
            e = work => e,
            _ = cancel.notified() => CodexEnd::Cancelled,
            _ = tokio::time::sleep(auth.limit) => CodexEnd::TimedOut,
        };
        let id = login_id.lock().unwrap().clone();
        let finished = matches!(end, CodexEnd::Completed(true));
        let (state, account) = match end {
            CodexEnd::Completed(true) => {
                // Same process, nothing else to start: read who is signed in now.
                let acct = tokio::time::timeout(Duration::from_secs(5), rpc.request(3, "account/read", json!({}))).await.ok().flatten();
                (LoginState::Idle, acct.map(|a| account_from(&a)))
            }
            CodexEnd::Completed(false) | CodexEnd::Died => (LoginState::Failed, None),
            other => {
                // Not finished: tell the server so the pending sign-in does not stay open.
                if let Some(id) = id {
                    let _ = tokio::time::timeout(Duration::from_secs(2), rpc.request(4, "account/login/cancel", json!({ "loginId": id }))).await;
                }
                (if matches!(other, CodexEnd::Cancelled) { LoginState::Idle } else { LoginState::Failed }, None)
            }
        };
        rpc.close(&self.live).await;
        if let Some(a) = account {
            self.on_codex_account(&a);
        }
        // Only a finished sign-in changes the account; a cancel does not, and a finished one counts
        // even when reading the account afterwards failed.
        if finished {
            self.changed(AgentKind::Codex);
        }
        state
    }

    /// Sign out of `agent`: sending is blocked and its chats stopped (not stopped in time: `busy`,
    /// nothing changed), then the CLI signs out, then its quota and catalog are erased and sending
    /// is open again. Errors: `busy`, `failed`.
    pub async fn logout(self: &Arc<Self>, agent: AgentKind) -> Result<(), String> {
        if self.closing.load(SeqCst) || !self.logging_out.lock().unwrap().insert(agent) {
            return Err("busy".into());
        }
        let _done = Done(&self.logging_out, agent);
        let mut quit = self.quit.subscribe();
        tokio::select! {
            r = self.logout_steps(agent) => r,
            // Quit: the steps are dropped (their processes die with them; `shutdown` waits for that).
            _ = quit.wait_for(|q| *q) => Err("busy".into()),
        }
    }

    async fn logout_steps(self: &Arc<Self>, agent: AgentKind) -> Result<(), String> {
        // No CLI: nothing to sign out of, and nothing is stopped for it.
        let spec = match agent {
            AgentKind::Codex => (self.auth().codex_spec)(),
            _ => (self.oneshot)(agent, OneShot::Logout),
        };
        if resolve(&spec).is_err() {
            return Err("not_found".into());
        }
        self.cancel_login(agent).await?;
        let auth = self.auth();
        self.update(agent, |s| s.login = LoginState::LoggingOut);
        if let Some(c) = &auth.control {
            if !c.stop(agent).await {
                self.update(agent, |s| s.login = LoginState::Idle);
                return Err("busy".into());
            }
        }
        let signed_out = match agent {
            AgentKind::Codex => match CodexRpc::open(&(auth.codex_spec)(), &self.live, self.limit.max(Duration::from_secs(1))).await {
                Some(mut rpc) => {
                    let ok = tokio::time::timeout(self.limit.max(Duration::from_secs(5)), rpc.request(2, "account/logout", Value::Null)).await.ok().flatten().is_some();
                    rpc.close(&self.live).await;
                    ok
                }
                None => false,
            },
            _ => matches!(self.run(&(self.oneshot)(agent, OneShot::Logout), self.limit.max(Duration::from_secs(5)), false).await, OneShotResult::Exit(0)),
        };
        if signed_out {
            if let Some(c) = &auth.control {
                c.clear(agent).await;
            }
        }
        if let Some(c) = &auth.control {
            c.resume(agent);
        }
        self.update(agent, |s| s.login = if signed_out { LoginState::Idle } else { LoginState::Failed });
        if agent == AgentKind::Codex && signed_out {
            self.on_codex_account(&AccountInfo { signed_in: false, kind: None, plan_type: None });
        } else {
            self.refresh_fresh(agent).await;
        }
        // Only a finished sign-out changes the account (a failed one keeps everything of it).
        if signed_out {
            self.changed(agent);
        }
        if signed_out { Ok(()) } else { Err("failed".into()) }
    }

    /// Quit: no sign-in or sign-out starts; running ones are stopped and their processes are gone
    /// when this returns.
    pub async fn shutdown(&self) {
        self.closing.store(true, SeqCst);
        let _ = self.quit.send(true);
        let flows: Vec<Flow> = self.flows.lock().unwrap().drain().map(|(_, f)| f).collect();
        for f in &flows {
            f.handle.abort();
        }
        for f in flows {
            let _ = f.handle.await;
        }
        let pids: Vec<u32> = self.live.lock().unwrap().drain().collect();
        for _ in 0..100 {
            if !pids.iter().any(|p| crate::agent::process::process_running(*p)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// Clears an agent's "refreshing" mark however its refresh ends.
struct Done<'a>(&'a Mutex<HashSet<AgentKind>>, AgentKind);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn version_is_the_first_dotted_number() {
        assert_eq!(parse_version("2.1.346 (Claude Code)").as_deref(), Some("2.1.346"));
        assert_eq!(parse_version("codex-cli 0.177.4").as_deref(), Some("0.177.4"));
        assert_eq!(parse_version("1.5.30").as_deref(), Some("1.5.30"));
        assert_eq!(parse_version("1.5.30\n9.9.9").as_deref(), Some("1.5.30"), "the first line only");
        assert_eq!(parse_version("v10.20.30-beta").as_deref(), Some("10.20.30"));
        assert_eq!(parse_version("garbage"), None);
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("no number\n1.2.3"), None, "later lines are not read");
    }

    #[test]
    fn claude_account_maps_plan_codes() {
        assert_eq!(claude_account(&json!({"loggedIn": true, "subscriptionType": "team"})), Some((true, Some("team".into()))));
        assert_eq!(claude_account(&json!({"loggedIn": true, "subscriptionType": null, "authMethod": "apiKey"})), Some((true, Some("api_key".into()))));
        assert_eq!(claude_account(&json!({"loggedIn": true, "authMethod": "bedrock"})), Some((true, Some("bedrock".into()))));
        assert_eq!(claude_account(&json!({"loggedIn": true, "authMethod": "gcp"})), Some((true, Some("gcp".into()))));
        assert_eq!(claude_account(&json!({"loggedIn": true, "authMethod": "claude.ai"})), Some((true, None)));
        assert_eq!(claude_account(&json!({"loggedIn": false, "subscriptionType": "team"})), Some((false, None)));
        assert_eq!(claude_account(&json!({"loggedIn": false})), Some((false, None)));
        assert_eq!(claude_account(&json!({"hello": 1})), None, "no loggedIn: not understood");
        assert_eq!(claude_account(&json!("text")), None);
    }

    #[test]
    fn auth_url_accepts_only_https() {
        assert_eq!(validate_auth_url("https://auth.example/oauth?a=1&b=2#x").as_deref(), Some("https://auth.example/oauth?a=1&b=2#x"));
        assert_eq!(validate_auth_url("HTTPS://auth.example/x").as_deref(), Some("HTTPS://auth.example/x"));
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "http://auth.example/x",
            "HTTPS ://x",
            "https://a.example/x\ny",
            "https://a.example/x y",
            " https://a.example/",
            "https://a.example/\u{7}",
            "https://",
            "https:///path",
            "ftp://a.example",
            "data:text/html,hi",
            "",
        ] {
            assert_eq!(validate_auth_url(bad), None, "{bad:?}");
        }
    }
}
