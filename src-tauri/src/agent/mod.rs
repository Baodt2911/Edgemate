//! Agent layer: one backend per conversation, events streamed to the UI.
pub mod acp;
pub mod catalog;
pub mod claude;
pub mod codex;
pub mod jsonl;
pub mod launch;
pub mod manager;
pub mod probe;
pub mod process;
pub mod telemetry;

use crate::config::AgentKind;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tokio::sync::mpsc;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Command,
    FileEdit,
    Other,
}

/// Error codes shown to the user. Raw CLI diagnostics never leave the backend.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotFound,
    AuthRequired,
    StartTimeout,
    StartFailed,
    Crashed,
    RequestFailed,
    /// The agent no longer knows this session (live CLI); the next message starts a new one.
    SessionLost,
    Busy,
    /// The account has used up its quota window (hint: none).
    QuotaExceeded,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TextDelta { conv_id: String, text: String },
    /// A tool call started. `call_id` pairs it with its ToolDone; title and id never reach the webview.
    Tool { conv_id: String, call_id: String, kind: ToolKind, title: String },
    /// A tool call ended: its output (for history and handoff only, never shown).
    ToolDone { conv_id: String, call_id: String, output: String, exit_code: Option<i32>, ok: bool },
    /// The agent took the message (it was written to the CLI): from here it has seen the question.
    Accepted { conv_id: String },
    /// The agent's own session id (to resume it later); recorded, never shown.
    Session { conv_id: String, agent: AgentKind, native_id: String },
    TurnEnd { conv_id: String, stop_reason: String },
    Error { conv_id: String, code: ErrorCode, hint: Option<String> },
    /// Informational, e.g. code "context_lost" when the agent session was restarted.
    Notice { conv_id: String, code: String },
}

pub type EventTx = mpsc::UnboundedSender<AgentEvent>;

/// A `/` command an agent offers.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandInfo {
    pub name: String,
    pub description: String,
}

/// A Codex skill named in the message (`$name`), sent alongside the text.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillRef {
    pub name: String,
    pub path: String,
}

/// One user turn: text (with `[Image #n]` tokens), images in token order, skills, and the
/// model/effort chosen for this turn (None = keep the session's current one).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prompt {
    pub text: String,
    pub images: Vec<PathBuf>,
    pub skills: Vec<SkillRef>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl Prompt {
    pub fn text(s: impl Into<String>) -> Self {
        Prompt { text: s.into(), ..Default::default() }
    }
}

/// The fixed hint shown for an error code (never derived from CLI output).
pub fn hint_for(agent: AgentKind, code: ErrorCode) -> Option<String> {
    let cli = match agent {
        AgentKind::Agy => "agy",
        AgentKind::Codex => "codex",
        AgentKind::Claude => "claude",
    };
    match code {
        ErrorCode::AuthRequired => Some(
            match agent {
                AgentKind::Agy => "agy login",
                AgentKind::Codex => "codex login",
                AgentKind::Claude => "claude auth login",
            }
            .into(),
        ),
        ErrorCode::NotFound => Some(format!("which {cli}")),
        _ => None,
    }
}

pub fn error_event(conv_id: &str, agent: AgentKind, code: ErrorCode) -> AgentEvent {
    AgentEvent::Error { conv_id: conv_id.into(), code, hint: hint_for(agent, code) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_are_fixed_per_code() {
        assert_eq!(hint_for(AgentKind::Agy, ErrorCode::AuthRequired).as_deref(), Some("agy login"));
        assert_eq!(hint_for(AgentKind::Agy, ErrorCode::NotFound).as_deref(), Some("which agy"));
        assert_eq!(hint_for(AgentKind::Agy, ErrorCode::Crashed), None);
    }

    #[test]
    fn hint_for_agy_login_is_agy_login() {
        for agent in [AgentKind::Agy, AgentKind::Codex, AgentKind::Claude] {
            let h = hint_for(agent, ErrorCode::AuthRequired).unwrap();
            assert!(!h.contains("--login"), "{h}");
        }
        assert_eq!(hint_for(AgentKind::Agy, ErrorCode::AuthRequired).as_deref(), Some("agy login"));
        assert_eq!(hint_for(AgentKind::Codex, ErrorCode::AuthRequired).as_deref(), Some("codex login"));
        assert_eq!(hint_for(AgentKind::Claude, ErrorCode::AuthRequired).as_deref(), Some("claude auth login"));
    }
}
