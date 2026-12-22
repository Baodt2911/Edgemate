use edgemate_lib::agent::claude::ClaudeBackend;
use edgemate_lib::agent::acp::{SpawnOpts, StartError};
use edgemate_lib::agent::launch::LaunchSpec;
use edgemate_lib::agent::manager::{AgentBackend, SessionManager, SteerError};
use edgemate_lib::agent::{AgentEvent, ErrorCode, Prompt, ToolKind};
use edgemate_lib::config::AgentKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

fn fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-claude.mjs").display().to_string()
}

fn spec(envs: &[(&str, String)]) -> LaunchSpec {
    LaunchSpec { permission: Default::default(), kind: AgentKind::Claude, program: "node".into(), args: vec![fixture()], envs: envs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
}

fn tmp() -> tempfile::NamedTempFile {
    tempfile::NamedTempFile::new().unwrap()
}

fn logged(log: &Path) -> String {
    std::fs::read_to_string(log).unwrap_or_default()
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

fn gone_soon(pid: u32) -> bool {
    for _ in 0..40 {
        if !running(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    false
}

async fn pid_from(log: &Path) -> u32 {
    for _ in 0..100 {
        if let Some(l) = logged(log).lines().find(|l| l.starts_with("pid:")) {
            return l[4..].trim().parse().unwrap();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no pid logged");
}

async fn wait_for(log: &Path, prefix: &str) {
    for _ in 0..100 {
        if logged(log).lines().any(|l| l.starts_with(prefix)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{prefix} not logged");
}

async fn start_with(envs: &[(&str, String)], opts: SpawnOpts, first: &Prompt) -> ClaudeBackend {
    let (c, rx) = oneshot::channel();
    std::mem::forget(c);
    ClaudeBackend::spawn(spec(envs), "c1".into(), std::env::temp_dir(), opts, rx, first).await.expect("spawn")
}

async fn start(envs: &[(&str, String)], opts: SpawnOpts) -> ClaudeBackend {
    start_with(envs, opts, &Prompt::text("hi")).await
}

fn quick() -> SpawnOpts {
    SpawnOpts { cancel_grace: Duration::from_millis(300), ..SpawnOpts::default() }
}

fn no_stop() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

#[tokio::test]
async fn streams_text_and_tools() {
    let b = start(&[], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, no_stop()).await;
    assert_eq!(
        drain(&mut rx),
        vec![
            AgentEvent::Session { conv_id: "c1".into(), agent: AgentKind::Claude, native_id: "s-1".into() },
            // Accepted with the first answer content (the init status proves nothing).
            AgentEvent::Accepted { conv_id: "c1".into() },
            AgentEvent::TextDelta { conv_id: "c1".into(), text: "Hello ".into() },
            AgentEvent::TextDelta { conv_id: "c1".into(), text: "world".into() },
            AgentEvent::Tool { conv_id: "c1".into(), call_id: "t1".into(), kind: ToolKind::Command, title: "ls".into() },
            AgentEvent::Tool { conv_id: "c1".into(), call_id: "t2".into(), kind: ToolKind::FileEdit, title: "/tmp/notes.md".into() },
            AgentEvent::Tool { conv_id: "c1".into(), call_id: "t3".into(), kind: ToolKind::Other, title: "WebFetch: https://example.com".into() },
            AgentEvent::ToolDone { conv_id: "c1".into(), call_id: "t1".into(), output: "a\nb".into(), exit_code: None, ok: false },
            AgentEvent::ToolDone { conv_id: "c1".into(), call_id: "t2".into(), output: String::new(), exit_code: None, ok: true },
            AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "end_turn".into() },
        ]
    );
    b.shutdown().await;
}

#[tokio::test]
async fn an_edit_id_reused_by_a_later_command_keeps_its_output() {
    let b = start(&[("FAKE_REUSE_EDIT_ID", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, no_stop()).await;
    drain(&mut rx);
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("again"), tx, no_stop()).await;
    let done: Vec<AgentEvent> = drain(&mut rx).into_iter().filter(|e| matches!(e, AgentEvent::ToolDone { .. })).collect();
    assert_eq!(done, vec![AgentEvent::ToolDone { conv_id: "c1".into(), call_id: "t2".into(), output: "/w".into(), exit_code: None, ok: true }]);
    b.shutdown().await;
}

#[tokio::test]
async fn session_id_is_reported_on_each_init() {
    let b = start(&[], SpawnOpts::default()).await;
    assert_eq!(b.native_id(), None, "no session before the first turn");
    let (tx, _rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("one"), tx.clone(), no_stop()).await;
    assert_eq!(b.native_id().as_deref(), Some("s-1"));
    b.prompt(Prompt::text("two"), tx, no_stop()).await;
    assert_eq!(b.native_id().as_deref(), Some("s-2"), "a new id after an init replaces the old one");
    b.shutdown().await;
}

#[tokio::test]
async fn sends_images_as_base64_blocks() {
    let log = tmp();
    let img = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
    std::fs::write(img.path(), [137u8, 80, 78, 71, 1, 2, 3]).unwrap();
    let b = start(&[("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "see [Image #1]".into(), images: vec![img.path().to_path_buf()], ..Default::default() };
    b.prompt(p, tx, no_stop()).await;
    let content = logged(log.path()).lines().find(|l| l.starts_with("content:")).unwrap()[8..].to_string();
    let v: serde_json::Value = serde_json::from_str(&content).unwrap();
    assert_eq!(v, serde_json::json!([{"type": "text", "text": "see [Image #1]"}, {"type": "image", "media_type": "image/png", "bytes": 7}]));
    b.shutdown().await;
}

#[tokio::test]
async fn first_prompt_sets_model_and_effort_flags() {
    let log = tmp();
    let first = Prompt { text: "hi".into(), model: Some("sonnet".into()), effort: Some("high".into()), ..Default::default() };
    let b = start_with(&[("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default(), &first).await;
    let argv = logged(log.path()).lines().find(|l| l.starts_with("argv:")).unwrap().to_string();
    assert!(argv.contains(r#""--model","sonnet""#) && argv.contains(r#""--effort","high""#), "{argv}");
    b.shutdown().await;
}

#[tokio::test]
async fn model_and_effort_changes_use_control_requests() {
    let log = tmp();
    let first = Prompt { text: "hi".into(), model: Some("default".into()), effort: Some("high".into()), ..Default::default() };
    let b = start_with(&[("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default(), &first).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    b.prompt(first.clone(), tx.clone(), no_stop()).await;
    assert!(!logged(log.path()).contains("set_model:"), "unchanged model must not be re-sent");
    let next = Prompt { text: "again".into(), model: Some("sonnet".into()), effort: Some("low".into()), ..Default::default() };
    b.prompt(next, tx, no_stop()).await;
    let l = logged(log.path());
    assert!(l.contains("set_model:sonnet") && l.contains("effort:low"), "{l}");
    let (sm, pr) = (l.find("set_model:sonnet").unwrap(), l.rfind("prompt").unwrap());
    assert!(sm < pr, "model must change before the turn is sent");
    b.shutdown().await;
}

#[tokio::test]
async fn stop_interrupts_the_turn() {
    let log = tmp();
    let b = Arc::new(start(&[("FAKE_HANG_TURN", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await);
    let flag = no_stop();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let t = tokio::spawn({
        let (b, f) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, f).await }
    });
    wait_for(log.path(), "prompt").await;
    flag.store(true, SeqCst);
    b.cancel(flag).await;
    t.await.unwrap();
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert!(logged(log.path()).lines().any(|l| l == "interrupt"));
    assert!(b.is_alive());
    b.shutdown().await;
}

#[tokio::test]
async fn stop_kills_a_claude_that_ignores_interrupt() {
    let log = tmp();
    let b = Arc::new(
        start(&[("FAKE_HANG_TURN", "1".into()), ("FAKE_IGNORE_INTERRUPT", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await,
    );
    let pid = pid_from(log.path()).await;
    let flag = no_stop();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let t = tokio::spawn({
        let (b, f) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, f).await }
    });
    wait_for(log.path(), "prompt").await;
    flag.store(true, SeqCst);
    let started = std::time::Instant::now();
    b.cancel(flag).await;
    t.await.unwrap();
    assert!(started.elapsed() < Duration::from_millis(1300));
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert!(gone_soon(pid));
    assert!(!b.is_alive());
}

#[tokio::test]
async fn crash_mid_turn_is_crashed() {
    let b = start(&[("FAKE_CRASH", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, no_stop()).await;
    let evs = drain(&mut rx);
    assert_eq!(evs.iter().find(|e| matches!(e, AgentEvent::TextDelta { .. })), Some(&AgentEvent::TextDelta { conv_id: "c1".into(), text: "Hello ".into() }));
    assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::Crashed, .. })), "{evs:?}");
    assert!(!b.is_alive());
}

#[tokio::test]
async fn auth_error_gets_login_hint() {
    let m = SessionManager::new(move |_| spec(&[("FAKE_AUTH_ERR", "1".into())]));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Claude, std::env::temp_dir(), "hi".into(), tx).await;
    let evs = drain(&mut rx);
    assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::AuthRequired, hint: Some(h), .. }) if h == "claude auth login"), "{evs:?}");
    assert!(!format!("{evs:?}").contains("/login"), "CLI text must not reach the UI");
    m.shutdown_all().await;
}

/// A permission mode other than Full: the request waits for the user's answer through the broker.
async fn ask_mode_answer(answer: edgemate_lib::agent::approval::ApprovalAnswer) -> (String, Vec<AgentEvent>) {
    ask_mode_answer_with(answer, false).await
}

async fn ask_mode_answer_with(answer: edgemate_lib::agent::approval::ApprovalAnswer, suggest: bool) -> (String, Vec<AgentEvent>) {
    use edgemate_lib::agent::approval::BROKER;
    let log = tmp();
    let mut envs = vec![("FAKE_ASK_PERMISSION", "1".to_string()), ("FAKE_LOG", log.path().display().to_string())];
    if suggest {
        envs.push(("FAKE_SUGGEST", "1".into()));
    }
    let mut sp = spec(&envs);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = oneshot::channel();
    std::mem::forget(_c);
    let b = Arc::new(ClaudeBackend::spawn(sp, "c-ask".into(), std::env::temp_dir(), SpawnOpts::default(), crx, &Prompt::text("hi")).await.expect("spawn"));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let b2 = b.clone();
    let turn = tokio::spawn(async move { b2.prompt(Prompt::text("hi"), tx, no_stop()).await });
    let id = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(AgentEvent::Approval { id, kind, title, always, .. }) = rx.recv().await {
                assert_eq!((kind, title.as_str()), (ToolKind::Command, "rm -rf build"));
                assert_eq!(always, suggest, "Always allow only when Claude suggests a rule");
                break id;
            }
        }
    })
    .await
    .expect("an approval event");
    assert!(!logged(log.path()).contains("permission:"), "nothing answered before the user");
    assert!(BROKER.answer("c-ask", &id, answer));
    tokio::time::timeout(Duration::from_secs(5), turn).await.expect("turn hung").unwrap();
    let evs = drain(&mut rx);
    let l = logged(log.path());
    b.shutdown().await;
    (l, evs)
}

#[tokio::test]
async fn in_ask_mode_a_request_waits_for_allow() {
    let (l, evs) = ask_mode_answer(edgemate_lib::agent::approval::ApprovalAnswer::Once).await;
    assert!(l.contains("permission:allow"), "{l}");
    assert!(evs.iter().any(|e| matches!(e, AgentEvent::ApprovalDone { .. })), "{evs:?}");
}

#[tokio::test]
async fn always_allow_sends_claudes_suggested_rules() {
    let (l, _) = ask_mode_answer_with(edgemate_lib::agent::approval::ApprovalAnswer::Always, true).await;
    assert!(l.contains("permission:allow:rules=1"), "{l}");
}

#[tokio::test]
async fn a_mode_change_applies_to_the_next_turn_of_a_live_session() {
    use edgemate_lib::agent::manager::AgentBackend;
    let log = tmp();
    let mut sp = spec(&[("FAKE_ASK_PERMISSION", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = oneshot::channel();
    std::mem::forget(_c);
    let b = ClaudeBackend::spawn(sp, "c-live".into(), std::env::temp_dir(), SpawnOpts::default(), crx, &Prompt::text("hi")).await.expect("spawn");
    b.set_permission(edgemate_lib::config::PermissionMode::Full);
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("hi"), tx, no_stop())).await.expect("turn hung");
    let l = logged(log.path());
    assert!(l.contains("set_permission_mode:bypassPermissions"), "{l}");
    assert!(l.contains("permission:allow"), "Full answers by itself: {l}");
    assert!(!drain(&mut rx).iter().any(|e| matches!(e, AgentEvent::Approval { .. })));
    b.shutdown().await;
}

#[tokio::test]
async fn a_refused_mode_change_never_runs_the_turn_in_the_old_mode() {
    use edgemate_lib::agent::manager::AgentBackend;
    let log = tmp();
    let mut sp = spec(&[("FAKE_REJECT_MODE", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Full;
    let (_c, crx) = oneshot::channel();
    std::mem::forget(_c);
    let b = ClaudeBackend::spawn(sp, "c-rej".into(), std::env::temp_dir(), SpawnOpts::default(), crx, &Prompt::text("hi")).await.expect("spawn");
    b.set_permission(edgemate_lib::config::PermissionMode::Ask);
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("hi"), tx, no_stop())).await.expect("turn hung");
    let evs = drain(&mut rx);
    assert!(matches!(evs.last(), Some(AgentEvent::Error { .. })), "{evs:?}");
    assert!(!logged(log.path()).lines().any(|l| l == "prompt"), "the question never went in Full access: {}", logged(log.path()));
    // And the next turn tries again (the CLI still is in its old mode).
    let (tx, _rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("again"), tx, no_stop())).await.expect("turn hung");
    assert_eq!(logged(log.path()).matches("set_permission_mode:manual").count(), 2);
    b.shutdown().await;
}

#[tokio::test]
async fn a_mode_change_during_a_turn_waits_for_the_next_turn() {
    use edgemate_lib::agent::manager::AgentBackend;
    let log = tmp();
    let mut sp = spec(&[("FAKE_ASK_PERMISSION", "1".into()), ("FAKE_PERM_DELAY", "300".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = oneshot::channel();
    std::mem::forget(_c);
    let b = Arc::new(ClaudeBackend::spawn(sp, "c-mid".into(), std::env::temp_dir(), SpawnOpts::default(), crx, &Prompt::text("hi")).await.expect("spawn"));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let b2 = b.clone();
    let turn = tokio::spawn(async move { b2.prompt(Prompt::text("hi"), tx, no_stop()).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    b.set_permission(edgemate_lib::config::PermissionMode::Full); // while the turn runs
    let id = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(AgentEvent::Approval { id, .. }) = rx.recv().await {
                break id;
            }
        }
    })
    .await
    .expect("the running turn still asks");
    assert!(edgemate_lib::agent::approval::BROKER.answer("c-mid", &id, edgemate_lib::agent::approval::ApprovalAnswer::Deny));
    tokio::time::timeout(Duration::from_secs(5), turn).await.expect("turn hung").unwrap();
    b.shutdown().await;
}

#[tokio::test]
async fn a_cli_crashing_while_a_request_waits_ends_the_turn() {
    use edgemate_lib::agent::manager::SessionManager;
    let log = tmp();
    let l = log.path().display().to_string();
    let m = SessionManager::new(move |_| {
        let mut s = spec(&[("FAKE_ASK_PERMISSION", "1".into()), ("FAKE_CRASH_ON_PERMISSION", "1".into()), ("FAKE_LOG", l.clone())]);
        s.permission = edgemate_lib::config::PermissionMode::Ask;
        s
    });
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(10), m.send("c9", AgentKind::Claude, std::env::temp_dir(), "hi".into(), tx)).await.expect("the turn never ended (deadlock)");
    let evs = drain(&mut rx);
    assert!(evs.iter().any(|e| matches!(e, AgentEvent::Approval { .. })), "a request was waiting when the CLI died: {evs:?}");
    assert!(evs.iter().any(|e| matches!(e, AgentEvent::Error { .. } | AgentEvent::TurnEnd { .. })), "{evs:?}");
    assert!(edgemate_lib::agent::approval::BROKER.pending("c9").is_empty());
    m.shutdown_all().await;
}

#[tokio::test]
async fn a_stale_stop_leaves_the_running_turns_requests_alone() {
    use edgemate_lib::agent::approval::{ApprovalAnswer, BROKER};
    use edgemate_lib::agent::manager::SessionManager;
    let m = Arc::new(SessionManager::new(move |_| {
        let mut s = spec(&[("FAKE_ASK_PERMISSION", "1".into())]);
        s.permission = edgemate_lib::config::PermissionMode::Ask;
        s
    }));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let turn = tokio::spawn(async move { m2.send("c8", AgentKind::Claude, std::env::temp_dir(), "hi".into(), tx).await });
    let id = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(AgentEvent::Approval { id, .. }) = rx.recv().await {
                break id;
            }
        }
    })
    .await
    .expect("an approval event");
    assert!(!m.cancel_turn("c8", 987_654).await, "not the running turn");
    assert_eq!(BROKER.pending("c8").len(), 1, "a stale Stop must not answer it");
    assert!(BROKER.answer("c8", &id, ApprovalAnswer::Deny));
    tokio::time::timeout(Duration::from_secs(5), turn).await.expect("turn hung").unwrap();
    m.shutdown_all().await;
}

#[tokio::test]
async fn in_ask_mode_a_request_can_be_denied() {
    let (l, _) = ask_mode_answer(edgemate_lib::agent::approval::ApprovalAnswer::Deny).await;
    assert!(l.contains("permission:deny"), "{l}");
}

#[tokio::test]
async fn permission_requests_are_allowed() {
    let log = tmp();
    let b = start(&[("FAKE_ASK_PERMISSION", "1".into()), ("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, no_stop()).await;
    assert!(logged(log.path()).contains("permission:allow"), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn missing_claude_is_not_found() {
    let m = SessionManager::new(|_| LaunchSpec { permission: Default::default(), kind: AgentKind::Claude, program: "claude-does-not-exist".into(), args: vec![], envs: vec![] });
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Claude, std::env::temp_dir(), "hi".into(), tx).await;
    let expected = if cfg!(windows) { "where claude" } else { "which claude" };
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::Error { code: ErrorCode::NotFound, hint: Some(h), .. }) if h == expected));
}

#[tokio::test]
async fn hung_start_times_out_and_the_process_is_gone() {
    let log = tmp();
    let (_c, rx) = oneshot::channel();
    let opts = SpawnOpts { start_timeout: HANG_LIMIT, ..SpawnOpts::default() };
    let r = ClaudeBackend::spawn(spec(&[("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]), "c1".into(), std::env::temp_dir(), opts, rx, &Prompt::text("hi")).await;
    assert_eq!(r.err(), Some(StartError::TimedOut));
    assert!(gone_soon(pid_from(log.path()).await));
}

#[tokio::test]
async fn shutdown_ends_the_process() {
    let log = tmp();
    let b = start(&[("FAKE_IGNORE_EOF", "1".into()), ("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let pid = pid_from(log.path()).await;
    b.shutdown().await;
    assert!(gone_soon(pid));
}

#[tokio::test]
async fn stop_works_when_claude_stops_reading() {
    let log = tmp();
    let b = Arc::new(start(&[("FAKE_STOP_READING", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await);
    let pid = pid_from(log.path()).await;
    wait_for(log.path(), "stopped-reading").await;
    let flag = no_stop();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let big = Prompt::text("x".repeat(3 * 1024 * 1024));
    let t = tokio::spawn({
        let (b, f) = (b.clone(), flag.clone());
        async move { b.prompt(big, tx, f).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    flag.store(true, SeqCst);
    let started = std::time::Instant::now();
    b.cancel(flag).await;
    tokio::time::timeout(Duration::from_secs(3), t).await.expect("Stop hung on a stalled reader").unwrap();
    assert!(started.elapsed() < Duration::from_millis(1300));
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert!(gone_soon(pid));
}

#[tokio::test]
async fn stop_while_a_model_change_is_pending_sends_nothing() {
    let log = tmp();
    let first = Prompt { text: "hi".into(), model: Some("default".into()), ..Default::default() };
    let b = Arc::new(start_with(&[("FAKE_SLOW_CONTROL", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick(), &first).await);
    let flag = no_stop();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "secret plan".into(), model: Some("sonnet".into()), ..Default::default() };
    let t = tokio::spawn({
        let (b, f) = (b.clone(), flag.clone());
        async move { b.prompt(p, tx, f).await }
    });
    wait_for(log.path(), "set_model:sonnet").await;
    flag.store(true, SeqCst);
    b.cancel(flag).await;
    t.await.unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await; // the slow reply arrives after Stop
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert!(!logged(log.path()).lines().any(|l| l == "prompt"), "the message left after Stop");
    b.shutdown().await;
}

#[tokio::test]
async fn rejected_model_change_fails_the_turn_and_is_retried() {
    let log = tmp();
    let first = Prompt { text: "hi".into(), model: Some("default".into()), ..Default::default() };
    let b = start_with(&[("FAKE_REJECT_MODEL", "1".into()), ("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default(), &first).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "hi".into(), model: Some("sonnet".into()), ..Default::default() };
    tokio::time::timeout(Duration::from_secs(5), b.prompt(p.clone(), tx.clone(), no_stop())).await.expect("turn hung");
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::Error { code: ErrorCode::RequestFailed, .. })));
    assert!(!logged(log.path()).lines().any(|l| l == "prompt"), "must not run on the old model");
    tokio::time::timeout(Duration::from_secs(5), b.prompt(p, tx, no_stop())).await.expect("turn hung");
    assert_eq!(logged(log.path()).matches("set_model:sonnet").count(), 2, "a refused choice is tried again");
    b.shutdown().await;
}

#[tokio::test]
async fn permission_after_stop_is_denied() {
    let log = tmp();
    let b = Arc::new(start(&[("FAKE_HANG_TURN", "1".into()), ("FAKE_ASK_PERMISSION_ON_INTERRUPT", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await);
    let flag = no_stop();
    let (tx, _rx) = mpsc::unbounded_channel();
    let t = tokio::spawn({
        let (b, f) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, f).await }
    });
    wait_for(log.path(), "prompt").await;
    flag.store(true, SeqCst);
    b.cancel(flag).await;
    t.await.unwrap();
    assert!(logged(log.path()).contains("late-permission:deny"), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn an_interrupt_acknowledgement_is_not_the_end_of_the_turn() {
    let log = tmp();
    let b = Arc::new(start(&[("FAKE_HANG_TURN", "1".into()), ("FAKE_INTERRUPT_ACK_ONLY", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await);
    let pid = pid_from(log.path()).await;
    let flag = no_stop();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let t = tokio::spawn({
        let (b, f) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, f).await }
    });
    wait_for(log.path(), "prompt").await;
    flag.store(true, SeqCst);
    let started = std::time::Instant::now();
    b.cancel(flag).await;
    t.await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(250), "turn ended on the ack after {:?}", started.elapsed());
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    assert!(gone_soon(pid), "a CLI that only acknowledged Stop keeps running");
}

#[tokio::test]
async fn a_model_change_abandoned_by_stop_is_sent_again() {
    let log = tmp();
    let first = Prompt { text: "hi".into(), model: Some("default".into()), ..Default::default() };
    let b = Arc::new(start_with(&[("FAKE_SLOW_CONTROL", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick(), &first).await);
    let flag = no_stop();
    let (tx, _rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "x".into(), model: Some("sonnet".into()), ..Default::default() };
    let t = tokio::spawn({
        let (b, f, tx) = (b.clone(), flag.clone(), tx.clone());
        async move { b.prompt(p, tx, f).await }
    });
    wait_for(log.path(), "set_model:sonnet").await;
    flag.store(true, SeqCst);
    b.cancel(flag).await;
    t.await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await; // the CLI applied sonnet after all
    let back = Prompt { text: "y".into(), model: Some("default".into()), ..Default::default() };
    tokio::time::timeout(Duration::from_secs(5), b.prompt(back, tx, no_stop())).await.expect("turn hung");
    assert!(logged(log.path()).contains("set_model:default"), "the session's model is unknown after an abandoned change: {}", logged(log.path()));
    b.shutdown().await;
}

async fn resume(envs: &[(&str, String)], id: &str) -> Result<ClaudeBackend, StartError> {
    let (_c, rx) = oneshot::channel();
    std::mem::forget(_c);
    ClaudeBackend::spawn_with(spec(envs), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx, &Prompt::text("x"), Some(id.to_string()), edgemate_lib::agent::telemetry::discard()).await
}

#[tokio::test]
async fn resume_passes_flag() {
    let log = tmp();
    let b = resume(&[("FAKE_LOG", log.path().display().to_string())], "s-9").await.expect("resumed");
    let argv = logged(log.path()).lines().find(|l| l.starts_with("argv:")).unwrap().to_string();
    assert!(argv.contains(r#""--resume","s-9""#), "{argv}");
    assert_eq!(b.native_id().as_deref(), Some("s-9"), "known before the first turn");
    b.shutdown().await;
}

#[tokio::test]
async fn unknown_session_is_resume_failed() {
    let r = resume(&[("FAKE_RESUME_FAIL", "1".into())], "s-gone").await;
    assert_eq!(r.err(), Some(StartError::ResumeFailed));
}

#[tokio::test]
async fn session_id_is_reported_before_the_answer_ends() {
    let b = start(&[("FAKE_HANG_TURN", "1".into())], quick()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let flag = no_stop();
    let b = Arc::new(b);
    let run = tokio::spawn({
        let (b, flag) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, flag).await }
    });
    let mut seen = vec![];
    while let Ok(Some(e)) = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await {
        let done = matches!(e, AgentEvent::Session { .. });
        seen.push(e);
        if done {
            break;
        }
    }
    assert!(seen.contains(&AgentEvent::Session { conv_id: "c1".into(), agent: AgentKind::Claude, native_id: "s-1".into() }), "{seen:?}");
    flag.store(true, SeqCst);
    b.cancel(flag).await;
    let _ = run.await;
    b.shutdown().await;
}

#[tokio::test]
async fn a_message_the_cli_never_read_is_not_accepted() {
    let log = tmp();
    let b = start(&[("FAKE_STOP_READING", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await;
    wait_for(log.path(), "stopped-reading").await; // the CLI reads nothing from here on
    let (tx, mut rx) = mpsc::unbounded_channel();
    let flag = no_stop();
    let b = Arc::new(b);
    let run = tokio::spawn({
        let (b, flag) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, flag).await }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    flag.store(true, SeqCst);
    b.cancel(flag).await;
    let _ = run.await;
    let evs = drain(&mut rx);
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Accepted { .. })), "{evs:?}");
    assert!(!logged(log.path()).contains("prompt"), "the fake never read the message");
    assert!(evs.iter().any(|e| matches!(e, AgentEvent::TurnEnd { stop_reason, .. } if stop_reason == "cancelled")), "{evs:?}");
    b.shutdown().await;
}

#[tokio::test]
async fn status_traffic_does_not_accept_a_message() {
    let log = tmp();
    let b = Arc::new(start(&[("FAKE_SYSTEM_ONLY", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let flag = no_stop();
    let run = tokio::spawn({
        let (b, flag) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, flag).await }
    });
    wait_for(log.path(), "status-only").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    flag.store(true, SeqCst);
    b.cancel(flag).await;
    let _ = run.await;
    let evs = drain(&mut rx);
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Accepted { .. })), "{evs:?}");
    b.shutdown().await;
}

use edgemate_lib::agent::telemetry::{ContextSample, RateSource, Telemetry, TelemetryTx};

/// The limit for a CLI that hangs on purpose. It must leave the fake CLI time to start and log its
/// pid (and a non-hanging call time to answer) on a loaded machine, where starting a fresh .exe
/// can take more than 500 ms; the tests then fail with "no pid logged" or a wrong status.
const HANG_LIMIT: Duration = Duration::from_secs(2);

async fn start_tel(envs: &[(&str, String)], opts: SpawnOpts) -> (ClaudeBackend, mpsc::UnboundedReceiver<Telemetry>) {
    let (c, rx) = oneshot::channel();
    std::mem::forget(c);
    let (ttx, trx): (TelemetryTx, _) = mpsc::unbounded_channel();
    let b = ClaudeBackend::spawn_with(spec(envs), "c1".into(), std::env::temp_dir(), opts, rx, &Prompt::text("hi"), None, ttx).await.expect("spawn");
    (b, trx)
}

async fn next_tel(rx: &mut mpsc::UnboundedReceiver<Telemetry>) -> Telemetry {
    tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("no telemetry").expect("channel closed")
}

async fn quiet(rx: &mut mpsc::UnboundedReceiver<Telemetry>) {
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(rx.try_recv().ok(), None, "no telemetry expected");
}

async fn turn_of(b: &ClaudeBackend) -> Vec<AgentEvent> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("hi"), tx, no_stop())).await.expect("turn hung");
    drain(&mut rx)
}

#[tokio::test]
async fn context_usage_is_reported_after_a_turn() {
    let log = tmp();
    let (b, mut t) = start_tel(&[("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    turn_of(&b).await;
    assert_eq!(next_tel(&mut t).await, Telemetry::Context(ContextSample { used: 1200, window: Some(200000), compact_threshold: Some(160000), model: None }));
    assert!(logged(log.path()).contains("ctx-request:ctx-1:summary"), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn no_threshold_when_auto_compact_is_off() {
    let (b, mut t) = start_tel(&[("FAKE_CTX_NO_AUTO", "1".into())], SpawnOpts::default()).await;
    turn_of(&b).await;
    assert_eq!(next_tel(&mut t).await, Telemetry::Context(ContextSample { used: 1200, window: Some(200000), compact_threshold: None, model: None }));
    b.shutdown().await;
}

#[tokio::test]
async fn compact_boundary_reports_compacted() {
    let (b, mut t) = start_tel(&[("FAKE_COMPACT", "1".into())], SpawnOpts::default()).await;
    turn_of(&b).await;
    assert_eq!(next_tel(&mut t).await, Telemetry::Compacted);
    assert!(matches!(next_tel(&mut t).await, Telemetry::Context(_)));
    b.shutdown().await;
}

#[tokio::test]
async fn context_request_does_not_block_turn_end() {
    let (b, mut t) = start_tel(&[("FAKE_CTX_HANG", "1".into())], SpawnOpts::default()).await;
    let first = turn_of(&b).await;
    assert!(matches!(first.last(), Some(AgentEvent::TurnEnd { .. })), "{first:?}");
    // A second prompt runs while the first answer is still outstanding; the late answer is dropped.
    let second = turn_of(&b).await;
    assert!(matches!(second.last(), Some(AgentEvent::TurnEnd { .. })), "{second:?}");
    quiet(&mut t).await;
    b.shutdown().await;
}

#[tokio::test]
async fn no_context_request_after_cancel_or_auth_error() {
    let log = tmp();
    let (b, mut t) = start_tel(&[("FAKE_AUTH_ERR", "1".into()), ("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let ev = turn_of(&b).await;
    assert!(matches!(ev.last(), Some(AgentEvent::Error { code: ErrorCode::AuthRequired, .. })), "{ev:?}");
    quiet(&mut t).await;
    b.shutdown().await;
    assert!(!logged(log.path()).contains("ctx-request"), "{}", logged(log.path()));

    let log = tmp();
    let (b, mut t) = start_tel(&[("FAKE_HANG_TURN", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await;
    let b = Arc::new(b);
    let stop = no_stop();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let run = tokio::spawn({
        let (b, stop) = (b.clone(), stop.clone());
        async move { b.prompt(Prompt::text("hi"), tx, stop).await }
    });
    wait_for(log.path(), "prompt").await;
    stop.store(true, SeqCst);
    b.cancel(stop).await;
    tokio::time::timeout(Duration::from_secs(5), run).await.expect("turn hung").unwrap();
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "cancelled"));
    quiet(&mut t).await;
    assert!(!logged(log.path()).contains("ctx-request"), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn context_answer_without_a_turn_is_handled() {
    // The answer always comes after the turn is over; it must still reach the sink.
    let (b, mut t) = start_tel(&[], SpawnOpts::default()).await;
    turn_of(&b).await;
    assert!(matches!(next_tel(&mut t).await, Telemetry::Context(_)));
    b.shutdown().await;
}

fn is_rate(t: &Telemetry) -> Option<&serde_json::Value> {
    match t {
        Telemetry::RateLimit(RateSource::ClaudeEvent(v)) => Some(v),
        _ => None,
    }
}

/// The next telemetry item that is a rate limit (context answers may come between).
async fn next_rate(rx: &mut mpsc::UnboundedReceiver<Telemetry>) -> serde_json::Value {
    loop {
        let t = next_tel(rx).await;
        if let Some(v) = is_rate(&t) {
            return v.clone();
        }
    }
}

#[tokio::test]
async fn rate_limit_event_is_forwarded_without_a_turn() {
    let info = r#"{"status":"allowed","utilization":0.4,"rateLimitType":"five_hour","resetsAt":4102444800}"#;
    let (b, mut t) = start_tel(&[("FAKE_RATE_EVENT", info.into()), ("FAKE_RATE_IDLE", "1".into())], SpawnOpts::default()).await;
    turn_of(&b).await;
    let inside = next_rate(&mut t).await;
    assert_eq!(inside["utilization"], 0.4);
    // The second event arrives after the turn ended: no turn is running, it still reaches the sink.
    let idle = next_rate(&mut t).await;
    assert_eq!(idle["rateLimitType"], "seven_day");
    b.shutdown().await;
}

#[tokio::test]
async fn rate_limit_event_with_unknown_keys_is_forwarded() {
    let info = r#"{"shiny":{"new":[1,2]},"status":7}"#;
    let (b, mut t) = start_tel(&[("FAKE_RATE_EVENT", info.into())], SpawnOpts::default()).await;
    let ev = turn_of(&b).await;
    assert!(matches!(ev.last(), Some(AgentEvent::TurnEnd { .. })), "{ev:?}");
    assert_eq!(next_rate(&mut t).await["shiny"]["new"][1], 2);
    b.shutdown().await;
}

async fn error_code_for(mode: &str) -> ErrorCode {
    let (b, _t) = start_tel(&[("FAKE_RESULT_ERR", mode.into())], SpawnOpts::default()).await;
    let ev = turn_of(&b).await;
    b.shutdown().await;
    match ev.last() {
        Some(AgentEvent::Error { code, hint, .. }) => {
            assert_eq!(hint, &None);
            *code
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn quota_error_from_rate_limit_assistant_error() {
    assert_eq!(error_code_for("assistant").await, ErrorCode::QuotaExceeded);
}

#[tokio::test]
async fn quota_error_from_429() {
    assert_eq!(error_code_for("429").await, ErrorCode::QuotaExceeded);
}

#[tokio::test]
async fn quota_error_from_rejected_event() {
    assert_eq!(error_code_for("rejected_event").await, ErrorCode::QuotaExceeded);
    // The rejection is also forwarded as telemetry.
    let (b, mut t) = start_tel(&[("FAKE_RESULT_ERR", "rejected_event".into())], SpawnOpts::default()).await;
    turn_of(&b).await;
    assert_eq!(next_rate(&mut t).await["status"], "rejected");
    b.shutdown().await;
}

#[tokio::test]
async fn plain_error_stays_request_failed() {
    assert_eq!(error_code_for("plain").await, ErrorCode::RequestFailed);
    assert_eq!(error_code_for("allowed_event").await, ErrorCode::RequestFailed);
}

#[tokio::test]
async fn a_steered_reply_in_a_new_text_block_starts_a_paragraph() {
    let b = start(&[("FAKE_STEER_WAIT", "1".into()), ("FAKE_NEW_BLOCK", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let steer = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        b.steer(Prompt::text("BANANA")).await
    };
    let (_, r) = tokio::join!(b.prompt(Prompt::text("hi"), tx, no_stop()), steer);
    assert_eq!(r, Ok(()));
    let text: String = drain(&mut rx).into_iter().filter_map(|e| if let AgentEvent::TextDelta { text, .. } = e { Some(text) } else { None }).collect();
    assert_eq!(text, "Hello \n\nsteered:BANANA");
    b.shutdown().await;
}

#[tokio::test]
async fn a_message_sent_during_a_turn_joins_it() {
    let b = start(&[("FAKE_STEER_WAIT", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let steer = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        b.steer(Prompt::text("also BANANA")).await
    };
    let (_, r) = tokio::join!(b.prompt(Prompt::text("hi"), tx, no_stop()), steer);
    assert_eq!(r, Ok(()));
    let text: String = drain(&mut rx).into_iter().filter_map(|e| if let AgentEvent::TextDelta { text, .. } = e { Some(text) } else { None }).collect();
    assert_eq!(text, "Hello steered:also BANANA");
    b.shutdown().await;
}

#[tokio::test]
async fn steering_with_no_turn_running_is_refused() {
    let b = start(&[], SpawnOpts::default()).await;
    assert_eq!(b.steer(Prompt::text("x")).await, Err(SteerError::NoTurn));
    b.shutdown().await;
}

#[tokio::test]
async fn the_manager_steers_the_running_turn_of_a_conversation() {
    let m = SessionManager::new(move |_| spec(&[("FAKE_STEER_WAIT", "1".into())]));
    assert_eq!(m.steer("c1", Prompt::text("early")).await, Err(SteerError::NoTurn), "nothing runs yet");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let steer = async {
        // Until the process runs the turn there is nothing to join; then it joins.
        for _ in 0..100 {
            // Never another agent's or another turn's message, also once the process takes messages.
            let turn = m.turn_of("c1");
            assert_eq!(m.steer_turn("c1", turn, Some(AgentKind::Codex), Prompt::text("NOT-FOR-CLAUDE")).await, Err(SteerError::NoTurn));
            assert_eq!(m.steer_turn("c1", Some(u64::MAX), None, Prompt::text("NOT-THIS-TURN")).await, Err(SteerError::NoTurn));
            match m.steer("c1", Prompt::text("BANANA")).await {
                Err(SteerError::NoTurn) => tokio::time::sleep(Duration::from_millis(50)).await,
                r => return r,
            }
        }
        Err(SteerError::NoTurn)
    };
    let (_, r) = tokio::join!(m.send("c1", AgentKind::Claude, std::env::temp_dir(), "hi".into(), tx), steer);
    assert_eq!(r, Ok(()));
    let text: String = drain(&mut rx).into_iter().filter_map(|e| if let AgentEvent::TextDelta { text, .. } = e { Some(text) } else { None }).collect();
    assert_eq!(text, "Hello steered:BANANA");
    assert_eq!(m.steer("c1", Prompt::text("late")).await, Err(SteerError::NoTurn), "the turn is over");
    m.shutdown_all().await;
}

#[tokio::test]
async fn subagents_and_background_commands_are_reported_and_foreground_commands_are_not() {
    use edgemate_lib::agent::{TaskKind, TaskState};
    let (b, mut t) = start_tel(&[("FAKE_TASKS", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, no_stop()).await;
    let evs = drain(&mut rx);
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Tool { .. } | AgentEvent::ToolDone { .. } | AgentEvent::Plan { .. })), "the subagent's calls and plan are not the answer's: {evs:?}");
    let tasks: Vec<(String, TaskKind, String, bool, TaskState, Option<String>)> = evs
        .into_iter()
        .filter_map(|e| if let AgentEvent::Task { id, kind, title, background, state, detail, .. } = e { Some((id, kind, title, background, state, detail)) } else { None })
        .collect();
    assert_eq!(
        tasks,
        vec![
            ("a1".into(), TaskKind::Subagent, "general-purpose: Count files".into(), false, TaskState::Running, None),
            ("a1".into(), TaskKind::Subagent, "general-purpose: Count files".into(), false, TaskState::Running, Some("ls | wc -l".into())),
            ("a1".into(), TaskKind::Subagent, "general-purpose: Count files".into(), false, TaskState::Running, Some("TodoWrite".into())),
            ("a1".into(), TaskKind::Subagent, "general-purpose: Count files".into(), false, TaskState::Running, Some("Bash".into())),
            ("a1".into(), TaskKind::Subagent, "general-purpose: Count files".into(), false, TaskState::Done, None),
            ("a1".into(), TaskKind::Subagent, "general-purpose: Count files".into(), false, TaskState::Done, Some("There are 0 files".into())),
            ("b1".into(), TaskKind::Shell, "Sleep 25 then echo".into(), true, TaskState::Running, None),
        ]
    );
    // The background command ends after the turn: it comes outside the turn.
    let mut idle = vec![];
    while idle.len() < 2 {
        match tokio::time::timeout(Duration::from_secs(5), t.recv()).await {
            Ok(Some(Telemetry::Idle(AgentEvent::Task { id, state, .. }))) => idle.push((id, state)),
            Ok(Some(_)) => {}
            _ => break,
        }
    }
    assert_eq!(idle, vec![("b1".to_string(), TaskState::Done), ("b1".to_string(), TaskState::Done)]);
    b.shutdown().await;
}

#[tokio::test]
async fn a_turn_the_agent_starts_by_itself_after_a_background_task_is_reported() {
    let (b, mut t) = start_tel(&[("FAKE_TASKS", "1".into()), ("FAKE_AUTO_TURN", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, no_stop()).await;
    drain(&mut rx);
    let mut idle = vec![];
    loop {
        match tokio::time::timeout(Duration::from_secs(5), t.recv()).await {
            Ok(Some(Telemetry::Idle(e))) => {
                let end = matches!(e, AgentEvent::TurnEnd { .. });
                if !matches!(e, AgentEvent::Task { .. }) {
                    idle.push(e);
                }
                if end {
                    break;
                }
            }
            Ok(Some(_)) => {}
            _ => break,
        }
    }
    assert_eq!(
        idle,
        vec![
            AgentEvent::AutoTurn { conv_id: "c1".into(), agent: AgentKind::Claude },
            AgentEvent::Session { conv_id: "c1".into(), agent: AgentKind::Claude, native_id: "s-1".into() },
            AgentEvent::TextDelta { conv_id: "c1".into(), text: "BG done".into() },
            AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "end_turn".into() },
        ]
    );
    // A message sent afterwards is a normal turn again.
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("again"), tx, no_stop()).await;
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { .. })));
    b.shutdown().await;
}

#[tokio::test]
async fn status_traffic_after_the_answer_opens_no_turn_of_its_own() {
    let (b, mut t) = start_tel(&[("FAKE_STRAY_STATE", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, no_stop()).await;
    drain(&mut rx);
    let deadline = tokio::time::Instant::now() + Duration::from_millis(600);
    while let Ok(Some(m)) = tokio::time::timeout_at(deadline, t.recv()).await {
        assert!(!matches!(m, Telemetry::Idle(AgentEvent::AutoTurn { .. })), "a phantom turn was opened");
    }
    // And the next message is an ordinary turn (not refused as busy).
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("again"), tx, no_stop()).await;
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { .. })));
    b.shutdown().await;
}

#[tokio::test]
async fn a_turn_the_agent_started_keeps_the_chat_busy_until_it_ends() {
    let m = SessionManager::new(move |_| spec(&[]));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Claude, std::env::temp_dir(), "hi".into(), tx).await;
    drain(&mut rx);
    assert!(m.begin_auto("c1", AgentKind::Claude));
    assert!(!m.begin_auto("c1", AgentKind::Claude), "one at a time");
    assert!(m.reserve_for("c1", AgentKind::Claude).is_err(), "a send waits");
    assert!(m.running("c1"));
    m.end_auto("c1");
    assert!(!m.running("c1"));
    assert!(!m.begin_auto("c2", AgentKind::Claude), "no live process: nothing started by itself");
    m.shutdown_all().await;
}
