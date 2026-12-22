//! Claude backend over `claude -p --input-format stream-json --output-format stream-json`.
//! One long-lived CLI process per conversation; each turn is one user message on stdin.
use super::acp::{SpawnOpts, StartError};
use super::jsonl::Child;
use super::launch::{resolve, LaunchSpec};
use super::manager::AgentBackend;
use super::telemetry::{ContextSample, RateSource, Telemetry, TelemetryTx};
use super::{AgentEvent, ErrorCode, EventTx, Prompt, ToolKind};
use base64::Engine;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

enum Cmd {
    Prompt(Prompt, EventTx, oneshot::Sender<()>, Arc<AtomicBool>),
    Cancel(Arc<AtomicBool>),
    /// A message for the running turn; answered once it was written (or refused).
    Steer(Prompt, oneshot::Sender<Result<(), super::manager::SteerError>>),
    Shutdown,
}

pub struct ClaudeBackend {
    /// The session's permission mode (Settings may change it; the next turn applies it).
    mode: super::approval::ModeCell,
    conv_id: String,
    native: Arc<Mutex<Option<String>>>,
    tx: mpsc::UnboundedSender<Cmd>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    child: Arc<Child>,
    dead: Arc<AtomicBool>,
}

const START_FAILED: StartError = StartError::Failed(ErrorCode::StartFailed);

fn control(id: &str, request: Value) -> Value {
    json!({ "type": "control_request", "request_id": id, "request": request })
}

/// A context sample from the answer to `get_context_usage` (None when it lacks the used count).
fn context_sample(r: &Value) -> Option<ContextSample> {
    let used = r.get("totalTokens").and_then(Value::as_u64)?;
    let auto = r.get("isAutoCompactEnabled").and_then(Value::as_bool) != Some(false);
    Some(ContextSample {
        used,
        window: r.get("maxTokens").and_then(Value::as_u64),
        compact_threshold: if auto { r.get("autoCompactThreshold").and_then(Value::as_u64) } else { None },
        model: None,
    })
}

fn media_type(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "image/png",
    }
}

/// The user message for a turn: the text, then each image as a base64 block, in order.
fn user_message(p: &Prompt) -> std::io::Result<Value> {
    let mut content = vec![json!({ "type": "text", "text": p.text })];
    for img in &p.images {
        let data = base64::engine::general_purpose::STANDARD.encode(std::fs::read(img)?);
        content.push(json!({ "type": "image", "source": { "type": "base64", "media_type": media_type(img), "data": data } }));
    }
    Ok(json!({ "type": "user", "message": { "role": "user", "content": content } }))
}

/// The output of a `tool_result` block: (tool_use_id, text, ok).
fn tool_result(block: &Value) -> Option<(String, String, bool)> {
    if block.get("type")?.as_str()? != "tool_result" {
        return None;
    }
    let id = block.get("tool_use_id")?.as_str()?.to_string();
    let text = match block.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    };
    Some((id, text, block.get("is_error").and_then(Value::as_bool) != Some(true)))
}

/// Tool activity for a `tool_use` block.
fn tool_of(block: &Value) -> Option<(ToolKind, String)> {
    if block.get("type")?.as_str()? != "tool_use" {
        return None;
    }
    let name = block.get("name")?.as_str()?;
    let input = block.get("input").cloned().unwrap_or(Value::Null);
    let field = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Some(match name {
        "Bash" => (ToolKind::Command, field("command")),
        "Edit" | "Write" | "MultiEdit" => (ToolKind::FileEdit, field("file_path")),
        "NotebookEdit" => (ToolKind::FileEdit, field("notebook_path")),
        other => {
            // What the call works on, so the user sees "Skill: x" or "Read: file" and not only a name.
            let arg = match other {
                "Skill" => field("skill"),
                "Read" => field("file_path"),
                "Grep" | "Glob" => field("pattern"),
                "WebFetch" => field("url"),
                "WebSearch" => field("query"),
                "Task" | "Agent" => field("description"),
                _ => String::new(),
            };
            (ToolKind::Other, if arg.is_empty() { other.to_string() } else { format!("{other}: {arg}") })
        }
    })
}

/// A task the dock shows (subagents and background commands; a foreground command is a tool call).
struct ShownTask {
    /// The Agent/Bash call that started it (a subagent's own messages name it as their parent).
    tool_use_id: String,
    kind: super::TaskKind,
    title: String,
    background: bool,
}

fn task_kind(task_type: &str) -> super::TaskKind {
    match task_type {
        t if t.contains("agent") => super::TaskKind::Subagent,
        "local_bash" => super::TaskKind::Shell,
        _ => super::TaskKind::Other,
    }
}

fn task_state(status: &str) -> Option<super::TaskState> {
    Some(match status {
        "completed" => super::TaskState::Done,
        "failed" => super::TaskState::Failed,
        "killed" | "stopped" | "cancelled" => super::TaskState::Stopped,
        "running" => super::TaskState::Running,
        _ => return None,
    })
}

/// The plan in a TodoWrite call (its whole todo list).
fn plan_of(block: &Value) -> Option<Vec<super::PlanStep>> {
    if block.get("type")?.as_str()? != "tool_use" || block.get("name")?.as_str()? != "TodoWrite" {
        return None;
    }
    let todos = block.pointer("/input/todos")?.as_array()?;
    Some(super::bound_plan(todos.iter().map(|t| {
        let text = t.get("content").and_then(Value::as_str).unwrap_or("").to_string();
        let state = match t.get("status").and_then(Value::as_str) {
            Some("completed") => super::StepState::Done,
            Some("in_progress") => super::StepState::Active,
            _ => super::StepState::Pending,
        };
        (text, state)
    })))
}

/// A `system` message about compaction or a retried request, as a Status event's fields.
fn status_of(v: &Value) -> Option<(super::StatusCode, Option<u32>, Option<u32>, Option<u64>)> {
    let n = |k: &str| v.get(k).and_then(Value::as_u64);
    match v.get("subtype")?.as_str()? {
        "api_retry" => Some((super::StatusCode::Retrying, n("attempt").map(|x| x as u32), n("max_retries").map(|x| x as u32), n("retry_delay_ms"))),
        "status" => match v.get("status").and_then(Value::as_str) {
            Some("compacting") => Some((super::StatusCode::Compacting, None, None, None)),
            Some(_) => Some((super::StatusCode::Clear, None, None, None)),
            None => None,
        },
        "compact_boundary" => Some((super::StatusCode::Clear, None, None, None)),
        _ => None,
    }
}

/// The stream shows the model is reasoning (a thinking block started or grew).
fn is_thinking(ev: &Value) -> bool {
    ev.pointer("/content_block/type").and_then(Value::as_str) == Some("thinking") || ev.pointer("/delta/type").and_then(Value::as_str) == Some("thinking_delta")
}

struct Turn {
    /// The permission mode this turn runs in (a change in Settings waits for the next turn).
    mode: crate::config::PermissionMode,
    /// A `set_permission_mode` sent for this turn: only its success makes it the CLI's mode.
    pending_mode: Option<(String, crate::config::PermissionMode)>,
    events: EventTx,
    done: oneshot::Sender<()>,
    flag: Arc<AtomicBool>,
    deadline: Option<tokio::time::Instant>,
    auth_failed: bool,
    /// The CLI said the quota ran out during this turn (assistant `rate_limit` error, or a
    /// rejected `rate_limit_event`).
    rate_limited: bool,
    /// Control requests (model/effort) that must be answered before the message is sent.
    waiting: Vec<String>,
    queued: Option<Value>,
    /// Model / effort changes asked for this turn: (request id, value), applied only on success.
    pending_model: Option<(String, Option<String>)>,
    pending_effort: Option<(String, Option<String>)>,
    /// The CLI showed it read the message.
    accepted: bool,
    blocks: super::TextBlocks,
}

impl Turn {
    fn finish(self, ev: AgentEvent) {
        let _ = self.events.send(ev);
        let _ = self.done.send(());
    }
}

/// How long the answer to `get_context_usage` is waited for.
pub const CONTEXT_TIMEOUT: Duration = Duration::from_secs(5);

/// The `get_context_usage` request that has not been answered yet.
pub struct PendingCtx {
    pub id: String,
    pub deadline: tokio::time::Instant,
}

impl PendingCtx {
    pub fn expired(&self, now: tokio::time::Instant) -> bool {
        now >= self.deadline
    }
}

struct Conn {
    /// The open turn was started by the CLI itself (after a background task ended).
    auto: bool,
    /// A background task ended while no turn was open: the CLI may now start a turn by itself.
    bg_done: bool,
    /// Subagents and background commands shown, by task id (until they end).
    tasks: std::collections::HashMap<String, ShownTask>,
    telemetry: TelemetryTx,
    ctx_wait: Option<PendingCtx>,
    child: Arc<Child>,
    conv_id: String,
    /// The session's permission mode as set now: in Full access a permission request is allowed
    /// at once, otherwise it waits for the user (`approval::BROKER`).
    mode: super::approval::ModeCell,
    /// The mode the CLI was last told (at start, then by `set_permission_mode` before a turn).
    applied: crate::config::PermissionMode,
    /// The CLI's session id, from its latest `system`/`init` message.
    native: Arc<Mutex<Option<String>>>,
    /// This turn's tool calls that edit files and have not answered yet: only their paths are
    /// kept, not what the tool answered. Cleared when a turn starts (ids may come back later).
    edits: std::collections::HashSet<String>,
    model: Option<String>,
    effort: Option<String>,
    next: u64,
    turn: Option<Turn>,
}

impl Conn {
    /// A `system` task message as a Task event, for subagents and background commands only.
    fn task_event(&mut self, v: &Value) -> Option<AgentEvent> {
        let str_of = |k: &str| v.get(k).and_then(Value::as_str);
        let id = str_of("task_id")?.to_string();
        let (state, detail) = match str_of("subtype")? {
            "task_started" => {
                let kind = task_kind(str_of("task_type").unwrap_or(""));
                let background = v.get("is_backgrounded").and_then(Value::as_bool) == Some(true);
                if kind != super::TaskKind::Subagent && !background {
                    return None; // a foreground command is already a tool call of the answer
                }
                let desc = str_of("description").unwrap_or("");
                let title = match str_of("subagent_type") {
                    Some(t) if !t.is_empty() => format!("{t}: {desc}"),
                    _ => desc.to_string(),
                };
                self.tasks.insert(id.clone(), ShownTask { tool_use_id: str_of("tool_use_id").unwrap_or("").to_string(), kind, title, background });
                (super::TaskState::Running, None)
            }
            "task_progress" => (super::TaskState::Running, str_of("last_tool_name").map(String::from)),
            "task_updated" => (task_state(v.pointer("/patch/status").and_then(Value::as_str)?)?, None),
            "task_notification" => (task_state(str_of("status")?)?, str_of("summary").map(String::from)),
            _ => return None,
        };
        let t = self.tasks.get(&id)?;
        let ev = AgentEvent::Task { conv_id: self.conv_id.clone(), id: id.clone(), kind: t.kind, title: t.title.clone(), background: t.background, state, detail };
        if str_of("subtype") == Some("task_notification") {
            self.tasks.remove(&id);
        }
        Some(ev)
    }

    fn end(&self, reason: &str) -> AgentEvent {
        AgentEvent::TurnEnd { conv_id: self.conv_id.clone(), stop_reason: reason.into() }
    }

    fn error(&self, code: ErrorCode) -> AgentEvent {
        AgentEvent::Error { conv_id: self.conv_id.clone(), code, hint: None }
    }

    fn finish(&mut self, ev: AgentEvent) {
        self.auto = false;
        if let Some(t) = self.turn.take() {
            // A model/effort change still unanswered: the CLI may apply it later, so what the
            // session runs on is unknown; the next turn sends the wanted values again.
            if t.pending_model.is_some() {
                self.model = None;
            }
            if t.pending_effort.is_some() {
                self.effort = None;
            }
            t.finish(ev);
        }
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}-{}", self.next)
    }

    async fn send_queued(&mut self) -> bool {
        // Nothing waiting: the message already left (later control replies, e.g. to an interrupt,
        // must not end the turn — only its result, an exit or the Stop deadline do).
        if self.turn.as_ref().is_none_or(|t| t.queued.is_none()) {
            return true;
        }
        // Stop may have landed while model/effort changes were being answered: never send then.
        if self.turn.as_ref().is_some_and(|t| t.flag.load(SeqCst)) {
            let ev = self.end("cancelled");
            self.finish(ev);
            return true;
        }
        let Some(msg) = self.turn.as_mut().and_then(|t| t.queued.take()) else { return true };
        self.child.send(&msg).await.is_ok()
    }

    /// The CLI started a turn by itself (a background task it ran finished after the answer):
    /// its events go out as Idle telemetry, opened by AutoTurn and closed by the usual TurnEnd.
    fn start_auto_turn(&mut self) {
        let (tx, mut rx) = mpsc::unbounded_channel::<AgentEvent>();
        let telemetry = self.telemetry.clone();
        tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                let _ = telemetry.send(Telemetry::Idle(ev));
            }
        });
        let (done, _) = oneshot::channel();
        let _ = tx.send(AgentEvent::AutoTurn { conv_id: self.conv_id.clone(), agent: crate::config::AgentKind::Claude });
        self.auto = true;
        self.bg_done = false;
        // A turn the CLI started itself runs in the mode the CLI has.
        self.turn = Some(Turn { mode: self.applied, pending_mode: None, events: tx, done, flag: Arc::new(AtomicBool::new(false)), deadline: None, auth_failed: false, rate_limited: false, waiting: vec![], queued: None, pending_model: None, pending_effort: None, accepted: true, blocks: Default::default() });
    }

    async fn handle(&mut self, v: Value) {
        let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
        if self.turn.is_none() && kind == "system" {
            let sub = v.get("subtype").and_then(Value::as_str);
            // Only after a background task ended with no turn open: anything else starting is not a
            // turn of its own (a stray status must not open a phantom one).
            if sub == Some("task_notification") {
                self.bg_done = true;
            }
            if self.bg_done && (sub == Some("init") || (sub == Some("session_state_changed") && v.get("state").and_then(Value::as_str) == Some("running"))) {
                self.start_auto_turn();
            }
        }
        // The CLI answering for this turn (after the message left) proves it read the message.
        // Status (`system`) traffic proves nothing about this message.
        if matches!(kind, "stream_event" | "assistant" | "user" | "result") {
            let conv_id = self.conv_id.clone();
            if let Some(t) = self.turn.as_mut().filter(|t| t.queued.is_none() && !t.accepted) {
                t.accepted = true;
                let _ = t.events.send(AgentEvent::Accepted { conv_id });
            }
        }
        match kind {
            "stream_event" => {
                let Some(t) = self.turn.as_mut() else { return };
                let ev = v.get("event").cloned().unwrap_or(Value::Null);
                if is_thinking(&ev) {
                    let _ = t.events.send(AgentEvent::Thinking { conv_id: self.conv_id.clone() });
                }
                if ev.get("type").and_then(Value::as_str) == Some("content_block_start") && ev.pointer("/content_block/type").and_then(Value::as_str) == Some("text") {
                    t.blocks.next();
                }
                if ev.get("type").and_then(Value::as_str) == Some("content_block_delta") && ev.pointer("/delta/type").and_then(Value::as_str) == Some("text_delta") {
                    if let Some(text) = ev.pointer("/delta/text").and_then(Value::as_str) {
                        let text = t.blocks.join("", text);
                        let _ = t.events.send(AgentEvent::TextDelta { conv_id: self.conv_id.clone(), text });
                    }
                }
            }
            // A subagent's own messages: its calls show as its last step, never as the answer's.
            "assistant" | "user" | "stream_event" if v.get("parent_tool_use_id").and_then(Value::as_str).is_some_and(|p| !p.is_empty()) => {
                let parent = v.get("parent_tool_use_id").and_then(Value::as_str).unwrap_or("");
                let Some(t) = self.turn.as_ref() else { return };
                if kind != "assistant" {
                    return;
                }
                let Some((id, task)) = self.tasks.iter().find(|(_, s)| s.tool_use_id == parent) else { return };
                for b in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                    if let Some((_, what)) = tool_of(b).filter(|(_, w)| !w.is_empty()) {
                        let _ = t.events.send(AgentEvent::Task { conv_id: self.conv_id.clone(), id: id.clone(), kind: task.kind, title: task.title.clone(), background: task.background, state: super::TaskState::Running, detail: Some(what) });
                    }
                }
            }
            "assistant" => {
                let conv_id = self.conv_id.clone();
                let Some(t) = self.turn.as_mut() else { return };
                if v.get("error").and_then(Value::as_str) == Some("authentication_failed") {
                    t.auth_failed = true;
                }
                if v.get("error").and_then(Value::as_str) == Some("rate_limit") {
                    t.rate_limited = true;
                }
                for b in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                    if let Some(steps) = plan_of(b) {
                        let _ = t.events.send(AgentEvent::Plan { conv_id: conv_id.clone(), steps });
                    }
                    if let Some((kind, title)) = tool_of(b) {
                        let call_id = b.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                        if kind == ToolKind::FileEdit {
                            self.edits.insert(call_id.clone());
                        }
                        let _ = t.events.send(AgentEvent::Tool { conv_id: conv_id.clone(), call_id, kind, title });
                    }
                }
            }
            // Tool results come back as a user message.
            "user" => {
                let Some(t) = self.turn.as_ref() else { return };
                for b in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                    if let Some((call_id, output, ok)) = tool_result(b) {
                        let output = if self.edits.remove(&call_id) { String::new() } else { output };
                        let _ = t.events.send(AgentEvent::ToolDone { conv_id: self.conv_id.clone(), call_id, output, exit_code: None, ok });
                    }
                }
            }
            // Quota numbers arrive in a turn, or any time between turns; unknown keys are fine.
            "rate_limit_event" => {
                let Some(info) = v.get("rate_limit_info").filter(|i| i.is_object()) else { return };
                if info.get("status").and_then(Value::as_str) == Some("rejected") {
                    if let Some(t) = self.turn.as_mut() {
                        t.rate_limited = true;
                    }
                }
                let _ = self.telemetry.send(Telemetry::RateLimit(RateSource::ClaudeEvent(info.clone())));
            }
            "system" => {
                if let (Some((code, attempt, max, delay_ms)), Some(t)) = (status_of(&v), self.turn.as_ref()) {
                    let _ = t.events.send(AgentEvent::Status { conv_id: self.conv_id.clone(), code, attempt, max, delay_ms });
                }
                if let Some(ev) = self.task_event(&v) {
                    // In the turn it belongs to the answer; after it, it still reaches the dock.
                    match self.turn.as_ref() {
                        Some(t) => { let _ = t.events.send(ev); }
                        None => { let _ = self.telemetry.send(Telemetry::Idle(ev)); }
                    }
                }
                if v.get("subtype").and_then(Value::as_str) == Some("compact_boundary") {
                    let _ = self.telemetry.send(Telemetry::Compacted);
                }
                if v.get("subtype").and_then(Value::as_str) == Some("init") {
                    if let Some(id) = v.get("session_id").and_then(Value::as_str) {
                        *self.native.lock().unwrap() = Some(id.to_string());
                        // Recorded at once: a crash mid-answer must not lose the id.
                        if let Some(t) = self.turn.as_ref() {
                            let _ = t.events.send(AgentEvent::Session { conv_id: self.conv_id.clone(), agent: crate::config::AgentKind::Claude, native_id: id.to_string() });
                        }
                    }
                }
            }
            "result" => {
                let Some(t) = self.turn.as_ref() else { return };
                let ev = if t.flag.load(SeqCst) {
                    self.end("cancelled")
                } else if v.get("is_error").and_then(Value::as_bool) != Some(true) {
                    self.end(v.get("stop_reason").and_then(Value::as_str).unwrap_or("end_turn"))
                } else if t.auth_failed || v.get("api_error_status").and_then(Value::as_u64) == Some(401) {
                    self.error(ErrorCode::AuthRequired)
                } else if t.rate_limited || v.get("api_error_status").and_then(Value::as_u64) == Some(429) {
                    self.error(ErrorCode::QuotaExceeded)
                } else {
                    self.error(ErrorCode::RequestFailed)
                };
                // Asked after the turn has ended: the answer never delays TurnEnd.
                let ask = matches!(ev, AgentEvent::TurnEnd { ref stop_reason, .. } if stop_reason != "cancelled")
                    || matches!(ev, AgentEvent::Error { code, .. } if code != ErrorCode::AuthRequired);
                self.finish(ev);
                if ask {
                    let id = self.next_id("ctx");
                    let req = control(&id, json!({ "subtype": "get_context_usage", "detail": "summary" }));
                    if self.child.send(&req).await.is_ok() {
                        self.ctx_wait = Some(PendingCtx { id, deadline: tokio::time::Instant::now() + CONTEXT_TIMEOUT });
                    }
                }
            }
            // Answers to our control requests (model / effort / interrupt / context).
            "control_response" => {
                let id = v.pointer("/response/request_id").and_then(Value::as_str).unwrap_or("").to_string();
                let failed = v.pointer("/response/subtype").and_then(Value::as_str) == Some("error");
                if self.ctx_wait.as_ref().is_some_and(|w| w.id == id) {
                    self.ctx_wait = None;
                    if !failed {
                        if let Some(sample) = context_sample(v.pointer("/response/response").unwrap_or(&Value::Null)) {
                            let _ = self.telemetry.send(Telemetry::Context(sample));
                        }
                    }
                    return;
                }
                let Some(t) = self.turn.as_mut() else { return };
                if t.pending_mode.as_ref().is_some_and(|(r, _)| *r == id) {
                    let (_, mode) = t.pending_mode.take().unwrap();
                    if failed {
                        // The CLI kept its old mode: this turn does not run in it.
                        let ev = self.error(ErrorCode::RequestFailed);
                        self.finish(ev);
                        return;
                    }
                    self.applied = mode;
                } else if t.pending_model.as_ref().is_some_and(|(r, _)| *r == id) {
                    let (_, model) = t.pending_model.take().unwrap_or_default();
                    if failed {
                        // The CLI kept its old model: do not run this turn on it.
                        let ev = self.error(ErrorCode::RequestFailed);
                        self.finish(ev);
                        return;
                    }
                    self.model = model;
                } else if t.pending_effort.as_ref().is_some_and(|(r, _)| *r == id) {
                    let (_, effort) = t.pending_effort.take().unwrap_or_default();
                    if failed {
                        let _ = t.events.send(AgentEvent::Notice { conv_id: self.conv_id.clone(), code: "effort_next_chat".into() });
                    } else {
                        self.effort = effort;
                    }
                }
                let ready = match self.turn.as_mut() {
                    Some(t) => {
                        t.waiting.retain(|w| *w != id);
                        t.waiting.is_empty()
                    }
                    None => false,
                };
                if ready && !self.send_queued().await {
                    let ev = self.error(ErrorCode::Crashed);
                    self.finish(ev);
                }
            }
            // Permission prompts (bypass mode should not send any): allow, unless stopped.
            "control_request" => {
                let id = v.get("request_id").cloned().unwrap_or(Value::Null);
                let stopping = self.turn.as_ref().is_none_or(|t| t.flag.load(SeqCst));
                // Not Full access: the request waits for the user; the reply goes once they answer
                // (the read loop goes on meanwhile).
                if !stopping && self.turn.as_ref().is_some_and(|t| t.mode != crate::config::PermissionMode::Full) && v.pointer("/request/subtype").and_then(Value::as_str) == Some("can_use_tool") {
                    let input = v.pointer("/request/input").cloned().unwrap_or(json!({}));
                    let block = json!({ "type": "tool_use", "name": v.pointer("/request/tool_name").cloned().unwrap_or(Value::Null), "input": input.clone() });
                    let (kind, title) = tool_of(&block).unwrap_or((ToolKind::Other, String::new()));
                    // "Always allow" = the rules Claude suggests for this session (verified live:
                    // sent back as `updatedPermissions`, the same request is not asked again).
                    let rules = v.pointer("/request/permission_suggestions").filter(|r| r.as_array().is_some_and(|a| !a.is_empty())).cloned();
                    let events = self.turn.as_ref().map(|t| t.events.clone());
                    let (aid, rx) = super::approval::BROKER.ask(&self.conv_id, events.as_ref(), kind, title, rules.is_some(), true);
                    let (child, conv) = (self.child.clone(), self.conv_id.clone());
                    tokio::spawn(async move {
                        let a = super::approval::wait(&conv, &aid, rx, events).await;
                        let r = match a {
                            super::approval::ApprovalAnswer::Deny => json!({ "behavior": "deny", "message": "Denied by the user" }),
                            super::approval::ApprovalAnswer::Stop => json!({ "behavior": "deny", "message": "Stopped by the user" }),
                            super::approval::ApprovalAnswer::Always if rules.is_some() => json!({ "behavior": "allow", "updatedInput": input, "updatedPermissions": rules }),
                            _ => json!({ "behavior": "allow", "updatedInput": input }),
                        };
                        let _ = child.send(&json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": r } })).await;
                    });
                    return;
                }
                let reply = if v.pointer("/request/subtype").and_then(Value::as_str) == Some("can_use_tool") {
                    let r = if stopping {
                        json!({ "behavior": "deny", "message": "Stopped by the user" })
                    } else {
                        json!({ "behavior": "allow", "updatedInput": v.pointer("/request/input").cloned().unwrap_or(json!({})) })
                    };
                    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": r } })
                } else {
                    json!({ "type": "control_response", "response": { "subtype": "error", "request_id": id, "error": "not supported by this client" } })
                };
                let _ = self.child.send(&reply).await;
            }
            _ => {}
        }
    }

    async fn start_turn(&mut self, p: Prompt, events: EventTx, done: oneshot::Sender<()>, flag: Arc<AtomicBool>) -> bool {
        let msg = match user_message(&p) {
            Ok(m) => m,
            Err(_) => {
                let _ = events.send(self.error(ErrorCode::RequestFailed));
                let _ = done.send(());
                return true;
            }
        };
        let mut waiting = vec![];
        let mut sends = vec![];
        let (mut pending_model, mut pending_effort) = (None, None);
        // The mode changed in Settings since the CLI was last told: tell it before this turn, and
        // send the question only once it said yes (otherwise it would run in the old mode).
        let live = *self.mode.lock().unwrap();
        let mut pending_mode = None;
        if live != self.applied {
            let id = self.next_id("mode");
            sends.push(control(&id, json!({ "subtype": "set_permission_mode", "mode": super::launch::claude_mode_name(live) })));
            waiting.push(id.clone());
            pending_mode = Some((id, live));
        }
        if p.model.is_some() && p.model != self.model {
            let id = self.next_id("model");
            sends.push(control(&id, json!({ "subtype": "set_model", "model": p.model })));
            waiting.push(id.clone());
            pending_model = Some((id, p.model.clone()));
        }
        if p.effort.is_some() && p.effort != self.effort {
            let id = self.next_id("effort");
            sends.push(control(&id, json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": p.effort } })));
            waiting.push(id.clone());
            pending_effort = Some((id, p.effort.clone()));
        }
        let direct = waiting.is_empty();
        // A context answer still outstanding belongs to the old turn: forget it.
        self.ctx_wait = None;
        self.edits.clear();
        self.bg_done = false;
        self.turn = Some(Turn { mode: live, pending_mode, events, done, flag, deadline: None, auth_failed: false, rate_limited: false, waiting, queued: Some(msg), pending_model, pending_effort, accepted: false, blocks: Default::default() });
        for s in sends {
            if self.child.send(&s).await.is_err() {
                return false;
            }
        }
        !direct || self.send_queued().await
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
            let ctx_deadline = self.ctx_wait.as_ref().map(|w| w.deadline);
            let ctx_timer = async move {
                match ctx_deadline {
                    Some(d) => tokio::time::sleep_until(d).await,
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                biased;
                // Ordered: a passed Stop deadline, then commands (Stop), then the agent's output.
                _ = wait => {
                    let ev = self.end("cancelled");
                    self.finish(ev);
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
                        } else if !self.start_turn(p, events, done, flag).await {
                            let ev = self.error(ErrorCode::Crashed);
                            self.finish(ev);
                            return;
                        }
                    }
                    Some(Cmd::Steer(p, reply)) => {
                        use super::manager::SteerError;
                        // Only into a turn whose own message left and that is not being stopped.
                        let open = self.turn.as_ref().is_some_and(|t| t.queued.is_none() && t.deadline.is_none() && !t.flag.load(SeqCst));
                        let r = if !open {
                            Err(SteerError::NoTurn)
                        } else {
                            match user_message(&p) {
                                Ok(msg) if self.child.send(&msg).await.is_ok() => Ok(()),
                                _ => Err(SteerError::Failed),
                            }
                        };
                        let _ = reply.send(r);
                    }
                    Some(Cmd::Cancel(f)) => {
                        let auto = self.auto;
                        let Some(t) = self.turn.as_mut() else { continue };
                        // A turn the CLI started by itself has no Stop flag of the manager's: any Stop of
                        // this chat stops it.
                        if !Arc::ptr_eq(&f, &t.flag) && !auto {
                            continue;
                        }
                        if t.queued.is_some() {
                            // The message never left: nothing to interrupt.
                            let ev = self.end("cancelled");
                            self.finish(ev);
                            continue;
                        }
                        if t.deadline.is_none() {
                            t.deadline = Some(tokio::time::Instant::now() + grace);
                            let id = self.next_id("interrupt");
                            let _ = self.child.send(&control(&id, json!({ "subtype": "interrupt" }))).await;
                        }
                    }
                    Some(Cmd::Shutdown) | None => {
                        let ev = self.end("cancelled");
                        self.finish(ev);
                        return;
                    }
                },
                _ = ctx_timer => self.ctx_wait = None,
                v = rx.recv() => match v {
                    Some(v) => self.handle(v).await,
                    None => {
                        let ev = self.error(ErrorCode::Crashed);
                        self.finish(ev);
                        return;
                    }
                },
            }
        }
    }
}

impl ClaudeBackend {
    /// Start the CLI (model and effort of the first message become its flags), and wait for the
    /// answer to the `initialize` control request. Cancel or timeout → the process is gone.
    pub async fn spawn(spec: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>, first: &Prompt) -> Result<ClaudeBackend, StartError> {
        Self::spawn_with(spec, conv_id, cwd, opts, cancel, first, None, super::telemetry::discard()).await
    }

    /// Like `spawn`, continuing session `resume` (`--resume`). The CLI exits before answering
    /// `initialize` when it does not know the session: that is `ResumeFailed`.
    pub async fn spawn_with(spec: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>, first: &Prompt, resume: Option<String>, telemetry: super::telemetry::TelemetryTx) -> Result<ClaudeBackend, StartError> {
        let mut spec = spec;
        // Values reach a command line (a `.cmd` shim on Windows): only plain ids pass, checked
        // before anything is resolved or started.
        let unsafe_value = resume.iter().chain(first.model.iter()).chain(first.effort.iter()).any(|v| !super::process::safe_arg(v));
        if unsafe_value {
            return Err(START_FAILED);
        }
        if let Some(id) = &resume {
            spec.args.extend(["--resume".to_string(), id.clone()]);
        }
        let lost = if resume.is_some() { StartError::ResumeFailed } else { START_FAILED };
        if let Some(m) = &first.model {
            spec.args.extend(["--model".to_string(), m.clone()]);
        }
        if let Some(e) = &first.effort {
            spec.args.extend(["--effort".to_string(), e.clone()]);
        }
        let (program, args) = resolve(&spec)?;
        let (child, mut rx) = Child::spawn(&program, &args, &spec.envs, &cwd).await.map_err(|_| START_FAILED)?;
        let child = Arc::new(child);
        let outcome = {
            let hs = async {
                child.send(&control("init", json!({ "subtype": "initialize" }))).await.map_err(|_| START_FAILED)?;
                loop {
                    let v = rx.recv().await.ok_or(lost)?;
                    if v.get("type").and_then(Value::as_str) == Some("control_response") && v.pointer("/response/request_id").and_then(Value::as_str) == Some("init") {
                        return if v.pointer("/response/subtype").and_then(Value::as_str) == Some("success") { Ok(()) } else { Err(START_FAILED) };
                    }
                }
            };
            tokio::select! {
                r = hs => r,
                _ = tokio::time::sleep(opts.start_timeout) => Err(StartError::TimedOut),
                _ = cancel => Err(StartError::Cancelled),
            }
        };
        if let Err(e) = outcome {
            child.kill_and_wait().await;
            return Err(e);
        }
        let (tx, cmds) = mpsc::unbounded_channel();
        let dead = Arc::new(AtomicBool::new(false));
        let native = Arc::new(Mutex::new(resume));
        let mode: super::approval::ModeCell = Arc::new(Mutex::new(spec.permission));
        let conn = Conn { auto: false, bg_done: false, tasks: Default::default(), telemetry, ctx_wait: None, child: child.clone(), conv_id: conv_id.clone(), mode: mode.clone(), applied: spec.permission, native: native.clone(), edits: Default::default(), model: first.model.clone(), effort: first.effort.clone(), next: 0, turn: None };
        let task = tokio::spawn({
            let (dead, child) = (dead.clone(), child.clone());
            async move {
                conn.run(rx, cmds, opts.cancel_grace).await;
                dead.store(true, SeqCst);
                child.kill_and_wait().await;
            }
        });
        Ok(ClaudeBackend { mode, conv_id, native, tx, task: Mutex::new(Some(task)), child, dead })
    }
}

#[async_trait::async_trait]
impl AgentBackend for ClaudeBackend {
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

    fn native_id(&self) -> Option<String> {
        self.native.lock().unwrap().clone()
    }

    fn set_permission(&self, mode: crate::config::PermissionMode) {
        *self.mode.lock().unwrap() = mode;
    }

    async fn steer(&self, p: Prompt) -> Result<(), super::manager::SteerError> {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(Cmd::Steer(p, tx)).is_err() {
            return Err(super::manager::SteerError::Failed);
        }
        rx.await.unwrap_or(Err(super::manager::SteerError::Failed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_tools_are_named_with_what_they_work_on() {
        let t = |name: &str, input: Value| tool_of(&json!({"type":"tool_use","id":"x","name":name,"input":input}));
        assert_eq!(t("Skill", json!({"skill":"superpowers:brainstorming"})), Some((ToolKind::Other, "Skill: superpowers:brainstorming".into())));
        assert_eq!(t("Read", json!({"file_path":"/w/a.rs"})), Some((ToolKind::Other, "Read: /w/a.rs".into())));
        assert_eq!(t("Grep", json!({"pattern":"foo","path":"/w"})), Some((ToolKind::Other, "Grep: foo".into())));
        assert_eq!(t("WebFetch", json!({"url":"https://example.com"})), Some((ToolKind::Other, "WebFetch: https://example.com".into())));
        assert_eq!(t("Task", json!({"description":"find the bug","prompt":"long"})), Some((ToolKind::Other, "Task: find the bug".into())));
        assert_eq!(t("TodoWrite", json!({"todos":[]})), Some((ToolKind::Other, "TodoWrite".into())), "no known argument: the name only");
        assert_eq!(t("Bash", json!({"command":"ls"})), Some((ToolKind::Command, "ls".into())));
    }

    #[test]
    fn a_todo_list_is_read_as_the_plan() {
        let b = json!({"type":"tool_use","id":"x","name":"TodoWrite","input":{"todos":[
            {"content":"Read the code","status":"completed","activeForm":"Reading"},
            {"content":"Fix the bug","status":"in_progress","activeForm":"Fixing"},
            {"content":"Run tests","status":"pending","activeForm":"Running"}]}});
        let steps = plan_of(&b).unwrap();
        assert_eq!(steps.iter().map(|s| (s.text.as_str(), s.state)).collect::<Vec<_>>(), vec![("Read the code", super::super::StepState::Done), ("Fix the bug", super::super::StepState::Active), ("Run tests", super::super::StepState::Pending)]);
        assert!(plan_of(&json!({"type":"tool_use","name":"Bash","input":{}})).is_none());
    }

    #[test]
    fn retries_and_compaction_are_statuses() {
        use super::super::StatusCode;
        assert_eq!(status_of(&json!({"type":"system","subtype":"api_retry","attempt":2,"max_retries":10,"retry_delay_ms":8000})), Some((StatusCode::Retrying, Some(2), Some(10), Some(8000))));
        assert_eq!(status_of(&json!({"type":"system","subtype":"status","status":"compacting"})).map(|s| s.0), Some(StatusCode::Compacting));
        assert_eq!(status_of(&json!({"type":"system","subtype":"status","status":"requesting"})).map(|s| s.0), Some(StatusCode::Clear));
        assert_eq!(status_of(&json!({"type":"system","subtype":"init"})), None);
    }

    #[test]
    fn thinking_is_seen_from_the_stream() {
        let start = json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}});
        let delta = json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}});
        let text = json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"hi"}});
        assert!(is_thinking(&start) && is_thinking(&delta));
        assert!(!is_thinking(&text));
    }

    #[test]
    fn pending_ctx_expires_after_five_seconds() {
        let t0 = tokio::time::Instant::now();
        let p = PendingCtx { id: "ctx-1".into(), deadline: t0 + CONTEXT_TIMEOUT };
        assert_eq!(CONTEXT_TIMEOUT, Duration::from_secs(5));
        assert!(!p.expired(t0 + Duration::from_millis(4999)));
        assert!(p.expired(t0 + Duration::from_secs(5)));
    }

    #[tokio::test]
    async fn claude_rejects_unsafe_values_without_spawning() {
        let spec = || LaunchSpec { permission: Default::default(), kind: crate::config::AgentKind::Claude, program: "/nonexistent/edgemate-no-such-claude".into(), args: vec![], envs: vec![] };
        let cases: [(Option<&str>, Option<&str>, Option<&str>); 4] = [(Some("x&calc"), None, None), (None, Some("%PATH%"), None), (None, None, Some("-x")), (Some(&"a".repeat(129)), None, None)];
        for (model, effort, resume) in cases {
            let (_c, cancel) = oneshot::channel();
            let first = Prompt { model: model.map(String::from), effort: effort.map(String::from), ..Prompt::text("hi") };
            let r = ClaudeBackend::spawn_with(spec(), "c".into(), std::env::temp_dir(), SpawnOpts::default(), cancel, &first, resume.map(String::from), super::super::telemetry::discard()).await;
            assert!(matches!(r, Err(StartError::Failed(ErrorCode::StartFailed))), "{model:?} {effort:?} {resume:?}");
        }
    }
}
