use edgemate_lib::agent::catalog::AccountInfo;
use edgemate_lib::agent::launch::LaunchSpec;
use edgemate_lib::config::AgentKind;
use edgemate_lib::provider::{AuthStatus, Hooks, LoginState, OneShot, OneShotFor, ProviderManager, ProviderStatus};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
            _ => &["unused"],
        };
        let mut a = vec![fixture()];
        a.extend(args.iter().map(|s| s.to_string()));
        LaunchSpec { kind, program: "node".into(), args: a, envs: envs.clone() }
    })
}

fn missing() -> OneShotFor {
    Arc::new(|kind, _| LaunchSpec { kind, program: "cli-does-not-exist".into(), args: vec![], envs: vec![] })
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
    let (pm, _) = manager(fake(&[("FAKE_HANG_VERSION", "1".into())]), Duration::from_millis(500));
    let t = Instant::now();
    let st = pm.refresh_now(AgentKind::Claude).await;
    assert!(t.elapsed() < Duration::from_secs(4), "took {:?}", t.elapsed());
    assert_eq!((st.auth_status, st.version), (AuthStatus::SignedIn, None));
}

#[tokio::test]
async fn hung_status_is_unknown_not_blocking() {
    let (pm, _) = manager(fake(&[("FAKE_HANG_STATUS", "1".into())]), Duration::from_millis(500));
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
