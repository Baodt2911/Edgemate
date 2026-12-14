//! JSON-lines over a child's stdio (Codex app-server, Claude stream-json): one JSON value per
//! line each way. The child runs in its own process group, which is killed when the handle drops.
use serde_json::Value;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{mpsc, Mutex};

pub struct Child {
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<tokio::process::Child>,
    pid: Option<u32>,
    closed: Arc<AtomicBool>,
    skipped: Arc<AtomicUsize>,
}

impl Child {
    /// Start `program args` in `cwd`; every JSON line it prints arrives on the receiver, which
    /// ends when its stdout closes. Lines that are not JSON are skipped. Stderr is discarded.
    pub async fn spawn(program: &Path, args: &[String], envs: &[(String, String)], cwd: &Path) -> io::Result<(Child, mpsc::UnboundedReceiver<Value>)> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .envs(envs.iter().map(|(k, v)| (k, v)))
            .current_dir(cwd)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or_else(|| io::Error::other("no stdout"))?;
        let pid = child.id();
        let (tx, rx) = mpsc::unbounded_channel();
        let closed = Arc::new(AtomicBool::new(false));
        let skipped = Arc::new(AtomicUsize::new(0));
        let (c2, s2) = (closed.clone(), skipped.clone());
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<Value>(&line) {
                    Ok(v) => {
                        let _ = tx.send(v);
                    }
                    Err(_) => {
                        s2.fetch_add(1, SeqCst);
                    }
                }
            }
            c2.store(true, SeqCst);
        });
        Ok((Child { stdin: Mutex::new(stdin), child: Mutex::new(child), pid, closed, skipped }, rx))
    }

    /// Write one value as a line.
    pub async fn send(&self, v: &Value) -> io::Result<()> {
        let mut g = self.stdin.lock().await;
        let w = g.as_mut().ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "stdin closed"))?;
        let mut line = serde_json::to_vec(v)?;
        line.push(b'\n');
        w.write_all(&line).await?;
        w.flush().await
    }

    /// Stdout has closed (the process exited or is exiting).
    pub fn closed(&self) -> bool {
        self.closed.load(SeqCst)
    }

    /// Lines that were not JSON.
    pub fn skipped(&self) -> usize {
        self.skipped.load(SeqCst)
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Close stdin (EOF for the child).
    pub async fn close_stdin(&self) {
        self.stdin.lock().await.take();
    }

    /// Kill the whole process group and wait until the process is gone.
    pub async fn kill_and_wait(&self) {
        let mut c = self.child.lock().await;
        if matches!(c.try_wait(), Ok(None)) {
            kill_group(self.pid);
        }
        let _ = c.kill().await;
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // Only while the leader has not been reaped: its pid (= group id) could be reused after.
        let alive = self.child.try_lock().map(|mut c| matches!(c.try_wait(), Ok(None))).unwrap_or(true);
        if alive {
            kill_group(self.pid);
        }
    }
}

fn kill_group(pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(p) = pid {
        // The child leads its own group (process_group(0)): take its helpers down with it.
        unsafe {
            libc::kill(-(p as i32), libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    let _ = pid;
}
