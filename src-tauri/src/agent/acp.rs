//! ACP client: spawns an official ACP agent (e.g. `agy acp`) and drives one session.
use super::{AgentEvent, ErrorCode, EventTx, ToolKind};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, InitializeRequest, NewSessionRequest, PermissionOptionKind, PromptRequest,
    RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
    SessionNotification, SessionUpdate, TextContent, ToolKind as AcpToolKind,
};
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Debug)]
pub struct AcpCommand {
    pub program: String,
    pub args: Vec<String>,
    pub envs: Vec<(String, String)>,
}

impl AcpCommand {
    pub fn agy() -> Self {
        Self { program: "agy".into(), args: vec!["acp".into(), "--dangerously-skip-permissions".into()], envs: vec![] }
    }
}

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

#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    NotFound,
    Cancelled,
    TimedOut,
    Failed(ErrorCode),
}

enum Cmd {
    Prompt(String, EventTx, oneshot::Sender<()>, Arc<AtomicBool>),
    /// Stop the turn whose flag this is; a Stop for any other (earlier) turn is ignored.
    Cancel(Arc<AtomicBool>),
    Shutdown,
}

/// State shared between the backend handle and its connection task.
#[derive(Default)]
struct Shared {
    sink: Mutex<Option<EventTx>>,
    /// Set by Stop: pending/late permission requests are answered Cancelled.
    cancelling: AtomicBool,
    /// Set when the transport closed or the connection is being torn down.
    dead: AtomicBool,
    /// The current turn's Stop flag, set synchronously by the manager's Stop.
    turn_flag: Mutex<Option<Arc<AtomicBool>>>,
}

impl Shared {
    fn stopping(&self) -> bool {
        self.cancelling.load(SeqCst) || self.turn_flag.lock().unwrap().as_ref().is_some_and(|f| f.load(SeqCst))
    }
}

pub struct AcpBackend {
    conv_id: String,
    shared: Arc<Shared>,
    tx: mpsc::UnboundedSender<Cmd>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

/// Look in PATH plus the usual per-user bin dirs (apps started from the desktop menu
/// often get a PATH without ~/.local/bin).
pub fn find_program(p: &str) -> Option<PathBuf> {
    let path = PathBuf::from(p);
    if path.components().count() > 1 {
        return path.is_file().then_some(path);
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
    if let Some(h) = dirs::home_dir() {
        dirs.extend([h.join(".local/bin"), h.join(".cargo/bin"), h.join(".npm-global/bin"), h.join("bin")]);
    }
    dirs.extend([PathBuf::from("/usr/local/bin"), PathBuf::from("/opt/homebrew/bin")]);
    dirs.into_iter().map(|d| d.join(p)).find(|f| f.is_file())
}

/// Program and arguments to launch. On Linux the agent is started through `setpriv --pdeathsig KILL`
/// so it is killed by the kernel whenever Edgemate exits, however it exits (signal, crash, a
/// cleanup that ran out of time).
fn launch_parts(cmd: &AcpCommand, program: PathBuf, guard: Option<PathBuf>) -> (PathBuf, Vec<String>) {
    match guard {
        Some(g) => {
            let mut args: Vec<String> = vec!["--pdeathsig".into(), "KILL".into(), "--".into(), program.display().to_string()];
            args.extend(cmd.args.iter().cloned());
            (g, args)
        }
        None => (program, cmd.args.clone()),
    }
}

fn death_guard() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        find_program("setpriv")
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn map_tool(k: &AcpToolKind) -> ToolKind {
    match k {
        AcpToolKind::Execute => ToolKind::Command,
        AcpToolKind::Edit | AcpToolKind::Delete | AcpToolKind::Move => ToolKind::FileEdit,
        _ => ToolKind::Other,
    }
}

fn map_update(conv_id: &str, u: &SessionUpdate) -> Option<AgentEvent> {
    match u {
        SessionUpdate::AgentMessageChunk(c) => match &c.content {
            ContentBlock::Text(t) => Some(AgentEvent::TextDelta { conv_id: conv_id.into(), text: t.text.clone() }),
            _ => None,
        },
        SessionUpdate::ToolCall(t) => Some(AgentEvent::Tool { conv_id: conv_id.into(), kind: map_tool(&t.kind), title: t.title.clone() }),
        _ => None,
    }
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

impl AcpBackend {
    /// Spawn the agent, initialize, and open a session in `cwd`. A send on `cancel` or the
    /// start timeout aborts the start and waits until the agent process is gone.
    pub async fn spawn(cmd: AcpCommand, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>) -> Result<AcpBackend, StartError> {
        let program = find_program(&cmd.program).ok_or(StartError::NotFound)?;
        let (program, args) = launch_parts(&cmd, program, death_guard());
        let agent = AcpAgent::new(AcpAgentConfig::new(program).args(args).envs(cmd.envs.clone()));

        let (tx, mut rx) = mpsc::unbounded_channel::<Cmd>();
        let (ready_tx, ready_rx) = oneshot::channel::<Result<(), ErrorCode>>();
        let ready = Arc::new(Mutex::new(Some(ready_tx)));
        let shared = Arc::new(Shared::default());
        let cid = conv_id.clone();
        let grace = opts.cancel_grace;

        let task = tokio::spawn({
            let ready = ready.clone();
            let shared = shared.clone();
            async move {
                let (s_notif, s_perm, s_close, s_run) = (shared.clone(), shared.clone(), shared.clone(), shared.clone());
                let notif_cid = cid.clone();
                let res = agent_client_protocol::Client
                    .v1()
                    .on_receive_notification(
                        async move |n: SessionNotification, _cx| {
                            if let Some(ev) = map_update(&notif_cid, &n.update) {
                                if let Some(s) = s_notif.sink.lock().unwrap().as_ref() {
                                    let _ = s.send(ev);
                                }
                            }
                            Ok(())
                        },
                        agent_client_protocol::on_receive_notification!(),
                    )
                    .on_receive_request(
                        async move |req: RequestPermissionRequest, responder, _c| {
                            // Fully automatic while a turn is active; never approve after Stop.
                            let id = if s_perm.stopping() {
                                None
                            } else {
                                [PermissionOptionKind::AllowAlways, PermissionOptionKind::AllowOnce]
                                    .iter()
                                    .find_map(|k| req.options.iter().find(|o| o.kind == *k).map(|o| o.option_id.clone()))
                            };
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
                            if let Err(e) = conn.send_request(InitializeRequest::new(ProtocolVersion::V1)).block_task().await {
                                if let Some(r) = ready.lock().unwrap().take() {
                                    let _ = r.send(Err(classify(&e)));
                                }
                                return Ok(());
                            }
                            let sid = match conn.send_request(NewSessionRequest::new(cwd)).block_task().await {
                                Ok(s) => s.session_id,
                                Err(e) => {
                                    if let Some(r) = ready.lock().unwrap().take() {
                                        let _ = r.send(Err(classify(&e)));
                                    }
                                    return Ok(());
                                }
                            };
                            if let Some(r) = ready.lock().unwrap().take() {
                                let _ = r.send(Ok(()));
                            }
                            while let Some(cmd) = rx.recv().await {
                                let (text, events, done, turn_cancelled) = match cmd {
                                    Cmd::Prompt(t, e, d, c) => (t, e, d, c),
                                    Cmd::Cancel(_) => continue,
                                    Cmd::Shutdown => break,
                                };
                                // A Stop that arrived before this turn reached the agent ends it here.
                                if turn_cancelled.load(SeqCst) {
                                    let _ = events.send(AgentEvent::TurnEnd { conv_id: cid.clone(), stop_reason: "cancelled".into() });
                                    let _ = done.send(());
                                    continue;
                                }
                                shared.cancelling.store(false, SeqCst);
                                *shared.turn_flag.lock().unwrap() = Some(turn_cancelled.clone());
                                *shared.sink.lock().unwrap() = Some(events.clone());
                                let fut = conn.send_request(PromptRequest::new(sid.clone(), vec![ContentBlock::Text(TextContent::new(text))])).block_task();
                                tokio::pin!(fut);
                                let mut deadline: Option<tokio::time::Instant> = None;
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
                                        r = &mut fut => break Some(r),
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
                                            Some(Cmd::Prompt(_, ev2, d2, _)) => {
                                                let _ = ev2.send(AgentEvent::Error { conv_id: cid.clone(), code: ErrorCode::Busy, hint: None });
                                                let _ = d2.send(());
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
                                    Some(Ok(resp)) => AgentEvent::TurnEnd { conv_id: cid.clone(), stop_reason: snake(resp.stop_reason) },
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
                    let _ = r.send(Err(if res.is_err() { ErrorCode::StartFailed } else { ErrorCode::StartFailed }));
                }
            }
        });

        let mut task = Some(task);
        let outcome = tokio::select! {
            r = ready_rx => match r {
                Ok(Ok(())) => Ok(()),
                Ok(Err(code)) => Err(StartError::Failed(code)),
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

#[async_trait::async_trait]
impl super::manager::AgentBackend for AcpBackend {
    async fn prompt(&self, text: String, tx: EventTx, cancelled: Arc<AtomicBool>) {
        let (done_tx, done_rx) = oneshot::channel();
        if self.tx.send(Cmd::Prompt(text, tx.clone(), done_tx, cancelled)).is_err() || done_rx.await.is_err() {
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

    fn is_alive(&self) -> bool {
        !self.shared.dead.load(SeqCst) && self.task.lock().unwrap().as_ref().is_some_and(|t| !t.is_finished())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn agents_die_with_edgemate_on_linux() {
        let cmd = AcpCommand { program: "agy".into(), args: vec!["acp".into()], envs: vec![] };
        let (prog, args) = launch_parts(&cmd, PathBuf::from("/usr/bin/agy"), Some(PathBuf::from("/usr/bin/setpriv")));
        assert_eq!(prog, PathBuf::from("/usr/bin/setpriv"));
        assert_eq!(args, ["--pdeathsig", "KILL", "--", "/usr/bin/agy", "acp"]);
    }

    #[test]
    fn without_a_guard_the_agent_runs_directly() {
        let cmd = AcpCommand { program: "agy".into(), args: vec!["acp".into()], envs: vec![] };
        let (prog, args) = launch_parts(&cmd, PathBuf::from("/usr/bin/agy"), None);
        assert_eq!(prog, PathBuf::from("/usr/bin/agy"));
        assert_eq!(args, ["acp"]);
    }
}
