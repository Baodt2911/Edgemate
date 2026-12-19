use edgemate_lib::agent::catalog::AccountInfo;
use edgemate_lib::agent::launch::LaunchSpec;
use edgemate_lib::config::AgentKind;
use edgemate_lib::agent::catalog::{Catalog, CatalogStatus, CatalogStore};
use edgemate_lib::agent::manager::{Reject, SessionManager};
use edgemate_lib::agent::Prompt;
use edgemate_lib::provider::{AgentControl, AuthStatus, Hooks, LoginState, OneShot, OneShotFor, ProviderManager, ProviderStatus};
use edgemate_lib::quota::{QuotaState, QuotaStore};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The limit for a CLI that hangs on purpose. It must leave the fake CLI time to start and log its
/// pid (and a non-hanging call time to answer) on a loaded machine, where starting a fresh .exe
/// can take more than 500 ms; the tests then fail with "no pid logged" or a wrong status.
const HANG_LIMIT: Duration = Duration::from_secs(2);

fn fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-cli.mjs").display().to_string()
}

/// Every one-shot command runs the fake CLI with the same arguments the real one would get.
fn fake(envs: &[(&str, String)]) -> OneShotFor {
    let envs: Vec<(String, String)> = envs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    Arc::new(move |kind, what| {
        let args: &[&str] = match (kind, what) {
            (_, OneShot::Version) => &["--version"],
            (AgentKind::Claude, OneShot::AuthStatus) => &["auth", "status"],
            (AgentKind::Agy, OneShot::AuthStatus) => &["login", "--status"],
            (AgentKind::Claude, OneShot::Login) => &["auth", "login", "--claudeai"],
            (AgentKind::Claude, OneShot::Logout) => &["auth", "logout"],
            (AgentKind::Agy, OneShot::Login) => &["login"],
            (AgentKind::Agy, OneShot::Logout) => &["logout"],
            _ => &["unused"],
        };
        let mut a = vec![fixture()];
        a.extend(args.iter().map(|s| s.to_string()));
        LaunchSpec { permission: Default::default(), kind, program: "node".into(), args: a, envs: envs.clone() }
    })
}

fn missing() -> OneShotFor {
    Arc::new(|kind, _| LaunchSpec { permission: Default::default(), kind, program: "cli-does-not-exist".into(), args: vec![], envs: vec![] })
}

const LIMIT: Duration = Duration::from_secs(5);

fn manager(f: OneShotFor, limit: Duration) -> (Arc<ProviderManager>, Arc<Mutex<Vec<ProviderStatus>>>) {
    let pm = ProviderManager::with_limits(f, limit, Duration::from_millis(400));
    let events: Arc<Mutex<Vec<ProviderStatus>>> = Default::default();
    let e = events.clone();
    pm.set_hooks(Hooks { emit: Some(Arc::new(move |s: &ProviderStatus| e.lock().unwrap().push(s.clone()))), ..Default::default() });
    (pm, events)
}

#[tokio::test]
async fn claude_status_reads_only_the_named_fields() {
    let (pm, events) = manager(fake(&[]), LIMIT);
    let st = pm.refresh_now(AgentKind::Claude).await;
    assert_eq!(st.auth_status, AuthStatus::SignedIn);
    assert_eq!((st.version.as_deref(), st.plan.as_deref(), st.login), (Some("2.1.346"), Some("team"), LoginState::Idle));
    let all = format!("{}{}", serde_json::to_string(&st).unwrap(), serde_json::to_string(&*events.lock().unwrap()).unwrap());
    for secret in ["someone@example.com", "Secret Org", "org-123", "firstParty"] {
        assert!(!all.contains(secret), "{secret} leaked: {all}");
    }
    assert_eq!(pm.status(AgentKind::Claude), st, "stored too");
}

#[tokio::test]
async fn claude_signed_out_and_api_key() {
    let (pm, _) = manager(fake(&[("FAKE_AUTH_OUT", r#"{"loggedIn":false}"#.into()), ("FAKE_AUTH_EXIT", "1".into())]), LIMIT);
    let st = pm.refresh_now(AgentKind::Claude).await;
    assert_eq!((st.auth_status, st.plan), (AuthStatus::SignedOut, None));
    let (pm, _) = manager(fake(&[("FAKE_AUTH_OUT", r#"{"loggedIn":true,"authMethod":"apiKey","subscriptionType":null}"#.into())]), LIMIT);
    let st = pm.refresh_now(AgentKind::Claude).await;
    assert_eq!((st.auth_status, st.plan.as_deref()), (AuthStatus::SignedIn, Some("api_key")));
}

#[tokio::test]
async fn agy_status_is_exit_code_only() {
    for (code, want) in [("0", AuthStatus::SignedIn), ("1", AuthStatus::SignedOut), ("7", AuthStatus::Unknown)] {
        let (pm, events) = manager(fake(&[("FAKE_STATUS_EXIT", code.into())]), LIMIT);
        let st = pm.refresh_now(AgentKind::Agy).await;
        assert_eq!(st.auth_status, want, "exit {code}");
        let all = serde_json::to_string(&*events.lock().unwrap()).unwrap();
        assert!(!all.contains("someone@") && !all.contains("Secret Org") && !all.contains("abc123"), "{all}");
        assert_eq!(st.plan, None, "no plan source: not shown");
    }
}

#[tokio::test]
async fn agy_plan_comes_from_the_catalog() {
    let (pm, _) = manager(fake(&[]), LIMIT);
    pm.set_hooks(Hooks { plan_of: Some(Arc::new(|a| (a == AgentKind::Agy).then(|| "Google AI Pro".to_string()))), ..Default::default() });
    let st = pm.refresh_now(AgentKind::Agy).await;
    assert_eq!((st.auth_status, st.plan.as_deref()), (AuthStatus::SignedIn, Some("Google AI Pro")));
    // Signed out: no plan of the old account.
    let (pm, _) = manager(fake(&[("FAKE_STATUS_EXIT", "1".into())]), LIMIT);
    pm.set_hooks(Hooks { plan_of: Some(Arc::new(|_| Some("Google AI Pro".to_string()))), ..Default::default() });
    assert_eq!(pm.refresh_now(AgentKind::Agy).await.plan, None);
}

#[tokio::test]
async fn version_timeout_does_not_block_status() {
    let (pm, _) = manager(fake(&[("FAKE_HANG_VERSION", "1".into())]), HANG_LIMIT);
    let t = Instant::now();
    let st = pm.refresh_now(AgentKind::Claude).await;
    assert!(t.elapsed() < Duration::from_secs(4), "took {:?}", t.elapsed());
    assert_eq!((st.auth_status, st.version), (AuthStatus::SignedIn, None));
}

#[tokio::test]
async fn hung_status_is_unknown_not_blocking() {
    let (pm, _) = manager(fake(&[("FAKE_HANG_STATUS", "1".into())]), HANG_LIMIT);
    let st = pm.refresh_now(AgentKind::Claude).await;
    assert_eq!((st.auth_status, st.version.as_deref()), (AuthStatus::Unknown, Some("2.1.346")));
}

#[tokio::test]
async fn missing_cli_is_not_found() {
    let (pm, _) = manager(missing(), LIMIT);
    for a in [AgentKind::Claude, AgentKind::Agy, AgentKind::Codex] {
        let st = pm.refresh_now(a).await;
        assert_eq!((st.auth_status, st.version, st.plan), (AuthStatus::NotFound, None, None), "{a:?}");
    }
}

#[tokio::test]
async fn garbage_output_is_unknown() {
    let (pm, _) = manager(fake(&[("FAKE_AUTH_OUT", "<html>nope</html>".into()), ("FAKE_VERSION_OUT", "what".into())]), LIMIT);
    let st = pm.refresh_now(AgentKind::Claude).await;
    assert_eq!((st.auth_status, st.version, st.plan), (AuthStatus::Unknown, None, None));
}

#[tokio::test]
async fn codex_status_comes_from_account_probe() {
    let (pm, events) = manager(fake(&[("FAKE_VERSION_OUT", "codex-cli 0.177.4".into())]), LIMIT);
    let asked = Arc::new(AtomicUsize::new(0));
    let (a2, pm2) = (asked.clone(), pm.clone());
    // The probe answers a moment after it was asked, like the real one.
    pm.set_hooks(Hooks {
        probe_codex: Some(Arc::new(move || {
            a2.fetch_add(1, SeqCst);
            let pm = pm2.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                pm.on_codex_account(&AccountInfo { signed_in: true, kind: Some("chatgpt".into()), plan_type: Some("pro".into()) });
            });
        })),
        ..Default::default()
    });
    let st = pm.refresh_now(AgentKind::Codex).await;
    assert_eq!(asked.load(SeqCst), 1, "one probe, no one-shot status command");
    assert_eq!((st.auth_status, st.plan.as_deref(), st.version.as_deref()), (AuthStatus::SignedIn, Some("pro"), Some("0.177.4")));
    assert!(events.lock().unwrap().iter().any(|e| e.agent == AgentKind::Codex && e.auth_status == AuthStatus::Loading), "loading is announced first");
    // Other kinds of login, and a signed-out answer.
    for (kind, plan, want) in [("apiKey", None, Some("api_key")), ("amazonBedrock", None, Some("bedrock")), ("gcp", None, Some("gcp")), ("chatgpt", None, None)] {
        pm.on_codex_account(&AccountInfo { signed_in: true, kind: Some(kind.into()), plan_type: plan });
        assert_eq!(pm.status(AgentKind::Codex).plan.as_deref(), want, "{kind}");
    }
    pm.on_codex_account(&AccountInfo { signed_in: false, kind: None, plan_type: None });
    let st = pm.status(AgentKind::Codex);
    assert_eq!((st.auth_status, st.plan), (AuthStatus::SignedOut, None));
}

#[tokio::test]
async fn codex_without_an_answer_becomes_unknown() {
    let (pm, _) = manager(fake(&[]), LIMIT);
    pm.set_hooks(Hooks { probe_codex: Some(Arc::new(|| {})), ..Default::default() });
    let st = pm.refresh_now(AgentKind::Codex).await;
    assert_eq!(st.auth_status, AuthStatus::Unknown, "not left loading forever");
    // A late answer still lands.
    pm.on_codex_account(&AccountInfo { signed_in: true, kind: Some("chatgpt".into()), plan_type: None });
    assert_eq!(pm.status(AgentKind::Codex).auth_status, AuthStatus::SignedIn);
}

#[tokio::test]
async fn status_events_carry_no_personal_fields() {
    let (pm, events) = manager(fake(&[]), LIMIT);
    for a in [AgentKind::Claude, AgentKind::Agy, AgentKind::Codex] {
        pm.refresh_now(a).await;
    }
    let evs = events.lock().unwrap().clone();
    assert!(!evs.is_empty());
    for e in &evs {
        let v = serde_json::to_value(e).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["agent", "auth_status", "login", "plan", "version"]);
    }
    let text = serde_json::to_string(&evs).unwrap();
    for secret in ["example.com", "Secret", "org-123", "abc123", "token"] {
        assert!(!text.contains(secret), "{secret}: {text}");
    }
    // Statuses are announced only when they change.
    let before = events.lock().unwrap().len();
    pm.refresh_now(AgentKind::Agy).await;
    let after = events.lock().unwrap().len();
    assert!(after - before <= 2, "loading, then the result at most: {}", after - before);
}

#[tokio::test]
async fn one_refresh_per_agent_at_a_time() {
    let log = tempfile::NamedTempFile::new().unwrap();
    let (pm, _) = manager(fake(&[("FAKE_LOG", log.path().display().to_string())]), LIMIT);
    let (a, b) = tokio::join!(pm.refresh_now(AgentKind::Claude), pm.refresh_now(AgentKind::Claude));
    let _ = (a, b);
    let runs = std::fs::read_to_string(log.path()).unwrap().lines().filter(|l| l.starts_with("pid:")).count();
    assert_eq!(runs, 2, "one version and one status run, not four");
}

// ---- sign in and out ----

fn fixture_of(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name).display().to_string()
}

fn codex_spec(envs: &[(&str, String)]) -> Arc<dyn Fn() -> LaunchSpec + Send + Sync> {
    let envs: Vec<(String, String)> = envs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    Arc::new(move || LaunchSpec { permission: Default::default(), kind: AgentKind::Codex, program: "node".into(), args: vec![fixture_of("fake-codex.mjs")], envs: envs.clone() })
}

/// A state file the fakes share ("in" / "out").
fn state_file(initial: &str) -> tempfile::NamedTempFile {
    let f = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f.path(), initial).unwrap();
    f
}

fn st(f: &tempfile::NamedTempFile) -> (&'static str, String) {
    ("FAKE_STATE", f.path().display().to_string())
}

fn lg(f: &tempfile::NamedTempFile) -> (&'static str, String) {
    ("FAKE_LOG", f.path().display().to_string())
}

fn logged(f: &tempfile::NamedTempFile) -> String {
    std::fs::read_to_string(f.path()).unwrap_or_default()
}

async fn until(what: &str, mut cond: impl FnMut() -> bool) {
    for _ in 0..400 {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

type Opened = Arc<Mutex<Vec<String>>>;

/// A manager whose Codex sign-in runs the fake app-server and whose browser is recorded.
fn login_manager(oneshot: OneShotFor, codex_envs: &[(&str, String)]) -> (Arc<ProviderManager>, Opened, Arc<Mutex<Vec<ProviderStatus>>>) {
    let (pm, events) = manager(oneshot, LIMIT);
    let opened: Opened = Default::default();
    let o = opened.clone();
    let pm = pm
        .with_opener(Arc::new(move |u: &str| o.lock().unwrap().push(u.to_string())))
        .with_codex_spec(codex_spec(codex_envs))
        .with_login_timing(Duration::from_secs(30), Duration::from_secs(10), Duration::from_millis(50));
    (pm, opened, events)
}

fn login_of(pm: &ProviderManager, a: AgentKind) -> LoginState {
    pm.status(a).login
}

#[tokio::test]
async fn codex_login_opens_https_auth_url_from_rust_only() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, opened, events) = login_manager(fake(&[]), &[st(&state), lg(&log), ("FAKE_LOGIN_DONE_MS", "300".into())]);
    pm.login(AgentKind::Codex).unwrap();
    assert_eq!(login_of(&pm, AgentKind::Codex), LoginState::Waiting, "waiting at once");
    until("signed in", || pm.status(AgentKind::Codex).auth_status == AuthStatus::SignedIn && login_of(&pm, AgentKind::Codex) == LoginState::Idle).await;
    assert_eq!(*opened.lock().unwrap(), ["https://auth.example/oauth?state=secret-state"]);
    assert!(logged(&log).contains(r#"login-start:{"type":"chatgpt"}"#), "{}", logged(&log));
    assert_eq!(pm.status(AgentKind::Codex).plan.as_deref(), Some("pro"), "the account is read before the process ends");
    let text = serde_json::to_string(&*events.lock().unwrap()).unwrap();
    for secret in ["auth.example", "secret-state", "login-1", "someone@example.com"] {
        assert!(!text.contains(secret), "{secret} reached an event: {text}");
    }
}

#[tokio::test]
async fn codex_login_rejects_non_https_url() {
    for url in ["http://auth.example/x", "file:///etc/passwd", "javascript:alert(1)"] {
        let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
        let (pm, opened, _) = login_manager(fake(&[]), &[st(&state), lg(&log), ("FAKE_AUTH_URL", url.into())]);
        pm.login(AgentKind::Codex).unwrap();
        until("failed", || login_of(&pm, AgentKind::Codex) == LoginState::Failed).await;
        assert!(opened.lock().unwrap().is_empty(), "{url} was opened");
        // The pending sign-in is cancelled on the server, and a new one may start.
        until("cancel sent", || logged(&log).contains("login-cancel:")).await;
        assert!(pm.login(AgentKind::Codex).is_ok());
        pm.shutdown().await;
    }
}

#[tokio::test]
async fn login_completed_updates_status() {
    // A refusal in the browser: failed, still signed out.
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, _, _) = login_manager(fake(&[]), &[st(&state), lg(&log), ("FAKE_LOGIN_DONE_MS", "100".into()), ("FAKE_LOGIN_OK", "0".into())]);
    pm.login(AgentKind::Codex).unwrap();
    until("failed", || login_of(&pm, AgentKind::Codex) == LoginState::Failed).await;
    assert_ne!(pm.status(AgentKind::Codex).auth_status, AuthStatus::SignedIn);
    // The same manager can try again.
    assert!(pm.login(AgentKind::Codex).is_ok());
    pm.shutdown().await;
}

#[tokio::test]
async fn second_login_returns_already_waiting() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, opened, _) = login_manager(fake(&[]), &[st(&state), lg(&log)]);
    pm.login(AgentKind::Codex).unwrap();
    until("url opened", || !opened.lock().unwrap().is_empty()).await;
    assert_eq!(pm.login(AgentKind::Codex), Err("already_waiting".to_string()));
    assert_eq!(login_of(&pm, AgentKind::Codex), LoginState::Waiting, "the first flow is kept");
    assert_eq!(logged(&log).matches("login-start:").count(), 1);
    pm.shutdown().await;
}

#[tokio::test]
async fn cancel_login_sends_account_login_cancel() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, opened, _) = login_manager(fake(&[]), &[st(&state), lg(&log)]);
    pm.login(AgentKind::Codex).unwrap();
    until("url opened", || !opened.lock().unwrap().is_empty()).await;
    pm.cancel_login(AgentKind::Codex).await.unwrap();
    assert!(logged(&log).contains(r#"login-cancel:{"loginId":"login-1"}"#), "{}", logged(&log));
    assert_eq!(login_of(&pm, AgentKind::Codex), LoginState::Idle);
    // Cancelling nothing is fine, and sign-in can start again.
    pm.cancel_login(AgentKind::Codex).await.unwrap();
    assert!(pm.login(AgentKind::Codex).is_ok());
    pm.shutdown().await;
}

#[tokio::test]
async fn login_times_out_after_the_limit() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, _, _) = login_manager(fake(&[]), &[st(&state), lg(&log)]);
    let pm = pm.with_login_timing(Duration::from_millis(700), Duration::from_secs(10), Duration::from_millis(50));
    pm.login(AgentKind::Codex).unwrap();
    until("failed", || login_of(&pm, AgentKind::Codex) == LoginState::Failed).await;
    assert!(logged(&log).contains("login-cancel:"), "the pending sign-in is cancelled: {}", logged(&log));
    let pid: u32 = logged(&log).lines().find(|l| l.starts_with("pid:")).unwrap()[4..].trim().parse().unwrap();
    until("process gone", || !edgemate_lib::agent::process::process_running(pid)).await;
}

#[tokio::test]
async fn claude_login_exit_zero_rereads_status() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, opened, _) = login_manager(fake(&[st(&state), lg(&log)]), &[]);
    assert_eq!(pm.refresh_now(AgentKind::Claude).await.auth_status, AuthStatus::SignedOut);
    pm.login(AgentKind::Claude).unwrap();
    until("signed in", || pm.status(AgentKind::Claude).auth_status == AuthStatus::SignedIn && login_of(&pm, AgentKind::Claude) == LoginState::Idle).await;
    assert!(logged(&log).contains(r#"argv:["#) && logged(&log).contains("login:auth login --claudeai"), "{}", logged(&log));
    assert!(opened.lock().unwrap().is_empty(), "the CLI opens its own browser");
    assert_eq!(pm.status(AgentKind::Claude).plan.as_deref(), Some("team"));
    // agy too: exit code only.
    let (pm, _, _) = login_manager(fake(&[("FAKE_STATE", state.path().display().to_string())]), &[]);
    std::fs::write(state.path(), "out").unwrap();
    pm.login(AgentKind::Agy).unwrap();
    until("agy signed in", || pm.status(AgentKind::Agy).auth_status == AuthStatus::SignedIn && login_of(&pm, AgentKind::Agy) == LoginState::Idle).await;
}

#[tokio::test]
async fn claude_login_fast_failure_opens_terminal_and_polls_status() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, _, _) = login_manager(fake(&[st(&state), lg(&log), ("FAKE_LOGIN_EXIT", "1".into())]), &[]);
    let launched: Arc<Mutex<Vec<(PathBuf, Vec<String>)>>> = Default::default();
    let (l2, path) = (launched.clone(), state.path().to_path_buf());
    let pm = pm.with_terminal(Arc::new(move |bin: &std::path::Path, args: &[String]| {
        l2.lock().unwrap().push((bin.to_path_buf(), args.to_vec()));
        // The user signs in in the terminal a moment later.
        let p = path.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(p, "in").unwrap();
        });
        true
    }));
    pm.login(AgentKind::Claude).unwrap();
    until("terminal", || !launched.lock().unwrap().is_empty()).await;
    assert_eq!(login_of(&pm, AgentKind::Claude), LoginState::Waiting, "still waiting while the terminal is open");
    until("signed in", || pm.status(AgentKind::Claude).auth_status == AuthStatus::SignedIn && login_of(&pm, AgentKind::Claude) == LoginState::Idle).await;
    let (bin, args) = launched.lock().unwrap()[0].clone();
    // `file_stem`: the program is `node.exe` on Windows.
    assert!(bin.is_absolute() && bin.file_stem().is_some_and(|n| n == "node"), "{bin:?}");
    assert_eq!(&args[1..], ["auth", "login", "--claudeai"], "the same command runs in the terminal");
}

#[tokio::test]
async fn no_terminal_gives_manual_required() {
    let (state, _log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, _, _) = login_manager(fake(&[st(&state), ("FAKE_LOGIN_EXIT", "1".into())]), &[]);
    let pm = pm.with_terminal(Arc::new(|_: &std::path::Path, _: &[String]| false));
    pm.login(AgentKind::Claude).unwrap();
    until("manual", || login_of(&pm, AgentKind::Claude) == LoginState::ManualRequired).await;
    // Not waiting any more: another try is allowed.
    assert!(pm.login(AgentKind::Claude).is_ok());
    pm.shutdown().await;
}

#[tokio::test]
async fn a_slow_failure_is_failed_not_a_terminal() {
    let (state, _log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, _, _) = login_manager(fake(&[st(&state), ("FAKE_LOGIN_EXIT", "1".into()), ("FAKE_DELAY", "400".into())]), &[]);
    let pm = pm.with_login_timing(Duration::from_secs(30), Duration::from_millis(100), Duration::from_millis(50));
    let called = Arc::new(Mutex::new(0));
    let c = called.clone();
    let pm = pm.with_terminal(Arc::new(move |_: &std::path::Path, _: &[String]| {
        *c.lock().unwrap() += 1;
        true
    }));
    pm.login(AgentKind::Claude).unwrap();
    until("failed", || login_of(&pm, AgentKind::Claude) == LoginState::Failed).await;
    assert_eq!(*called.lock().unwrap(), 0);
}

#[tokio::test]
async fn login_for_a_missing_cli_is_not_found() {
    let (pm, _, _) = login_manager(missing(), &[]);
    assert_eq!(pm.login(AgentKind::Claude), Err("not_found".to_string()));
    assert_eq!(pm.login(AgentKind::Agy), Err("not_found".to_string()));
    let pm = pm.with_codex_spec(Arc::new(|| LaunchSpec { permission: Default::default(), kind: AgentKind::Codex, program: "cli-does-not-exist".into(), args: vec![], envs: vec![] }));
    assert_eq!(pm.login(AgentKind::Codex), Err("not_found".to_string()));
    assert_eq!(login_of(&pm, AgentKind::Codex), LoginState::Idle);
}

struct World {
    mgr: Arc<SessionManager>,
    catalogs: Arc<CatalogStore>,
    quotas: Arc<QuotaStore>,
    cleared: Arc<Mutex<Vec<AgentKind>>>,
    _dir: tempfile::TempDir,
}

/// The fake chat process of each agent.
fn chat_of(kind: AgentKind) -> LaunchSpec {
    let file = match kind {
        AgentKind::Agy => "fake-acp-agent.mjs",
        AgentKind::Codex => "fake-codex.mjs",
        AgentKind::Claude => "fake-claude.mjs",
    };
    LaunchSpec { permission: Default::default(), kind, program: "node".into(), args: vec![fixture_of(file)], envs: vec![] }
}

fn world(chat_envs: Vec<(String, String)>, stop_wait: Option<Duration>) -> (World, Arc<AgentControl>) {
    let dir = tempfile::tempdir().unwrap();
    let mgr = Arc::new(
        SessionManager::new(move |kind| {
            let mut s = chat_of(kind);
            s.envs = chat_envs.clone();
            s
        })
        .with_cancel_grace(Duration::from_millis(300)),
    );
    let catalogs = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1_000));
    let quotas = Arc::new(QuotaStore::new(dir.path().to_path_buf()));
    let hub = edgemate_lib::agent::probe::ProbeHub::new(Arc::new(|| None), catalogs.clone());
    let cleared: Arc<Mutex<Vec<AgentKind>>> = Default::default();
    let c2 = cleared.clone();
    let ctl = Arc::new(AgentControl { mgr: mgr.clone(), hub, catalogs: catalogs.clone(), quotas: quotas.clone(), stop_wait, on_cleared: Arc::new(move |a| c2.lock().unwrap().push(a)) });
    (World { mgr, catalogs, quotas, cleared, _dir: dir }, ctl)
}

fn some_quota(agent: AgentKind) -> QuotaState {
    let mut q = QuotaState::empty(agent);
    q.plan = Some("team".into());
    q
}

#[tokio::test]
async fn logout_stops_chats_clears_quota_and_catalog() {
    let (state, log) = (state_file("in"), tempfile::NamedTempFile::new().unwrap());
    let (w, ctl) = world(vec![], None);
    let (pm, _, events) = login_manager(fake(&[st(&state), lg(&log), ("FAKE_DELAY", "400".into())]), &[]);
    pm.set_control(ctl);
    for a in [AgentKind::Claude, AgentKind::Agy] {
        w.quotas.put(some_quota(a));
        w.catalogs.put(Catalog { fetched_at: 1_000, ..Catalog::empty(a, CatalogStatus::Ready) });
    }
    // One idle chat on each agent.
    for (conv, a) in [("c1", AgentKind::Claude), ("c2", AgentKind::Agy)] {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        w.mgr.send(conv, a, std::env::temp_dir(), "hi".into(), tx).await;
    }
    assert_eq!(w.mgr.live().await, 2);
    pm.refresh_now(AgentKind::Claude).await;
    let pm2 = pm.clone();
    let out = tokio::spawn(async move { pm2.logout(AgentKind::Claude).await });
    until("logging out", || login_of(&pm, AgentKind::Claude) == LoginState::LoggingOut).await;
    // Meanwhile: no new send for Claude (and a second sign-in is refused), but agy is free.
    assert_eq!(w.mgr.reserve_for("c9", AgentKind::Claude), Err(Reject::Busy));
    assert_eq!(pm.login(AgentKind::Claude), Err("busy".to_string()));
    assert!(w.mgr.reserve_for("c9", AgentKind::Agy).is_ok());
    out.await.unwrap().unwrap();
    // The chat of Claude is gone, agy's stays; quota and catalog of Claude only are gone.
    assert_eq!(w.mgr.live().await, 1);
    assert_eq!(w.quotas.get(AgentKind::Claude, 0).plan, None);
    assert_eq!(w.quotas.get(AgentKind::Agy, 0).plan, some_quota(AgentKind::Agy).plan, "signing Claude out keeps agy's quota");
    assert_eq!(w.catalogs.get(AgentKind::Claude, "").0.status, CatalogStatus::Loading);
    assert_eq!(w.catalogs.get(AgentKind::Agy, "").0.status, CatalogStatus::Ready);
    assert_eq!(*w.cleared.lock().unwrap(), [AgentKind::Claude], "the dock hears of the empty quota");
    assert!(logged(&log).contains("logout:auth logout"));
    // Sending is open again, and the status is read again.
    assert!(w.mgr.reserve_for("c1", AgentKind::Claude).is_ok());
    let s = pm.status(AgentKind::Claude);
    assert_eq!((s.auth_status, s.login, s.plan), (AuthStatus::SignedOut, LoginState::Idle, None));
    assert!(events.lock().unwrap().iter().any(|e| e.login == LoginState::LoggingOut));
}

#[tokio::test]
async fn logout_of_one_agent_keeps_the_quota_of_another() {
    let (state, log) = (state_file("in"), tempfile::NamedTempFile::new().unwrap());
    let (w, ctl) = world(vec![], None);
    let (pm, _, _) = login_manager(fake(&[st(&state), lg(&log)]), &[]);
    pm.set_control(ctl);
    w.quotas.put(some_quota(AgentKind::Claude));
    w.quotas.put(some_quota(AgentKind::Codex));
    pm.logout(AgentKind::Claude).await.unwrap();
    assert_eq!(w.quotas.get(AgentKind::Codex, 0).plan.as_deref(), Some("team"));
    assert_eq!(w.quotas.get(AgentKind::Claude, 0).plan, None);
}

#[tokio::test]
async fn logout_busy_when_chat_does_not_stop() {
    let (state, log) = (state_file("in"), tempfile::NamedTempFile::new().unwrap());
    // A turn that never ends and ignores the interrupt; the cancel grace is longer than the wait.
    let hang: Vec<(String, String)> = ["FAKE_HANG_TURN", "FAKE_IGNORE_INTERRUPT", "FAKE_IGNORE_EOF"].iter().map(|k| (k.to_string(), "1".to_string())).collect();
    let dir = tempfile::tempdir().unwrap();
    let mgr = Arc::new(
        SessionManager::new(move |kind| LaunchSpec { permission: Default::default(), envs: hang.clone(), ..chat_of(kind) }).with_cancel_grace(Duration::from_secs(2)),
    );
    let catalogs = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1_000));
    let quotas = Arc::new(QuotaStore::new(dir.path().to_path_buf()));
    let hub = edgemate_lib::agent::probe::ProbeHub::new(Arc::new(|| None), catalogs.clone());
    let ctl = Arc::new(AgentControl { mgr: mgr.clone(), hub, catalogs: catalogs.clone(), quotas: quotas.clone(), stop_wait: Some(Duration::from_millis(300)), on_cleared: Arc::new(|_| {}) });
    let (pm, _, _) = login_manager(fake(&[st(&state), lg(&log)]), &[]);
    pm.set_control(ctl);
    quotas.put(some_quota(AgentKind::Claude));
    catalogs.put(Catalog { fetched_at: 1_000, ..Catalog::empty(AgentKind::Claude, CatalogStatus::Ready) });
    mgr.reserve_for("c1", AgentKind::Claude).unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let m2 = mgr.clone();
    let t = tokio::spawn(async move { m2.run_reserved("c1", AgentKind::Claude, std::env::temp_dir(), Prompt::text("hi"), tx).await });
    for _ in 0..100 {
        if mgr.live().await == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(pm.logout(AgentKind::Claude).await, Err("busy".to_string()));
    assert!(!logged(&log).contains("logout:"), "the CLI was not asked to sign out");
    assert_eq!(quotas.get(AgentKind::Claude, 0).plan.as_deref(), Some("team"), "nothing erased");
    assert_eq!(catalogs.get(AgentKind::Claude, "").0.status, CatalogStatus::Ready);
    assert_eq!(login_of(&pm, AgentKind::Claude), LoginState::Idle);
    // Not blocked any more.
    assert_ne!(mgr.reserve_for("c2", AgentKind::Claude), Err(Reject::Busy));
    t.abort();
    mgr.shutdown_all().await;
}

#[tokio::test]
async fn logout_failure_is_reported_and_keeps_the_data_until_status_says_otherwise() {
    let (state, log) = (state_file("in"), tempfile::NamedTempFile::new().unwrap());
    let (w, ctl) = world(vec![], None);
    let (pm, _, _) = login_manager(fake(&[st(&state), lg(&log), ("FAKE_LOGOUT_EXIT", "1".into())]), &[]);
    pm.set_control(ctl);
    w.quotas.put(some_quota(AgentKind::Claude));
    assert_eq!(pm.logout(AgentKind::Claude).await, Err("failed".to_string()));
    assert_eq!(login_of(&pm, AgentKind::Claude), LoginState::Failed);
    assert!(w.mgr.reserve_for("c1", AgentKind::Claude).is_ok(), "sending is open again");
}

#[tokio::test]
async fn codex_logout_sends_account_logout_with_null_params() {
    let (state, log) = (state_file("in"), tempfile::NamedTempFile::new().unwrap());
    let (w, ctl) = world(vec![], None);
    let (pm, _, _) = login_manager(fake(&[]), &[st(&state), lg(&log)]);
    pm.set_control(ctl);
    w.quotas.put(some_quota(AgentKind::Codex));
    pm.logout(AgentKind::Codex).await.unwrap();
    assert!(logged(&log).contains("logout:null"), "{}", logged(&log));
    assert_eq!(w.quotas.get(AgentKind::Codex, 0).plan, None);
    assert_eq!(pm.status(AgentKind::Codex).auth_status, AuthStatus::SignedOut);
    assert_eq!(login_of(&pm, AgentKind::Codex), LoginState::Idle);
}

#[tokio::test]
async fn logout_cancels_a_waiting_login_first() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (w, ctl) = world(vec![], None);
    let (pm, opened, _) = login_manager(fake(&[]), &[st(&state), lg(&log)]);
    pm.set_control(ctl);
    pm.login(AgentKind::Codex).unwrap();
    until("url opened", || !opened.lock().unwrap().is_empty()).await;
    pm.logout(AgentKind::Codex).await.unwrap();
    assert!(logged(&log).contains("login-cancel:"));
    assert_eq!(login_of(&pm, AgentKind::Codex), LoginState::Idle);
    let _ = w;
}

#[tokio::test]
async fn quit_cancels_pending_login() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, opened, _) = login_manager(fake(&[]), &[st(&state), lg(&log)]);
    pm.login(AgentKind::Codex).unwrap();
    until("url opened", || !opened.lock().unwrap().is_empty()).await;
    let pid: u32 = logged(&log).lines().find(|l| l.starts_with("pid:")).unwrap()[4..].trim().parse().unwrap();
    assert!(edgemate_lib::agent::process::process_running(pid));
    tokio::time::timeout(Duration::from_secs(5), pm.shutdown()).await.expect("shutdown hung");
    assert!(!edgemate_lib::agent::process::process_running(pid), "the login process outlived Quit");
    assert_eq!(pm.login(AgentKind::Codex), Err("busy".to_string()), "no sign-in after Quit");
    // A Claude sign-in that waits is stopped too.
    let (pm, _, _) = login_manager(fake(&[st(&state), lg(&log), ("FAKE_HANG_LOGIN", "1".into())]), &[]);
    pm.login(AgentKind::Claude).unwrap();
    until("claude login started", || logged(&log).contains("login:auth login --claudeai")).await;
    let pids: Vec<u32> = logged(&log).lines().filter(|l| l.starts_with("pid:")).map(|l| l[4..].trim().parse().unwrap()).collect();
    tokio::time::timeout(Duration::from_secs(5), pm.shutdown()).await.expect("shutdown hung");
    for p in pids {
        until("claude login gone", || !edgemate_lib::agent::process::process_running(p)).await;
    }
}

#[tokio::test]
async fn login_never_holds_a_probe_permit() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let mgr = Arc::new(SessionManager::new(chat_of).with_max_live(1));
    let (pm, opened, _) = login_manager(fake(&[st(&state), lg(&log), ("FAKE_HANG_LOGIN", "1".into())]), &[st(&state), lg(&log)]);
    assert!(!mgr.at_capacity());
    pm.login(AgentKind::Codex).unwrap();
    pm.login(AgentKind::Claude).unwrap();
    until("both waiting", || !opened.lock().unwrap().is_empty() && logged(&log).contains("login:auth login")).await;
    assert!(!mgr.at_capacity(), "a sign-in does not use a chat slot");
    let permit = mgr.probe_permit();
    assert!(permit.is_some(), "the only slot is still free for a probe");
    drop(permit);
    pm.shutdown().await;
}

// ---- a Codex server that never answers `initialize` ----

fn pid_gone(pid: u32) -> bool {
    !edgemate_lib::agent::process::process_running(pid)
}

fn logged_pids(f: &tempfile::NamedTempFile) -> Vec<u32> {
    logged(f).lines().filter_map(|l| l.strip_prefix("pid:")).filter_map(|p| p.trim().parse().ok()).collect()
}

#[tokio::test]
async fn codex_login_stuck_in_initialize_can_be_cancelled() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, opened, _) = login_manager(fake(&[]), &[st(&state), lg(&log), ("FAKE_HANG_INIT", "1".into())]);
    pm.login(AgentKind::Codex).unwrap();
    until("server started", || logged(&log).contains("hang-init")).await;
    let t = Instant::now();
    tokio::time::timeout(Duration::from_secs(10), pm.cancel_login(AgentKind::Codex)).await.expect("cancel hung").unwrap();
    assert!(t.elapsed() < Duration::from_secs(3), "the cancel waited for the full poll: {:?}", t.elapsed());
    assert_eq!(login_of(&pm, AgentKind::Codex), LoginState::Idle, "the sign-in task ended");
    assert!(opened.lock().unwrap().is_empty());
    for p in logged_pids(&log) {
        until("server gone", || pid_gone(p)).await;
    }
}

#[tokio::test]
async fn codex_login_stuck_in_initialize_fails_at_the_limit() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, _, _) = login_manager(fake(&[]), &[st(&state), lg(&log), ("FAKE_HANG_INIT", "1".into())]);
    let pm = pm.with_login_timing(Duration::from_millis(600), Duration::from_secs(10), Duration::from_millis(50));
    pm.login(AgentKind::Codex).unwrap();
    until("failed", || login_of(&pm, AgentKind::Codex) == LoginState::Failed).await;
}

#[tokio::test]
async fn codex_logout_stuck_in_initialize_fails_and_opens_sending_again() {
    let (state, log) = (state_file("in"), tempfile::NamedTempFile::new().unwrap());
    let (w, ctl) = world(vec![], None);
    // A short limit for the handshake.
    let (pm, _) = manager(fake(&[]), Duration::from_millis(500));
    let pm = pm.with_codex_spec(codex_spec(&[st(&state), lg(&log), ("FAKE_HANG_INIT", "1".into())]));
    pm.set_control(ctl);
    let r = tokio::time::timeout(Duration::from_secs(8), pm.logout(AgentKind::Codex)).await.expect("logout hung on initialize");
    assert_eq!(r, Err("failed".to_string()));
    assert!(w.mgr.reserve_for("c1", AgentKind::Codex).is_ok(), "sending is open again");
    assert_eq!(login_of(&pm, AgentKind::Codex), LoginState::Failed);
    assert_eq!(pm.login(AgentKind::Codex).err(), None, "not stuck in 'logging out'");
    pm.shutdown().await;
    for p in logged_pids(&log) {
        until("server gone", || pid_gone(p)).await;
    }
}

#[tokio::test]
async fn cancelling_a_codex_login_does_not_report_a_change() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, opened, _) = login_manager(fake(&[]), &[st(&state), lg(&log)]);
    let changes: Arc<Mutex<Vec<AgentKind>>> = Default::default();
    let c = changes.clone();
    pm.set_hooks(Hooks { changed: Some(Arc::new(move |a| c.lock().unwrap().push(a))), ..Default::default() });
    pm.on_codex_account(&AccountInfo { signed_in: false, kind: None, plan_type: None });
    pm.login(AgentKind::Codex).unwrap();
    until("url opened", || !opened.lock().unwrap().is_empty()).await;
    pm.cancel_login(AgentKind::Codex).await.unwrap();
    assert_eq!(login_of(&pm, AgentKind::Codex), LoginState::Idle);
    assert!(changes.lock().unwrap().is_empty(), "a cancelled sign-in changed nothing: {:?}", changes.lock().unwrap());
}

#[tokio::test]
async fn a_finished_codex_login_reports_a_change_even_when_the_status_was_unknown() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, _, _) = login_manager(fake(&[]), &[st(&state), lg(&log), ("FAKE_LOGIN_DONE_MS", "100".into())]);
    let changes: Arc<Mutex<Vec<AgentKind>>> = Default::default();
    let c = changes.clone();
    pm.set_hooks(Hooks { changed: Some(Arc::new(move |a| c.lock().unwrap().push(a))), ..Default::default() });
    pm.login(AgentKind::Codex).unwrap();
    until("signed in", || login_of(&pm, AgentKind::Codex) == LoginState::Idle && pm.status(AgentKind::Codex).auth_status == AuthStatus::SignedIn).await;
    until("changed", || !changes.lock().unwrap().is_empty()).await;
}

#[tokio::test]
async fn a_read_after_sign_in_waits_for_the_running_read_and_runs_its_own() {
    let log = tempfile::NamedTempFile::new().unwrap();
    let (pm, _) = manager(fake(&[("FAKE_LOG", log.path().display().to_string()), ("FAKE_READ_DELAY", "300".into())]), LIMIT);
    let (a, b) = tokio::join!(pm.refresh_now(AgentKind::Claude), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        pm.refresh_fresh(AgentKind::Claude).await
    });
    let _ = a;
    assert_eq!(b.auth_status, AuthStatus::SignedIn);
    assert_eq!(logged_pids(&log).len(), 4, "two reads of version and status, not one shared");
}

#[tokio::test]
async fn a_finished_cli_login_reads_the_status_again_even_while_a_read_runs() {
    let (state, log) = (state_file("out"), tempfile::NamedTempFile::new().unwrap());
    let (pm, _, _) = login_manager(fake(&[st(&state), lg(&log), ("FAKE_READ_DELAY", "400".into())]), &[]);
    let p2 = pm.clone();
    let running = tokio::spawn(async move { p2.refresh_now(AgentKind::Claude).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    pm.login(AgentKind::Claude).unwrap();
    until("login ended", || login_of(&pm, AgentKind::Claude) == LoginState::Idle && logged(&log).contains("login:")).await;
    let _ = running.await;
    until("the second read ran", || logged_pids(&log).len() >= 5).await;
    assert_eq!(pm.status(AgentKind::Claude).auth_status, AuthStatus::SignedIn);
}

#[tokio::test]
async fn quit_stops_a_running_logout_and_waits_for_its_process() {
    let (state, log) = (state_file("in"), tempfile::NamedTempFile::new().unwrap());
    let (w, ctl) = world(vec![], None);
    let (pm, _, _) = login_manager(fake(&[st(&state), lg(&log), ("FAKE_DELAY", "20000".into())]), &[]);
    pm.set_control(ctl);
    let p2 = pm.clone();
    let out = tokio::spawn(async move { p2.logout(AgentKind::Claude).await });
    until("logout started", || logged(&log).contains("logout:")).await;
    let pids = logged_pids(&log);
    assert!(!pids.is_empty() && pids.iter().all(|p| !pid_gone(*p)));
    tokio::time::timeout(Duration::from_secs(5), pm.shutdown()).await.expect("shutdown hung");
    for p in &pids {
        assert!(pid_gone(*p), "the logout process {p} outlived shutdown");
    }
    let r = tokio::time::timeout(Duration::from_secs(5), out).await.expect("the logout command never returned").unwrap();
    assert!(r.is_err());
    let _ = w;
}

#[tokio::test]
async fn quit_stops_a_running_status_read_and_waits_for_its_process() {
    let log = tempfile::NamedTempFile::new().unwrap();
    let (pm, _) = manager(fake(&[("FAKE_HANG_STATUS", "1".into()), ("FAKE_LOG", log.path().display().to_string())]), LIMIT);
    let p2 = pm.clone();
    let out = tokio::spawn(async move { p2.refresh_now(AgentKind::Claude).await });
    until("status read started", || logged_pids(&log).len() >= 2).await;
    let pids = logged_pids(&log);
    tokio::time::timeout(Duration::from_secs(5), pm.shutdown()).await.expect("shutdown hung");
    for p in &pids {
        assert!(pid_gone(*p), "the status process {p} outlived shutdown");
    }
    tokio::time::timeout(Duration::from_secs(5), out).await.expect("the refresh never returned").unwrap();
}

#[tokio::test]
async fn logout_of_a_missing_cli_is_not_found_and_stops_nothing() {
    let (w, ctl) = world(vec![], None);
    let (pm, _, _) = login_manager(missing(), &[]);
    let pm = pm.with_codex_spec(Arc::new(|| LaunchSpec { permission: Default::default(), kind: AgentKind::Codex, program: "cli-does-not-exist".into(), args: vec![], envs: vec![] }));
    pm.set_control(ctl);
    for a in [AgentKind::Claude, AgentKind::Agy, AgentKind::Codex] {
        assert_eq!(pm.logout(a).await, Err("not_found".to_string()), "{a:?}");
        let turn = w.mgr.reserve_for("c1", a).unwrap_or_else(|_| panic!("{a:?}: sending was never blocked"));
        w.mgr.release("c1", turn);
    }
    assert_eq!(login_of(&pm, AgentKind::Claude), LoginState::Idle);
}
