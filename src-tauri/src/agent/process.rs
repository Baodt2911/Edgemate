//! The one door every child process goes through (spec 3.1). It starts the command in its own
//! process group (unix) or with no console window (Windows), kills it with its drop, and hands
//! out a `TreeHandle` that takes the command's whole tree down.
use std::io;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout, Command};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pipe {
    Null,
    Piped,
}

impl From<Pipe> for Stdio {
    fn from(p: Pipe) -> Stdio {
        match p {
            Pipe::Null => Stdio::null(),
            Pipe::Piped => Stdio::piped(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub envs: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
    pub stdin: Pipe,
    pub stdout: Pipe,
    pub stderr: Pipe,
}

pub struct GuardedChild {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    child: tokio::process::Child,
    tree: TreeHandle,
    unregistered: bool,
}

/// Kills a command's whole process tree. Cheap to clone; safe to call more than once.
#[derive(Clone, Debug)]
pub struct TreeHandle {
    pid: Option<u32>,
    #[cfg(windows)]
    job: Option<std::sync::Arc<super::process_windows::JobHandle>>,
}

impl TreeHandle {
    pub fn kill(&self) {
        #[cfg(unix)]
        if let Some(p) = self.pid {
            // The child leads its own group (process_group(0)): take its helpers down with it.
            unsafe {
                libc::kill(-(p as i32), libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        {
            if let Some(j) = &self.job {
                super::process_windows::kill_job(j);
            } else if let Some(p) = self.pid {
                super::process_windows::kill_tree_by_snapshot(p);
            }
        }
        #[cfg(not(any(unix, windows)))]
        let _ = self.pid;
    }
}

impl TreeHandle {
    /// Ask the tree to end (SIGTERM to the group). Windows has no such step: callers escalate to `kill`.
    pub fn terminate(&self) {
        #[cfg(unix)]
        if let Some(p) = self.pid {
            unsafe {
                libc::kill(-(p as i32), libc::SIGTERM);
            }
        }
    }
}

impl GuardedChild {
    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    pub fn is_unregistered(&self) -> bool {
        self.unregistered
    }

    fn unregister_once(&mut self) {
        if !self.unregistered {
            self.unregistered = true;
            if let Some(pid) = self.tree.pid {
                guard_unregister(pid);
            }
        }
    }

    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        let res = self.child.wait().await;
        self.unregister_once();
        res
    }

    /// Kill the child's whole process tree, reap the leader (bounded), and unregister from the guard.
    pub async fn kill_and_wait(&mut self) {
        self.tree.kill();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), self.child.wait()).await;
        self.unregister_once();
    }

    pub fn tree(&self) -> TreeHandle {
        self.tree.clone()
    }
}

impl Drop for GuardedChild {
    fn drop(&mut self) {
        if !self.unregistered {
            self.tree.kill();
            if let Ok(Some(_)) = self.child.try_wait() {
                self.unregister_once();
            }
        }
    }
}

/// Whether the guard process should run on `os`: always on macOS, on Linux only when `setpriv` is absent.
pub fn guard_wanted(os: crate::platform::Os, has_setpriv: bool) -> bool {
    match os {
        crate::platform::Os::MacOs => true,
        crate::platform::Os::Linux => !has_setpriv,
        crate::platform::Os::Windows => false,
    }
}

#[cfg(unix)]
static GUARD: std::sync::Mutex<Option<std::process::ChildStdin>> = std::sync::Mutex::new(None);

#[cfg(unix)]
pub(crate) fn spawn_guard_with(exe: &std::path::Path, args: &[&str]) -> io::Result<std::process::Child> {
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    cmd.spawn()
}

/// Register a child's process group with the guard (no-op when no guard is running).
pub fn guard_register(pgid: u32) {
    #[cfg(unix)]
    {
        use std::io::Write;
        if let Ok(mut g) = GUARD.lock() {
            if let Some(stdin) = g.as_mut() {
                let _ = writeln!(stdin, "+ {pgid}");
                let _ = stdin.flush();
            }
        }
    }
    #[cfg(not(unix))]
    let _ = pgid;
}

/// Unregister a reaped child's process group from the guard (no-op when no guard is running).
pub fn guard_unregister(pgid: u32) {
    #[cfg(unix)]
    {
        use std::io::Write;
        if let Ok(mut g) = GUARD.lock() {
            if let Some(stdin) = g.as_mut() {
                let _ = writeln!(stdin, "- {pgid}");
                let _ = stdin.flush();
            }
        }
    }
    #[cfg(not(unix))]
    let _ = pgid;
}

/// Tell the guard to exit cleanly without killing anything; closes the pipe (idempotent).
pub fn guard_quit() {
    #[cfg(unix)]
    {
        use std::io::Write;
        if let Ok(mut g) = GUARD.lock() {
            if let Some(mut stdin) = g.take() {
                let _ = stdin.write_all(b"Q\n");
                let _ = stdin.flush();
            }
        }
    }
}

/// Initialize per-OS process-tree protection at application startup.
pub fn init() {
    #[cfg(windows)]
    super::process_windows::init_app_job();
    #[cfg(unix)]
    {
        let has_setpriv = super::launch::find_program("setpriv").is_some();
        if guard_wanted(crate::platform::Os::current(), has_setpriv) {
            match std::env::current_exe().and_then(|exe| spawn_guard_with(&exe, &["--guard"])) {
                Ok(mut child) => {
                    if let Some(stdin) = child.stdin.take() {
                        if let Ok(mut g) = GUARD.lock() {
                            *g = Some(stdin);
                        }
                    }
                    // Reap the guard when it exits (normally after guard_quit).
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                }
                Err(e) => eprintln!("edgemate: could not start guard process: {e}"),
            }
        }
    }
}

/// The PATH a child gets: the spec's own, else (macOS) the login shell's, else the inherited one;
/// always without relative or empty entries.
pub fn child_path(envs: &[(String, String)]) -> std::ffi::OsString {
    let raw: std::ffi::OsString = match envs.iter().rev().find(|(k, _)| k == "PATH") {
        Some((_, v)) => v.into(),
        None => {
            #[cfg(target_os = "macos")]
            let cached = super::login_path::cached();
            #[cfg(not(target_os = "macos"))]
            let cached: Option<std::ffi::OsString> = None;
            let inherited = cached.or_else(|| std::env::var_os("PATH")).unwrap_or_default();
            let os = crate::platform::Os::current();
            let list = |d: &std::path::Path| std::fs::read_dir(d).map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default();
            let extra = super::launch::extra_dirs(os, &|k| std::env::var(k).ok(), dirs::home_dir(), "", &list);
            with_dirs(&inherited, extra.into_iter().filter(|d| d.is_dir()))
        }
    };
    super::launch::absolute_path_list(&raw)
}

/// `path` followed by the `extra` folders it lacks. A CLI found in a folder the inherited PATH does
/// not have (an nvm Node's `bin`, `%APPDATA%\npm`) runs with that folder too, so its `node`
/// resolves; the user's own PATH keeps precedence.
pub fn with_dirs(path: &std::ffi::OsStr, extra: impl IntoIterator<Item = std::path::PathBuf>) -> std::ffi::OsString {
    let mut dirs: Vec<std::path::PathBuf> = std::env::split_paths(path).collect();
    for d in extra {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    std::env::join_paths(&dirs).unwrap_or_else(|_| path.to_os_string())
}

/// Start `spec`. The child dies with its handle (`kill_on_drop`).
pub fn spawn(spec: SpawnSpec) -> io::Result<GuardedChild> {
    let mut cmd = Command::new(&spec.program);
    // Windows: cmd.exe (which runs .cmd/.bat shims) otherwise looks in the current folder first.
    #[cfg(windows)]
    cmd.env("NoDefaultCurrentDirectoryInExePath", "1");
    cmd.args(&spec.args).envs(spec.envs.iter().map(|(k, v)| (k, v))).stdin(spec.stdin).stdout(spec.stdout).stderr(spec.stderr).kill_on_drop(true);
    // The child starts in another folder: its PATH (an override, the macOS login PATH, or the
    // inherited one) never holds a relative or empty entry, so a bare name the CLI runs (`node`
    // from a shebang or an npm shim) is never picked from that folder.
    cmd.env("PATH", child_path(&spec.envs));
    if let Some(d) = &spec.cwd {
        cmd.current_dir(d);
    }
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn()?;
    let pid = child.id();
    if let Some(p) = pid {
        guard_register(p);
    }
    #[cfg(windows)]
    let job = pid.and_then(super::process_windows::assign_child_job).map(std::sync::Arc::new);
    let tree = TreeHandle {
        pid,
        #[cfg(windows)]
        job,
    };
    Ok(GuardedChild { stdin: child.stdin.take(), stdout: child.stdout.take(), stderr: child.stderr.take(), child, tree, unregistered: false })
}

/// An argument value that is safe to pass on any OS, `cmd.exe` shims included: only
/// `[A-Za-z0-9._:/@+\[\]-]`, 1..=128 characters, not starting with `-`.
pub fn safe_arg(s: &str) -> bool {
    (1..=128).contains(&s.len()) && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:/@+[]-".contains(&b))
}

/// The process `pid` exists and is not a zombie.
pub fn process_running(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| proc_stat_running(&s))
    }
    #[cfg(target_os = "macos")]
    {
        // SAFETY: signal 0 only checks that the process exists.
        let alive = unsafe { libc::kill(pid as i32, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
        alive
            && std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().is_ok_and(|o| ps_stat_running(&String::from_utf8_lossy(&o.stdout)))
    }
    #[cfg(windows)]
    {
        super::process_windows::process_running(pid)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = pid;
        false
    }
}

/// `/proc/<pid>/stat`: running unless the state field (after the last `)`, the name may
/// contain parentheses) is `Z`.
#[allow(dead_code)]
pub(crate) fn proc_stat_running(stat: &str) -> bool {
    match stat.rfind(')') {
        Some(i) => stat[i + 1..].trim_start().chars().next().is_some_and(|c| c != 'Z'),
        None => false,
    }
}

/// `ps -o stat= -p <pid>` output: empty means gone, a state starting with `Z` is a zombie.
#[allow(dead_code)]
pub(crate) fn ps_stat_running(out: &str) -> bool {
    out.trim().chars().next().is_some_and(|c| c != 'Z')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_a_cli_was_found_in_join_the_end_of_the_child_path_once() {
        let a = std::env::temp_dir().join("edgemate-a");
        let b = std::env::temp_dir().join("edgemate-b");
        let path = std::env::join_paths([&a]).unwrap();
        let joined = with_dirs(&path, [b.clone(), a.clone(), b.clone()]);
        assert_eq!(std::env::split_paths(&joined).collect::<Vec<_>>(), vec![a, b]);
    }

    #[test]
    fn a_child_path_override_loses_its_relative_and_empty_entries() {
        let abs = std::env::temp_dir();
        let sep = if cfg!(windows) { ";" } else { ":" };
        let envs = vec![("PATH".to_string(), format!("node_modules/.bin{sep}{sep}{}", abs.display()))];
        assert_eq!(child_path(&envs), abs.into_os_string());
        // Nothing absolute: never empty (an empty PATH searches the current folder).
        let only = vec![("PATH".to_string(), ".".to_string())];
        assert!(!child_path(&only).is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_spawned_child_sees_only_absolute_path_entries() {
        let d = tempfile::tempdir().unwrap();
        let envs = vec![("PATH".to_string(), "rel:/usr/bin:/bin".to_string())];
        let spec = SpawnSpec { program: "/bin/sh".into(), args: vec!["-c".into(), "printf %s \"$PATH\"".into()], envs, cwd: Some(d.path().to_path_buf()), stdin: Pipe::Null, stdout: Pipe::Piped, stderr: Pipe::Null };
        let mut c = spawn(spec).unwrap();
        let mut out = String::new();
        use tokio::io::AsyncReadExt;
        c.stdout.take().unwrap().read_to_string(&mut out).await.unwrap();
        assert_eq!(out, "/usr/bin:/bin");
    }

    #[test]
    fn proc_stat_zombie_is_not_running() {
        assert!(!proc_stat_running("123 (node) Z 1 123 123 0 -1"));
        assert!(proc_stat_running("123 (node) S 1 123 123 0 -1"));
        // A name that itself contains ") Z " must not read as a zombie.
        assert!(proc_stat_running("123 (a) Z b) S 1 123 123 0 -1"));
        assert!(!proc_stat_running("123 (a) Z b) Z 1 123 123 0 -1"));
        assert!(!proc_stat_running(""));
    }

    #[test]
    fn ps_stat_z_is_not_running() {
        assert!(!ps_stat_running("Z+\n"));
        assert!(!ps_stat_running("Z\n"));
    }

    #[test]
    fn ps_stat_s_is_running() {
        assert!(ps_stat_running("Ss\n"));
        assert!(ps_stat_running("R\n"));
    }

    #[test]
    fn ps_stat_empty_means_gone() {
        assert!(!ps_stat_running(""));
        assert!(!ps_stat_running("\n"));
    }

    #[test]
    fn own_pid_is_running() {
        assert!(process_running(std::process::id()));
    }

    #[test]
    fn guard_wanted_only_on_macos_or_linux_without_setpriv() {
        use crate::platform::Os;
        assert!(guard_wanted(Os::MacOs, true));
        assert!(guard_wanted(Os::MacOs, false));
        assert!(!guard_wanted(Os::Linux, true));
        assert!(guard_wanted(Os::Linux, false));
        assert!(!guard_wanted(Os::Windows, true));
        assert!(!guard_wanted(Os::Windows, false));
    }

    #[cfg(unix)]
    #[test]
    fn guard_pipe_is_close_on_exec() {
        use std::os::unix::io::AsRawFd;
        let mut child = spawn_guard_with(std::path::Path::new("/bin/cat"), &[]).unwrap();
        let stdin = child.stdin.take().unwrap();
        let flags = unsafe { libc::fcntl(stdin.as_raw_fd(), libc::F_GETFD) };
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
        assert!(flags >= 0 && (flags & libc::FD_CLOEXEC) != 0, "FD_CLOEXEC not set: {flags}");
    }

    #[test]
    fn safe_arg_accepts_real_model_ids() {
        for s in ["claude-opus-4-1[1m]", "gpt-5.1-codex", "xhigh", "high", "0d1c2b3a-1111-4222-8333-444455556666", "sonnet"] {
            assert!(safe_arg(s), "{s}");
        }
    }

    #[test]
    fn safe_arg_rejects_cmd_metacharacters() {
        let long = "a".repeat(129);
        for s in ["a&b", "%PATH%", "a|b", "a^b", "a<b", "a>b", "a!b", "a\"b", "a b", "a\nb", "", "-x", long.as_str(), "a;b", "a$b", "a`b", "a\\b", "a(b", "é"] {
            assert!(!safe_arg(s), "{s:?}");
        }
    }

    #[test]
    fn safe_arg_accepts_128_chars() {
        assert!(safe_arg(&"a".repeat(128)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_pipes_and_reports_exit() {
        use tokio::io::AsyncReadExt;
        let mut c = spawn(SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "echo hi; exit 3".into()],
            envs: vec![],
            cwd: None,
            stdin: Pipe::Null,
            stdout: Pipe::Piped,
            stderr: Pipe::Null,
        })
        .unwrap();
        let mut out = String::new();
        c.stdout.take().unwrap().read_to_string(&mut out).await.unwrap();
        assert_eq!(out.trim(), "hi");
        assert_eq!(c.wait().await.unwrap().code(), Some(3));
        assert!(c.stdin.is_none() && c.stderr.is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn tree_kill_takes_the_grandchild_down() {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut c = spawn(SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "sleep 30 & echo $!; wait".into()],
            envs: vec![],
            cwd: None,
            stdin: Pipe::Null,
            stdout: Pipe::Piped,
            stderr: Pipe::Null,
        })
        .unwrap();
        let mut line = String::new();
        BufReader::new(c.stdout.take().unwrap()).read_line(&mut line).await.unwrap();
        let gpid: i32 = line.trim().parse().unwrap();
        let alive = |p: i32| process_running(p as u32);
        assert!(alive(gpid));
        c.tree().kill();
        let _ = c.wait().await;
        for _ in 0..100 {
            if !alive(gpid) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("grandchild {gpid} still alive");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn kill_and_wait_reaps_child_and_marks_unregistered() {
        let mut c = spawn(SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            envs: vec![],
            cwd: None,
            stdin: Pipe::Null,
            stdout: Pipe::Null,
            stderr: Pipe::Null,
        })
        .unwrap();
        let pid = c.id().unwrap();
        assert!(process_running(pid));
        c.kill_and_wait().await;
        assert!(!process_running(pid), "child {pid} still alive after kill_and_wait");
        assert!(c.is_unregistered(), "kill_and_wait must unregister from guard");
    }
}
