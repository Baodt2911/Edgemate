//! One agent backend per conversation; spawned on first message, reaped when idle.
use super::acp::{AcpBackend, AcpCommand};
use super::{hint_for_error, spawn_error_event, AgentBackend, AgentEvent};
use crate::config::AgentKind;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, Mutex};

struct Entry {
    backend: Arc<dyn AgentBackend>,
    last_used: Instant,
    running: bool,
}

pub struct SessionManager {
    command_for: fn(AgentKind) -> AcpCommand,
    sessions: Mutex<HashMap<String, Entry>>,
    /// Conversations whose agent is still starting; sending () cancels the start.
    starting: Mutex<HashMap<String, oneshot::Sender<()>>>,
    start_timeout: Duration,
}

/// Command for each agent in plan 1 (only agy speaks ACP here).
pub fn default_command(agent: AgentKind) -> AcpCommand {
    match agent {
        AgentKind::Agy | AgentKind::Codex | AgentKind::Claude => AcpCommand::agy(),
    }
}

impl SessionManager {
    pub fn new(command_for: fn(AgentKind) -> AcpCommand) -> Self {
        Self { command_for, sessions: Mutex::new(HashMap::new()), starting: Mutex::new(HashMap::new()), start_timeout: Duration::from_secs(30) }
    }

    pub fn with_start_timeout(mut self, d: Duration) -> Self {
        self.start_timeout = d;
        self
    }

    /// Send a prompt in a conversation, starting its agent if needed. Never blocks other conversations.
    pub async fn send(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, text: String, tx: mpsc::UnboundedSender<AgentEvent>) {
        // Add sign-in hints to auth errors raised during the turn.
        let (inner_tx, mut inner_rx) = mpsc::unbounded_channel::<AgentEvent>();
        let out = tx.clone();
        let fwd = tokio::spawn(async move {
            while let Some(ev) = inner_rx.recv().await {
                let ev = match ev {
                    AgentEvent::Error { conv_id, message, hint: None } => {
                        let hint = hint_for_error(agent, &message).map(String::from);
                        AgentEvent::Error { conv_id, message, hint }
                    }
                    other => other,
                };
                let _ = out.send(ev);
            }
        });

        let existing = self.sessions.lock().await.get(conv_id).map(|e| e.backend.clone());
        let backend = match existing {
            Some(b) => b,
            None => {
                let (cancel_tx, cancel_rx) = oneshot::channel();
                self.starting.lock().await.insert(conv_id.to_string(), cancel_tx);
                let started = tokio::select! {
                    r = tokio::time::timeout(self.start_timeout, AcpBackend::spawn((self.command_for)(agent), conv_id.to_string(), cwd)) => Some(r),
                    _ = cancel_rx => None,
                };
                self.starting.lock().await.remove(conv_id);
                match started {
                    None => {
                        let _ = tx.send(AgentEvent::TurnEnd { conv_id: conv_id.into(), stop_reason: "cancelled".into() });
                        return;
                    }
                    Some(Err(_)) => {
                        let err = anyhow::anyhow!("agent start timed out after {}s", self.start_timeout.as_secs_f32());
                        let _ = tx.send(spawn_error_event(conv_id, agent, &err));
                        return;
                    }
                    Some(Ok(Err(e))) => {
                        let _ = tx.send(spawn_error_event(conv_id, agent, &e));
                        return;
                    }
                    Some(Ok(Ok(b))) => {
                        let b: Arc<dyn AgentBackend> = Arc::new(b);
                        self.sessions.lock().await.insert(conv_id.to_string(), Entry { backend: b.clone(), last_used: Instant::now(), running: false });
                        b
                    }
                }
            }
        };
        self.mark(conv_id, true).await;
        let _ = backend.prompt(text, inner_tx).await;
        let _ = fwd.await;
        self.mark(conv_id, false).await;
        // A dead agent (crashed CLI) is dropped so the next message starts a fresh one.
        if !backend.is_alive() {
            self.sessions.lock().await.remove(conv_id);
        }
    }

    async fn mark(&self, conv_id: &str, running: bool) {
        if let Some(e) = self.sessions.lock().await.get_mut(conv_id) {
            e.running = running;
            e.last_used = Instant::now();
        }
    }

    pub async fn cancel(&self, conv_id: &str) {
        if let Some(c) = self.starting.lock().await.remove(conv_id) {
            let _ = c.send(());
            return;
        }
        let b = self.sessions.lock().await.get(conv_id).map(|e| e.backend.clone());
        if let Some(b) = b {
            let _ = b.cancel().await;
        }
    }

    /// Stop agents that finished their last turn more than `idle` ago.
    pub async fn reap_idle(&self, idle: Duration) {
        let stale: Vec<Arc<dyn AgentBackend>> = {
            let mut s = self.sessions.lock().await;
            let ids: Vec<String> = s.iter().filter(|(_, e)| !e.running && e.last_used.elapsed() >= idle).map(|(k, _)| k.clone()).collect();
            ids.into_iter().filter_map(|k| s.remove(&k)).map(|e| e.backend).collect()
        };
        for b in stale {
            b.shutdown().await;
        }
    }

    pub async fn shutdown_all(&self) {
        let all: Vec<_> = self.sessions.lock().await.drain().map(|(_, e)| e.backend).collect();
        for b in all {
            b.shutdown().await;
        }
    }

    pub async fn live(&self) -> usize {
        self.sessions.lock().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing(_: AgentKind) -> AcpCommand {
        AcpCommand { program: "agy-does-not-exist".into(), args: vec![], envs: vec![] }
    }

    #[tokio::test]
    async fn send_with_missing_cli_says_not_found_without_login_hint() {
        let m = SessionManager::new(missing);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
        match rx.recv().await {
            Some(AgentEvent::Error { hint, message, .. }) => {
                assert!(message.contains("not found"), "{message}");
                assert_eq!(hint, None);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(m.live().await, 0);
    }

    #[tokio::test]
    async fn reap_idle_on_empty_manager_is_noop() {
        let m = SessionManager::new(missing);
        m.reap_idle(std::time::Duration::from_secs(0)).await;
        assert_eq!(m.live().await, 0);
    }
}
