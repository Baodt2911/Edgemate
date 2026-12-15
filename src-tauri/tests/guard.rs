#![cfg(unix)]

use edgemate_lib::agent::launch::find_program;
use edgemate_lib::agent::process::process_running;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn spawn_guard() -> Child {
    Command::new(env!("CARGO_BIN_EXE_edgemate"))
        .arg("--guard")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .expect("spawn edgemate --guard")
}

fn spawn_sleeper() -> Child {
    let node = find_program("node").expect("node available in test env");
    Command::new(node)
        .args(["-e", "setTimeout(()=>{},30000)"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .expect("spawn node sleeper")
}

fn wait_gone(pid: u32) -> bool {
    for _ in 0..100 {
        if !process_running(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn guard_kills_registered_group_on_eof() {
    let mut guard = spawn_guard();
    let mut sleeper = spawn_sleeper();
    let spid = sleeper.id();
    assert!(process_running(spid));

    {
        let mut stdin = guard.stdin.take().unwrap();
        writeln!(stdin, "+ {spid}").unwrap();
        stdin.flush().unwrap();
        // Give the guard a moment to read the registration before closing stdin.
        std::thread::sleep(Duration::from_millis(100));
    } // EOF without Q

    let status = guard.wait().unwrap();
    assert!(status.success(), "guard exit: {status:?}");
    let _ = sleeper.wait();
    assert!(wait_gone(spid), "sleeper {spid} survived guard EOF");
}

#[test]
fn guard_quit_kills_nothing() {
    let mut guard = spawn_guard();
    let mut sleeper = spawn_sleeper();
    let spid = sleeper.id();

    {
        let mut stdin = guard.stdin.take().unwrap();
        writeln!(stdin, "+ {spid}").unwrap();
        writeln!(stdin, "Q").unwrap();
        stdin.flush().unwrap();
    }

    let status = guard.wait().unwrap();
    assert!(status.success(), "guard exit: {status:?}");
    std::thread::sleep(Duration::from_millis(1000));
    let still_alive = process_running(spid);
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    assert!(still_alive, "Q must not kill registered children");
}

#[test]
fn guard_ignores_pgid_zero_and_one() {
    let mut guard = spawn_guard();
    {
        let mut stdin = guard.stdin.take().unwrap();
        writeln!(stdin, "+ 0").unwrap();
        writeln!(stdin, "+ 1").unwrap();
        stdin.flush().unwrap();
    }
    let status = guard.wait().unwrap();
    assert!(status.success());
    assert!(process_running(std::process::id()));
}

#[test]
fn guard_survives_sigterm() {
    let mut guard = spawn_guard();
    let gpid = guard.id();
    std::thread::sleep(Duration::from_millis(150));
    unsafe {
        libc::kill(gpid as i32, libc::SIGTERM);
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(process_running(gpid), "guard died on SIGTERM");
    {
        let mut stdin = guard.stdin.take().unwrap();
        writeln!(stdin, "Q").unwrap();
        stdin.flush().unwrap();
    }
    assert!(guard.wait().unwrap().success());
}

#[test]
fn unregistered_group_is_left_alone() {
    let mut guard = spawn_guard();
    let mut sleeper = spawn_sleeper();
    let spid = sleeper.id();

    {
        let mut stdin = guard.stdin.take().unwrap();
        writeln!(stdin, "+ {spid}").unwrap();
        writeln!(stdin, "- {spid}").unwrap();
        stdin.flush().unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }

    assert!(guard.wait().unwrap().success());
    std::thread::sleep(Duration::from_millis(300));
    let still_alive = process_running(spid);
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    assert!(still_alive, "unregistered child should still be alive");
}
