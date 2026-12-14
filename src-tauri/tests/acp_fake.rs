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
        AgentEvent::Error { hint, .. } => assert_eq!(hint.as_deref(), Some("agy acp --login")),
        other => panic!("{other:?}"),
    }
}
