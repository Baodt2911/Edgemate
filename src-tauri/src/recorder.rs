//! Writes agent events into the history (so chats running in the background are kept), and plans
//! what a send gives the agent: the question, with the handoff of what it has not seen.
use crate::agent::manager::{Fallback, Start};
use crate::agent::telemetry::{ContextSample, Telemetry, TelemetryMsg};
use crate::agent::{AgentEvent, Prompt};
use crate::config::AgentKind;
use crate::context::ContextState;
use crate::handoff::{build, with_question, Mode, DEFAULT_BUDGET};
use crate::history::{ConvChoice, ConvSummary, Conversation, History, MsgStatus, Place};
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
    /// The native session this turn runs in (from its Session event).
    native: Option<String>,
    /// The old session was lost: what the user is told waits until the fresh start is known.
    lost: bool,
    buf: String,
    last: Instant,
    /// How much of the answer there is, saved or not: its text in UTF-16 units and its tool calls.
    /// A message sent into the turn is shown at that place.
    units: i64,
    calls: std::collections::HashSet<String>,
    said: Said,
}

/// What the agent said since its last tool call (its conclusion, not the steps on the way), for
/// the desktop notification. Only the beginning is kept.
#[derive(Default)]
struct Said {
    text: String,
    /// A tool ran since: the next words start anew.
    stale: bool,
}

impl Said {
    /// Bytes kept: far more than a notification shows, whatever Markdown takes away.
    const MAX: usize = 4096;

    fn add(&mut self, text: &str) {
        if self.stale {
            if text.trim().is_empty() {
                return; // the gap between two blocks: nothing is said yet
            }
            self.text.clear();
            self.stale = false;
        }
        let mut room = Self::MAX.saturating_sub(self.text.len()).min(text.len());
        while !text.is_char_boundary(room) {
            room -= 1;
        }
        self.text.push_str(&text[..room]);
    }
}

/// One write of a chat's history. A chat's writes land in the order they were made: one that
/// fails is kept, with every later write of that chat behind it, and tried again on every tick.
#[derive(Clone, Debug)]
enum Op {
    Session { agent: AgentKind, native: String },
    /// The agent took answer `seq` in session `native`.
    Accept { agent: AgentKind, seq: i64, native: String, settles: bool },
    Tool { seq: i64, call_id: String, kind: crate::agent::ToolKind, title: String },
    ToolDone { seq: i64, call_id: String, output: String, exit_code: Option<i32>, ok: bool },
    Notice { code: String, at: i64, turn: Option<i64> },
    /// A message the user sent during answer `turn`.
    Steer { text: String, images: Vec<std::path::PathBuf>, turn: i64, place: Place, id: Option<String>, at: i64 },
    /// The agent's session was lost: it owes everything before `until` (one write).
    Reset { agent: AgentKind, until: i64 },
    /// A context reading of the session (kept until its row exists when it has none yet).
    Context { agent: AgentKind, sample: ContextSample, at: i64 },
    /// The compaction mark of the session is set or cleared.
    Compacted { agent: AgentKind, on: bool, at: i64 },
    /// A turn's end: its last text, status, the time it ended and whether it was read then.
    Finish { seq: i64, text: String, status: MsgStatus, at: i64, unread: bool },
}

pub struct Recorder {
    history: Arc<History>,
    /// The conversation the dock shows: its finished replies are not marked unread. Held while
    /// the unread flag is decided, so opening a chat and a reply ending never race.
    pub open: Arc<Mutex<Option<String>>>,
    turns: Mutex<HashMap<String, Rec>>,
    /// Writes that failed, by chat and in order (with every later write of that chat).
    queue: Mutex<Vec<(String, Op)>>,
    /// Chats the dock was told have unsaved writes (told again once they are saved).
    unsaved: Mutex<std::collections::HashSet<String>>,
    /// Notices for the dock (taken by the observer and the flusher).
    live: Mutex<Vec<AgentEvent>>,
    /// Context readings that arrived before their session row, kept until it exists.
    held_ctx: Mutex<HashMap<(String, AgentKind), Held>>,
    /// Context states the dock must be told about (a reset, a cleared compaction mark).
    ctx_out: Mutex<Vec<ContextState>>,
}

/// A context reading waiting for its session row.
struct Held {
    sample: Option<ContextSample>,
    compacted: bool,
    at: i64,
}

impl Held {
    fn state(&self, conv: &str, agent: AgentKind) -> ContextState {
        let mut st = ContextState::empty(conv.to_string(), agent);
        if let Some(s) = &self.sample {
            st.used = s.used;
            st.window = s.window.unwrap_or(0);
            st.compact_threshold = s.compact_threshold;
        }
        st.compacted = self.compacted;
        st.at = self.at;
        st
    }
}

fn conv_of(ev: &AgentEvent) -> &str {
    match ev {
        AgentEvent::TextDelta { conv_id, .. }
        | AgentEvent::Thinking { conv_id }
        | AgentEvent::AutoTurn { conv_id, .. }
        | AgentEvent::Approval { conv_id, .. }
        | AgentEvent::ApprovalDone { conv_id, .. }
        | AgentEvent::Plan { conv_id, .. }
        | AgentEvent::Status { conv_id, .. }
        | AgentEvent::Task { conv_id, .. }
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
        Self { history, open, turns: Mutex::new(HashMap::new()), queue: Mutex::new(vec![]), unsaved: Mutex::new(Default::default()), live: Mutex::new(vec![]), held_ctx: Mutex::new(HashMap::new()), ctx_out: Mutex::new(vec![]) }
    }

    /// A turn starts on answer row `answer` (written by `plan_send`), in session `native` when
    /// it resumes one.
    /// Whether a turn of this chat is open (its end not seen yet).
    pub fn has_turn(&self, conv: &str) -> bool {
        self.turns.lock().unwrap().contains_key(conv)
    }

    /// What the open turn's agent said last (None: no turn is open).
    pub fn said(&self, conv: &str) -> Option<String> {
        self.turns.lock().unwrap().get(conv).map(|r| r.said.text.clone())
    }

    /// The agent started a turn by itself: a new answer (no question) by `agent`, marked by a
    /// notice, recorded like any turn from here. None when the chat is not in the history.
    pub fn begin_auto_turn(&self, conv: &str, agent: AgentKind, now: i64) -> Option<i64> {
        if self.turns.lock().unwrap().contains_key(conv) {
            return None; // a turn of this chat is still open: its events go there
        }
        let choice = self.history.choice(conv).ok().flatten()?;
        // The answer is the agent's that gives it, also when the chat was switched to another one
        // meanwhile (the choice's model and level then belong to that other agent).
        let by = if choice.agent == agent { choice } else { ConvChoice { agent, model: None, effort: None } };
        let seq = self.history.begin_answer(conv, &by, now).ok()?;
        self.turns.lock().unwrap().insert(conv.to_string(), Rec { seq, agent, slash: false, accepted: true, native: None, lost: false, buf: String::new(), last: Instant::now(), units: 0, calls: Default::default(), said: Said::default() });
        self.notice(conv, "background_turn", now, Some(seq));
        Some(seq)
    }

    /// The running answer and how much of it there is now (None: no turn runs).
    pub fn place(&self, conv: &str) -> Option<(i64, Place)> {
        self.turns.lock().unwrap().get(conv).map(|r| (r.seq, Place(r.units, r.calls.len() as i64)))
    }

    /// The user sent `text` into the running turn ("send now") when the answer was at `sent_at`
    /// (see `place`): recorded after its question, with that place. False when the chat has no answer.
    pub fn steer(&self, conv: &str, text: &str, images: &[std::path::PathBuf], sent_at: Option<(i64, Place)>, id: Option<&str>, now: i64) -> bool {
        // With no turn open it goes with the latest answer, after all of it.
        let Some((turn, place)) = sent_at.or_else(|| self.history.last_answer(conv).ok().flatten().map(|a| (a, Place::END))) else { return false };
        self.submit(conv, Op::Steer { text: text.to_string(), images: images.to_vec(), turn, place, id: id.map(String::from), at: now });
        true
    }

    pub fn begin_turn(&self, conv: &str, answer: i64, agent: AgentKind, slash: bool, native: Option<String>) {
        self.clear_compacted(conv, agent);
        self.turns.lock().unwrap().insert(conv.to_string(), Rec { seq: answer, agent, slash, accepted: false, native, lost: false, buf: String::new(), last: Instant::now(), units: 0, calls: Default::default(), said: Said::default() });
    }

    /// The compaction mark lasts until the next turn begins; the dock is told when it clears.
    fn clear_compacted(&self, conv: &str, agent: AgentKind) {
        let key = (conv.to_string(), agent);
        let mut told = None;
        let mut write = false;
        if let Some(h) = self.held_ctx.lock().unwrap().get_mut(&key) {
            if std::mem::take(&mut h.compacted) {
                told = Some(h.state(conv, agent));
            }
        }
        if told.is_none() {
            if let Ok(Some(mut st)) = self.history.context(conv, agent) {
                if st.compacted {
                    st.compacted = false;
                    told = Some(st);
                    write = true;
                }
            }
        }
        if write {
            // After the chat's earlier writes, like every other write of the session.
            self.submit(conv, Op::Compacted { agent, on: false, at: 0 });
        }
        if let Some(st) = told {
            self.ctx_out.lock().unwrap().push(st);
        }
    }

    /// An agent's telemetry: context and compaction are written with the session (or held until
    /// it exists), in order with the chat's other writes, and the new state returned for the dock.
    /// Rate limits are not the recorder's.
    pub fn on_telemetry(&self, m: &TelemetryMsg, now: i64) -> Option<ContextState> {
        let key = (m.conv_id.clone(), m.agent);
        match &m.item {
            Telemetry::Context(s) => {
                let wrote = self.submit(&m.conv_id, Op::Context { agent: m.agent, sample: s.clone(), at: now });
                if wrote {
                    if let Some(h) = self.held_ctx.lock().unwrap().get(&key) {
                        return Some(h.state(&m.conv_id, m.agent));
                    }
                    if let Ok(Some(st)) = self.history.context(&m.conv_id, m.agent) {
                        return Some(st);
                    }
                }
                // Not saved (yet): the dock still gets the reading.
                let compacted = self.held_ctx.lock().unwrap().get(&key).map(|h| h.compacted).or_else(|| self.history.context(&m.conv_id, m.agent).ok().flatten().map(|c| c.compacted)).unwrap_or(false);
                Some(Held { sample: Some(s.clone()), compacted, at: now }.state(&m.conv_id, m.agent))
            }
            Telemetry::Compacted => {
                self.submit(&m.conv_id, Op::Compacted { agent: m.agent, on: true, at: now });
                if let Some(h) = self.held_ctx.lock().unwrap().get(&key) {
                    return Some(h.state(&m.conv_id, m.agent));
                }
                // The numbers known so far with the mark on; none known: nothing to show (never a blank ring).
                let mut st = self.history.context(&m.conv_id, m.agent).ok().flatten()?;
                st.compacted = true;
                Some(st)
            }
            Telemetry::RateLimit(_) | Telemetry::Idle(_) => None,
        }
    }

    /// Writes the held readings of sessions whose row exists now.
    fn write_held_ctx(&self, conv: &str, agent: AgentKind) {
        let mut held = self.held_ctx.lock().unwrap();
        let key = (conv.to_string(), agent);
        let Some(h) = held.get(&key) else { return };
        let ok = match &h.sample {
            Some(s) => self.history.set_context(conv, agent, s, h.compacted, h.at) == Ok(true),
            None => self.history.context(conv, agent).ok().flatten().is_some() && self.history.set_compacted(conv, agent, h.compacted).is_ok(),
        };
        if ok {
            held.remove(&key);
        }
    }

    /// Context states changed by the recorder itself since the last call.
    pub fn take_context(&self) -> Vec<ContextState> {
        std::mem::take(&mut *self.ctx_out.lock().unwrap())
    }

    fn live_notice(&self, conv: &str, code: &str) {
        self.live.lock().unwrap().push(AgentEvent::Notice { conv_id: conv.to_string(), code: code.to_string() });
    }

    /// Write the buffered text; it is kept if the write fails (tried again later).
    fn flush(&self, conv: &str, r: &mut Rec) {
        if !r.buf.is_empty() && self.history.append_answer(conv, r.seq, &r.buf).is_ok() {
            r.buf.clear();
        }
        r.last = Instant::now();
    }

    /// Write every buffered text now and retry the writes that failed (periodic tick, and
    /// before quitting). Returns the list entries those retries changed.
    pub fn flush_all(&self) -> Vec<ConvSummary> {
        {
            let mut t = self.turns.lock().unwrap();
            for (conv, r) in t.iter_mut() {
                if !r.buf.is_empty() && self.history.append_answer(conv, r.seq, &r.buf).is_ok() {
                    r.buf.clear();
                }
            }
        }
        self.retry(|_| true)
    }

    fn write(&self, conv: &str, op: &Op) -> bool {
        let h = &self.history;
        match op {
            Op::Session { agent, native } => {
                let ok = h.set_session(conv, *agent, native).is_ok();
                if ok {
                    self.write_held_ctx(conv, *agent);
                }
                ok
            }
            Op::Accept { agent, seq, native, settles } => h.accept(conv, *agent, *seq, native, *settles).is_ok(),
            Op::Tool { seq, call_id, kind, title } => h.add_tool(conv, *seq, call_id, *kind, title).is_ok(),
            Op::ToolDone { seq, call_id, output, exit_code, ok } => h.finish_tool(conv, *seq, call_id, output, *exit_code, *ok).is_ok(),
            Op::Notice { code, at, turn } => h.add_notice(conv, code, None, *at, *turn).is_ok(),
            Op::Steer { text, images, turn, place, id, at } => h.add_user_in_turn(conv, text, images, *turn, *place, id.as_deref(), *at).is_ok(),
            Op::Context { agent, sample, at } => {
                let key = (conv.to_string(), *agent);
                let mut held = self.held_ctx.lock().unwrap();
                let compacted = match held.get(&key) {
                    Some(x) => x.compacted,
                    None => match h.context(conv, *agent) {
                        Ok(c) => c.is_some_and(|c| c.compacted),
                        Err(_) => return false,
                    },
                };
                match h.set_context(conv, *agent, sample, compacted, *at) {
                    Ok(true) => {
                        held.remove(&key);
                        true
                    }
                    // No session row yet: kept until `Session` writes it.
                    Ok(false) => {
                        held.insert(key, Held { sample: Some(sample.clone()), compacted, at: *at });
                        true
                    }
                    Err(_) => false,
                }
            }
            Op::Compacted { agent, on, at } => {
                let key = (conv.to_string(), *agent);
                let mut held = self.held_ctx.lock().unwrap();
                if let Some(x) = held.get_mut(&key) {
                    x.compacted = *on;
                    return true;
                }
                match h.context(conv, *agent) {
                    Err(_) => false,
                    Ok(Some(_)) => h.set_compacted(conv, *agent, *on).is_ok(),
                    Ok(None) => {
                        if *on {
                            held.insert(key, Held { sample: None, compacted: true, at: *at });
                        }
                        true
                    }
                }
            }
            Op::Reset { agent, until } => {
                let ok = h.reset_session(conv, *agent, *until).is_ok();
                if ok {
                    self.held_ctx.lock().unwrap().remove(&(conv.to_string(), *agent));
                    self.ctx_out.lock().unwrap().push(ContextState::empty(conv.to_string(), *agent));
                }
                ok
            }
            Op::Finish { seq, text, status, at, unread } => h.finish_with_text(conv, *seq, text, *status, *unread, *at).is_ok(),
        }
    }

    /// Write now, or keep it behind the chat's earlier writes still waiting (the dock is told
    /// once that the chat has unsaved writes).
    fn submit(&self, conv: &str, op: Op) -> bool {
        let mut q = self.queue.lock().unwrap();
        if !q.iter().any(|(c, _)| c == conv) && self.write(conv, &op) {
            return true;
        }
        if let Op::Finish { seq, unread, .. } = &op {
            self.history.end_waits(conv, *seq, *unread);
        }
        q.push((conv.to_string(), op));
        drop(q);
        if self.unsaved.lock().unwrap().insert(conv.to_string()) {
            self.live_notice(conv, "history_unsaved");
        }
        false
    }

    /// Notices decided since the last call (the observer sends them to the dock).
    pub fn take_live(&self) -> Vec<AgentEvent> {
        std::mem::take(&mut *self.live.lock().unwrap())
    }

    /// Retry the waiting writes of the chats matching `which`, each chat in order (stopping at
    /// its first failure). Returns the list entries of the chats whose end was written.
    fn retry(&self, which: impl Fn(&str) -> bool) -> Vec<ConvSummary> {
        let mut changed = vec![];
        let mut q = self.queue.lock().unwrap();
        let mut stuck: std::collections::HashSet<String> = Default::default();
        let mut kept = vec![];
        for (conv, op) in std::mem::take(&mut *q) {
            if !which(&conv) || stuck.contains(&conv) || !self.write(&conv, &op) {
                stuck.insert(conv.clone());
                kept.push((conv, op));
            } else if matches!(op, Op::Finish { .. }) {
                changed.extend(self.history.summary(&conv).ok().flatten());
            }
        }
        *q = kept;
        let mut unsaved = self.unsaved.lock().unwrap();
        let done: Vec<String> = unsaved.iter().filter(|c| !q.iter().any(|(x, _)| x == *c)).cloned().collect();
        drop(q);
        for c in done {
            unsaved.remove(&c);
            self.live_notice(&c, "history_saved");
        }
        changed
    }

    /// Every write of this chat is saved (retried now if one was not): a follow-up plans from it.
    /// `changed` gets the list entry of each end written now, whatever is still unsaved.
    pub fn settle(&self, conv: &str, changed: impl FnMut(ConvSummary)) -> bool {
        self.retry(|c| c == conv).into_iter().for_each(changed);
        !self.queue.lock().unwrap().iter().any(|(c, _)| c == conv)
    }

    /// Writes still unsaved (checked at Quit).
    pub fn unsaved(&self) -> usize {
        self.queue.lock().unwrap().len()
    }

    /// The answer of a call whose start still waits to be written (the latest one using that id).
    fn queued_call(&self, conv: &str, id: &str) -> Option<i64> {
        self.queue.lock().unwrap().iter().rev().find_map(|(c, op)| match op {
            Op::Tool { seq, call_id, .. } if c == conv && call_id == id => Some(*seq),
            _ => None,
        })
    }

    /// Which call `id` is for the dock (see `History::call_place`), saved or still waiting.
    pub fn call_place(&self, conv: &str, id: &str) -> Option<(i64, i64)> {
        if self.queued_call(conv, id).is_none() {
            return self.history.call_place(conv, id).ok().flatten();
        }
        let c = self.load(conv)?;
        let answers = c.messages.iter().filter(|m| m.role == crate::history::Role::Assistant).enumerate();
        answers.filter_map(|(n, m)| m.tools.iter().position(|t| t.call_id == id).map(|k| (n as i64, k as i64))).last()
    }

    /// A deleted chat: nothing of it is written any more (its id may be used again).
    pub fn forget(&self, conv: &str) {
        self.queue.lock().unwrap().retain(|(c, _)| c != conv);
        self.unsaved.lock().unwrap().remove(conv);
        self.turns.lock().unwrap().remove(conv);
        self.held_ctx.lock().unwrap().retain(|(c, _), _| c != conv);
    }

    /// A notice in the transcript, and for the dock now.
    fn notice(&self, conv: &str, code: &str, now: i64, turn: Option<i64>) {
        self.submit(conv, Op::Notice { code: code.to_string(), at: now, turn });
        self.live_notice(conv, code);
    }

    /// Write a turn's end (text, status, unread) in one go, after the chat's earlier writes.
    fn finish(&self, conv: String, r: Rec, status: MsgStatus, now: i64) -> Option<ConvSummary> {
        let open = self.open.lock().unwrap();
        let unread = open.as_deref() != Some(conv.as_str());
        self.submit(&conv, Op::Finish { seq: r.seq, text: r.buf, status, at: now, unread });
        drop(open);
        // Saved or not, the answer ended: the lists hear of it now.
        self.history.summary(&conv).ok().flatten()
    }

    /// The list entry of a chat now.
    pub fn summary(&self, conv: &str) -> Option<ConvSummary> {
        self.history.summary(conv).ok().flatten()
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

    /// A chat as the dock shows it: what is saved, with what is still waiting to be written on
    /// top (an answer whose end could not be written is shown as it ended, marked unsaved).
    pub fn load(&self, conv: &str) -> Option<Conversation> {
        self.flush_conv(conv);
        let mut c = self.history.load(conv).ok().flatten()?;
        let at = |c: &Conversation, seq: i64| c.messages.iter().position(|m| m.seq == seq);
        if let Some(r) = self.turns.lock().unwrap().get(conv) {
            if let Some(i) = at(&c, r.seq) {
                c.messages[i].text.push_str(&r.buf);
            }
        }
        let q = self.queue.lock().unwrap();
        for (_, op) in q.iter().filter(|(x, _)| x == conv) {
            c.unsaved = true;
            match op {
                Op::Finish { seq, text, status, at: ended, .. } => {
                    if let Some(i) = at(&c, *seq) {
                        c.messages[i].text.push_str(text);
                        c.messages[i].status = *status;
                        c.messages[i].elapsed_ms = Some((*ended - c.messages[i].started_at).max(0));
                    }
                }
                Op::Tool { seq, call_id, kind, title } => {
                    if let Some(i) = at(&c, *seq) {
                        // Like the history's upsert: a relabel keeps the call's place and its result.
                        let title = crate::history::bound_title(title);
                        match c.messages[i].tools.iter_mut().find(|t| t.call_id == *call_id) {
                            Some(t) => {
                                t.kind = *kind;
                                t.title = title;
                            }
                            None => c.messages[i].tools.push(crate::history::ToolSummary { call_id: call_id.clone(), kind: *kind, title, output: String::new(), cut: false, exit_code: None, ok: None }),
                        }
                    }
                }
                Op::Steer { text, images, turn, place, id, .. } => {
                    // Kept right before its answer, as the history will have it.
                    let at_answer = at(&c, *turn).unwrap_or(c.messages.len());
                    let m = crate::history::StoredMessage { seq: -1, role: crate::history::Role::User, text: text.clone(), agent: None, model: None, status: MsgStatus::Done, images: images.iter().map(|p| p.display().to_string()).collect(), tools: vec![], elapsed_ms: None, started_at: 0, at: Some(*place), send_id: id.clone() };
                    c.messages.insert(at_answer, m);
                }
                Op::Notice { code, at: when, turn } => {
                    let place = turn.and_then(|t| at(&c, t)).unwrap_or(c.messages.len());
                    let m = crate::history::StoredMessage { seq: -1, role: crate::history::Role::Notice, text: code.clone(), agent: None, model: None, status: MsgStatus::Done, images: vec![], tools: vec![], elapsed_ms: None, started_at: *when, at: None, send_id: None };
                    c.messages.insert(place, m);
                }
                Op::ToolDone { seq, call_id, output, exit_code, ok } => {
                    if let Some(i) = at(&c, *seq) {
                        let (o, cut) = crate::history::bound_output(output);
                        match c.messages[i].tools.iter_mut().find(|t| t.call_id == *call_id) {
                            Some(t) => {
                                t.output = o;
                                t.cut = cut;
                                t.exit_code = *exit_code;
                                t.ok = Some(*ok);
                            }
                            // Kept, as the history keeps a result whose start it never saw.
                            None => c.messages[i].tools.push(crate::history::ToolSummary { call_id: call_id.clone(), kind: crate::agent::ToolKind::Other, title: String::new(), output: o, cut, exit_code: *exit_code, ok: Some(*ok) }),
                        }
                    }
                }
                _ => {}
            }
        }
        drop(q);
        c.running = c.messages.iter().any(|m| m.status == MsgStatus::Running);
        Some(c)
    }

    /// Mark the conversation `id` as the one shown (its replies are seen, also those still
    /// waiting to be written).
    pub fn open_conv(&self, id: Option<String>) -> Option<ConvSummary> {
        let mut open = self.open.lock().unwrap();
        *open = id.clone();
        let id = id?;
        for (c, op) in self.queue.lock().unwrap().iter_mut() {
            if let (true, Op::Finish { unread, .. }) = (*c == id, op) {
                *unread = false;
            }
        }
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
                // The agent has the question and owns this answer, whatever happens next: what it has
                // seen moves up and (for a question that carried the handoff) nothing is owed. Only
                // for the session it runs in (written when that becomes known).
                let acc = r.native.clone().map(|native| Op::Accept { agent: r.agent, seq: r.seq, native, settles: !r.slash });
                let lost = std::mem::take(&mut r.lost).then_some((r.slash, r.seq));
                drop(turns);
                if let Some((slash, seq)) = lost {
                    // Now it is known what the fresh session got.
                    self.notice(&conv, if slash { "context_pending" } else { "context_moved" }, now, Some(seq));
                }
                if let Some(acc) = acc {
                    self.submit(&conv, acc);
                }
                None
            }
            AgentEvent::Session { agent, native_id, .. } => {
                let accepted = turns.get_mut(&conv).filter(|r| r.agent == *agent).map(|r| {
                    r.native = Some(native_id.clone());
                    (r.accepted, r.seq, r.slash)
                });
                drop(turns);
                self.submit(&conv, Op::Session { agent: *agent, native: native_id.clone() });
                if let Some((true, seq, slash)) = accepted {
                    self.submit(&conv, Op::Accept { agent: *agent, seq, native: native_id.clone(), settles: !slash });
                }
                None
            }
            AgentEvent::Notice { code, .. } => {
                let turn = turns.get(&conv).map(|r| r.seq);
                if code == "context_moved" {
                    if let Some(r) = turns.get_mut(&conv) {
                        // The old session is gone: until a fresh one takes a question, the agent owes
                        // everything before this turn. The user is told once that is known.
                        let reset = Op::Reset { agent: r.agent, until: r.seq - 1 };
                        r.native = None;
                        r.lost = true;
                        drop(turns);
                        self.submit(&conv, reset);
                        return None;
                    }
                }
                drop(turns);
                self.notice(&conv, code, now, turn);
                None
            }
            AgentEvent::TextDelta { text, .. } => {
                let r = turns.get_mut(&conv)?;
                r.buf.push_str(text);
                r.said.add(text);
                r.units += text.encode_utf16().count() as i64;
                if r.last.elapsed() >= FLUSH_EVERY {
                    self.flush(&conv, r);
                }
                None
            }
            AgentEvent::Tool { call_id, kind, title, .. } => {
                let r = turns.get_mut(&conv)?;
                r.calls.insert(call_id.clone());
                r.said.stale = true;
                let op = Op::Tool { seq: r.seq, call_id: call_id.clone(), kind: *kind, title: title.clone() };
                drop(turns);
                self.submit(&conv, op);
                None
            }
            AgentEvent::ToolDone { call_id, output, exit_code, ok, .. } => {
                // A late result (its turn ended) goes to the answer that made the call.
                let current = turns.get(&conv).map(|r| r.seq);
                let owner = self.queued_call(&conv, call_id).or_else(|| self.history.tool_owner(&conv, call_id).ok().flatten());
                let seq = match (owner, current) {
                    (Some(o), Some(c)) if o != c => o,
                    (_, Some(c)) => c,
                    (Some(o), None) => o,
                    (None, None) => return None,
                };
                // A result whose start was never seen is a call of its own.
                if let Some(r) = turns.get_mut(&conv).filter(|r| r.seq == seq) {
                    r.calls.insert(call_id.clone());
                }
                let op = Op::ToolDone { seq, call_id: call_id.clone(), output: output.clone(), exit_code: *exit_code, ok: *ok };
                drop(turns);
                self.submit(&conv, op);
                None
            }
            // Reasoning is shown while it happens and not kept.
            // Permission requests are live only: never written to the history (nor handed off).
            AgentEvent::Thinking { .. } | AgentEvent::Task { .. } | AgentEvent::AutoTurn { .. } | AgentEvent::Plan { .. } | AgentEvent::Status { .. } | AgentEvent::Approval { .. } | AgentEvent::ApprovalDone { .. } => None,
            AgentEvent::TurnEnd { .. } | AgentEvent::Error { .. } => {
                let r = turns.remove(&conv)?;
                drop(turns);
                if r.lost {
                    // The fresh session never took the question: the earlier chat goes with the next one.
                    self.notice(&conv, "context_unsent", now, Some(r.seq));
                }
                let status = if matches!(ev, AgentEvent::TurnEnd { .. }) { MsgStatus::Done } else { MsgStatus::Error };
                self.finish(conv, r, status, now)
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
    let slash = text.trim_start().starts_with('/');
    let p = h.begin_send_plan(conv, folder, choice, raw, images, now, slash)?;
    let (question, answer) = (p.question, p.answer);
    let resume = p.session.as_ref().map(|(id, _)| id.clone());
    let plain = |start: Start| Planned { text: text.to_string(), start, question, answer, slash };
    if !p.had_history || slash {
        return Ok(plain(Start { resume, fallback: None }));
    }
    let text_out = with_question(build(&p.missed, Mode::Full, DEFAULT_BUDGET, agent_name), text);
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
    use crate::agent::telemetry::{ContextSample, RateSource, Telemetry, TelemetryMsg};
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
        r.begin_turn("c", p.answer, agent, p.slash, p.start.resume.clone());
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
    fn what_was_said_last_is_known_until_the_turn_ends() {
        let mut s = Said::default();
        s.add("Let me look.");
        s.stale = true;
        s.add("\n\n");
        assert_eq!(s.text, "Let me look.", "a gap says nothing");
        s.add("Fixed");
        s.add(" it.");
        assert_eq!(s.text, "Fixed it.");
        s.add(&"ề".repeat(3000));
        assert!(s.text.len() <= Said::MAX && s.text.ends_with('ề'));

        // A real turn: the words after its last tool call, until its end.
        let h = hist();
        let r = rec(&h);
        assert_eq!(r.said("c"), None, "no turn");
        let tool = AgentEvent::Tool { conv_id: "c".into(), call_id: "t".into(), kind: crate::agent::ToolKind::Command, title: "ls".into() };
        send(&h, &r, AgentKind::Codex, "q", &[delta("Looking."), tool, delta("All good.")]);
        assert_eq!(r.said("c").as_deref(), Some("All good."));
        r.on_event(&ev("end"), 3);
        assert_eq!(r.said("c"), None, "ended");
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
    fn a_late_result_goes_to_the_answer_that_made_the_call() {
        let h = hist();
        let r = rec(&h);
        let tool = AgentEvent::Tool { conv_id: "c".into(), call_id: "slow".into(), kind: ToolKind::Command, title: "sleep 12".into() };
        send(&h, &r, AgentKind::Agy, "q1", &[session(AgentKind::Agy, "s"), ev("accepted"), tool, ev("end")]);
        let done = || AgentEvent::ToolDone { conv_id: "c".into(), call_id: "slow".into(), output: "FG_DONE".into(), exit_code: None, ok: true };
        // After the turn, and again (a repeat) while the next one runs.
        r.on_event(&done(), 5);
        send(&h, &r, AgentKind::Agy, "q2", &[ev("accepted")]);
        r.on_event(&done(), 6);
        r.on_event(&ev("end"), 7);
        let c = h.load("c").unwrap().unwrap();
        assert_eq!(c.messages[1].tools.len(), 1);
        assert_eq!((c.messages[1].tools[0].output.as_str(), c.messages[1].tools[0].ok), ("FG_DONE", Some(true)));
        assert!(c.messages[3].tools.is_empty(), "the next answer got no stray call: {:?}", c.messages[3].tools);
    }

    #[test]
    fn a_message_sent_during_the_answer_is_not_handed_over_again() {
        let h = hist();
        let r = rec(&h);
        // Steered before the agent's first output (before the answer was accepted) and after it.
        send(&h, &r, AgentKind::Codex, "Q1", &[session(AgentKind::Codex, "th-1")]);
        assert!(r.steer("c", "EARLY-STEER", &[], r.place("c"), Some("s-1"), 2));
        r.on_event(&ev("accepted"), 2);
        assert!(r.steer("c", "LATE-STEER", &[], r.place("c"), Some("s-1"), 3));
        r.on_event(&ev("end"), 4);
        let p = send(&h, &r, AgentKind::Codex, "next", &[]);
        assert!(!p.text.contains("STEER"), "the same session read them already: {}", p.text);
        // Another agent gets them as history.
        let other = send(&h, &r, AgentKind::Claude, "switch", &[]);
        assert!(other.text.contains("EARLY-STEER") && other.text.contains("LATE-STEER"), "{}", other.text);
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
    fn a_failed_final_write_is_retried() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q", &[ev("accepted"), delta("whole answer")]);
        h.fail_writes(true);
        assert!(!r.on_event(&ev("end"), 3).expect("told before it is saved").running);
        h.fail_writes(false);
        r.flush_all();
        let c = h.load("c").unwrap().unwrap();
        assert_eq!((c.messages[1].text.as_str(), c.messages[1].status, c.running), ("whole answer", MsgStatus::Done, false));
    }

    #[test]
    fn an_end_that_could_not_be_saved_shows_in_every_list_entry() {
        let h = hist();
        let r = rec(&h);
        for id in ["other", "c"] {
            h.begin_send(id, "/w", &ch(AgentKind::Claude), "q", &[], 1).unwrap();
        }
        let answer = h.last_answer("c").unwrap().unwrap();
        r.begin_turn("c", answer, AgentKind::Claude, false, None);
        let entry = |id: &str| h.list("", 0, 9).unwrap().into_iter().find(|s| s.id == id).unwrap();
        h.fail_writes(true);
        let s = r.on_event(&ev("end"), 3).expect("the dock is told at once");
        assert!(!s.running && s.unread, "{s:?}");
        assert!(!entry("c").running && entry("c").unread);
        assert!(!h.list("q", 0, 9).unwrap().iter().find(|s| s.id == "c").unwrap().running, "a search too");
        assert!(!h.rename("c", "named").unwrap().unwrap().running);
        let s = r.open_conv(Some("c".into())).unwrap();
        assert!(!s.running && !s.unread, "opened: read, also before it is saved");
        assert!(!entry("c").unread);
        assert!(entry("other").running, "another chat is not touched");
        // The agent goes on by itself while that end still waits: the newer answer keeps the mark.
        h.fail_only(Some("finish"));
        h.fail_writes(false);
        r.begin_auto_turn("c", AgentKind::Claude, 4).expect("recorded");
        assert!(entry("c").running && h.summary("c").unwrap().unwrap().running);
        r.flush_all();
        assert!(entry("c").running, "still waiting");
        h.fail_only(None);
        assert!(r.flush_all().iter().all(|s| s.running), "the old end is saved now, the new answer runs");
        assert!(entry("c").running);
        assert!(!r.on_event(&ev("end"), 6).unwrap().running);
        assert!(!entry("c").running);
    }

    #[test]
    fn an_unsaved_end_never_marks_a_recreated_chat() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q", &[ev("accepted")]);
        h.fail_writes(true);
        r.on_event(&ev("end"), 3);
        h.fail_writes(false);
        h.delete("c").unwrap().unwrap();
        r.forget("c");
        send(&h, &r, AgentKind::Codex, "new q", &[ev("accepted")]);
        assert!(h.summary("c").unwrap().unwrap().running);
    }

    #[test]
    fn a_retry_never_writes_into_a_recreated_chat() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q", &[ev("accepted"), delta("DELETED-TEXT")]);
        h.fail_writes(true);
        r.on_event(&ev("end"), 3);
        h.fail_writes(false);
        h.delete("c").unwrap().unwrap();
        r.forget("c");
        send(&h, &r, AgentKind::Codex, "new q", &[ev("accepted")]);
        r.flush_all();
        let c = h.load("c").unwrap().unwrap();
        assert_eq!((c.messages[1].text.as_str(), c.messages[1].status), ("", MsgStatus::Running), "{:?}", c.messages);
    }

    #[test]
    fn a_follow_up_waits_for_the_last_answer_to_be_saved() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q", &[ev("accepted"), delta("tail")]);
        h.fail_writes(true);
        r.on_event(&ev("end"), 5);
        assert!(!r.settle("c", |s| panic!("nothing was written: {s:?}")), "still unsaved");
        h.fail_writes(false);
        let mut told = vec![];
        assert!(r.settle("c", |s| told.push((s.id, s.running, s.updated_at))));
        assert_eq!(told, vec![("c".to_string(), false, 5)], "whatever becomes of the follow-up, the lists hear of the saved end");
        let c = h.load("c").unwrap().unwrap();
        assert_eq!((c.messages[1].text.as_str(), c.messages[1].status), ("tail", MsgStatus::Done));
        assert_eq!(h.summary("c").unwrap().unwrap().updated_at, 5, "the time the answer ended");
    }

    #[test]
    fn two_slash_commands_each_keep_their_own_gap() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Claude, "FIRST-Q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), ev("end")]);
        send(&h, &r, AgentKind::Codex, "CODEX-ONE", &[session(AgentKind::Codex, "th-1"), ev("accepted"), ev("end")]);
        send(&h, &r, AgentKind::Claude, "/review", &[ev("accepted"), delta("REVIEW-A"), ev("end")]);
        send(&h, &r, AgentKind::Codex, "CODEX-TWO", &[ev("accepted"), ev("end")]);
        send(&h, &r, AgentKind::Claude, "/cost", &[ev("accepted"), delta("COST-A"), ev("end")]);
        let p = send(&h, &r, AgentKind::Claude, "next", &[]);
        assert!(p.text.contains("CODEX-ONE") && p.text.contains("CODEX-TWO"), "{}", p.text);
        for own in ["REVIEW-A", "/review", "COST-A", "/cost", "FIRST-Q"] {
            assert!(!p.text.contains(own), "{own} was seen by Claude: {}", p.text);
        }
    }

    #[test]
    fn a_lost_session_owes_everything_until_a_fresh_one_takes_it() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Claude, "OLD-Q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), delta("OLD-A"), ev("end")]);
        send(&h, &r, AgentKind::Codex, "CODEX-Q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), ev("end")]);
        send(&h, &r, AgentKind::Claude, "/review", &[ev("accepted"), ev("end")]);
        // The session is gone and the fresh start fails before taking the question.
        send(&h, &r, AgentKind::Claude, "q2", &[AgentEvent::Notice { conv_id: "c".into(), code: "context_moved".into() }, ev("error")]);
        let p = send(&h, &r, AgentKind::Claude, "q3", &[]);
        assert!(p.text.contains("OLD-Q") && p.text.contains("OLD-A") && p.text.contains("CODEX-Q"), "{}", p.text);
    }

    #[test]
    fn an_accept_that_could_not_be_written_is_written_later() {
        let h = hist();
        let r = rec(&h);
        let p = send(&h, &r, AgentKind::Codex, "q", &[session(AgentKind::Codex, "th-1")]);
        h.fail_writes(true);
        r.on_event(&ev("accepted"), 2);
        h.fail_writes(false);
        r.flush_all();
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("th-1".into(), p.answer)));
    }

    #[test]
    fn a_slash_command_does_not_resend_its_own_turn() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "CODEX-WORK", &[session(AgentKind::Codex, "th-1"), ev("accepted"), ev("end")]);
        send(&h, &r, AgentKind::Claude, "FIRST-Q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), ev("end")]);
        send(&h, &r, AgentKind::Codex, "CODEX-MORE", &[ev("accepted"), delta("MISSED-A"), ev("end")]);
        send(&h, &r, AgentKind::Claude, "/review", &[ev("accepted"), delta("SLASH-A"), ev("end")]);
        let p = send(&h, &r, AgentKind::Claude, "next", &[]);
        assert!(p.text.contains("CODEX-MORE") && p.text.contains("MISSED-A"), "{}", p.text);
        assert!(!p.text.contains("SLASH-A") && !p.text.contains("/review"), "{}", p.text);
    }

    #[test]
    fn a_failed_slash_resume_keeps_the_whole_history_owed() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Claude, "OLD-Q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), delta("OLD-A"), ev("end")]);
        send(&h, &r, AgentKind::Codex, "CODEX-Q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), ev("end")]);
        // Claude's session is gone: the slash command runs in a fresh session that saw nothing.
        send(&h, &r, AgentKind::Claude, "/review", &[AgentEvent::Notice { conv_id: "c".into(), code: "context_moved".into() }, session(AgentKind::Claude, "s-2"), ev("accepted"), ev("end")]);
        let p = send(&h, &r, AgentKind::Claude, "next", &[]);
        assert!(p.text.contains("OLD-Q") && p.text.contains("OLD-A") && p.text.contains("CODEX-Q"), "{}", p.text);
    }

    #[test]
    fn a_slash_command_with_no_session_never_drops_what_came_between() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "Q1", &[session(AgentKind::Codex, "th-1"), ev("accepted"), delta("A1"), ev("end")]);
        // Claude has no session: /review fails before it starts.
        send(&h, &r, AgentKind::Claude, "/review", &[ev("error")]);
        send(&h, &r, AgentKind::Codex, "Q2-BETWEEN", &[ev("accepted"), delta("A2-BETWEEN"), ev("end")]);
        send(&h, &r, AgentKind::Claude, "/cost", &[session(AgentKind::Claude, "s-1"), ev("accepted"), ev("end")]);
        let p = send(&h, &r, AgentKind::Claude, "Q3", &[]);
        assert!(p.text.contains("Q2-BETWEEN") && p.text.contains("A2-BETWEEN") && p.text.contains("A1"), "{}", p.text);
    }

    fn notices(r: &Recorder) -> Vec<String> {
        r.take_live().into_iter().filter_map(|e| if let AgentEvent::Notice { code, .. } = e { Some(code) } else { None }).collect()
    }

    #[test]
    fn a_turn_by_itself_after_a_switch_is_the_answering_agents_and_the_next_send_draws_the_line() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Claude, "q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), delta("first"), ev("end")]);
        // Switched to Codex, nothing sent yet; Claude's background task then ends.
        assert!(h.switch_choice("c", &ConvChoice { agent: AgentKind::Codex, model: Some("gpt".into()), effort: None }).unwrap());
        let seq = r.begin_auto_turn("c", AgentKind::Claude, 5).expect("recorded");
        r.on_event(&delta("after the task"), 6);
        r.on_event(&ev("end"), 7);
        let c = h.load("c").unwrap().unwrap();
        let auto = c.messages.iter().find(|m| m.seq == seq).unwrap();
        assert_eq!((auto.agent, auto.model.as_deref()), (Some(AgentKind::Claude), None));
        assert_eq!(c.choice.agent, AgentKind::Codex, "the choice is left as the user set it");
        // So the question to Codex still brings "Claude → Codex", as the dock draws it live.
        h.begin_send("c", "/w", &ConvChoice { agent: AgentKind::Codex, model: None, effort: None }, "next", &[], 8).unwrap();
        assert!(h.load("c").unwrap().unwrap().messages.iter().any(|m| m.text == "switched:codex"));
    }

    #[test]
    fn a_turn_the_agent_starts_by_itself_shows_as_running_in_the_list_until_it_ends() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Claude, "q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), delta("first"), ev("end")]);
        assert!(!h.list("", 0, 10).unwrap()[0].running);
        r.begin_auto_turn("c", AgentKind::Claude, 5).expect("recorded");
        assert!(h.list("", 0, 10).unwrap()[0].running, "the list says the chat answers");
        assert!(h.summary("c").unwrap().unwrap().running, "and so does the entry sent to the dock");
        let s = r.on_event(&ev("end"), 7).expect("list entry changed");
        assert!(!s.running);
        assert!(!h.list("", 0, 10).unwrap()[0].running);
    }

    #[test]
    fn a_turn_the_agent_starts_by_itself_is_recorded_as_an_answer_with_a_notice() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Claude, "q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), delta("first"), ev("end")]);
        let seq = r.begin_auto_turn("c", AgentKind::Claude, 5).expect("recorded");
        assert!(notices(&r).contains(&"background_turn".to_string()), "the dock is told");
        r.on_event(&delta("after the task"), 6);
        r.on_event(&ev("end"), 7);
        let c = h.load("c").unwrap().unwrap();
        use crate::history::Role;
        let shown: Vec<(&str, Role)> = c.messages.iter().map(|m| (m.text.as_str(), m.role)).collect();
        assert_eq!(shown, vec![("q", Role::User), ("first", Role::Assistant), ("background_turn", Role::Notice), ("after the task", Role::Assistant)]);
        assert_eq!(c.messages[3].seq, seq);
        assert!(!c.running);
        assert_eq!(r.begin_auto_turn("nope", AgentKind::Claude, 8), None, "an unknown chat records nothing");
    }

    #[test]
    fn a_message_sent_during_the_answer_is_recorded_after_its_question() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), delta("part")]);
        assert!(r.steer("c", "also this", &[], r.place("c"), Some("s-1"), 3));
        r.on_event(&ev("end"), 4);
        let c = r.load("c").unwrap();
        let shown: Vec<&str> = c.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(shown, vec!["q", "also this", "part"]);
        assert_eq!(c.messages[1].at, Some(Place(4, 0)), "with the place in the answer it came in");
        assert!(r.steer("c", "just after", &[], r.place("c"), Some("s-1"), 5), "taken just as the turn ended: it goes with that answer");
        let shown: Vec<String> = h.load("c").unwrap().unwrap().messages.iter().map(|m| m.text.clone()).collect();
        assert_eq!(shown, vec!["q", "also this", "just after", "part"]);
        assert!(!r.steer("empty", "x", &[], r.place("empty"), Some("s-1"), 6), "a chat with no answer has nothing to join");
    }

    #[test]
    fn the_place_of_a_sent_message_counts_unsaved_text_and_each_call_once() {
        let h = hist();
        let r = rec(&h);
        let tool = |title: &str| AgentEvent::Tool { conv_id: "c".into(), call_id: "a".into(), kind: ToolKind::Command, title: title.into() };
        send(&h, &r, AgentKind::Codex, "q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), delta("đã 😀"), tool("ls"), tool("ls, relabelled")]);
        let sent_at = r.place("c");
        // The agent goes on before it takes the message: the place is where the user sent it.
        r.on_event(&delta(" more"), 3);
        assert!(r.steer("c", "S", &[], sent_at, Some("s-1"), 3));
        r.on_event(&ev("end"), 4);
        assert_eq!(h.load("c").unwrap().unwrap().messages[1].at, Some(Place(5, 1)), "UTF-16 units, as the dock counts");
        assert_eq!(r.place("c"), None);
        // The dock had less on screen; it never points past the answer.
        assert_eq!(Place(5, 1).seen(Some((3, 0))), Place(3, 0));
        assert_eq!(Place(5, 1).seen(Some((9, -1))), Place(5, 0));
        assert_eq!(Place(5, 1).seen(None), Place(5, 1));
    }

    #[test]
    fn a_late_result_is_kept_when_the_start_of_its_call_was_not_saved_yet() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Agy, "q", &[session(AgentKind::Agy, "s"), ev("accepted")]);
        h.fail_writes(true);
        r.on_event(&AgentEvent::Tool { conv_id: "c".into(), call_id: "slow".into(), kind: ToolKind::Command, title: "make".into() }, 3);
        r.on_event(&ev("end"), 4);
        r.on_event(&AgentEvent::ToolDone { conv_id: "c".into(), call_id: "slow".into(), output: "broke".into(), exit_code: Some(2), ok: false }, 5);
        assert_eq!(r.call_place("c", "slow"), Some((0, 0)), "while it waits");
        let check = |c: Conversation| {
            let t = &c.messages[1].tools;
            assert_eq!((t.len(), t[0].output.as_str(), t[0].exit_code, t[0].ok), (1, "broke", Some(2), Some(false)));
        };
        check(r.load("c").unwrap());
        h.fail_writes(false);
        r.flush_all();
        check(h.load("c").unwrap().unwrap());
        assert_eq!(r.call_place("c", "slow"), Some((0, 0)), "and once saved");
    }

    #[test]
    fn a_place_survives_waiting_behind_unsaved_writes() {
        let h = hist();
        let r = rec(&h);
        let tool = |id: &str| AgentEvent::Tool { conv_id: "c".into(), call_id: id.into(), kind: ToolKind::Command, title: id.into() };
        send(&h, &r, AgentKind::Codex, "q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), delta("part")]);
        h.fail_writes(true);
        r.on_event(&tool("a"), 3);
        assert!(r.steer("c", "S", &[], r.place("c"), Some("s-1"), 3));
        r.on_event(&delta(" more"), 3);
        r.on_event(&tool("b"), 3);
        r.on_event(&AgentEvent::Notice { conv_id: "c".into(), code: "steer_refused:s-1".into() }, 3);
        let check = |c: Conversation| {
            assert_eq!(c.messages[1].send_id.as_deref(), Some("s-1"));
            assert_eq!(c.messages.iter().map(|m| (m.text.as_str(), m.at, m.tools.len())).collect::<Vec<_>>(), vec![("q", None, 0), ("S", Some(Place(4, 1)), 0), ("steer_refused:s-1", None, 0), ("part more", None, 2)]);
        };
        check(r.load("c").unwrap());
        h.fail_writes(false);
        r.flush_all();
        check(h.load("c").unwrap().unwrap());
    }

    #[test]
    fn a_steered_message_waits_behind_unsaved_writes_and_reads_in_place() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q", &[session(AgentKind::Codex, "th-1"), ev("accepted")]);
        h.fail_writes(true);
        assert!(r.steer("c", "also this", &[], r.place("c"), Some("s-1"), 3), "taken, written later");
        let c = r.load("c").unwrap();
        let shown: Vec<&str> = c.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(shown, vec!["q", "also this", ""], "shown in place while unsaved");
        h.fail_writes(false);
        r.flush_all();
        let shown: Vec<String> = h.load("c").unwrap().unwrap().messages.iter().map(|m| m.text.clone()).collect();
        assert_eq!(shown, vec!["q", "also this", ""]);
    }

    #[test]
    fn unsaved_tool_calls_keep_their_place_and_result_when_read() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q", &[session(AgentKind::Codex, "th-1"), ev("accepted")]);
        h.fail_writes(true);
        let tool = |id: &str, title: &str| AgentEvent::Tool { conv_id: "c".into(), call_id: id.into(), kind: ToolKind::Command, title: title.into() };
        r.on_event(&tool("a", "first"), 3);
        r.on_event(&tool("b", "second"), 3);
        r.on_event(&AgentEvent::ToolDone { conv_id: "c".into(), call_id: "a".into(), output: "OUT-A".into(), exit_code: Some(0), ok: true }, 3);
        r.on_event(&tool("a", "first, relabelled"), 3);
        r.on_event(&AgentEvent::ToolDone { conv_id: "c".into(), call_id: "late".into(), output: "OUT-L".into(), exit_code: None, ok: false }, 3);
        r.on_event(&ev("end"), 9);
        let c = r.load("c").unwrap();
        let t = &c.messages[1].tools;
        assert_eq!(t.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), vec!["first, relabelled", "second", ""], "a relabel keeps the call's place");
        assert_eq!((t[0].output.as_str(), t[0].ok), ("OUT-A", Some(true)), "and its result");
        assert_eq!((t[1].ok, t[2].output.as_str()), (None, "OUT-L"), "a result with no start is kept");
        assert!(c.messages[1].elapsed_ms.is_some(), "the duration of an answer still waiting to be saved");
    }

    #[test]
    fn an_unsaved_answer_stays_readable_and_is_reported() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), delta("whole answer")]);
        h.fail_writes(true);
        r.on_event(&ev("end"), 3);
        assert!(notices(&r).contains(&"history_unsaved".to_string()), "the dock is told at the first failure");
        // Reopened meanwhile: the answer is shown as it ended, marked unsaved.
        let c = r.load("c").unwrap();
        assert_eq!((c.messages[1].text.as_str(), c.messages[1].status, c.running, c.unsaved), ("whole answer", MsgStatus::Done, false, true));
        h.fail_writes(false);
        r.flush_all();
        assert!(notices(&r).contains(&"history_saved".to_string()));
        let c = r.load("c").unwrap();
        assert_eq!((c.messages[1].text.as_str(), c.unsaved), ("whole answer", false), "written once");
    }

    #[test]
    fn every_write_of_a_turn_is_kept_in_order_until_it_is_saved() {
        let h = hist();
        let r = rec(&h);
        let p = send(&h, &r, AgentKind::Codex, "q", &[]);
        // The session write fails: nothing after it for this chat may land before it.
        h.fail_only(Some("session"));
        r.on_event(&session(AgentKind::Codex, "th-1"), 2);
        h.fail_only(Some("tool"));
        r.on_event(&AgentEvent::Tool { conv_id: "c".into(), call_id: "t1".into(), kind: ToolKind::Command, title: "make".into() }, 2);
        r.on_event(&AgentEvent::ToolDone { conv_id: "c".into(), call_id: "t1".into(), output: "BUILD-OK".into(), exit_code: Some(0), ok: true }, 2);
        r.on_event(&ev("accepted"), 2);
        r.on_event(&AgentEvent::Notice { conv_id: "c".into(), code: "effort_next_chat".into() }, 2);
        r.on_event(&ev("end"), 3);
        h.fail_only(None);
        assert_eq!(h.load("c").unwrap().unwrap().messages.last().unwrap().status, MsgStatus::Running, "the end waits for the writes before it");
        assert!(r.settle("c", |_| {}));
        assert!(h.items("c").unwrap().iter().any(|i| i.title == "make" && i.text == "BUILD-OK"), "{:?}", h.items("c").unwrap());
        assert_eq!(h.session("c", AgentKind::Codex).unwrap(), Some(("th-1".into(), p.answer)));
        assert!(h.load("c").unwrap().unwrap().messages.iter().any(|m| m.text == "effort_next_chat"));
    }

    #[test]
    fn a_lost_session_is_reset_in_one_write() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Claude, "OLD-Q", &[session(AgentKind::Claude, "s-1"), ev("accepted"), delta("OLD-A"), ev("end")]);
        send(&h, &r, AgentKind::Codex, "CODEX-Q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), ev("end")]);
        h.fail_only(Some("reset"));
        send(&h, &r, AgentKind::Claude, "q2", &[AgentEvent::Notice { conv_id: "c".into(), code: "context_moved".into() }]);
        assert_eq!(h.session("c", AgentKind::Claude).unwrap().map(|s| s.0), Some("s-1".into()), "nothing half done");
        h.fail_only(None);
        r.on_event(&session(AgentKind::Claude, "s-2"), 2);
        r.on_event(&ev("error"), 2);
        assert!(r.settle("c", |_| {}));
        let p = send(&h, &r, AgentKind::Claude, "q3", &[]);
        assert!(p.text.contains("OLD-Q") && p.text.contains("OLD-A") && p.text.contains("CODEX-Q"), "{}", p.text);
    }

    #[test]
    fn a_late_retry_does_not_make_a_read_reply_unread() {
        let h = hist();
        let r = rec(&h);
        send(&h, &r, AgentKind::Codex, "q", &[session(AgentKind::Codex, "th-1"), ev("accepted"), delta("a")]);
        h.fail_writes(true);
        r.on_event(&ev("end"), 3);
        r.open_conv(Some("c".into()));
        h.fail_writes(false);
        r.flush_all();
        assert!(!h.summary("c").unwrap().unwrap().unread);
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

    fn tel(agent: AgentKind, item: Telemetry) -> TelemetryMsg {
        TelemetryMsg { conv_id: "c".into(), agent, item }
    }
    fn ctx(used: u64, window: Option<u64>) -> Telemetry {
        Telemetry::Context(ContextSample { used, window, compact_threshold: None, model: None })
    }

    #[test]
    fn context_before_session_is_kept_then_written() {
        let h = hist();
        let r = rec(&h);
        let p = plan_send(&h, "c", "/w", &ch(AgentKind::Codex), "q", "q", &[], 1).unwrap();
        r.begin_turn("c", p.answer, AgentKind::Codex, p.slash, None);
        // The sample comes first; the dock already gets it.
        let st = r.on_telemetry(&tel(AgentKind::Codex, ctx(500, Some(1000))), 7).unwrap();
        assert_eq!((st.used, st.window, st.at), (500, 1000, 7));
        assert_eq!(h.context("c", AgentKind::Codex).unwrap(), None, "no session row yet");
        r.on_event(&session(AgentKind::Codex, "th"), 8);
        let saved = h.context("c", AgentKind::Codex).unwrap().unwrap();
        assert_eq!((saved.used, saved.window, saved.at), (500, 1000, 7));
    }

    #[test]
    fn compacted_is_set_by_signal_and_cleared_when_next_turn_begins() {
        let h = hist();
        let r = rec(&h);
        let p = plan_send(&h, "c", "/w", &ch(AgentKind::Claude), "q", "q", &[], 1).unwrap();
        r.begin_turn("c", p.answer, AgentKind::Claude, p.slash, None);
        r.on_event(&session(AgentKind::Claude, "s"), 2);
        r.on_telemetry(&tel(AgentKind::Claude, ctx(10, Some(100))), 3);
        let st = r.on_telemetry(&tel(AgentKind::Claude, Telemetry::Compacted), 4).unwrap();
        assert!(st.compacted);
        assert!(h.context("c", AgentKind::Claude).unwrap().unwrap().compacted);
        // A sample after the signal keeps the flag until the next turn.
        let st = r.on_telemetry(&tel(AgentKind::Claude, ctx(5, Some(100))), 5).unwrap();
        assert!(st.compacted && st.used == 5);
        r.begin_turn("c", p.answer + 2, AgentKind::Claude, false, Some("s".into()));
        assert!(!h.context("c", AgentKind::Claude).unwrap().unwrap().compacted);
        let told = r.take_context();
        assert_eq!(told.len(), 1);
        assert!(!told[0].compacted && told[0].used == 5, "the dock is told the flag cleared");
    }

    #[test]
    fn reset_queues_an_empty_context_state() {
        let h = hist();
        let r = rec(&h);
        let p = plan_send(&h, "c", "/w", &ch(AgentKind::Codex), "q", "q", &[], 1).unwrap();
        r.begin_turn("c", p.answer, AgentKind::Codex, p.slash, None);
        r.on_event(&session(AgentKind::Codex, "th"), 2);
        r.on_telemetry(&tel(AgentKind::Codex, ctx(50, Some(100))), 3);
        assert!(r.take_context().is_empty());
        r.on_event(&AgentEvent::Notice { conv_id: "c".into(), code: "context_moved".into() }, 4);
        assert_eq!(r.take_context(), vec![ContextState::empty("c".into(), AgentKind::Codex)]);
        assert!(r.take_context().is_empty(), "taken once");
    }

    #[test]
    fn a_failed_compaction_write_keeps_the_numbers_on_the_ring() {
        let h = hist();
        let r = rec(&h);
        let p = plan_send(&h, "c", "/w", &ch(AgentKind::Claude), "q", "q", &[], 1).unwrap();
        r.begin_turn("c", p.answer, AgentKind::Claude, p.slash, None);
        r.on_event(&session(AgentKind::Claude, "s"), 2);
        r.on_telemetry(&tel(AgentKind::Claude, ctx(10, Some(100))), 3);
        h.fail_only(Some("context"));
        let st = r.on_telemetry(&tel(AgentKind::Claude, Telemetry::Compacted), 4).unwrap();
        assert_eq!((st.used, st.window, st.compacted), (10, 100, true), "the ring is not blanked: {st:?}");
        // The write is retried and lands.
        h.fail_only(None);
        r.flush_all();
        assert!(h.context("c", AgentKind::Claude).unwrap().unwrap().compacted);
        assert_eq!(r.unsaved(), 0);
    }

    #[test]
    fn a_failed_context_write_is_retried_not_dropped() {
        let h = hist();
        let r = rec(&h);
        let p = plan_send(&h, "c", "/w", &ch(AgentKind::Codex), "q", "q", &[], 1).unwrap();
        r.begin_turn("c", p.answer, AgentKind::Codex, p.slash, None);
        r.on_event(&session(AgentKind::Codex, "th"), 2);
        h.fail_only(Some("context"));
        let st = r.on_telemetry(&tel(AgentKind::Codex, ctx(77, Some(1000))), 3).unwrap();
        assert_eq!((st.used, st.window), (77, 1000), "the dock still gets the reading");
        h.fail_only(None);
        r.flush_all();
        let saved = h.context("c", AgentKind::Codex).unwrap().unwrap();
        assert_eq!((saved.used, saved.window, saved.at), (77, 1000, 3));
    }

    #[test]
    fn telemetry_waits_behind_a_reset_that_could_not_be_written() {
        let h = hist();
        let r = rec(&h);
        let p = plan_send(&h, "c", "/w", &ch(AgentKind::Codex), "q", "q", &[], 1).unwrap();
        r.begin_turn("c", p.answer, AgentKind::Codex, p.slash, None);
        r.on_event(&session(AgentKind::Codex, "old"), 2);
        r.on_telemetry(&tel(AgentKind::Codex, ctx(50, Some(100))), 3);
        // The old session is lost, but erasing its row fails: the reset waits in the queue.
        h.fail_only(Some("reset"));
        r.on_event(&AgentEvent::Notice { conv_id: "c".into(), code: "context_moved".into() }, 4);
        // The fresh process reports at once. It must not be written onto the old, doomed row.
        r.on_telemetry(&tel(AgentKind::Codex, ctx(9, Some(100))), 5);
        assert_eq!(h.context("c", AgentKind::Codex).unwrap().unwrap().used, 50, "written ahead of the reset");
        h.fail_only(None);
        r.flush_all();
        r.on_event(&session(AgentKind::Codex, "new"), 6);
        let saved = h.context("c", AgentKind::Codex).unwrap().unwrap();
        assert_eq!((saved.used, saved.at), (9, 5), "the fresh reading survives the reset");
    }

    #[test]
    fn rate_limits_are_not_context() {
        let h = hist();
        let r = rec(&h);
        let m = tel(AgentKind::Claude, Telemetry::RateLimit(RateSource::CodexReread));
        assert_eq!(r.on_telemetry(&m, 1), None);
    }

    #[test]
    fn context_state_is_not_a_ui_event() {
        let h = hist();
        let r = rec(&h);
        r.on_telemetry(&tel(AgentKind::Codex, ctx(1, Some(2))), 1);
        assert!(r.take_live().is_empty(), "no notice or event carries it");
        // ui_event passes the same events as before.
        assert_eq!(crate::commands::ui_event(delta("x")), Some(delta("x")));
        let tool = AgentEvent::Tool { conv_id: "c".into(), call_id: "id".into(), kind: ToolKind::Command, title: "ls".into() };
        assert_eq!(crate::commands::ui_event(tool.clone()), Some(tool));
    }
}
