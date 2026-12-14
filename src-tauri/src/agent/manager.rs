//! Agent backends per (conversation, agent); spawned on a message, reaped when idle, at most
//! `max_live` processes at once. A conversation has at most one turn at a time; the turn slot is
//! reserved before the command returns so Stop can always reach it.
//!
//! All bookkeeping (turns, live processes, processes starting or stopping, blocked chats) sits
//! under one lock that is never held across an await: every decision sees one consistent state.
use super::acp::{AcpBackend, SpawnOpts, StartError};
use super::claude::ClaudeBackend;
use super::codex::CodexBackend;
use super::launch::LaunchSpec;
use super::{error_event, AgentEvent, ErrorCode, EventTx, Prompt};
use crate::config::AgentKind;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, Notify};

#[async_trait::async_trait]
pub trait AgentBackend: Send + Sync {
    /// Run one turn; every outcome is reported as events on `tx`.
    /// `cancelled` is the turn's Stop flag; a Stop before dispatch ends the turn without running it.
    async fn prompt(&self, p: Prompt, tx: EventTx, cancelled: Arc<AtomicBool>);
    /// Stop the turn whose Stop flag is `turn` (ignored if that turn is no longer running).
    async fn cancel(&self, turn: Arc<AtomicBool>);
    /// Returns once the agent process is gone.
    async fn shutdown(&self);
    fn is_alive(&self) -> bool;
    /// The agent's own session id once known (Codex thread, Claude session, ACP session).
    fn native_id(&self) -> Option<String>;
}

pub type CommandFor = Arc<dyn Fn(AgentKind) -> LaunchSpec + Send + Sync>;

/// Live agent processes at most (all conversations, agents and catalog probes together).
pub const MAX_LIVE: usize = 4;

type Key = (String, AgentKind);
type Backend = Arc<dyn AgentBackend>;

/// Called for every event of a turn, in order, before it is forwarded; the turn's terminal event
/// is observed while the turn still holds its slot (the history is complete when a follow-up starts).
pub type Observer = Arc<dyn Fn(&AgentEvent) + Send + Sync>;

/// The prompt to send instead when resuming fails, built only if that happens (None: it could
/// not be built, e.g. the history could not be read; the turn then fails instead of losing context).
#[derive(Clone)]
pub struct Fallback(pub Arc<dyn Fn() -> Option<Prompt> + Send + Sync>);

impl Fallback {
    pub fn of(p: Prompt) -> Self {
        Fallback(Arc::new(move || Some(p.clone())))
    }
}

impl std::fmt::Debug for Fallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fallback(..)")
    }
}

impl PartialEq for Fallback {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}

/// How a turn starts its agent when no process is live: resume this native session, and if the
/// agent no longer knows it, start fresh with `fallback` (the question plus the whole history).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    pub resume: Option<String>,
    pub fallback: Option<Fallback>,
}

struct Entry {
    backend: Backend,
    last_used: Instant,
}

/// The process slot a turn holds for a new process.
#[derive(Default)]
enum Slot {
    /// None held (its process is live, or it was handed over).
    #[default]
    None,
    /// A free slot, counted as starting for this turn's key.
    Claimed,
    /// The slot of an idle process taken out of service for this turn; that process is stopped
    /// before the new one starts.
    Displaced(Key, Backend),
}

#[derive(Default)]
struct Turn {
    id: u64,
    cancelled: Arc<AtomicBool>,
    start_cancel: Option<oneshot::Sender<()>>,
    /// The agent this turn runs on (None until known for turns reserved without one).
    agent: Option<AgentKind>,
    slot: Slot,
}

#[derive(Default)]
struct Inner {
    turns: HashMap<String, Turn>,
    sessions: HashMap<Key, Entry>,
    /// Keys whose process is being started (each holds one slot).
    starting: HashSet<Key>,
    /// Processes being stopped (each still holds its slot until it is gone).
    retiring: usize,
    /// Catalog probes running (each holds one slot).
    probes: usize,
    /// Conversations being deleted (counted: overlapping deletes), and delete-all.
    blocked: HashMap<String, usize>,
    block_all: usize,
    /// Agent sessions lost without a way back; a fresh start without `resume` gets a context_lost notice.
    reset: HashSet<Key>,
    /// Admitted work (turns from reservation to their end, and backends being stopped): Quit waits for zero.
    active: usize,
}

impl Inner {
    fn used(&self) -> usize {
        self.sessions.len() + self.starting.len() + self.retiring + self.probes
    }

    /// Whether a key's process is busy with a turn (a turn whose agent is not known yet busies its whole conversation).
    fn busy(&self, k: &Key) -> bool {
        self.turns.get(&k.0).is_some_and(|t| t.agent.is_none_or(|a| a == k.1))
    }

    fn refused(&self, conv_id: &str) -> bool {
        self.block_all > 0 || self.blocked.contains_key(conv_id)
    }

    /// A slot for a new process of `key`: a free one, else the idle process unused the longest.
    fn claim(&mut self, key: &Key) -> Option<Slot> {
        if self.used() < self.max_hint() {
            self.starting.insert(key.clone());
            return Some(Slot::Claimed);
        }
        let victim = self.sessions.iter().filter(|(k, _)| !self.busy(k)).min_by_key(|(_, e)| e.last_used).map(|(k, _)| k.clone())?;
        let e = self.sessions.remove(&victim)?;
        self.reset.insert(victim.clone());
        // The displaced process keeps counting (as this key's start) until it is gone.
        self.starting.insert(key.clone());
        Some(Slot::Displaced(victim, e.backend))
    }

    fn max_hint(&self) -> usize {
        MAX_HINT.with(|m| m.get())
    }

    /// Give back a slot the turn did not use.
    fn unclaim(&mut self, key: &Key, slot: Slot) {
        match slot {
            Slot::None => {}
            Slot::Claimed => {
                self.starting.remove(key);
            }
            Slot::Displaced(victim, backend) => {
                self.starting.remove(key);
                self.sessions.insert(victim, Entry { backend, last_used: Instant::now() });
            }
        }
    }
}

thread_local! {
    static MAX_HINT: std::cell::Cell<usize> = const { std::cell::Cell::new(MAX_LIVE) };
}

#[derive(Debug, PartialEq, Eq)]
pub struct Busy;

/// Why a send was refused before anything ran.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Reject {
    /// The conversation already has a turn (or is being deleted, or the app is quitting).
    Busy,
    /// A new process is needed and every live one is in the middle of a reply.
    Limit,
}

/// A catalog probe's process slot; given back when dropped.
pub struct ProbePermit(Arc<SessionManager>);

impl Drop for ProbePermit {
    fn drop(&mut self) {
        self.0.inner.lock().unwrap().probes -= 1;
    }
}

pub struct SessionManager {
    command_for: CommandFor,
    opts: SpawnOpts,
    max_live: usize,
    inner: Mutex<Inner>,
    observer: Option<Observer>,
    closing: AtomicBool,
    next_turn: AtomicU64,
    idle: Notify,
}

/// Start the backend that speaks `spec.kind`'s protocol, resuming `resume` if given.
async fn backend_for(spec: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>, first: &Prompt, resume: Option<String>) -> Result<Backend, StartError> {
    match spec.kind {
        AgentKind::Agy => Ok(Arc::new(AcpBackend::spawn_with(spec, conv_id, cwd, opts, cancel, resume).await?)),
        AgentKind::Codex => Ok(Arc::new(CodexBackend::spawn_with(spec, conv_id, cwd, opts, cancel, resume).await?)),
        AgentKind::Claude => Ok(Arc::new(ClaudeBackend::spawn_with(spec, conv_id, cwd, opts, cancel, first, resume).await?)),
    }
}

/// Ends a turn: frees its reservation, gives back any slot it did not use, ends its admitted work.
struct TurnGuard<'a>(&'a SessionManager, String);
impl Drop for TurnGuard<'_> {
    fn drop(&mut self) {
        let mut g = self.0.inner.lock().unwrap();
        if let Some(t) = g.turns.remove(&self.1) {
            if let Some(a) = t.agent {
                g.unclaim(&(self.1.clone(), a), t.slot);
            }
        }
        g.active -= 1;
        let idle = g.active == 0;
        drop(g);
        if idle {
            self.0.idle.notify_waiters();
        }
    }
}

impl SessionManager {
    pub fn new(command_for: impl Fn(AgentKind) -> LaunchSpec + Send + Sync + 'static) -> Self {
        Self {
            command_for: Arc::new(command_for),
            opts: SpawnOpts::default(),
            max_live: MAX_LIVE,
            inner: Mutex::new(Inner::default()),
            observer: None,
            closing: AtomicBool::new(false),
            next_turn: AtomicU64::new(1),
            idle: Notify::new(),
        }
    }

    pub fn with_cancel_grace(mut self, d: Duration) -> Self {
        self.opts.cancel_grace = d;
        self
    }

    pub fn with_start_timeout(mut self, d: Duration) -> Self {
        self.opts.start_timeout = d;
        self
    }

    pub fn with_max_live(mut self, n: usize) -> Self {
        self.max_live = n.max(1);
        self
    }

    pub fn with_observer(mut self, o: Observer) -> Self {
        self.observer = Some(o);
        self
    }

    /// The lock, with this manager's cap visible to `Inner`.
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        MAX_HINT.with(|m| m.set(self.max_live));
        self.inner.lock().unwrap()
    }

    /// No new turn for this conversation until `unblock` (it is being deleted). Counted, so
    /// overlapping deletes each keep their gate.
    pub fn block(&self, conv_id: &str) {
        *self.lock().blocked.entry(conv_id.to_string()).or_default() += 1;
    }

    pub fn unblock(&self, conv_id: &str) {
        let mut g = self.lock();
        if let Some(n) = g.blocked.get_mut(conv_id) {
            *n -= 1;
            if *n == 0 {
                g.blocked.remove(conv_id);
            }
        }
    }

    /// No new turn anywhere while every conversation is being deleted (counted).
    pub fn block_all(&self, on: bool) {
        let mut g = self.lock();
        if on {
            g.block_all += 1;
        } else {
            g.block_all = g.block_all.saturating_sub(1);
        }
    }

    /// Whether every process slot is in use by a running turn or a probe (nothing can make room).
    pub fn at_capacity(&self) -> bool {
        let g = self.lock();
        g.used() >= self.max_live && g.sessions.keys().all(|k| g.busy(k))
    }

    /// A slot for a catalog probe (a short CLI process), or None when every slot is taken.
    pub fn probe_permit(self: &Arc<Self>) -> Option<ProbePermit> {
        let mut g = self.lock();
        if self.closing.load(SeqCst) {
            return None;
        }
        if g.used() >= self.max_live {
            // An idle process can make room (it is resumed later if needed).
            let victim = g.sessions.iter().filter(|(k, _)| !g.busy(k)).min_by_key(|(_, e)| e.last_used).map(|(k, _)| k.clone())?;
            let e = g.sessions.remove(&victim)?;
            g.reset.insert(victim);
            g.retiring += 1;
            g.active += 1;
            let me = self.clone();
            // Asked from a synchronous Tauri command, possibly outside any Tokio runtime.
            let job = async move { me.retire_counted(vec![e.backend]).await };
            match tokio::runtime::Handle::try_current() {
                Ok(h) => drop(h.spawn(job)),
                Err(_) => drop(tauri::async_runtime::spawn(job)),
            }
        }
        g.probes += 1;
        Some(ProbePermit(self.clone()))
    }

    /// Shut a backend down; it holds a slot (as retiring) until it is gone, and Quit waits for it.
    async fn retire(&self, b: Backend) {
        {
            let mut g = self.lock();
            g.retiring += 1;
            g.active += 1;
        }
        self.retire_counted(vec![b]).await;
    }

    /// Shut down backends already counted as retiring and active (one count each), all at once.
    async fn retire_counted(&self, batch: Vec<Backend>) {
        let n = batch.len();
        let mut set = tokio::task::JoinSet::new();
        for b in batch {
            set.spawn(async move { b.shutdown().await });
        }
        while set.join_next().await.is_some() {}
        let idle = {
            let mut g = self.lock();
            g.retiring -= n;
            g.active -= n;
            g.active == 0
        };
        if n > 0 && idle {
            self.idle.notify_waiters();
        }
    }

    /// Reserve the conversation's turn slot (sync, before the command returns).
    /// Returns the turn's id, which a Stop must quote to reach this turn and no other.
    pub fn reserve(&self, conv_id: &str) -> Result<u64, Busy> {
        let mut g = self.lock();
        if self.closing.load(SeqCst) || g.refused(conv_id) || g.turns.contains_key(conv_id) {
            return Err(Busy);
        }
        let id = self.next_turn.fetch_add(1, SeqCst);
        g.turns.insert(conv_id.to_string(), Turn { id, ..Turn::default() });
        g.active += 1;
        Ok(id)
    }

    /// Like `reserve`, also claiming a process slot for `agent` if it has no live process (a
    /// free slot, else the idle process unused the longest); Limit when every slot answers.
    pub fn reserve_for(&self, conv_id: &str, agent: AgentKind) -> Result<u64, Reject> {
        let mut g = self.lock();
        if self.closing.load(SeqCst) || g.refused(conv_id) || g.turns.contains_key(conv_id) {
            return Err(Reject::Busy);
        }
        let key = (conv_id.to_string(), agent);
        let slot = if g.sessions.contains_key(&key) { Slot::None } else { g.claim(&key).ok_or(Reject::Limit)? };
        let id = self.next_turn.fetch_add(1, SeqCst);
        g.turns.insert(conv_id.to_string(), Turn { id, agent: Some(agent), slot, ..Turn::default() });
        g.active += 1;
        Ok(id)
    }

    /// Whether the conversation has a turn (reserved, starting or running).
    pub fn running(&self, conv_id: &str) -> bool {
        self.lock().turns.contains_key(conv_id)
    }

    /// Give back a turn reserved as `turn` that will not run (the send failed before starting).
    pub fn release(&self, conv_id: &str, turn: u64) {
        let idle = {
            let mut g = self.lock();
            if !g.turns.get(conv_id).is_some_and(|x| x.id == turn) {
                return;
            }
            let t = g.turns.remove(conv_id).expect("checked");
            if let Some(a) = t.agent {
                g.unclaim(&(conv_id.to_string(), a), t.slot);
            }
            g.active -= 1;
            g.active == 0
        };
        if idle {
            self.idle.notify_waiters();
        }
    }

    /// Reserve and run a turn (used by tests and simple callers).
    pub async fn send(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, text: String, tx: EventTx) {
        if self.reserve(conv_id).is_err() {
            let _ = tx.send(error_event(conv_id, agent, ErrorCode::Busy));
            return;
        }
        self.run_reserved(conv_id, agent, cwd, Prompt::text(text), tx).await;
    }

    fn cancelled(&self, conv_id: &str) -> bool {
        self.lock().turns.get(conv_id).is_some_and(|t| t.cancelled.load(SeqCst))
    }

    fn end_cancelled(conv_id: &str, tx: &EventTx) {
        let _ = tx.send(AgentEvent::TurnEnd { conv_id: conv_id.into(), stop_reason: "cancelled".into() });
    }

    /// Run a reserved turn, starting a fresh agent session if none is live.
    pub async fn run_reserved(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, prompt: Prompt, tx: EventTx) {
        self.run_with(conv_id, agent, cwd, prompt, Start::default(), tx).await;
    }

    /// Run a turn whose slot was reserved. The turn's terminal event (TurnEnd or Error) is
    /// observed before the slot frees and sent after, so a follow-up sent on it is accepted.
    pub async fn run_with(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, prompt: Prompt, start: Start, tx: EventTx) {
        let held = Arc::new(std::sync::Mutex::new(None::<AgentEvent>));
        let ended = {
            let _guard = TurnGuard(self, conv_id.to_string());
            let (hold_tx, fwd) = Self::holding(tx.clone(), held.clone(), self.observer.clone());
            self.run_inner(conv_id, agent, cwd, prompt, start, hold_tx).await;
            let _ = fwd.await; // every event of the turn has been observed and forwarded or held
            let ended = held.lock().unwrap().take();
            if let (Some(o), Some(ev)) = (&self.observer, &ended) {
                o(ev); // recorded before the slot is free
            }
            ended
        };
        if let Some(ev) = ended {
            let _ = tx.send(ev);
        }
    }

    /// A sender that forwards events but keeps the last terminal one for later.
    fn holding(tx: EventTx, held: Arc<std::sync::Mutex<Option<AgentEvent>>>, observer: Option<Observer>) -> (EventTx, tokio::task::JoinHandle<()>) {
        let (h_tx, mut h_rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
        let fwd = tokio::spawn(async move {
            while let Some(ev) = h_rx.recv().await {
                match ev {
                    AgentEvent::TurnEnd { .. } | AgentEvent::Error { .. } => *held.lock().unwrap() = Some(ev),
                    other => {
                        if let Some(o) = &observer {
                            o(&other);
                        }
                        let _ = tx.send(other);
                    }
                }
            }
        });
        (h_tx, fwd)
    }

    /// The live backend for this turn, or the slot to start one in (claimed now for turns
    /// reserved without one). A displaced idle process is stopped before the new one starts.
    async fn prepare(&self, conv_id: &str, key: &Key) -> Option<Backend> {
        let (live, dead, displaced) = {
            let mut g = self.lock();
            let slot = match g.turns.get_mut(conv_id) {
                Some(t) => {
                    t.agent = Some(key.1);
                    std::mem::take(&mut t.slot)
                }
                None => Slot::None,
            };
            let entry = g.sessions.get(key).map(|e| e.backend.clone());
            match entry {
                Some(b) if b.is_alive() => {
                    g.unclaim(key, slot); // a slot claimed meanwhile is not needed
                    (Some(b), None, None)
                }
                found => {
                    // A dead process hands its slot to the new one directly (no free-slot window).
                    let dead = found.and_then(|_| g.sessions.remove(key)).map(|e| e.backend);
                    let slot = match (slot, &dead) {
                        (s @ (Slot::Claimed | Slot::Displaced(..)), _) => s,
                        (Slot::None, Some(_)) => {
                            g.starting.insert(key.clone());
                            Slot::Claimed
                        }
                        (Slot::None, None) => match g.claim(key) {
                            Some(s) => s,
                            None => {
                                // Reserved without a slot (plain `reserve`): start anyway.
                                g.starting.insert(key.clone());
                                Slot::Claimed
                            }
                        },
                    };
                    if dead.is_some() {
                        g.reset.insert(key.clone());
                    }
                    let displaced = match slot {
                        Slot::Displaced(_, b) => Some(b),
                        _ => None,
                    };
                    (None, dead, displaced)
                }
            }
        };
        if let Some(b) = live {
            return Some(b);
        }
        // Old processes go first; their counts already moved to this key's start.
        for b in [dead, displaced].into_iter().flatten() {
            {
                let mut g = self.lock();
                g.active += 1;
            }
            b.shutdown().await;
            let idle = {
                let mut g = self.lock();
                g.active -= 1;
                g.active == 0
            };
            if idle {
                self.idle.notify_waiters();
            }
        }
        None
    }

    /// Spawn for this turn (its Stop can abort the start).
    async fn spawn(&self, conv_id: &str, agent: AgentKind, cwd: &std::path::Path, prompt: &Prompt, resume: Option<String>) -> Result<Backend, StartError> {
        let (cancel_tx, cancel_rx) = oneshot::channel();
        {
            let mut g = self.lock();
            if let Some(t) = g.turns.get_mut(conv_id) {
                t.start_cancel = Some(cancel_tx);
            }
        }
        if self.cancelled(conv_id) || self.closing.load(SeqCst) {
            return Err(StartError::Cancelled);
        }
        backend_for((self.command_for)(agent), conv_id.to_string(), cwd.to_path_buf(), self.opts, cancel_rx, prompt, resume).await
    }

    async fn run_inner(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, mut prompt: Prompt, start: Start, tx: EventTx) {
        if self.closing.load(SeqCst) || self.cancelled(conv_id) {
            return Self::end_cancelled(conv_id, &tx);
        }
        let key: Key = (conv_id.to_string(), agent);
        let backend = match self.prepare(conv_id, &key).await {
            Some(b) => b,
            None => {
                let lost = self.lock().reset.remove(&key);
                if lost && start.resume.is_none() {
                    let _ = tx.send(AgentEvent::Notice { conv_id: conv_id.into(), code: "context_lost".into() });
                }
                let mut r = self.spawn(conv_id, agent, &cwd, &prompt, start.resume.clone()).await;
                if r.as_ref().err() == Some(&StartError::ResumeFailed) {
                    // The agent forgot the session before it got the question: start fresh and send
                    // the question with the whole history instead.
                    let _ = tx.send(AgentEvent::Notice { conv_id: conv_id.into(), code: "context_moved".into() });
                    if let Some(f) = &start.fallback {
                        match (f.0)() {
                            Some(p) => prompt = p,
                            None => {
                                self.lock().starting.remove(&key);
                                let _ = tx.send(error_event(conv_id, agent, ErrorCode::RequestFailed));
                                return;
                            }
                        }
                    }
                    r = self.spawn(conv_id, agent, &cwd, &prompt, None).await;
                }
                // The started process and its slot are published together (or the slot freed).
                let published = {
                    let mut g = self.lock();
                    g.starting.remove(&key);
                    match &r {
                        Ok(b) if !self.closing.load(SeqCst) && !g.turns.get(conv_id).is_none_or(|t| t.cancelled.load(SeqCst)) => {
                            g.sessions.insert(key.clone(), Entry { backend: b.clone(), last_used: Instant::now() });
                            true
                        }
                        _ => false,
                    }
                };
                match r {
                    Ok(b) if published => b,
                    Ok(b) => {
                        self.retire(b).await;
                        return Self::end_cancelled(conv_id, &tx);
                    }
                    Err(StartError::Cancelled) => return Self::end_cancelled(conv_id, &tx),
                    Err(StartError::NotFound) => {
                        let _ = tx.send(error_event(conv_id, agent, ErrorCode::NotFound));
                        return;
                    }
                    Err(StartError::TimedOut) => {
                        let _ = tx.send(error_event(conv_id, agent, ErrorCode::StartTimeout));
                        return;
                    }
                    Err(StartError::ResumeFailed) => {
                        let _ = tx.send(error_event(conv_id, agent, ErrorCode::StartFailed));
                        return;
                    }
                    Err(StartError::Failed(code)) => {
                        let _ = tx.send(error_event(conv_id, agent, code));
                        return;
                    }
                }
            }
        };

        let turn_flag = match self.lock().turns.get(conv_id) {
            Some(t) => t.cancelled.clone(),
            None => return Self::end_cancelled(conv_id, &tx),
        };
        let session = |id: String| AgentEvent::Session { conv_id: conv_id.into(), agent, native_id: id };
        let before = backend.native_id();
        if let Some(id) = before.clone() {
            let _ = tx.send(session(id));
        }
        // Fixed hints for error codes raised during the turn.
        let (inner_tx, mut inner_rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
        let out = tx.clone();
        let fwd = tokio::spawn(async move {
            while let Some(ev) = inner_rx.recv().await {
                let ev = match ev {
                    AgentEvent::Error { conv_id, code, hint: None } => error_event(&conv_id, agent, code),
                    other => other,
                };
                let _ = out.send(ev);
            }
        });
        backend.prompt(prompt, inner_tx, turn_flag).await;
        let _ = fwd.await;
        let after = backend.native_id();
        if after != before {
            if let Some(id) = after {
                let _ = tx.send(session(id));
            }
        }
        let dead = {
            let mut g = self.lock();
            if let Some(e) = g.sessions.get_mut(&key) {
                e.last_used = Instant::now();
            }
            if backend.is_alive() {
                false
            } else {
                // Gone mid-turn: its slot is freed when it is fully stopped.
                let same = g.sessions.get(&key).is_some_and(|e| Arc::ptr_eq(&e.backend, &backend));
                if same {
                    g.sessions.remove(&key);
                }
                g.reset.insert(key.clone());
                same
            }
        };
        if dead {
            self.retire(backend).await;
        }
    }

    /// Stop the conversation's current turn (starting or running), whichever it is.
    pub async fn cancel(&self, conv_id: &str) {
        self.stop(conv_id, None).await;
    }

    /// Stop turn `turn` of the conversation; false (nothing touched) if another turn is running.
    pub async fn cancel_turn(&self, conv_id: &str, turn: u64) -> bool {
        self.stop(conv_id, Some(turn)).await
    }

    async fn stop(&self, conv_id: &str, only: Option<u64>) -> bool {
        let (start_cancel, flag, backends) = {
            let mut g = self.lock();
            let (sc, flag) = match g.turns.get_mut(conv_id) {
                Some(turn) if only.is_none_or(|id| id == turn.id) => {
                    turn.cancelled.store(true, SeqCst);
                    (turn.start_cancel.take(), turn.cancelled.clone())
                }
                _ => return false,
            };
            let bs: Vec<Backend> = g.sessions.iter().filter(|(k, _)| k.0 == conv_id).map(|(_, e)| e.backend.clone()).collect();
            (sc, flag, bs)
        };
        if let Some(c) = start_cancel {
            let _ = c.send(());
        }
        // Every backend of the conversation compares the flag, so only the one running this turn acts.
        for b in backends {
            b.cancel(flag.clone()).await;
        }
        true
    }

    /// Take every process of a conversation out of service (counted as retiring).
    fn take_conv(g: &mut Inner, conv_id: &str) -> Vec<Backend> {
        let keys: Vec<Key> = g.sessions.keys().filter(|k| k.0 == conv_id).cloned().collect();
        let mut out = vec![];
        for k in keys {
            g.reset.remove(&k);
            if let Some(e) = g.sessions.remove(&k) {
                out.push(e.backend);
            }
        }
        g.retiring += out.len();
        g.active += out.len();
        out
    }

    /// The user discarded this chat: stop its agents now instead of waiting for the reaper.
    /// Refused (false) while the chat has a turn.
    pub async fn forget(&self, conv_id: &str) -> bool {
        let bs = {
            let mut g = self.lock();
            if self.closing.load(SeqCst) || g.turns.contains_key(conv_id) {
                return false;
            }
            Self::take_conv(&mut g, conv_id)
        };
        self.retire_counted(bs).await;
        true
    }

    /// The conversation is deleted: stop its turn (if any), then every agent it has.
    /// False when the turn did not end in time (its agents may still run).
    pub async fn discard(&self, conv_id: &str) -> bool {
        self.cancel(conv_id).await;
        let deadline = tokio::time::Instant::now() + self.opts.cancel_grace + Duration::from_secs(8);
        while self.running(conv_id) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.forget(conv_id).await
    }

    /// Stop agents with no turn whose last turn ended more than `idle` ago.
    pub async fn reap_idle(&self, idle: Duration) {
        if self.closing.load(SeqCst) {
            return;
        }
        let stale = {
            let mut g = self.lock();
            let keys: Vec<Key> = g.sessions.iter().filter(|(k, e)| !g.busy(k) && e.last_used.elapsed() >= idle).map(|(k, _)| k.clone()).collect();
            let mut out = vec![];
            for k in keys {
                if let Some(e) = g.sessions.remove(&k) {
                    g.reset.insert(k);
                    out.push(e.backend);
                }
            }
            g.retiring += out.len();
            g.active += out.len();
            out
        };
        self.retire_counted(stale).await;
    }

    /// Refuse new turns, stop every turn and agent, and return only when all agent processes are gone.
    pub async fn shutdown_all(&self) {
        self.closing.store(true, SeqCst);
        let ids: Vec<String> = self.lock().turns.keys().cloned().collect();
        for id in ids {
            self.cancel(&id).await;
        }
        // Turns (from their reservation on) end within the cancel grace; each backend shutdown
        // takes at most ~3 s and then aborts its connection, which kills the process.
        let deadline = tokio::time::Instant::now() + self.opts.cancel_grace + Duration::from_secs(8);
        self.wait_idle(Some(deadline)).await;
        let all = {
            let mut g = self.lock();
            let all: Vec<Backend> = g.sessions.drain().map(|(_, e)| e.backend).collect();
            g.retiring += all.len();
            g.active += all.len();
            all
        };
        self.retire_counted(all).await;
        self.wait_idle(Some(tokio::time::Instant::now() + Duration::from_secs(5))).await;
    }

    async fn wait_idle(&self, deadline: Option<tokio::time::Instant>) {
        loop {
            let notified = self.idle.notified();
            if self.lock().active == 0 {
                return;
            }
            match deadline {
                Some(d) => {
                    if tokio::time::timeout_at(d, notified).await.is_err() {
                        return;
                    }
                }
                None => notified.await,
            }
        }
    }

    pub async fn live(&self) -> usize {
        self.lock().sessions.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing(kind: AgentKind) -> LaunchSpec {
        LaunchSpec { kind, program: "agy-does-not-exist".into(), args: vec![], envs: vec![] }
    }

    #[tokio::test]
    async fn send_with_missing_cli_says_not_found() {
        let m = SessionManager::new(missing);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
        match rx.recv().await {
            Some(AgentEvent::Error { code, hint, .. }) => {
                assert_eq!(code, ErrorCode::NotFound);
                assert_eq!(hint.as_deref(), Some("which agy"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(m.live().await, 0);
    }

    #[test]
    fn a_second_turn_on_the_same_conversation_is_busy() {
        let m = SessionManager::new(missing);
        assert!(m.reserve("c1").is_ok());
        assert_eq!(m.reserve("c1"), Err(Busy));
        assert!(m.reserve("c2").is_ok());
    }

    #[tokio::test]
    async fn reap_idle_on_empty_manager_is_noop() {
        let m = SessionManager::new(missing);
        m.reap_idle(Duration::from_secs(0)).await;
        assert_eq!(m.live().await, 0);
    }
}
