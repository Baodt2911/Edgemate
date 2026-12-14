//! ACP client: spawns an official ACP agent (e.g. `agy acp`) and drives one session.
use super::{AgentBackend, AgentEvent, ToolKind};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, InitializeRequest, NewSessionRequest, PermissionOptionKind, PromptRequest,
    RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
    SessionNotification, SessionUpdate, TextContent, ToolKind as AcpToolKind,
};
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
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

enum Cmd {
    Prompt(String, mpsc::UnboundedSender<AgentEvent>, oneshot::Sender<()>),
    Cancel,
    Shutdown,
}

type Sink = Arc<Mutex<Option<mpsc::UnboundedSender<AgentEvent>>>>;

pub struct AcpBackend {
    conv_id: String,
    /// Set when the connection is being torn down (e.g. Stop timed out), before the task ends.
    dead: Arc<std::sync::atomic::AtomicBool>,
    tx: mpsc::UnboundedSender<Cmd>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

/// Aborts the connection task (killing the agent) if start is abandoned.
struct AbortOnDrop(Option<tokio::task::JoinHandle<()>>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(t) = self.0.take() {
            t.abort();
        }
    }
}

/// Look in PATH plus the usual per-user bin dirs (apps started from the desktop menu
/// often get a PATH without ~/.local/bin).
fn find_program(p: &str) -> Option<PathBuf> {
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

impl AcpBackend {
    /// Spawn the agent, initialize, and open a session in `cwd`.
    pub async fn spawn(cmd: AcpCommand, conv_id: String, cwd: PathBuf) -> anyhow::Result<AcpBackend> {
        Self::spawn_with_grace(cmd, conv_id, cwd, std::time::Duration::from_secs(5)).await
    }

    /// Like `spawn`; `cancel_grace` is how long Stop waits for the agent before killing it.
    pub async fn spawn_with_grace(cmd: AcpCommand, conv_id: String, cwd: PathBuf, cancel_grace: std::time::Duration) -> anyhow::Result<AcpBackend> {
        let program = find_program(&cmd.program).ok_or_else(|| anyhow::anyhow!("{} not found (looked in PATH and ~/.local/bin); install the CLI first", cmd.program))?;
        let config = AcpAgentConfig::new(program).args(cmd.args.clone()).envs(cmd.envs.clone());
        let agent = AcpAgent::new(config);

        let (tx, mut rx) = mpsc::unbounded_channel::<Cmd>();
        let (ready_tx, ready_rx) = oneshot::channel::<anyhow::Result<()>>();
        let ready = Arc::new(Mutex::new(Some(ready_tx)));
        let sink: Sink = Arc::new(Mutex::new(None));
        let cid = conv_id.clone();
        let dead = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let dead_in = dead.clone();

        let task = tokio::spawn({
            let ready = ready.clone();
            async move {
                let notif_sink = sink.clone();
                let notif_cid = cid.clone();
                let res = agent_client_protocol::Client
                    .v1()
                    .on_receive_notification(
                        async move |n: SessionNotification, _cx| {
                            if let Some(ev) = map_update(&notif_cid, &n.update) {
                                if let Some(s) = notif_sink.lock().unwrap().as_ref() {
                                    let _ = s.send(ev);
                                }
                            }
                            Ok(())
                        },
                        agent_client_protocol::on_receive_notification!(),
                    )
                    .on_receive_request(
                        async move |req: RequestPermissionRequest, responder, _c| {
                            // Edgemate runs agents fully automatic: pick an allow option by kind.
                            let id = [PermissionOptionKind::AllowAlways, PermissionOptionKind::AllowOnce]
                                .iter()
                                .find_map(|k| req.options.iter().find(|o| o.kind == *k).map(|o| o.option_id.clone()));
                            responder.respond(RequestPermissionResponse::new(match id {
                                Some(id) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id)),
                                None => RequestPermissionOutcome::Cancelled,
                            }))
                        },
                        agent_client_protocol::on_receive_request!(),
                    )
                    .connect_with(agent, {
                        let ready = ready.clone();
                        let sink = sink.clone();
                        move |conn: ConnectionTo<Agent>| async move {
                            conn.send_request(InitializeRequest::new(ProtocolVersion::V1)).block_task().await?;
                            let session = conn.send_request(NewSessionRequest::new(cwd)).block_task().await?;
                            let sid = session.session_id;
                            if let Some(r) = ready.lock().unwrap().take() {
                                let _ = r.send(Ok(()));
                            }
                            while let Some(cmd) = rx.recv().await {
                                match cmd {
                                    Cmd::Prompt(text, events, done) => {
                                        *sink.lock().unwrap() = Some(events.clone());
                                        let req = PromptRequest::new(sid.clone(), vec![ContentBlock::Text(TextContent::new(text))]);
                                        let fut = conn.send_request(req).block_task();
                                        tokio::pin!(fut);
                                        let mut deadline: Option<tokio::time::Instant> = None;
                                        let result = loop {
                                            let wait = async {
                                                match deadline {
                                                    Some(d) => tokio::time::sleep_until(d).await,
                                                    None => std::future::pending::<()>().await,
                                                }
                                            };
                                            tokio::select! {
                                                r = &mut fut => break r,
                                                _ = wait => {
                                                    // The agent ignored Stop: end the turn and drop the connection,
                                                    // which kills the agent process.
                                                    *sink.lock().unwrap() = None;
                                                    dead_in.store(true, std::sync::atomic::Ordering::SeqCst);
                                                    let _ = events.send(AgentEvent::TurnEnd { conv_id: cid.clone(), stop_reason: "cancelled".into() });
                                                    let _ = done.send(());
                                                    return Ok(());
                                                }
                                                c = rx.recv() => match c {
                                                    Some(Cmd::Cancel) => {
                                                        let _ = conn.send_notification(CancelNotification::new(sid.clone()));
                                                        deadline.get_or_insert(tokio::time::Instant::now() + cancel_grace);
                                                    }
                                                    Some(Cmd::Shutdown) | None => return Ok(()),
                                                    Some(Cmd::Prompt(_, ev2, d2)) => {
                                                        let _ = ev2.send(AgentEvent::Error { conv_id: cid.clone(), message: "busy".into(), hint: None });
                                                        let _ = d2.send(());
                                                    }
                                                },
                                            }
                                        };
                                        *sink.lock().unwrap() = None;
                                        let failed = result.is_err();
                                        if failed {
                                            // The connection broke (agent crashed): end this backend.
                                            dead_in.store(true, std::sync::atomic::Ordering::SeqCst);
                                        }
                                        let _ = events.send(match result {
                                            Ok(resp) => AgentEvent::TurnEnd { conv_id: cid.clone(), stop_reason: snake(resp.stop_reason) },
                                            Err(e) => AgentEvent::Error { conv_id: cid.clone(), message: e.to_string(), hint: None },
                                        });
                                        let _ = done.send(());
                                        if failed {
                                            return Ok(());
                                        }
                                    }
                                    Cmd::Cancel => {}
                                    Cmd::Shutdown => break,
                                }
                            }
                            Ok(())
                        }
                    })
                    .await;
                if let Some(r) = ready.lock().unwrap().take() {
                    let _ = r.send(Err(match res {
                        Err(e) => anyhow::anyhow!("agent exited during start: {e}"),
                        Ok(()) => anyhow::anyhow!("agent exited during start"),
                    }));
                }
            }
        });

        let mut guard = AbortOnDrop(Some(task));
        match ready_rx.await {
            Ok(Ok(())) => Ok(AcpBackend { conv_id, dead, tx, task: Mutex::new(guard.0.take()) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(anyhow::anyhow!("agent task ended during start")),
        }
    }
}

#[async_trait::async_trait]
impl AgentBackend for AcpBackend {
    async fn prompt(&self, text: String, tx: mpsc::UnboundedSender<AgentEvent>) -> anyhow::Result<()> {
        let (done_tx, done_rx) = oneshot::channel();
        if self.tx.send(Cmd::Prompt(text, tx.clone(), done_tx)).is_err() {
            let _ = tx.send(AgentEvent::Error { conv_id: self.conv_id.clone(), message: "agent is not running".into(), hint: None });
            return Ok(());
        }
        if done_rx.await.is_err() {
            // The connection task ended (agent crashed) before finishing the turn.
            let _ = tx.send(AgentEvent::Error { conv_id: self.conv_id.clone(), message: "agent stopped unexpectedly".into(), hint: None });
        }
        Ok(())
    }

    async fn cancel(&self) -> anyhow::Result<()> {
        let _ = self.tx.send(Cmd::Cancel);
        Ok(())
    }

    async fn shutdown(&self) {
        let _ = self.tx.send(Cmd::Shutdown);
        let t = self.task.lock().unwrap().take();
        if let Some(mut t) = t {
            if tokio::time::timeout(std::time::Duration::from_secs(3), &mut t).await.is_err() {
                // Abort so the connection (and the agent process it owns) is dropped.
                t.abort();
                let _ = t.await;
            }
        }
    }

    fn is_alive(&self) -> bool {
        !self.dead.load(std::sync::atomic::Ordering::SeqCst) && self.task.lock().unwrap().as_ref().is_some_and(|t| !t.is_finished())
    }
}
