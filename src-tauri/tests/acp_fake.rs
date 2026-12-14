use edgemate_lib::agent::acp::{AcpBackend, AcpCommand, SpawnOpts, StartError};
use edgemate_lib::agent::manager::{AgentBackend, SessionManager};
use edgemate_lib::agent::{AgentEvent, ErrorCode, ToolKind};
use edgemate_lib::config::AgentKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

fn fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp-agent.mjs").display().to_string()
}

fn cmd(envs: &[(&str, String)]) -> AcpCommand {
    AcpCommand { program: "node".into(), args: vec![fixture()], envs: envs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
}

fn factory(envs: Vec<(&'static str, String)>) -> impl Fn(AgentKind) -> AcpCommand + Send + Sync + 'static {
    move |_| cmd(&envs)
}

fn drain(rx: &mut mpsc::UnboundedReceiver<AgentEvent>) -> Vec<AgentEvent> {
    let mut v = vec![];
    while let Ok(e) = rx.try_recv() {
        v.push(e);
    }
    v
}

fn running(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "))
}

/// SIGKILL is delivered asynchronously; allow the kernel a moment.
fn alive(pid: u32) -> bool {
    for _ in 0..20 {
        if !running(pid) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    true
}

async fn pid_from(log: &Path) -> u32 {
    for _ in 0..100 {
        if let Some(l) = std::fs::read_to_string(log).unwrap_or_default().lines().find(|l| l.starts_with("pid:")) {
            return l[4..].trim().parse().unwrap();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no pid logged");
}

async fn wait_for(log: &Path, marker: &str) {
    for _ in 0..100 {
        if std::fs::read_to_string(log).unwrap_or_default().lines().any(|l| l == marker) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("marker {marker} not logged");
}

fn tmp() -> tempfile::NamedTempFile {
    tempfile::NamedTempFile::new().unwrap()
}

#[tokio::test]
async fn streams_text_tools_and_allows_permission() {
    let log = tmp();
    let (_c, rx_cancel) = oneshot::channel();
    let b = AcpBackend::spawn(cmd(&[("FAKE_LOG", log.path().display().to_string())]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel).await.expect("spawn");
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt("hi".into(), tx, Arc::new(AtomicBool::new(false))).await;
    b.shutdown().await;
    assert_eq!(
        drain(&mut rx),
        vec![
            AgentEvent::TextDelta { conv_id: "c1".into(), text: "Hello ".into() },
            AgentEvent::TextDelta { conv_id: "c1".into(), text: "world".into() },
            AgentEvent::Tool { conv_id: "c1".into(), kind: ToolKind::Command, title: "ls".into() },
            AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "end_turn".into() },
        ]
    );
    assert!(std::fs::read_to_string(log.path()).unwrap().contains("permission:allow"));
}

#[tokio::test]
async fn missing_binary_is_not_found() {
    let c = AcpCommand { program: "agy-does-not-exist".into(), args: vec![], envs: vec![] };
    let (_c, rx_cancel) = oneshot::channel();
    let r = AcpBackend::spawn(c, "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel).await;
    assert_eq!(r.err(), Some(StartError::NotFound));
}

#[tokio::test]
async fn crash_then_send_again_warns_and_answers() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("crashed");
    let m = SessionManager::new(factory(vec![("FAKE_CRASH_ONCE", marker.display().to_string())]));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx.clone()).await;
    let first = drain(&mut rx);
    assert!(matches!(first.last(), Some(AgentEvent::Error { code: ErrorCode::Crashed, .. })), "{first:?}");
    assert_eq!(m.live().await, 0);
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "again".into(), tx).await;
    let second = drain(&mut rx);
    assert!(matches!(second.first(), Some(AgentEvent::Notice { code, .. }) if code == "context_lost"), "{second:?}");
    assert!(matches!(second.last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "end_turn"), "{second:?}");
}

#[tokio::test]
async fn reaped_conversation_warns_that_context_was_lost() {
    let m = SessionManager::new(factory(vec![]));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx.clone()).await;
    m.reap_idle(Duration::from_secs(0)).await;
    drain(&mut rx);
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "again".into(), tx).await;
    let evs = drain(&mut rx);
    assert!(matches!(evs.first(), Some(AgentEvent::Notice { code, .. }) if code == "context_lost"), "{evs:?}");
    assert!(matches!(evs.last(), Some(AgentEvent::TurnEnd { .. })), "{evs:?}");
}

#[tokio::test]
async fn hung_start_times_out_and_the_process_is_gone() {
    let log = tmp();
    let m = SessionManager::new(factory(vec![("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]))
        .with_start_timeout(Duration::from_millis(500));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    let pid = pid_from(log.path()).await;
    assert!(matches!(drain(&mut rx).first(), Some(AgentEvent::Error { code: ErrorCode::StartTimeout, .. })));
    assert!(!alive(pid), "agent {pid} still alive after start timeout");
}

#[tokio::test]
async fn stop_right_after_reserve_ends_the_turn_without_starting() {
    let log = tmp();
    let m = SessionManager::new(factory(vec![("FAKE_LOG", log.path().display().to_string())]));
    m.reserve("c1").unwrap();
    m.cancel("c1").await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.run_reserved("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    assert!(matches!(drain(&mut rx).as_slice(), [AgentEvent::TurnEnd { stop_reason, .. }] if stop_reason == "cancelled"));
    assert!(std::fs::read_to_string(log.path()).unwrap_or_default().is_empty(), "agent should not have started");
}

#[tokio::test]
async fn stop_during_start_ends_the_turn_and_kills_the_agent() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())])));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let h = tokio::spawn(async move { m2.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await });
    let pid = pid_from(log.path()).await;
    m.cancel("c1").await;
    tokio::time::timeout(Duration::from_secs(3), h).await.expect("turn must end").unwrap();
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert!(!alive(pid), "agent {pid} still alive");
}

#[tokio::test]
async fn stop_on_a_hung_prompt_kills_the_agent_and_ends_the_turn() {
    let log = tmp();
    let m = Arc::new(
        SessionManager::new(factory(vec![("FAKE_HANG_PROMPT", "1".into()), ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_LOG", log.path().display().to_string())]))
            .with_cancel_grace(Duration::from_millis(300)),
    );
    let (tx, mut rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let h = tokio::spawn(async move { m2.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await });
    let pid = pid_from(log.path()).await;
    wait_for(log.path(), "prompt").await;
    m.cancel("c1").await;
    tokio::time::timeout(Duration::from_secs(5), h).await.expect("turn must end after stop").unwrap();
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert!(!alive(pid), "agent {pid} still alive when the turn ended");
    assert_eq!(m.live().await, 0);
}

#[tokio::test]
async fn permission_after_stop_is_refused() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_PERM_AFTER_CANCEL", "1".into()), ("FAKE_LOG", log.path().display().to_string())])));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let h = tokio::spawn(async move { m2.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await });
    wait_for(log.path(), "prompt").await;
    m.cancel("c1").await;
    tokio::time::timeout(Duration::from_secs(5), h).await.expect("turn must end").unwrap();
    let l = std::fs::read_to_string(log.path()).unwrap();
    assert!(l.contains("cancel"), "{l}");
    assert!(l.contains("late-permission:cancelled"), "{l}");
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
}

#[tokio::test]
async fn auth_error_gets_login_hint_and_no_cli_diagnostics() {
    let m = SessionManager::new(factory(vec![("FAKE_AUTH_ERR", "1".into())]));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    let evs = drain(&mut rx);
    let json = serde_json::to_string(&evs).unwrap();
    assert!(!json.contains("SECRET"), "{json}");
    assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::AuthRequired, hint: Some(h), .. }) if h == "agy acp --login"), "{evs:?}");
}

#[tokio::test]
async fn quit_during_start_returns_only_after_the_agent_is_gone() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_HANG_INIT", "1".into()), ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_LOG", log.path().display().to_string())])));
    let (tx, _rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let _h = tokio::spawn(async move { m2.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await });
    let pid = pid_from(log.path()).await;
    m.shutdown_all().await;
    assert!(!alive(pid), "agent {pid} alive when shutdown_all returned");
    m.shutdown_all().await; // a second Quit is harmless
}

#[tokio::test]
async fn quit_during_a_hung_prompt_returns_only_after_the_agent_is_gone() {
    let log = tmp();
    let m = Arc::new(
        SessionManager::new(factory(vec![("FAKE_HANG_PROMPT", "1".into()), ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_LOG", log.path().display().to_string())]))
            .with_cancel_grace(Duration::from_millis(300)),
    );
    let (tx, _rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let _h = tokio::spawn(async move { m2.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await });
    let pid = pid_from(log.path()).await;
    wait_for(log.path(), "prompt").await;
    m.shutdown_all().await;
    assert!(!alive(pid), "agent {pid} alive when shutdown_all returned");
}

#[tokio::test]
async fn sends_after_quit_are_refused() {
    let m = SessionManager::new(factory(vec![]));
    m.shutdown_all().await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    assert!(matches!(drain(&mut rx).as_slice(), [AgentEvent::TurnEnd { stop_reason, .. }] if stop_reason == "cancelled"));
}

#[tokio::test]
async fn quit_when_the_agent_ignores_eof_and_sigterm_returns_only_after_it_is_gone() {
    let log = tmp();
    let m = Arc::new(
        SessionManager::new(factory(vec![
            ("FAKE_HANG_PROMPT", "1".into()), ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_IGNORE_TERM", "1".into()),
            ("FAKE_LOG", log.path().display().to_string()),
        ]))
        .with_cancel_grace(Duration::from_millis(300)),
    );
    let (tx, _rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let _h = tokio::spawn(async move { m2.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await });
    let pid = pid_from(log.path()).await;
    wait_for(log.path(), "prompt").await;
    m.shutdown_all().await;
    assert!(!alive(pid), "agent {pid} alive when shutdown_all returned");
}

#[tokio::test]
async fn a_follow_up_sent_on_turn_end_is_accepted() {
    let log = tmp();
    let m = Arc::new(
        SessionManager::new(factory(vec![("FAKE_HANG_PROMPT", "1".into()), ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_LOG", log.path().display().to_string())]))
            .with_cancel_grace(Duration::from_millis(300)),
    );
    let (tx, mut rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let h = tokio::spawn(async move { m2.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await });
    wait_for(log.path(), "prompt").await;
    m.cancel("c1").await;
    loop {
        match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("turn end").expect("event") {
            AgentEvent::TurnEnd { .. } | AgentEvent::Error { .. } => break,
            _ => {}
        }
    }
    assert!(m.reserve("c1").is_ok(), "slot must be free when the terminal event arrives");
    h.await.unwrap();
}

#[tokio::test]
async fn reaper_keeps_a_session_whose_turn_is_reserved() {
    let m = SessionManager::new(factory(vec![]));
    let (tx, _rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    m.reserve("c1").unwrap();
    m.reap_idle(Duration::from_secs(0)).await;
    assert_eq!(m.live().await, 1);
}

#[tokio::test]
async fn expired_session_on_a_live_cli_restarts_with_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    let m = SessionManager::new(factory(vec![("FAKE_SESSION_GONE_ONCE", dir.path().join("gone").display().to_string())]));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx.clone()).await;
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::Error { code: ErrorCode::SessionLost, .. })));
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "again".into(), tx).await;
    let evs = drain(&mut rx);
    assert!(matches!(evs.first(), Some(AgentEvent::Notice { code, .. }) if code == "context_lost"), "{evs:?}");
    assert!(matches!(evs.last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "end_turn"), "{evs:?}");
}

#[tokio::test]
async fn auth_reply_followed_by_exit_keeps_the_login_hint() {
    let m = SessionManager::new(factory(vec![("FAKE_AUTH_ERR", "1".into()), ("FAKE_EXIT_AFTER_REPLY", "1".into())]));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    let evs = drain(&mut rx);
    assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::AuthRequired, hint: Some(_), .. })), "{evs:?}");
}

fn all_pids(log: &Path) -> Vec<u32> {
    std::fs::read_to_string(log).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("pid:")).map(|p| p.trim().parse().unwrap()).collect()
}

#[tokio::test]
async fn quit_during_a_batch_reap_returns_only_after_every_agent_is_gone() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![
        ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_IGNORE_TERM", "1".into()), ("FAKE_LOG", log.path().display().to_string()),
    ])));
    for c in ["c1", "c2", "c3", "c4"] {
        let (tx, _rx) = mpsc::unbounded_channel();
        m.send(c, AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    }
    let pids = all_pids(log.path());
    assert_eq!(pids.len(), 4);
    let m2 = m.clone();
    let reaper = tokio::spawn(async move { m2.reap_idle(Duration::from_secs(0)).await });
    tokio::time::sleep(Duration::from_millis(20)).await;
    m.shutdown_all().await;
    for p in &pids {
        assert!(!alive(*p), "agent {p} alive when shutdown_all returned");
    }
    let _ = reaper.await;
}

#[tokio::test]
async fn auth_reply_with_immediate_exit_keeps_the_login_hint() {
    for _ in 0..5 {
        let m = SessionManager::new(factory(vec![("FAKE_AUTH_ERR", "1".into()), ("FAKE_EXIT_AFTER_REPLY", "now".into())]));
        let (tx, mut rx) = mpsc::unbounded_channel();
        m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
        let evs = drain(&mut rx);
        assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::AuthRequired, hint: Some(h), .. }) if h == "agy acp --login"), "{evs:?}");
    }
}
