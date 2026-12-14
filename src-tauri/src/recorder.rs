//! Writes agent events into the history (so chats running in the background are kept), and plans
//! what a send gives the agent: the question, with the handoff of what it has not seen.
use crate::agent::manager::{Fallback, Start};
use crate::agent::{AgentEvent, Prompt};
use crate::config::AgentKind;
use crate::handoff::{build, with_question, Mode, DEFAULT_BUDGET};
use crate::history::{ConvChoice, ConvSummary, History, MsgStatus};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Streamed text is written at most this often (and always when the turn ends).
const FLUSH_EVERY: Duration = Duration::from_millis(500);

pub fn agent_name(a: AgentKind) -> &'static str {
    match a {
        AgentKind::Agy => "agy",
        AgentKind::Codex => "Codex",
        AgentKind::Claude => "Claude Code",
    }
}

struct Rec {
    seq: i64,
    agent: AgentKind,
    buf: String,
    last: Instant,
}

pub struct Recorder {
    history: Arc<History>,
    /// The conversation the dock shows: its finished replies are not marked unread.
    pub open: Arc<Mutex<Option<String>>>,
    turns: Mutex<HashMap<String, Rec>>,
}

fn conv_of(ev: &AgentEvent) -> &str {
    match ev {
        AgentEvent::TextDelta { conv_id, .. }
        | AgentEvent::Tool { conv_id, .. }
        | AgentEvent::ToolDone { conv_id, .. }
        | AgentEvent::Session { conv_id, .. }
        | AgentEvent::Accepted { conv_id }
        | AgentEvent::TurnEnd { conv_id, .. }
        | AgentEvent::Error { conv_id, .. }
        | AgentEvent::Notice { conv_id, .. } => conv_id,
    }
}

impl Recorder {
    pub fn new(history: Arc<History>, open: Arc<Mutex<Option<String>>>) -> Self {
        Self { history, open, turns: Mutex::new(HashMap::new()) }
    }

    /// A turn starts: its answer row exists from now on (tools attach to it).
    pub fn begin_turn(&self, conv: &str, choice: &ConvChoice, now: i64) -> Option<ConvSummary> {
        let seq = self.history.begin_answer(conv, choice, now).ok()?;
        let _ = self.history.set_running(conv, true);
        self.turns.lock().unwrap().insert(conv.to_string(), Rec { seq, agent: choice.agent, buf: String::new(), last: Instant::now() });
        self.history.summary(conv).ok().flatten()
    }

    fn flush(&self, conv: &str, r: &mut Rec) {
        if !r.buf.is_empty() {
            let _ = self.history.append_answer(conv, r.seq, &r.buf);
            r.buf.clear();
        }
        r.last = Instant::now();
    }

    /// Write every buffered text now (periodic tick, and before quitting).
    pub fn flush_all(&self) {
        let mut t = self.turns.lock().unwrap();
        for (conv, r) in t.iter_mut() {
            if !r.buf.is_empty() {
                let _ = self.history.append_answer(conv, r.seq, &r.buf);
                r.buf.clear();
            }
        }
    }

    /// Record one event; returns the conversation's list entry when it changed (turn ended).
    pub fn on_event(&self, ev: &AgentEvent, now: i64) -> Option<ConvSummary> {
        let conv = conv_of(ev).to_string();
        let mut turns = self.turns.lock().unwrap();
        match ev {
            AgentEvent::Accepted { .. } => None,
            AgentEvent::Session { agent, native_id, .. } => {
                let _ = self.history.set_session(&conv, *agent, native_id);
                None
            }
            AgentEvent::Notice { code, .. } => {
                if code == "context_moved" {
                    if let Some(r) = turns.get(&conv) {
                        let _ = self.history.drop_session(&conv, r.agent);
                    }
                }
                let turn = turns.get(&conv).map(|r| r.seq);
                let _ = self.history.add_notice(&conv, code, None, now, turn);
                None
            }
            AgentEvent::TextDelta { text, .. } => {
                let r = turns.get_mut(&conv)?;
                r.buf.push_str(text);
                if r.last.elapsed() >= FLUSH_EVERY {
                    self.flush(&conv, r);
                }
                None
            }
            AgentEvent::Tool { call_id, kind, title, .. } => {
                let r = turns.get(&conv)?;
                let _ = self.history.add_tool(&conv, r.seq, call_id, *kind, title);
                None
            }
            AgentEvent::ToolDone { call_id, output, exit_code, ok, .. } => {
                let r = turns.get(&conv)?;
                let _ = self.history.finish_tool(&conv, r.seq, call_id, output, *exit_code, *ok);
                None
            }
            AgentEvent::TurnEnd { .. } | AgentEvent::Error { .. } => {
                let mut r = turns.remove(&conv)?;
                self.flush(&conv, &mut r);
                let status = if matches!(ev, AgentEvent::TurnEnd { .. }) { MsgStatus::Done } else { MsgStatus::Error };
                let _ = self.history.end_answer(&conv, r.seq, status);
                let _ = self.history.set_running(&conv, false);
                let open = self.open.lock().unwrap().as_deref() == Some(conv.as_str());
                let _ = self.history.set_unread(&conv, !open);
                // The agent has seen its own answer (even a partial one), and the question before it.
                let _ = self.history.set_seen(&conv, r.agent, r.seq);
                self.history.summary(&conv).ok().flatten()
            }
        }
    }
}

/// What a send gives the agent.
#[derive(Debug, PartialEq)]
pub struct Planned {
    /// The question, after the handoff of what this agent has not seen yet.
    pub text: String,
    pub start: Start,
}

/// Record the question (its marked text `raw` and images) and plan the prompt for `agent`:
/// a new agent gets the whole history, a returning one what it missed; a `/` command gets none.
pub fn plan_send(h: &History, conv: &str, agent: AgentKind, text: &str, raw: &str, images: &[PathBuf], now: i64) -> rusqlite::Result<Planned> {
    let before = h.items(conv)?;
    let session = h.session(conv, agent)?;
    h.add_user(conv, raw, images, now)?;
    let resume = session.as_ref().map(|(id, _)| id.clone());
    if before.is_empty() || text.trim_start().starts_with('/') {
        return Ok(Planned { text: text.to_string(), start: Start { resume, fallback: None } });
    }
    let mode = session.as_ref().map(|(_, seen)| Mode::Since(*seen)).unwrap_or(Mode::Full);
    let text_out = with_question(build(&before, mode, DEFAULT_BUDGET, agent_name), text);
    let fallback = resume.as_ref().map(|_| Fallback::of(Prompt::text(with_question(build(&before, Mode::Full, DEFAULT_BUDGET, agent_name), text))));
    Ok(Planned { text: text_out, start: Start { resume, fallback } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentEvent, ErrorCode, ToolKind};
    use crate::history::{ConvChoice, MsgStatus};

    fn ch(agent: AgentKind) -> ConvChoice {
        ConvChoice { agent, model: Some("m".into()), effort: None }
    }
    fn setup() -> (Arc<History>, Recorder) {
        let h = Arc::new(History::open_in_memory().unwrap());
        h.ensure_conversation("c", "/w", &ch(AgentKind::Codex), 1).unwrap();
        let r = Recorder::new(h.clone(), Arc::new(std::sync::Mutex::new(None)));
        (h, r)
    }
    fn delta(t: &str) -> AgentEvent {
        AgentEvent::TextDelta { conv_id: "c".into(), text: t.into() }
    }

    #[test]
    fn recorder_writes_a_turn() {
        let (h, r) = setup();
        h.add_user("c", "q", &[], 2).unwrap();
        r.begin_turn("c", &ch(AgentKind::Codex), 3);
        r.on_event(&AgentEvent::Session { conv_id: "c".into(), agent: AgentKind::Codex, native_id: "th-1".into() }, 4);
        r.on_event(&delta("Hel"), 4);
        r.on_event(&AgentEvent::Tool { conv_id: "c".into(), call_id: "t1".into(), kind: ToolKind::Command, title: "ls".into() }, 4);
        r.on_event(&AgentEvent::ToolDone { conv_id: "c".into(), call_id: "t1".into(), output: "a".into(), exit_code: Some(0), ok: true }, 4);
        r.on_event(&delta("lo"), 4);
        let s = r.on_event(&AgentEvent::TurnEnd { conv_id: "c".into(), stop_reason: "end_turn".into() }, 5).expect("list entry changed");
        assert!(!s.running && s.unread, "{s:?}");
        let c = h.load("c").unwrap().unwrap();
        assert_eq!(c.messages[1].text, "Hello");
        assert_eq!(c.messages[1].status, MsgStatus::Done);
        assert_eq!(c.messages[1].agent, Some(AgentKind::Codex));
        let items = h.items("c").unwrap();
        assert!(items.iter().any(|i| i.title == "ls" && i.text == "a"));
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("th-1".into(), c.messages[1].seq)), "the agent has seen its own answer");
    }

    #[test]
    fn recorder_keeps_partial_text() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("h.sqlite");
        {
            let h = Arc::new(History::open(&p).unwrap());
            h.ensure_conversation("c", "/w", &ch(AgentKind::Claude), 1).unwrap();
            let r = Recorder::new(h.clone(), Arc::new(std::sync::Mutex::new(None)));
            r.begin_turn("c", &ch(AgentKind::Claude), 2);
            r.on_event(&delta("partial "), 2);
            r.on_event(&delta("answer"), 2);
            r.flush_all();
        }
        let h = History::open(&p).unwrap();
        let c = h.load("c").unwrap().unwrap();
        assert_eq!(c.messages[0].text, "partial answer");
        assert_eq!(c.messages[0].status, MsgStatus::Interrupted);
    }

    #[test]
    fn unread_only_when_not_open() {
        let (h, r) = setup();
        *r.open.lock().unwrap() = Some("c".into());
        r.begin_turn("c", &ch(AgentKind::Codex), 2);
        let s = r.on_event(&AgentEvent::Error { conv_id: "c".into(), code: ErrorCode::Crashed, hint: None }, 3).unwrap();
        assert!(!s.unread);
        assert_eq!(h.load("c").unwrap().unwrap().messages[0].status, MsgStatus::Error);
    }

    #[test]
    fn context_moved_restarts_what_the_agent_has_seen() {
        let (h, r) = setup();
        h.set_session("c", AgentKind::Codex, "old").unwrap();
        h.set_seen("c", AgentKind::Codex, 9).unwrap();
        r.begin_turn("c", &ch(AgentKind::Codex), 2);
        r.on_event(&AgentEvent::Notice { conv_id: "c".into(), code: "context_moved".into() }, 2);
        r.on_event(&AgentEvent::Session { conv_id: "c".into(), agent: AgentKind::Codex, native_id: "new".into() }, 2);
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("new".into(), 0)));
    }

    fn names(a: AgentKind) -> &'static str {
        agent_name(a)
    }

    #[test]
    fn first_send_has_no_handoff() {
        let h = History::open_in_memory().unwrap();
        h.ensure_conversation("c", "/w", &ch(AgentKind::Codex), 1).unwrap();
        let p = plan_send(&h, "c", AgentKind::Codex, "hello", "hello", &[], 2).unwrap();
        assert_eq!(p.text, "hello");
        assert_eq!(p.start, Start::default());
        assert_eq!(h.load("c").unwrap().unwrap().messages[0].text, "hello");
    }

    #[test]
    fn switched_agent_gets_full_handoff() {
        let h = History::open_in_memory().unwrap();
        h.ensure_conversation("c", "/w", &ch(AgentKind::Codex), 1).unwrap();
        h.add_user("c", "what is in /tmp?", &[], 2).unwrap();
        let a = h.begin_answer("c", &ch(AgentKind::Codex), 3).unwrap();
        h.add_tool("c", a, "t", ToolKind::Command, "echo edgemate-42").unwrap();
        h.finish_tool("c", a, "t", "edgemate-42", Some(0), true).unwrap();
        h.append_answer("c", a, "It printed it.").unwrap();
        h.set_session("c", AgentKind::Codex, "th-1").unwrap();
        let p = plan_send(&h, "c", AgentKind::Claude, "what did it print?", "what did it print?", &[], 4).unwrap();
        assert!(p.text.contains("echo edgemate-42") && p.text.contains("edgemate-42") && p.text.ends_with("what did it print?"), "{}", p.text);
        assert_eq!(p.start.resume, None);
        let _ = names;
    }

    #[test]
    fn returning_agent_gets_missed_items() {
        let h = History::open_in_memory().unwrap();
        h.ensure_conversation("c", "/w", &ch(AgentKind::Codex), 1).unwrap();
        h.add_user("c", "SEEN-Q", &[], 2).unwrap();
        let a = h.begin_answer("c", &ch(AgentKind::Codex), 3).unwrap();
        h.append_answer("c", a, "SEEN-A").unwrap();
        h.set_session("c", AgentKind::Codex, "th-1").unwrap();
        h.set_seen("c", AgentKind::Codex, a).unwrap();
        h.add_user("c", "MISSED-Q", &[], 4).unwrap();
        let b = h.begin_answer("c", &ch(AgentKind::Claude), 5).unwrap();
        h.append_answer("c", b, "MISSED-A").unwrap();
        let p = plan_send(&h, "c", AgentKind::Codex, "back", "back", &[], 6).unwrap();
        assert!(p.text.contains("MISSED-Q") && p.text.contains("MISSED-A"), "{}", p.text);
        assert!(!p.text.contains("SEEN-Q") && !p.text.contains("SEEN-A"), "{}", p.text);
        assert_eq!(p.start.resume.as_deref(), Some("th-1"));
        let fb = (p.start.fallback.expect("fallback with the whole history").0)();
        assert!(fb.text.contains("SEEN-Q") && fb.text.contains("MISSED-A") && fb.text.ends_with("back"));
    }

    #[test]
    fn slash_command_carries_no_handoff() {
        let h = History::open_in_memory().unwrap();
        h.ensure_conversation("c", "/w", &ch(AgentKind::Codex), 1).unwrap();
        h.add_user("c", "older", &[], 2).unwrap();
        let p = plan_send(&h, "c", AgentKind::Claude, "/review", "/review", &[], 3).unwrap();
        assert_eq!(p.text, "/review");
    }

    #[test]
    fn the_transcript_keeps_the_marked_text() {
        let h = History::open_in_memory().unwrap();
        h.ensure_conversation("c", "/w", &ch(AgentKind::Codex), 1).unwrap();
        let raw = "see [Image #1\u{200b}]";
        let p = plan_send(&h, "c", AgentKind::Codex, "see [Image #1]", raw, &[PathBuf::from("/d/a.png")], 2).unwrap();
        assert_eq!(p.text, "see [Image #1]");
        let m = &h.load("c").unwrap().unwrap().messages[0];
        assert_eq!(m.text, raw);
        assert_eq!(m.images, vec!["/d/a.png".to_string()]);
    }
}
