//! Tray icon, global hotkey, single-instance toggle.
use crate::config::{AppConfig, Language};
use std::str::FromStr;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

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

/// Whether the UI language is Vietnamese (System → from LANG/LC_ALL).
pub fn is_vi(cfg: &AppConfig) -> bool {
    match cfg.language {
        Language::Vi => true,
        Language::En => false,
        Language::System => ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|v| !v.is_empty())
            .map(|v| v.to_lowercase().starts_with("vi"))
            .unwrap_or(false),
    }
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

pub fn show(app: &AppHandle) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || show_now(&h));
}

fn show_now(app: &AppHandle) {
    let Some(win) = app.get_webview_window(DOCK) else { return };
    let _ = win.show();
    crate::dock::before_show(app, &win);
    let _ = win.set_focus();
    let _ = app.emit("dock-shown", ());
}

pub fn hide(app: &AppHandle) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || hide_now(&h));
}

fn hide_now(app: &AppHandle) {
    let Some(win) = app.get_webview_window(DOCK) else { return };
    crate::dock::before_hide(app, &win);
    let _ = win.hide();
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
            crate::dock::focus(&win);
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

pub fn setup_tray(app: &AppHandle, cfg: &AppConfig) -> tauri::Result<()> {
    let vi = is_vi(cfg);
    let toggle = MenuItem::with_id(app, "toggle", if vi { "Hiện / Ẩn dock" } else { "Show / hide dock" }, true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", if vi { "Cài đặt…" } else { "Settings…" }, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", if vi { "Thoát" } else { "Quit" }, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&toggle, &settings, &quit])?;
    let mut builder = TrayIconBuilder::with_id("edgemate").tooltip("Edgemate").menu(&menu).on_menu_event(|app, ev| match ev.id().as_ref() {
        "toggle" => toggle_dock(app),
        "settings" => {
            show(app);
            let _ = app.emit("open-settings", ());
        }
        "quit" => crate::commands::quit(app, false),
        _ => {}
    });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// Register the toggle hotkey; on failure emit `hotkey-error` (tray still works).
pub fn register_hotkey(app: &AppHandle, spec: &str) -> Result<(), String> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let res = parse_hotkey(spec).and_then(|sc| {
        gs.on_shortcut(sc, |app, _sc, ev| {
            if ev.state == ShortcutState::Pressed {
                toggle_dock(app);
            }
        })
        .map_err(|e| e.to_string())
    });
    if let Err(msg) = &res {
        eprintln!("edgemate: hotkey registration failed: {msg}");
        let _ = app.emit("hotkey-error", serde_json::json!({ "message": msg }));
    }
    if let Some(s) = app.try_state::<HotkeyStatus>() {
        s.record(&res);
    }
    res
}

/// Handle a second launch: `--toggle` toggles the running instance.
pub fn on_second_instance(app: &AppHandle, args: &[String]) {
    if args.iter().any(|a| a == "--toggle") {
        toggle_dock(app);
    } else {
        show(app);
    }
}

/// The dock may only show its own UI: dev server, Tauri's local origins. Everything else
/// (a link that slipped through, a form) is blocked; links open in the system browser instead.
pub fn navigation_allowed(url: &str) -> bool {
    let mut allowed = vec!["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"];
    if cfg!(debug_assertions) {
        allowed.extend(["http://localhost:1420", "http://127.0.0.1:1420"]); // dev server only
    }
    allowed.iter().any(|p| url == *p || url.starts_with(&format!("{p}/")))
}

pub fn nav_guard<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("nav-guard").on_navigation(|_w, url| navigation_allowed(url.as_str())).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_only_to_the_app_itself() {
        assert!(navigation_allowed("tauri://localhost/"));
        assert_eq!(navigation_allowed("http://127.0.0.1:1420/"), cfg!(debug_assertions));
        assert_eq!(navigation_allowed("http://localhost:1420/"), cfg!(debug_assertions));
        assert!(!navigation_allowed("https://example.com/"));
        assert!(!navigation_allowed("http://localhost:14200/"));
        assert!(!navigation_allowed("http://127.0.0.1:1420.evil.example/"));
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
}
