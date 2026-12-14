//! Short probes that take a process slot like a chat does: never one a running chat holds, never
//! two for the same agent, and always waiting (not evicting) when every slot answers.
//!
//! The only standalone probe is Codex's: `initialize`, `account/read`, `account/rateLimits/read`.
//! It runs when nothing else would read them (a Codex catalog probe reads all three itself, and a
//! live Codex chat answers the limits on its own process). It is queued behind the gate, retried
//! from `kick` (every capacity change calls it), cut off after the limit and stopped on Quit.
use super::catalog::{read_codex_extras, CatalogStore, Gate};
use super::launch::LaunchSpec;
use crate::config::AgentKind;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A standalone probe is cut off after this long.
pub const PROBE_LIMIT: Duration = Duration::from_secs(20);

struct Waiting {
    spec: LaunchSpec,
    cwd: PathBuf,
}

#[derive(Default)]
struct State {
    pending: HashMap<AgentKind, Waiting>,
    running: HashMap<AgentKind, tauri::async_runtime::JoinHandle<()>>,
    /// Bumped per run: a finishing run only clears its own entry.
    runs: HashMap<AgentKind, u64>,
}

pub struct ProbeHub {
    gate: Gate,
    catalogs: Arc<CatalogStore>,
    limit: Duration,
    state: Mutex<State>,
    /// Pids of running probes (Quit waits until they are gone).
    live: Arc<Mutex<HashSet<u32>>>,
    closing: AtomicBool,
    next_run: std::sync::atomic::AtomicU64,
}

impl ProbeHub {
    pub fn new(gate: Gate, catalogs: Arc<CatalogStore>) -> Arc<Self> {
        Self::with_timeout(gate, catalogs, PROBE_LIMIT)
    }

    pub fn with_timeout(gate: Gate, catalogs: Arc<CatalogStore>, limit: Duration) -> Arc<Self> {
        Arc::new(ProbeHub { gate, catalogs, limit, state: Mutex::default(), live: Default::default(), closing: AtomicBool::new(false), next_run: Default::default() })
    }

    /// Read Codex's account and limits in a process of its own. Nothing happens when a Codex
    /// catalog probe runs or waits (its extras cover this) or one of ours already does.
    pub fn request_codex(self: &Arc<Self>, spec: LaunchSpec, cwd: PathBuf) {
        if self.closing.load(SeqCst) || self.catalogs.is_sealed(AgentKind::Codex) || self.catalogs.probing(AgentKind::Codex) {
            return;
        }
        {
            let mut st = self.state.lock().unwrap();
            if st.pending.contains_key(&AgentKind::Codex) || st.running.contains_key(&AgentKind::Codex) {
                return;
            }
            st.pending.insert(AgentKind::Codex, Waiting { spec, cwd });
        }
        self.start_waiting();
    }

    /// Room may have appeared (a chat's turn ended, a slot came back): catalog probes first, then ours.
    pub fn kick(self: &Arc<Self>) {
        self.catalogs.kick();
        self.start_waiting();
    }

    /// Drop what waits and stop what runs for `agent` (e.g. after sign-out); returns when the run
    /// has ended and its process is gone, so nothing of it can still arrive.
    pub async fn cancel_agent(&self, agent: AgentKind) {
        let run = {
            let mut st = self.state.lock().unwrap();
            st.pending.remove(&agent);
            st.running.remove(&agent)
        };
        if let Some(h) = run {
            h.abort();
            let _ = h.await;
            self.wait_gone().await;
        }
    }

    /// Wait (up to 2 s) until the processes of probes that ended are gone.
    async fn wait_gone(&self) {
        let pids: Vec<u32> = self.live.lock().unwrap().drain().collect();
        for _ in 0..100 {
            if !pids.iter().any(|p| super::catalog::process_running(*p)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn start_waiting(self: &Arc<Self>) {
        let mut st = self.state.lock().unwrap();
        if self.closing.load(SeqCst) {
            return;
        }
        let agents: Vec<AgentKind> = st.pending.keys().copied().collect();
        for agent in agents {
            if st.running.contains_key(&agent) {
                continue;
            }
            if agent == AgentKind::Codex && self.catalogs.is_sealed(agent) {
                st.pending.remove(&agent);
                continue;
            }
            // A catalog probe appeared meanwhile: it reads the same things.
            if agent == AgentKind::Codex && self.catalogs.probing(AgentKind::Codex) {
                st.pending.remove(&agent);
                continue;
            }
            // Only a free slot counts: nothing is stopped to make room.
            let Some(permit) = (self.gate)() else { break };
            let Some(w) = st.pending.remove(&agent) else { continue };
            let run = self.next_run.fetch_add(1, SeqCst);
            st.runs.insert(agent, run);
            let me = self.clone();
            let epoch = self.catalogs.epoch(agent);
            let h = tauri::async_runtime::spawn(async move {
                let found = read_codex_extras(&w.spec, &w.cwd, me.limit, &me.live).await;
                if let Some(x) = found {
                    me.catalogs.report_extras(epoch, x);
                }
                {
                    let mut st = me.state.lock().unwrap();
                    if st.runs.get(&agent) == Some(&run) {
                        st.running.remove(&agent);
                    }
                }
                // The slot goes back first (that wakes waiting probes), then anything queued here.
                drop(permit);
                me.kick();
            });
            st.running.insert(agent, h);
        }
    }

    /// Quit: nothing new starts; running probes are stopped and gone when this returns.
    pub async fn shutdown(&self) {
        let runs: Vec<_> = {
            let mut st = self.state.lock().unwrap();
            self.closing.store(true, SeqCst);
            st.pending.clear();
            st.running.drain().map(|(_, h)| h).collect()
        };
        for h in &runs {
            h.abort();
        }
        for h in runs {
            let _ = h.await;
        }
        self.wait_gone().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::catalog::{CatalogStore, CodexExtras};
    use crate::agent::manager::SessionManager;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn spec(envs: &[(&str, String)]) -> LaunchSpec {
        let f = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-codex.mjs");
        LaunchSpec { kind: AgentKind::Codex, program: "node".into(), args: vec![f.display().to_string()], envs: envs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
    }

    fn pids(log: &Path) -> Vec<u32> {
        std::fs::read_to_string(log).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("pid:")).filter_map(|p| p.trim().parse().ok()).collect()
    }

    fn running(pid: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "))
    }

    async fn gone(pid: u32) -> bool {
        for _ in 0..80 {
            if !running(pid) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        false
    }

    async fn first_pid(log: &Path) -> u32 {
        for _ in 0..200 {
            if let Some(p) = pids(log).first() {
                return *p;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("no probe process started");
    }

    /// A catalog store that records the extras it is handed.
    fn catalogs() -> (Arc<CatalogStore>, Arc<Mutex<Vec<CodexExtras>>>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let got: Arc<Mutex<Vec<CodexExtras>>> = Default::default();
        let g = got.clone();
        let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1000).with_extras(Arc::new(move |x| g.lock().unwrap().push(x))));
        (store, got, dir)
    }

    /// A gate that gives out up to `slots` permits; `held` counts the ones alive.
    struct Slot(Arc<AtomicUsize>);
    impl Drop for Slot {
        fn drop(&mut self) {
            self.0.fetch_sub(1, SeqCst);
        }
    }
    fn counting_gate(slots: usize, held: Arc<AtomicUsize>) -> Gate {
        Arc::new(move || {
            if held.load(SeqCst) >= slots {
                return None;
            }
            held.fetch_add(1, SeqCst);
            Some(Box::new(Slot(held.clone())) as Box<dyn std::any::Any + Send>)
        })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn standalone_probe_is_skipped_while_a_catalog_probe_runs() {
        let log = tempfile::NamedTempFile::new().unwrap();
        let (cat, got, _d) = catalogs();
        let hub = ProbeHub::new(counting_gate(4, Default::default()), cat.clone());
        // A catalog probe of Codex is running: its extras cover the ask.
        assert!(cat.begin(AgentKind::Codex));
        hub.request_codex(spec(&[("FAKE_LOG", log.path().display().to_string())]), std::env::temp_dir());
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(pids(log.path()).is_empty(), "no second process");
        // It is not left waiting either: nothing starts when the catalog probe ends.
        cat.end(AgentKind::Codex);
        hub.kick();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(pids(log.path()).is_empty());
        assert!(got.lock().unwrap().is_empty());
        hub.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn standalone_probe_waits_for_a_free_slot_and_runs_on_kick() {
        let log = tempfile::NamedTempFile::new().unwrap();
        let (cat, got, _d) = catalogs();
        let held = Arc::new(AtomicUsize::new(0));
        let open = Arc::new(AtomicBool::new(false));
        let (h2, o2) = (held.clone(), open.clone());
        let gate: Gate = Arc::new(move || {
            if !o2.load(SeqCst) {
                return None;
            }
            h2.fetch_add(1, SeqCst);
            Some(Box::new(Slot(h2.clone())) as Box<dyn std::any::Any + Send>)
        });
        let hub = ProbeHub::new(gate, cat);
        let s = spec(&[("FAKE_LOG", log.path().display().to_string())]);
        hub.request_codex(s.clone(), std::env::temp_dir());
        hub.request_codex(s, std::env::temp_dir()); // at most one per agent
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(pids(log.path()).is_empty(), "no slot: no process");
        open.store(true, SeqCst);
        hub.kick();
        for _ in 0..200 {
            if !got.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let x = got.lock().unwrap().clone();
        assert_eq!(x.len(), 1, "exactly one probe result");
        assert_eq!(x[0].account.as_ref().map(|a| a.signed_in), Some(true));
        assert_eq!(x[0].rate_limits.as_ref().unwrap()["rateLimits"]["primary"]["usedPercent"], 42);
        assert_eq!(pids(log.path()).len(), 1, "one process for account and limits");
        // The slot is given back once the probe is over.
        for _ in 0..100 {
            if held.load(SeqCst) == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(held.load(SeqCst), 0);
        hub.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn probe_never_evicts_an_answering_chat() {
        let log = tempfile::NamedTempFile::new().unwrap();
        let envs = vec![("FAKE_LOG".to_string(), log.path().display().to_string()), ("FAKE_HANG_TURN".to_string(), "1".to_string())];
        let mgr = Arc::new(SessionManager::new(move |_| spec(&envs.iter().map(|(k, v)| (k.as_str(), v.clone())).collect::<Vec<_>>())));
        let (cat, got, _d) = catalogs();
        let m = mgr.clone();
        let gate: Gate = Arc::new(move || m.probe_permit().map(|p| Box::new(p) as Box<dyn std::any::Any + Send>));
        let hub = ProbeHub::new(gate, cat);
        // Four chats, each in the middle of an answer.
        for i in 0..4 {
            let (m, (tx, _rx)) = (mgr.clone(), tokio::sync::mpsc::unbounded_channel());
            tokio::spawn(async move {
                let _keep = _rx;
                m.send(&format!("c{i}"), AgentKind::Codex, std::env::temp_dir(), "hi".into(), tx).await;
            });
        }
        for _ in 0..200 {
            if pids(log.path()).len() == 4 && mgr.live().await == 4 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(pids(log.path()).len(), 4, "four chats running");
        hub.request_codex(spec(&[("FAKE_LOG", log.path().display().to_string())]), std::env::temp_dir());
        hub.kick();
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(pids(log.path()).len(), 4, "no fifth process");
        assert_eq!(mgr.live().await, 4, "no chat was stopped for the probe");
        assert!(pids(log.path()).iter().all(|p| running(*p)), "every chat process is still running");
        assert!(got.lock().unwrap().is_empty());
        hub.shutdown().await;
        mgr.shutdown_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn shutdown_kills_a_hung_probe() {
        let log = tempfile::NamedTempFile::new().unwrap();
        let (cat, _got, _d) = catalogs();
        let held = Arc::new(AtomicUsize::new(0));
        let hub = ProbeHub::new(counting_gate(4, held.clone()), cat);
        hub.request_codex(spec(&[("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]), std::env::temp_dir());
        let pid = first_pid(log.path()).await;
        tokio::time::timeout(Duration::from_secs(3), hub.shutdown()).await.expect("shutdown hung");
        assert!(!running(pid), "probe {pid} outlived Quit");
        assert_eq!(held.load(SeqCst), 0, "slot given back");
        // Nothing starts after Quit.
        hub.request_codex(spec(&[("FAKE_LOG", log.path().display().to_string())]), std::env::temp_dir());
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(pids(log.path()).len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn probe_times_out_after_the_limit() {
        let log = tempfile::NamedTempFile::new().unwrap();
        let (cat, got, _d) = catalogs();
        let held = Arc::new(AtomicUsize::new(0));
        let hub = ProbeHub::with_timeout(counting_gate(4, held.clone()), cat, Duration::from_millis(500));
        hub.request_codex(spec(&[("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]), std::env::temp_dir());
        let pid = first_pid(log.path()).await;
        assert!(gone(pid).await, "hung probe {pid} still running after the limit");
        for _ in 0..100 {
            if held.load(SeqCst) == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(held.load(SeqCst), 0, "slot given back");
        assert!(got.lock().unwrap().is_empty(), "a timed-out probe reports nothing");
        // A new ask is possible afterwards.
        hub.request_codex(spec(&[("FAKE_LOG", log.path().display().to_string())]), std::env::temp_dir());
        for _ in 0..200 {
            if !got.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(got.lock().unwrap().len(), 1);
        hub.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancel_agent_returns_when_the_probe_process_is_gone() {
        let log = tempfile::NamedTempFile::new().unwrap();
        let (cat, got, _d) = catalogs();
        let held = Arc::new(AtomicUsize::new(0));
        let hub = ProbeHub::new(counting_gate(4, held.clone()), cat);
        hub.request_codex(spec(&[("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]), std::env::temp_dir());
        let pid = first_pid(log.path()).await;
        tokio::time::timeout(Duration::from_secs(5), hub.cancel_agent(AgentKind::Codex)).await.expect("cancel hung");
        assert!(!running(pid), "probe {pid} still runs after cancel_agent returned");
        assert!(got.lock().unwrap().is_empty());
        hub.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_sealed_agent_starts_no_probe_and_a_stale_result_is_dropped() {
        let log = tempfile::NamedTempFile::new().unwrap();
        let (cat, got, _d) = catalogs();
        let hub = ProbeHub::new(counting_gate(4, Default::default()), cat.clone());
        cat.seal(AgentKind::Codex);
        hub.request_codex(spec(&[("FAKE_LOG", log.path().display().to_string())]), std::env::temp_dir());
        hub.kick();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(pids(log.path()).is_empty(), "no probe while the agent is signed out");
        // A result of a probe that started before the seal is not delivered, even after unseal.
        let started = cat.epoch(AgentKind::Codex);
        let late = || CodexExtras { account: None, rate_limits: None, ..Default::default() };
        cat.unseal(AgentKind::Codex);
        cat.report_extras(started - 1, late());
        assert!(got.lock().unwrap().is_empty(), "an old account's result arrived");
        cat.report_extras(cat.epoch(AgentKind::Codex), late());
        assert_eq!(got.lock().unwrap().len(), 1, "a fresh probe reports");
        // Open again: the ask runs.
        hub.request_codex(spec(&[("FAKE_LOG", log.path().display().to_string())]), std::env::temp_dir());
        for _ in 0..200 {
            if !pids(log.path()).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(pids(log.path()).len(), 1);
        hub.shutdown().await;
    }
}
