//! Codex backend over `codex app-server` (JSON-RPC lines without a "jsonrpc" field).
//! One app-server process and one thread per conversation; one turn at a time.
use super::acp::{SpawnOpts, StartError};
use super::jsonl::Child;
use super::launch::{resolve, LaunchSpec};
use super::manager::AgentBackend;
use super::telemetry::{ContextSample, RateSource, Telemetry, TelemetryTx};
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
    /// Read the account's rate limits on this process; None when the server refuses.
    RateLimits(oneshot::Sender<Option<Value>>),
    /// A message for the running turn (`turn/steer`); answered with the server's reply.
    Steer(Prompt, oneshot::Sender<Result<(), super::manager::SteerError>>),
    Shutdown,
}

pub struct CodexBackend {
    /// The session's permission mode (Settings may change it; the next turn carries it).
    mode: super::approval::ModeCell,
    conv_id: String,
    thread_id: String,
    tx: mpsc::UnboundedSender<Cmd>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    child: Arc<Child>,
    dead: Arc<AtomicBool>,
}

const START_FAILED: StartError = StartError::Failed(ErrorCode::StartFailed);

/// Send a request and wait for its response, skipping notifications.
async fn request(child: &Child, rx: &mut mpsc::UnboundedReceiver<Value>, id: u64, method: &str, params: Value) -> Result<Value, StartError> {
    request_or(child, rx, id, method, params, START_FAILED, &mut vec![]).await
}

/// Like `request`, with `refused` as the error when the server answers with an error. The
/// notifications that come before the answer are put in `notes` (the caller decides which count).
async fn request_or(child: &Child, rx: &mut mpsc::UnboundedReceiver<Value>, id: u64, method: &str, params: Value, refused: StartError, notes: &mut Vec<Value>) -> Result<Value, StartError> {
    child.send(&json!({ "id": id, "method": method, "params": params })).await.map_err(|_| START_FAILED)?;
    loop {
        let v = rx.recv().await.ok_or(START_FAILED)?;
        if v.get("method").is_none() && v.get("id").and_then(Value::as_u64) == Some(id) {
            if v.get("error").is_some() {
                return Err(refused);
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
        if v.get("id").is_none() {
            notes.push(v);
        }
    }
}

/// A context sample from a `thread/tokenUsage/updated` notification. `last` is the latest
/// request (what the context holds now); `total` is the running sum over the thread.
fn usage_sample(params: &Value, model: Option<&str>) -> Option<ContextSample> {
    let usage = params.get("tokenUsage")?;
    Some(ContextSample {
        used: usage.pointer("/last/totalTokens").and_then(Value::as_u64)?,
        window: usage.get("modelContextWindow").and_then(Value::as_u64),
        compact_threshold: None,
        model: model.map(String::from),
    })
}

/// The error code for a failed turn (fixed codes only; the CLI's message is never shown).
fn turn_error_code(err: &Value) -> ErrorCode {
    // A plain variant is a string; one with data is an object with the variant as its only key.
    let info = err.get("codexErrorInfo");
    let name = info.and_then(Value::as_str).or_else(|| info.and_then(Value::as_object).and_then(|o| o.keys().next()).map(String::as_str));
    match name {
        Some("unauthorized") => ErrorCode::AuthRequired,
        Some("usageLimitExceeded" | "rateLimitExceeded" | "sessionBudgetExceeded" | "apiKeySpendLimitExceeded" | "projectSpendLimitExceeded" | "organizationSpendLimitExceeded") => ErrorCode::QuotaExceeded,
        _ => ErrorCode::RequestFailed,
    }
}

/// The text of a finished tool item: command output, or the changed paths.
fn tool_done(item: &Value) -> Option<(String, Option<i32>, bool)> {
    match item.get("type")?.as_str()? {
        "commandExecution" => {
            let code = item.get("exitCode").and_then(Value::as_i64).map(|c| c as i32);
            let ok = match code {
                Some(c) => c == 0,
                None => item.get("status").and_then(Value::as_str) == Some("completed"),
            };
            Some((item.get("aggregatedOutput").and_then(Value::as_str).unwrap_or("").to_string(), code, ok))
        }
        "fileChange" => {
            // The paths are the item's title (sent again at the end): no output is kept.
            Some((String::new(), None, item.get("status").and_then(Value::as_str) == Some("completed")))
        }
        // The other calls have no output of their own worth keeping: only how they ended.
        "mcpToolCall" | "dynamicToolCall" | "webSearch" | "imageGeneration" | "collabAgentToolCall" => {
            let status = item.get("status").and_then(Value::as_str);
            Some((String::new(), None, !matches!(status, Some("failed" | "declined" | "interrupted"))))
        }
        _ => None,
    }
}

/// Every path a file change touches, once each, one per line.
fn change_paths(item: &Value) -> String {
    let mut seen = std::collections::HashSet::new();
    let paths: Vec<&str> = item.get("changes").and_then(Value::as_array).into_iter().flatten().filter_map(|c| c.get("path").and_then(Value::as_str)).filter(|p| seen.insert(*p)).collect();
    paths.join("\n")
}

/// Tool activity shown for an item, if it is one.
fn tool_of(item: &Value) -> Option<(ToolKind, String)> {
    let t = item.get("type")?.as_str()?;
    match t {
        "commandExecution" => Some((ToolKind::Command, item.get("command").and_then(Value::as_str).unwrap_or("").to_string())),
        "fileChange" => Some((ToolKind::FileEdit, change_paths(item))),
        "mcpToolCall" => Some((ToolKind::Other, item.get("tool").and_then(Value::as_str).unwrap_or(t).to_string())),
        // A subagent call names what it does with the subagent (spawn, wait, send input...).
        "collabAgentToolCall" => Some((ToolKind::Other, format!("subagent {}", item.get("tool").and_then(Value::as_str).unwrap_or("call")))),
        "dynamicToolCall" | "webSearch" | "imageGeneration" => Some((ToolKind::Other, t.to_string())),
        _ => None,
    }
}

/// What a card shows for an approval request: the kind, a title like a tool row's, and whether
/// the CLI can allow it for the whole session.
fn approval_card(method: &str, p: &Value) -> (ToolKind, String, bool) {
    let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let command = || match p.get("command") {
        Some(Value::String(c)) => c.clone(),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    };
    match method {
        "item/commandExecution/requestApproval" | "execCommandApproval" => (ToolKind::Command, command(), true),
        // The folder it may write to, else its reason (the paths come with the item itself).
        "item/fileChange/requestApproval" | "applyPatchApproval" => {
            let t = [s("grantRoot"), s("reason")].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
            (ToolKind::FileEdit, t, true)
        }
        // Network or file-system access beyond the sandbox: the card shows exactly what is asked
        // (the paths included). Allow once grants it for this turn, Always for the session
        // (`PermissionGrantScope` turn | session, app-server-protocol v2 at rust-v0.178.0).
        _ => {
            let asked: serde_json::Map<String, Value> = ["network", "fileSystem"].into_iter().filter_map(|k| p.pointer(&format!("/permissions/{k}")).filter(|v| !v.is_null()).map(|v| (k.to_string(), v.clone()))).collect();
            (ToolKind::Other, format!("permissions: {}", Value::Object(asked)), true)
        }
    }
}

/// The reply to an approval request once the user (or Stop) answered.
fn user_reply(method: &str, p: &Value, a: super::approval::ApprovalAnswer) -> Value {
    use super::approval::ApprovalAnswer::*;
    match method {
        "item/permissions/requestApproval" => {
            let mut r = approval_reply(method, p, !matches!(a, Once | Always)).unwrap_or(Value::Null);
            if a == Always {
                r["scope"] = json!("session");
            }
            r
        }
        "execCommandApproval" | "applyPatchApproval" => json!({ "decision": match a { Once => "approved", Always => "approved_for_session", Deny => "denied", Stop => "abort" } }),
        _ => json!({ "decision": match a { Once => "accept", Always => "acceptForSession", Deny => "decline", Stop => "cancel" } }),
    }
}

/// Answer for an approval request: allow while the turn runs, refuse after Stop.
fn approval_reply(method: &str, params: &Value, stopping: bool) -> Option<Value> {
    match method {
        // Grant exactly what was asked (nothing after Stop), for this turn only.
        "item/permissions/requestApproval" => {
            let mut granted = serde_json::Map::new();
            if !stopping {
                for k in ["network", "fileSystem"] {
                    if let Some(v) = params.pointer(&format!("/permissions/{k}")).filter(|v| !v.is_null()) {
                        granted.insert(k.into(), v.clone());
                    }
                }
            }
            Some(json!({ "permissions": granted, "scope": "turn" }))
        }
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            Some(json!({ "decision": if stopping { "cancel" } else { "accept" } }))
        }
        "execCommandApproval" | "applyPatchApproval" => Some(json!({ "decision": if stopping { "abort" } else { "approved" } })),
        _ => None,
    }
}

/// Whether a message is the `/compact` command, which Edgemate runs on the thread itself
/// (`thread/compact/start`): Codex reports no commands in app-server mode.
pub fn is_compact(p: &Prompt) -> bool {
    p.text.trim() == "/compact" && p.images.is_empty() && p.skills.is_empty()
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
    /// The permission mode this turn runs in (sent with its `turn/start`).
    mode: crate::config::PermissionMode,
    /// The model this turn asked for, current once the server accepts the turn.
    model: Option<String>,
    events: EventTx,
    done: oneshot::Sender<()>,
    flag: Arc<AtomicBool>,
    req: u64,
    id: Option<String>,
    want_interrupt: bool,
    deadline: Option<tokio::time::Instant>,
    /// A `/compact`: its reply is empty, so its id comes with `turn/started`.
    compact: bool,
    blocks: super::TextBlocks,
}

impl Turn {
    fn finish(self, ev: AgentEvent) {
        let _ = self.events.send(ev);
        let _ = self.done.send(());
    }
}

struct Conn {
    /// The session's permission mode as set now: in Full access approvals are answered at once,
    /// otherwise they wait for the user (`approval::BROKER`); each turn carries it.
    mode: super::approval::ModeCell,
    telemetry: TelemetryTx,
    /// The model the thread runs on: from thread start/resume, a turn's `model`, or a reroute.
    current_model: Option<String>,
    child: Arc<Child>,
    conv_id: String,
    thread_id: String,
    next: u64,
    turn: Option<Turn>,
    /// Turns already finished: their late events, approvals and completions are ignored.
    done_ids: std::collections::HashSet<String>,
    /// Rate-limit reads waiting for their answer, by request id.
    reads: std::collections::HashMap<u64, oneshot::Sender<Option<Value>>>,
    /// `turn/steer` requests waiting for their answer, by request id.
    steers: std::collections::HashMap<u64, oneshot::Sender<Result<(), super::manager::SteerError>>>,
    /// Subagents of the running turn, by their own thread id: the dock's key for it (never the
    /// thread id itself) and its title.
    subagents: std::collections::HashMap<String, (String, String)>,
    /// The thread has a turn (it was resumed, or the server took one here): only then is there
    /// anything to compact.
    has_turns: bool,
}

impl Conn {
    /// Whether an event (thread `thread`, turn `tid`) belongs to the running turn. Until the turn's
    /// start reply names its id, nothing does: events then cannot be told apart from another turn's.
    fn ours(&self, thread: Option<&str>, tid: Option<&str>) -> bool {
        if thread.is_some_and(|t| t != self.thread_id) {
            return false;
        }
        let Some(t) = self.turn.as_ref() else { return false };
        match (t.id.as_deref(), tid) {
            (Some(mine), Some(x)) => mine == x && !self.done_ids.contains(x),
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    fn finish(&mut self, ev: AgentEvent) {
        // A steer still unanswered when its turn ends never joined it: the sender sends it anew.
        for (_, tx) in self.steers.drain() {
            let _ = tx.send(Err(super::manager::SteerError::NoTurn));
        }
        if let Some(t) = self.turn.take() {
            if let Some(id) = &t.id {
                self.done_ids.insert(id.clone());
            }
            t.finish(ev);
        }
    }

    fn end(&self, reason: &str) -> AgentEvent {
        AgentEvent::TurnEnd { conv_id: self.conv_id.clone(), stop_reason: reason.into() }
    }

    fn error(&self, code: ErrorCode) -> AgentEvent {
        AgentEvent::Error { conv_id: self.conv_id.clone(), code, hint: None }
    }

    async fn interrupt(&mut self) {
        let Some(tid) = self.turn.as_ref().and_then(|t| t.id.clone()) else { return };
        if let Some(t) = self.turn.as_mut() {
            t.want_interrupt = false;
        }
        let id = self.next;
        self.next += 1;
        let _ = self.child.send(&json!({ "id": id, "method": "turn/interrupt", "params": { "threadId": self.thread_id, "turnId": tid } })).await;
    }

    async fn handle(&mut self, v: Value) {
        let method = v.get("method").and_then(Value::as_str).map(String::from);
        match (method, v.get("id").cloned()) {
            // A response: the only one we track is turn/start's (it carries the turn id).
            (None, Some(id)) => {
                if let Some(tx) = id.as_u64().and_then(|i| self.steers.remove(&i)) {
                    let _ = tx.send(if v.get("error").is_some() { Err(super::manager::SteerError::Failed) } else { Ok(()) });
                    return;
                }
                if let Some(tx) = id.as_u64().and_then(|i| self.reads.remove(&i)) {
                    let _ = tx.send(if v.get("error").is_some() { None } else { v.get("result").cloned() });
                    return;
                }
                let Some(t) = self.turn.as_mut() else { return };
                if id.as_u64() != Some(t.req) {
                    return;
                }
                if v.get("error").is_some() {
                    let ev = self.error(ErrorCode::RequestFailed);
                    self.finish(ev);
                    return;
                }
                if t.compact {
                    // Taken: the compaction runs as a turn, named by `turn/started`.
                    let _ = t.events.send(AgentEvent::Accepted { conv_id: self.conv_id.clone() });
                    return;
                }
                if let Some(id) = v.pointer("/result/turn/id").and_then(Value::as_str) {
                    t.id = Some(id.to_string());
                    self.has_turns = true;
                    if let Some(m) = t.model.clone() {
                        self.current_model = Some(m);
                    }
                    // The turn exists on the server: the agent has the question.
                    let _ = t.events.send(AgentEvent::Accepted { conv_id: self.conv_id.clone() });
                }
                if t.want_interrupt {
                    self.interrupt().await;
                }
            }
            // A request from the server (approvals): answered at once.
            (Some(m), Some(id)) => {
                let p = v.get("params").cloned().unwrap_or(Value::Null);
                let tid = p.get("turnId").and_then(Value::as_str);
                let thread = p.get("threadId").and_then(Value::as_str);
                let stopping = !self.ours(thread, tid) || self.turn.as_ref().is_none_or(|t| t.flag.load(SeqCst));
                // Not Full access: every approval waits for the user; the reply goes once they
                // answer (the read loop goes on meanwhile).
                if !stopping && self.turn.as_ref().is_some_and(|t| t.mode != crate::config::PermissionMode::Full) && approval_reply(&m, &p, true).is_some() {
                    let (kind, title, always) = approval_card(&m, &p);
                    let events = self.turn.as_ref().map(|t| t.events.clone());
                    let (aid, rx) = super::approval::BROKER.ask(&self.conv_id, events.as_ref(), kind, title, always, true);
                    let (child, conv) = (self.child.clone(), self.conv_id.clone());
                    tokio::spawn(async move {
                        let a = super::approval::wait(&conv, &aid, rx, events).await;
                        let _ = child.send(&json!({ "id": id, "result": user_reply(&m, &p, a) })).await;
                    });
                    return;
                }
                let reply = match approval_reply(&m, &p, stopping) {
                    Some(r) => json!({ "id": id, "result": r }),
                    None => json!({ "id": id, "error": { "code": -32601, "message": "not supported by this client" } }),
                };
                let _ = self.child.send(&reply).await;
            }
            (Some(m), None) => {
                let p = v.get("params").cloned().unwrap_or(Value::Null);
                let tid = p.get("turnId").and_then(Value::as_str).or_else(|| p.pointer("/turn/id").and_then(Value::as_str)).map(String::from);
                let thread = p.get("threadId").and_then(Value::as_str);
                // About the account, not a thread or turn (no `threadId`): taken before `ours()`.
                if m == "account/rateLimits/updated" {
                    let _ = self.telemetry.send(Telemetry::RateLimit(RateSource::CodexPush(p.clone())));
                    return;
                }
                // About the thread, not the running turn: also reported between turns.
                if thread == Some(self.thread_id.as_str()) {
                    match m.as_str() {
                        "thread/tokenUsage/updated" => {
                            if let Some(s) = usage_sample(&p, self.current_model.as_deref()) {
                                let _ = self.telemetry.send(Telemetry::Context(s));
                            }
                        }
                        "model/rerouted" => {
                            if let Some(to) = p.get("toModel").and_then(Value::as_str) {
                                self.current_model = Some(to.to_string());
                            }
                        }
                        "item/completed" if p.pointer("/item/type").and_then(Value::as_str) == Some("contextCompaction") => {
                            let _ = self.telemetry.send(Telemetry::Compacted);
                        }
                        _ => {}
                    }
                }
                // A subagent works on its own thread: only what it runs is shown, under its name.
                if let (Some(th), "item/started") = (thread, m.as_str()) {
                    if let Some((key, title)) = self.subagents.get(th).cloned() {
                        let item = p.get("item").cloned().unwrap_or(Value::Null);
                        if let (Some((_, what)), Some(t)) = (tool_of(&item), self.turn.as_ref()) {
                            let _ = t.events.send(AgentEvent::Task { conv_id: self.conv_id.clone(), id: key, kind: super::TaskKind::Subagent, title, background: false, state: super::TaskState::Running, detail: Some(what) });
                        }
                        return;
                    }
                }
                // A compaction's turn is only named here; Stop asked before that interrupts it now.
                if m == "turn/started" && thread == Some(self.thread_id.as_str()) {
                    if let (Some(t), Some(id)) = (self.turn.as_mut().filter(|t| t.compact && t.id.is_none()), tid.as_ref()) {
                        t.id = Some(id.clone());
                        if t.want_interrupt {
                            self.interrupt().await;
                        }
                        return;
                    }
                }
                if !self.ours(thread, tid.as_deref()) {
                    return;
                }
                if m == "item/started" && p.pointer("/item/type").and_then(Value::as_str) == Some("subAgentActivity") {
                    let item = p.get("item").cloned().unwrap_or(Value::Null);
                    let th = item.get("agentThreadId").and_then(Value::as_str).unwrap_or("").to_string();
                    let started = item.get("kind").and_then(Value::as_str) == Some("started");
                    if started {
                        let name = item.get("agentPath").and_then(Value::as_str).unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
                        let title = match item.get("model").and_then(Value::as_str) {
                            Some(m) => format!("{name} ({m})"),
                            None => name,
                        };
                        let key = format!("sub-{}", self.subagents.len() + 1);
                        self.subagents.insert(th.clone(), (key, title));
                    }
                    if let (Some((key, title)), Some(t)) = (self.subagents.get(&th).cloned(), self.turn.as_ref()) {
                        let state = if started { super::TaskState::Running } else { super::TaskState::Done };
                        let _ = t.events.send(AgentEvent::Task { conv_id: self.conv_id.clone(), id: key, kind: super::TaskKind::Subagent, title, background: false, state, detail: None });
                    }
                    return;
                }
                let Some(t) = self.turn.as_mut() else { return };
                match m.as_str() {
                    "turn/plan/updated" => {
                        let steps = super::bound_plan(p.get("plan").and_then(Value::as_array).into_iter().flatten().map(|s| {
                            let state = match s.get("status").and_then(Value::as_str) {
                                Some("completed") => super::StepState::Done,
                                Some("inProgress") => super::StepState::Active,
                                _ => super::StepState::Pending,
                            };
                            (s.get("step").and_then(Value::as_str).unwrap_or("").to_string(), state)
                        }));
                        let _ = t.events.send(AgentEvent::Plan { conv_id: self.conv_id.clone(), steps });
                    }
                    "item/started" | "item/completed" if p.pointer("/item/type").and_then(Value::as_str) == Some("contextCompaction") => {
                        let code = if m == "item/started" { super::StatusCode::Compacting } else { super::StatusCode::Clear };
                        let _ = t.events.send(AgentEvent::Status { conv_id: self.conv_id.clone(), code, attempt: None, max: None, delay_ms: None });
                    }
                    "item/agentMessage/delta" => {
                        if let Some(d) = p.get("delta").and_then(Value::as_str) {
                            let text = t.blocks.join(p.get("itemId").and_then(Value::as_str).unwrap_or(""), d);
                            let _ = t.events.send(AgentEvent::TextDelta { conv_id: self.conv_id.clone(), text });
                        }
                    }
                    "item/started" => {
                        let item = p.get("item").cloned().unwrap_or(Value::Null);
                        if item.get("type").and_then(Value::as_str) == Some("reasoning") {
                            let _ = t.events.send(AgentEvent::Thinking { conv_id: self.conv_id.clone() });
                        }
                        if let Some((kind, title)) = tool_of(&item) {
                            let call_id = item.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                            let _ = t.events.send(AgentEvent::Tool { conv_id: self.conv_id.clone(), call_id, kind, title });
                        }
                    }
                    "item/completed" => {
                        let item = p.get("item").cloned().unwrap_or(Value::Null);
                        if let Some((output, exit_code, ok)) = tool_done(&item) {
                            let call_id = item.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                            if item.get("type").and_then(Value::as_str) == Some("fileChange") {
                                // The full list of paths is only known now.
                                let _ = t.events.send(AgentEvent::Tool { conv_id: self.conv_id.clone(), call_id: call_id.clone(), kind: ToolKind::FileEdit, title: change_paths(&item) });
                            }
                            let _ = t.events.send(AgentEvent::ToolDone { conv_id: self.conv_id.clone(), call_id, output, exit_code, ok });
                        }
                    }
                    "turn/completed" => {
                        let stopped = t.flag.load(SeqCst);
                        let ev = match p.pointer("/turn/status").and_then(Value::as_str) {
                            Some("completed") => self.end("end_turn"),
                            Some("interrupted") => self.end("cancelled"),
                            _ if stopped => self.end("cancelled"),
                            _ => {
                                let code = turn_error_code(p.pointer("/turn/error").unwrap_or(&Value::Null));
                                if code == ErrorCode::QuotaExceeded {
                                    // The numbers changed: read them again.
                                    let _ = self.telemetry.send(Telemetry::RateLimit(RateSource::CodexReread));
                                }
                                self.error(code)
                            }
                        };
                        self.finish(ev);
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
                // Ordered: a passed Stop deadline, then commands (Stop), then the agent's output, so a
                // chatty agent can never starve Stop.
                // Stop was not honoured within the grace: the process is killed.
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
                        } else if is_compact(&p) && !self.has_turns {
                            // Nothing was ever said on this thread: no request is spent on it.
                            let _ = events.send(AgentEvent::Notice { conv_id: self.conv_id.clone(), code: "nothing_to_compact".into() });
                            let _ = events.send(self.end("end_turn"));
                            let _ = done.send(());
                        } else if is_compact(&p) {
                            let req = self.next;
                            self.next += 1;
                            let msg = json!({ "id": req, "method": "thread/compact/start", "params": { "threadId": self.thread_id } });
                            if self.child.send(&msg).await.is_err() {
                                let _ = events.send(self.error(ErrorCode::Crashed));
                                let _ = done.send(());
                                return;
                            }
                            self.subagents.clear();
                            let mode = *self.mode.lock().unwrap();
                            self.turn = Some(Turn { mode, model: None, events, done, flag, req, id: None, want_interrupt: false, deadline: None, compact: true, blocks: Default::default() });
                        } else {
                            let req = self.next;
                            self.next += 1;
                            // The mode as set now goes with every turn (Settings may have changed it).
                            let mut params = turn_params(&self.thread_id, &p);
                            let mode = *self.mode.lock().unwrap();
                            if let (Some(o), Value::Object(m)) = (params.as_object_mut(), super::launch::codex_turn_params(mode)) {
                                o.extend(m);
                            }
                            let msg = json!({ "id": req, "method": "turn/start", "params": params });
                            let model = p.model.clone();
                            if self.child.send(&msg).await.is_err() {
                                let _ = events.send(self.error(ErrorCode::Crashed));
                                let _ = done.send(());
                                return;
                            }
                            self.subagents.clear();
                            self.turn = Some(Turn { mode, model, events, done, flag, req, id: None, want_interrupt: false, deadline: None, compact: false, blocks: Default::default() });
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
                    // A `/compact` is never part of an answer: the dock sends it after this one.
                    Some(Cmd::Steer(p, reply)) if is_compact(&p) => {
                        let _ = reply.send(Err(super::manager::SteerError::NoTurn));
                    }
                    Some(Cmd::Steer(p, reply)) => {
                        // Only into a turn the server named and that is not being stopped.
                        let tid = self.turn.as_ref().filter(|t| t.deadline.is_none() && !t.flag.load(SeqCst)).and_then(|t| t.id.clone());
                        match tid {
                            None => {
                                let _ = reply.send(Err(super::manager::SteerError::NoTurn));
                            }
                            Some(tid) => {
                                let id = self.next;
                                self.next += 1;
                                let mut params = turn_params(&self.thread_id, &p);
                                params["expectedTurnId"] = json!(tid);
                                // A steer takes the input only (model and effort belong to the turn).
                                if let Some(o) = params.as_object_mut() {
                                    o.remove("model");
                                    o.remove("effort");
                                }
                                if self.child.send(&json!({ "id": id, "method": "turn/steer", "params": params })).await.is_ok() {
                                    self.steers.insert(id, reply);
                                } else {
                                    let _ = reply.send(Err(super::manager::SteerError::Failed));
                                }
                            }
                        }
                    }
                    Some(Cmd::RateLimits(reply)) => {
                        let id = self.next;
                        self.next += 1;
                        let msg = json!({ "id": id, "method": "account/rateLimits/read", "params": { "excludeResetCreditDetails": true } });
                        if self.child.send(&msg).await.is_ok() {
                            self.reads.insert(id, reply);
                        }
                    }
                    Some(Cmd::Shutdown) | None => {
                        let ev = self.end("cancelled");
                        self.finish(ev);
                        return;
                    }
                },
                v = rx.recv() => match v {
                    Some(v) => self.handle(v).await,
                    // The app-server exited.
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

impl CodexBackend {
    /// Start `codex app-server`, initialize and open a thread in `cwd`. A send on `cancel` or the
    /// start timeout aborts the start and waits until the process is gone.
    pub async fn spawn(spec: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>) -> Result<CodexBackend, StartError> {
        Self::spawn_with(spec, conv_id, cwd, opts, cancel, None, super::telemetry::discard()).await
    }

    /// Like `spawn`, but continues thread `resume` (`thread/resume`); a thread the server does not
    /// know is `ResumeFailed`.
    pub async fn spawn_with(spec: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>, resume: Option<String>, telemetry: super::telemetry::TelemetryTx) -> Result<CodexBackend, StartError> {
        let (program, args) = resolve(&spec)?;
        let (child, mut rx) = Child::spawn(&program, &args, &spec.envs, &cwd).await.map_err(|_| START_FAILED)?;
        let child = Arc::new(child);
        let outcome = {
            let hs = async {
                let info = json!({ "clientInfo": { "name": "edgemate", "version": env!("CARGO_PKG_VERSION") }, "capabilities": null });
                request(&child, &mut rx, 1, "initialize", info).await?;
                child.send(&json!({ "method": "initialized" })).await.map_err(|_| START_FAILED)?;
                let mut params = json!({ "cwd": cwd.display().to_string() });
                if let (Some(p), Value::Object(m)) = (params.as_object_mut(), super::launch::codex_permission_params(spec.permission)) {
                    p.extend(m);
                }
                let mut notes = vec![];
                let r = match &resume {
                    Some(id) => {
                        params["threadId"] = json!(id);
                        request_or(&child, &mut rx, 2, "thread/resume", params, StartError::ResumeFailed, &mut notes).await?
                    }
                    None => request_or(&child, &mut rx, 2, "thread/start", params, START_FAILED, &mut notes).await?,
                };
                let id = r.pointer("/thread/id").and_then(Value::as_str).map(String::from).ok_or(START_FAILED)?;
                let model = r.pointer("/thread/model").and_then(Value::as_str).map(String::from);
                // Usage that came before the answer (a resumed thread reports where it stands).
                for n in notes {
                    let p = n.get("params").unwrap_or(&Value::Null);
                    if n.get("method").and_then(Value::as_str) == Some("account/rateLimits/updated") {
                        let _ = telemetry.send(Telemetry::RateLimit(RateSource::CodexPush(p.clone())));
                    }
                    if n.get("method").and_then(Value::as_str) == Some("thread/tokenUsage/updated") && p.get("threadId").and_then(Value::as_str) == Some(id.as_str()) {
                        if let Some(s) = usage_sample(p, model.as_deref()) {
                            let _ = telemetry.send(Telemetry::Context(s));
                        }
                    }
                }
                Ok((id, model))
            };
            tokio::select! {
                r = hs => r,
                _ = tokio::time::sleep(opts.start_timeout) => Err(StartError::TimedOut),
                _ = cancel => Err(StartError::Cancelled),
            }
        };
        let (thread_id, current_model) = match outcome {
            Ok(t) => t,
            Err(e) => {
                child.kill_and_wait().await;
                return Err(e);
            }
        };
        let (tx, cmds) = mpsc::unbounded_channel();
        let dead = Arc::new(AtomicBool::new(false));
        let mode: super::approval::ModeCell = Arc::new(Mutex::new(spec.permission));
        let conn = Conn { mode: mode.clone(), telemetry, current_model, child: child.clone(), conv_id: conv_id.clone(), thread_id: thread_id.clone(), next: 10, turn: None, done_ids: Default::default(), reads: Default::default(), steers: Default::default(), subagents: Default::default(), has_turns: resume.is_some() };
        let task = tokio::spawn({
            let (dead, child) = (dead.clone(), child.clone());
            async move {
                conn.run(rx, cmds, opts.cancel_grace).await;
                dead.store(true, SeqCst);
                child.kill_and_wait().await;
            }
        });
        Ok(CodexBackend { mode, conv_id, thread_id, tx, task: Mutex::new(Some(task)), child, dead })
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

    async fn read_rate_limits(&self) -> Option<Value> {
        let (tx, rx) = oneshot::channel();
        self.tx.send(Cmd::RateLimits(tx)).ok()?;
        tokio::time::timeout(Duration::from_secs(10), rx).await.ok()?.ok().flatten()
    }

    async fn steer(&self, p: Prompt) -> Result<(), super::manager::SteerError> {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(Cmd::Steer(p, tx)).is_err() {
            return Err(super::manager::SteerError::Failed);
        }
        rx.await.unwrap_or(Err(super::manager::SteerError::Failed))
    }

    fn is_alive(&self) -> bool {
        !self.dead.load(SeqCst) && self.task.lock().unwrap().as_ref().is_some_and(|t| !t.is_finished())
    }

    fn native_id(&self) -> Option<String> {
        Some(self.thread_id.clone())
    }

    fn set_permission(&self, mode: crate::config::PermissionMode) {
        *self.mode.lock().unwrap() = mode;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_call_that_starts_also_ends() {
        // Each item type `tool_of` shows must give `tool_done` a result, or the dock keeps it "running".
        for t in ["commandExecution", "fileChange", "mcpToolCall", "dynamicToolCall", "webSearch", "imageGeneration", "collabAgentToolCall"] {
            let item = json!({"type": t, "id": "x", "status": "completed", "command": "ls", "tool": "t", "changes": []});
            assert!(tool_of(&item).is_some(), "{t} starts");
            assert!(tool_done(&item).is_some(), "{t} must end");
        }
        let failed = json!({"type": "mcpToolCall", "id": "x", "status": "failed", "tool": "t"});
        assert_eq!(tool_done(&failed).map(|d| d.2), Some(false));
        let done = json!({"type": "webSearch", "id": "x", "status": "completed"});
        assert_eq!(tool_done(&done).map(|d| d.2), Some(true));
    }
}

