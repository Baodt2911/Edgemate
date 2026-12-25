//! Tray icon, global hotkey, single-instance toggle.
use crate::config::{AppConfig, Language};
use std::str::FromStr;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

pub const DOCK: &str = "dock";

/// Last hotkey registration result, read by the UI once it has loaded.
#[derive(Default)]
pub struct HotkeyStatus(std::sync::Mutex<Option<String>>);

impl HotkeyStatus {
    pub fn record(&self, r: &Result<(), String>) {
        *self.0.lock().unwrap() = r.as_ref().err().cloned();
    }
    pub fn error(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
}

#[tauri::command]
pub fn hotkey_error(status: tauri::State<HotkeyStatus>) -> Option<String> {
    status.error()
}

/// Parse "Super+A", "Ctrl+Alt+A", "Alt+Space" (case-insensitive) into a Shortcut.
pub fn parse_hotkey(s: &str) -> Result<Shortcut, String> {
    let s = s.trim();
    if s.is_empty() || s.split('+').any(|p| p.trim().is_empty()) {
        return Err(format!("invalid hotkey: {s:?}"));
    }
    Shortcut::from_str(s).map_err(|e| format!("invalid hotkey {s:?}: {e}"))
}

/// Why a hotkey was refused (a code: the page words it).
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyError {
    /// Not a hotkey, or one that would catch plain typing.
    Invalid,
    /// Another action of Edgemate already has it.
    Duplicate,
    /// The system would not give it to us (another program has it).
    Taken,
    /// The setting could not be saved.
    Save,
}

/// A hotkey the user may set: it parses, and unless it is F1–F24 it has Ctrl, Alt or Super (Shift
/// alone would swallow capital letters).
pub fn validate_hotkey(spec: &str) -> Result<Shortcut, HotkeyError> {
    let sc = parse_hotkey(spec).map_err(|_| HotkeyError::Invalid)?;
    let function_key = format!("{:?}", sc.key).strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n));
    let has_mod = sc.mods.intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER);
    if function_key || has_mod { Ok(sc) } else { Err(HotkeyError::Invalid) }
}

/// What registers and removes the global hotkey (the system's, or a fake in tests).
pub trait Registrar {
    fn register(&self, sc: Shortcut) -> Result<(), String>;
    fn unregister(&self, sc: Shortcut) -> Result<(), String>;
}

struct SystemRegistrar<'a>(&'a AppHandle);

impl Registrar for SystemRegistrar<'_> {
    fn register(&self, sc: Shortcut) -> Result<(), String> {
        self.0
            .global_shortcut()
            .on_shortcut(sc, |app, _sc, ev| {
                if ev.state == ShortcutState::Pressed {
                    toggle_dock(app);
                }
            })
            .map_err(|e| e.to_string())
    }
    fn unregister(&self, sc: Shortcut) -> Result<(), String> {
        self.0.global_shortcut().unregister(sc).map_err(|e| e.to_string())
    }
}

/// Swap the toggle hotkey `old` for `new`. The new one is registered first: if the system refuses
/// it (`Taken`) the old one keeps working and nothing else changes. On success the old one is
/// removed, the status is clear and `clear_error` tells the page to drop its banner.
pub fn replace_hotkey(reg: &dyn Registrar, status: &HotkeyStatus, clear_error: &dyn Fn(), old: &str, new: &str) -> Result<(), HotkeyError> {
    let new_sc = validate_hotkey(new)?;
    let old_sc = parse_hotkey(old).ok();
    if old_sc == Some(new_sc) {
        return Ok(());
    }
    reg.register(new_sc).map_err(|_| HotkeyError::Taken)?;
    if let Some(o) = old_sc {
        let _ = reg.unregister(o);
    }
    status.record(&Ok(()));
    clear_error();
    Ok(())
}

pub fn replace_global_hotkey(app: &AppHandle, old: &str, new: &str) -> Result<(), HotkeyError> {
    let status = app.state::<HotkeyStatus>();
    replace_hotkey(&SystemRegistrar(app), &status, &|| {
        let _ = app.emit("hotkey-error", serde_json::Value::Null);
    }, old, new)
}

/// Whether `lang` resolves to Vietnamese: checks `LC_ALL`/`LC_MESSAGES`/`LANG` first, then `os_locale`.
pub fn language_is_vi(lang: Language, env: &dyn Fn(&str) -> Option<String>, os_locale: Option<String>) -> bool {
    match lang {
        Language::Vi => true,
        Language::En => false,
        Language::System => ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| env(k))
            .find(|v| !v.is_empty())
            .or(os_locale)
            .map(|v| v.to_lowercase().starts_with("vi"))
            .unwrap_or(false),
    }
}

/// Whether the UI language is Vietnamese (System → env vars, then OS locale).
pub fn is_vi(cfg: &AppConfig) -> bool {
    language_is_vi(cfg.language, &|k| std::env::var(k).ok(), sys_locale::get_locale())
}

/// Show the dock (positioned by crate::dock) or hide it.
pub fn toggle_dock(app: &AppHandle) {
    let Some(win) = app.get_webview_window(DOCK) else { return };
    if win.is_visible().unwrap_or(false) {
        hide(app);
    } else {
        show(app);
    }
}

/// The dock is shown (kept here so that any thread can ask without waiting for the main one).
static ON_SCREEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn on_screen() -> bool {
    ON_SCREEN.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn show(app: &AppHandle) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || {
        show_now(&h);
        crate::notify::seen(&h);
    });
}

/// `show` for a chat that is opened next: the one still open is not seen.
pub fn show_for_another_chat(app: &AppHandle) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || show_now(&h));
}

fn show_now(app: &AppHandle) {
    let Some(win) = app.get_webview_window(DOCK) else { return };
    let saved = app.state::<crate::AppState>().config.lock().unwrap().dock_width;
    let width = crate::dock::width_on_show(&crate::dock::COLLAPSED, saved);
    let _ = crate::dock::platform().show(app, &win, width);
    ON_SCREEN.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = app.emit("dock-shown", ());
}

pub fn hide(app: &AppHandle) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || hide_now(&h));
}

fn hide_now(app: &AppHandle) {
    let Some(win) = app.get_webview_window(DOCK) else { return };
    crate::dock::platform().hide(app, &win);
    ON_SCREEN.store(false, std::sync::atomic::Ordering::SeqCst);
    crate::dock::forget_collapsed(&crate::dock::COLLAPSED);
    // The page parks its content off to the side so the next show can slide it in.
    let _ = app.emit("dock-hidden", ());
}

/// Give the dock keyboard focus (called when the user clicks into it: Muffin does not focus
/// DOCK-type windows on click by itself).
#[tauri::command]
pub fn focus_dock(app: AppHandle) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = h.get_webview_window(DOCK) {
            crate::dock::platform().focus(&win);
        }
    });
}

/// Whether the dock is on screen (the page asks after subscribing, in case a show came first).
#[tauri::command]
pub fn dock_visible(app: AppHandle) -> bool {
    app.get_webview_window(DOCK).and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

#[tauri::command]
pub fn hide_dock(app: AppHandle) {
    hide(&app);
}

/// The words of the tray menu.
#[derive(Debug, PartialEq)]
pub struct TrayLabels {
    pub toggle: &'static str,
    pub settings: &'static str,
    pub quit: &'static str,
}

pub fn tray_labels(cfg: &AppConfig) -> TrayLabels {
    if is_vi(cfg) {
        TrayLabels { toggle: "Hiện / Ẩn dock", settings: "Cài đặt…", quit: "Thoát" }
    } else {
        TrayLabels { toggle: "Show / hide dock", settings: "Settings…", quit: "Quit" }
    }
}

/// "2 chats running" for the tray (None when nothing runs).
pub fn running_label(cfg: &AppConfig, n: usize) -> Option<String> {
    match (n, is_vi(cfg)) {
        (0, _) => None,
        (n, true) => Some(format!("{n} chat đang chạy")),
        (1, false) => Some("1 chat running".into()),
        (n, false) => Some(format!("{n} chats running")),
    }
}

/// Chats answering now, as the tray last showed it.
static RUNNING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn tray_menu(app: &AppHandle, cfg: &AppConfig) -> tauri::Result<Menu<tauri::Wry>> {
    let l = tray_labels(cfg);
    let toggle = MenuItem::with_id(app, "toggle", l.toggle, true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", l.settings, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", l.quit, true, None::<&str>)?;
    // Linux trays show no tooltip: the count is the first (disabled) line of the menu instead.
    match running_label(cfg, RUNNING.load(std::sync::atomic::Ordering::SeqCst)) {
        Some(text) => {
            let running = MenuItem::with_id(app, "running", text, false, None::<&str>)?;
            Menu::with_items(app, &[&running, &toggle, &settings, &quit])
        }
        None => Menu::with_items(app, &[&toggle, &settings, &quit]),
    }
}

/// The number of chats answering changed: the tray menu (and tooltip, where there is one) says it.
pub fn set_running(app: &AppHandle, n: usize, cfg: &AppConfig) {
    if RUNNING.swap(n, std::sync::atomic::Ordering::SeqCst) == n {
        return;
    }
    rebuild_tray(app, cfg);
    let (h, tip) = (app.clone(), running_label(cfg, n).map_or_else(|| "Edgemate".to_string(), |l| format!("Edgemate · {l}")));
    let _ = app.run_on_main_thread(move || {
        if let Some(tray) = h.tray_by_id(TRAY) {
            let _ = tray.set_tooltip(Some(tip));
        }
    });
}

pub fn setup_tray(app: &AppHandle, cfg: &AppConfig) -> tauri::Result<()> {
    let menu = tray_menu(app, cfg)?;
    let mut builder = TrayIconBuilder::with_id(TRAY).tooltip("Edgemate").menu(&menu).on_menu_event(|app, ev| match ev.id().as_ref() {
        "toggle" => toggle_dock(app),
        "settings" => {
            show(app);
            let _ = app.emit("open-settings", ());
        }
        "quit" => crate::commands::quit(app, false),
        _ => {}
    });
    #[cfg(target_os = "macos")]
    {
        if let Ok(icon) = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template@2x.png")) {
            builder = builder.icon(icon).icon_as_template(true);
        }
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

const TRAY: &str = "edgemate";

/// Give the tray menu the words of `cfg`'s language (the menu events stay as they were).
pub fn rebuild_tray(app: &AppHandle, cfg: &AppConfig) {
    let (h, cfg) = (app.clone(), cfg.clone());
    let _ = app.run_on_main_thread(move || {
        if let (Some(tray), Ok(menu)) = (h.tray_by_id(TRAY), tray_menu(&h, &cfg)) {
            let _ = tray.set_menu(Some(menu));
        }
    });
}

/// Keep the tray in the language of the settings: rebuilt when `config-updated` brings a new one.
pub fn follow_language(app: &AppHandle, start: &AppConfig) {
    use tauri::Listener;
    let last = std::sync::Mutex::new(is_vi(start));
    let h = app.clone();
    // The page can emit events too: the stored config is read, never the event's payload.
    app.listen("config-updated", move |_ev| {
        let Some(cfg) = h.try_state::<crate::AppState>().map(|s| s.config.lock().unwrap().clone()) else { return };
        let vi = is_vi(&cfg);
        let mut l = last.lock().unwrap();
        if *l != vi {
            *l = vi;
            rebuild_tray(&h, &cfg);
        }
    });
}

/// Register the toggle hotkey at startup; on failure emit `hotkey-error` (tray still works).
pub fn register_hotkey(app: &AppHandle, spec: &str) -> Result<(), String> {
    let res = parse_hotkey(spec).and_then(|sc| SystemRegistrar(app).register(sc));
    if let Err(msg) = &res {
        eprintln!("edgemate: hotkey registration failed: {msg}");
        let _ = app.emit("hotkey-error", serde_json::json!({ "message": msg }));
    }
    if let Some(s) = app.try_state::<HotkeyStatus>() {
        s.record(&res);
    }
    res
}

/// Whether launch arguments ask to toggle the dock (`--toggle`).
pub fn wants_toggle(args: &[String]) -> bool {
    args.iter().any(|a| a == "--toggle")
}

/// Handle a second launch: `--toggle` toggles the running instance.
pub fn on_second_instance(app: &AppHandle, args: &[String]) {
    if wants_toggle(args) {
        toggle_dock(app);
    } else {
        show(app);
    }
}

/// The dock may only show its own UI: dev server, Tauri's local origins. Everything else
/// (a link that slipped through, a form) is blocked; links open in the system browser instead.
pub fn navigation_allowed(url: &str) -> bool {
    // Compared as a parsed URL (scheme, host, port), never by string prefix.
    let Ok(u) = tauri::Url::parse(url) else { return false };
    if !u.username().is_empty() || u.password().is_some() {
        return false;
    }
    match (u.scheme(), u.host_str(), u.port_or_known_default()) {
        ("tauri", Some("localhost"), None) => true,
        ("http", Some("tauri.localhost"), Some(80)) | ("https", Some("tauri.localhost"), Some(443)) => true,
        ("http", Some("localhost" | "127.0.0.1"), Some(1420)) => cfg!(debug_assertions), // dev server only
        _ => false,
    }
}

// WebView2 acts on its browser shortcuts (F3, F5, Ctrl+R, Ctrl+P, Ctrl+F...) natively, some of them
// without a cancelable DOM event. A release build turns them off; a dev build keeps reload and Inspect.
// Linux and macOS have no such switch: there `src/lib/browserChrome.ts` cancels the DOM events.
pub fn lock_browser_keys(windows: &mut [tauri::utils::config::WindowConfig], debug: bool) {
    for w in windows {
        w.browser_accelerator_keys = debug;
    }
}

pub fn release_context<R: tauri::Runtime>(mut ctx: tauri::Context<R>) -> tauri::Context<R> {
    lock_browser_keys(&mut ctx.config_mut().app.windows, cfg!(debug_assertions));
    ctx
}

pub fn nav_guard<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("nav-guard").on_navigation(|_w, url| navigation_allowed(url.as_str())).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_window_has_no_browser_shortcuts_and_a_dev_one_keeps_them() {
        let conf: tauri::utils::config::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let mut windows = conf.app.windows.clone();
        assert!(!windows.is_empty() && windows.iter().all(|w| w.browser_accelerator_keys));
        lock_browser_keys(&mut windows, false);
        assert!(windows.iter().all(|w| !w.browser_accelerator_keys));
        lock_browser_keys(&mut windows, true);
        assert!(windows.iter().all(|w| w.browser_accelerator_keys));
    }

    #[test]
    fn navigation_only_to_the_app_itself() {
        assert!(navigation_allowed("tauri://localhost/"));
        assert_eq!(navigation_allowed("http://127.0.0.1:1420/"), cfg!(debug_assertions));
        assert_eq!(navigation_allowed("http://localhost:1420/"), cfg!(debug_assertions));
        assert!(!navigation_allowed("https://example.com/"));
        assert!(!navigation_allowed("http://localhost:14200/"));
        assert!(!navigation_allowed("http://127.0.0.1:1420.evil.example/"));
        assert!(navigation_allowed("http://tauri.localhost/index.html"));
        assert!(!navigation_allowed("http://tauri.localhost.evil.example/"));
        assert!(!navigation_allowed("http://tauri.localhost:8080/"));
        assert!(!navigation_allowed("tauri://localhost@evil.example/"));
        assert!(!navigation_allowed("tauri://user@localhost/"));
        assert!(!navigation_allowed("file:///etc/passwd"));
        assert!(!navigation_allowed("not a url"));
    }

    #[test]
    fn hotkey_status_keeps_the_last_error() {
        let s = HotkeyStatus::default();
        s.record(&Err("taken".into()));
        assert_eq!(s.error(), Some("taken".to_string()));
        s.record(&Ok(()));
        assert_eq!(s.error(), None);
    }

    #[test]
    fn parses_super_a() {
        assert!(parse_hotkey("Super+A").is_ok());
    }

    #[test]
    fn is_case_insensitive() {
        assert_eq!(parse_hotkey("ctrl+alt+a").unwrap(), parse_hotkey("Ctrl+Alt+A").unwrap());
    }

    #[test]
    fn rejects_empty_and_dangling_and_unknown() {
        assert!(parse_hotkey("").is_err());
        assert!(parse_hotkey("Super+").is_err());
        assert!(parse_hotkey("Foo+A").is_err());
    }

    #[test]
    fn packaged_csp_does_not_reach_the_dev_server() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let sec = &conf["app"]["security"];
        let csp = sec["csp"].as_str().unwrap();
        assert!(!csp.contains("1420"), "release CSP allows the dev server: {csp}");
        assert!(sec["devCsp"].as_str().unwrap().contains("ws://localhost:1420"));
    }

    // ---- hotkeys ----

    fn sc(s: &str) -> Shortcut {
        parse_hotkey(s).unwrap()
    }

    #[test]
    fn shift_alone_is_rejected() {
        assert_eq!(validate_hotkey("Shift+N").unwrap_err(), HotkeyError::Invalid);
        assert_eq!(validate_hotkey("Shift+F5").map(|_| ()), Ok(()), "a function key needs no other modifier");
    }

    #[test]
    fn bare_function_keys_are_allowed() {
        for k in ["F1", "F5", "F12", "F24", "f9"] {
            assert!(validate_hotkey(k).is_ok(), "{k}");
        }
        assert_eq!(validate_hotkey("F25").unwrap_err(), HotkeyError::Invalid);
    }

    #[test]
    fn plain_letter_is_rejected() {
        for k in ["N", "Space", "Enter", "1", "Escape"] {
            assert_eq!(validate_hotkey(k).unwrap_err(), HotkeyError::Invalid, "{k}");
        }
        for k in ["", "Ctrl+", "Foo+N", "Ctrl+A+B"] {
            assert_eq!(validate_hotkey(k).unwrap_err(), HotkeyError::Invalid, "{k:?}");
        }
    }

    #[test]
    fn ctrl_n_and_ctrl_shift_m_are_valid() {
        for k in ["Ctrl+N", "Ctrl+Shift+M", "Ctrl+Alt+A", "Alt+Space", "Super+A", "ctrl+n"] {
            assert!(validate_hotkey(k).is_ok(), "{k}");
        }
    }

    /// A registrar that logs what it is asked and refuses what it is told to.
    struct Fake {
        log: std::sync::Mutex<Vec<(&'static str, Shortcut)>>,
        refuse: Vec<Shortcut>,
    }

    impl Fake {
        fn new(refuse: &[&str]) -> Self {
            Fake { log: Default::default(), refuse: refuse.iter().map(|s| sc(s)).collect() }
        }
        fn calls(&self) -> Vec<(&'static str, Shortcut)> {
            self.log.lock().unwrap().clone()
        }
    }

    impl Registrar for Fake {
        fn register(&self, s: Shortcut) -> Result<(), String> {
            self.log.lock().unwrap().push(("register", s));
            if self.refuse.contains(&s) { Err("taken".into()) } else { Ok(()) }
        }
        fn unregister(&self, s: Shortcut) -> Result<(), String> {
            self.log.lock().unwrap().push(("unregister", s));
            Ok(())
        }
    }

    #[test]
    fn new_equal_old_is_a_noop() {
        let (reg, status, cleared) = (Fake::new(&[]), HotkeyStatus::default(), std::cell::Cell::new(0));
        status.record(&Err("earlier".into()));
        assert_eq!(replace_hotkey(&reg, &status, &|| cleared.set(cleared.get() + 1), "Ctrl+Alt+A", "ctrl+alt+a"), Ok(()));
        assert!(reg.calls().is_empty(), "nothing was registered or removed");
        assert_eq!(status.error().as_deref(), Some("earlier"), "status untouched");
        assert_eq!(cleared.get(), 0);
    }

    #[test]
    fn failed_new_hotkey_keeps_old() {
        let (reg, status, cleared) = (Fake::new(&["Ctrl+Alt+B"]), HotkeyStatus::default(), std::cell::Cell::new(0));
        status.record(&Err("old problem".into()));
        assert_eq!(replace_hotkey(&reg, &status, &|| cleared.set(cleared.get() + 1), "Ctrl+Alt+A", "Ctrl+Alt+B"), Err(HotkeyError::Taken));
        assert_eq!(reg.calls(), vec![("register", sc("Ctrl+Alt+B"))], "the old one was never unregistered");
        assert_eq!(status.error().as_deref(), Some("old problem"), "HotkeyStatus untouched");
        assert_eq!(cleared.get(), 0, "no hotkey-error event");
    }

    #[test]
    fn new_is_registered_before_old_is_removed() {
        let (reg, status) = (Fake::new(&[]), HotkeyStatus::default());
        replace_hotkey(&reg, &status, &|| {}, "Ctrl+Alt+A", "Ctrl+Alt+B").unwrap();
        assert_eq!(reg.calls(), vec![("register", sc("Ctrl+Alt+B")), ("unregister", sc("Ctrl+Alt+A"))]);
    }

    #[test]
    fn successful_replace_clears_status_and_emits_null() {
        let (reg, status, cleared) = (Fake::new(&[]), HotkeyStatus::default(), std::cell::Cell::new(0));
        status.record(&Err("could not register".into()));
        replace_hotkey(&reg, &status, &|| cleared.set(cleared.get() + 1), "Ctrl+Alt+A", "Ctrl+Alt+B").unwrap();
        assert_eq!(status.error(), None);
        assert_eq!(cleared.get(), 1, "the banner is told to go away");
    }

    #[test]
    fn an_invalid_new_hotkey_touches_nothing() {
        let (reg, status) = (Fake::new(&[]), HotkeyStatus::default());
        assert_eq!(replace_hotkey(&reg, &status, &|| {}, "Ctrl+Alt+A", "N"), Err(HotkeyError::Invalid));
        assert!(reg.calls().is_empty());
    }

    #[test]
    fn when_the_old_hotkey_never_registered_the_new_one_still_registers() {
        // At startup the old hotkey may have failed to register (taken); replacing it must work.
        let (reg, status) = (Fake::new(&[]), HotkeyStatus::default());
        status.record(&Err("taken".into()));
        assert_eq!(replace_hotkey(&reg, &status, &|| {}, "not a hotkey", "Ctrl+Alt+B"), Ok(()));
        assert_eq!(reg.calls(), vec![("register", sc("Ctrl+Alt+B"))]);
        assert_eq!(status.error(), None);
    }

    #[test]
    fn the_tray_says_how_many_chats_run() {
        let mut c = AppConfig::default();
        c.language = Language::Vi;
        assert_eq!(running_label(&c, 0), None);
        assert_eq!(running_label(&c, 2).as_deref(), Some("2 chat đang chạy"));
        c.language = Language::En;
        assert_eq!(running_label(&c, 1).as_deref(), Some("1 chat running"));
        assert_eq!(running_label(&c, 3).as_deref(), Some("3 chats running"));
    }

    #[test]
    fn tray_labels_follow_the_language() {
        let mut c = AppConfig::default();
        c.language = Language::Vi;
        assert_eq!(tray_labels(&c), TrayLabels { toggle: "Hiện / Ẩn dock", settings: "Cài đặt…", quit: "Thoát" });
        c.language = Language::En;
        assert_eq!(tray_labels(&c), TrayLabels { toggle: "Show / hide dock", settings: "Settings…", quit: "Quit" });
    }

    #[test]
    fn system_language_reads_env_first() {
        let env = |k: &str| (k == "LANG").then(|| "vi_VN.UTF-8".to_string());
        assert!(language_is_vi(Language::System, &env, Some("en-US".to_string())));
        let env_en = |k: &str| (k == "LC_ALL").then(|| "en_US.UTF-8".to_string());
        assert!(!language_is_vi(Language::System, &env_en, Some("vi-VN".to_string())));
    }

    #[test]
    fn system_language_falls_back_to_os_locale() {
        assert!(language_is_vi(Language::System, &|_| None, Some("vi-VN".to_string())));
        assert!(!language_is_vi(Language::System, &|_| None, Some("en-US".to_string())));
    }

    #[test]
    fn no_locale_is_english() {
        assert!(!language_is_vi(Language::System, &|_| None, None));
    }

    #[test]
    fn explicit_language_ignores_locale() {
        assert!(language_is_vi(Language::Vi, &|_| None, Some("en-US".to_string())));
        assert!(!language_is_vi(Language::En, &|_| Some("vi_VN".to_string()), Some("vi-VN".to_string())));
    }

    #[test]
    fn toggle_flag_is_detected() {
        assert!(wants_toggle(&["edgemate".into(), "--toggle".into()]));
        assert!(!wants_toggle(&["edgemate".into()]));
    }
}
