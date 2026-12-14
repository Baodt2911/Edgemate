//! Agent layer: one backend per conversation, events streamed to the UI.
pub mod acp;
pub mod manager;

use crate::config::AgentKind;
use serde::Serialize;
use tokio::sync::mpsc;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Command,
    FileEdit,
    Other,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TextDelta { conv_id: String, text: String },
    Tool { conv_id: String, kind: ToolKind, title: String },
    TurnEnd { conv_id: String, stop_reason: String },
    Error { conv_id: String, message: String, hint: Option<String> },
}

#[async_trait::async_trait]
pub trait AgentBackend: Send + Sync {
    /// Run one turn; events go to `tx`. Returns Ok even when the turn ends in an Error event.
    async fn prompt(&self, text: String, tx: mpsc::UnboundedSender<AgentEvent>) -> anyhow::Result<()>;
    async fn cancel(&self) -> anyhow::Result<()>;
    async fn shutdown(&self);
}

/// The sign-in command to suggest when an agent cannot start.
pub fn login_hint(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::Agy => "agy acp --login",
        AgentKind::Codex => "codex login",
        AgentKind::Claude => "claude auth login",
    }
}

/// Map a failed spawn to an Error event with a sign-in/install hint.
pub fn spawn_error_event(conv_id: &str, agent: AgentKind, err: &anyhow::Error) -> AgentEvent {
    AgentEvent::Error { conv_id: conv_id.into(), message: err.to_string(), hint: Some(login_hint(agent).into()) }
}
