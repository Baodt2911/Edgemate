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
use super::telemetry::{Telemetry, TelemetryMsg, TelemetrySink, TelemetryTx};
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
    /// The account's rate limits (`account/rateLimits/read` result) read on this live process;
    /// None for agents that cannot, or when the read fails.
    async fn read_rate_limits(&self) -> Option<serde_json::Value> {
        None
    }
    /// The agent's own session id once known (Codex thread, Claude session, ACP session).
    fn native_id(&self) -> Option<String>;
    /// Add a message to the turn that runs now ("send now"): the agent reads it inside that turn.
    async fn steer(&self, _p: Prompt) -> Result<(), SteerError> {
        Err(SteerError::Unsupported)
    }
    /// The permission mode changed in Settings: it applies from this session's next turn.
    fn set_permission(&self, _mode: crate::config::PermissionMode) {}
}

/// Why a message could not join the running turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SteerError {
    /// No turn runs (it ended meanwhile): send it as a new message instead.
    NoTurn,
    /// This agent cannot take a message during a turn.
    Unsupported,
    /// The agent refused it or the message could not be written.
    Failed,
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

/// What a turn runs on.
enum Prep {
    Live(Backend),
    /// Start a process (this turn holds the slot, counted as starting).
    Spawn,
    Cancelled,
    /// No slot and none can be freed (a turn reserved without one).
    Full,
}

/// The process slot a turn holds for a new process.
#[derive(Default)]
enum Slot {
    /// None held (its process is live, or it was handed over).
    #[default]
    None,
    /// A free slot, counted as starting for this turn's key.
    Claimed,
    /// An idle process (this key) is being stopped to make room; its slot is handed to this turn
    /// (becomes Claimed) once it is gone. It is never brought back.
    Waiting(Key),
}

#[derive(Default)]
struct Turn {
    id: u64,
    cancelled: Arc<AtomicBool>,
    start_cancel: Option<oneshot::Sender<()>>,
    /// The agent this turn runs on (None until known for turns reserved without one).
    agent: Option<AgentKind>,
    /// Started by the agent itself (no send): ended by `end_auto`.
    auto: bool,
    slot: Slot,
}

#[derive(Default)]
struct Inner {
    turns: HashMap<String, Turn>,
    sessions: HashMap<Key, Entry>,
    /// Keys whose process is being started (each holds one slot).
    starting: HashSet<Key>,
    /// Processes being stopped, by key (each still holds its slot until it is gone).
    retiring: HashMap<Key, usize>,
    /// Catalog probes running (each holds one slot).
    probes: usize,
    /// Conversations being deleted (counted: overlapping deletes), and delete-all.
    blocked: HashMap<String, usize>,
    block_all: usize,
    /// Agents being signed out (counted): no new turn or process of theirs.
    blocked_agents: HashMap<AgentKind, usize>,
    /// Agent sessions lost without a way back; a fresh start without `resume` gets a context_lost notice.
    reset: HashSet<Key>,
    /// Admitted work (turns from reservation to their end, and backends being stopped): Quit waits for zero.
    active: usize,
    /// Processes at most.
    max: usize,
    /// An idle process is being stopped to make room for catalog probes.
    probe_evicting: bool,
}

impl Inner {
    fn used(&self) -> usize {
        self.sessions.len() + self.starting.len() + self.retiring_total() + self.probes
    }

    fn retiring_total(&self) -> usize {
        self.retiring.values().sum()
    }

    fn retiring_conv(&self, conv_id: &str) -> bool {
        self.retiring.iter().any(|(k, n)| k.0 == conv_id && *n > 0)
    }

    /// Count `batch` as retiring and admitted (taken out of `sessions`/`starting` by the caller
    /// under this same lock, so its slots never look free).
    fn mark_retiring(&mut self, batch: &[(Key, Backend)]) {
        for (k, _) in batch {
            *self.retiring.entry(k.clone()).or_default() += 1;
        }
        self.active += batch.len();
    }

    /// The idle process unused the longest, taken out of service (now retiring).
    fn evict_idle(&mut self) -> Option<(Key, Backend)> {
        let victim = self.sessions.iter().filter(|(k, _)| !self.busy(k)).min_by_key(|(_, e)| e.last_used).map(|(k, _)| k.clone())?;
        let e = self.sessions.remove(&victim)?;
        self.reset.insert(victim.clone());
        let out = (victim, e.backend);
        self.mark_retiring(std::slice::from_ref(&out));
        Some(out)
    }

    /// Whether a key's process is busy with a turn (a turn whose agent is not known yet busies its whole conversation).
    fn busy(&self, k: &Key) -> bool {
        self.turns.get(&k.0).is_some_and(|t| t.agent.is_none_or(|a| a == k.1))
    }

    fn agent_refused(&self, agent: AgentKind) -> bool {
        self.blocked_agents.contains_key(&agent)
    }

    fn retiring_agent(&self, agent: AgentKind) -> bool {
        self.retiring.iter().any(|(k, n)| k.1 == agent && *n > 0)
    }

    fn refused(&self, conv_id: &str) -> bool {
        self.block_all > 0 || self.blocked.contains_key(conv_id)
    }

    /// A slot for a new process of `key`: a free one, else the idle process unused the longest is
    /// stopped (returned, to be shut down) and its slot comes to this turn once it is gone.
    fn claim(&mut self, key: &Key) -> Option<(Slot, Option<(Key, Backend)>)> {
        if self.used() < self.max {
            self.starting.insert(key.clone());
            return Some((Slot::Claimed, None));
        }
        let (victim, b) = self.evict_idle()?;
        Some((Slot::Waiting(victim.clone()), Some((victim, b))))
    }

    /// Give back a slot the turn did not use (a process being stopped for it just frees its slot).
    fn unclaim(&mut self, key: &Key, slot: Slot) {
        if let Slot::Claimed = slot {
            self.starting.remove(key);
        }
    }

    /// A process of `key` is gone: its slot goes to a turn waiting for it, else it is free.
    /// Returns whether it became free.
    fn retired(&mut self, key: &Key) -> bool {
        if let Some(n) = self.retiring.get_mut(key) {
            *n -= 1;
            if *n == 0 {
                self.retiring.remove(key);
            }
        }
        self.active -= 1;
        let waiter = self.turns.iter_mut().find(|(_, t)| matches!(&t.slot, Slot::Waiting(v) if v == key)).map(|(c, t)| {
            t.slot = Slot::Claimed;
            (c.clone(), t.agent)
        });
        match waiter {
            Some((conv, Some(agent))) => {
                self.starting.insert((conv, agent));
                false
            }
            _ => true,
        }
    }
}

/// What detached work needs of the manager: its state, and who to tell when something changes.
#[derive(Clone)]
struct Shared {
    inner: Arc<Mutex<Inner>>,
    /// Admitted work reached zero.
    idle: Arc<Notify>,
    /// A process finished stopping (a slot was handed over or freed).
    changed: Arc<Notify>,
    /// Called (outside the lock) whenever room may have appeared: waiting probes get their turn.
    on_free: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Shared {
    /// Shut down backends already counted as retiring and admitted; each hands its slot over or frees it.
    async fn retire(&self, batch: Vec<(Key, Backend)>) {
        if batch.is_empty() {
            return;
        }
        let mut set = tokio::task::JoinSet::new();
        for (k, b) in batch {
            set.spawn(async move {
                b.shutdown().await;
                k
            });
        }
        while let Some(r) = set.join_next().await {
            let Ok(k) = r else { continue };
            let (freed, idle) = {
                let mut g = self.inner.lock().unwrap();
                let freed = g.retired(&k);
                (freed, g.active == 0)
            };
            self.changed.notify_waiters();
            if idle {
                self.idle.notify_waiters();
            }
            if freed {
                self.free();
            }
        }
    }

    /// Stop them in the background (from sync code, possibly outside any Tokio runtime).
    fn retire_detached(&self, batch: Vec<(Key, Backend)>) {
        if batch.is_empty() {
            return;
        }
        let me = self.clone();
        let job = async move { me.retire(batch).await };
        match tokio::runtime::Handle::try_current() {
            Ok(h) => drop(h.spawn(job)),
            Err(_) => drop(tauri::async_runtime::spawn(job)),
        }
    }

    fn free(&self) {
        if let Some(f) = &self.on_free {
            f();
        }
    }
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
    /// No room right now, but a slot frees soon (catalog checks or processes stopping): try again.
    Wait,
}

/// A catalog probe's process slot; given back when dropped.
pub struct ProbePermit(Arc<SessionManager>);

impl Drop for ProbePermit {
    fn drop(&mut self) {
        self.0.shared.inner.lock().unwrap().probes -= 1;
        self.0.shared.free();
    }
}

pub struct SessionManager {
    command_for: CommandFor,
    opts: SpawnOpts,
    max_live: usize,
    shared: Shared,
    observer: Option<Observer>,
    telemetry: Option<TelemetrySink>,
    closing: AtomicBool,
    next_turn: AtomicU64,
}

/// Start the backend that speaks `spec.kind`'s protocol, resuming `resume` if given.
async fn backend_for(spec: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>, first: &Prompt, resume: Option<String>, telemetry: TelemetryTx) -> Result<Backend, StartError> {
    match spec.kind {
        AgentKind::Agy => Ok(Arc::new(AcpBackend::spawn_with(spec, conv_id, cwd, opts, cancel, resume, telemetry).await?)),
        AgentKind::Codex => Ok(Arc::new(CodexBackend::spawn_with(spec, conv_id, cwd, opts, cancel, resume, telemetry).await?)),
        AgentKind::Claude => Ok(Arc::new(ClaudeBackend::spawn_with(spec, conv_id, cwd, opts, cancel, first, resume, telemetry).await?)),
    }
}

/// Ends a turn: frees its reservation, gives back any slot it did not use, ends its admitted work.
struct TurnGuard<'a>(&'a SessionManager, String);
impl Drop for TurnGuard<'_> {
    fn drop(&mut self) {
        let mut g = self.0.shared.inner.lock().unwrap();
        if let Some(t) = g.turns.remove(&self.1) {
            if let Some(a) = t.agent {
                g.unclaim(&(self.1.clone(), a), t.slot);
            }
        }
        g.active -= 1;
        let idle = g.active == 0;
        drop(g);
        if idle {
            self.0.shared.idle.notify_waiters();
        }
        // The turn's process is idle now (or its slot free): waiting probes may run.
        self.0.shared.free();
    }
}

impl SessionManager {
    pub fn new(command_for: impl Fn(AgentKind) -> LaunchSpec + Send + Sync + 'static) -> Self {
        Self {
            command_for: Arc::new(command_for),
            opts: SpawnOpts::default(),
            max_live: MAX_LIVE,
            shared: Shared {
                inner: Arc::new(Mutex::new(Inner { max: MAX_LIVE, ..Inner::default() })),
                idle: Arc::new(Notify::new()),
                changed: Arc::new(Notify::new()),
                on_free: None,
            },
            observer: None,
            telemetry: None,
            closing: AtomicBool::new(false),
            next_turn: AtomicU64::new(1),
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
        self.shared.inner.lock().unwrap().max = self.max_live;
        self
    }

    /// Called whenever room may have appeared (a turn ended, a process stopped, a probe finished).
    pub fn with_on_free(mut self, f: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.shared.on_free = Some(f);
        self
    }

    pub fn with_observer(mut self, o: Observer) -> Self {
        self.observer = Some(o);
        self
    }

    /// Where agent telemetry goes (context, compaction, rate limits), tagged with the chat and agent.
    pub fn with_telemetry(mut self, sink: TelemetrySink) -> Self {
        self.telemetry = Some(sink);
        self
    }

    /// The channel for one agent process. A task tags what arrives with (chat, agent) and hands it
    /// to the sink until the channel closes, which is when the process is gone.
    fn telemetry_for(&self, conv_id: &str, agent: AgentKind) -> TelemetryTx {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Telemetry>();
        match self.telemetry.clone() {
            Some(sink) => {
                let conv_id = conv_id.to_string();
                tokio::spawn(async move {
                    while let Some(item) = rx.recv().await {
                        sink(TelemetryMsg { conv_id: conv_id.clone(), agent, item });
                    }
                });
            }
            None => drop(rx),
        }
        tx
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.shared.inner.lock().unwrap()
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

    /// No new turn and no new process of `agent` until `unblock_agent` (it is being signed out).
    /// Counted, so overlapping sign-outs each keep their gate.
    pub fn block_agent(&self, agent: AgentKind) {
        *self.lock().blocked_agents.entry(agent).or_default() += 1;
    }

    pub fn unblock_agent(&self, agent: AgentKind) {
        let mut g = self.lock();
        if let Some(n) = g.blocked_agents.get_mut(&agent) {
            *n -= 1;
            if *n == 0 {
                g.blocked_agents.remove(&agent);
            }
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
        if g.used() < self.max_live {
            g.probes += 1;
            return Some(ProbePermit(self.clone()));
        }
        // No free slot: an idle process makes room (it is resumed later if needed). The probe
        // waits until it is gone (asked again when room appears), so never more than max run.
        if !g.probe_evicting {
            if let Some(v) = g.evict_idle() {
                g.probe_evicting = true;
                drop(g);
                let me = self.clone();
                let s = self.shared.clone();
                let job = async move {
                    s.retire(vec![v]).await;
                    me.lock().probe_evicting = false;
                    me.shared.free();
                };
                match tokio::runtime::Handle::try_current() {
                    Ok(h) => drop(h.spawn(job)),
                    Err(_) => drop(tauri::async_runtime::spawn(job)),
                }
            }
        }
        None
    }

    /// Shut down backends already counted as retiring (see `Inner::mark_retiring`).
    async fn retire_counted(&self, batch: Vec<(Key, Backend)>) {
        self.shared.retire(batch).await;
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
        if self.closing.load(SeqCst) || g.refused(conv_id) || g.agent_refused(agent) || g.turns.contains_key(conv_id) {
            return Err(Reject::Busy);
        }
        let key = (conv_id.to_string(), agent);
        let (slot, victim) = if g.sessions.contains_key(&key) {
            (Slot::None, None)
        } else {
            match g.claim(&key) {
                Some(c) => c,
                // Every live process is answering; slots held by probes or stopping processes free soon.
                None if g.probes > 0 || g.retiring_total() > 0 => return Err(Reject::Wait),
                None => return Err(Reject::Limit),
            }
        };
        let id = self.next_turn.fetch_add(1, SeqCst);
        g.turns.insert(conv_id.to_string(), Turn { id, agent: Some(agent), slot, ..Turn::default() });
        g.active += 1;
        drop(g);
        // The displaced process stops now; its slot comes to this turn once it is gone.
        self.shared.retire_detached(victim.into_iter().collect());
        Ok(id)
    }

    /// Whether the conversation has a turn (reserved, starting or running).
    /// The id of the turn the conversation is running (a Stop quoting it reaches only that turn).
    pub fn turn_of(&self, conv_id: &str) -> Option<u64> {
        self.lock().turns.get(conv_id).map(|t| t.id)
    }

    /// Add a message to the turn the conversation runs now ("send now"). NoTurn while no turn runs
    /// on a live process (none, still starting, or ended meanwhile): the caller sends it later.
    pub async fn steer(&self, conv_id: &str, p: Prompt) -> Result<(), SteerError> {
        self.steer_turn(conv_id, None, None, p).await
    }

    /// The same, only into turn `turn` and only when `agent` answers it (None: any): a message
    /// written for one agent never reaches another whose turn began meanwhile.
    pub async fn steer_turn(&self, conv_id: &str, turn: Option<u64>, agent: Option<AgentKind>, p: Prompt) -> Result<(), SteerError> {
        let backend = {
            let g = self.lock();
            let meant = g.turns.get(conv_id).filter(|t| turn.is_none_or(|id| id == t.id) && (agent.is_none() || agent == t.agent));
            let Some(agent) = meant.and_then(|t| t.agent) else { return Err(SteerError::NoTurn) };
            match g.sessions.get(&(conv_id.to_string(), agent)) {
                Some(e) => e.backend.clone(),
                None => return Err(SteerError::NoTurn),
            }
        };
        backend.steer(p).await
    }

    /// The agent started a turn by itself on its live process (a background task ended): the
    /// conversation is busy until `end_auto` (a send is refused, the process is not evicted, Stop
    /// and "send now" reach it). False when a turn of the chat is already known.
    pub fn begin_auto(&self, conv_id: &str, agent: AgentKind) -> bool {
        let mut g = self.lock();
        if g.turns.contains_key(conv_id) || !g.sessions.contains_key(&(conv_id.to_string(), agent)) {
            return false;
        }
        let id = self.next_turn.fetch_add(1, SeqCst);
        g.turns.insert(conv_id.to_string(), Turn { id, agent: Some(agent), auto: true, ..Turn::default() });
        g.active += 1;
        true
    }

    /// The turn the agent started by itself ended.
    pub fn end_auto(&self, conv_id: &str) {
        let id = self.lock().turns.get(conv_id).filter(|t| t.auto).map(|t| t.id);
        if let Some(id) = id {
            self.release(conv_id, id);
        }
    }

    pub fn running(&self, conv_id: &str) -> bool {
        self.lock().turns.contains_key(conv_id)
    }

    /// Some chat has a turn reserved or running (an update must not restart under it).
    pub fn any_running(&self) -> bool {
        !self.lock().turns.is_empty()
    }

    /// Stop taking new turns, but only if none is reserved or running: checked and closed under
    /// one lock, so no turn can start in between (`reserve` checks `closing` under the same lock).
    /// `reopen` undoes it. False (and still open) when some turn holds a slot.
    pub fn close_if_idle(&self) -> bool {
        let g = self.lock();
        if !g.turns.is_empty() {
            return false;
        }
        self.closing.store(true, SeqCst);
        true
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
            self.shared.idle.notify_waiters();
        }
        self.shared.free();
    }

    /// Reserve (with a process slot) and run a turn (used by tests and simple callers).
    pub async fn send(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, text: String, tx: EventTx) {
        if self.reserve_for(conv_id, agent).is_err() {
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
            let moved = Arc::new(tokio::sync::Notify::new());
            let (hold_tx, fwd) = Self::holding(tx.clone(), held.clone(), self.observer.clone(), moved.clone());
            self.run_inner(conv_id, agent, cwd, prompt, start, hold_tx, moved).await;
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
    /// `moved` is signalled once the observer has handled a `context_moved` notice (the recorder
    /// resets the old session there), so the fresh process starts only after that.
    fn holding(tx: EventTx, held: Arc<std::sync::Mutex<Option<AgentEvent>>>, observer: Option<Observer>, moved: Arc<tokio::sync::Notify>) -> (EventTx, tokio::task::JoinHandle<()>) {
        let (h_tx, mut h_rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
        let fwd = tokio::spawn(async move {
            while let Some(ev) = h_rx.recv().await {
                match ev {
                    AgentEvent::TurnEnd { .. } | AgentEvent::Error { .. } => *held.lock().unwrap() = Some(ev),
                    other => {
                        if let Some(o) = &observer {
                            o(&other);
                        }
                        if matches!(&other, AgentEvent::Notice { code, .. } if code == "context_moved") {
                            moved.notify_one();
                        }
                        let _ = tx.send(other);
                    }
                }
            }
        });
        (h_tx, fwd)
    }

    /// The live backend for this turn, or leave to start one. A slot being handed over (an idle
    /// process stopping for this turn) and an older process of this same key still stopping are
    /// waited for first: a key never has two processes, and no more than max run at once.
    async fn prepare(&self, conv_id: &str, key: &Key) -> Prep {
        loop {
            let changed = self.shared.changed.notified();
            let (victim, dead) = {
                let mut g = self.lock();
                let closing = self.closing.load(SeqCst);
                let Some(t) = g.turns.get_mut(conv_id) else { return Prep::Cancelled };
                if closing || t.cancelled.load(SeqCst) {
                    return Prep::Cancelled;
                }
                t.agent = Some(key.1);
                let waiting = matches!(t.slot, Slot::Waiting(_));
                if waiting || g.retiring.contains_key(key) {
                    (None, None)
                } else {
                    let slot = std::mem::take(&mut g.turns.get_mut(conv_id).expect("checked").slot);
                    let entry = g.sessions.get(key).map(|e| e.backend.clone());
                    match entry {
                        Some(b) if b.is_alive() => {
                            g.unclaim(key, slot); // a slot claimed meanwhile is not needed
                            return Prep::Live(b);
                        }
                        Some(_) => {
                            // A dead process hands its slot to the new one directly.
                            let dead = g.sessions.remove(key).map(|e| e.backend);
                            g.reset.insert(key.clone());
                            if !matches!(slot, Slot::Claimed) {
                                g.starting.insert(key.clone());
                            }
                            (None, dead)
                        }
                        None => match slot {
                            Slot::Claimed => return Prep::Spawn,
                            _ => match g.claim(key) {
                                // Reserved without a slot (plain `reserve`): claimed now.
                                Some((Slot::Claimed, _)) => return Prep::Spawn,
                                Some((s, v)) => {
                                    g.turns.get_mut(conv_id).expect("checked").slot = s;
                                    (v, None)
                                }
                                None => return Prep::Full,
                            },
                        },
                    }
                }
            };
            if let Some(b) = dead {
                b.shutdown().await;
                return Prep::Spawn;
            }
            self.shared.retire_detached(victim.into_iter().collect());
            // Woken when a process finishes stopping; Stop is seen on the next look.
            let _ = tokio::time::timeout(Duration::from_millis(100), changed).await;
        }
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
        backend_for((self.command_for)(agent), conv_id.to_string(), cwd.to_path_buf(), self.opts, cancel_rx, prompt, resume, self.telemetry_for(conv_id, agent)).await
    }

    async fn run_inner(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, mut prompt: Prompt, start: Start, tx: EventTx, moved: Arc<tokio::sync::Notify>) {
        if self.closing.load(SeqCst) || self.cancelled(conv_id) {
            return Self::end_cancelled(conv_id, &tx);
        }
        let key: Key = (conv_id.to_string(), agent);
        let backend = match self.prepare(conv_id, &key).await {
            Prep::Live(b) => b,
            Prep::Cancelled => return Self::end_cancelled(conv_id, &tx),
            Prep::Full => {
                let _ = tx.send(error_event(conv_id, agent, ErrorCode::Busy));
                return;
            }
            Prep::Spawn => {
                let lost = self.lock().reset.remove(&key);
                if lost && start.resume.is_none() {
                    let _ = tx.send(AgentEvent::Notice { conv_id: conv_id.into(), code: "context_lost".into() });
                }
                let mut r = self.spawn(conv_id, agent, &cwd, &prompt, start.resume.clone()).await;
                if r.as_ref().err() == Some(&StartError::ResumeFailed) {
                    // The agent forgot the session before it got the question: start fresh and send
                    // the question with the whole history instead.
                    let _ = tx.send(AgentEvent::Notice { conv_id: conv_id.into(), code: "context_moved".into() });
                    // The old session is reset (by the observer) before the new process can report.
                    let _ = tokio::time::timeout(Duration::from_secs(5), moved.notified()).await;
                    if let Some(f) = &start.fallback {
                        match (f.0)() {
                            Some(p) => prompt = p,
                            None => {
                                self.lock().starting.remove(&key);
                                self.shared.free();
                                let _ = tx.send(error_event(conv_id, agent, ErrorCode::RequestFailed));
                                return;
                            }
                        }
                    }
                    r = self.spawn(conv_id, agent, &cwd, &prompt, None).await;
                }
                // The started process and its slot are published together (or the slot freed).
                // The started process and its slot are published together; one that started for a
                // turn stopped meanwhile keeps the slot (as retiring) until it is gone.
                let published = {
                    let mut g = self.lock();
                    g.starting.remove(&key);
                    match &r {
                        Ok(b) if !self.closing.load(SeqCst) && !g.turns.get(conv_id).is_none_or(|t| t.cancelled.load(SeqCst)) => {
                            g.sessions.insert(key.clone(), Entry { backend: b.clone(), last_used: Instant::now() });
                            true
                        }
                        Ok(b) => {
                            g.mark_retiring(&[(key.clone(), b.clone())]);
                            false
                        }
                        Err(_) => false,
                    }
                };
                if r.is_err() {
                    self.shared.free();
                }
                match r {
                    Ok(b) if published => b,
                    Ok(b) => {
                        self.retire_counted(vec![(key.clone(), b)]).await;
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
        // The mode as set now (a change made while this session was starting reaches it too).
        backend.set_permission((self.command_for)(agent).permission);
        backend.prompt(prompt, inner_tx, turn_flag).await;
        // The turn is over (ended, failed or the CLI died): a request still waiting is answered
        // now, so its waiting task lets go of the turn's events and the forwarder can finish.
        super::approval::BROKER.deny_all(conv_id);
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
                    g.mark_retiring(&[(key.clone(), backend.clone())]);
                }
                g.reset.insert(key.clone());
                same
            }
        };
        if dead {
            self.retire_counted(vec![(key, backend)]).await;
        }
    }

    /// Stop the conversation's current turn (starting or running), whichever it is.
    /// Every live session of `agent` takes `mode` from its next turn.
    pub fn set_permission(&self, agent: AgentKind, mode: crate::config::PermissionMode) {
        let g = self.lock();
        for ((_, k), e) in g.sessions.iter() {
            if *k == agent {
                e.backend.set_permission(mode);
            }
        }
    }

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
        // Only a Stop of the turn running now answers its waiting requests (a stale Stop of an
        // earlier turn returned above and touches nothing).
        super::approval::BROKER.deny_all(conv_id);
        if let Some(c) = start_cancel {
            let _ = c.send(());
        }
        // Every backend of the conversation compares the flag, so only the one running this turn acts.
        for b in backends {
            b.cancel(flag.clone()).await;
        }
        // Again now the turn is flagged and every backend cancelled: a request that came in
        // between the first sweep and the flag is answered too (ACP must answer it Cancelled).
        super::approval::BROKER.deny_all(conv_id);
        true
    }

    /// Take every process of a conversation out of service (counted as retiring); its lost-session
    /// markers go too (the id may be used again).
    fn take_conv(g: &mut Inner, conv_id: &str) -> Vec<(Key, Backend)> {
        let keys: Vec<Key> = g.sessions.keys().filter(|k| k.0 == conv_id).cloned().collect();
        let mut out = vec![];
        for k in keys {
            if let Some(e) = g.sessions.remove(&k) {
                out.push((k, e.backend));
            }
        }
        g.reset.retain(|k| k.0 != conv_id);
        g.mark_retiring(&out);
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
        if !self.forget(conv_id).await {
            return false;
        }
        // A process of this chat stopped by someone else (eviction, reap, another delete) must be
        // gone too before the chat is deleted.
        while self.lock().retiring_conv(conv_id) {
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            let changed = self.shared.changed.notified();
            let _ = tokio::time::timeout(Duration::from_millis(100), changed).await;
        }
        true
    }

    /// Stop every turn and process of `agent` (sign-out) and wait until they are gone; false when
    /// that did not happen in time (some may still run). The caller blocks the agent first.
    pub async fn discard_agent(&self, agent: AgentKind) -> bool {
        self.discard_agent_within(agent, self.opts.cancel_grace + Duration::from_secs(8)).await
    }

    pub async fn discard_agent_within(&self, agent: AgentKind, wait: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + wait;
        let convs: Vec<String> = self.lock().turns.iter().filter(|(_, t)| t.agent == Some(agent)).map(|(c, _)| c.clone()).collect();
        for c in convs {
            self.stop(&c, None).await;
        }
        while self.lock().turns.values().any(|t| t.agent == Some(agent)) {
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let batch = {
            let mut g = self.lock();
            let keys: Vec<Key> = g.sessions.keys().filter(|k| k.1 == agent).cloned().collect();
            let mut out = vec![];
            for k in keys {
                if let Some(e) = g.sessions.remove(&k) {
                    out.push((k, e.backend));
                }
            }
            g.mark_retiring(&out);
            out
        };
        self.retire_counted(batch).await;
        // Processes of this agent stopped by someone else (eviction, reap) must be gone too.
        while self.lock().retiring_agent(agent) {
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            let changed = self.shared.changed.notified();
            let _ = tokio::time::timeout(Duration::from_millis(100), changed).await;
        }
        true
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
                    g.reset.insert(k.clone());
                    out.push((k, e.backend));
                }
            }
            g.mark_retiring(&out);
            out
        };
        self.retire_counted(stale).await;
    }

    /// Refuse new turns, stop every turn and agent, and return once all agent processes are gone
    /// (true) or the wait timed out (false: some work did not finish).
    /// Take new turns again after `shutdown_all` (a quit the user put off).
    pub fn reopen(&self) {
        self.closing.store(false, SeqCst);
    }

    pub async fn shutdown_all(&self) -> bool {
        self.closing.store(true, SeqCst);
        let ids: Vec<String> = self.lock().turns.keys().cloned().collect();
        for id in ids {
            self.cancel(&id).await;
        }
        // Turns (from their reservation on) end within the cancel grace; each backend shutdown
        // takes at most ~3 s and then aborts its connection, which kills the process.
        let deadline = tokio::time::Instant::now() + self.opts.cancel_grace + Duration::from_secs(8);
        let turns_done = self.wait_idle(deadline).await;
        let all = {
            let mut g = self.lock();
            let all: Vec<(Key, Backend)> = g.sessions.drain().map(|(k, e)| (k, e.backend)).collect();
            g.mark_retiring(&all);
            all
        };
        self.retire_counted(all).await;
        let all_done = self.wait_idle(tokio::time::Instant::now() + Duration::from_secs(5)).await;
        turns_done && all_done
    }

    /// Wait until no admitted work is left; false when `deadline` came first.
    async fn wait_idle(&self, deadline: tokio::time::Instant) -> bool {
        loop {
            let notified = self.shared.idle.notified();
            if self.lock().active == 0 {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.lock().active == 0;
            }
        }
    }

    /// The Codex rate limits, read on a live Codex process (no new process). None when no Codex chat
    /// is alive or none answers.
    pub async fn live_rate_limits(&self) -> Option<serde_json::Value> {
        let backends: Vec<Backend> = self.lock().sessions.iter().filter(|(k, _)| k.1 == AgentKind::Codex).map(|(_, e)| e.backend.clone()).collect();
        for b in backends {
            if b.is_alive() {
                if let Some(v) = b.read_rate_limits().await {
                    return Some(v);
                }
            }
        }
        None
    }

    pub async fn live(&self) -> usize {
        self.lock().sessions.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing(kind: AgentKind) -> LaunchSpec {
        LaunchSpec { permission: Default::default(), kind, program: "agy-does-not-exist".into(), args: vec![], envs: vec![] }
    }

    #[tokio::test]
    async fn send_with_missing_cli_says_not_found() {
        let m = SessionManager::new(missing);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        m.send("c1", AgentKind::Agy, std::env::temp_dir(), "hi".into(), tx).await;
        match rx.recv().await {
            Some(AgentEvent::Error { code, hint, .. }) => {
                assert_eq!(code, ErrorCode::NotFound);
                let expected = if cfg!(windows) { "where agy" } else { "which agy" };
                assert_eq!(hint.as_deref(), Some(expected));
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

    #[test]
    fn any_running_sees_a_reserved_turn_until_it_is_released() {
        let m = SessionManager::new(missing);
        assert!(!m.any_running());
        let t = m.reserve("c1").unwrap();
        assert!(m.any_running());
        m.release("c1", t);
        assert!(!m.any_running());
    }

    #[test]
    fn close_if_idle_refuses_while_a_turn_runs_and_then_closes_admission() {
        let m = SessionManager::new(missing);
        let t = m.reserve("c1").unwrap();
        assert!(!m.close_if_idle());
        assert!(m.reserve("c2").is_ok(), "a refused close must leave admission open");
        m.release("c1", t);
        m.release("c2", t + 1);
        assert!(m.close_if_idle());
        assert_eq!(m.reserve("c3"), Err(Busy));
        m.reopen();
        assert!(m.reserve("c3").is_ok());
    }

    #[tokio::test]
    async fn telemetry_reaches_the_sink_tagged_with_conv_and_agent() {
        use super::super::telemetry::ContextSample;
        let got = Arc::new(Mutex::new(Vec::<TelemetryMsg>::new()));
        let g = got.clone();
        let m = SessionManager::new(missing).with_telemetry(Arc::new(move |t| g.lock().unwrap().push(t)));
        let tx = m.telemetry_for("c1", AgentKind::Codex);
        // More used than the window: passed through as it came.
        let s = ContextSample { used: 300_000, window: Some(200_000), compact_threshold: None, model: Some("m".into()) };
        tx.send(Telemetry::Context(s.clone())).unwrap();
        tx.send(Telemetry::Compacted).unwrap();
        drop(tx); // the process is gone: the forwarding task ends after the last item
        for _ in 0..100 {
            if got.lock().unwrap().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let v = got.lock().unwrap().clone();
        assert_eq!(v, vec![
            TelemetryMsg { conv_id: "c1".into(), agent: AgentKind::Codex, item: Telemetry::Context(s) },
            TelemetryMsg { conv_id: "c1".into(), agent: AgentKind::Codex, item: Telemetry::Compacted },
        ]);
    }

    #[tokio::test]
    async fn without_a_sink_telemetry_is_dropped_quietly() {
        let m = SessionManager::new(missing);
        let tx = m.telemetry_for("c1", AgentKind::Agy);
        assert!(tx.send(Telemetry::Compacted).is_err());
    }

    #[test]
    fn block_agent_refuses_new_sends_for_that_agent_only() {
        let m = SessionManager::new(missing);
        m.block_agent(AgentKind::Codex);
        assert_eq!(m.reserve_for("c1", AgentKind::Codex), Err(Reject::Busy));
        let t = m.reserve_for("c1", AgentKind::Claude).expect("another agent is not affected");
        m.release("c1", t);
        // Counted: two blocks need two unblocks.
        m.block_agent(AgentKind::Codex);
        m.unblock_agent(AgentKind::Codex);
        assert_eq!(m.reserve_for("c1", AgentKind::Codex), Err(Reject::Busy));
        m.unblock_agent(AgentKind::Codex);
        assert!(m.reserve_for("c1", AgentKind::Codex).is_ok());
        // An extra unblock does not go below zero.
        m.unblock_agent(AgentKind::Codex);
        m.block_agent(AgentKind::Codex);
        assert_eq!(m.reserve_for("c2", AgentKind::Codex), Err(Reject::Busy));
    }

    #[tokio::test]
    async fn reap_idle_on_empty_manager_is_noop() {
        let m = SessionManager::new(missing);
        m.reap_idle(Duration::from_secs(0)).await;
        assert_eq!(m.live().await, 0);
    }
}
