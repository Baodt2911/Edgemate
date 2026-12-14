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
    /// A `/` command: taking it does not settle a handoff the agent still owes.
    slash: bool,
    /// The agent took the message (from then on it has seen the question and owns this answer).
    accepted: bool,
    buf: String,
    last: Instant,
}

pub struct Recorder {
    history: Arc<History>,
    /// The conversation the dock shows: its finished replies are not marked unread. Held while
    /// the unread flag is written, so opening a chat and a reply ending never race.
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

    /// A turn starts on answer row `answer` (written by `plan_send`).
    pub fn begin_turn(&self, conv: &str, answer: i64, agent: AgentKind, slash: bool) {
        self.turns.lock().unwrap().insert(conv.to_string(), Rec { seq: answer, agent, slash, accepted: false, buf: String::new(), last: Instant::now() });
    }

    /// Write the buffered text; it is kept if the write fails (tried again later).
    fn flush(&self, conv: &str, r: &mut Rec) {
        if !r.buf.is_empty() && self.history.append_answer(conv, r.seq, &r.buf).is_ok() {
            r.buf.clear();
        }
        r.last = Instant::now();
    }

    /// Write every buffered text now (periodic tick, and before quitting).
    pub fn flush_all(&self) {
        let mut t = self.turns.lock().unwrap();
        for (conv, r) in t.iter_mut() {
            if !r.buf.is_empty() && self.history.append_answer(conv, r.seq, &r.buf).is_ok() {
                r.buf.clear();
            }
        }
    }

    /// Write one conversation's buffered text (before it is loaded for the dock).
    pub fn flush_conv(&self, conv: &str) {
        let mut t = self.turns.lock().unwrap();
        if let Some(r) = t.get_mut(conv) {
            if !r.buf.is_empty() && self.history.append_answer(conv, r.seq, &r.buf).is_ok() {
                r.buf.clear();
            }
        }
    }

    /// Mark the conversation `id` as the one shown (its replies are seen).
    pub fn open_conv(&self, id: Option<String>) -> Option<ConvSummary> {
        let mut open = self.open.lock().unwrap();
        *open = id.clone();
        let id = id?;
        let _ = self.history.set_unread(&id, false);
        self.history.summary(&id).ok().flatten()
    }

    /// Record one event; returns the conversation's list entry when it changed (turn ended).
    pub fn on_event(&self, ev: &AgentEvent, now: i64) -> Option<ConvSummary> {
        let conv = conv_of(ev).to_string();
        let mut turns = self.turns.lock().unwrap();
        match ev {
            AgentEvent::Accepted { .. } => {
                let r = turns.get_mut(&conv)?;
                r.accepted = true;
                // The agent has the question and owns this answer, whatever happens next.
                let _ = self.history.set_seen(&conv, r.agent, r.seq);
                if !r.slash {
                    let _ = self.history.clear_pending(&conv, r.agent);
                }
                None
            }
            AgentEvent::Session { agent, native_id, .. } => {
                let _ = self.history.set_session(&conv, *agent, native_id);
                if let Some(r) = turns.get(&conv).filter(|r| r.accepted && r.agent == *agent) {
                    let _ = self.history.set_seen(&conv, *agent, r.seq);
                }
                None
            }
            AgentEvent::Notice { code, .. } => {
                let turn = turns.get(&conv).map(|r| r.seq);
                if code == "context_moved" {
                    if let Some(r) = turns.get(&conv) {
                        let _ = self.history.drop_session(&conv, r.agent);
                    }
                }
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
                let open = self.open.lock().unwrap();
                let shown = open.as_deref() == Some(conv.as_str());
                let _ = self.history.finish_answer(&conv, r.seq, status, !shown, now);
                drop(open);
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
    /// The rows written for this send.
    pub question: i64,
    pub answer: i64,
    pub slash: bool,
}

/// Record the send (the question with its marked text `raw` and images, and an empty answer; one
/// transaction) and plan the prompt for `agent`: a new agent gets the history, a returning one
/// what it missed, a `/` command nothing (the handoff then waits for the next question). The
/// whole-history fallback for a failed resume is only built if it is needed.
#[allow(clippy::too_many_arguments)]
pub fn plan_send(h: &Arc<History>, conv: &str, folder: &str, choice: &ConvChoice, text: &str, raw: &str, images: &[PathBuf], now: i64) -> rusqlite::Result<Planned> {
    let agent = choice.agent;
    let slash = text.trim_start().starts_with('/');
    let had_history = h.exists(conv)?;
    let session = h.session(conv, agent)?;
    let pending = h.pending(conv, agent)?;
    // Where this agent's knowledge of the conversation ends (0: nothing).
    let since = match (&session, pending) {
        (Some((_, seen)), Some(p)) => (*seen).min(p),
        (Some((_, seen)), None) => *seen,
        (None, Some(p)) => p,
        (None, None) => 0,
    };
    let (question, answer) = h.begin_send(conv, folder, choice, raw, images, now)?;
    let resume = session.as_ref().map(|(id, _)| id.clone());
    let plain = |start: Start| Planned { text: text.to_string(), start, question, answer, slash };
    if !had_history {
        return Ok(plain(Start { resume, fallback: None }));
    }
    let missed = h.items_between(conv, since, question)?;
    if slash {
        if !missed.is_empty() {
            h.set_pending_if_absent(conv, agent, since)?;
        }
        return Ok(plain(Start { resume, fallback: None }));
    }
    let text_out = with_question(build(&missed, Mode::Full, DEFAULT_BUDGET, agent_name), text);
    let fallback = resume.as_ref().map(|_| {
        let (h, conv, text) = (h.clone(), conv.to_string(), text.to_string());
        Fallback(Arc::new(move || {
            // A read error gives no fallback: the turn fails rather than sending the bare question.
            let all = h.items_between(&conv, 0, question).ok()?;
            Some(Prompt::text(with_question(build(&all, Mode::Full, DEFAULT_BUDGET, agent_name), &text)))
        }))
    });
    Ok(Planned { text: text_out, start: Start { resume, fallback }, question, answer, slash })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentEvent, ErrorCode, ToolKind};
    use crate::history::{ConvChoice, MsgStatus};

    fn ch(agent: AgentKind) -> ConvChoice {
        ConvChoice { agent, model: Some("m".into()), effort: None }
    }
    fn hist() -> Arc<History> {
        Arc::new(History::open_in_memory().unwrap())
    }
    fn rec(h: &Arc<History>) -> Recorder {
        Recorder::new(h.clone(), Arc::new(std::sync::Mutex::new(None)))
    }
    fn delta(t: &str) -> AgentEvent {
        AgentEvent::TextDelta { conv_id: "c".into(), text: t.into() }
    }
    fn ev(e: &str) -> AgentEvent {
        match e {
            "accepted" => AgentEvent::Accepted { conv_id: "c".into() },
            "end" => AgentEvent::TurnEnd { conv_id: "c".into(), stop_reason: "end_turn".into() },
            _ => AgentEvent::Error { conv_id: "c".into(), code: ErrorCode::RequestFailed, hint: None },
        }
    }
    /// One send as the dock makes it: plan, record the turn, play the agent's events.
    fn send(h: &Arc<History>, r: &Recorder, agent: AgentKind, q: &str, events: &[AgentEvent]) -> Planned {
        let p = plan_send(h, "c", "/w", &ch(agent), q, q, &[], 1).unwrap();
        r.begin_turn("c", p.answer, agent, p.slash);
        for e in events {
            r.on_event(e, 2);
        }
        p
    }
    fn session(agent: AgentKind, id: &str) -> AgentEvent {
        AgentEvent::Session { conv_id: "c".into(), agent, native_id: id.into() }
    }

    #[test]
    fn recorder_writes_a_turn() {
        let h = hist();
        let r = rec(&h);
        let p = send(&h, &r, AgentKind::Codex, "q", &[
            session(AgentKind::Codex, "th-1"),
            ev("accepted"),
            delta("Hel"),
            AgentEvent::Tool { conv_id: "c".into(), call_id: "t1".into(), kind: ToolKind::Command, title: "ls".into() },
            AgentEvent::ToolDone { conv_id: "c".into(), call_id: "t1".into(), output: "a".into(), exit_code: Some(0), ok: true },
            delta("lo"),
        ]);
        let s = r.on_event(&ev("end"), 5).expect("list entry changed");
        assert!(!s.running && s.unread, "{s:?}");
        let c = h.load("c").unwrap().unwrap();
        assert_eq!(c.messages[1].text, "Hello");
        assert_eq!(c.messages[1].status, MsgStatus::Done);
        assert!(h.items("c").unwrap().iter().any(|i| i.title == "ls" && i.text == "a"));
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("th-1".into(), p.answer)));
    }

    #[test]
    fn recorder_keeps_partial_text() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("h.sqlite");
        {
            let h = Arc::new(History::open(&path).unwrap());
            let r = rec(&h);
            send(&h, &r, AgentKind::Claude, "q", &[ev("accepted"), delta("partial "), delta("answer")]);
            r.flush_all();
        }
        let h = History::open(&path).unwrap();
        let c = h.load("c").unwrap().unwrap();
        assert_eq!(c.messages[1].text, "partial answer");
        assert_eq!(c.messages[1].status, MsgStatus::Interrupted);
        assert!(!c.running);
    }

    #[test]
    fn unread_only_when_not_open() {
        let h = hist();
        let r = rec(&h);
        *r.open.lock().unwrap() = Some("c".into());
        send(&h, &r, AgentKind::Codex, "q", &[]);
        let s = r.on_event(&ev("error"), 3).unwrap();
        assert!(!s.unread);
        assert_eq!(h.load("c").unwrap().unwrap().messages[1].status, MsgStatus::Error);
    }

    #[test]
    fn context_moved_restarts_what_the_agent_has_seen() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q1", &[session(AgentKind::Codex, "old"), ev("accepted"), ev("end")]);
        let p = send(&h, &r, AgentKind::Codex, "q2", &[AgentEvent::Notice { conv_id: "c".into(), code: "context_moved".into() }, session(AgentKind::Codex, "new")]);
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("new".into(), 0)), "nothing seen in the fresh session yet");
        r.on_event(&ev("accepted"), 3);
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("new".into(), p.answer)));
    }

    #[test]
    fn first_send_has_no_handoff() {
        let h = hist();
        let p = plan_send(&h, "c", "/w", &ch(AgentKind::Codex), "hello", "hello", &[], 2).unwrap();
        assert_eq!(p.text, "hello");
        assert_eq!(p.start, Start::default());
        assert_eq!(h.load("c").unwrap().unwrap().messages[0].text, "hello");
    }

    #[test]
    fn switched_agent_gets_full_handoff() {
        let h = hist();
        let r = rec(&h);
        let p = send(&h, &r, AgentKind::Codex, "what is in /tmp?", &[session(AgentKind::Codex, "th-1"), ev("accepted")]);
        r.on_event(&AgentEvent::Tool { conv_id: "c".into(), call_id: "t".into(), kind: ToolKind::Command, title: "echo edgemate-42".into() }, 2);
        r.on_event(&AgentEvent::ToolDone { conv_id: "c".into(), call_id: "t".into(), output: "OUT-ONLY-7".into(), exit_code: Some(0), ok: true }, 2);
        r.on_event(&ev("end"), 2);
        let _ = p;
        let q = send(&h, &r, AgentKind::Claude, "what did it print?", &[]);
        assert!(q.text.contains("OUT-ONLY-7") && q.text.ends_with("what did it print?"), "{}", q.text);
        assert_eq!(q.start.resume, None);
    }

    #[test]
    fn returning_agent_gets_missed_items() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "SEEN-Q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), delta("SEEN-A"), ev("end")]);
        send(&h, &r, AgentKind::Claude, "MISSED-Q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), delta("MISSED-A"), ev("end")]);
        let p = send(&h, &r, AgentKind::Codex, "back", &[]);
        assert!(p.text.contains("MISSED-Q") && p.text.contains("MISSED-A"), "{}", p.text);
        assert!(!p.text.contains("SEEN-Q") && !p.text.contains("SEEN-A"), "{}", p.text);
        assert_eq!(p.start.resume.as_deref(), Some("th-1"));
        let fb = (p.start.fallback.expect("fallback with the whole history").0)().unwrap();
        assert!(fb.text.contains("SEEN-Q") && fb.text.contains("MISSED-A") && fb.text.ends_with("back"));
        assert!(!fb.text.contains("[User; question]\nback"), "the question itself is not history");
    }

    #[test]
    fn slash_command_keeps_the_handoff_for_the_next_question() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "CODEX-WORK", &[session(AgentKind::Codex, "th-1"), ev("accepted"), delta("done"), ev("end")]);
        let s = send(&h, &r, AgentKind::Claude, "/review", &[session(AgentKind::Claude, "s-1"), ev("accepted"), delta("review"), ev("end")]);
        assert_eq!(s.text, "/review", "a command is sent alone");
        send(&h, &r, AgentKind::Claude, "/cost", &[ev("accepted"), ev("end")]);
        let p = send(&h, &r, AgentKind::Claude, "next question", &[ev("accepted"), ev("end")]);
        assert!(p.text.contains("CODEX-WORK"), "{}", p.text);
        let p2 = send(&h, &r, AgentKind::Claude, "after that", &[]);
        assert!(!p2.text.contains("CODEX-WORK"), "delivered once: {}", p2.text);
    }

    #[test]
    fn a_question_the_agent_never_took_is_not_seen() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "Q1", &[session(AgentKind::Codex, "th-1"), ev("accepted"), ev("end")]);
        send(&h, &r, AgentKind::Claude, "CLAUDE-Q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), delta("CLAUDE-A"), ev("end")]);
        send(&h, &r, AgentKind::Codex, "REFUSED-Q", &[ev("error")]); // e.g. model setup failed before dispatch
        let p = send(&h, &r, AgentKind::Codex, "again", &[]);
        assert!(p.text.contains("CLAUDE-A") && p.text.contains("REFUSED-Q"), "{}", p.text);
    }

    #[test]
    fn an_accepted_answer_is_seen_even_if_the_app_dies() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "OWN-Q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), delta("OWN-PARTIAL")]);
        r.flush_all(); // the app is killed here; the turn never ends
        let r2 = rec(&h);
        let p = send(&h, &r2, AgentKind::Codex, "next", &[]);
        assert!(!p.text.contains("OWN-Q") && !p.text.contains("OWN-PARTIAL"), "{}", p.text);
    }

    #[test]
    fn the_transcript_keeps_the_marked_text() {
        let h = hist();
        let raw = "see [Image #1\u{200b}]";
        let p = plan_send(&h, "c", "/w", &ch(AgentKind::Codex), "see [Image #1]", raw, &[PathBuf::from("/d/a.png")], 2).unwrap();
        assert_eq!(p.text, "see [Image #1]");
        let m = &h.load("c").unwrap().unwrap().messages[0];
        assert_eq!(m.text, raw);
        assert_eq!(m.images, vec!["/d/a.png".to_string()]);
    }
}
