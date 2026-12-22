use edgemate_lib::agent::acp::{AcpBackend, SpawnOpts, StartError};
use edgemate_lib::agent::launch::LaunchSpec;
use edgemate_lib::agent::Prompt;
use edgemate_lib::agent::manager::{AgentBackend, SessionManager, SteerError};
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

fn cmd(envs: &[(&str, String)]) -> LaunchSpec {
    LaunchSpec { permission: Default::default(), kind: AgentKind::Agy, program: "node".into(), args: vec![fixture()], envs: envs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
}

fn factory(envs: Vec<(&'static str, String)>) -> impl Fn(AgentKind) -> LaunchSpec + Send + Sync + 'static {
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
    edgemate_lib::agent::process::process_running(pid)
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
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    b.shutdown().await;
    assert_eq!(
        drain(&mut rx),
        vec![
            AgentEvent::Accepted { conv_id: "c1".into() },
            AgentEvent::TextDelta { conv_id: "c1".into(), text: "Hello ".into() },
            AgentEvent::TextDelta { conv_id: "c1".into(), text: "world".into() },
            AgentEvent::Tool { conv_id: "c1".into(), call_id: "t1".into(), kind: ToolKind::Command, title: "ls".into() },
            AgentEvent::ToolDone { conv_id: "c1".into(), call_id: "t1".into(), output: "a\nb".into(), exit_code: None, ok: true },
            AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "end_turn".into() },
        ]
    );
    assert!(std::fs::read_to_string(log.path()).unwrap().contains("permission:allow"));
    assert_eq!(b.native_id().as_deref(), Some("s1"));
}

#[tokio::test]
async fn missing_binary_is_not_found() {
    let c = LaunchSpec { permission: Default::default(), kind: AgentKind::Agy, program: "agy-does-not-exist".into(), args: vec![], envs: vec![] };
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
        .with_start_timeout(HANG_LIMIT);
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
    m.run_reserved("c1", AgentKind::Agy, std::env::temp_dir(), Prompt::text("hi"), tx).await;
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
    assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::AuthRequired, hint: Some(h), .. }) if h == "agy login"), "{evs:?}");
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
    // Refused before anything runs: no reservation is possible once Quit started.
    assert!(matches!(drain(&mut rx).as_slice(), [AgentEvent::Error { code: ErrorCode::Busy, .. }]));
    assert_eq!(m.live().await, 0);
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
    let again = m.reserve("c1");
    assert!(again.is_ok(), "slot must be free when the terminal event arrives");
    m.release("c1", again.unwrap());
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
    // Five agents that ignore EOF and SIGTERM take ~3 s each to retire: serially that is past
    // Quit's deadline, so only concurrent, counted cleanup passes.
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![
        ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_IGNORE_TERM", "1".into()), ("FAKE_LOG", log.path().display().to_string()),
    ])));
    let convs = ["c1", "c2", "c3", "c4", "c5"];
    for c in convs {
        let (tx, _rx) = mpsc::unbounded_channel();
        m.send(c, AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    }
    let pids = all_pids(log.path());
    assert_eq!(pids.len(), convs.len());
    let m2 = m.clone();
    let reaper = tokio::spawn(async move { m2.reap_idle(Duration::from_secs(0)).await });
    // The reaper owns the whole batch once the sessions are gone from the map.
    for _ in 0..200 {
        if m.live().await == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(m.live().await, 0, "reaper never took the batch");
    m.shutdown_all().await;
    let deadline = std::time::Instant::now() + Duration::from_millis(500);
    while pids.iter().any(|p| running(*p)) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let left: Vec<_> = pids.iter().filter(|p| running(**p)).collect();
    assert!(left.is_empty(), "agents {left:?} alive when shutdown_all returned");
    reaper.await.expect("reaper task");
}

#[tokio::test]
async fn auth_reply_with_immediate_exit_keeps_the_login_hint() {
    for _ in 0..5 {
        let m = SessionManager::new(factory(vec![("FAKE_AUTH_ERR", "1".into()), ("FAKE_EXIT_AFTER_REPLY", "now".into())]));
        let (tx, mut rx) = mpsc::unbounded_channel();
        m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
        let evs = drain(&mut rx);
        assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::AuthRequired, hint: Some(h), .. }) if h == "agy login"), "{evs:?}");
    }
}

#[tokio::test]
async fn a_stale_stop_does_not_cancel_the_next_turn() {
    let log = tmp();
    let opts = SpawnOpts { cancel_grace: Duration::from_millis(300), ..SpawnOpts::default() };
    let (_c, rx_cancel) = oneshot::channel();
    let b = Arc::new(
        AcpBackend::spawn(cmd(&[("FAKE_HANG_PROMPT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]), "c1".into(), std::env::temp_dir(), opts, rx_cancel)
            .await
            .expect("spawn"),
    );
    let old_turn = Arc::new(AtomicBool::new(true)); // the turn the user pressed Stop on, already over
    let new_turn = Arc::new(AtomicBool::new(false));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let running_turn = tokio::spawn({
        let (b, f) = (b.clone(), new_turn.clone());
        async move { b.prompt(Prompt::text("next"), tx, f).await }
    });
    wait_for(log.path(), "prompt").await;
    b.cancel(old_turn).await; // the late Stop arrives
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(!running_turn.is_finished(), "late Stop for an old turn ended the new one: {:?}", drain(&mut rx));
    assert!(!std::fs::read_to_string(log.path()).unwrap().lines().any(|l| l == "cancel"));
    new_turn.store(true, std::sync::atomic::Ordering::SeqCst);
    b.cancel(new_turn).await;
    running_turn.await.unwrap();
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    b.shutdown().await;
}

#[tokio::test]
async fn stop_for_an_earlier_turn_id_is_ignored_by_the_manager() {
    let m = SessionManager::new(factory(vec![]));
    let first = m.reserve("c1").unwrap();
    assert!(!m.cancel_turn("c1", first + 1).await, "a Stop for another turn must not touch this one");
    assert!(m.cancel_turn("c1", first).await);
}

#[tokio::test]
async fn forgetting_a_chat_stops_its_agent() {
    let log = tmp();
    let m = SessionManager::new(factory(vec![("FAKE_IGNORE_EOF", "1".into()), ("FAKE_LOG", log.path().display().to_string())]));
    let (tx, _rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    let pid = pid_from(log.path()).await;
    assert!(running(pid));
    m.forget("c1").await;
    assert_eq!(m.live().await, 0);
    assert!(!alive(pid), "agent of a discarded chat still running");
}

#[tokio::test]
async fn forgetting_a_chat_with_a_turn_keeps_it() {
    let m = SessionManager::new(factory(vec![]));
    m.reserve("c1").unwrap();
    assert!(!m.forget("c1").await, "a chat with a reserved turn is never discarded");
}

fn png(bytes: &[u8]) -> tempfile::NamedTempFile {
    let f = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    std::fs::write(f.path(), bytes).unwrap();
    f
}

async fn acp(envs: &[(&str, String)]) -> AcpBackend {
    let (c, rx) = oneshot::channel();
    std::mem::forget(c);
    AcpBackend::spawn(cmd(envs), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx).await.expect("spawn")
}

#[tokio::test]
async fn images_are_sent_as_image_blocks() {
    let log = tmp();
    let img = png(&[1, 2, 3, 4]);
    let b = acp(&[("FAKE_LOG", log.path().display().to_string())]).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "see [Image #1]".into(), images: vec![img.path().to_path_buf()], ..Default::default() };
    b.prompt(p, tx, Arc::new(AtomicBool::new(false))).await;
    let l = std::fs::read_to_string(log.path()).unwrap();
    assert!(l.contains(r#"blocks:["text","image:image/png:4"]"#), "{l}");
    b.shutdown().await;
}

#[tokio::test]
async fn images_refused_when_agent_has_no_image_support() {
    let log = tmp();
    let img = png(&[1]);
    let b = acp(&[("FAKE_NO_IMAGE", "1".into()), ("FAKE_LOG", log.path().display().to_string())]).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "see".into(), images: vec![img.path().to_path_buf()], ..Default::default() };
    b.prompt(p, tx, Arc::new(AtomicBool::new(false))).await;
    let evs = drain(&mut rx);
    assert!(evs.contains(&AgentEvent::Notice { conv_id: "c1".into(), code: "images_unsupported".into() }), "{evs:?}");
    assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::RequestFailed, .. })));
    assert!(!std::fs::read_to_string(log.path()).unwrap().contains("prompt"), "nothing may be sent");
    b.shutdown().await;
}

#[tokio::test]
async fn model_and_effort_use_set_config_option() {
    let log = tmp();
    let b = acp(&[("FAKE_LOG", log.path().display().to_string())]).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "hi".into(), model: Some("gemini-4-neon".into()), effort: Some("low".into()), ..Default::default() };
    b.prompt(p.clone(), tx.clone(), Arc::new(AtomicBool::new(false))).await;
    b.prompt(p, tx, Arc::new(AtomicBool::new(false))).await;
    let l = std::fs::read_to_string(log.path()).unwrap();
    assert_eq!(l.matches("config:model=gemini-4-neon").count(), 1, "{l}");
    assert_eq!(l.matches("config:thought_level=low").count(), 1, "{l}");
    assert!(l.find("config:model").unwrap() < l.find("prompt").unwrap());
    b.shutdown().await;
}

#[tokio::test]
async fn available_commands_are_kept() {
    let b = acp(&[]).await;
    for _ in 0..40 {
        if !b.commands().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let names: Vec<String> = b.commands().into_iter().map(|c| c.name).collect();
    assert_eq!(names, ["plan", "goal"]);
    b.shutdown().await;
}

fn quick_acp() -> SpawnOpts {
    SpawnOpts { cancel_grace: Duration::from_millis(300), ..SpawnOpts::default() }
}

async fn acp_with(envs: &[(&str, String)], opts: SpawnOpts) -> AcpBackend {
    let (c, rx) = oneshot::channel();
    std::mem::forget(c);
    AcpBackend::spawn(cmd(envs), "c1".into(), std::env::temp_dir(), opts, rx).await.expect("spawn")
}

#[tokio::test]
async fn stop_during_a_hung_model_change_sends_no_prompt() {
    let log = tmp();
    let b = Arc::new(acp_with(&[("FAKE_HANG_CONFIG", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick_acp()).await);
    let flag = Arc::new(AtomicBool::new(false));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "hi".into(), model: Some("m2".into()), ..Default::default() };
    let t = tokio::spawn({
        let (b, f) = (b.clone(), flag.clone());
        async move { b.prompt(p, tx, f).await }
    });
    wait_for(log.path(), "config:model=m2").await;
    flag.store(true, std::sync::atomic::Ordering::SeqCst);
    b.cancel(flag).await;
    tokio::time::timeout(Duration::from_secs(2), t).await.expect("Stop hung during model setup").unwrap();
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert!(!std::fs::read_to_string(log.path()).unwrap().lines().any(|l| l == "prompt"));
    b.shutdown().await;
}

#[tokio::test]
async fn permission_during_setup_after_stop_is_refused() {
    let log = tmp();
    let b = Arc::new(acp_with(&[("FAKE_SLOW_CONFIG_PERM", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick_acp()).await);
    let flag = Arc::new(AtomicBool::new(false));
    let (tx, _rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "hi".into(), model: Some("m2".into()), ..Default::default() };
    let t = tokio::spawn({
        let (b, f) = (b.clone(), flag.clone());
        async move { b.prompt(p, tx, f).await }
    });
    wait_for(log.path(), "config:model=m2").await;
    flag.store(true, std::sync::atomic::Ordering::SeqCst);
    b.cancel(flag).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let l = std::fs::read_to_string(log.path()).unwrap();
    // Refused, or never answered because the session was retired — never allowed.
    assert!(!l.contains("setup-permission:allow"), "{l}");
    assert!(!l.lines().any(|x| x == "prompt"), "{l}");
    b.shutdown().await;
}

#[tokio::test]
async fn rejected_config_fails_the_turn_and_is_retried() {
    let log = tmp();
    let b = acp_with(&[("FAKE_REJECT_CONFIG", "1".into()), ("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "hi".into(), model: Some("m2".into()), ..Default::default() };
    b.prompt(p.clone(), tx.clone(), Arc::new(AtomicBool::new(false))).await;
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::Error { code: ErrorCode::RequestFailed, .. })));
    b.prompt(p, tx, Arc::new(AtomicBool::new(false))).await;
    let l = std::fs::read_to_string(log.path()).unwrap();
    assert_eq!(l.matches("config:model=m2").count(), 2, "{l}");
    assert!(!l.lines().any(|x| x == "prompt"), "{l}");
    b.shutdown().await;
}

#[tokio::test]
async fn an_abandoned_model_change_retires_the_session() {
    let log = tmp();
    let b = Arc::new(acp_with(&[("FAKE_SLOW_CONFIG_PERM", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick_acp()).await);
    let flag = Arc::new(AtomicBool::new(false));
    let (tx, _rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "hi".into(), model: Some("m2".into()), ..Default::default() };
    let t = tokio::spawn({
        let (b, f, tx) = (b.clone(), flag.clone(), tx.clone());
        async move { b.prompt(p, tx, f).await }
    });
    wait_for(log.path(), "config:model=m2").await;
    flag.store(true, std::sync::atomic::Ordering::SeqCst);
    b.cancel(flag).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
    // Next turn right away, before the old setup's permission request arrives.
    let (tx2, _rx2) = mpsc::unbounded_channel();
    let _ = tokio::time::timeout(Duration::from_secs(2), b.prompt(Prompt::text("next"), tx2, Arc::new(AtomicBool::new(false)))).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let l = std::fs::read_to_string(log.path()).unwrap();
    assert!(!l.contains("setup-permission:allow"), "a stopped setup was approved under the next turn: {l}");
    assert!(!b.is_alive(), "a session with an abandoned setup must be retired");
}

async fn resume(envs: &[(&str, String)], id: &str) -> Result<AcpBackend, StartError> {
    let (_c, rx) = oneshot::channel();
    std::mem::forget(_c);
    AcpBackend::spawn_with(cmd(envs), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx, Some(id.to_string()), edgemate_lib::agent::telemetry::discard()).await
}

#[tokio::test]
async fn resume_uses_session_load() {
    let log = tmp();
    let b = resume(&[("FAKE_LOG", log.path().display().to_string())], "s-old").await.expect("loaded");
    let l = std::fs::read_to_string(log.path()).unwrap();
    assert!(l.lines().any(|x| x.starts_with("load:s-old:")), "{l}");
    assert_eq!(b.native_id().as_deref(), Some("s-old"));
    b.shutdown().await;
}

#[tokio::test]
async fn load_replay_is_not_forwarded() {
    let b = resume(&[], "s-old").await.expect("loaded");
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    b.shutdown().await;
    let evs = drain(&mut rx);
    let text: String = evs.iter().filter_map(|e| match e { AgentEvent::TextDelta { text, .. } => Some(text.clone()), _ => None }).collect();
    assert_eq!(text, "Hello world", "{evs:?}");
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Tool { call_id, .. } if call_id == "old-t")), "{evs:?}");
}

#[tokio::test]
async fn unknown_session_is_resume_failed() {
    assert_eq!(resume(&[("FAKE_RESUME_FAIL", "1".into())], "s-gone").await.err(), Some(StartError::ResumeFailed));
}

#[tokio::test]
async fn no_load_capability_is_resume_failed() {
    assert_eq!(resume(&[("FAKE_NO_LOAD", "1".into())], "s-old").await.err(), Some(StartError::ResumeFailed));
}

// ---- plan 3: processes per (conversation, agent), cap, resume fallback

use edgemate_lib::agent::manager::{Fallback, Reject, Start};

fn pids(log: &Path) -> Vec<u32> {
    std::fs::read_to_string(log).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("pid:")).map(|p| p.trim().parse().unwrap()).collect()
}

async fn turn(m: &SessionManager, conv: &str, agent: AgentKind) -> Vec<AgentEvent> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send(conv, agent, std::env::temp_dir(), "hi".into(), tx).await;
    drain(&mut rx)
}

#[tokio::test]
async fn processes_are_per_conversation_and_agent() {
    let log = tmp();
    let m = SessionManager::new(factory(vec![("FAKE_LOG", log.path().display().to_string())]));
    turn(&m, "c1", AgentKind::Agy).await;
    turn(&m, "c1", AgentKind::Codex).await;
    assert_eq!(m.live().await, 2);
    turn(&m, "c1", AgentKind::Agy).await;
    assert_eq!(m.live().await, 2);
    assert_eq!(pids(log.path()).len(), 2, "the first agent's process was reused");
    m.shutdown_all().await;
}

#[tokio::test]
async fn fifth_process_replaces_oldest_idle() {
    let log = tmp();
    let m = SessionManager::new(factory(vec![("FAKE_LOG", log.path().display().to_string())])).with_max_live(2);
    turn(&m, "c1", AgentKind::Agy).await;
    turn(&m, "c2", AgentKind::Agy).await;
    turn(&m, "c3", AgentKind::Agy).await;
    assert_eq!(m.live().await, 2);
    let p = pids(log.path());
    assert!(!alive(p[0]), "the longest idle process (c1) was stopped");
    assert!(running(p[1]) && running(p[2]));
    m.shutdown_all().await;
}

#[tokio::test]
async fn all_running_is_limit() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_HANG_PROMPT", "1".into()), ("FAKE_LOG", log.path().display().to_string())])).with_max_live(2).with_cancel_grace(Duration::from_millis(300)));
    for c in ["c1", "c2"] {
        m.reserve_for(c, AgentKind::Agy).unwrap();
        let (m2, c) = (m.clone(), c.to_string());
        tokio::spawn(async move {
            let (tx, _rx) = mpsc::unbounded_channel();
            m2.run_reserved(&c, AgentKind::Agy, std::env::temp_dir(), Prompt::text("hi"), tx).await;
        });
    }
    for _ in 0..100 {
        if std::fs::read_to_string(log.path()).unwrap_or_default().matches("\nprompt").count() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(m.reserve_for("c3", AgentKind::Agy), Err(Reject::Limit));
    assert_eq!(m.reserve_for("c1", AgentKind::Codex), Err(Reject::Busy));
    m.shutdown_all().await;
}

#[tokio::test]
async fn failed_resume_starts_fresh_with_fallback() {
    let log = tmp();
    let m = SessionManager::new(factory(vec![("FAKE_RESUME_FAIL", "1".into()), ("FAKE_LOG", log.path().display().to_string())]));
    m.reserve_for("c1", AgentKind::Agy).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let start = Start { resume: Some("s-old".into()), fallback: Some(Fallback::of(Prompt::text("HISTORY + Q"))) };
    m.run_with("c1", AgentKind::Agy, std::env::temp_dir(), Prompt::text("Q"), start, tx).await;
    let evs = drain(&mut rx);
    assert!(matches!(evs.first(), Some(AgentEvent::Notice { code, .. }) if code == "context_moved"), "{evs:?}");
    assert!(evs.contains(&AgentEvent::Session { conv_id: "c1".into(), agent: AgentKind::Agy, native_id: "s1".into() }), "{evs:?}");
    assert!(matches!(evs.last(), Some(AgentEvent::TurnEnd { .. })), "{evs:?}");
    let l = std::fs::read_to_string(log.path()).unwrap();
    assert!(l.contains("load:s-old"), "{l}");
    assert!(l.contains("text:HISTORY + Q") && !l.contains("text:Q\n"), "{l}");
    m.shutdown_all().await;
}

#[tokio::test]
async fn resumed_session_is_reported_without_notice() {
    let m = SessionManager::new(factory(vec![]));
    m.reserve_for("c1", AgentKind::Agy).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.run_with("c1", AgentKind::Agy, std::env::temp_dir(), Prompt::text("Q"), Start { resume: Some("s-old".into()), fallback: None }, tx).await;
    let evs = drain(&mut rx);
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Notice { .. })), "{evs:?}");
    assert!(evs.contains(&AgentEvent::Session { conv_id: "c1".into(), agent: AgentKind::Agy, native_id: "s-old".into() }), "{evs:?}");
    m.shutdown_all().await;
}

#[tokio::test]
async fn no_resend_after_prompt_taken() {
    let log = tmp();
    let m = SessionManager::new(factory(vec![("FAKE_CRASH", "1".into()), ("FAKE_LOG", log.path().display().to_string())]));
    m.reserve_for("c1", AgentKind::Agy).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.run_with("c1", AgentKind::Agy, std::env::temp_dir(), Prompt::text("Q"), Start { resume: Some("s-old".into()), fallback: Some(Fallback::of(Prompt::text("H+Q"))) }, tx).await;
    let evs = drain(&mut rx);
    assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::Crashed, .. })), "{evs:?}");
    assert_eq!(std::fs::read_to_string(log.path()).unwrap().matches("\nprompt\n").count(), 1, "sent once");
}

#[tokio::test]
async fn discard_stops_all_agents_of_a_conversation() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_LOG", log.path().display().to_string())])).with_cancel_grace(Duration::from_millis(300)));
    turn(&m, "c1", AgentKind::Agy).await;
    turn(&m, "c1", AgentKind::Codex).await;
    turn(&m, "c2", AgentKind::Agy).await;
    m.discard("c1").await;
    assert_eq!(m.live().await, 1);
    m.shutdown_all().await;
}

#[tokio::test]
async fn discard_stops_a_running_turn() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_HANG_PROMPT", "1".into()), ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_LOG", log.path().display().to_string())])).with_cancel_grace(Duration::from_millis(300)));
    m.reserve_for("c1", AgentKind::Agy).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let t = tokio::spawn(async move { m2.run_reserved("c1", AgentKind::Agy, std::env::temp_dir(), Prompt::text("hi"), tx).await });
    wait_for(log.path(), "prompt").await;
    let pid = pid_from(log.path()).await;
    m.discard("c1").await;
    t.await.unwrap();
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert_eq!(m.live().await, 0);
    assert!(!alive(pid));
}

#[tokio::test]
async fn tool_output_is_merged_across_updates() {
    let (_c, rx_cancel) = oneshot::channel();
    let b = AcpBackend::spawn(cmd(&[("FAKE_TOOL_SPLIT", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel).await.expect("spawn");
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    b.shutdown().await;
    let evs = drain(&mut rx);
    let done: Vec<(String, String)> = evs.iter().filter_map(|e| if let AgentEvent::ToolDone { call_id, output, .. } = e { Some((call_id.clone(), output.clone())) } else { None }).collect();
    assert_eq!(done, vec![("t1".into(), "SPLIT-OUT".into()), ("t2".into(), "RAW-OUT".into()), ("t3".into(), String::new()), ("t5".into(), String::new()), ("t6".into(), String::new()), ("t4".into(), "BUILD-OK".into())]);
    let tools: Vec<(String, ToolKind, String)> = evs.iter().filter_map(|e| if let AgentEvent::Tool { call_id, kind, title, .. } = e { Some((call_id.clone(), *kind, title.clone())) } else { None }).collect();
    assert!(tools.contains(&("t3".into(), ToolKind::FileEdit, "/tmp/f.md".into())), "an edit is named by its paths: {tools:?}");
    assert!(tools.contains(&("t5".into(), ToolKind::FileEdit, "/tmp/d.md".into())), "a diff names its file: {tools:?}");
    assert!(tools.contains(&("t6".into(), ToolKind::FileEdit, "/tmp/x.md".into())), "one file once: {tools:?}");
    assert_eq!(tools.last(), Some(&("t4".into(), ToolKind::Command, "make".into())), "a late kind and title are sent again: {tools:?}");
}

// ---- review fixes: slots, blocking, observer

#[tokio::test]
async fn switch_at_capacity_evicts_the_idle_sibling() {
    let log = tmp();
    // c1 answers forever (FAKE_HANG_PROMPT only for c1's agent kind: Claude), c2 is idle on agy.
    let m = Arc::new(
        SessionManager::new(move |k: AgentKind| {
            let mut envs = vec![("FAKE_LOG".to_string(), log.path().display().to_string())];
            if k == AgentKind::Claude {
                envs.push(("FAKE_HANG_PROMPT".into(), "1".into()));
            }
            LaunchSpec { permission: Default::default(), kind: AgentKind::Agy, program: "node".into(), args: vec![fixture()], envs }
        })
        .with_max_live(2)
        .with_cancel_grace(Duration::from_millis(300)),
    );
    m.reserve_for("c1", AgentKind::Claude).unwrap();
    let m1 = m.clone();
    tokio::spawn(async move {
        let (tx, _rx) = mpsc::unbounded_channel();
        m1.run_reserved("c1", AgentKind::Claude, std::env::temp_dir(), Prompt::text("hang"), tx).await;
    });
    turn(&m, "c2", AgentKind::Agy).await;
    // c2 switches to Codex at capacity: its idle agy process makes room.
    let evs = {
        let (tx, mut rx) = mpsc::unbounded_channel();
        m.reserve_for("c2", AgentKind::Codex).expect("an idle process can make room");
        m.run_reserved("c2", AgentKind::Codex, std::env::temp_dir(), Prompt::text("hi"), tx).await;
        drain(&mut rx)
    };
    assert!(matches!(evs.last(), Some(AgentEvent::TurnEnd { .. })), "{evs:?}");
    assert_eq!(m.live().await, 2, "never more than the cap");
    m.shutdown_all().await;
}

#[tokio::test]
async fn starting_processes_count_toward_the_cap() {
    let m = SessionManager::new(factory(vec![])).with_max_live(1);
    m.reserve_for("c1", AgentKind::Agy).unwrap();
    assert_eq!(m.reserve_for("c2", AgentKind::Agy), Err(Reject::Limit), "c1's process is starting");
    m.release("c1", 1);
}

#[tokio::test]
async fn blocked_and_closing_refuse_reservations() {
    let m = SessionManager::new(factory(vec![]));
    m.block("c1");
    assert_eq!(m.reserve_for("c1", AgentKind::Agy), Err(Reject::Busy));
    let t2 = m.reserve_for("c2", AgentKind::Agy).unwrap();
    m.unblock("c1");
    let t1 = m.reserve_for("c1", AgentKind::Agy).unwrap();
    m.block_all(true);
    assert_eq!(m.reserve_for("c3", AgentKind::Agy), Err(Reject::Busy));
    m.block_all(false);
    m.release("c1", t1);
    m.release("c2", t2);
    m.shutdown_all().await;
    assert_eq!(m.reserve_for("c4", AgentKind::Agy), Err(Reject::Busy), "closing");
}

#[tokio::test]
async fn observer_sees_the_end_before_the_slot_is_free() {
    use std::sync::{Mutex as M, OnceLock, Weak};
    let me: Arc<OnceLock<Weak<SessionManager>>> = Arc::new(OnceLock::new());
    let seen: Arc<M<Vec<(String, bool)>>> = Arc::new(M::new(vec![]));
    let (me2, seen2) = (me.clone(), seen.clone());
    let m = Arc::new(SessionManager::new(factory(vec![])).with_observer(Arc::new(move |ev: &AgentEvent| {
        let running = me2.get().and_then(|w| w.upgrade()).is_some_and(|m| m.running("c1"));
        let name = format!("{ev:?}").split([' ', '{']).next().unwrap_or("").to_string();
        seen2.lock().unwrap().push((name, running));
    })));
    me.set(Arc::downgrade(&m)).ok();
    turn(&m, "c1", AgentKind::Agy).await;
    let s = seen.lock().unwrap().clone();
    assert!(s.iter().any(|(n, _)| n == "TextDelta"), "{s:?}");
    let end = s.iter().find(|(n, _)| n == "TurnEnd").expect("terminal observed");
    assert!(end.1, "observed while the turn still held its slot: {s:?}");
    m.shutdown_all().await;
}

// ---- second review: one-lock manager

#[tokio::test]
async fn stop_before_dispatch_gives_the_slot_back() {
    let m = SessionManager::new(factory(vec![])).with_max_live(1);
    let t = m.reserve_for("a", AgentKind::Agy).unwrap();
    assert!(m.cancel_turn("a", t).await);
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.run_reserved("a", AgentKind::Agy, std::env::temp_dir(), Prompt::text("hi"), tx).await;
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    let b = m.reserve_for("b", AgentKind::Agy).expect("the claim was given back");
    m.release("b", b);
    assert_eq!(m.live().await, 0);
}

#[tokio::test]
async fn displacing_a_process_never_kills_its_new_turn() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_LOG", log.path().display().to_string())])).with_max_live(2));
    turn(&m, "a", AgentKind::Agy).await;
    turn(&m, "b", AgentKind::Agy).await;
    // x displaces a (oldest idle) but is still planning; meanwhile a is used again.
    let tx_id = m.reserve_for("x", AgentKind::Agy).unwrap();
    turn(&m, "a", AgentKind::Agy).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    m.run_reserved("x", AgentKind::Agy, std::env::temp_dir(), Prompt::text("hi"), tx).await;
    let _ = tx_id;
    let p = pids(log.path());
    assert_eq!(p.len(), 4, "a, b, a again, x: {p:?}");
    assert!(running(p[2]), "a's new process survives x's start");
    assert!(m.live().await <= 2);
    m.shutdown_all().await;
}

#[tokio::test]
async fn a_stopping_process_keeps_its_slot_until_gone() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_IGNORE_EOF", "1".into()), ("FAKE_IGNORE_TERM", "1".into()), ("FAKE_LOG", log.path().display().to_string())])).with_max_live(1));
    turn(&m, "a", AgentKind::Agy).await;
    let m2 = m.clone();
    let reap = tokio::spawn(async move { m2.reap_idle(Duration::ZERO).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(m.reserve_for("b", AgentKind::Agy), Err(Reject::Wait), "a is still stopping: a slot frees soon");
    reap.await.unwrap();
    let b = m.reserve_for("b", AgentKind::Agy).expect("free once a is gone");
    m.release("b", b);
}

#[tokio::test]
async fn quit_waits_for_a_turn_still_being_planned() {
    let m = Arc::new(SessionManager::new(factory(vec![])));
    let t = m.reserve_for("a", AgentKind::Agy).unwrap();
    let m2 = m.clone();
    let quit = tokio::spawn(async move { m2.shutdown_all().await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!quit.is_finished(), "the reserved turn is admitted work");
    let (tx, _rx) = mpsc::unbounded_channel();
    m.run_reserved("a", AgentKind::Agy, std::env::temp_dir(), Prompt::text("hi"), tx).await;
    tokio::time::timeout(Duration::from_secs(5), quit).await.expect("quit returns once the turn ended").unwrap();
    let _ = t;
}

#[tokio::test]
async fn a_prompt_the_agent_never_answered_is_not_accepted() {
    let (_c, rx_cancel) = oneshot::channel();
    let b = Arc::new(AcpBackend::spawn(cmd(&[("FAKE_HANG_PROMPT", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts { cancel_grace: Duration::from_millis(300), ..SpawnOpts::default() }, rx_cancel).await.expect("spawn"));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let flag = Arc::new(AtomicBool::new(false));
    let run = tokio::spawn({
        let (b, flag) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, flag).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    flag.store(true, std::sync::atomic::Ordering::SeqCst);
    b.cancel(flag).await;
    let _ = run.await;
    let evs = drain(&mut rx);
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Accepted { .. })), "{evs:?}");
    b.shutdown().await;
}

// ---- third review

#[tokio::test(flavor = "multi_thread")]
async fn a_probe_permit_asked_outside_the_runtime_makes_room() {
    let m = Arc::new(SessionManager::new(factory(vec![])).with_max_live(1));
    turn(&m, "c1", AgentKind::Agy).await; // one idle process fills the only slot
    let m2 = m.clone();
    // A synchronous Tauri command runs on a plain thread, outside any Tokio runtime.
    let got = std::thread::spawn(move || m2.probe_permit().is_some()).join();
    // No panic; the probe waits (never two processes in one slot) while the idle process stops.
    assert_eq!(got.ok(), Some(false));
    let mut permit = None;
    for _ in 0..100 {
        let m3 = m.clone();
        permit = std::thread::spawn(move || m3.probe_permit().map(|_| ())).join().unwrap();
        if permit.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(permit.is_some(), "the slot is free once the idle process is gone");
    assert_eq!(m.live().await, 0);
    m.shutdown_all().await;
}

#[tokio::test]
async fn metadata_and_other_sessions_do_not_accept_a_prompt() {
    let (_c, rx_cancel) = oneshot::channel();
    let b = Arc::new(AcpBackend::spawn(cmd(&[("FAKE_META_ONLY", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts { cancel_grace: Duration::from_millis(300), ..SpawnOpts::default() }, rx_cancel).await.expect("spawn"));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let flag = Arc::new(AtomicBool::new(false));
    let run = tokio::spawn({
        let (b, flag) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, flag).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    flag.store(true, std::sync::atomic::Ordering::SeqCst);
    b.cancel(flag).await;
    let _ = run.await;
    let evs = drain(&mut rx);
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Accepted { .. })), "{evs:?}");
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::TextDelta { .. })), "another session's text is not this turn's: {evs:?}");
    b.shutdown().await;
}

#[tokio::test]
async fn a_turn_given_back_never_brings_its_evicted_process_back() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_LOG", log.path().display().to_string())])).with_max_live(1).with_cancel_grace(Duration::from_millis(300)));
    turn(&m, "a", AgentKind::Agy).await; // a is idle in the only slot
    let x = m.reserve_for("x", AgentKind::Agy).unwrap(); // a is stopped for x
    m.release("x", x); // x never runs
    let mut y = None;
    for _ in 0..100 {
        if let Ok(t) = m.reserve_for("y", AgentKind::Agy) {
            y = Some(t);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(y.is_some(), "the slot freed by a's exit is usable");
    assert_eq!(m.live().await, 0, "a was not put back");
    m.release("y", y.unwrap());
    m.shutdown_all().await;
}

#[cfg(unix)]
#[tokio::test]
async fn processes_never_exceed_the_cap() {
    let log = tmp();
    // A copy of the fake under its own name: only this test's processes are counted.
    let dir = tempfile::tempdir().unwrap();
    let mine = dir.path().join("cap-probe-agent.mjs");
    std::fs::copy(fixture(), &mine).unwrap();
    let script = mine.display().to_string();
    let logp = log.path().display().to_string();
    let m = Arc::new(
        SessionManager::new(move |_| LaunchSpec { permission: Default::default(), kind: AgentKind::Agy, program: "node".into(), args: vec![script.clone()], envs: vec![("FAKE_LOG".into(), logp.clone())] })
            .with_max_live(2)
            .with_cancel_grace(Duration::from_millis(300)),
    );
    turn(&m, "a", AgentKind::Agy).await;
    turn(&m, "b", AgentKind::Agy).await;
    let peak = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let watch = {
        let peak = peak.clone();
        tokio::spawn(async move {
            loop {
                let kids = std::process::Command::new("pgrep").args(["-f", "cap-probe-agent.mjs"]).output().map(|o| String::from_utf8_lossy(&o.stdout).lines().count()).unwrap_or(0);
                peak.fetch_max(kids, std::sync::atomic::Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
    };
    // Two new chats displace a and b; a probe asks for a slot meanwhile.
    for c in ["c", "d"] {
        let t = loop {
            match m.reserve_for(c, AgentKind::Agy) {
                Ok(t) => break t,
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        let m2 = m.clone();
        let c = c.to_string();
        tokio::spawn(async move {
            let (tx, _rx) = mpsc::unbounded_channel();
            m2.run_reserved(&c, AgentKind::Agy, std::env::temp_dir(), Prompt::text("hi"), tx).await;
        });
        let _ = t;
        let _ = m.probe_permit();
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    watch.abort();
    let peak = peak.load(std::sync::atomic::Ordering::SeqCst);
    assert!(peak <= 2, "at most 2 agent processes at once, saw {peak}");
    m.shutdown_all().await;
}

#[tokio::test]
async fn a_deleted_chat_leaves_no_lost_session_marker() {
    let m = SessionManager::new(factory(vec![])).with_cancel_grace(Duration::from_millis(300));
    turn(&m, "c1", AgentKind::Agy).await;
    m.reap_idle(Duration::ZERO).await; // c1's process is reaped: its session is lost
    assert!(m.discard("c1").await);
    let evs = turn(&m, "c1", AgentKind::Agy).await; // the id comes back for a new chat
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Notice { code, .. } if code == "context_lost")), "{evs:?}");
    m.shutdown_all().await;
}

// ---- plan 4: context numbers

use edgemate_lib::agent::telemetry::{ContextSample, Telemetry};

/// The limit for a CLI that hangs on purpose. It must leave the fake CLI time to start and log its
/// pid (and a non-hanging call time to answer) on a loaded machine, where starting a fresh .exe
/// can take more than 500 ms; the tests then fail with "no pid logged" or a wrong status.
const HANG_LIMIT: Duration = Duration::from_secs(2);

fn used(n: u64) -> Telemetry {
    Telemetry::Context(ContextSample { used: n, window: Some(1048576), compact_threshold: None, model: None })
}

async fn next_tel(rx: &mut mpsc::UnboundedReceiver<Telemetry>) -> Telemetry {
    tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("no telemetry").expect("channel closed")
}

async fn open(envs: &[(&str, String)], resume: Option<&str>) -> (AcpBackend, mpsc::UnboundedReceiver<Telemetry>) {
    let (_c, rx) = oneshot::channel();
    std::mem::forget(_c);
    let (ttx, trx) = mpsc::unbounded_channel();
    let b = AcpBackend::spawn_with(cmd(envs), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx, resume.map(String::from), ttx).await.expect("spawn");
    (b, trx)
}

#[tokio::test]
async fn usage_update_after_session_new_is_reported() {
    let (b, mut t) = open(&[("FAKE_USAGE", "1".into())], None).await;
    assert_eq!(next_tel(&mut t).await, used(0));
    b.shutdown().await;
}

#[tokio::test]
async fn usage_between_turns_is_reported() {
    let (b, mut t) = open(&[("FAKE_USAGE", "1".into())], None).await;
    assert_eq!(next_tel(&mut t).await, used(0));
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { .. })));
    // It arrives after the turn ended, when no turn listens.
    assert_eq!(next_tel(&mut t).await, used(5000));
    b.shutdown().await;
}

#[tokio::test]
async fn another_sessions_usage_during_load_is_ignored() {
    let (b, mut t) = open(&[("FAKE_USAGE_REPLAY", "1".into()), ("FAKE_USAGE_FOREIGN_ON_LOAD", "1".into())], Some("s-old")).await;
    assert_eq!(next_tel(&mut t).await, used(300), "the loaded session's last reading comes first and alone");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(t.try_recv().is_err(), "nothing else arrived");
    b.shutdown().await;
}

#[tokio::test]
async fn load_replay_keeps_only_last_usage() {
    let (b, mut t) = open(&[("FAKE_USAGE_REPLAY", "1".into())], Some("s-old")).await;
    assert_eq!(next_tel(&mut t).await, used(300));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(t.try_recv().ok(), None, "the replay's earlier readings are not sent");
    b.shutdown().await;
}

#[tokio::test]
async fn discard_agent_stops_idle_chats_of_that_agent_only() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_LOG", log.path().display().to_string())])).with_cancel_grace(Duration::from_millis(300)));
    turn(&m, "c1", AgentKind::Agy).await;
    turn(&m, "c1", AgentKind::Codex).await;
    turn(&m, "c2", AgentKind::Codex).await;
    assert_eq!(m.live().await, 3);
    assert!(m.discard_agent(AgentKind::Codex).await);
    assert_eq!(m.live().await, 1, "only the agy process is left");
    assert!(!m.at_capacity());
    m.shutdown_all().await;
}

#[tokio::test]
async fn discard_agent_stops_running_chats_of_that_agent() {
    let log = tmp();
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_HANG_PROMPT", "1".into()), ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_LOG", log.path().display().to_string())])).with_cancel_grace(Duration::from_millis(300)));
    m.reserve_for("c1", AgentKind::Agy).unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let t = tokio::spawn(async move { m2.run_reserved("c1", AgentKind::Agy, std::env::temp_dir(), Prompt::text("hi"), tx).await });
    wait_for(log.path(), "prompt").await;
    let pid = pid_from(log.path()).await;
    m.block_agent(AgentKind::Agy);
    assert!(m.discard_agent(AgentKind::Agy).await);
    t.await.unwrap();
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert_eq!(m.live().await, 0);
    assert!(!alive(pid));
}

#[tokio::test]
async fn discard_agent_gives_up_when_a_chat_does_not_stop() {
    let log = tmp();
    // The turn never ends on its own and the process ignores the cancel, so the wait runs out.
    let m = Arc::new(SessionManager::new(factory(vec![("FAKE_HANG_PROMPT", "1".into()), ("FAKE_IGNORE_EOF", "1".into()), ("FAKE_LOG", log.path().display().to_string())])).with_cancel_grace(Duration::from_secs(30)));
    m.reserve_for("c1", AgentKind::Agy).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let t = tokio::spawn(async move { m2.run_reserved("c1", AgentKind::Agy, std::env::temp_dir(), Prompt::text("hi"), tx).await });
    wait_for(log.path(), "prompt").await;
    let started = std::time::Instant::now();
    assert!(!m.discard_agent_within(AgentKind::Agy, Duration::from_millis(300)).await);
    assert!(started.elapsed() < Duration::from_secs(5));
    t.abort();
    m.shutdown_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fresh_process_telemetry_comes_after_the_context_moved_notice_was_handled() {
    use edgemate_lib::agent::telemetry::TelemetryMsg;
    use std::sync::Mutex;
    use std::time::Instant;
    let order: Arc<Mutex<Vec<&'static str>>> = Default::default();
    let (o_obs, o_tel) = (order.clone(), order.clone());
    // The recorder is slow with the notice (it resets the session row there).
    let observer: edgemate_lib::agent::manager::Observer = Arc::new(move |ev: &AgentEvent| {
        if matches!(ev, AgentEvent::Notice { code, .. } if code == "context_moved") {
            std::thread::sleep(Duration::from_millis(400));
            o_obs.lock().unwrap().push("reset");
        }
    });
    let sink: edgemate_lib::agent::telemetry::TelemetrySink = Arc::new(move |_m: TelemetryMsg| o_tel.lock().unwrap().push("telemetry"));
    let m = SessionManager::new(factory(vec![("FAKE_RESUME_FAIL", "1".into()), ("FAKE_USAGE", "1".into())])).with_observer(observer).with_telemetry(sink);
    m.reserve_for("c1", AgentKind::Agy).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let start = Start { resume: Some("s-old".into()), fallback: Some(Fallback::of(Prompt::text("HISTORY + Q"))) };
    let t = Instant::now();
    m.run_with("c1", AgentKind::Agy, std::env::temp_dir(), Prompt::text("Q"), start, tx).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let v = order.lock().unwrap().clone();
    assert_eq!(v.first(), Some(&"reset"), "the fresh process reported before the old session was reset: {v:?} after {:?}", t.elapsed());
    assert!(v.contains(&"telemetry"), "{v:?}");
    m.shutdown_all().await;
}

#[tokio::test]
async fn a_steered_reply_in_a_new_text_block_starts_a_paragraph() {
    let (_c, rx_cancel) = oneshot::channel();
    let b = AcpBackend::spawn(cmd(&[("FAKE_STEER_WAIT", "1".into()), ("FAKE_NEW_BLOCK", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel).await.expect("spawn");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let steer = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        b.steer(Prompt::text("BANANA")).await
    };
    let (_, r) = tokio::join!(b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))), steer);
    assert_eq!(r, Ok(()));
    let text: String = drain(&mut rx).into_iter().filter_map(|e| if let AgentEvent::TextDelta { text, .. } = e { Some(text) } else { None }).collect();
    assert_eq!(text, "Hello \n\nsteered:BANANA");
    b.shutdown().await;
}

#[tokio::test]
async fn a_late_refusal_names_the_message_it_is_about() {
    let (_c, rx_cancel) = oneshot::channel();
    let b = AcpBackend::spawn(cmd(&[("FAKE_STEER_WAIT", "1".into()), ("FAKE_STEER_REFUSE", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel).await.expect("spawn");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let steer = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        b.steer(Prompt { send_id: Some("s-1".into()), ..Prompt::text("BANANA") }).await
    };
    let (_, r) = tokio::join!(b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))), steer);
    assert_eq!(r, Ok(()));
    let evs = drain(&mut rx);
    assert!(evs.iter().any(|e| matches!(e, AgentEvent::Notice { code, .. } if code == "steer_refused:s-1")), "{evs:?}");
    b.shutdown().await;
}

#[tokio::test]
async fn a_message_sent_during_a_turn_joins_it() {
    let (_c, rx_cancel) = oneshot::channel();
    let b = AcpBackend::spawn(cmd(&[("FAKE_STEER_WAIT", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel).await.expect("spawn");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let steer = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        b.steer(Prompt::text("also BANANA")).await
    };
    let (_, r) = tokio::join!(b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))), steer);
    assert_eq!(r, Ok(()));
    let evs = drain(&mut rx);
    let text: String = evs.iter().filter_map(|e| if let AgentEvent::TextDelta { text, .. } = e { Some(text.clone()) } else { None }).collect();
    assert_eq!(text, "Hello steered:also BANANA", "the turn waits for the steered prompt: {evs:?}");
    assert_eq!(evs.iter().filter(|e| matches!(e, AgentEvent::TurnEnd { .. })).count(), 1, "one turn");
    b.shutdown().await;
}

#[tokio::test]
async fn steering_with_no_turn_running_is_refused() {
    let (_c, rx_cancel) = oneshot::channel();
    let b = AcpBackend::spawn(cmd(&[]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel).await.expect("spawn");
    assert_eq!(b.steer(Prompt::text("x")).await, Err(SteerError::NoTurn));
    b.shutdown().await;
}

#[tokio::test]
async fn a_command_that_ends_after_the_turn_still_reports_its_result() {
    let (_c, rx_cancel) = oneshot::channel();
    let (ttx, mut trx) = mpsc::unbounded_channel();
    let b = AcpBackend::spawn_with(cmd(&[("FAKE_ASYNC_TOOL", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel, None, ttx).await.expect("spawn");
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    let evs = drain(&mut rx);
    assert!(evs.iter().any(|e| matches!(e, AgentEvent::Tool { title, .. } if title == "sleep 12")), "{evs:?}");
    let late = loop {
        match tokio::time::timeout(Duration::from_secs(5), trx.recv()).await {
            Ok(Some(Telemetry::Idle(e))) => break e,
            Ok(Some(_)) => continue,
            _ => panic!("no late result"),
        }
    };
    assert!(matches!(late, AgentEvent::ToolDone { ref output, ok: true, .. } if output.contains("FG_DONE")), "{late:?}");
    b.shutdown().await;
}

#[tokio::test]
async fn a_late_result_during_the_next_turn_stays_with_the_earlier_answer() {
    let (_c, rx_cancel) = oneshot::channel();
    let (ttx, mut trx) = mpsc::unbounded_channel();
    let b = AcpBackend::spawn_with(cmd(&[("FAKE_ASYNC_TOOL", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel, None, ttx).await.expect("spawn");
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("one"), tx, Arc::new(AtomicBool::new(false))).await;
    drain(&mut rx);
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("two"), tx, Arc::new(AtomicBool::new(false))).await;
    let second = drain(&mut rx);
    assert!(!second.iter().any(|e| matches!(e, AgentEvent::Tool { .. } | AgentEvent::ToolDone { .. })), "{second:?}");
    let late = loop {
        match tokio::time::timeout(Duration::from_secs(5), trx.recv()).await {
            Ok(Some(Telemetry::Idle(e))) => break e,
            Ok(Some(_)) => continue,
            _ => panic!("no late result"),
        }
    };
    assert!(matches!(late, AgentEvent::ToolDone { ref call_id, .. } if call_id == "ta"), "{late:?}");
    b.shutdown().await;
}

#[tokio::test]
async fn the_agents_plan_is_reported() {
    use edgemate_lib::agent::StepState;
    let (_c, rx_cancel) = oneshot::channel();
    let b = AcpBackend::spawn(cmd(&[("FAKE_PLAN", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx_cancel).await.expect("spawn");
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    let plan = drain(&mut rx).into_iter().find_map(|e| if let AgentEvent::Plan { steps, .. } = e { Some(steps) } else { None }).expect("plan");
    assert_eq!(plan.iter().map(|s| (s.text.as_str(), s.state)).collect::<Vec<_>>(), vec![("Read", StepState::Done), ("Fix", StepState::Active), ("Test", StepState::Pending)]);
    b.shutdown().await;
}

#[tokio::test]
async fn in_ask_mode_a_turn_permission_waits_and_deny_rejects() {
    use edgemate_lib::agent::approval::{ApprovalAnswer, BROKER};
    let log = tempfile::NamedTempFile::new().unwrap();
    let mut sp = cmd(&[("FAKE_PERM_IN_TURN", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = tokio::sync::oneshot::channel();
    std::mem::forget(_c);
    let b = Arc::new(AcpBackend::spawn(sp, "c-ask".into(), std::env::temp_dir(), SpawnOpts::default(), crx).await.expect("spawn"));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let b2 = b.clone();
    let turn = tokio::spawn(async move { b2.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await });
    let (id, always) = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(AgentEvent::Approval { id, title, always, kind, .. }) = rx.recv().await {
                assert_eq!((kind, title.as_str()), (ToolKind::Command, "rm -rf build"));
                break (id, always);
            }
        }
    })
    .await
    .expect("an approval event");
    assert!(always);
    assert!(!std::fs::read_to_string(log.path()).unwrap_or_default().contains("turn-permission:"));
    assert!(BROKER.answer("c-ask", &id, ApprovalAnswer::Deny));
    tokio::time::timeout(Duration::from_secs(5), turn).await.expect("turn hung").unwrap();
    assert!(std::fs::read_to_string(log.path()).unwrap().contains("turn-permission:no"));
    b.shutdown().await;
}

#[tokio::test]
async fn a_mode_change_sets_agys_mode_and_full_answers_by_itself() {
    use edgemate_lib::agent::manager::AgentBackend;
    let log = tempfile::NamedTempFile::new().unwrap();
    let mut sp = cmd(&[("FAKE_PERM_IN_TURN", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = tokio::sync::oneshot::channel();
    std::mem::forget(_c);
    let b = AcpBackend::spawn(sp, "c-live".into(), std::env::temp_dir(), SpawnOpts::default(), crx).await.expect("spawn");
    b.set_permission(edgemate_lib::config::PermissionMode::Full);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false)))).await.expect("turn hung");
    let l = std::fs::read_to_string(log.path()).unwrap();
    assert!(l.contains("turn-permission:always") || l.contains("turn-permission:once"), "Full answers by itself: {l}");
    assert!(!l.contains("config:mode=accept-edits"), "{l}");
    b.set_permission(edgemate_lib::config::PermissionMode::Ask);
    b.shutdown().await;
}

/// agy 1.5.31, verified live: a message sent into a thinking turn takes it over; its permission is
/// refused; agy then never answers that prompt. A Deny there must still end the turn.
#[tokio::test]
async fn a_deny_after_a_message_sent_into_the_turn_still_ends_it() {
    use edgemate_lib::agent::approval::{ApprovalAnswer, BROKER};
    let log = tempfile::NamedTempFile::new().unwrap();
    let mut sp = cmd(&[("FAKE_STEER_THEN_PERM", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = tokio::sync::oneshot::channel();
    std::mem::forget(_c);
    let b = Arc::new(AcpBackend::spawn(sp, "c-merge".into(), std::env::temp_dir(), SpawnOpts::default(), crx).await.expect("spawn"));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let b2 = b.clone();
    let turn = tokio::spawn(async move { b2.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await });
    wait_for(log.path(), "prompt").await;
    b.steer(Prompt::text("more")).await.expect("steer taken");
    let id = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(AgentEvent::Approval { id, .. }) = rx.recv().await {
                break id;
            }
        }
    })
    .await
    .expect("an approval event");
    assert!(BROKER.answer("c-merge", &id, ApprovalAnswer::Deny));
    tokio::time::timeout(Duration::from_secs(5), turn).await.expect("the turn hung after the deny").unwrap();
    let l = std::fs::read_to_string(log.path()).unwrap();
    assert!(l.contains("merged-permission:deny"), "{l}");
    assert!(l.contains("cancel"), "Edgemate ended the prompt agy left open: {l}");
    b.shutdown().await;
}
