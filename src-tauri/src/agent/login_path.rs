//! macOS login-shell PATH discovery (so apps launched from Finder see Homebrew, nvm, etc.).
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::Notify;

pub const MARK: &str = "__EDGEMATE_PATH__";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    Posix,
    Fish,
}

/// Use `$SHELL` only if it is explicitly listed in `/etc/shells`; otherwise fall back to `/bin/zsh`.
pub fn pick_shell(env_shell: Option<&str>, etc_shells: &str) -> String {
    if let Some(s) = env_shell.map(str::trim).filter(|s| !s.is_empty()) {
        if etc_shells
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .any(|l| l == s)
        {
            return s.to_string();
        }
    }
    "/bin/zsh".to_string()
}

pub fn shell_kind(shell: &str) -> ShellKind {
    match Path::new(shell).file_name().and_then(|s| s.to_str()) {
        Some("fish") => ShellKind::Fish,
        _ => ShellKind::Posix,
    }
}

pub fn command_args(kind: ShellKind) -> Vec<String> {
    match kind {
        ShellKind::Posix => vec![
            "-lic".into(),
            format!("printf '{MARK}'; printenv PATH; printf '{MARK}'"),
        ],
        ShellKind::Fish => vec![
            "-lc".into(),
            format!("printf '{MARK}'; string join : $PATH; printf '{MARK}'"),
        ],
    }
}

/// Extract the PATH between the two `MARK` delimiters, ignoring any shell startup noise.
pub fn parse_marked(out: &str) -> Option<String> {
    let (_, rest) = out.split_once(MARK)?;
    let (body, _) = rest.split_once(MARK)?;
    let trimmed = body.trim_matches(&['\r', '\n'][..]);
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Merge login-shell PATH, current PATH, and extra directories (login first, empty dropped, deduped).
pub fn merge_path(login: &str, current: &str, extra: &[PathBuf]) -> OsString {
    let mut seen = HashSet::new();
    let mut parts: Vec<String> = Vec::new();
    for entry in login.split(':').chain(current.split(':')) {
        if !entry.is_empty() && seen.insert(entry.to_string()) {
            parts.push(entry.to_string());
        }
    }
    for dir in extra {
        let s = dir.to_string_lossy().into_owned();
        if !s.is_empty() && seen.insert(s.clone()) {
            parts.push(s);
        }
    }
    OsString::from(parts.join(":"))
}

/// Merge login-shell PATH (when found) with current PATH and extra dirs; falls back to
/// current + extra dirs when the login shell read timed out or returned no markers.
pub fn resolve_or_fallback(login: Option<&str>, current: &str, extra: &[PathBuf]) -> Option<OsString> {
    let merged = merge_path(login.unwrap_or(""), current, extra);
    (!merged.is_empty()).then_some(merged)
}

static STARTED: AtomicBool = AtomicBool::new(false);
/// `None` until the first read ends; then that read's result (replaced by `reload`).
static CACHE: std::sync::Mutex<Option<Option<OsString>>> = std::sync::Mutex::new(None);

fn get() -> Option<Option<OsString>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn set(v: Option<OsString>) {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
}
static DONE: OnceLock<Notify> = OnceLock::new();

fn notify() -> &'static Notify {
    DONE.get_or_init(Notify::new)
}

/// Return the already-resolved merged PATH without blocking.
pub fn cached() -> Option<OsString> {
    get().flatten()
}

/// Start reading the login shell's PATH once in the background (macOS only).
pub fn start() {
    #[cfg(target_os = "macos")]
    {
        if STARTED.swap(true, Ordering::SeqCst) {
            return;
        }
        tauri::async_runtime::spawn(async {
            let resolved = read_login_path().await;
            set(resolved);
            notify().notify_waiters();
        });
    }
}

#[cfg(target_os = "macos")]
async fn read_login_path() -> Option<OsString> {
    use super::launch::extra_dirs;
    use super::process::{spawn, Pipe, SpawnSpec};
    use crate::platform::Os;
    use tokio::io::AsyncReadExt;

    let current = std::env::var("PATH").unwrap_or_default();
    let list_dir = |dir: &Path| -> Vec<String> {
        std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect()
    };
    let extras = extra_dirs(Os::MacOs, &|k| std::env::var(k).ok(), dirs::home_dir(), "", &list_dir);

    let etc = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    let shell = pick_shell(std::env::var("SHELL").ok().as_deref(), &etc);
    let kind = shell_kind(&shell);
    let Ok(mut child) = spawn(SpawnSpec {
        program: PathBuf::from(&shell),
        args: command_args(kind),
        envs: vec![],
        cwd: None,
        stdin: Pipe::Null,
        stdout: Pipe::Piped,
        stderr: Pipe::Null,
    }) else {
        return resolve_or_fallback(None, &current, &extras);
    };

    let mut stdout = child.stdout.take();
    let read_fut = async {
        let mut buf = Vec::new();
        if let Some(s) = stdout.as_mut() {
            let _ = s.read_to_end(&mut buf).await;
        }
        let _ = child.wait().await;
        String::from_utf8_lossy(&buf).into_owned()
    };

    let login = match tokio::time::timeout(Duration::from_secs(3), read_fut).await {
        Ok(s) => parse_marked(&s),
        Err(_) => {
            child.kill_and_wait().await;
            None
        }
    };

    resolve_or_fallback(login.as_deref(), &current, &extras)
}

/// Read the login shell's PATH again (macOS; elsewhere nothing to do): a CLI installed after
/// start-up in a folder only the user's shell profile adds ("Check again" in the dock). Reads that
/// overlap share one shell run.
pub async fn reload() {
    #[cfg(target_os = "macos")]
    {
        static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let before = get();
        let _one = RUNNING.lock().await;
        // Another reload finished while this one waited: its result is as fresh.
        if get() != before {
            return;
        }
        STARTED.store(true, Ordering::SeqCst);
        set(read_login_path().await);
        notify().notify_waiters();
    }
}

/// Wait up to `timeout` for the background login-shell PATH read (returns immediately if never started).
pub async fn wait(timeout: Duration) -> Option<OsString> {
    if !STARTED.load(Ordering::SeqCst) {
        return None;
    }
    if let Some(v) = get() {
        return v;
    }
    let notified = notify().notified();
    if let Some(v) = get() {
        return v;
    }
    let _ = tokio::time::timeout(timeout, notified).await;
    get().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    #[test]
    fn fish_gets_its_own_command() {
        assert_eq!(shell_kind("/opt/homebrew/bin/fish"), ShellKind::Fish);
        let args = command_args(ShellKind::Fish);
        assert_eq!(args[0], "-lc");
        assert!(args[1].contains("string join : $PATH"), "{args:?}");
        assert!(args[1].contains(MARK), "{args:?}");
    }

    #[test]
    fn posix_uses_lic() {
        assert_eq!(shell_kind("/bin/zsh"), ShellKind::Posix);
        assert_eq!(shell_kind("/bin/bash"), ShellKind::Posix);
        let args = command_args(ShellKind::Posix);
        assert_eq!(args[0], "-lic");
        assert!(args[1].contains("printenv PATH"), "{args:?}");
        assert!(args[1].contains(MARK), "{args:?}");
    }

    #[test]
    fn marked_output_ignores_noise_before_and_after() {
        let out = "Welcome\n__EDGEMATE_PATH__/a:/b\n__EDGEMATE_PATH__\nbye";
        assert_eq!(parse_marked(out).as_deref(), Some("/a:/b"));
    }

    #[test]
    fn unmarked_output_is_none() {
        assert_eq!(parse_marked("Welcome\n/a:/b\nbye"), None);
        assert_eq!(parse_marked("__EDGEMATE_PATH__/a:/b"), None);
        assert_eq!(parse_marked("__EDGEMATE_PATH____EDGEMATE_PATH__"), None);
    }

    #[test]
    fn shell_not_in_etc_shells_falls_back_to_zsh() {
        let etc = "# comment\n/bin/sh\n/bin/zsh\n/bin/bash\n";
        assert_eq!(pick_shell(Some("/tmp/evil"), etc), "/bin/zsh");
        assert_eq!(pick_shell(None, etc), "/bin/zsh");
    }

    #[test]
    fn listed_shell_is_kept() {
        let etc = "# shells\n/bin/zsh\n/opt/homebrew/bin/fish\n";
        assert_eq!(pick_shell(Some("/opt/homebrew/bin/fish"), etc), "/opt/homebrew/bin/fish");
    }

    #[test]
    fn merge_dedupes_and_keeps_login_first() {
        let merged = merge_path("/login/a::/shared", "/shared:/cur/b", &[PathBuf::from("/cur/b"), PathBuf::from("/extra/c")]);
        assert_eq!(merged.to_string_lossy(), "/login/a:/shared:/cur/b:/extra/c");
    }

    #[tokio::test]
    async fn wait_returns_immediately_when_not_started() {
        let start = Instant::now();
        let res = wait(Duration::from_secs(3)).await;
        assert!(res.is_none());
        assert!(start.elapsed() < Duration::from_millis(100), "took {:?}", start.elapsed());
    }

    #[test]
    fn fallback_path_keeps_current_and_extra_dirs_when_login_fails() {
        let res = resolve_or_fallback(None, "/usr/bin:/bin", &[PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/bin")]);
        assert_eq!(res.as_deref().map(|s| s.to_string_lossy().into_owned()).as_deref(), Some("/usr/bin:/bin:/opt/homebrew/bin"));
        let res2 = resolve_or_fallback(Some("/nvm/bin"), "/usr/bin", &[PathBuf::from("/opt/homebrew/bin")]);
        assert_eq!(res2.as_deref().map(|s| s.to_string_lossy().into_owned()).as_deref(), Some("/nvm/bin:/usr/bin:/opt/homebrew/bin"));
    }
}
