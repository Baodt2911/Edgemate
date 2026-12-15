use std::path::{Path, PathBuf};

fn walk_ext(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk_ext(&p, ext, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some(ext) {
            out.push(p);
        }
    }
}

fn has_unix_cfg(line: &str) -> bool {
    line.contains("cfg(unix)")
        || line.contains("cfg(target_os = \"linux\")")
        || line.contains("cfg(not(windows))")
}

fn is_gated(lines: &[&str], idx: usize) -> bool {
    if let Some(first) = lines.first() {
        if has_unix_cfg(first) && first.trim_start().starts_with("#![") {
            return true;
        }
    }
    let start = idx.saturating_sub(15);
    if lines[start..=idx].iter().any(|l| has_unix_cfg(l)) {
        return true;
    }
    // Also check attributes directly above the nearest enclosing fn/mod item.
    for i in (0..idx).rev() {
        let t = lines[i].trim_start();
        if t.starts_with("fn ") || t.starts_with("async fn ") || t.starts_with("pub fn ") || t.starts_with("pub async fn ") {
            let attr_start = i.saturating_sub(5);
            return lines[attr_start..i].iter().any(|l| has_unix_cfg(l));
        }
    }
    false
}

#[test]
fn unix_only_apis_are_gated() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    walk_ext(&root.join("src"), "rs", &mut files);
    walk_ext(&root.join("tests"), "rs", &mut files);
    files.sort();

    let tokens = ["std::os::unix", "libc::", "PermissionsExt", "pgrep", "/proc/"];
    let skip = ["src/agent/process.rs", "src/dock/x11.rs", "tests/portability.rs"];

    let mut violations = Vec::new();
    for path in files {
        let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        if skip.contains(&rel.as_str()) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if let Some(tok) = tokens.iter().find(|t| line.contains(**t)) {
                if !is_gated(&lines, i) {
                    violations.push(format!("{rel}:{}: {tok}", i + 1));
                }
            }
        }
    }
    assert!(violations.is_empty(), "ungated unix-only APIs:\n{}", violations.join("\n"));
}

#[test]
fn fixtures_do_not_call_sleep() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut files = Vec::new();
    walk_ext(&root, "mjs", &mut files);
    files.sort();

    let mut bad = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        if text.contains("spawn(\"sleep\"") || text.contains("spawn('sleep'") {
            bad.push(path.file_name().unwrap().to_string_lossy().to_string());
        }
    }
    assert!(bad.is_empty(), "fixtures calling sleep: {}", bad.join(", "));
}
