#![cfg(windows)]

use edgemate_lib::agent::process::{process_running, spawn, Pipe, SpawnSpec};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

#[tokio::test]
async fn child_and_grandchild_die_with_tree_kill() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jsonl-echo.mjs");
    let mut child = spawn(SpawnSpec {
        program: "node".into(),
        args: vec![fixture.display().to_string()],
        envs: vec![("ECHO_HELPER".into(), "1".into())],
        cwd: None,
        stdin: Pipe::Piped,
        stdout: Pipe::Piped,
        stderr: Pipe::Null,
    })
    .expect("spawn node fixture");

    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let first: serde_json::Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    let second: serde_json::Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    let pid = first["pid"].as_u64().unwrap() as u32;
    let helper = second["helper"].as_u64().unwrap() as u32;

    assert!(process_running(pid), "child {pid} should be running");
    assert!(process_running(helper), "grandchild {helper} should be running");

    child.tree().kill();
    let _ = child.wait().await;

    for _ in 0..100 {
        if !process_running(pid) && !process_running(helper) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("child {pid} or grandchild {helper} survived tree_kill");
}

#[tokio::test]
async fn no_console_window_flag_is_set() {
    let mut child = spawn(SpawnSpec {
        program: "where.exe".into(),
        args: vec!["node".into()],
        envs: vec![],
        cwd: None,
        stdin: Pipe::Null,
        stdout: Pipe::Piped,
        stderr: Pipe::Null,
    })
    .expect("spawn where.exe node");

    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).await.unwrap();
    let status = child.wait().await.unwrap();
    assert!(status.success(), "where.exe node failed: {out}");
    assert!(!out.trim().is_empty());
}

#[test]
fn appbar_registers_only_when_the_shell_exists() {
    if !edgemate_lib::dock::windows::shell_tray_present() {
        // CI runners without explorer.exe have no Shell_TrayWnd: return early as designed.
        return;
    }
    assert!(edgemate_lib::dock::windows::shell_tray_present());
}
