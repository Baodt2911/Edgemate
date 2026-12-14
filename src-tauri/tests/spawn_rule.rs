//! Only `agent/process.rs` (the process door) may create child processes; `terminal.rs` (the
//! user's own terminal window, deliberately not killed with Edgemate) and `glass.rs` (a
//! `gsettings` read) are the two documented exceptions.

use std::path::{Path, PathBuf};

const ALLOWED: [&str; 3] = ["agent/process.rs", "terminal.rs", "glass.rs"];

/// Each `Command::new(` / `AcpAgent::new(` in `text` outside the `#[cfg(test)]` part.
fn violations(path: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim() == "#[cfg(test)]" {
            break;
        }
        for needle in ["Command::new(", "AcpAgent::new("] {
            if line.contains(needle) {
                out.push(format!("{path}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    out
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn rule_flags_a_violation() {
    let bad = "fn f() {\n    let c = std::process::Command::new(\"x\");\n}\n";
    assert_eq!(violations("a.rs", bad).len(), 1);
    let agent = "fn f() { let a = AcpAgent::new(c); }\n";
    assert_eq!(violations("a.rs", agent).len(), 1);
    let in_tests = "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() { std::process::Command::new(\"x\"); }\n}\n";
    assert!(violations("a.rs", in_tests).is_empty());
}

#[test]
fn only_process_rs_creates_processes() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(files.len() > 10, "found only {} source files", files.len());
    let mut bad = Vec::new();
    for f in files {
        let rel = f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if ALLOWED.contains(&rel.as_str()) {
            continue;
        }
        bad.extend(violations(&rel, &std::fs::read_to_string(&f).unwrap()));
    }
    assert!(bad.is_empty(), "process creation outside agent/process.rs:\n{}", bad.join("\n"));
}
