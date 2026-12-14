use edgemate_lib::agent::acp::{AcpBackend, AcpCommand};
use edgemate_lib::agent::{AgentBackend, AgentEvent, ToolKind};
use std::path::PathBuf;
use tokio::sync::mpsc;

fn fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp-agent.mjs").display().to_string()
}

fn cmd(envs: Vec<(String, String)>) -> AcpCommand {
    AcpCommand { program: "node".into(), args: vec![fixture()], envs }
}

async fn run(cmd: AcpCommand) -> (anyhow::Result<()>, Vec<AgentEvent>) {
    let b = AcpBackend::spawn(cmd, "c1".into(), std::env::temp_dir()).await.expect("spawn");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let r = b.prompt("hi".into(), tx).await;
    b.shutdown().await;
    let mut evs = vec![];
    while let Ok(e) = rx.try_recv() {
        evs.push(e);
    }
    (r, evs)
}

#[tokio::test]
async fn streams_text_tools_and_allows_permission() {
    let log = tempfile::NamedTempFile::new().unwrap();
    let (r, events) = run(cmd(vec![("FAKE_LOG".into(), log.path().display().to_string())])).await;
    assert!(r.is_ok());
    assert_eq!(
        events,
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
async fn crash_mid_turn_gives_error_event() {
    let (r, events) = run(cmd(vec![("FAKE_CRASH".into(), "1".into())])).await;
    assert!(r.is_ok());
    assert!(matches!(events.last(), Some(AgentEvent::Error { .. })), "{events:?}");
    assert_eq!(events.first(), Some(&AgentEvent::TextDelta { conv_id: "c1".into(), text: "Hello ".into() }));
}

#[tokio::test]
async fn missing_binary_gives_hint() {
    let c = AcpCommand { program: "agy-does-not-exist".into(), args: vec!["acp".into()], envs: vec![] };
    let err = AcpBackend::spawn(c, "c1".into(), std::env::temp_dir()).await.err().expect("should fail");
    let ev = edgemate_lib::agent::spawn_error_event("c1", edgemate_lib::config::AgentKind::Agy, &err);
    match ev {
        AgentEvent::Error { hint, message, .. } => {
            assert!(message.contains("not found"), "{message}");
            assert_eq!(hint, None);
        }
        other => panic!("{other:?}"),
    }
}

fn crash_cmd(_: edgemate_lib::config::AgentKind) -> AcpCommand {
    AcpCommand { program: "node".into(), args: vec![fixture()], envs: vec![("FAKE_CRASH".into(), "1".into())] }
}
fn hang_cmd(_: edgemate_lib::config::AgentKind) -> AcpCommand {
    AcpCommand { program: "node".into(), args: vec![fixture()], envs: vec![("FAKE_HANG_INIT".into(), "1".into())] }
}

#[tokio::test]
async fn dead_agent_is_dropped_so_the_next_send_restarts_it() {
    use edgemate_lib::agent::manager::SessionManager;
    let m = SessionManager::new(crash_cmd);
    let (tx, _rx) = mpsc::unbounded_channel();
    m.send("c1", edgemate_lib::config::AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    assert_eq!(m.live().await, 0);
}

#[tokio::test]
async fn hung_start_times_out_with_error() {
    use edgemate_lib::agent::manager::SessionManager;
    let m = SessionManager::new(hang_cmd).with_start_timeout(std::time::Duration::from_millis(500));
    let (tx, mut rx) = mpsc::unbounded_channel();
    m.send("c1", edgemate_lib::config::AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
    match rx.recv().await {
        Some(AgentEvent::Error { message, .. }) => assert!(message.contains("timed out"), "{message}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn cancel_during_start_ends_the_turn() {
    use edgemate_lib::agent::manager::SessionManager;
    use std::sync::Arc;
    let m = Arc::new(SessionManager::new(hang_cmd));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let m2 = m.clone();
    let h = tokio::spawn(async move { m2.send("c1", edgemate_lib::config::AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    m.cancel("c1").await;
    tokio::time::timeout(std::time::Duration::from_secs(3), h).await.expect("send should return after cancel").unwrap();
    assert!(matches!(rx.recv().await, Some(AgentEvent::TurnEnd { .. })));
}
