//! Dock placement on the primary monitor's right edge.
pub mod geometry;
#[cfg(target_os = "linux")]
pub mod x11;

#[cfg(target_os = "linux")]
use gtk::prelude::*;
use crate::config::clamp_width;
use crate::AppState;
use geometry::{dock_rect, strut_partial, Rect};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

/// Each show/hide takes a new generation; a pending focus retry only acts while its ticket is current.
#[derive(Default)]
pub struct FocusGen(std::sync::atomic::AtomicU64);
impl FocusGen {
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
    }
    pub fn is_current(&self, t: u64) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst) == t
    }
}
pub static FOCUS: FocusGen = FocusGen(std::sync::atomic::AtomicU64::new(0));

/// Last rect the dock was shown at (physical pixels), read by the glass task.
pub static CURRENT: Mutex<Option<Rect>> = Mutex::new(None);

fn primary_monitor_rect(app: &AppHandle) -> Option<(Rect, f64)> {
    let m = app.primary_monitor().ok().flatten()?;
    let (p, s) = (m.position(), m.size());
    Some((Rect { x: p.x, y: p.y, w: s.width, h: s.height }, m.scale_factor()))
}

/// Position the dock, reserve the edge (X11), and return its rect. Call on the main thread.
pub fn show(app: &AppHandle, win: &WebviewWindow) -> Option<Rect> {
    let (monitor, scale) = primary_monitor_rect(app)?;
    let logical_w = app.state::<AppState>().config.lock().unwrap().dock_width;
    let w = clamp_width((logical_w as f64 * scale).round() as u32, monitor.w);

    #[cfg(target_os = "linux")]
    let (screen_w, workarea) = x11::screen_and_workarea()
        .map(|((sw, _), wa)| (sw, wa))
        .unwrap_or((monitor.x as u32 + monitor.w, monitor));
    #[cfg(not(target_os = "linux"))]
    let (screen_w, workarea) = (monitor.x as u32 + monitor.w, monitor);

    let rect = dock_rect(workarea, monitor, w);
    let _ = win.set_size(PhysicalSize::new(rect.w, rect.h));
    let _ = win.set_position(PhysicalPosition::new(rect.x, rect.y));

    #[cfg(target_os = "linux")]
    if let Ok(gw) = win.gtk_window() {
        gw.set_skip_taskbar_hint(true);
        gw.set_skip_pager_hint(true);
        gw.set_keep_above(true);
    }
    #[cfg(target_os = "linux")]
    if let Some(id) = x11::xid(win) {
        let _ = x11::set_strut(id, strut_partial(monitor, screen_w, rect.w).unwrap_or([0; 12]));
        // The window maps asynchronously; focus it once it is viewable, unless hidden meanwhile.
        let ticket = FOCUS.next();
        std::thread::spawn(move || {
            for _ in 0..10 {
                std::thread::sleep(std::time::Duration::from_millis(40));
                if !FOCUS.is_current(ticket) || x11::activate(id).is_some() {
                    break;
                }
            }
        });
    }
    *CURRENT.lock().unwrap() = Some(rect);
    Some(rect)
}

/// Release the reserved edge before hiding. Call on the main thread.
pub fn hide(_app: &AppHandle, win: &WebviewWindow) {
    FOCUS.next();
    #[cfg(target_os = "linux")]
    if let Some(id) = x11::xid(win) {
        let _ = x11::set_strut(id, [0; 12]);
    }
    let _ = win;
}

/// Realize the native window early so its XID exists before the first show.
pub fn prepare(win: &WebviewWindow) {
    #[cfg(target_os = "linux")]
    if let Ok(gw) = win.gtk_window() {
        gw.set_type_hint(gtk::gdk::WindowTypeHint::Dock);
        gw.realize();
    }
    let _ = win;
}

pub fn before_show(app: &AppHandle, win: &WebviewWindow) {
    let _ = show(app, win);
}
pub fn before_hide(app: &AppHandle, win: &WebviewWindow) {
    hide(app, win);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_invalidates_pending_focus() {
        let g = FocusGen::default();
        let ticket = g.next();
        assert!(g.is_current(ticket));
        g.next(); // a hide or a new show
        assert!(!g.is_current(ticket));
    }
}
