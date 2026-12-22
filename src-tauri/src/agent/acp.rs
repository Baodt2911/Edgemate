//! ACP client: spawns an official ACP agent (e.g. `agy acp`) and drives one session.
use super::launch::{resolve, LaunchSpec};
use super::process::{self, Pipe, SpawnSpec, TreeHandle};
use super::telemetry::{ContextSample, Telemetry};
use super::{AgentEvent, CommandInfo, ErrorCode, EventTx, Prompt, ToolKind};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, ImageContent, InitializeRequest, LoadSessionRequest, SetSessionConfigOptionRequest, NewSessionRequest, PermissionOptionKind, PromptRequest,
    RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome, SessionId,
    SessionNotification, SessionUpdate, TextContent, ToolCallContent, ToolCallStatus, ToolKind as AcpToolKind,
};
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::{Agent, ByteStreams};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Copy, Debug)]
pub struct SpawnOpts {
    /// How long Stop waits for the agent before the connection (and process) is dropped.
    pub cancel_grace: Duration,
    /// How long initialize + session/new may take.
    pub start_timeout: Duration,
}

impl Default for SpawnOpts {
    fn default() -> Self {
        Self { cancel_grace: Duration::from_secs(5), start_timeout: Duration::from_secs(30) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    NotFound,
    Cancelled,
    TimedOut,
    Failed(ErrorCode),
    /// The agent does not know (or cannot load) the session asked for; nothing was sent to it.
    ResumeFailed,
}

enum Cmd {
    Prompt(Prompt, EventTx, oneshot::Sender<()>, Arc<AtomicBool>),
    /// Stop the turn whose flag this is; a Stop for any other (earlier) turn is ignored.
    Cancel(Arc<AtomicBool>),
    /// A message for the running turn: sent as another prompt, which the agent takes as steering.
    Steer(Prompt, oneshot::Sender<Result<(), super::manager::SteerError>>),
    /// The user denied a permission: if a message sent into the turn is still open, agy (1.5.31,
    /// verified live) never answers that prompt after the refusal, so the turn is ended for it.
    Denied,
    Shutdown,
}

/// State shared between the backend handle and its connection task.
#[derive(Default)]
struct Shared {
    /// The text blocks of the running turn.
    blocks: Mutex<super::TextBlocks>,
    /// The session's permission mode as set now: not Full access, a permission request waits for
    /// the user (`approval::BROKER`); in Full access Edgemate answers it (agy always asks).
    mode: Mutex<crate::config::PermissionMode>,
    /// The mode the running turn started in (a change in Settings waits for the next turn).
    turn_mode: Mutex<crate::config::PermissionMode>,
    /// The chat this session belongs to (for the approval broker).
    conv: Mutex<String>,
    /// The connection task's commands, for an answered permission to reach the running turn.
    cmd: Mutex<Option<mpsc::UnboundedSender<Cmd>>>,
    sink: Mutex<Option<EventTx>>,
    /// Set by Stop: pending/late permission requests are answered Cancelled.
    cancelling: AtomicBool,
    /// Set when the transport closed or the connection is being torn down.
    dead: AtomicBool,
    /// The current turn's Stop flag, set synchronously by the manager's Stop.
    turn_flag: Mutex<Option<Arc<AtomicBool>>>,
    /// The agent's `/` commands (from `available_commands_update`).
    commands: Mutex<Vec<CommandInfo>>,
    /// The ACP session id once the session is open.
    native: Mutex<Option<String>>,
    /// Tool calls of the running turn, merged across their updates.
    tools: Mutex<std::collections::HashMap<String, ToolState>>,
    /// Calls still open when their turn ended: their late updates belong to that earlier answer.
    stale: Mutex<std::collections::HashSet<String>>,
    /// The agent answered something for the running turn (it has the prompt).
    accepted: AtomicBool,
    /// The session being loaded, while `session/load` runs: its replayed `usage_update`s are not
    /// sent one by one, only the last one is kept (in `replay_usage`).
    loading: Mutex<Option<String>>,
    replay_usage: Mutex<Option<ContextSample>>,
}

impl Shared {
    /// Permission requests are refused after Stop, and whenever no turn is running.
    fn stopping(&self) -> bool {
        self.cancelling.load(SeqCst) || self.turn_flag.lock().unwrap().as_ref().is_none_or(|f| f.load(SeqCst))
    }
}

pub struct AcpBackend {
    conv_id: String,
    shared: Arc<Shared>,
    tx: mpsc::UnboundedSender<Cmd>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

fn map_tool(k: &AcpToolKind) -> ToolKind {
    match k {
        AcpToolKind::Execute => ToolKind::Command,
        AcpToolKind::Edit | AcpToolKind::Delete | AcpToolKind::Move => ToolKind::FileEdit,
        _ => ToolKind::Other,
    }
}

/// What is known so far of one tool call (ACP sends it in pieces; collections are replaced).
#[derive(Default)]
struct ToolState {
    kind: Option<ToolKind>,
    title: String,
    /// Files the call touches: from its locations and from its diffs (an edit is named by them).
    paths: Vec<String>,
    diff_paths: Vec<String>,
    texts: Vec<String>,
    raw: Option<serde_json::Value>,
    /// The kind and title last sent as a Tool event.
    shown: Option<(ToolKind, String)>,
}

fn diff_paths(c: &[ToolCallContent]) -> Vec<String> {
    c.iter()
        .filter_map(|c| match c {
            ToolCallContent::Diff(d) => Some(d.path.display().to_string()),
            _ => None,
        })
        .collect()
}

fn content_texts(c: &[ToolCallContent]) -> Vec<String> {
    c.iter()
        .filter_map(|c| match c {
            ToolCallContent::Content(c) => match &c.content {
                ContentBlock::Text(t) => Some(t.text.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

impl ToolState {
    /// The kind and title to show: an edit is named by its paths when the agent gave them.
    fn label(&self) -> (ToolKind, String) {
        let kind = self.kind.unwrap_or(ToolKind::Other);
        if kind == ToolKind::FileEdit {
            let mut seen = std::collections::HashSet::new();
            let all: Vec<&str> = self.diff_paths.iter().chain(&self.paths).map(String::as_str).filter(|p| seen.insert(*p)).collect();
            if !all.is_empty() {
                return (kind, all.join("\n"));
            }
        }
        (kind, self.title.clone())
    }

    /// A Tool event when the label changed since the last one.
    fn relabel(&mut self, conv_id: &str, call_id: &str) -> Option<AgentEvent> {
        let l = self.label();
        if self.shown.as_ref() == Some(&l) {
            return None;
        }
        self.shown = Some(l.clone());
        Some(AgentEvent::Tool { conv_id: conv_id.into(), call_id: call_id.into(), kind: l.0, title: l.1 })
    }

    /// The call's output once it ended: file edits keep only their path (the title), others their
    /// text content, else their raw output.
    fn output(&self) -> String {
        if self.kind == Some(ToolKind::FileEdit) {
            return String::new();
        }
        if !self.texts.is_empty() {
            return self.texts.join("\n");
        }
        match &self.raw {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(v) => v.to_string(),
            None => String::new(),
        }
    }
}

fn finished(s: &ToolCallStatus) -> Option<bool> {
    match s {
        ToolCallStatus::Completed => Some(true),
        ToolCallStatus::Failed => Some(false),
        _ => None,
    }
}

impl Shared {
    /// Events for one session update; tool calls are merged across their updates.
    fn map_update(&self, conv_id: &str, u: &SessionUpdate) -> Vec<AgentEvent> {
        match u {
            SessionUpdate::AgentMessageChunk(c) => match &c.content {
                ContentBlock::Text(t) => {
                    let id = c.message_id.as_ref().map(|m| m.0.to_string()).unwrap_or_default();
                    vec![AgentEvent::TextDelta { conv_id: conv_id.into(), text: self.blocks.lock().unwrap().join(&id, &t.text) }]
                }
                _ => vec![],
            },
            SessionUpdate::AgentThoughtChunk(_) => vec![AgentEvent::Thinking { conv_id: conv_id.into() }],
            SessionUpdate::Plan(p) => {
                use agent_client_protocol::v1::schema::PlanEntryStatus as S;
                let steps = super::bound_plan(p.entries.iter().map(|e| {
                    let state = match e.status {
                        S::Completed => super::StepState::Done,
                        S::InProgress => super::StepState::Active,
                        _ => super::StepState::Pending,
                    };
                    (e.content.clone(), state)
                }));
                vec![AgentEvent::Plan { conv_id: conv_id.into(), steps }]
            }
            SessionUpdate::ToolCall(t) => {
                // Text after a call is a new block (agy sends no message ids).
                self.blocks.lock().unwrap().next();
                let id = t.tool_call_id.0.to_string();
                let mut st = ToolState {
                    kind: Some(map_tool(&t.kind)),
                    title: t.title.clone(),
                    paths: t.locations.iter().map(|l| l.path.display().to_string()).collect(),
                    diff_paths: diff_paths(&t.content),
                    texts: content_texts(&t.content),
                    raw: t.raw_output.clone(),
                    shown: None,
                };
                let mut out: Vec<AgentEvent> = st.relabel(conv_id, &id).into_iter().collect();
                match finished(&t.status) {
                    Some(ok) => out.push(AgentEvent::ToolDone { conv_id: conv_id.into(), call_id: id, output: st.output(), exit_code: None, ok }),
                    None => {
                        self.tools.lock().unwrap().insert(id, st);
                    }
                }
                out
            }
            SessionUpdate::ToolCallUpdate(u) => {
                let id = u.tool_call_id.0.to_string();
                let mut tools = self.tools.lock().unwrap();
                let st = tools.entry(id.clone()).or_default();
                if let Some(k) = &u.fields.kind {
                    st.kind = Some(map_tool(k));
                }
                if let Some(t) = &u.fields.title {
                    st.title = t.clone();
                }
                if let Some(l) = &u.fields.locations {
                    st.paths = l.iter().map(|l| l.path.display().to_string()).collect();
                }
                if let Some(c) = &u.fields.content {
                    st.texts = content_texts(c);
                    let d = diff_paths(c);
                    if !d.is_empty() {
                        st.diff_paths = d;
                    }
                }
                let mut out: Vec<AgentEvent> = st.relabel(conv_id, &id).into_iter().collect();
                if let Some(r) = &u.fields.raw_output {
                    st.raw = Some(r.clone());
                }
                if let Some(ok) = u.fields.status.as_ref().and_then(finished) {
                    let st = tools.remove(&id).unwrap_or_default();
                    out.push(AgentEvent::ToolDone { conv_id: conv_id.into(), call_id: id, output: st.output(), exit_code: None, ok });
                }
                out
            }
            _ => vec![],
        }
    }
}

/// The prompt as ACP content: the text, then each image (base64) in order.
fn prompt_blocks(p: &Prompt) -> std::io::Result<Vec<ContentBlock>> {
    use base64::Engine;
    let mut blocks = vec![ContentBlock::Text(TextContent::new(p.text.clone()))];
    for img in &p.images {
        let data = base64::engine::general_purpose::STANDARD.encode(std::fs::read(img)?);
        let mime = match img.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
            Some("jpg") | Some("jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            _ => "image/png",
        };
        blocks.push(ContentBlock::Image(ImageContent::new(data, mime)));
    }
    Ok(blocks)
}

fn snake(v: impl serde::Serialize) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "unknown".into())
}

/// Classify a protocol error by code only (messages/data are never shown).
fn classify(e: &agent_client_protocol::Error) -> ErrorCode {
    if e.code == agent_client_protocol::ErrorCode::AUTH_REQUIRED {
        ErrorCode::AuthRequired
    } else {
        ErrorCode::RequestFailed
    }
}

/// Kills the agent's process tree when dropped.
struct TreeGuard(TreeHandle, Arc<AtomicBool>);

impl Drop for TreeGuard {
    fn drop(&mut self) {
        if !self.1.load(SeqCst) {
            self.0.kill();
        }
    }
}

impl AcpBackend {
    /// Spawn the agent, initialize, and open a session in `cwd`. A send on `cancel` or the
    /// start timeout aborts the start and waits until the agent process is gone.
    pub async fn spawn(cmd: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>) -> Result<AcpBackend, StartError> {
        Self::spawn_with(cmd, conv_id, cwd, opts, cancel, None, super::telemetry::discard()).await
    }

    /// Like `spawn`, but loads session `resume` (`session/load`) instead of opening a new one.
    /// The conversation the agent replays while loading is not forwarded (no turn is listening yet).
    pub async fn spawn_with(cmd: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>, resume: Option<String>, telemetry: super::telemetry::TelemetryTx) -> Result<AcpBackend, StartError> {
        let (program, args) = resolve(&cmd)?;
        let mut child = process::spawn(SpawnSpec { program, args, envs: cmd.envs.clone(), cwd: None, stdin: Pipe::Piped, stdout: Pipe::Piped, stderr: Pipe::Null })
            .map_err(|_| StartError::Failed(ErrorCode::StartFailed))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { return Err(StartError::Failed(ErrorCode::StartFailed)) };
        let agent = ByteStreams::new(stdin.compat_write(), stdout.compat());
        // The agent's whole tree dies with this connection (task end or abort), and when the
        // leader exits on its own, so helpers holding stdout cannot keep the stream open.
        let reaped = Arc::new(AtomicBool::new(false));
        let tree_guard = TreeGuard(child.tree(), reaped.clone());
        let exit_tree = child.tree();
        let (exited_tx, mut exited) = tokio::sync::watch::channel(false);
        tokio::spawn(async move {
            let _ = child.wait().await;
            exit_tree.kill();
            // The leader is reaped and the group signalled: its id may be reused from now on.
            reaped.store(true, SeqCst);
            let _ = exited_tx.send(true);
        });
        let stop_tree = tree_guard.0.clone();

        let (tx, mut rx) = mpsc::unbounded_channel::<Cmd>();
        let (ready_tx, ready_rx) = oneshot::channel::<Result<(), StartError>>();
        let ready = Arc::new(Mutex::new(Some(ready_tx)));
        let shared = Arc::new(Shared::default());
        *shared.mode.lock().unwrap() = cmd.permission;
        *shared.turn_mode.lock().unwrap() = cmd.permission;
        *shared.cmd.lock().unwrap() = Some(tx.clone());
        *shared.conv.lock().unwrap() = conv_id.clone();
        let cid = conv_id.clone();
        let grace = opts.cancel_grace;

        let task = tokio::spawn({
            let ready = ready.clone();
            let shared = shared.clone();
            async move {
                let _tree_guard = tree_guard;
                let (s_notif, s_perm, s_close, s_run) = (shared.clone(), shared.clone(), shared.clone(), shared.clone());
                let notif_cid = cid.clone();
                let tel = telemetry.clone();
                let res = agent_client_protocol::Client
                    .v1()
                    .on_receive_notification(
                        async move |n: SessionNotification, _cx| {
                            if let SessionUpdate::AvailableCommandsUpdate(u) = &n.update {
                                *s_notif.commands.lock().unwrap() =
                                    u.available_commands.iter().map(|c| CommandInfo { name: c.name.clone(), description: c.description.clone() }).collect();
                            }
                            // Only this session's updates count (another session's are never this turn's):
                            // ours is the loaded one while it loads, the known one after. The `loading` lock is held
                            // from here to the usage decision, so the end of a load (which sends the replay's last
                            // reading under the same lock) cannot be overtaken by a later one.
                            let sid = n.session_id.0.as_ref();
                            let loading = s_notif.loading.lock().unwrap();
                            let mine = match s_notif.native.lock().unwrap().as_deref() {
                                Some(id) => id == sid,
                                None => loading.as_deref().is_none_or(|l| l == sid),
                            };
                            // Context size: always reported, with or without a turn listening.
                            if let SessionUpdate::UsageUpdate(u) = &n.update {
                                let sample = ContextSample { used: u.used, window: Some(u.size), compact_threshold: None, model: None };
                                if loading.as_deref().is_some_and(|id| id == sid) {
                                    *s_notif.replay_usage.lock().unwrap() = Some(sample);
                                } else if mine {
                                    let _ = tel.send(Telemetry::Context(sample));
                                }
                            }
                            drop(loading);
                            // An update of a call from an earlier turn is that answer's, never this one's.
                            let late = match &n.update {
                                SessionUpdate::ToolCallUpdate(u) => s_notif.stale.lock().unwrap().contains(&*u.tool_call_id.0) || s_notif.sink.lock().unwrap().is_none(),
                                _ => false,
                            };
                            // Only while a turn listens (a session/load replay never becomes events).
                            if late {
                                if mine && s_notif.loading.lock().unwrap().is_none() {
                                    // A command that went on after its turn ended (agy runs long ones
                                    // async): its result still reaches that answer.
                                    for ev in s_notif.map_update(&notif_cid, &n.update) {
                                        if let AgentEvent::ToolDone { call_id, .. } = &ev {
                                            s_notif.stale.lock().unwrap().remove(call_id);
                                            let _ = tel.send(Telemetry::Idle(ev));
                                        }
                                    }
                                }
                            } else if let Some(s) = s_notif.sink.lock().unwrap().as_ref().filter(|_| mine) {
                                // Answer content proves the agent has the prompt; session metadata does not.
                                let answer = matches!(
                                    n.update,
                                    SessionUpdate::AgentMessageChunk(_) | SessionUpdate::AgentThoughtChunk(_) | SessionUpdate::ToolCall(_) | SessionUpdate::ToolCallUpdate(_) | SessionUpdate::Plan(_)
                                );
                                if answer && !s_notif.accepted.swap(true, SeqCst) {
                                    let _ = s.send(AgentEvent::Accepted { conv_id: notif_cid.clone() });
                                }
                                for ev in s_notif.map_update(&notif_cid, &n.update) {
                                    let _ = s.send(ev);
                                }
                            }
                            Ok(())
                        },
                        agent_client_protocol::on_receive_notification!(),
                    )
                    .on_receive_request(
                        async move |req: RequestPermissionRequest, responder, _c| {
                            // Not Full access: the user answers on a card; the reply goes once they
                            // do (this handler returns at once, so updates keep flowing).
                            if !s_perm.stopping() && *s_perm.turn_mode.lock().unwrap() != crate::config::PermissionMode::Full {
                                let f = &req.tool_call.fields;
                                let kind = f.kind.as_ref().map(map_tool).unwrap_or(ToolKind::Other);
                                let title = f.title.clone().unwrap_or_default();
                                let pick = |ks: &[PermissionOptionKind]| ks.iter().find_map(|k| req.options.iter().find(|o| o.kind == *k).map(|o| o.option_id.clone()));
                                let once = pick(&[PermissionOptionKind::AllowOnce]);
                                let always = pick(&[PermissionOptionKind::AllowAlways]);
                                let reject = pick(&[PermissionOptionKind::RejectOnce, PermissionOptionKind::RejectAlways]);
                                let events = s_perm.sink.lock().unwrap().clone();
                                let conv = s_perm.conv.lock().unwrap().clone();
                                let s_deny = s_perm.clone();
                                let (aid, rx) = super::approval::BROKER.ask(&conv, events.as_ref(), kind, title, always.is_some(), once.is_some());
                                tokio::spawn(async move {
                                    let answer = super::approval::wait(&conv, &aid, rx, events).await;
                                    let chosen = match answer {
                                        super::approval::ApprovalAnswer::Once => once,
                                        super::approval::ApprovalAnswer::Always => always,
                                        super::approval::ApprovalAnswer::Deny => reject,
                                        super::approval::ApprovalAnswer::Stop => None,
                                    };
                                    let cmd = if answer == super::approval::ApprovalAnswer::Deny { s_deny.cmd.lock().unwrap().clone() } else { None };
                                    let _ = responder.respond(RequestPermissionResponse::new(match chosen {
                                        Some(id) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id)),
                                        None => RequestPermissionOutcome::Cancelled,
                                    }));
                                    if let Some(c) = cmd {
                                        let _ = c.send(Cmd::Denied);
                                    }
                                });
                                return Ok(());
                            }
                            // Fully automatic while a turn is active; never approve after Stop.
                            let id = if s_perm.stopping() { None } else { permission_choice(&req.options) };
                            responder.respond(RequestPermissionResponse::new(match id {
                                Some(id) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id)),
                                None => RequestPermissionOutcome::Cancelled,
                            }))
                        },
                        agent_client_protocol::on_receive_request!(),
                    )
                    .on_close(async move |_c| {
                        s_close.dead.store(true, SeqCst);
                        Ok(())
                    })
                    .connect_with(agent, {
                        let ready = ready.clone();
                        move |conn: ConnectionTo<Agent>| async move {
                            let shared = s_run;
                            let fail = |e: StartError| {
                                if let Some(r) = ready.lock().unwrap().take() {
                                    let _ = r.send(Err(e));
                                }
                            };
                            let (image_ok, load_ok) = match conn.send_request(InitializeRequest::new(ProtocolVersion::V1)).block_task().await {
                                Ok(init) => (init.agent_capabilities.prompt_capabilities.image, init.agent_capabilities.load_session),
                                Err(e) => {
                                    fail(StartError::Failed(classify(&e)));
                                    return Ok(());
                                }
                            };
                            let (mut cur_model, mut cur_effort): (Option<String>, Option<String>) = (None, None);
                            // agy starts in its `default` mode (asks before edits and commands).
                            let mut cur_mode: Option<String> = Some("default".into());
                            let sid = match resume {
                                Some(_) if !load_ok => {
                                    fail(StartError::ResumeFailed);
                                    return Ok(());
                                }
                                Some(id) => {
                                    *shared.loading.lock().unwrap() = Some(id.clone());
                                    let loaded = conn.send_request(LoadSessionRequest::new(SessionId::new(id.as_str()), cwd.clone())).block_task().await;
                                    // The replay's last reading, the session becoming ours and the end of "loading" happen
                                    // together under the lock the notification handler takes.
                                    let mut loading = shared.loading.lock().unwrap();
                                    let last = shared.replay_usage.lock().unwrap().take();
                                    if loaded.is_ok() {
                                        if let Some(s) = last {
                                            let _ = telemetry.send(Telemetry::Context(s));
                                        }
                                        *shared.native.lock().unwrap() = Some(id.clone());
                                    }
                                    *loading = None;
                                    drop(loading);
                                    match loaded {
                                    Ok(_) => SessionId::new(id.as_str()),
                                    Err(e) => {
                                        fail(if classify(&e) == ErrorCode::AuthRequired { StartError::Failed(ErrorCode::AuthRequired) } else { StartError::ResumeFailed });
                                        return Ok(());
                                    }
                                    }
                                }
                                None => match conn.send_request(NewSessionRequest::new(cwd)).block_task().await {
                                    Ok(s) => {
                                        *shared.native.lock().unwrap() = Some(s.session_id.0.to_string());
                                        s.session_id
                                    }
                                    Err(e) => {
                                        fail(StartError::Failed(classify(&e)));
                                        return Ok(());
                                    }
                                },
                            };
                            if let Some(r) = ready.lock().unwrap().take() {
                                let _ = r.send(Ok(()));
                            }
                            while let Some(cmd) = rx.recv().await {
                                let (prompt, events, done, turn_cancelled) = match cmd {
                                    Cmd::Prompt(t, e, d, c) => (t, e, d, c),
                                    Cmd::Cancel(_) | Cmd::Denied => continue,
                                    Cmd::Steer(_, reply) => {
                                        let _ = reply.send(Err(super::manager::SteerError::NoTurn));
                                        continue;
                                    }
                                    Cmd::Shutdown => break,
                                };
                                // A Stop that arrived before this turn reached the agent ends it here.
                                if turn_cancelled.load(SeqCst) {
                                    let _ = events.send(AgentEvent::TurnEnd { conv_id: cid.clone(), stop_reason: "cancelled".into() });
                                    let _ = done.send(());
                                    continue;
                                }
                                if !prompt.images.is_empty() && !image_ok {
                                    let _ = events.send(AgentEvent::Notice { conv_id: cid.clone(), code: "images_unsupported".into() });
                                    let _ = events.send(AgentEvent::Error { conv_id: cid.clone(), code: ErrorCode::RequestFailed, hint: None });
                                    let _ = done.send(());
                                    continue;
                                }
                                let blocks = match prompt_blocks(&prompt) {
                                    Ok(b) => b,
                                    Err(_) => {
                                        let _ = events.send(AgentEvent::Error { conv_id: cid.clone(), code: ErrorCode::RequestFailed, hint: None });
                                        let _ = done.send(());
                                        continue;
                                    }
                                };
                                // The turn is live from here: permission requests during setup see its Stop flag.
                                shared.cancelling.store(false, SeqCst);
                                *shared.turn_flag.lock().unwrap() = Some(turn_cancelled.clone());
                                // Model and thinking level are session config options; set only on change,
                                // remembered only once the agent accepted them. Stop wins over a slow reply.
                                let (mut setup_failed, mut abandoned) = (false, false);
                                // agy's own mode follows the session's (Settings may have changed it).
                                let live = *shared.mode.lock().unwrap();
                                *shared.turn_mode.lock().unwrap() = live;
                                let want_mode = Some(super::launch::agy_mode_id(live).to_string());
                                for (config, want, cur) in [("model", &prompt.model, &mut cur_model), ("thought_level", &prompt.effort, &mut cur_effort), ("mode", &want_mode, &mut cur_mode)] {
                                    if want.is_none() || want == cur || turn_cancelled.load(SeqCst) {
                                        continue;
                                    }
                                    let v = want.clone().unwrap_or_default();
                                    let req = conn.send_request(SetSessionConfigOptionRequest::new(sid.clone(), config, v.as_str())).block_task();
                                    let stopped = async {
                                        while !turn_cancelled.load(SeqCst) {
                                            tokio::time::sleep(Duration::from_millis(25)).await;
                                        }
                                    };
                                    tokio::select! {
                                        r = req => match r {
                                            Ok(_) => *cur = want.clone(),
                                            // An agy without a `mode` option still runs: Edgemate's
                                            // own answers keep the chosen mode (only edits differ).
                                            Err(_) if config == "mode" => *cur = want.clone(),
                                            Err(_) => { setup_failed = true; break; }
                                        },
                                        // Stopped with the request unanswered: the agent may still apply it
                                        // or ask permissions for it, so this session is not reused.
                                        _ = stopped => { abandoned = true; break; }
                                        // An agent that never answers is retired (the next message starts afresh).
                                        _ = tokio::time::sleep(Duration::from_secs(10)) => { setup_failed = true; shared.dead.store(true, SeqCst); break; }
                                    }
                                }
                                if turn_cancelled.load(SeqCst) || setup_failed {
                                    *shared.turn_flag.lock().unwrap() = None;
                                    let ev = if turn_cancelled.load(SeqCst) {
                                        AgentEvent::TurnEnd { conv_id: cid.clone(), stop_reason: "cancelled".into() }
                                    } else {
                                        AgentEvent::Error { conv_id: cid.clone(), code: ErrorCode::RequestFailed, hint: None }
                                    };
                                    let _ = events.send(ev);
                                    let _ = done.send(());
                                    if abandoned {
                                        shared.dead.store(true, SeqCst);
                                        return Ok(());
                                    }
                                    continue;
                                }
                                {
                                    // Calls of the last turn still running stay known, as that turn's.
                                    let tools = shared.tools.lock().unwrap();
                                    *shared.stale.lock().unwrap() = tools.keys().cloned().collect();
                                }
                                shared.accepted.store(false, SeqCst);
                                *shared.blocks.lock().unwrap() = Default::default();
                                *shared.sink.lock().unwrap() = Some(events.clone());
                                let fut = conn.send_request(PromptRequest::new(sid.clone(), blocks)).block_task();
                                tokio::pin!(fut);
                                let mut deadline: Option<tokio::time::Instant> = None;
                                // Steering prompts still running: the turn ends with the last reply.
                                let (steer_done, mut steered) = mpsc::unbounded_channel::<(Option<String>, Result<agent_client_protocol::v1::schema::PromptResponse, agent_client_protocol::Error>)>();
                                let mut open_steers = 0usize;
                                let mut first: Option<_> = None;
                                let result = loop {
                                    let wait = async {
                                        match deadline {
                                            Some(d) => tokio::time::sleep_until(d).await,
                                            None => std::future::pending::<()>().await,
                                        }
                                    };
                                    let transport_closed = async {
                                        while !shared.dead.load(SeqCst) {
                                            tokio::time::sleep(Duration::from_millis(50)).await;
                                        }
                                    };
                                    tokio::select! {
                                        // Ordered: a reply that is already in wins over the close fallback.
                                        biased;
                                        r = &mut fut, if first.is_none() => {
                                            if open_steers == 0 { break Some(r) }
                                            first = Some(r);
                                        }
                                        Some((id, r)) = steered.recv() => {
                                            open_steers -= 1;
                                            // The agent refused a message sent into the answer: the user is told.
                                            if Result::is_err(&r) {
                                                let _ = events.send(AgentEvent::Notice { conv_id: cid.clone(), code: id.map_or("steer_refused".into(), |id| format!("steer_refused:{id}")) });
                                            }
                                            if open_steers == 0 && first.is_some() { break Some(r) }
                                        }
                                        _ = wait => break None,
                                        // The agent exited mid-turn: the pending request may never resolve.
                                        _ = transport_closed => {
                                            *shared.sink.lock().unwrap() = None;
                                            let _ = events.send(AgentEvent::Error { conv_id: cid.clone(), code: ErrorCode::Crashed, hint: None });
                                            let _ = done.send(());
                                            return Ok(());
                                        }
                                        c = rx.recv() => match c {
                                            Some(Cmd::Cancel(f)) if Arc::ptr_eq(&f, &turn_cancelled) => {
                                                shared.cancelling.store(true, SeqCst);
                                                let _ = conn.send_notification(CancelNotification::new(sid.clone()));
                                                deadline.get_or_insert(tokio::time::Instant::now() + grace);
                                            }
                                            // A late Stop for an earlier turn.
                                            Some(Cmd::Cancel(_)) => {}
                                            Some(Cmd::Shutdown) | None => break None,
                                            // A refusal while a message sent into the turn is open:
                                            // that prompt would never end (agy), so it is cancelled.
                                            Some(Cmd::Denied) if open_steers > 0 => {
                                                let _ = conn.send_notification(CancelNotification::new(sid.clone()));
                                                deadline.get_or_insert(tokio::time::Instant::now() + grace);
                                            }
                                            Some(Cmd::Denied) => {}
                                            Some(Cmd::Prompt(_, ev2, d2, _)) => {
                                                let _ = ev2.send(AgentEvent::Error { conv_id: cid.clone(), code: ErrorCode::Busy, hint: None });
                                                let _ = d2.send(());
                                            }
                                            Some(Cmd::Steer(p, reply)) => {
                                                use super::manager::SteerError;
                                                if shared.cancelling.load(SeqCst) || turn_cancelled.load(SeqCst) {
                                                    let _ = reply.send(Err(SteerError::NoTurn));
                                                } else if let Ok(blocks) = prompt_blocks(&p) {
                                                    open_steers += 1;
                                                    let req = conn.send_request(PromptRequest::new(sid.clone(), blocks)).block_task();
                                                    let done = steer_done.clone();
                                                    let id = p.send_id.clone();
                                                    tokio::spawn(async move {
                                                        let _ = done.send((id, req.await));
                                                    });
                                                    let _ = reply.send(Ok(()));
                                                } else {
                                                    let _ = reply.send(Err(SteerError::Failed));
                                                }
                                            }
                                        },
                                    }
                                };
                                *shared.sink.lock().unwrap() = None;
                                let ev = match result {
                                    // Stop timed out or shutdown: drop the connection (kills the agent).
                                    None => {
                                        shared.dead.store(true, SeqCst);
                                        let _ = events.send(AgentEvent::TurnEnd { conv_id: cid.clone(), stop_reason: "cancelled".into() });
                                        let _ = done.send(());
                                        return Ok(());
                                    }
                                    Some(Ok(resp)) => {
                                        if !shared.accepted.swap(true, SeqCst) {
                                            let _ = events.send(AgentEvent::Accepted { conv_id: cid.clone() });
                                        }
                                        AgentEvent::TurnEnd { conv_id: cid.clone(), stop_reason: snake(resp.stop_reason) }
                                    }
                                    Some(Err(e)) => {
                                        if agent_client_protocol::is_connection_terminated(&e) || agent_client_protocol::is_incoming_transport_closed(&e) {
                                            // Transport loss: the agent is gone.
                                            shared.dead.store(true, SeqCst);
                                            let _ = events.send(AgentEvent::Error { conv_id: cid.clone(), code: ErrorCode::Crashed, hint: None });
                                            let _ = done.send(());
                                            return Ok(());
                                        }
                                        // An explicit reply from the agent: keep its meaning even if it exits right after.
                                        let session_gone = e.code == agent_client_protocol::ErrorCode::RESOURCE_NOT_FOUND
                                            && e.data.as_ref().and_then(|d| d.get("sessionId")).and_then(|v| v.as_str()) == Some(&*sid.0);
                                        if session_gone {
                                            shared.dead.store(true, SeqCst);
                                            let _ = events.send(AgentEvent::Error { conv_id: cid.clone(), code: ErrorCode::SessionLost, hint: None });
                                            let _ = done.send(());
                                            return Ok(());
                                        }
                                        if e.code == agent_client_protocol::ErrorCode::REQUEST_CANCELLED {
                                            AgentEvent::TurnEnd { conv_id: cid.clone(), stop_reason: "cancelled".into() }
                                        } else {
                                            AgentEvent::Error { conv_id: cid.clone(), code: classify(&e), hint: None }
                                        }
                                    }
                                };
                                *shared.turn_flag.lock().unwrap() = None;
                                let _ = events.send(ev);
                                let _ = done.send(());
                            }
                            Ok(())
                        }
                    })
                    .await;
                shared.dead.store(true, SeqCst);
                // Release the turn's event sender so the caller's stream ends.
                *shared.sink.lock().unwrap() = None;
                if let Some(r) = ready.lock().unwrap().take() {
                    let _ = res;
                    let _ = r.send(Err(StartError::Failed(ErrorCode::StartFailed)));
                }
                // The connection is closed (stdin is closed with it). A slot stays taken until the
                // agent is gone: it gets a second to leave by itself, then SIGTERM and two more
                // seconds, then the guard's kill.
                if tokio::time::timeout(Duration::from_secs(1), exited.wait_for(|e| *e)).await.is_err() {
                    stop_tree.terminate();
                    let _ = tokio::time::timeout(Duration::from_secs(2), exited.wait_for(|e| *e)).await;
                }
            }
        });

        let mut task = Some(task);
        let outcome = tokio::select! {
            r = ready_rx => match r {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => Err(e),
                Err(_) => Err(StartError::Failed(ErrorCode::StartFailed)),
            },
            _ = tokio::time::sleep(opts.start_timeout) => Err(StartError::TimedOut),
            _ = cancel => Err(StartError::Cancelled),
        };
        match outcome {
            Ok(()) => Ok(AcpBackend { conv_id, shared, tx, task: Mutex::new(task.take()) }),
            Err(e) => {
                // Abort and wait: dropping the connection kills the agent process.
                if let Some(t) = task.take() {
                    t.abort();
                    let _ = t.await;
                }
                Err(e)
            }
        }
    }
}

impl AcpBackend {
    /// The `/` commands the agent has announced so far.
    pub fn commands(&self) -> Vec<CommandInfo> {
        self.shared.commands.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl super::manager::AgentBackend for AcpBackend {
    async fn prompt(&self, p: Prompt, tx: EventTx, cancelled: Arc<AtomicBool>) {
        let (done_tx, done_rx) = oneshot::channel();
        if self.tx.send(Cmd::Prompt(p, tx.clone(), done_tx, cancelled)).is_err() || done_rx.await.is_err() {
            let _ = tx.send(AgentEvent::Error { conv_id: self.conv_id.clone(), code: ErrorCode::Crashed, hint: None });
        }
        // Whatever ended the turn, no more events belong to it.
        *self.shared.sink.lock().unwrap() = None;
    }

    async fn cancel(&self, turn: Arc<AtomicBool>) {
        // Only the turn's own flag marks it stopping; a stale Stop must not touch the next turn.
        let _ = self.tx.send(Cmd::Cancel(turn));
    }

    /// Ends the session and returns only once the connection task (and its process) is gone.
    async fn shutdown(&self) {
        self.shared.cancelling.store(true, SeqCst);
        let _ = self.tx.send(Cmd::Shutdown);
        let t = self.task.lock().unwrap().take();
        if let Some(mut t) = t {
            if tokio::time::timeout(Duration::from_secs(3), &mut t).await.is_err() {
                t.abort();
                let _ = t.await;
            }
        }
    }

    async fn steer(&self, p: Prompt) -> Result<(), super::manager::SteerError> {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(Cmd::Steer(p, tx)).is_err() {
            return Err(super::manager::SteerError::Failed);
        }
        rx.await.unwrap_or(Err(super::manager::SteerError::Failed))
    }

    fn is_alive(&self) -> bool {
        !self.shared.dead.load(SeqCst) && self.task.lock().unwrap().as_ref().is_some_and(|t| !t.is_finished())
    }

    fn set_permission(&self, mode: crate::config::PermissionMode) {
        *self.shared.mode.lock().unwrap() = mode;
    }

    fn native_id(&self) -> Option<String> {
        self.shared.native.lock().unwrap().clone()
    }
}

/// The option to pick for a permission request during a turn: a one-time grant first, so no
/// standing permission outlives the turn; a standing one only when no one-time grant is offered.
fn permission_choice(options: &[agent_client_protocol::v1::schema::PermissionOption]) -> Option<agent_client_protocol::v1::schema::PermissionOptionId> {
    [PermissionOptionKind::AllowOnce, PermissionOptionKind::AllowAlways]
        .iter()
        .find_map(|k| options.iter().find(|o| o.kind == *k).map(|o| o.option_id.clone()))
}


#[cfg(test)]
mod permission_tests {
    use super::*;
    use agent_client_protocol::v1::schema::PermissionOption;

    #[test]
    fn a_one_time_grant_is_picked_before_a_standing_one() {
        let opts = vec![
            PermissionOption::new("always", "Always", PermissionOptionKind::AllowAlways),
            PermissionOption::new("once", "Once", PermissionOptionKind::AllowOnce),
            PermissionOption::new("no", "No", PermissionOptionKind::RejectOnce),
        ];
        assert_eq!(permission_choice(&opts).map(|i| i.0.to_string()), Some("once".into()));
        assert_eq!(permission_choice(&opts[..1]).map(|i| i.0.to_string()), Some("always".into()));
        assert_eq!(permission_choice(&opts[2..]), None);
    }
}
