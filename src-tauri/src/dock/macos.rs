//! macOS dock platform: floating Accessory window, vibrancy (HudWindow, Active), Edit submenu,
//! and dialog level lowering.
//!
//! Window-class handling sits behind `make_panel` so a later change can swap in `tauri-nspanel`
//! once validated on real macOS hardware (spec 6.1).
#![cfg(target_os = "macos")]

use super::geometry::{Rect, Step};
use super::macos_ax;
use super::platform::{DockPlatform, GlassMode};
use super::push::Frame;
use super::stub::monitor_work_area;
use super::{
    logical_screen_width, min_width_for, physical_width, plan_resize, work_area_dock_rect, Placement, CURRENT, LIVE, PENDING,
};
use crate::config::dock_bounds_for;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSFloatingWindowLevel, NSNormalWindowLevel, NSResponder, NSWindow,
    NSWindowCollectionBehavior,
};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, LogicalSize, PhysicalPosition, PhysicalSize, WebviewWindow};
use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

pub struct MacDock;

pub static MACOS: MacDock = MacDock;

/// The Accessibility prompt is shown at most once per run, so a refused permission never loops.
static PROMPTED: AtomicBool = AtomicBool::new(false);

fn push_enabled(app: &AppHandle) -> bool {
    app.state::<crate::AppState>().config.lock().unwrap().mac_push_windows
}

/// The dock's screen (visible frame) and strip width in points, from physical pixels.
fn points(work: Rect, rect: Rect, scale: f64) -> (Frame, f64) {
    let s = scale.max(0.1);
    let screen = Frame { x: work.x as f64 / s, y: work.y as f64 / s, w: work.w as f64 / s, h: work.h as f64 / s };
    (screen, rect.w as f64 / s)
}

/// Tell the worker which strip to keep clear (it only queues; nothing here waits for an app).
/// With the switch on it is always told, so windows are pushed as soon as Accessibility is
/// allowed, even when that happens while the dock is open. The answer is whether the edge is
/// reserved right now: switch on and permission given. The system prompt is shown once per run.
fn make_room(app: &AppHandle, work: Rect, rect: Rect, scale: f64) -> bool {
    if !push_enabled(app) {
        return false;
    }
    let prompt = !PROMPTED.swap(true, Ordering::SeqCst);
    let trusted = macos_ax::trusted(prompt);
    let (screen, dock_w) = points(work, rect, scale);
    macos_ax::show(screen, dock_w);
    trusted
}

/// `make_room` without the permission prompt (a committed resize is no moment to ask).
fn make_room_quiet(app: &AppHandle, work: Rect, rect: Rect, scale: f64) -> bool {
    if !push_enabled(app) {
        return false;
    }
    let trusted = macos_ax::trusted(false);
    let (screen, dock_w) = points(work, rect, scale);
    macos_ax::show(screen, dock_w);
    trusted
}

/// Re-read the switch and the permission for the dock that is showing (Settings calls it when
/// the user comes back from System Settings): `reserved` follows, nothing is prompted.
pub fn refresh_reserved(app: &AppHandle) {
    let reserved = push_enabled(app) && macos_ax::trusted(false);
    if let Some(p) = CURRENT.lock().unwrap().as_mut() {
        p.reserved = reserved;
    }
}

/// The Settings switch changed while the dock may be showing: put the windows back, or push them now.
pub fn set_push_enabled(app: &AppHandle, on: bool) {
    let Some(rect) = (*CURRENT.lock().unwrap()).map(|p| p.rect) else { return };
    let reserved = if on {
        match MACOS.work_area(app) {
            Some((work, _, scale)) => make_room(app, work, rect, scale),
            None => false,
        }
    } else {
        macos_ax::put_back_async();
        false
    };
    if let Some(p) = CURRENT.lock().unwrap().as_mut() {
        p.reserved = reserved;
    }
}

fn ns_window(win: &WebviewWindow) -> Option<&NSWindow> {
    let ptr = win.ns_window().ok()?;
    if ptr.is_null() {
        return None;
    }
    // SAFETY: `win.ns_window()` returns a valid `NSWindow*` on the main thread for the window's lifetime.
    Some(unsafe { &*(ptr as *const NSWindow) })
}

/// Configure the window's floating panel level and Spaces behavior.
/// Isolated here so a future `tauri-nspanel` swap touches only this function.
fn make_panel(win: &WebviewWindow) {
    if let Some(ns) = ns_window(win) {
        ns.setLevel(NSFloatingWindowLevel);
        ns.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
    }
}

fn install_edit_menu(app: &AppHandle) {
    let Ok(undo) = PredefinedMenuItem::undo(app, None) else { return };
    let Ok(redo) = PredefinedMenuItem::redo(app, None) else { return };
    let Ok(sep) = PredefinedMenuItem::separator(app) else { return };
    let Ok(cut) = PredefinedMenuItem::cut(app, None) else { return };
    let Ok(copy) = PredefinedMenuItem::copy(app, None) else { return };
    let Ok(paste) = PredefinedMenuItem::paste(app, None) else { return };
    let Ok(select_all) = PredefinedMenuItem::select_all(app, None) else { return };
    let Ok(edit) = Submenu::with_items(app, "Edit", true, &[&undo, &redo, &sep, &cut, &copy, &paste, &select_all]) else {
        return;
    };
    if let Ok(menu) = Menu::with_items(app, &[&edit]) {
        let _ = app.set_menu(menu);
    }
}

fn activate_app() {
    if let Some(mtm) = MainThreadMarker::new() {
        let ns_app = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)]
        ns_app.activateIgnoringOtherApps(true);
    }
}

/// Focus the inner `WKWebView` (not `contentView()`, which is wry's `WryWebViewParent` container).
fn focus_webview(win: &WebviewWindow) {
    let _ = win.with_webview(|wv| {
        let wv_ptr = wv.inner();
        let win_ptr = wv.ns_window();
        if !wv_ptr.is_null() && !win_ptr.is_null() {
            // SAFETY: called on the main thread while the webview and its NSWindow are alive;
            // `WKWebView` inherits from `NSView -> NSResponder`.
            unsafe {
                let ns = &*(win_ptr as *const NSWindow);
                let responder = &*(wv_ptr as *const NSResponder);
                let _ = ns.makeFirstResponder(Some(responder));
            }
        }
    });
}

impl DockPlatform for MacDock {
    fn prepare(&self, app: &AppHandle, win: &WebviewWindow) {
        macos_ax::init(crate::config_dir(app));
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        make_panel(win);
        install_edit_menu(app);
    }

    fn show(&self, app: &AppHandle, win: &WebviewWindow, width_logical: u32) -> Option<Rect> {
        let (work, monitor, scale) = self.work_area(app)?;
        let w = physical_width(width_logical, scale, monitor.w);
        let b = dock_bounds_for(logical_screen_width(monitor.w, scale));
        let screen_h = (monitor.h as f64 / scale.max(0.1)).round();
        let _ = win.set_min_size(Some(LogicalSize::new(min_width_for(width_logical, &b) as f64, 200.0)));
        let _ = win.set_max_size(Some(LogicalSize::new(b.max_width as f64, screen_h)));

        let rect = work_area_dock_rect(work, monitor, w);
        let _ = win.set_size(PhysicalSize::new(rect.w, rect.h));
        let _ = win.set_position(PhysicalPosition::new(rect.x, rect.y));
        *LIVE.lock().unwrap() = Some(rect);
        let screen = (monitor.x.max(0) as u32 + monitor.w, monitor.y.max(0) as u32 + monitor.h);
        *CURRENT.lock().unwrap() = Some(Placement { rect, monitor, screen, reserved: false });
        // Others are moved before the dock appears, so nothing is seen under it.
        let reserved = make_room(app, work, rect, scale);
        if let Some(p) = CURRENT.lock().unwrap().as_mut() {
            p.reserved = reserved;
        }

        let _ = win.show();
        make_panel(win);
        activate_app();
        if let Some(ns) = ns_window(win) {
            ns.makeKeyAndOrderFront(None);
        }
        focus_webview(win);
        Some(rect)
    }

    fn hide(&self, _app: &AppHandle, win: &WebviewWindow) {
        macos_ax::put_back_async();
        *CURRENT.lock().unwrap() = None;
        *LIVE.lock().unwrap() = None;
        PENDING.store(0, Ordering::SeqCst);
        if let Some(ns) = ns_window(win) {
            ns.orderOut(None);
        } else {
            let _ = win.hide();
        }
    }

    fn focus(&self, win: &WebviewWindow) {
        activate_app();
        if let Some(ns) = ns_window(win) {
            ns.makeKeyWindow();
        }
        focus_webview(win);
    }

    fn resize(&self, app: &AppHandle, win: &WebviewWindow, width_logical: u32, final_commit: bool) -> Option<Rect> {
        let (work, monitor, scale) = self.work_area(app)?;
        let phys_w = physical_width(width_logical, scale, monitor.w);
        let bounds = dock_bounds_for(logical_screen_width(monitor.w, scale));
        let _ = win.set_min_size(Some(LogicalSize::new(min_width_for(width_logical, &bounds) as f64, 200.0)));
        let old = (*LIVE.lock().unwrap())?;
        let (steps, new) = plan_resize(old, phys_w);
        if new != old {
            for step in steps {
                match step {
                    Step::Move { x, y } => {
                        let _ = win.set_position(PhysicalPosition::new(x, y));
                    }
                    Step::Resize { w, h } => {
                        let _ = win.set_size(PhysicalSize::new(w, h));
                    }
                }
            }
            *LIVE.lock().unwrap() = Some(new);
        }
        if !final_commit {
            return Some(new);
        }
        let reserved = {
            let mut cur = CURRENT.lock().unwrap();
            cur.as_mut().map(|p| {
                p.rect = new;
                p.reserved
            })
        };
        if reserved.is_some() {
            // The permission or the switch may have changed since the dock was shown.
            let reserved_now = make_room_quiet(app, work, new, scale);
            if let Some(p) = CURRENT.lock().unwrap().as_mut() {
                p.reserved = reserved_now;
            }
        }
        let _ = app.emit("dock-resized", ());
        Some(new)
    }

    fn quit(&self, _app: &AppHandle, _win: &WebviewWindow) {
        // The one place that waits, and only a moment: the restore runs on the worker.
        macos_ax::put_back_blocking(std::time::Duration::from_millis(1500));
    }

    fn work_area(&self, app: &AppHandle) -> Option<(Rect, Rect, f64)> {
        monitor_work_area(app)
    }

    fn glass(&self, win: &WebviewWindow) -> GlassMode {
        match apply_vibrancy(win, NSVisualEffectMaterial::HudWindow, Some(NSVisualEffectState::Active), None) {
            Ok(()) => GlassMode::Native,
            Err(_) => GlassMode::Solid,
        }
    }

    fn dialog_begin(&self, win: &WebviewWindow) {
        if let Some(ns) = ns_window(win) {
            ns.setLevel(NSNormalWindowLevel);
        }
        activate_app();
    }

    fn dialog_end(&self, win: &WebviewWindow) {
        if let Some(ns) = ns_window(win) {
            ns.setLevel(NSFloatingWindowLevel);
        }
    }
}
