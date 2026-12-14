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
    /// Informational, e.g. code "context_lost" when an idle agent was restarted.
    Notice { conv_id: String, code: String },
}

#[async_trait::async_trait]
pub trait AgentBackend: Send + Sync {
    /// Run one turn; events go to `tx`. Returns Ok even when the turn ends in an Error event.
    async fn prompt(&self, text: String, tx: mpsc::UnboundedSender<AgentEvent>) -> anyhow::Result<()>;
    async fn cancel(&self) -> anyhow::Result<()>;
    async fn shutdown(&self);
    /// False once the agent process/connection has ended.
    fn is_alive(&self) -> bool;
}

/// The sign-in command to suggest when an agent cannot start.
pub fn login_hint(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::Agy => "agy acp --login",
        AgentKind::Codex => "codex login",
        AgentKind::Claude => "claude auth login",
    }
}

/// The sign-in command when an error looks like missing authentication.
pub fn hint_for_error(agent: AgentKind, message: &str) -> Option<&'static str> {
    let m = message.to_lowercase();
    ["auth", "login", "log in", "sign in", "signed in", "credential", "unauthorized"]
        .iter()
        .any(|k| m.contains(k))
        .then(|| login_hint(agent))
}

/// Map a failed spawn to an Error event (a sign-in hint only when it is an auth problem).
pub fn spawn_error_event(conv_id: &str, agent: AgentKind, err: &anyhow::Error) -> AgentEvent {
    let message = err.to_string();
    let hint = hint_for_error(agent, &message).map(String::from);
    AgentEvent::Error { conv_id: conv_id.into(), message, hint }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_errors_get_the_login_hint() {
        assert_eq!(hint_for_error(AgentKind::Agy, "Authentication required"), Some("agy acp --login"));
        assert_eq!(hint_for_error(AgentKind::Agy, "connection reset"), None);
    }
}
