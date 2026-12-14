//! Agent backends per (conversation, agent); spawned on a message, reaped when idle, at most
//! `max_live` at once. A conversation has at most one turn at a time; the turn slot is reserved
//! before the command returns so Stop can always reach it.
use super::acp::{AcpBackend, SpawnOpts, StartError};
use super::claude::ClaudeBackend;
use super::codex::CodexBackend;
use super::launch::LaunchSpec;
use super::{error_event, AgentEvent, ErrorCode, EventTx, Prompt};
use crate::config::AgentKind;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, Mutex, Notify};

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

/// Live agent processes at most (all conversations and agents together).
pub const MAX_LIVE: usize = 4;

type Key = (String, AgentKind);

struct Entry {
    backend: Arc<dyn AgentBackend>,
    last_used: Instant,
}

#[derive(Default)]
struct Turn {
    id: u64,
    cancelled: Arc<AtomicBool>,
    start_cancel: Option<oneshot::Sender<()>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Busy;

/// Why a send was refused before anything ran.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Reject {
    /// The conversation already has a turn.
    Busy,
    /// A new process is needed and every live one is in the middle of a reply.
    Limit,
}

/// How a turn starts its agent when no process is live: resume this native session, and if the
/// agent no longer knows it, start fresh with `fallback` (the question plus the whole history).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    pub resume: Option<String>,
    pub fallback: Option<Prompt>,
}

pub struct SessionManager {
    command_for: CommandFor,
    opts: SpawnOpts,
    max_live: usize,
    sessions: Mutex<HashMap<Key, Entry>>,
    /// The keys of `sessions`, readable without awaiting (for the limit check in `reserve_for`).
    procs: std::sync::Mutex<HashSet<Key>>,
    turns: std::sync::Mutex<HashMap<String, Turn>>,
    /// Agent sessions lost without a way back; a fresh start without `resume` gets a context_lost notice.
    reset: std::sync::Mutex<HashSet<Key>>,
    closing: AtomicBool,
    next_turn: AtomicU64,
    /// Turns in flight plus backends being shut down; Quit waits for both to reach zero.
    active: AtomicUsize,
    idle: Notify,
}

/// Start the backend that speaks `spec.kind`'s protocol, resuming `resume` if given.
async fn backend_for(spec: LaunchSpec, conv_id: String, cwd: PathBuf, opts: SpawnOpts, cancel: oneshot::Receiver<()>, first: &Prompt, resume: Option<String>) -> Result<Arc<dyn AgentBackend>, StartError> {
    match spec.kind {
        AgentKind::Agy => Ok(Arc::new(AcpBackend::spawn_with(spec, conv_id, cwd, opts, cancel, resume).await?)),
        AgentKind::Codex => Ok(Arc::new(CodexBackend::spawn_with(spec, conv_id, cwd, opts, cancel, resume).await?)),
        AgentKind::Claude => Ok(Arc::new(ClaudeBackend::spawn_with(spec, conv_id, cwd, opts, cancel, first, resume).await?)),
    }
}

struct ActiveGuard<'a>(&'a SessionManager, String);
impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        self.0.turns.lock().unwrap().remove(&self.1);
        if self.0.active.fetch_sub(1, SeqCst) == 1 {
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
            sessions: Mutex::new(HashMap::new()),
            procs: std::sync::Mutex::new(HashSet::new()),
            turns: std::sync::Mutex::new(HashMap::new()),
            reset: std::sync::Mutex::new(HashSet::new()),
            closing: AtomicBool::new(false),
            next_turn: AtomicU64::new(1),
            active: AtomicUsize::new(0),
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

    /// Shut a backend down, counted as active work so Quit waits for the process to be gone.
    async fn retire(&self, b: Arc<dyn AgentBackend>) {
        self.active.fetch_add(1, SeqCst);
        self.retire_counted(vec![b]).await;
    }

    /// Shut down backends already counted in `active` (one count each), all at once.
    async fn retire_counted(&self, batch: Vec<Arc<dyn AgentBackend>>) {
        let n = batch.len();
        let mut set = tokio::task::JoinSet::new();
        for b in batch {
            set.spawn(async move { b.shutdown().await });
        }
        while set.join_next().await.is_some() {}
        if n > 0 && self.active.fetch_sub(n, SeqCst) == n {
            self.idle.notify_waiters();
        }
    }

    /// Remove sessions (sessions lock held by the caller) and keep `procs` in step.
    fn take(&self, s: &mut HashMap<Key, Entry>, keys: &[Key]) -> Vec<Arc<dyn AgentBackend>> {
        let mut procs = self.procs.lock().unwrap();
        keys.iter()
            .filter_map(|k| {
                procs.remove(k);
                s.remove(k).map(|e| e.backend)
            })
            .collect()
    }

    /// Reserve the conversation's turn slot (sync, before the command returns).
    /// Returns the turn's id, which a Stop must quote to reach this turn and no other.
    pub fn reserve(&self, conv_id: &str) -> Result<u64, Busy> {
        let mut t = self.turns.lock().unwrap();
        if t.contains_key(conv_id) {
            return Err(Busy);
        }
        let id = self.next_turn.fetch_add(1, SeqCst);
        t.insert(conv_id.to_string(), Turn { id, ..Turn::default() });
        Ok(id)
    }

    /// Like `reserve`, also refusing when `agent` would need a new process and every live process
    /// is busy with a reply (nothing could make room).
    pub fn reserve_for(&self, conv_id: &str, agent: AgentKind) -> Result<u64, Reject> {
        let mut t = self.turns.lock().unwrap();
        if t.contains_key(conv_id) {
            return Err(Reject::Busy);
        }
        {
            let procs = self.procs.lock().unwrap();
            let key = (conv_id.to_string(), agent);
            if !procs.contains(&key) && procs.len() >= self.max_live && procs.iter().all(|(c, _)| t.contains_key(c)) {
                return Err(Reject::Limit);
            }
        }
        let id = self.next_turn.fetch_add(1, SeqCst);
        t.insert(conv_id.to_string(), Turn { id, ..Turn::default() });
        Ok(id)
    }

    /// Whether the conversation has a turn (reserved, starting or running).
    pub fn running(&self, conv_id: &str) -> bool {
        self.turns.lock().unwrap().contains_key(conv_id)
    }

    /// Give back a slot reserved as `turn` that will not run (the send failed before starting).
    pub fn release(&self, conv_id: &str, turn: u64) {
        let mut t = self.turns.lock().unwrap();
        if t.get(conv_id).is_some_and(|x| x.id == turn) {
            t.remove(conv_id);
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
        self.turns.lock().unwrap().get(conv_id).is_some_and(|t| t.cancelled.load(SeqCst))
    }

    fn end_cancelled(conv_id: &str, tx: &EventTx) {
        let _ = tx.send(AgentEvent::TurnEnd { conv_id: conv_id.into(), stop_reason: "cancelled".into() });
    }

    /// Run a reserved turn, starting a fresh agent session if none is live.
    pub async fn run_reserved(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, prompt: Prompt, tx: EventTx) {
        self.run_with(conv_id, agent, cwd, prompt, Start::default(), tx).await;
    }

    /// Run a turn whose slot was reserved. The turn's terminal event (TurnEnd or Error) is sent
    /// only after the slot is free, so a follow-up sent on it is accepted.
    pub async fn run_with(&self, conv_id: &str, agent: AgentKind, cwd: PathBuf, prompt: Prompt, start: Start, tx: EventTx) {
        self.active.fetch_add(1, SeqCst);
        let held = Arc::new(std::sync::Mutex::new(None::<AgentEvent>));
        {
            let _guard = ActiveGuard(self, conv_id.to_string());
            let (hold_tx, fwd) = Self::holding(tx.clone(), held.clone());
            self.run_inner(conv_id, agent, cwd, prompt, start, hold_tx).await;
            let _ = fwd.await; // every event of the turn has been forwarded or held
        }
        if let Some(ev) = held.lock().unwrap().take() {
            let _ = tx.send(ev);
        }
    }

    /// A sender that forwards events but keeps the last terminal one for later.
    fn holding(tx: EventTx, held: Arc<std::sync::Mutex<Option<AgentEvent>>>) -> (EventTx, tokio::task::JoinHandle<()>) {
        let (h_tx, mut h_rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
        let (fwd_tx, held2) = (tx, held);
        let fwd = tokio::spawn(async move {
            while let Some(ev) = h_rx.recv().await {
                match ev {
                    AgentEvent::TurnEnd { .. } | AgentEvent::Error { .. } => *held2.lock().unwrap() = Some(ev),
                    other => {
                        let _ = fwd_tx.send(other);
                    }
                }
            }
        });
        (h_tx, fwd)
    }

    /// Before a new process starts: if `max_live` are live, stop the one idle the longest.
    async fn make_room(&self, key: &Key) {
        let victim = {
            let mut s = self.sessions.lock().await;
            if s.len() < self.max_live || s.contains_key(key) {
                return;
            }
            let busy: HashSet<String> = self.turns.lock().unwrap().keys().cloned().collect();
            let Some(k) = s.iter().filter(|(k, _)| !busy.contains(&k.0)).min_by_key(|(_, e)| e.last_used).map(|(k, _)| k.clone()) else { return };
            self.reset.lock().unwrap().insert(k.clone());
            let b = self.take(&mut s, std::slice::from_ref(&k));
            self.active.fetch_add(b.len(), SeqCst);
            b
        };
        self.retire_counted(victim).await;
    }

    /// Spawn for this turn (its Stop can abort the start).
    async fn spawn(&self, conv_id: &str, agent: AgentKind, cwd: &std::path::Path, prompt: &Prompt, resume: Option<String>) -> Result<Arc<dyn AgentBackend>, StartError> {
        let (cancel_tx, cancel_rx) = oneshot::channel();
        if let Some(t) = self.turns.lock().unwrap().get_mut(conv_id) {
            t.start_cancel = Some(cancel_tx);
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

        // Reuse a live backend; a dead one is dropped (the next start resumes or loses context).
        let existing = self.sessions.lock().await.get(&key).map(|e| e.backend.clone());
        let existing = match existing {
            Some(b) if b.is_alive() => Some(b),
            Some(b) => {
                {
                    let mut s = self.sessions.lock().await;
                    self.take(&mut s, std::slice::from_ref(&key));
                }
                self.retire(b).await;
                self.reset.lock().unwrap().insert(key.clone());
                None
            }
            None => None,
        };
        let backend = match existing {
            Some(b) => b,
            None => {
                let lost = self.reset.lock().unwrap().remove(&key);
                if lost && start.resume.is_none() {
                    let _ = tx.send(AgentEvent::Notice { conv_id: conv_id.into(), code: "context_lost".into() });
                }
                self.make_room(&key).await;
                let mut r = self.spawn(conv_id, agent, &cwd, &prompt, start.resume.clone()).await;
                if r.as_ref().err() == Some(&StartError::ResumeFailed) {
                    // The agent forgot the session before it got the question: start fresh and send
                    // the question with the whole history instead.
                    let _ = tx.send(AgentEvent::Notice { conv_id: conv_id.into(), code: "context_moved".into() });
                    if let Some(f) = start.fallback.clone() {
                        prompt = f;
                    }
                    r = self.spawn(conv_id, agent, &cwd, &prompt, None).await;
                }
                match r {
                    Ok(b) => {
                        if self.closing.load(SeqCst) || self.cancelled(conv_id) {
                            self.retire(b).await;
                            return Self::end_cancelled(conv_id, &tx);
                        }
                        let mut s = self.sessions.lock().await;
                        s.insert(key.clone(), Entry { backend: b.clone(), last_used: Instant::now() });
                        self.procs.lock().unwrap().insert(key.clone());
                        b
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

        let turn_flag = match self.turns.lock().unwrap().get(conv_id) {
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
        if let Some(e) = self.sessions.lock().await.get_mut(&key) {
            e.last_used = Instant::now();
        }
        if !backend.is_alive() {
            {
                let mut s = self.sessions.lock().await;
                self.take(&mut s, std::slice::from_ref(&key));
            }
            self.retire(backend).await;
            self.reset.lock().unwrap().insert(key);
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
        let (start_cancel, flag) = {
            let mut t = self.turns.lock().unwrap();
            match t.get_mut(conv_id) {
                Some(turn) if only.is_none_or(|id| id == turn.id) => {
                    turn.cancelled.store(true, SeqCst);
                    (turn.start_cancel.take(), turn.cancelled.clone())
                }
                _ => return false,
            }
        };
        if let Some(c) = start_cancel {
            let _ = c.send(());
        }
        // Every backend of the conversation compares the flag, so only the one running this turn acts.
        let bs: Vec<_> = self.sessions.lock().await.iter().filter(|(k, _)| k.0 == conv_id).map(|(_, e)| e.backend.clone()).collect();
        for b in bs {
            b.cancel(flag.clone()).await;
        }
        true
    }

    fn keys_of(s: &HashMap<Key, Entry>, conv_id: &str) -> Vec<Key> {
        s.keys().filter(|k| k.0 == conv_id).cloned().collect()
    }

    /// The user discarded this chat: stop its agents now instead of waiting for the reaper.
    /// Refused (false) while the chat has a turn.
    pub async fn forget(&self, conv_id: &str) -> bool {
        let bs = {
            let mut s = self.sessions.lock().await;
            if self.closing.load(SeqCst) || self.turns.lock().unwrap().contains_key(conv_id) {
                return false;
            }
            let keys = Self::keys_of(&s, conv_id);
            {
                let mut reset = self.reset.lock().unwrap();
                for k in &keys {
                    reset.remove(k);
                }
            }
            let bs = self.take(&mut s, &keys);
            self.active.fetch_add(bs.len(), SeqCst); // counted before the lock is released, so Quit waits
            bs
        };
        self.retire_counted(bs).await;
        true
    }

    /// The conversation is deleted: stop its turn (if any), then every agent it has.
    pub async fn discard(&self, conv_id: &str) {
        self.cancel(conv_id).await;
        let deadline = tokio::time::Instant::now() + self.opts.cancel_grace + Duration::from_secs(8);
        while self.turns.lock().unwrap().contains_key(conv_id) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.forget(conv_id).await;
    }

    /// Stop agents with no turn whose last turn ended more than `idle` ago.
    pub async fn reap_idle(&self, idle: Duration) {
        if self.closing.load(SeqCst) {
            return;
        }
        let stale: Vec<Arc<dyn AgentBackend>> = {
            // Hold the sessions lock while checking turns: a send reserves before it looks up its
            // session, so a reserved conversation is never taken from under its new turn.
            let mut s = self.sessions.lock().await;
            if self.closing.load(SeqCst) {
                return;
            }
            let busy: HashSet<String> = self.turns.lock().unwrap().keys().cloned().collect();
            let keys: Vec<Key> = s.iter().filter(|(k, e)| !busy.contains(&k.0) && e.last_used.elapsed() >= idle).map(|(k, _)| k.clone()).collect();
            self.reset.lock().unwrap().extend(keys.iter().cloned());
            let batch = self.take(&mut s, &keys);
            // Count the whole batch before the lock is released, so Quit sees it.
            self.active.fetch_add(batch.len(), SeqCst);
            batch
        };
        self.retire_counted(stale).await;
    }

    /// Refuse new turns, stop every turn and agent, and return only when all agent processes are gone.
    pub async fn shutdown_all(&self) {
        self.closing.store(true, SeqCst);
        let ids: Vec<String> = self.turns.lock().unwrap().keys().cloned().collect();
        for id in ids {
            self.cancel(&id).await;
        }
        // Turns end within the cancel grace; each backend shutdown takes at most ~3 s and then
        // aborts its connection, which kills the process. Wait for all of it.
        let deadline = tokio::time::Instant::now() + self.opts.cancel_grace + Duration::from_secs(8);
        loop {
            let notified = self.idle.notified();
            if self.active.load(SeqCst) == 0 || tokio::time::timeout_at(deadline, notified).await.is_err() {
                break;
            }
        }
        let all: Vec<_> = {
            let mut s = self.sessions.lock().await;
            self.procs.lock().unwrap().clear();
            let all: Vec<_> = s.drain().map(|(_, e)| e.backend).collect();
            self.active.fetch_add(all.len(), SeqCst);
            all
        };
        self.retire_counted(all).await;
        // Anything still retiring elsewhere (e.g. a reaper batch) finishes before we return.
        loop {
            let notified = self.idle.notified();
            if self.active.load(SeqCst) == 0 || tokio::time::timeout(Duration::from_secs(5), notified).await.is_err() {
                break;
            }
        }
    }

    pub async fn live(&self) -> usize {
        self.sessions.lock().await.len()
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
