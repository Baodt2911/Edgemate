use edgemate_lib::agent::codex::CodexBackend;
use edgemate_lib::agent::acp::{SpawnOpts, StartError};
use edgemate_lib::agent::launch::LaunchSpec;
use edgemate_lib::agent::manager::{AgentBackend, SessionManager, SteerError};
use edgemate_lib::agent::{AgentEvent, ErrorCode, Prompt, SkillRef, ToolKind};
use edgemate_lib::config::AgentKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

fn fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-codex.mjs").display().to_string()
}

fn spec(envs: &[(&str, String)]) -> LaunchSpec {
    LaunchSpec { permission: Default::default(), kind: AgentKind::Codex, program: "node".into(), args: vec![fixture()], envs: envs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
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

async fn start(envs: &[(&str, String)], opts: SpawnOpts) -> CodexBackend {
    let (_c, rx) = oneshot::channel();
    std::mem::forget(_c);
    CodexBackend::spawn(spec(envs), "c1".into(), std::env::temp_dir(), opts, rx).await.expect("spawn")
}

fn quick() -> SpawnOpts {
    SpawnOpts { cancel_grace: Duration::from_millis(300), ..SpawnOpts::default() }
}

#[tokio::test]
async fn streams_text_and_tools() {
    let log = tmp();
    let b = start(&[("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    assert_eq!(
        drain(&mut rx),
        vec![
            AgentEvent::Accepted { conv_id: "c1".into() },
            AgentEvent::TextDelta { conv_id: "c1".into(), text: "Hello ".into() },
            AgentEvent::TextDelta { conv_id: "c1".into(), text: "world".into() },
            AgentEvent::Tool { conv_id: "c1".into(), call_id: "c1".into(), kind: ToolKind::Command, title: "ls".into() },
            AgentEvent::ToolDone { conv_id: "c1".into(), call_id: "c1".into(), output: "a\nb".into(), exit_code: Some(2), ok: false },
            AgentEvent::Tool { conv_id: "c1".into(), call_id: "f1".into(), kind: ToolKind::FileEdit, title: "/tmp/notes.md".into() },
            // Every changed path is known at the end: the title takes them all, once.
            AgentEvent::Tool { conv_id: "c1".into(), call_id: "f1".into(), kind: ToolKind::FileEdit, title: "/tmp/notes.md\n/tmp/b.md".into() },
            AgentEvent::ToolDone { conv_id: "c1".into(), call_id: "f1".into(), output: String::new(), exit_code: None, ok: true },
            AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "end_turn".into() },
        ]
    );
    assert_eq!(b.native_id().as_deref(), Some("th-1"), "the thread id is the session id");
    let thread = logged(log.path()).lines().find(|l| l.starts_with("thread:")).unwrap().to_string();
    assert!(thread.contains(r#""sandbox":"danger-full-access""#) && thread.contains(r#""approvalPolicy":"never""#), "{thread}");
    b.shutdown().await;
}

#[tokio::test]
async fn sends_images_and_skills_as_user_input() {
    let log = tmp();
    let b = start(&[("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let p = Prompt {
        text: "look [Image #1] $s".into(),
        images: vec![PathBuf::from("/tmp/a.png")],
        skills: vec![SkillRef { name: "s".into(), path: "/p".into() }],
        ..Default::default()
    };
    b.prompt(p, tx, Arc::new(AtomicBool::new(false))).await;
    let turn = logged(log.path()).lines().find(|l| l.starts_with("turn:")).unwrap()[5..].to_string();
    let v: serde_json::Value = serde_json::from_str(&turn).unwrap();
    assert_eq!(
        v["input"],
        serde_json::json!([
            {"type": "text", "text": "look [Image #1] $s", "text_elements": []},
            {"type": "localImage", "path": "/tmp/a.png"},
            {"type": "skill", "name": "s", "path": "/p"}
        ])
    );
    b.shutdown().await;
}

#[tokio::test]
async fn passes_model_and_effort_per_turn() {
    let log = tmp();
    let b = start(&[("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let p = Prompt { text: "hi".into(), model: Some("gpt-x".into()), effort: Some("high".into()), ..Default::default() };
    b.prompt(p, tx, Arc::new(AtomicBool::new(false))).await;
    let turn = logged(log.path());
    assert!(turn.contains(r#""model":"gpt-x""#) && turn.contains(r#""effort":"high""#), "{turn}");
    b.shutdown().await;
}

#[tokio::test]
async fn stop_interrupts_the_turn() {
    let log = tmp();
    let b = Arc::new(start(&[("FAKE_HANG_TURN", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await);
    let flag = Arc::new(AtomicBool::new(false));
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
    assert!(logged(log.path()).contains("interrupt:tu-1"));
    assert!(b.is_alive(), "a clean interrupt keeps the session");
    b.shutdown().await;
}

#[tokio::test]
async fn stop_kills_a_codex_that_ignores_interrupt() {
    let log = tmp();
    let b = Arc::new(
        start(&[("FAKE_HANG_TURN", "1".into()), ("FAKE_IGNORE_INTERRUPT", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await,
    );
    let pid = pid_from(log.path()).await;
    let flag = Arc::new(AtomicBool::new(false));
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
    assert!(gone_soon(pid), "codex still running after the grace");
    assert!(!b.is_alive());
}

#[tokio::test]
async fn crash_mid_turn_is_crashed() {
    let b = start(&[("FAKE_CRASH", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    let evs = drain(&mut rx);
    assert_eq!(evs.iter().find(|e| matches!(e, AgentEvent::TextDelta { .. })), Some(&AgentEvent::TextDelta { conv_id: "c1".into(), text: "Hello ".into() }));
    assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::Crashed, .. })), "{evs:?}");
    assert!(!b.is_alive());
}

#[tokio::test]
async fn unauthorized_turn_gets_login_hint() {
    let m = SessionManager::new(move |_| spec(&[("FAKE_AUTH_ERR", "1".into())]));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Codex, std::env::temp_dir(), "hi".into(), tx).await;
    let evs = drain(&mut rx);
    assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::AuthRequired, hint: Some(h), .. }) if h == "codex login"), "{evs:?}");
    m.shutdown_all().await;
}

#[tokio::test]
async fn approval_requests_are_accepted() {
    let log = tmp();
    let b = start(&[("FAKE_APPROVAL", "1".into()), ("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    assert!(logged(log.path()).contains(r#"approval:"accept""#), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn missing_codex_is_not_found() {
    let m = SessionManager::new(|_| LaunchSpec { permission: Default::default(), kind: AgentKind::Codex, program: "codex-does-not-exist".into(), args: vec![], envs: vec![] });
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", AgentKind::Codex, std::env::temp_dir(), "hi".into(), tx).await;
    let expected = if cfg!(windows) { "where codex" } else { "which codex" };
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::Error { code: ErrorCode::NotFound, hint: Some(h), .. }) if h == expected));
}

#[tokio::test]
async fn hung_start_times_out_and_the_process_is_gone() {
    let log = tmp();
    let (_c, rx) = oneshot::channel();
    let opts = SpawnOpts { start_timeout: HANG_LIMIT, ..SpawnOpts::default() };
    let r = CodexBackend::spawn(spec(&[("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]), "c1".into(), std::env::temp_dir(), opts, rx).await;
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
async fn stop_works_when_codex_stops_reading() {
    let log = tmp();
    let b = Arc::new(start(&[("FAKE_STOP_READING", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await);
    let pid = pid_from(log.path()).await;
    wait_for(log.path(), "stopped-reading").await;
    let flag = Arc::new(AtomicBool::new(false));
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
async fn late_events_from_an_old_turn_are_ignored() {
    let b = start(&[("FAKE_LATE_EVENTS", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("one"), tx.clone(), Arc::new(AtomicBool::new(false))).await;
    drain(&mut rx);
    b.prompt(Prompt::text("two"), tx, Arc::new(AtomicBool::new(false))).await;
    let evs = drain(&mut rx);
    assert!(!format!("{evs:?}").contains("LATE"), "{evs:?}");
    assert_eq!(evs.iter().filter(|e| matches!(e, AgentEvent::TextDelta { .. })).count(), 2, "{evs:?}");
    assert!(matches!(evs.last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "end_turn"));
    b.shutdown().await;
}

#[tokio::test]
async fn in_ask_mode_a_command_approval_waits_and_always_allows_for_the_session() {
    use edgemate_lib::agent::approval::{ApprovalAnswer, BROKER};
    let log = tmp();
    let mut sp = spec(&[("FAKE_APPROVAL", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = oneshot::channel();
    std::mem::forget(_c);
    let b = Arc::new(CodexBackend::spawn(sp, "c-ask".into(), std::env::temp_dir(), SpawnOpts::default(), crx).await.expect("spawn"));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let b2 = b.clone();
    let turn = tokio::spawn(async move { b2.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await });
    let (id, always) = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(AgentEvent::Approval { id, title, always, .. }) = rx.recv().await {
                assert_eq!(title, "rm -rf build");
                break (id, always);
            }
        }
    })
    .await
    .expect("an approval event");
    assert!(always, "codex offers accept for the session");
    assert!(!logged(log.path()).contains("approval:"), "nothing answered before the user");
    assert!(BROKER.answer("c-ask", &id, ApprovalAnswer::Always));
    tokio::time::timeout(Duration::from_secs(5), turn).await.expect("turn hung").unwrap();
    assert!(logged(log.path()).contains(r#"approval:"acceptForSession""#), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn in_ask_mode_a_sandbox_permission_request_waits_and_deny_grants_nothing() {
    use edgemate_lib::agent::approval::{ApprovalAnswer, BROKER};
    let log = tmp();
    let mut sp = spec(&[("FAKE_PERMISSIONS", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = oneshot::channel();
    std::mem::forget(_c);
    let b = Arc::new(CodexBackend::spawn(sp, "c-perm".into(), std::env::temp_dir(), SpawnOpts::default(), crx).await.expect("spawn"));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let b2 = b.clone();
    let turn = tokio::spawn(async move { b2.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await });
    let id = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(AgentEvent::Approval { id, .. }) = rx.recv().await {
                break id;
            }
        }
    })
    .await
    .expect("an approval event");
    assert!(!logged(log.path()).contains("permissions:"), "nothing granted before the user");
    assert!(BROKER.answer("c-perm", &id, ApprovalAnswer::Deny));
    tokio::time::timeout(Duration::from_secs(5), turn).await.expect("turn hung").unwrap();
    assert!(logged(log.path()).contains(r#"permissions:{"permissions":{},"scope":"turn"}"#), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn a_mode_change_goes_with_the_next_turn() {
    use edgemate_lib::agent::manager::AgentBackend;
    let log = tmp();
    let mut sp = spec(&[("FAKE_APPROVAL", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = oneshot::channel();
    std::mem::forget(_c);
    let b = CodexBackend::spawn(sp, "c-live".into(), std::env::temp_dir(), SpawnOpts::default(), crx).await.expect("spawn");
    b.set_permission(edgemate_lib::config::PermissionMode::Full);
    let (tx, _rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false)))).await.expect("turn hung");
    let l = logged(log.path());
    assert!(l.contains(r#"turn-perm:{"a":"never","s":"dangerFullAccess","r":null}"#), "{l}");
    assert!(l.contains(r#"approval:"accept""#), "Full answers by itself: {l}");
    b.shutdown().await;
}

#[tokio::test]
async fn in_ask_mode_always_grants_a_sandbox_permission_for_the_session() {
    use edgemate_lib::agent::approval::{ApprovalAnswer, BROKER};
    let log = tmp();
    let mut sp = spec(&[("FAKE_PERMISSIONS", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    sp.permission = edgemate_lib::config::PermissionMode::Ask;
    let (_c, crx) = oneshot::channel();
    std::mem::forget(_c);
    let b = Arc::new(CodexBackend::spawn(sp, "c-perm-s".into(), std::env::temp_dir(), SpawnOpts::default(), crx).await.expect("spawn"));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let b2 = b.clone();
    let turn = tokio::spawn(async move { b2.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await });
    let (id, always) = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(AgentEvent::Approval { id, always, .. }) = rx.recv().await {
                break (id, always);
            }
        }
    })
    .await
    .expect("an approval event");
    assert!(always, "Codex can grant it for the session");
    assert!(BROKER.answer("c-perm-s", &id, ApprovalAnswer::Always));
    tokio::time::timeout(Duration::from_secs(5), turn).await.expect("turn hung").unwrap();
    assert!(logged(log.path()).contains(r#"permissions:{"permissions":{"network":{"enabled":true}},"scope":"session"}"#), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn permissions_request_is_granted() {
    let log = tmp();
    let b = start(&[("FAKE_PERMISSIONS", "1".into()), ("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false)))).await.expect("turn hung");
    let l = logged(log.path());
    assert!(l.contains(r#"permissions:{"permissions":{"network":{"enabled":true}},"scope":"turn"}"#), "{l}");
    b.shutdown().await;
}

#[tokio::test]
async fn approval_after_stop_is_declined() {
    let log = tmp();
    let b = Arc::new(
        start(&[("FAKE_HANG_TURN", "1".into()), ("FAKE_APPROVAL_AFTER_STOP", "1".into()), ("FAKE_LOG", log.path().display().to_string())], quick()).await,
    );
    let flag = Arc::new(AtomicBool::new(false));
    let (tx, _rx) = mpsc::unbounded_channel();
    let t = tokio::spawn({
        let (b, f) = (b.clone(), flag.clone());
        async move { b.prompt(Prompt::text("hi"), tx, f).await }
    });
    wait_for(log.path(), "prompt").await;
    flag.store(true, SeqCst);
    b.cancel(flag).await;
    t.await.unwrap();
    assert!(logged(log.path()).contains(r#"late-approval:"cancel""#), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn events_of_another_thread_are_ignored_and_refused() {
    let log = tmp();
    let b = start(&[("FAKE_FOREIGN", "1".into()), ("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false)))).await.expect("turn hung");
    let evs = drain(&mut rx);
    assert!(!format!("{evs:?}").contains("FOREIGN"), "{evs:?}");
    assert_eq!(evs.iter().filter(|e| matches!(e, AgentEvent::TextDelta { .. })).count(), 2, "the foreign completion ended our turn: {evs:?}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(logged(log.path()).contains(r#"foreign-approval:"cancel""#), "{}", logged(log.path()));
    b.shutdown().await;
}

async fn resume(envs: &[(&str, String)], id: &str) -> Result<CodexBackend, StartError> {
    let (_c, rx) = oneshot::channel();
    std::mem::forget(_c);
    CodexBackend::spawn_with(spec(envs), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx, Some(id.to_string()), edgemate_lib::agent::telemetry::discard()).await
}

#[tokio::test]
async fn resume_uses_thread_resume() {
    let log = tmp();
    let b = resume(&[("FAKE_LOG", log.path().display().to_string())], "th-9").await.expect("resumed");
    let l = logged(log.path());
    let line = l.lines().find(|l| l.starts_with("resume:")).expect("thread/resume sent").to_string();
    assert!(line.contains(r#""threadId":"th-9""#) && line.contains(r#""sandbox":"danger-full-access""#) && line.contains(r#""approvalPolicy":"never""#), "{line}");
    assert!(!l.contains("thread:"), "no new thread is started");
    assert_eq!(b.native_id().as_deref(), Some("th-9"));
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("again"), tx, Arc::new(AtomicBool::new(false))).await;
    assert!(drain(&mut rx).contains(&AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "end_turn".into() }));
    b.shutdown().await;
}

#[tokio::test]
async fn unknown_thread_is_resume_failed() {
    let r = resume(&[("FAKE_RESUME_FAIL", "1".into())], "th-gone").await;
    assert_eq!(r.err(), Some(StartError::ResumeFailed));
}

#[tokio::test]
async fn a_refused_turn_start_is_not_accepted() {
    let b = start(&[("FAKE_TURN_START_ERR", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    let evs = drain(&mut rx);
    assert!(!evs.iter().any(|e| matches!(e, AgentEvent::Accepted { .. })), "{evs:?}");
    b.shutdown().await;
}

use edgemate_lib::agent::telemetry::{ContextSample, RateSource, Telemetry};

/// The limit for a CLI that hangs on purpose. It must leave the fake CLI time to start and log its
/// pid (and a non-hanging call time to answer) on a loaded machine, where starting a fresh .exe
/// can take more than 500 ms; the tests then fail with "no pid logged" or a wrong status.
const HANG_LIMIT: Duration = Duration::from_secs(2);

async fn start_tel(envs: &[(&str, String)]) -> (CodexBackend, mpsc::UnboundedReceiver<Telemetry>) {
    let (_c, rx) = oneshot::channel();
    std::mem::forget(_c);
    let (ttx, trx) = mpsc::unbounded_channel();
    let b = CodexBackend::spawn_with(spec(envs), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx, None, ttx).await.expect("spawn");
    (b, trx)
}

async fn next_tel(rx: &mut mpsc::UnboundedReceiver<Telemetry>) -> Telemetry {
    tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("no telemetry").expect("channel closed")
}

async fn one_turn(b: &CodexBackend, p: Prompt) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(p, tx, Arc::new(AtomicBool::new(false)))).await.expect("turn hung");
    drain(&mut rx);
}

fn sample(used: u64, window: Option<u64>, model: &str) -> Telemetry {
    Telemetry::Context(ContextSample { used, window, compact_threshold: None, model: Some(model.into()) })
}

#[tokio::test]
async fn token_usage_uses_last_not_total() {
    let (b, mut t) = start_tel(&[("FAKE_USAGE", "1".into())]).await;
    one_turn(&b, Prompt::text("hi")).await;
    assert_eq!(next_tel(&mut t).await, sample(4200, Some(258400), "gpt-fake"));
    b.shutdown().await;
}

#[tokio::test]
async fn token_usage_between_turns_is_reported() {
    let (b, mut t) = start_tel(&[("FAKE_USAGE_IDLE", "1".into())]).await;
    assert_eq!(next_tel(&mut t).await, sample(1500, Some(258400), "gpt-fake"));
    b.shutdown().await;
}

#[tokio::test]
async fn token_usage_during_resume_is_reported() {
    let (_c, rx) = oneshot::channel();
    std::mem::forget(_c);
    let (ttx, mut t) = mpsc::unbounded_channel();
    let b = CodexBackend::spawn_with(spec(&[("FAKE_USAGE_ON_RESUME", "1".into())]), "c1".into(), std::env::temp_dir(), SpawnOpts::default(), rx, Some("th-9".into()), ttx).await.expect("resumed");
    assert_eq!(next_tel(&mut t).await, sample(7000, Some(258400), "gpt-fake"));
    b.shutdown().await;
}

#[tokio::test]
async fn null_window_is_reported_as_none_with_model() {
    let (b, mut t) = start_tel(&[("FAKE_USAGE", "1".into()), ("FAKE_USAGE_NULL", "1".into())]).await;
    one_turn(&b, Prompt::text("hi")).await;
    assert_eq!(next_tel(&mut t).await, sample(4200, None, "gpt-fake"));
    b.shutdown().await;
}

#[tokio::test]
async fn rerouted_model_is_tracked() {
    let (b, mut t) = start_tel(&[("FAKE_USAGE", "1".into()), ("FAKE_REROUTE", "1".into())]).await;
    one_turn(&b, Prompt::text("hi")).await;
    assert_eq!(next_tel(&mut t).await, sample(4200, Some(258400), "gpt-rerouted"));
    b.shutdown().await;
}

#[tokio::test]
async fn the_model_asked_for_a_turn_is_the_current_model() {
    let (b, mut t) = start_tel(&[("FAKE_USAGE", "1".into())]).await;
    let mut p = Prompt::text("hi");
    p.model = Some("gpt-b".into());
    one_turn(&b, p).await;
    assert_eq!(next_tel(&mut t).await, sample(4200, Some(258400), "gpt-b"));
    b.shutdown().await;
}

#[tokio::test]
async fn other_thread_usage_is_ignored() {
    let (b, mut t) = start_tel(&[("FAKE_USAGE_OTHER", "1".into()), ("FAKE_USAGE", "1".into())]).await;
    one_turn(&b, Prompt::text("hi")).await;
    assert_eq!(next_tel(&mut t).await, sample(4200, Some(258400), "gpt-fake"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(t.try_recv().ok(), None);
    b.shutdown().await;
}

#[tokio::test]
async fn compaction_item_reports_compacted() {
    let (b, mut t) = start_tel(&[("FAKE_COMPACT", "1".into())]).await;
    one_turn(&b, Prompt::text("hi")).await;
    assert_eq!(next_tel(&mut t).await, Telemetry::Compacted);
    b.shutdown().await;
}

const PUSH: &str = r#"{"rateLimits":{"limitId":"codex","primary":{"usedPercent":61,"windowDurationMins":300,"resetsAt":4102444800}}}"#;

#[tokio::test]
async fn push_without_thread_id_is_forwarded_when_idle() {
    let (b, mut t) = start_tel(&[("FAKE_RATE_PUSH_IDLE", PUSH.into())]).await;
    // No turn is running and the push names no thread: it is still taken.
    match next_tel(&mut t).await {
        Telemetry::RateLimit(RateSource::CodexPush(v)) => assert_eq!(v["rateLimits"]["primary"]["usedPercent"], 61),
        other => panic!("{other:?}"),
    }
    b.shutdown().await;
}

#[tokio::test]
async fn push_during_a_turn_is_forwarded() {
    let (b, mut t) = start_tel(&[("FAKE_RATE_PUSH", PUSH.into())]).await;
    one_turn(&b, Prompt::text("hi")).await;
    assert!(matches!(next_tel(&mut t).await, Telemetry::RateLimit(RateSource::CodexPush(_))));
    b.shutdown().await;
}

async fn failed_turn(info: &str) -> (Vec<AgentEvent>, Vec<Telemetry>) {
    let (b, mut t) = start_tel(&[("FAKE_TURN_ERR", info.into())]).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false)))).await.expect("turn hung");
    let evs = drain(&mut rx);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut tel = vec![];
    while let Ok(x) = t.try_recv() {
        tel.push(x);
    }
    b.shutdown().await;
    (evs, tel)
}

#[tokio::test]
async fn usage_limit_error_is_quota_exceeded_and_asks_reread() {
    for info in ["usageLimitExceeded", "rateLimitExceeded", "sessionBudgetExceeded", "apiKeySpendLimitExceeded", "projectSpendLimitExceeded", "organizationSpendLimitExceeded", r#"{"usageLimitExceeded":{"x":1}}"#] {
        let (evs, tel) = failed_turn(info).await;
        assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::QuotaExceeded, hint: None, .. })), "{info}: {evs:?}");
        assert!(!format!("{evs:?}").contains("raw cli text"));
        assert_eq!(tel, vec![Telemetry::RateLimit(RateSource::CodexReread)], "{info}");
    }
}

#[tokio::test]
async fn other_error_info_is_request_failed() {
    for info in ["badRequest", "internalServerError", r#"{"httpConnectionFailed":{"httpStatusCode":500}}"#, "null"] {
        let (evs, tel) = failed_turn(info).await;
        assert!(matches!(evs.last(), Some(AgentEvent::Error { code: ErrorCode::RequestFailed, .. })), "{info}: {evs:?}");
        assert!(tel.is_empty(), "{info}: {tel:?}");
    }
}

#[tokio::test]
async fn push_before_the_thread_answer_is_forwarded() {
    let (b, mut t) = start_tel(&[("FAKE_RATE_PUSH_ON_START", PUSH.into())]).await;
    assert!(matches!(next_tel(&mut t).await, Telemetry::RateLimit(RateSource::CodexPush(_))));
    b.shutdown().await;
}

#[tokio::test]
async fn live_backend_reads_rate_limits() {
    let log = tmp();
    let b = start(&[("FAKE_LOG", log.path().display().to_string())], quick()).await;
    let v = tokio::time::timeout(Duration::from_secs(5), b.read_rate_limits()).await.expect("read hung").expect("an answer");
    assert_eq!(v["rateLimits"]["primary"]["usedPercent"], 42);
    let l = logged(log.path());
    assert_eq!(l.lines().filter(|l| l.starts_with("pid:")).count(), 1, "same process, no second one");
    assert!(l.contains(r#"rate-limits-read:{"excludeResetCreditDetails":true}"#), "{l}");
    // A second read works too, and a refused read is None.
    assert!(b.read_rate_limits().await.is_some());
    b.shutdown().await;
    assert!(b.read_rate_limits().await.is_none(), "a stopped backend answers nothing");
}

#[tokio::test]
async fn refused_rate_limit_read_is_none_and_does_not_disturb_a_turn() {
    let b = start(&[("FAKE_RATE_READ_ERR", "1".into())], quick()).await;
    assert!(b.read_rate_limits().await.is_none());
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::time::timeout(Duration::from_secs(5), b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false)))).await.expect("turn hung");
    let evs = drain(&mut rx);
    assert!(evs.iter().any(|e| matches!(e, AgentEvent::TurnEnd { .. })), "{evs:?}");
    b.shutdown().await;
}

#[tokio::test]
async fn a_steered_reply_in_a_new_text_block_starts_a_paragraph() {
    let b = start(&[("FAKE_STEER_WAIT", "1".into()), ("FAKE_NEW_BLOCK", "1".into())], SpawnOpts::default()).await;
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
async fn a_message_sent_during_a_turn_joins_it() {
    let b = start(&[("FAKE_STEER_WAIT", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let steer = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        b.steer(Prompt::text("also BANANA")).await
    };
    let (_, r) = tokio::join!(b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))), steer);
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
async fn a_subagent_is_reported_with_what_it_runs_and_its_own_text_stays_out() {
    use edgemate_lib::agent::{TaskKind, TaskState};
    let b = start(&[("FAKE_SUBAGENT", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    let evs = drain(&mut rx);
    let tasks: Vec<(String, TaskKind, String, TaskState, Option<String>)> = evs
        .iter()
        .filter_map(|e| if let AgentEvent::Task { id, kind, title, state, detail, .. } = e { Some((id.clone(), *kind, title.clone(), *state, detail.clone())) } else { None })
        .collect();
    assert_eq!(
        tasks,
        vec![
            ("sub-1".into(), TaskKind::Subagent, "count (gpt-sub)".into(), TaskState::Running, None),
            ("sub-1".into(), TaskKind::Subagent, "count (gpt-sub)".into(), TaskState::Running, Some("ls | wc -l".into())),
            ("sub-1".into(), TaskKind::Subagent, "count (gpt-sub)".into(), TaskState::Done, None),
        ]
    );
    assert!(!format!("{evs:?}").contains("SUBAGENT TEXT"), "the subagent's own text is not the answer");
    assert!(!format!("{evs:?}").contains("th-sub"), "its thread id never reaches the dock");
    assert!(matches!(evs.last(), Some(AgentEvent::TurnEnd { .. })), "its turn end is not ours: {evs:?}");
    b.shutdown().await;
}

#[tokio::test]
async fn the_plan_and_a_compaction_are_reported() {
    use edgemate_lib::agent::{StatusCode, StepState};
    let b = start(&[("FAKE_PLAN", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx, Arc::new(AtomicBool::new(false))).await;
    let evs = drain(&mut rx);
    let plan = evs.iter().find_map(|e| if let AgentEvent::Plan { steps, .. } = e { Some(steps.clone()) } else { None }).expect("plan");
    assert_eq!(plan.iter().map(|s| (s.text.as_str(), s.state)).collect::<Vec<_>>(), vec![("Read", StepState::Done), ("Fix", StepState::Active), ("Test", StepState::Pending)]);
    let codes: Vec<StatusCode> = evs.iter().filter_map(|e| if let AgentEvent::Status { code, .. } = e { Some(*code) } else { None }).collect();
    assert_eq!(codes, vec![StatusCode::Compacting, StatusCode::Clear]);
    b.shutdown().await;
}

fn statuses(evs: &[AgentEvent]) -> Vec<edgemate_lib::agent::StatusCode> {
    evs.iter().filter_map(|e| if let AgentEvent::Status { code, .. } = e { Some(*code) } else { None }).collect()
}

#[tokio::test]
async fn compact_runs_on_the_chats_thread_and_shows_compacting() {
    use edgemate_lib::agent::StatusCode;
    let log = tmp();
    let b = start(&[("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx.clone(), Arc::new(AtomicBool::new(false))).await;
    drain(&mut rx);
    b.prompt(Prompt::text(" /compact "), tx, Arc::new(AtomicBool::new(false))).await;
    let evs = drain(&mut rx);
    assert_eq!(evs.first(), Some(&AgentEvent::Accepted { conv_id: "c1".into() }), "{evs:?}");
    assert_eq!(statuses(&evs), vec![StatusCode::Compacting, StatusCode::Clear]);
    assert_eq!(evs.last(), Some(&AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "end_turn".into() }));
    let l = logged(log.path());
    assert!(l.contains(r#"compact:{"threadId":"th-1"}"#), "{l}");
    assert_eq!(l.lines().filter(|x| x.starts_with("turn:")).count(), 1, "/compact is no turn/start: {l}");
    // The thread takes questions again afterwards.
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("again"), tx, Arc::new(AtomicBool::new(false))).await;
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { .. })));
    b.shutdown().await;
}

#[tokio::test]
async fn compact_on_a_thread_with_nothing_sent_is_refused_without_a_request() {
    let log = tmp();
    let b = start(&[("FAKE_LOG", log.path().display().to_string())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("/compact"), tx, Arc::new(AtomicBool::new(false))).await;
    assert_eq!(
        drain(&mut rx),
        vec![AgentEvent::Notice { conv_id: "c1".into(), code: "nothing_to_compact".into() }, AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "end_turn".into() }]
    );
    assert!(!logged(log.path()).contains("compact:"), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn compact_on_a_resumed_thread_runs() {
    let log = tmp();
    let b = resume(&[("FAKE_LOG", log.path().display().to_string())], "th-9").await.expect("resumed");
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("/compact"), tx, Arc::new(AtomicBool::new(false))).await;
    assert!(matches!(drain(&mut rx).last(), Some(AgentEvent::TurnEnd { stop_reason, .. }) if stop_reason == "end_turn"));
    assert!(logged(log.path()).contains(r#"compact:{"threadId":"th-9"}"#), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn a_failed_compact_reports_its_error() {
    let b = resume(&[("FAKE_TURN_ERR", "usageLimitExceeded".into())], "th-9").await.expect("resumed");
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("/compact"), tx, Arc::new(AtomicBool::new(false))).await;
    assert_eq!(drain(&mut rx).last(), Some(&AgentEvent::Error { conv_id: "c1".into(), code: ErrorCode::QuotaExceeded, hint: None }));
    b.shutdown().await;
}

#[tokio::test]
async fn stop_interrupts_a_running_compact() {
    let log = tmp();
    let b = resume(&[("FAKE_LOG", log.path().display().to_string()), ("FAKE_HANG_TURN", "1".into())], "th-9").await.expect("resumed");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let flag = Arc::new(AtomicBool::new(false));
    let stop = async {
        wait_for(log.path(), "compact:").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        flag.store(true, SeqCst);
        b.cancel(flag.clone()).await;
    };
    tokio::join!(b.prompt(Prompt::text("/compact"), tx, flag.clone()), stop);
    assert_eq!(drain(&mut rx).last(), Some(&AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "cancelled".into() }));
    assert!(logged(log.path()).contains("interrupt:tu-1"), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn compact_is_never_steered_into_a_running_answer() {
    let log = tmp();
    let b = start(&[("FAKE_LOG", log.path().display().to_string()), ("FAKE_STEER_WAIT", "1".into())], SpawnOpts::default()).await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let flag = Arc::new(AtomicBool::new(false));
    let steer = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let r = b.steer(Prompt::text("/compact")).await;
        // The dock queues it again: it runs once this answer ends.
        flag.store(true, SeqCst);
        b.cancel(flag.clone()).await;
        r
    };
    let (_, r) = tokio::join!(b.prompt(Prompt::text("hi"), tx, flag.clone()), steer);
    assert_eq!(r, Err(SteerError::NoTurn));
    assert!(!logged(log.path()).contains("steer:"), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn stop_before_the_compaction_is_named_interrupts_it_once_it_is() {
    let log = tmp();
    let envs = [("FAKE_LOG", log.path().display().to_string()), ("FAKE_HANG_TURN", "1".into()), ("FAKE_COMPACT_LATE_START", "400".into())];
    let b = resume(&envs, "th-9").await.expect("resumed");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let flag = Arc::new(AtomicBool::new(false));
    let stop = async {
        wait_for(log.path(), "compact:").await;
        flag.store(true, SeqCst);
        b.cancel(flag.clone()).await;
    };
    tokio::join!(b.prompt(Prompt::text("/compact"), tx, flag.clone()), stop);
    assert_eq!(drain(&mut rx).last(), Some(&AgentEvent::TurnEnd { conv_id: "c1".into(), stop_reason: "cancelled".into() }));
    assert!(logged(log.path()).contains("interrupt:tu-1"), "{}", logged(log.path()));
    b.shutdown().await;
}

#[tokio::test]
async fn a_turn_the_server_refused_leaves_nothing_to_compact() {
    let log = tmp();
    let b = start(&[("FAKE_LOG", log.path().display().to_string()), ("FAKE_TURN_START_ERR", "1".into())], SpawnOpts::default()).await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    b.prompt(Prompt::text("hi"), tx.clone(), Arc::new(AtomicBool::new(false))).await;
    drain(&mut rx);
    b.prompt(Prompt::text("/compact"), tx, Arc::new(AtomicBool::new(false))).await;
    assert_eq!(drain(&mut rx).first(), Some(&AgentEvent::Notice { conv_id: "c1".into(), code: "nothing_to_compact".into() }));
    assert!(!logged(log.path()).contains("compact:"), "{}", logged(log.path()));
    b.shutdown().await;
}
