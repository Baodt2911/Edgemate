//! Agent layer: one backend per conversation, events streamed to the UI.
pub mod acp;
pub mod approval;
pub mod catalog;
pub mod claude;
pub mod codex;
#[cfg(unix)]
pub mod guard;
pub mod jsonl;
pub mod launch;
pub mod login_path;
pub mod manager;
pub mod probe;
pub mod process;
#[cfg(windows)]
pub mod process_windows;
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

/// Work an agent runs beside its answer: a subagent, or a command left running in the background.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Subagent,
    Shell,
    Other,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// One step of the agent's plan (its todo list).
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct PlanStep {
    pub text: String,
    pub state: StepState,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Active,
    Done,
}

/// What the agent is busy with besides answering (the dock shows it as the live status).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatusCode {
    /// Compacting its context.
    Compacting,
    /// Retrying a failed request (`attempt` of `max`, next in `delay_ms`).
    Retrying,
    /// Back to normal work.
    Clear,
}

/// A plan as the agent reported it: at most 50 steps of at most 200 characters.
pub fn bound_plan(steps: impl IntoIterator<Item = (String, StepState)>) -> Vec<PlanStep> {
    steps.into_iter().take(50).map(|(t, state)| PlanStep { text: t.chars().take(200).collect(), state }).collect()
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
    /// The agent started a turn by itself (a background task it ran finished after the answer):
    /// a new answer with no question. Its events follow as usual, up to its TurnEnd. `agent` is
    /// the one that answers, which may no longer be the chat's choice (switched meanwhile).
    AutoTurn { conv_id: String, agent: AgentKind },
    /// A permission request waits for the user (every mode but Full access): shown as a card in
    /// the running answer, never recorded. `always`: the CLI can also allow it for the session.
    /// `once`: it can allow it this time only (an ACP agent may offer only "always").
    Approval { conv_id: String, id: String, kind: ToolKind, title: String, always: bool, once: bool },
    /// That request was answered (or denied by Stop): its card goes.
    ApprovalDone { conv_id: String, id: String },
    /// The agent's plan (todo list) changed. Shown, not recorded.
    Plan { conv_id: String, steps: Vec<PlanStep> },
    /// The agent compacts its context or retries a request. Shown, not recorded.
    Status { conv_id: String, code: StatusCode, attempt: Option<u32>, max: Option<u32>, delay_ms: Option<u64> },
    /// The agent is reasoning (no text yet): the dock shows "Thinking". Never recorded.
    Thinking { conv_id: String },
    /// A subagent or a background command started, moved on or ended (`id` pairs the updates;
    /// `detail`: its last tool while it runs, its summary when it ends). Shown, not recorded.
    Task { conv_id: String, id: String, kind: TaskKind, title: String, background: bool, state: TaskState, detail: Option<String> },
    /// A tool call started. `call_id` pairs it with its ToolDone; the dock shows the (bounded) title.
    Tool { conv_id: String, call_id: String, kind: ToolKind, title: String },
    /// A tool call ended: its output (history, handoff, and the dock's details, bounded).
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
    /// The id of a message sent into a running answer (a refusal names it).
    pub send_id: Option<String>,
}

/// Joins a turn's text blocks: the CLIs mark where a block begins and put nothing between two, so
/// one that follows another starts a new paragraph.
#[derive(Default)]
pub(crate) struct TextBlocks {
    id: String,
    begun: bool,
    fresh: bool,
    /// How many newlines the text so far ends with.
    newlines: usize,
}

impl TextBlocks {
    /// The next text belongs to a new block.
    pub fn next(&mut self) {
        self.fresh = true;
    }

    /// `text` of block `id`, as it goes after what came before.
    pub fn join(&mut self, id: &str, text: &str) -> String {
        if text.is_empty() {
            return String::new();
        }
        let new = self.begun && (self.fresh || self.id != id);
        let lead = text.len() - text.trim_start_matches('\n').len();
        let missing = if new { 2usize.saturating_sub(self.newlines + lead) } else { 0 };
        self.id = id.to_string();
        self.begun = true;
        self.fresh = false;
        let end = text.len() - text.trim_end_matches('\n').len();
        self.newlines = if end == text.len() { self.newlines + end } else { end };
        format!("{}{text}", "\n".repeat(missing))
    }
}

#[cfg(test)]
mod text_block_tests {
    use super::TextBlocks;

    #[test]
    fn a_new_block_starts_a_new_paragraph_and_chunks_of_one_stay_joined() {
        let mut b = TextBlocks::default();
        b.next();
        let out: String = [b.join("1", "Check"), b.join("1", "ing."), b.join("2", "Found"), { b.next(); b.join("2", " it\n\n") }, b.join("3", "end")].concat();
        assert_eq!(out, "Checking.\n\nFound\n\n it\n\nend");
        // However the newlines were split into chunks, one blank line is between two blocks.
        for first in [vec!["A\n", "\n"], vec!["A\n\n"], vec!["A\n"], vec!["A"]] {
            let mut b = TextBlocks::default();
            let a: String = first.iter().map(|t| b.join("1", t)).collect();
            assert_eq!(a + &b.join("2", "B"), "A\n\nB", "{first:?}");
        }
    }
}

impl Prompt {
    pub fn text(s: impl Into<String>) -> Self {
        Prompt { text: s.into(), ..Default::default() }
    }
}

/// The fixed hint shown for an error code on `os` (never derived from CLI output).
pub fn hint_for_os(os: crate::platform::Os, agent: AgentKind, code: ErrorCode) -> Option<String> {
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
        ErrorCode::NotFound => Some(match os {
            crate::platform::Os::Windows => format!("where {cli}"),
            crate::platform::Os::Linux | crate::platform::Os::MacOs => format!("which {cli}"),
        }),
        _ => None,
    }
}

/// The fixed hint shown for an error code (never derived from CLI output).
pub fn hint_for(agent: AgentKind, code: ErrorCode) -> Option<String> {
    hint_for_os(crate::platform::Os::current(), agent, code)
}

/// Official install instruction for a missing CLI (fixed table, never from CLI output).
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct InstallHint {
    pub command: Option<String>,
    pub url: Option<String>,
}

pub fn install_hint(agent: AgentKind) -> InstallHint {
    match agent {
        AgentKind::Claude => InstallHint { command: Some("npm install -g @anthropic-ai/claude-code".into()), url: None },
        AgentKind::Codex => InstallHint { command: Some("npm install -g @openai/codex".into()), url: None },
        AgentKind::Agy => InstallHint { command: None, url: Some("https://antigravity.google/product/antigravity-cli".into()) },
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
        let expected_not_found = if cfg!(windows) { "where agy" } else { "which agy" };
        assert_eq!(hint_for(AgentKind::Agy, ErrorCode::NotFound).as_deref(), Some(expected_not_found));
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

    #[test]
    fn not_found_hint_is_where_on_windows() {
        use crate::platform::Os;
        assert_eq!(hint_for_os(Os::Windows, AgentKind::Claude, ErrorCode::NotFound).as_deref(), Some("where claude"));
        assert_eq!(hint_for_os(Os::Windows, AgentKind::Codex, ErrorCode::NotFound).as_deref(), Some("where codex"));
        assert_eq!(hint_for_os(Os::Windows, AgentKind::Agy, ErrorCode::NotFound).as_deref(), Some("where agy"));
    }

    #[test]
    fn not_found_hint_is_which_elsewhere() {
        use crate::platform::Os;
        assert_eq!(hint_for_os(Os::Linux, AgentKind::Claude, ErrorCode::NotFound).as_deref(), Some("which claude"));
        assert_eq!(hint_for_os(Os::MacOs, AgentKind::Claude, ErrorCode::NotFound).as_deref(), Some("which claude"));
    }

    #[test]
    fn install_commands_are_the_fixed_table() {
        let claude = install_hint(AgentKind::Claude);
        assert_eq!(claude.command.as_deref(), Some("npm install -g @anthropic-ai/claude-code"));
        assert_eq!(claude.url, None);

        let codex = install_hint(AgentKind::Codex);
        assert_eq!(codex.command.as_deref(), Some("npm install -g @openai/codex"));
        assert_eq!(codex.url, None);

        let agy = install_hint(AgentKind::Agy);
        assert_eq!(agy.command, None);
        let url = agy.url.expect("agy has an official url");
        assert!(url.starts_with("https://"), "{url}");
        assert!(!url.chars().any(char::is_whitespace), "{url}");
    }
}
