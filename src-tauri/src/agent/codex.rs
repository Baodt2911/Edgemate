//! Codex backend over `codex app-server` (JSON-RPC lines without a "jsonrpc" field).
//! One app-server process and one thread per conversation; one turn at a time.
use super::acp::{SpawnOpts, StartError};
use super::jsonl::Child;
use super::launch::{resolve, LaunchSpec};
use super::manager::AgentBackend;
use super::{AgentEvent, ErrorCode, EventTx, Prompt, ToolKind};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

enum Cmd {
    Prompt(Prompt, EventTx, oneshot::Sender<()>, Arc<AtomicBool>),
    Cancel(Arc<AtomicBool>),
    Shutdown,
}

pub struct CodexBackend {
    conv_id: String,
    tx: mpsc::UnboundedSender<Cmd>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    child: Arc<Child>,
    dead: Arc<AtomicBool>,
}

const START_FAILED: StartError = StartError::Failed(ErrorCode::StartFailed);

/// Send a request and wait for its response, skipping notifications.
async fn request(child: &Child, rx: &mut mpsc::UnboundedReceiver<Value>, id: u64, method: &str, params: Value) -> Result<Value, StartError> {
    child.send(&json!({ "id": id, "method": method, "params": params })).await.map_err(|_| START_FAILED)?;
    loop {
        let v = rx.recv().await.ok_or(START_FAILED)?;
        if v.get("method").is_none() && v.get("id").and_then(Value::as_u64) == Some(id) {
            if v.get("error").is_some() {
                return Err(START_FAILED);
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

/// The error code for a failed turn (fixed codes only; the CLI's message is never shown).
fn turn_error_code(err: &Value) -> ErrorCode {
    if err.get("codexErrorInfo").and_then(Value::as_str) == Some("unauthorized") {
        ErrorCode::AuthRequired
    } else {
        ErrorCode::RequestFailed
    }
}

/// Tool activity shown for an item, if it is one.
fn tool_of(item: &Value) -> Option<(ToolKind, String)> {
    let t = item.get("type")?.as_str()?;
    match t {
        "commandExecution" => Some((ToolKind::Command, item.get("command").and_then(Value::as_str).unwrap_or("").to_string())),
        "fileChange" => Some((
            ToolKind::FileEdit,
            item.pointer("/changes/0/path").and_then(Value::as_str).unwrap_or("").to_string(),
        )),
        "mcpToolCall" => Some((ToolKind::Other, item.get("tool").and_then(Value::as_str).unwrap_or(t).to_string())),
        "dynamicToolCall" | "webSearch" | "imageGeneration" | "collabAgentToolCall" => Some((ToolKind::Other, t.to_string())),
        _ => None,
    }
}

/// Answer for an approval request: allow while the turn runs, refuse after Stop.
fn approval_reply(method: &str, stopping: bool) -> Option<Value> {
    match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            Some(json!({ "decision": if stopping { "cancel" } else { "accept" } }))
        }
        "execCommandApproval" | "applyPatchApproval" => Some(json!({ "decision": if stopping { "abort" } else { "approved" } })),
        _ => None,
    }
}

fn turn_params(thread_id: &str, p: &Prompt) -> Value {
    let mut input = vec![json!({ "type": "text", "text": p.text, "text_elements": [] })];
    input.extend(p.images.iter().map(|i| json!({ "type": "localImage", "path": i.display().to_string() })));
    input.extend(p.skills.iter().map(|s| json!({ "type": "skill", "name": s.name, "path": s.path })));
    let mut params = json!({ "threadId": thread_id, "input": input });
    if let Some(m) = &p.model {
        params["model"] = json!(m);
    }
    if let Some(e) = &p.effort {
        params["effort"] = json!(e);
    }
    params
}

struct Turn {
    events: EventTx,
    done: oneshot::Sender<()>,
    flag: Arc<AtomicBool>,
    req: u64,
    id: Option<String>,
    want_interrupt: bool,
    deadline: Option<tokio::time::Instant>,
}

impl Turn {
    fn finish(self, ev: AgentEvent) {
        let _ = self.events.send(ev);
        let _ = self.done.send(());
    }
}

struct Conn {
    child: Arc<Child>,
    conv_id: String,
    thread_id: String,
    next: u64,
    turn: Option<Turn>,
}

impl Conn {
    fn end(&self, reason: &str) -> AgentEvent {
        AgentEvent::TurnEnd { conv_id: self.conv_id.clone(), stop_reason: reason.into() }
    }

    fn error(&self, code: ErrorCode) -> AgentEvent {
        AgentEvent::Error { conv_id: self.conv_id.clone(), code, hint: None }
    }

    async fn interrupt(&mut self) {
        let Some(tid) = self.turn.as_ref().and_then(|t| t.id.clone()) else { return };
        let id = self.next;
        self.next += 1;
        let _ = self.child.send(&json!({ "id": id, "method": "turn/interrupt", "params": { "threadId": self.thread_id, "turnId": tid } })).await;
    }

    async fn handle(&mut self, v: Value) {
        let method = v.get("method").and_then(Value::as_str).map(String::from);
        match (method, v.get("id").cloned()) {
            // A response: the only one we track is turn/start's (it carries the turn id).
            (None, Some(id)) => {
                let Some(t) = self.turn.as_mut() else { return };
                if id.as_u64() != Some(t.req) {
                    return;
                }
                if v.get("error").is_some() {
                    let ev = self.error(ErrorCode::RequestFailed);
                    if let Some(t) = self.turn.take() {
                        t.finish(ev);
                    }
                    return;
                }
                t.id = v.pointer("/result/turn/id").and_then(Value::as_str).map(String::from);
                if t.want_interrupt {
                    self.interrupt().await;
                }
            }
            // A request from the server (approvals): answered at once.
            (Some(m), Some(id)) => {
                let stopping = self.turn.as_ref().is_none_or(|t| t.flag.load(SeqCst));
                let reply = match approval_reply(&m, stopping) {
                    Some(r) => json!({ "id": id, "result": r }),
                    None => json!({ "id": id, "error": { "code": -32601, "message": "not supported by this client" } }),
                };
                let _ = self.child.send(&reply).await;
            }
            (Some(m), None) => {
                let Some(t) = self.turn.as_ref() else { return };
                let p = v.get("params").cloned().unwrap_or(Value::Null);
                match m.as_str() {
                    "item/agentMessage/delta" => {
                        if let Some(d) = p.get("delta").and_then(Value::as_str) {
                            let _ = t.events.send(AgentEvent::TextDelta { conv_id: self.conv_id.clone(), text: d.into() });
                        }
                    }
                    "item/started" => {
                        if let Some((kind, title)) = p.get("item").and_then(tool_of) {
                            let _ = t.events.send(AgentEvent::Tool { conv_id: self.conv_id.clone(), kind, title });
                        }
                    }
                    "turn/completed" => {
                        let tid = p.pointer("/turn/id").and_then(Value::as_str);
                        if t.id.is_some() && tid.is_some() && t.id.as_deref() != tid {
                            return;
                        }
                        let stopped = t.flag.load(SeqCst);
                        let ev = match p.pointer("/turn/status").and_then(Value::as_str) {
                            Some("completed") => self.end("end_turn"),
                            Some("interrupted") => self.end("cancelled"),
                            _ if stopped => self.end("cancelled"),
                            _ => self.error(turn_error_code(p.pointer("/turn/error").unwrap_or(&Value::Null))),
                        };
                        if let Some(t) = self.turn.take() {
                            t.finish(ev);
                        }
                    }
                    _ => {}
                }
            }
            (None, None) => {}
        }
    }

    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Value>, mut cmds: mpsc::UnboundedReceiver<Cmd>, grace: Duration) {
        loop {
            let deadline = self.turn.as_ref().and_then(|t| t.deadline);
            let wait = async move {
                match deadline {
                    Some(d) => tokio::time::sleep_until(d).await,
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                biased;
                v = rx.recv() => match v {
                    Some(v) => self.handle(v).await,
                    // The app-server exited.
                    None => {
                        let ev = self.error(ErrorCode::Crashed);
                        if let Some(t) = self.turn.take() {
                            t.finish(ev);
                        }
                        return;
                    }
                },
                // Stop was not honoured within the grace: the process is killed.
                _ = wait => {
                    let ev = self.end("cancelled");
                    if let Some(t) = self.turn.take() {
                        t.finish(ev);
                    }
                    return;
                }
                c = cmds.recv() => match c {
                    Some(Cmd::Prompt(p, events, done, flag)) => {
                        if self.turn.is_some() {
                            let _ = events.send(self.error(ErrorCode::Busy));
                            let _ = done.send(());
                        } else if flag.load(SeqCst) {
                            let _ = events.send(self.end("cancelled"));
                            let _ = done.send(());
                        } else {
                            let req = self.next;
                            self.next += 1;
                            let msg = json!({ "id": req, "method": "turn/start", "params": turn_params(&self.thread_id, &p) });
                            if self.child.send(&msg).await.is_err() {
                                let _ = events.send(self.error(ErrorCode::Crashed));
                                let _ = done.send(());
                                return;
                            }
                            self.turn = Some(Turn { events, done, flag, req, id: None, want_interrupt: false, deadline: None });
                        }
                    }
                    Some(Cmd::Cancel(f)) => {
                        let matches = self.turn.as_ref().is_some_and(|t| Arc::ptr_eq(&f, &t.flag));
                        if matches {
                            if let Some(t) = self.turn.as_mut() {
                                t.want_interrupt = t.id.is_none();
                                t.deadline.get_or_insert(tokio::time::Instant::now() + grace);
                            }
                            self.interrupt().await;
                        }
                    }
                    Some(Cmd::Shutdown) | None => {
                        let ev = self.end("cancelled");
                        if let Some(t) = self.turn.take() {
                            t.finish(ev);
                        }
                        return;
                    }
                },
            }
        }
    }
}

impl CodexBackend {
    /// Start `codex app-server`, initialize and open a thread in `cwd`. A send on `cancel` or the
    /// start timeout aborts the start and waits until the process is gone.
    pub async fn spawn(spec: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>) -> Result<CodexBackend, StartError> {
        let (program, args) = resolve(&spec)?;
        let (child, mut rx) = Child::spawn(&program, &args, &spec.envs, &cwd).await.map_err(|_| START_FAILED)?;
        let child = Arc::new(child);
        let outcome = {
            let hs = async {
                let info = json!({ "clientInfo": { "name": "edgemate", "version": env!("CARGO_PKG_VERSION") }, "capabilities": null });
                request(&child, &mut rx, 1, "initialize", info).await?;
                child.send(&json!({ "method": "initialized" })).await.map_err(|_| START_FAILED)?;
                let params = json!({ "cwd": cwd.display().to_string(), "sandbox": "danger-full-access", "approvalPolicy": "never" });
                let r = request(&child, &mut rx, 2, "thread/start", params).await?;
                r.pointer("/thread/id").and_then(Value::as_str).map(String::from).ok_or(START_FAILED)
            };
            tokio::select! {
                r = hs => r,
                _ = tokio::time::sleep(opts.start_timeout) => Err(StartError::TimedOut),
                _ = cancel => Err(StartError::Cancelled),
            }
        };
        let thread_id = match outcome {
            Ok(t) => t,
            Err(e) => {
                child.kill_and_wait().await;
                return Err(e);
            }
        };
        let (tx, cmds) = mpsc::unbounded_channel();
        let dead = Arc::new(AtomicBool::new(false));
        let conn = Conn { child: child.clone(), conv_id: conv_id.clone(), thread_id, next: 10, turn: None };
        let task = tokio::spawn({
            let (dead, child) = (dead.clone(), child.clone());
            async move {
                conn.run(rx, cmds, opts.cancel_grace).await;
                dead.store(true, SeqCst);
                child.kill_and_wait().await;
            }
        });
        Ok(CodexBackend { conv_id, tx, task: Mutex::new(Some(task)), child, dead })
    }
}

#[async_trait::async_trait]
impl AgentBackend for CodexBackend {
    async fn prompt(&self, p: Prompt, tx: EventTx, cancelled: Arc<AtomicBool>) {
        let (done_tx, done_rx) = oneshot::channel();
        if self.tx.send(Cmd::Prompt(p, tx.clone(), done_tx, cancelled)).is_err() || done_rx.await.is_err() {
            let _ = tx.send(AgentEvent::Error { conv_id: self.conv_id.clone(), code: ErrorCode::Crashed, hint: None });
        }
    }

    async fn cancel(&self, turn: Arc<AtomicBool>) {
        let _ = self.tx.send(Cmd::Cancel(turn));
    }

    async fn shutdown(&self) {
        let _ = self.tx.send(Cmd::Shutdown);
        let t = self.task.lock().unwrap().take();
        if let Some(mut t) = t {
            if tokio::time::timeout(Duration::from_secs(3), &mut t).await.is_err() {
                t.abort();
                let _ = t.await;
            }
        }
        self.child.kill_and_wait().await;
    }

    fn is_alive(&self) -> bool {
        !self.dead.load(SeqCst) && self.task.lock().unwrap().as_ref().is_some_and(|t| !t.is_finished())
    }
}
