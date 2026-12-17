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

/// Whether this copy can install an update itself or only point to the release page.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InstallKind {
    InApp,
    Manual,
}

/// How this copy was installed decides who replaces it: the updater for the bundles it knows,
/// the user (from the release page) for the rest and for builds that are no bundle at all.
pub fn install_kind(bundle: Option<BundleType>, deb_in_app: bool) -> InstallKind {
    match bundle {
        Some(BundleType::AppImage | BundleType::Msi | BundleType::Nsis | BundleType::App) => InstallKind::InApp,
        Some(BundleType::Deb) if deb_in_app => InstallKind::InApp,
        _ => InstallKind::Manual,
    }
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

#[derive(Default)]
pub struct Updates {
    state: Mutex<UpdateState>,
    /// A check or a download is running.
    busy: AtomicBool,
    pending: Mutex<Option<tauri_plugin_updater::Update>>,
    bytes: Mutex<Option<Vec<u8>>>,
    /// The user clicked Update: the next quit installs the downloaded package and restarts.
    install_on_quit: AtomicBool,
}

impl Updates {
    pub fn state(&self) -> UpdateState {
        self.state.lock().unwrap().clone()
    }
    pub(crate) fn set(&self, s: UpdateState) {
        *self.state.lock().unwrap() = s;
    }
}

/// Whole percent of a download, `None` when the size is unknown.
pub(crate) fn percent(done: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|t| *t > 0)?;
    Some((done.saturating_mul(100) / total).min(100) as u8)
}

/// One check. A check or download already running answers with the stored state; a downloaded
/// update is never replaced by a check; a failed check keeps an offer already shown.
pub(crate) async fn check_with(u: &Updates, src: &dyn Source, current: &semver::Version, kind: InstallKind) -> UpdateState {
    if u.busy.swap(true, Ordering::SeqCst) {
        return u.state();
    }
    let before = u.state();
    if matches!(before, UpdateState::Downloading { .. } | UpdateState::Ready { .. }) {
        u.busy.store(false, Ordering::SeqCst);
        return before;
    }
    let failed = UpdateState::Failed { reason: "check_failed".into() };
    let next = match src.latest().await {
        Ok(Some(o)) => match semver::Version::parse(o.version.trim_start_matches('v')) {
            Ok(v) if v > *current => UpdateState::Available { version: v.to_string(), kind },
            Ok(_) => UpdateState::UpToDate,
            Err(_) => failed,
        },
        Ok(None) => UpdateState::UpToDate,
        Err(_) => failed,
    };
    let keep_offer = matches!(next, UpdateState::Failed { .. }) && matches!(before, UpdateState::Available { .. });
    u.set(if keep_offer { before } else { next.clone() });
    u.busy.store(false, Ordering::SeqCst);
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
    let kind = install_kind(tauri::utils::platform::bundle_type(), DEB_IN_APP);
    let current = app.package_info().version.clone();
    let s = check_with(&u, &GitHub { app, updates: &u }, &current, kind).await;
    emit(app);
    s
}

/// The automatic check: once shortly after start, then once a day, while the setting is on.
pub fn start(app: AppHandle) {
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
        UpdateState::Available { kind: InstallKind::Manual, .. } => {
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
    if u.busy.swap(true, Ordering::SeqCst) {
        return Err("busy".into());
    }
    let got = download(&app, &u, &version).await;
    u.busy.store(false, Ordering::SeqCst);
    got?;
    u.install_on_quit.store(true, Ordering::SeqCst);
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
    let got = update
        .download(
            |chunk, total| {
                done += chunk as u64;
                let p = percent(done, total);
                if p != shown {
                    shown = p;
                    u.set(UpdateState::Downloading { version: version.into(), percent: p });
                    emit(app);
                }
            },
            || {},
        )
        .await;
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

/// Called by Quit after everything is shut down: install the downloaded update if the user asked
/// for it. Returns whether the app should restart instead of exiting (also when installing
/// failed, so the user is not left without Edgemate; the offer comes back on the next check).
pub fn install_on_quit(app: &AppHandle) -> bool {
    let u = app.state::<Updates>();
    if !u.install_on_quit.load(Ordering::SeqCst) {
        return false;
    }
    let update = u.pending.lock().unwrap().clone();
    let bytes = u.bytes.lock().unwrap().take();
    if let (Some(update), Some(bytes)) = (update, bytes)
        && let Err(e) = update.install(bytes)
    {
        eprintln!("edgemate: update install failed: {e}");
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
    }

    #[async_trait::async_trait]
    impl Source for Fake {
        async fn latest(&self) -> Result<Option<Offer>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.answer.map(|v| v.map(|v| Offer { version: v.into() })).map_err(String::from)
        }
    }

    fn fake(answer: Result<Option<&'static str>, &'static str>) -> Fake {
        Fake { answer, calls: AtomicUsize::new(0) }
    }

    fn v(s: &str) -> semver::Version {
        semver::Version::parse(s).unwrap()
    }

    #[test]
    fn install_kind_follows_the_bundle() {
        use tauri::utils::config::BundleType::*;
        assert_eq!(install_kind(Some(AppImage), false), InstallKind::InApp);
        assert_eq!(install_kind(Some(Msi), false), InstallKind::InApp);
        assert_eq!(install_kind(Some(Nsis), false), InstallKind::InApp);
        assert_eq!(install_kind(Some(App), false), InstallKind::InApp);
        assert_eq!(install_kind(Some(Deb), false), InstallKind::Manual);
        assert_eq!(install_kind(Some(Deb), true), InstallKind::InApp);
        assert_eq!(install_kind(Some(Rpm), true), InstallKind::Manual);
        assert_eq!(install_kind(None, true), InstallKind::Manual);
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

    #[test]
    fn whole_percent_steps_only() {
        assert_eq!(percent(0, Some(200)), Some(0));
        assert_eq!(percent(101, Some(200)), Some(50));
        assert_eq!(percent(500, Some(200)), Some(100));
        assert_eq!(percent(10, None), None);
        assert_eq!(percent(10, Some(0)), None);
    }
}
