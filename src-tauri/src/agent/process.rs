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
        #[cfg(not(unix))]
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
    let tree = TreeHandle { pid: child.id() };
    Ok(GuardedChild { stdin: child.stdin.take(), stdout: child.stdout.take(), stderr: child.stderr.take(), child, tree })
}

/// An argument value that is safe to pass on any OS, `cmd.exe` shims included: only
/// `[A-Za-z0-9._:/@+\[\]-]`, 1..=128 characters, not starting with `-`.
pub fn safe_arg(s: &str) -> bool {
    (1..=128).contains(&s.len()) && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:/@+[]-".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let alive = |p: i32| std::fs::read_to_string(format!("/proc/{p}/stat")).is_ok_and(|s| !s.contains(") Z "));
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
