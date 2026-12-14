use edgemate_lib::agent::jsonl::Child;
use edgemate_lib::agent::launch::find_program;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

fn fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jsonl-echo.mjs").display().to_string()
}

async fn start(envs: &[(&str, &str)]) -> (Child, UnboundedReceiver<Value>, u32) {
    let envs: Vec<(String, String)> = envs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let (c, mut rx) = Child::spawn(&find_program("node").unwrap(), &[fixture()], &envs, &std::env::temp_dir()).await.expect("spawn");
    let first = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap().unwrap();
    let pid = first["pid"].as_u64().unwrap() as u32;
    (c, rx, pid)
}

fn running(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "))
}

async fn next(rx: &mut UnboundedReceiver<Value>) -> Option<Value> {
    tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("timed out")
}

#[tokio::test]
async fn round_trips_lines() {
    let (c, mut rx, _) = start(&[]).await;
    c.send(&json!({"a": 1})).await.unwrap();
    assert_eq!(next(&mut rx).await, Some(json!({"echo": {"a": 1}})));
}

#[tokio::test]
async fn skips_malformed_lines() {
    let (c, mut rx, _) = start(&[("ECHO_GARBAGE", "1")]).await;
    c.send(&json!({"b": 2})).await.unwrap();
    assert_eq!(next(&mut rx).await, Some(json!({"echo": {"b": 2}})));
    assert_eq!(c.skipped(), 1);
}

#[tokio::test]
async fn receiver_ends_when_child_exits() {
    let (c, mut rx, _) = start(&[]).await;
    c.send(&json!({"exit": true})).await.unwrap();
    assert_eq!(next(&mut rx).await, None);
    assert!(c.closed());
}

#[tokio::test]
async fn drop_kills_the_process() {
    let (c, _rx, pid) = start(&[]).await;
    assert!(running(pid));
    drop(c);
    for _ in 0..40 {
        if !running(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("child {pid} still running after drop");
}

#[tokio::test]
async fn kill_and_wait_returns_after_exit() {
    let (c, _rx, pid) = start(&[]).await;
    c.kill_and_wait().await;
    assert!(!running(pid));
}

#[tokio::test]
async fn send_never_blocks_on_a_stalled_reader() {
    let (c, mut rx, _) = start(&[("ECHO_STALL", "1")]).await;
    assert_eq!(next(&mut rx).await, Some(json!({"stalled": true})));
    let big = "x".repeat(4 * 1024 * 1024);
    let t = std::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(2), async {
        for _ in 0..3 {
            c.send(&json!({ "big": big })).await.unwrap();
        }
    })
    .await
    .expect("send blocked on a stalled reader");
    assert!(t.elapsed() < Duration::from_millis(500), "send blocked for {:?}", t.elapsed());
    let t = std::time::Instant::now();
    c.kill_and_wait().await;
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn leader_exit_kills_helpers_and_ends_the_stream() {
    let (c, mut rx, _) = start(&[("ECHO_HELPER", "1")]).await;
    let helper = next(&mut rx).await.unwrap()["helper"].as_u64().unwrap() as u32;
    assert!(running(helper));
    c.send(&json!({"exit": true})).await.unwrap();
    assert_eq!(tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.expect("stream never ended"), None);
    for _ in 0..40 {
        if !running(helper) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("helper {helper} survived its leader");
}

#[tokio::test]
async fn invalid_utf8_line_is_skipped() {
    let (c, mut rx, _) = start(&[("ECHO_BADUTF8", "1")]).await;
    c.send(&json!({"c": 3})).await.unwrap();
    assert_eq!(next(&mut rx).await, Some(json!({"echo": {"c": 3}})));
    assert_eq!(c.skipped(), 1);
}
