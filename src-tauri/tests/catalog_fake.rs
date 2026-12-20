use edgemate_lib::agent::catalog::{fetch, CatalogStatus, CatalogStore};
use std::sync::Arc;
use edgemate_lib::agent::launch::LaunchSpec;
use edgemate_lib::config::AgentKind;
use std::path::PathBuf;
use std::time::Duration;

/// The limit for a CLI that hangs on purpose. It must leave the fake CLI time to start and log its
/// pid (and a non-hanging call time to answer) on a loaded machine, where starting a fresh .exe
/// can take more than 500 ms; the tests then fail with "no pid logged" or a wrong status.
const HANG_LIMIT: Duration = Duration::from_secs(2);

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name).display().to_string()
}

fn spec(kind: AgentKind, envs: &[(&str, String)]) -> LaunchSpec {
    let file = match kind {
        AgentKind::Agy => "fake-acp-agent.mjs",
        AgentKind::Codex => "fake-codex.mjs",
        AgentKind::Claude => "fake-claude.mjs",
    };
    LaunchSpec { permission: Default::default(), kind, program: "node".into(), args: vec![fixture(file)], envs: envs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
}

const T: Duration = Duration::from_secs(10);

#[tokio::test]
async fn codex_catalog_lists_visible_models_with_efforts() {
    let c = fetch(&spec(AgentKind::Codex, &[]), &std::env::temp_dir(), T).await;
    assert_eq!(c.status, CatalogStatus::Ready);
    let ids: Vec<_> = c.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["gpt-a", "gpt-b"]);
    assert_eq!(c.models[0].name, "GPT-A");
    assert_eq!(c.models[0].efforts, ["low", "max"]);
    assert_eq!(c.models[0].default_effort.as_deref(), Some("low"));
    assert!(c.models[0].images && !c.models[1].images);
    assert!(c.models[1].is_default && !c.models[0].is_default);
}

#[tokio::test]
async fn codex_catalog_offers_compact_run_on_the_chats_thread() {
    // Codex reports no commands in app-server mode: Edgemate offers the ones it runs itself.
    let c = fetch(&spec(AgentKind::Codex, &[]), &std::env::temp_dir(), T).await;
    let names: Vec<_> = c.commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["compact"]);
}

#[tokio::test]
async fn codex_catalog_lists_enabled_skills() {
    let c = fetch(&spec(AgentKind::Codex, &[]), &std::env::temp_dir(), T).await;
    let names: Vec<_> = c.skills.iter().map(|s| (s.name.as_str(), s.path.as_str())).collect();
    assert_eq!(names, [("deploy", "/s/deploy/SKILL.md")]);
}

#[tokio::test]
async fn claude_catalog_reads_models_and_commands() {
    let c = fetch(&spec(AgentKind::Claude, &[]), &std::env::temp_dir(), T).await;
    assert_eq!(c.status, CatalogStatus::Ready);
    let ids: Vec<_> = c.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["default", "sonnet"], "overflow models are hidden");
    assert_eq!(c.models[0].name, "Default (recommended)");
    assert!(c.models[0].is_default);
    assert_eq!(c.models[1].efforts, ["low", "high"]);
    assert_eq!(c.commands.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["review"]);
}

#[tokio::test]
async fn agy_catalog_reads_config_options_and_commands() {
    let c = fetch(&spec(AgentKind::Agy, &[]), &std::env::temp_dir(), T).await;
    assert_eq!(c.status, CatalogStatus::Ready);
    let ids: Vec<_> = c.models.iter().map(|m| (m.id.as_str(), m.name.as_str(), m.is_default)).collect();
    assert_eq!(ids, [("gemini-4-neon", "Gemini 4 Neon", true), ("claude-opus-5-5", "Claude Opus 5.5", false)]);
    assert_eq!(c.models[0].efforts, ["low", "high"]);
    assert_eq!(c.models[0].default_effort.as_deref(), Some("high"));
    assert!(c.models[0].images);
    assert_eq!(c.commands.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["plan", "goal"]);
}

#[tokio::test]
async fn signed_out_cli_is_reported() {
    let c = fetch(&spec(AgentKind::Codex, &[("FAKE_SIGNED_OUT", "1".into())]), &std::env::temp_dir(), T).await;
    assert_eq!(c.status, CatalogStatus::SignedOut);
    let c = fetch(&spec(AgentKind::Claude, &[("FAKE_SIGNED_OUT", "1".into())]), &std::env::temp_dir(), T).await;
    assert_eq!(c.status, CatalogStatus::SignedOut);
}

#[tokio::test]
async fn missing_cli_is_not_found() {
    let s = LaunchSpec { permission: Default::default(), kind: AgentKind::Codex, program: "codex-does-not-exist".into(), args: vec![], envs: vec![] };
    assert_eq!(fetch(&s, &std::env::temp_dir(), T).await.status, CatalogStatus::NotFound);
}

#[tokio::test]
async fn hung_probe_times_out_and_is_killed() {
    let log = tempfile::NamedTempFile::new().unwrap();
    for kind in [AgentKind::Codex, AgentKind::Claude, AgentKind::Agy] {
        std::fs::write(log.path(), "").unwrap();
        let s = spec(kind, &[("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
        let c = fetch(&s, &std::env::temp_dir(), HANG_LIMIT).await;
        assert_eq!(c.status, CatalogStatus::Failed, "{kind:?}");
        let pid: u32 = std::fs::read_to_string(log.path()).unwrap().lines().find(|l| l.starts_with("pid:")).unwrap()[4..].trim().parse().unwrap();
        let mut gone = false;
        for _ in 0..40 {
            if !edgemate_lib::agent::process::process_running(pid) {
                gone = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(gone, "{kind:?} probe {pid} still running");
    }
}

#[tokio::test]
async fn claude_initialize_error_is_failed_not_ready() {
    let c = fetch(&spec(AgentKind::Claude, &[("FAKE_INIT_ERR", "1".into())]), &std::env::temp_dir(), T).await;
    assert_eq!(c.status, CatalogStatus::Failed);
}

#[tokio::test]
async fn agy_auth_error_is_signed_out() {
    let c = fetch(&spec(AgentKind::Agy, &[("FAKE_AUTH_NEW", "1".into())]), &std::env::temp_dir(), T).await;
    assert_eq!(c.status, CatalogStatus::SignedOut);
}

#[tokio::test]
async fn the_probe_remembers_its_folder() {
    let d = tempfile::tempdir().unwrap();
    let c = fetch(&spec(AgentKind::Codex, &[]), d.path(), T).await;
    assert_eq!(c.cwd, d.path().display().to_string());
}

#[tokio::test]
async fn quit_kills_a_hung_probe() {
    let log = tempfile::NamedTempFile::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1_000));
    let s = spec(AgentKind::Codex, &[("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    assert!(store.refresh(s, std::env::temp_dir(), Duration::from_secs(60), |_| {}));
    let mut pid = None;
    for _ in 0..100 {
        pid = std::fs::read_to_string(log.path()).unwrap().lines().find(|l| l.starts_with("pid:")).map(|l| l[4..].trim().parse::<u32>().unwrap());
        if pid.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let pid = pid.expect("probe never started");
    tokio::time::timeout(Duration::from_secs(3), store.shutdown()).await.expect("shutdown hung");
    // Gone (not merely signalled) by the time shutdown returns.
    let alive = edgemate_lib::agent::process::process_running(pid);
    assert!(!alive, "probe {pid} outlived Quit");
    assert!(!store.refresh(spec(AgentKind::Codex, &[]), std::env::temp_dir(), T, |_| {}), "no probe may start after Quit");
}

#[tokio::test]
async fn every_outcome_carries_its_time() {
    let s = LaunchSpec { permission: Default::default(), kind: AgentKind::Codex, program: "codex-does-not-exist".into(), args: vec![], envs: vec![] };
    assert!(fetch(&s, &std::env::temp_dir(), T).await.fetched_at > 0);
}

#[tokio::test]
async fn a_folder_asked_during_a_probe_is_probed_next() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), edgemate_lib::agent::catalog::now_secs));
    let slow = spec(AgentKind::Codex, &[("FAKE_INIT_DELAY", "300".into())]);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let t1 = tx.clone();
    assert!(store.refresh(slow.clone(), a.path().to_path_buf(), T, move |c| { let _ = t1.send(c.cwd); }));
    let t2 = tx.clone();
    assert!(!store.refresh(slow, b.path().to_path_buf(), T, move |c| { let _ = t2.send(c.cwd); }), "one probe at a time");
    let want = b.path().display().to_string();
    let got = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if rx.recv().await == Some(want.clone()) {
                break;
            }
        }
    })
    .await;
    assert!(got.is_ok(), "the folder asked during a probe was never probed");
    assert_eq!(store.get(AgentKind::Codex, &want).0.cwd, want);
}

#[tokio::test(flavor = "multi_thread")]
async fn probes_wait_for_a_free_process_slot() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1000));
    let free = Arc::new(AtomicBool::new(false));
    let f2 = free.clone();
    store.set_gate(Arc::new(move || if f2.load(SeqCst) { Some(Box::new(()) as Box<dyn std::any::Any + Send>) } else { None }));
    let (tx, rx) = tokio::sync::oneshot::channel();
    assert!(!store.refresh(spec(AgentKind::Codex, &[]), std::env::temp_dir(), T, move |c| {
        let _ = tx.send(c);
    }), "no slot: the probe waits");
    tokio::time::sleep(Duration::from_millis(300)).await;
    free.store(true, SeqCst);
    store.kick();
    let c = tokio::time::timeout(Duration::from_secs(10), rx).await.expect("probe ran once a slot was free").unwrap();
    assert_eq!(c.status, CatalogStatus::Ready);
}

#[test]
fn each_folder_keeps_its_own_catalog() {
    use edgemate_lib::agent::catalog::{Catalog, SkillInfo};
    let d = tempfile::tempdir().unwrap();
    let store = CatalogStore::new(d.path().to_path_buf(), || 1000);
    for dir in ["/a", "/b"] {
        store.note_attempt(AgentKind::Codex, dir);
        let mut c = Catalog::empty(AgentKind::Codex, CatalogStatus::Ready);
        c.cwd = dir.into();
        c.fetched_at = 1000;
        c.skills = vec![SkillInfo { name: "review".into(), description: String::new(), path: format!("{dir}/.codex/skills/review/SKILL.md") }];
        store.put(c);
    }
    let (a, due) = store.get(AgentKind::Codex, "/a");
    assert_eq!((a.cwd.as_str(), a.skills[0].path.as_str(), due), ("/a", "/a/.codex/skills/review/SKILL.md", false));
    assert_eq!(store.get(AgentKind::Codex, "/b").0.skills[0].path, "/b/.codex/skills/review/SKILL.md");
    // Kept across a restart, per folder.
    let again = CatalogStore::new(d.path().to_path_buf(), || 1000);
    assert_eq!(again.get(AgentKind::Codex, "/a").0.cwd, "/a");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_probe_asked_while_another_runs_starts_when_the_slot_frees() {
    use edgemate_lib::agent::manager::SessionManager;
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1000));
    let kick = store.clone();
    let mgr = Arc::new(SessionManager::new(|k| spec(k, &[])).with_max_live(1).with_on_free(Arc::new(move || kick.kick())));
    let m = mgr.clone();
    store.set_gate(Arc::new(move || m.probe_permit().map(|p| Box::new(p) as Box<dyn std::any::Any + Send>)));
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (tx_a, rx_a) = tokio::sync::oneshot::channel();
    let (tx_b, rx_b) = tokio::sync::oneshot::channel();
    assert!(store.refresh(spec(AgentKind::Codex, &[]), a.path().to_path_buf(), T, move |c| drop(tx_a.send(c))));
    // Folder B is asked for while A's probe holds the only slot: it runs once A is done, with no
    // chat ending and no manual kick.
    assert!(!store.refresh(spec(AgentKind::Codex, &[]), b.path().to_path_buf(), T, move |c| drop(tx_b.send(c))));
    let ca = tokio::time::timeout(Duration::from_secs(10), rx_a).await.expect("A answered").unwrap();
    let cb = tokio::time::timeout(Duration::from_secs(10), rx_b).await.expect("B answered without a kick").unwrap();
    assert_eq!((ca.cwd, cb.cwd), (a.path().display().to_string(), b.path().display().to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn every_folder_asked_for_gets_its_probe() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1000));
    let dirs: Vec<tempfile::TempDir> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
    let mut rxs = vec![];
    for d in &dirs {
        let (tx, rx) = tokio::sync::oneshot::channel();
        store.refresh(spec(AgentKind::Codex, &[]), d.path().to_path_buf(), T, move |c| drop(tx.send(c)));
        rxs.push(rx);
    }
    for (d, rx) in dirs.iter().zip(rxs) {
        let c = tokio::time::timeout(Duration::from_secs(15), rx).await.expect("each folder is probed").unwrap();
        assert_eq!(c.cwd, d.path().display().to_string());
    }
}

fn pids(log: &std::path::Path) -> usize {
    std::fs::read_to_string(log).unwrap_or_default().lines().filter(|l| l.starts_with("pid:")).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn codex_probe_reads_account_and_limits_in_one_process() {
    use edgemate_lib::agent::catalog::CodexExtras;
    use std::sync::Mutex;
    let log = tempfile::NamedTempFile::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let got: Arc<Mutex<Vec<CodexExtras>>> = Default::default();
    let g = got.clone();
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1000).with_extras(Arc::new(move |x| g.lock().unwrap().push(x))));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let s = spec(AgentKind::Codex, &[("FAKE_LOG", log.path().display().to_string())]);
    assert!(store.refresh(s, std::env::temp_dir(), T, move |c| drop(tx.send(c))));
    let c = tokio::time::timeout(T, rx).await.unwrap().unwrap();
    assert_eq!(c.status, CatalogStatus::Ready);
    assert_eq!(pids(log.path()), 1, "one process for catalog, account and limits");
    let x = got.lock().unwrap().clone();
    assert_eq!(x.len(), 1);
    let a = x[0].account.clone().unwrap();
    assert_eq!((a.signed_in, a.kind.as_deref(), a.plan_type.as_deref()), (true, Some("chatgpt"), Some("pro")));
    assert_eq!(x[0].rate_limits.as_ref().unwrap()["rateLimits"]["primary"]["usedPercent"], 42);
    let log = std::fs::read_to_string(log.path()).unwrap();
    assert!(log.contains(r#"rate-limits-read:{"excludeResetCreditDetails":true}"#), "{log}");
}

#[tokio::test(flavor = "multi_thread")]
async fn signed_out_account_is_reported_not_as_error() {
    use edgemate_lib::agent::catalog::CodexExtras;
    use std::sync::Mutex;
    let dir = tempfile::tempdir().unwrap();
    let got: Arc<Mutex<Vec<CodexExtras>>> = Default::default();
    let g = got.clone();
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1000).with_extras(Arc::new(move |x| g.lock().unwrap().push(x))));
    let (tx, rx) = tokio::sync::oneshot::channel();
    store.refresh(spec(AgentKind::Codex, &[("FAKE_SIGNED_OUT", "1".into())]), std::env::temp_dir(), T, move |c| drop(tx.send(c)));
    let c = tokio::time::timeout(T, rx).await.unwrap().unwrap();
    assert_eq!(c.status, CatalogStatus::SignedOut);
    let x = got.lock().unwrap().clone();
    assert_eq!(x.len(), 1);
    assert_eq!(x[0].account.as_ref().map(|a| (a.signed_in, a.kind.clone())), Some((false, None)));
    assert!(x[0].rate_limits.is_none());
}

#[tokio::test]
async fn agy_probe_reads_tier_name_as_plan() {
    let c = fetch(&spec(AgentKind::Agy, &[("FAKE_TIER", "Google AI Pro".into())]), &std::env::temp_dir(), T).await;
    assert_eq!((c.status, c.plan.as_deref()), (CatalogStatus::Ready, Some("Google AI Pro")));
    // No tier in the answer: no plan (and the other agents never have one).
    assert_eq!(fetch(&spec(AgentKind::Agy, &[]), &std::env::temp_dir(), T).await.plan, None);
    assert_eq!(fetch(&spec(AgentKind::Codex, &[]), &std::env::temp_dir(), T).await.plan, None);
}

#[test]
fn an_old_catalog_file_without_plan_still_loads() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("catalog.json"), r#"[{"agent":"agy","status":"ready","models":[],"commands":[],"skills":[],"fetched_at":5,"cwd":"/w"}]"#).unwrap();
    let store = CatalogStore::new(d.path().to_path_buf(), || 5);
    let c = store.get(AgentKind::Agy, "/w").0;
    assert_eq!((c.status, c.plan), (CatalogStatus::Ready, None));
}

#[tokio::test]
async fn forget_agent_erases_only_that_agent_and_stops_its_probe() {
    let log = tempfile::NamedTempFile::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1_000));
    for a in [AgentKind::Codex, AgentKind::Claude] {
        store.put(edgemate_lib::agent::catalog::Catalog { fetched_at: 1_000, ..edgemate_lib::agent::catalog::Catalog::empty(a, CatalogStatus::Ready) });
    }
    let s = spec(AgentKind::Codex, &[("FAKE_HANG_INIT", "1".into()), ("FAKE_LOG", log.path().display().to_string())]);
    let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let r2 = ran.clone();
    assert!(store.refresh(s, std::env::temp_dir(), Duration::from_secs(60), move |_| r2.store(true, std::sync::atomic::Ordering::SeqCst)));
    let mut pid = None;
    for _ in 0..100 {
        pid = std::fs::read_to_string(log.path()).unwrap().lines().find(|l| l.starts_with("pid:")).map(|l| l[4..].trim().parse::<u32>().unwrap());
        if pid.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let pid = pid.expect("probe never started");
    store.forget_agent(AgentKind::Codex).await;
    let alive = edgemate_lib::agent::process::process_running(pid);
    assert!(!alive, "the probe of the signed-out agent is still running");
    assert!(!store.probing(AgentKind::Codex));
    assert!(!ran.load(std::sync::atomic::Ordering::SeqCst), "a cancelled probe reports nothing");
    assert_eq!(store.get(AgentKind::Codex, "").0.status, CatalogStatus::Loading, "its cache is gone");
    assert_eq!(store.get(AgentKind::Claude, "").0.status, CatalogStatus::Ready, "other agents untouched");
    // Gone from disk too.
    let again = CatalogStore::new(dir.path().to_path_buf(), || 1_000);
    assert_eq!(again.get(AgentKind::Codex, "").0.status, CatalogStatus::Loading);
    assert_eq!(again.get(AgentKind::Claude, "").0.status, CatalogStatus::Ready);
    // A new probe can start afterwards.
    assert!(store.refresh(spec(AgentKind::Codex, &[]), std::env::temp_dir(), T, |_| {}));
}

#[tokio::test]
async fn a_sealed_agent_is_not_probed_and_unseal_opens_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let log = tempfile::NamedTempFile::new().unwrap();
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1_000));
    store.seal(AgentKind::Codex);
    let s = spec(AgentKind::Codex, &[("FAKE_LOG", log.path().display().to_string())]);
    assert!(!store.refresh(s.clone(), std::env::temp_dir(), T, |_| {}), "refused while sealed");
    assert!(!store.probing(AgentKind::Codex), "and not queued for later");
    // Another agent is not affected.
    assert!(store.refresh(spec(AgentKind::Claude, &[]), std::env::temp_dir(), T, |_| {}));
    store.unseal(AgentKind::Codex);
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let d2 = done.clone();
    assert!(store.refresh(s, std::env::temp_dir(), T, move |_| d2.store(true, std::sync::atomic::Ordering::SeqCst)));
    for _ in 0..200 {
        if done.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the probe after unseal never finished");
}

#[tokio::test]
async fn a_probe_that_started_before_a_seal_delivers_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(CatalogStore::new(dir.path().to_path_buf(), || 1_000));
    let delivered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let d2 = delivered.clone();
    // The fake answers after a delay; the sign-out comes in between and the probe is not aborted
    // (as if its result were already being handled).
    let s = spec(AgentKind::Codex, &[("FAKE_INIT_DELAY", "500".into())]);
    assert!(store.refresh(s, std::env::temp_dir(), T, move |_| d2.store(true, std::sync::atomic::Ordering::SeqCst)));
    tokio::time::sleep(Duration::from_millis(100)).await;
    store.seal(AgentKind::Codex);
    store.unseal(AgentKind::Codex);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!delivered.load(std::sync::atomic::Ordering::SeqCst), "the old account's catalog was stored");
    assert_eq!(store.get(AgentKind::Codex, "").0.status, CatalogStatus::Loading);
}
