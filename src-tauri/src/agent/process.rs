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

    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child.wait().await
    }

    pub fn tree(&self) -> TreeHandle {
        self.tree.clone()
    }
}

/// Initialize per-OS process-tree protection at application startup.
pub fn init() {
    #[cfg(windows)]
    super::process_windows::init_app_job();
}

/// Start `spec`. The child dies with its handle (`kill_on_drop`).
pub fn spawn(spec: SpawnSpec) -> io::Result<GuardedChild> {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args).envs(spec.envs.iter().map(|(k, v)| (k, v))).stdin(spec.stdin).stdout(spec.stdout).stderr(spec.stderr).kill_on_drop(true);
    if let Some(d) = &spec.cwd {
        cmd.current_dir(d);
    }
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn()?;
    let pid = child.id();
    #[cfg(windows)]
    let job = pid.and_then(super::process_windows::assign_child_job).map(std::sync::Arc::new);
    let tree = TreeHandle {
        pid,
        #[cfg(windows)]
        job,
    };
    Ok(GuardedChild { stdin: child.stdin.take(), stdout: child.stdout.take(), stderr: child.stderr.take(), child, tree })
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
}
