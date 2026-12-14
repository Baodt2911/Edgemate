//! One agent backend per conversation; spawned on first message, reaped when idle.
use super::acp::{AcpBackend, AcpCommand};
use super::{spawn_error_event, AgentBackend, AgentEvent};
use crate::config::AgentKind;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Mutex};

struct Entry {
    backend: Arc<dyn AgentBackend>,
    last_used: Instant,
    running: bool,
}

pub struct SessionManager {
    command_for: fn(AgentKind) -> AcpCommand,
    sessions: Mutex<HashMap<String, Entry>>,
}

/// Command for each agent in plan 1 (only agy speaks ACP here).
pub fn default_command(agent: AgentKind) -> AcpCommand {
    match agent {
        AgentKind::Agy | AgentKind::Codex | AgentKind::Claude => AcpCommand::agy(),
    }
}

impl SessionManager {
    pub fn new(command_for: fn(AgentKind) -> AcpCommand) -> Self {
        Self { command_for, sessions: Mutex::new(HashMap::new()) }
    }

    /// Send a prompt in a conversation, starting its agent if needed. Never blocks other conversations.
    pub async fn send(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, text: String, tx: mpsc::UnboundedSender<AgentEvent>) {
        let existing = self.sessions.lock().await.get(conv_id).map(|e| e.backend.clone());
        let backend = match existing {
            Some(b) => b,
            None => match AcpBackend::spawn((self.command_for)(agent), conv_id.to_string(), cwd).await {
                Ok(b) => {
                    let b: Arc<dyn AgentBackend> = Arc::new(b);
                    self.sessions.lock().await.insert(conv_id.to_string(), Entry { backend: b.clone(), last_used: Instant::now(), running: false });
                    b
                }
                Err(e) => {
                    let _ = tx.send(spawn_error_event(conv_id, agent, &e));
                    return;
                }
            },
        };
        self.mark(conv_id, true).await;
        let _ = backend.prompt(text, tx).await;
        self.mark(conv_id, false).await;
    }

    async fn mark(&self, conv_id: &str, running: bool) {
        if let Some(e) = self.sessions.lock().await.get_mut(conv_id) {
            e.running = running;
            e.last_used = Instant::now();
        }
    }

    pub async fn cancel(&self, conv_id: &str) {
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
    async fn send_with_missing_cli_emits_error_with_hint() {
        let m = SessionManager::new(missing);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
        match rx.recv().await {
            Some(AgentEvent::Error { hint, .. }) => assert_eq!(hint.as_deref(), Some("agy acp --login")),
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
