//! What the Settings page shows about each CLI: version, sign-in state, account kind.
//!
//! Only exit codes and the fields named here are read: `claude auth status` gives `loggedIn`,
//! `authMethod` and `subscriptionType` (its email and organization are never kept), `agy login
//! --status` gives an exit code, Codex's state arrives with its account probe (`CodexExtras`).
//! Nothing a CLI prints is logged or forwarded. One-shot commands run outside `MAX_LIVE` (they hold
//! no `probe_permit`), in their own process group, and are cut off after a few seconds.
use crate::agent::catalog::AccountInfo;
use crate::agent::launch::{resolve, LaunchSpec};
use crate::config::AgentKind;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncReadExt;

/// A one-shot command is cut off after this long.
pub const ONESHOT_LIMIT: Duration = Duration::from_secs(5);
/// A Codex status that has not arrived by now is shown as unknown (it may still arrive later).
pub const CODEX_WAIT: Duration = Duration::from_secs(25);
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
    LaunchSpec { kind, program: program.into(), args: args.iter().map(|s| s.to_string()).collect(), envs: vec![] }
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
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        crate::agent::jsonl::kill_group(self.0);
    }
}

/// Run `spec` to its end (or `timeout`). stdin is closed, stderr discarded, stdout read only when
/// `want_stdout`; the command leads its own process group, which is killed when it ends or is
/// dropped. Nothing it prints is logged.
pub async fn run_oneshot(spec: &LaunchSpec, timeout: Duration, want_stdout: bool) -> OneShotResult {
    let Ok((program, args)) = resolve(spec) else { return OneShotResult::NotFound };
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .envs(spec.envs.iter().map(|(k, v)| (k, v)))
        .stdin(std::process::Stdio::null())
        .stdout(if want_stdout { std::process::Stdio::piped() } else { std::process::Stdio::null() })
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let Ok(mut child) = cmd.spawn() else { return OneShotResult::Failed };
    let _group = Group(child.id());
    let stdout = child.stdout.take();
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
    match tokio::time::timeout(timeout, work).await {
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
}

pub struct ProviderManager {
    oneshot: OneShotFor,
    limit: Duration,
    codex_wait: Duration,
    state: Mutex<HashMap<AgentKind, ProviderStatus>>,
    hooks: Mutex<Hooks>,
    refreshing: Mutex<HashSet<AgentKind>>,
}

impl ProviderManager {
    pub fn new(oneshot: OneShotFor) -> Arc<Self> {
        Self::with_limits(oneshot, ONESHOT_LIMIT, CODEX_WAIT)
    }

    pub fn with_limits(oneshot: OneShotFor, limit: Duration, codex_wait: Duration) -> Arc<Self> {
        let state = [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude].into_iter().map(|a| (a, ProviderStatus::new(a))).collect();
        Arc::new(Self { oneshot, limit, codex_wait, state: Mutex::new(state), hooks: Mutex::default(), refreshing: Mutex::default() })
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
        let _done = Done(&self.refreshing, agent);
        self.update(agent, |s| s.auth_status = AuthStatus::Loading);
        match agent {
            AgentKind::Codex => self.refresh_codex().await,
            _ => self.refresh_cli(agent).await,
        }
    }

    async fn refresh_cli(&self, agent: AgentKind) -> ProviderStatus {
        let version = async {
            match run_oneshot(&(self.oneshot)(agent, OneShot::Version), self.limit, true).await {
                OneShotResult::Stdout(s) => parse_version(&s),
                _ => None,
            }
        };
        let auth = async {
            let spec = (self.oneshot)(agent, OneShot::AuthStatus);
            match agent {
                AgentKind::Claude => match run_oneshot(&spec, self.limit, true).await {
                    OneShotResult::Stdout(s) => match serde_json::from_str::<Value>(s.trim()).ok().and_then(|v| claude_account(&v)) {
                        Some((true, plan)) => (AuthStatus::SignedIn, plan),
                        Some((false, _)) => (AuthStatus::SignedOut, None),
                        None => (AuthStatus::Unknown, None),
                    },
                    OneShotResult::NotFound => (AuthStatus::NotFound, None),
                    _ => (AuthStatus::Unknown, None),
                },
                _ => match run_oneshot(&spec, self.limit, false).await {
                    OneShotResult::Exit(0) => (AuthStatus::SignedIn, None),
                    OneShotResult::Exit(1) => (AuthStatus::SignedOut, None),
                    OneShotResult::NotFound => (AuthStatus::NotFound, None),
                    _ => (AuthStatus::Unknown, None),
                },
            }
        };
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

    async fn refresh_codex(&self) -> ProviderStatus {
        let spec = (self.oneshot)(AgentKind::Codex, OneShot::Version);
        let version = match run_oneshot(&spec, self.limit, true).await {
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
        while self.status(AgentKind::Codex).auth_status == AuthStatus::Loading && tokio::time::Instant::now() < deadline {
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
}
