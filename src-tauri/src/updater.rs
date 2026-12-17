//! Updates: Rust asks GitHub for `latest.json`, tells the page through the `update-state` event,
//! and, only when the user clicks Update, downloads the signed package and installs it on the way
//! out of the Quit shutdown. The webview has no updater permission of its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::utils::config::BundleType;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

/// The release build signs the `.deb` too (checked 2026-12-17), so a `.deb` install updates
/// itself; the updater asks for the password through pkexec.
pub const DEB_IN_APP: bool = true;
/// Where a copy that cannot replace itself sends the user.
pub const RELEASES_PAGE: &str = "https://github.com/Baodt2911/Edgemate/releases/latest";
const FIRST_CHECK: Duration = Duration::from_secs(15);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// A check that gets no answer in this time failed (a server that accepts and hangs).
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// A download that receives nothing for this long is given up.
const DOWNLOAD_STALL: Duration = Duration::from_secs(60);
/// Left in the data folder when installing failed on the way out; read once at the next start.
const FAILURE_NOTE: &str = "update-failed";

/// Whether this copy can install an update itself or only point to the release page.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InstallKind {
    InApp,
    Manual,
}

/// How this copy was installed decides who replaces it: the updater for the bundles it knows,
/// the user (from the release page) for the rest and for builds that are no bundle at all.
/// `in_app_dir`: the running file sits inside a macOS `.app` (see there).
pub fn install_kind(bundle: Option<BundleType>, deb_in_app: bool, in_app_dir: bool) -> InstallKind {
    match bundle {
        Some(BundleType::AppImage | BundleType::Msi | BundleType::Nsis) => InstallKind::InApp,
        Some(BundleType::App) if in_app_dir => InstallKind::InApp,
        Some(BundleType::Deb) if deb_in_app => InstallKind::InApp,
        _ => InstallKind::Manual,
    }
}

/// Whether `exe` is `<name>.app/Contents/MacOS/<file>`. On macOS every build calls itself an app
/// bundle, and for a bare binary the updater would replace the whole folder it lies in.
pub fn in_app_dir(exe: &std::path::Path) -> bool {
    let mut up = exe.ancestors().skip(1);
    up.next().is_some_and(|d| d.ends_with("MacOS"))
        && up.next().is_some_and(|d| d.ends_with("Contents"))
        && up.next().is_some_and(|d| d.extension().is_some_and(|e| e == "app"))
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available { version: String, kind: InstallKind },
    Downloading { version: String, percent: Option<u8> },
    Ready { version: String },
    Failed { reason: String },
    /// Installing this version failed on the last quit (the old version was started again).
    InstallFailed { version: String },
}

/// A newer release the source found.
pub struct Offer {
    pub version: String,
}

/// Where a check gets its answer: GitHub in the app, a fake in tests.
#[async_trait::async_trait]
pub(crate) trait Source: Send + Sync {
    async fn latest(&self) -> Result<Option<Offer>, String>;
}

pub struct Updates {
    state: Mutex<UpdateState>,
    /// Held by a running check or download.
    work: tokio::sync::Mutex<()>,
    pending: Mutex<Option<tauri_plugin_updater::Update>>,
    bytes: Mutex<Option<Vec<u8>>>,
    /// The user clicked Update: this quit installs the downloaded package and restarts.
    install_on_quit: AtomicBool,
    /// That quit was held by the unsaved-answers question: only its Retry / Quit anyway arm it again.
    interrupted: AtomicBool,
    pub(crate) check_timeout: Duration,
    pub(crate) stall: Duration,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            work: tokio::sync::Mutex::new(()),
            pending: Mutex::new(None),
            bytes: Mutex::new(None),
            install_on_quit: AtomicBool::new(false),
            interrupted: AtomicBool::new(false),
            check_timeout: CHECK_TIMEOUT,
            stall: DOWNLOAD_STALL,
        }
    }
}

impl Updates {
    pub fn state(&self) -> UpdateState {
        self.state.lock().unwrap().clone()
    }
    pub(crate) fn set(&self, s: UpdateState) {
        *self.state.lock().unwrap() = s;
    }
    pub(crate) fn arm(&self) {
        self.install_on_quit.store(true, Ordering::SeqCst);
    }
    pub(crate) fn armed(&self) -> bool {
        self.install_on_quit.load(Ordering::SeqCst)
    }
    /// The quit waits for the unsaved-answers question: nothing installs unless its Retry or
    /// Quit anyway asks again (Stay, Esc or the dialog going away leave it off).
    pub(crate) fn on_quit_blocked(&self) {
        let was = self.install_on_quit.swap(false, Ordering::SeqCst);
        self.interrupted.store(was, Ordering::SeqCst);
    }
    /// A quit asked from the page: `again` = an answer of the unsaved-answers question. The chat
    /// was open while the question showed, so an update asks again whether it is idle (`close`
    /// also keeps new turns out). False: a turn runs, do not quit (the question stays open).
    pub(crate) fn on_quit_request(&self, again: bool, close: impl FnOnce() -> bool) -> bool {
        if !self.interrupted.swap(false, Ordering::SeqCst) || !again {
            return true;
        }
        if !close() {
            self.interrupted.store(true, Ordering::SeqCst);
            return false;
        }
        self.arm();
        true
    }
}

/// `fut`, or `None` once `last` (the time of the last progress) is older than `stall`.
pub(crate) async fn stall_guarded<F: std::future::Future>(fut: F, last: &Mutex<std::time::Instant>, stall: Duration) -> Option<F::Output> {
    let watch = async {
        loop {
            tokio::time::sleep(stall / 4).await;
            if last.lock().unwrap().elapsed() > stall {
                return;
            }
        }
    };
    tokio::select! {
        out = fut => Some(out),
        _ = watch => None,
    }
}

pub(crate) fn write_failure_note(dir: &std::path::Path, version: &str) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join(FAILURE_NOTE), version);
}

pub(crate) fn take_failure_note(dir: &std::path::Path) -> Option<String> {
    let path = dir.join(FAILURE_NOTE);
    let v = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    let v = v.trim().to_string();
    (!v.is_empty() && v.len() < 64).then_some(v)
}

/// Whole percent of a download, `None` when the size is unknown.
pub(crate) fn percent(done: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|t| *t > 0)?;
    Some((done.saturating_mul(100) / total).min(100) as u8)
}

/// One check, after a check already running. A download answers with the stored state; a
/// downloaded update is never replaced by a check; a failed check keeps an offer already shown;
/// the notice of a failed install stays until there is a newer version to offer.
pub(crate) async fn check_with(u: &Updates, src: &dyn Source, current: &semver::Version, kind: InstallKind) -> UpdateState {
    let has_package = |s: &UpdateState| matches!(s, UpdateState::Downloading { .. } | UpdateState::Ready { .. });
    let now = u.state();
    if has_package(&now) {
        return now; // not after the download: that can take minutes
    }
    let _work = u.work.lock().await;
    let before = u.state();
    if has_package(&before) {
        return before;
    }
    let failed = UpdateState::Failed { reason: "check_failed".into() };
    let answer = match tokio::time::timeout(u.check_timeout, src.latest()).await {
        Ok(a) => a,
        Err(_) => Err("timed out".into()),
    };
    let next = match answer {
        Ok(Some(o)) => match semver::Version::parse(o.version.trim_start_matches('v')) {
            Ok(v) if v > *current => UpdateState::Available { version: v.to_string(), kind },
            Ok(_) => UpdateState::UpToDate,
            Err(_) => failed,
        },
        Ok(None) => UpdateState::UpToDate,
        Err(_) => failed,
    };
    let keep = match (&before, &next) {
        (UpdateState::Available { .. }, UpdateState::Failed { .. }) => true,
        (UpdateState::InstallFailed { version: old }, UpdateState::Available { version, .. }) => old == version,
        (UpdateState::InstallFailed { .. }, _) => true,
        _ => false,
    };
    u.set(if keep { before } else { next.clone() });
    next
}

struct GitHub<'a> {
    app: &'a AppHandle,
    updates: &'a Updates,
}

#[async_trait::async_trait]
impl Source for GitHub<'_> {
    async fn latest(&self) -> Result<Option<Offer>, String> {
        let found = self.app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
        let offer = found.as_ref().map(|u| Offer { version: u.version.clone() });
        *self.updates.pending.lock().unwrap() = found;
        *self.updates.bytes.lock().unwrap() = None;
        Ok(offer)
    }
}

fn emit(app: &AppHandle) {
    let _ = app.emit("update-state", app.state::<Updates>().state());
}

async fn run_check(app: &AppHandle) -> UpdateState {
    let u = app.state::<Updates>();
    let bundled = tauri::process::current_binary(&app.env()).is_ok_and(|p| in_app_dir(&p));
    let kind = install_kind(tauri::utils::platform::bundle_type(), DEB_IN_APP, bundled);
    let current = app.package_info().version.clone();
    let s = check_with(&u, &GitHub { app, updates: &u }, &current, kind).await;
    emit(app);
    s
}

/// The automatic check: once shortly after start, then once a day, while the setting is on.
pub fn start(app: AppHandle) {
    let note = app.path().app_data_dir().ok().and_then(|d| take_failure_note(&d));
    // Installed by hand since: nothing to report.
    if let Some(version) = note.filter(|v| semver::Version::parse(v).is_ok_and(|v| v > app.package_info().version)) {
        app.state::<Updates>().set(UpdateState::InstallFailed { version });
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            let on = app.state::<crate::AppState>().config.lock().unwrap().auto_update_check;
            if on {
                run_check(&app).await;
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

#[tauri::command]
pub fn update_state(app: AppHandle) -> UpdateState {
    app.state::<Updates>().state()
}

/// "Check now" in Settings: runs with the automatic check off too; its own result is returned
/// (a failure included) while the dock keeps showing an offer it already had.
#[tauri::command]
pub async fn check_update(app: AppHandle) -> UpdateState {
    run_check(&app).await
}

/// Update clicked: download (if not yet), then quit through the normal shutdown, which installs
/// and restarts. Refused while a turn runs. A copy that cannot replace itself opens the release
/// page in the browser instead (the page itself has no opener access for it).
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    let u = app.state::<Updates>();
    let version = match u.state() {
        UpdateState::Available { kind: InstallKind::Manual, .. } | UpdateState::InstallFailed { .. } => {
            use tauri_plugin_opener::OpenerExt;
            return app.opener().open_url(RELEASES_PAGE, None::<&str>).map_err(|_| "open_failed".into());
        }
        UpdateState::Available { version, .. } | UpdateState::Ready { version } => version,
        UpdateState::Downloading { .. } => return Err("busy".into()),
        _ => return Err("nothing_to_install".into()),
    };
    if app.state::<crate::commands::Agents>().0.any_running() {
        return Err("busy".into());
    }
    {
        let Ok(_work) = u.work.try_lock() else { return Err("busy".into()) };
        download(&app, &u, &version).await?;
    }
    // A turn may have started during the download: close admission only if none runs, under
    // the manager's lock, so none can start between this check and the shutdown.
    if !app.state::<crate::commands::Agents>().0.close_if_idle() {
        return Err("busy".into());
    }
    u.arm();
    crate::commands::quit(&app, false);
    Ok(())
}

async fn download(app: &AppHandle, u: &Updates, version: &str) -> Result<(), String> {
    if u.bytes.lock().unwrap().is_some() {
        return Ok(());
    }
    let Some(update) = u.pending.lock().unwrap().clone() else {
        return Err("nothing_to_install".into());
    };
    let offer = u.state();
    u.set(UpdateState::Downloading { version: version.into(), percent: Some(0) });
    emit(app);
    let mut done = 0u64;
    let mut shown = Some(0u8);
    let last = Mutex::new(std::time::Instant::now());
    let fetch = update
        .download(
            |chunk, total| {
                *last.lock().unwrap() = std::time::Instant::now();
                done += chunk as u64;
                let p = percent(done, total);
                if p != shown {
                    shown = p;
                    u.set(UpdateState::Downloading { version: version.into(), percent: p });
                    emit(app);
                }
            },
            || {},
        );
    let got = match stall_guarded(fetch, &last, u.stall).await {
        Some(r) => r.map_err(|e| e.to_string()),
        None => Err("no data for a minute".into()),
    };
    match got {
        Ok(bytes) => {
            *u.bytes.lock().unwrap() = Some(bytes);
            u.set(UpdateState::Ready { version: version.into() });
            emit(app);
            Ok(())
        }
        Err(e) => {
            eprintln!("edgemate: update download failed: {e}");
            u.set(offer);
            emit(app);
            Err("download_failed".into())
        }
    }
}

/// Quit is waiting for the unsaved-answers question (see `Updates::on_quit_blocked`).
pub fn quit_blocked(app: &AppHandle) {
    app.state::<Updates>().on_quit_blocked();
}

/// A quit asked from the page (see `Updates::on_quit_request`).
pub fn quit_requested(app: &AppHandle, again: bool) -> bool {
    app.state::<Updates>().on_quit_request(again, || app.state::<crate::commands::Agents>().0.close_if_idle())
}

/// Called by Quit after everything is shut down: install the downloaded update if the user asked
/// for it. Returns whether the app should restart instead of exiting (also when installing
/// failed, so the user is not left without Edgemate; the offer comes back on the next check).
pub fn install_on_quit(app: &AppHandle) -> bool {
    let u = app.state::<Updates>();
    if !u.armed() {
        return false;
    }
    // The installer (and the restarted app) must outlive this process: on Windows its job would
    // kill them with it. Every agent is stopped by now.
    #[cfg(windows)]
    crate::agent::process_windows::let_children_outlive_app();
    let update = u.pending.lock().unwrap().clone();
    let bytes = u.bytes.lock().unwrap().take();
    if let (Some(update), Some(bytes)) = (update, bytes)
        && let Err(e) = update.install(bytes)
    {
        eprintln!("edgemate: update install failed: {e}");
        // The old version starts again; it says so once, with the release page to fall back on.
        if let Ok(dir) = app.path().app_data_dir() {
            write_failure_note(&dir, &update.version);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fake {
        answer: Result<Option<&'static str>, &'static str>,
        calls: AtomicUsize,
        hang: bool,
    }

    #[async_trait::async_trait]
    impl Source for Fake {
        async fn latest(&self) -> Result<Option<Offer>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.hang {
                std::future::pending::<()>().await;
            }
            self.answer.map(|v| v.map(|v| Offer { version: v.into() })).map_err(String::from)
        }
    }

    fn fake(answer: Result<Option<&'static str>, &'static str>) -> Fake {
        Fake { answer, calls: AtomicUsize::new(0), hang: false }
    }

    fn v(s: &str) -> semver::Version {
        semver::Version::parse(s).unwrap()
    }

    #[test]
    fn install_kind_follows_the_bundle() {
        use tauri::utils::config::BundleType::*;
        assert_eq!(install_kind(Some(AppImage), false, true), InstallKind::InApp);
        assert_eq!(install_kind(Some(Msi), false, true), InstallKind::InApp);
        assert_eq!(install_kind(Some(Nsis), false, true), InstallKind::InApp);
        assert_eq!(install_kind(Some(App), false, true), InstallKind::InApp);
        assert_eq!(install_kind(Some(Deb), false, true), InstallKind::Manual);
        assert_eq!(install_kind(Some(Deb), true, true), InstallKind::InApp);
        assert_eq!(install_kind(Some(Rpm), true, true), InstallKind::Manual);
        assert_eq!(install_kind(Some(App), true, false), InstallKind::Manual, "a bare macOS binary");
        assert_eq!(install_kind(None, true, true), InstallKind::Manual);
    }

    #[test]
    fn only_a_file_inside_an_app_folder_counts_as_bundled() {
        let yes = |p: &str| in_app_dir(std::path::Path::new(p));
        assert!(yes("/Applications/Edgemate.app/Contents/MacOS/edgemate"));
        assert!(!yes("/Users/me/bin/edgemate"));
        assert!(!yes("/Users/me/x/Contents/MacOS/edgemate"));
        assert!(!yes("/Users/me/Edgemate.app/Contents/MacOS/sub/edgemate"));
        assert!(!yes("/Users/me/Edgemate.app/edgemate"));
    }

    #[tokio::test]
    async fn newer_version_is_offered_with_its_kind() {
        let u = Updates::default();
        let s = check_with(&u, &fake(Ok(Some("0.2.0"))), &v("0.1.0"), InstallKind::Manual).await;
        assert_eq!(s, UpdateState::Available { version: "0.2.0".into(), kind: InstallKind::Manual });
        assert_eq!(u.state(), s);
    }

    #[tokio::test]
    async fn same_or_older_version_is_not_offered() {
        for answer in [Some("0.1.0"), Some("0.0.9"), None] {
            let s = check_with(&Updates::default(), &fake(Ok(answer)), &v("0.1.0"), InstallKind::InApp).await;
            assert_eq!(s, UpdateState::UpToDate, "{answer:?}");
        }
    }

    #[tokio::test]
    async fn check_error_is_not_an_update() {
        let s = check_with(&Updates::default(), &fake(Err("offline")), &v("0.1.0"), InstallKind::InApp).await;
        assert_eq!(s, UpdateState::Failed { reason: "check_failed".into() });
    }

    #[tokio::test]
    async fn already_running_check_returns_the_current_state() {
        let u = Updates::default();
        u.set(UpdateState::Downloading { version: "0.2.0".into(), percent: Some(10) });
        let f = fake(Ok(Some("0.3.0")));
        let s = check_with(&u, &f, &v("0.1.0"), InstallKind::InApp).await;
        assert_eq!(s, UpdateState::Downloading { version: "0.2.0".into(), percent: Some(10) });
        assert_eq!(f.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn state_serializes_with_a_state_tag() {
        let s = UpdateState::Available { version: "0.2.0".into(), kind: InstallKind::InApp };
        assert_eq!(serde_json::to_value(&s).unwrap(), serde_json::json!({"state":"available","version":"0.2.0","kind":"in_app"}));
        assert_eq!(serde_json::to_value(UpdateState::Idle).unwrap(), serde_json::json!({"state":"idle"}));
    }

    #[tokio::test]
    async fn a_hanging_check_fails_and_frees_the_next_check() {
        let mut u = Updates::default();
        u.check_timeout = std::time::Duration::from_millis(50);
        let hang = Fake { hang: true, ..fake(Ok(Some("0.2.0"))) };
        let s = check_with(&u, &hang, &v("0.1.0"), InstallKind::InApp).await;
        assert_eq!(s, UpdateState::Failed { reason: "check_failed".into() });
        let s = check_with(&u, &fake(Ok(Some("0.2.0"))), &v("0.1.0"), InstallKind::InApp).await;
        assert_eq!(s, UpdateState::Available { version: "0.2.0".into(), kind: InstallKind::InApp });
    }

    #[tokio::test]
    async fn a_download_with_no_progress_is_given_up() {
        let last = std::sync::Mutex::new(std::time::Instant::now());
        let got = stall_guarded(std::future::pending::<u8>(), &last, std::time::Duration::from_millis(60)).await;
        assert_eq!(got, None);
    }

    #[tokio::test]
    async fn a_slow_download_that_keeps_moving_finishes() {
        let last = std::sync::Mutex::new(std::time::Instant::now());
        let work = async {
            for _ in 0..10 {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                *last.lock().unwrap() = std::time::Instant::now();
            }
            7u8
        };
        assert_eq!(stall_guarded(work, &last, std::time::Duration::from_millis(80)).await, Some(7));
    }

    #[tokio::test]
    async fn a_check_during_another_waits_and_gives_its_own_answer() {
        let u = Updates::default();
        let slow = async {
            let _w = u.work.lock().await;
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        };
        let f = fake(Ok(Some("0.2.0")));
        let cur = v("0.1.0");
        let second = async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            check_with(&u, &f, &cur, InstallKind::InApp).await
        };
        let (_, s) = tokio::join!(slow, second);
        assert_eq!(s, UpdateState::Available { version: "0.2.0".into(), kind: InstallKind::InApp });
    }

    #[tokio::test]
    async fn the_failed_install_notice_outlives_the_next_check() {
        let failed = UpdateState::InstallFailed { version: "0.2.0".into() };
        for (answer, after) in [
            (Ok(Some("0.2.0")), failed.clone()),
            (Err("offline"), failed.clone()),
            (Ok(Some("0.3.0")), UpdateState::Available { version: "0.3.0".into(), kind: InstallKind::InApp }),
            (Ok(Some("0.1.0")), failed.clone()), // the release was withdrawn
        ] {
            let u = Updates::default();
            u.set(failed.clone());
            check_with(&u, &fake(answer), &v("0.1.0"), InstallKind::InApp).await;
            assert_eq!(u.state(), after, "{answer:?}");
        }
    }

    #[test]
    fn staying_after_a_blocked_update_quit_disarms_it() {
        let u = Updates::default();
        u.arm();
        u.on_quit_blocked();
        assert!(!u.armed(), "a blocked quit must not leave the install armed");
        // "Stay": nothing is called. A later ordinary Quit (menu, tray) does not install.
        assert!(u.on_quit_request(false, || unreachable!()));
        assert!(!u.armed());
        // Even if a later dialog answer comes for some other blocked quit.
        assert!(u.on_quit_request(true, || unreachable!()));
        assert!(!u.armed());
    }

    #[test]
    fn retry_or_quit_anyway_after_a_blocked_update_quit_installs() {
        let u = Updates::default();
        u.arm();
        u.on_quit_blocked();
        assert!(u.on_quit_request(true, || true));
        assert!(u.armed());
    }

    #[test]
    fn retry_waits_for_an_answer_started_while_the_question_was_open() {
        let u = Updates::default();
        u.arm();
        u.on_quit_blocked();
        assert!(!u.on_quit_request(true, || false), "a running answer must not be cut off");
        assert!(!u.armed());
        assert!(u.on_quit_request(true, || true), "the same question can be answered again");
        assert!(u.armed());
    }

    #[test]
    fn a_failed_install_leaves_a_note_for_the_next_start_once() {
        let d = tempfile::tempdir().unwrap();
        write_failure_note(d.path(), "0.2.0");
        assert_eq!(take_failure_note(d.path()), Some("0.2.0".into()));
        assert_eq!(take_failure_note(d.path()), None);
    }

    #[test]
    fn install_failed_serializes_with_its_version() {
        assert_eq!(serde_json::to_value(UpdateState::InstallFailed { version: "0.2.0".into() }).unwrap(), serde_json::json!({"state":"install_failed","version":"0.2.0"}));
    }

    #[test]
    fn whole_percent_steps_only() {
        assert_eq!(percent(0, Some(200)), Some(0));
        assert_eq!(percent(101, Some(200)), Some(50));
        assert_eq!(percent(500, Some(200)), Some(100));
        assert_eq!(percent(10, None), None);
        assert_eq!(percent(10, Some(0)), None);
    }
}
