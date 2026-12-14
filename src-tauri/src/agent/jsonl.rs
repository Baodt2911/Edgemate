//! JSON-lines over a child's stdio (Codex app-server, Claude stream-json): one JSON value per
//! line each way. The child leads its own process group; the group is killed when the leader
//! exits (so helpers holding stdout cannot keep a dead agent's stream open), when the handle
//! drops, or on `kill_and_wait`. Writes are queued to a writer task, so a child that stops
//! reading never blocks the caller (and thus never blocks Stop).
use serde_json::Value;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

pub struct Child {
    out: Mutex<Option<mpsc::UnboundedSender<Vec<u8>>>>,
    pid: Option<u32>,
    closed: Arc<AtomicBool>,
    exited: watch::Receiver<bool>,
    skipped: Arc<AtomicUsize>,
}

impl Child {
    /// Start `program args` in `cwd`; every JSON line it prints arrives on the receiver, which
    /// ends when its stdout closes. Lines that are not JSON (or not UTF-8) are skipped. Stderr is
    /// discarded.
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
        let mut stdin = child.stdin.take().ok_or_else(|| io::Error::other("no stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| io::Error::other("no stdout"))?;
        let pid = child.id();

        // Writer: queued lines, written in order; ends (closing stdin) when the queue is dropped.
        // A failed write means the child no longer reads us: it is ended, so nothing waits for a
        // reply to a message that never arrived.
        let (wtx, mut wrx) = mpsc::unbounded_channel::<Vec<u8>>();
        tokio::spawn(async move {
            while let Some(buf) = wrx.recv().await {
                if stdin.write_all(&buf).await.is_err() || stdin.flush().await.is_err() {
                    kill_group(pid);
                    break;
                }
            }
        });

        // Waiter: when the leader exits, take its whole group down with it.
        let (etx, erx) = watch::channel(false);
        tokio::spawn(async move {
            let _ = child.wait().await;
            kill_group(pid);
            let _ = etx.send(true);
        });

        // Reader: one JSON value per line. After the leader exits, what is already buffered is
        // still read for a moment, then the stream ends even if a stray process holds stdout.
        let (tx, rx) = mpsc::unbounded_channel();
        let closed = Arc::new(AtomicBool::new(false));
        let skipped = Arc::new(AtomicUsize::new(0));
        let (c2, s2) = (closed.clone(), skipped.clone());
        let mut exited = erx.clone();
        tokio::spawn(async move {
            let mut r = BufReader::new(stdout);
            let mut buf = Vec::new();
            let grace = async move {
                let _ = exited.wait_for(|e| *e).await;
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            };
            tokio::pin!(grace);
            loop {
                buf.clear();
                let line = tokio::select! {
                    l = read_line(&mut r, &mut buf) => l,
                    _ = &mut grace => break,
                };
                match line {
                    Line::Eof => break,
                    Line::TooLong => {
                        s2.fetch_add(1, SeqCst);
                        continue;
                    }
                    Line::Ok => {}
                }
                let line = buf.trim_ascii();
                if line.is_empty() {
                    continue;
                }
                match serde_json::from_slice::<Value>(line) {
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
        Ok((Child { out: Mutex::new(Some(wtx)), pid, closed, exited: erx, skipped }, rx))
    }

    /// Queue one value as a line (never waits for the child to read it).
    pub async fn send(&self, v: &Value) -> io::Result<()> {
        let mut line = serde_json::to_vec(v)?;
        line.push(b'\n');
        let g = self.out.lock().unwrap();
        let q = g.as_ref().ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "stdin closed"))?;
        q.send(line).map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "stdin closed"))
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

    /// Close stdin (EOF for the child) once queued lines are written.
    pub async fn close_stdin(&self) {
        self.out.lock().unwrap().take();
    }

    fn exited(&self) -> bool {
        *self.exited.borrow()
    }

    /// Kill the whole process group and wait until the leader is gone.
    pub async fn kill_and_wait(&self) {
        if !self.exited() {
            kill_group(self.pid);
        }
        let mut rx = self.exited.clone();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(5), rx.wait_for(|e| *e)).await;
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // After the leader is reaped the waiter already signalled the group; its id may be reused.
        if !self.exited() {
            kill_group(self.pid);
        }
    }
}

/// Longest line kept (a 5 MB image as base64 plus envelope fits); longer ones are skipped.
const MAX_LINE: usize = 16 * 1024 * 1024;

enum Line {
    Ok,
    Eof,
    TooLong,
}

/// Read one line into `buf`, never holding more than MAX_LINE bytes of it.
async fn read_line<R: tokio::io::AsyncBufRead + Unpin>(r: &mut R, buf: &mut Vec<u8>) -> Line {
    use tokio::io::AsyncReadExt;
    match (&mut *r).take(MAX_LINE as u64).read_until(b'\n', buf).await {
        Ok(0) | Err(_) => return Line::Eof,
        Ok(_) if buf.last() == Some(&b'\n') || buf.len() < MAX_LINE => return Line::Ok,
        Ok(_) => {}
    }
    // Over the limit: drop the rest of this line, a bounded piece at a time.
    loop {
        buf.clear();
        match (&mut *r).take(64 * 1024).read_until(b'\n', buf).await {
            Ok(0) | Err(_) => return Line::Eof,
            Ok(_) if buf.last() == Some(&b'\n') => {
                buf.clear();
                return Line::TooLong;
            }
            Ok(_) => {}
        }
    }
}

pub(crate) fn kill_group(pid: Option<u32>) {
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
