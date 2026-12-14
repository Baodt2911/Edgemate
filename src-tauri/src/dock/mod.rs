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

/// Where the dock was last shown (physical pixels) and whether the edge is reserved.
/// Glass is only drawn when reserved: then nothing but the wallpaper sits behind the dock.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub rect: Rect,
    pub monitor: Rect,
    pub screen: (u32, u32),
    pub reserved: bool,
}
pub static CURRENT: Mutex<Option<Placement>> = Mutex::new(None);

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
    let (screen, workarea) = (x11::screen_size(), x11::workarea().unwrap_or(monitor));
    #[cfg(not(target_os = "linux"))]
    let (screen, workarea): (Option<(u32, u32)>, Rect) = (None, monitor);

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
    let mut reserved = false;
    #[cfg(target_os = "linux")]
    if let Some(id) = x11::xid(win) {
        // Reserve only when the root size is known and the monitor is at its right edge.
        let strut = screen.and_then(|(sw, _)| strut_partial(monitor, sw, rect.w));
        reserved = strut.is_some() && x11::set_strut(id, strut.unwrap()).is_some();
        if !reserved {
            let _ = x11::set_strut(id, [0; 12]);
        }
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
    let screen = screen.unwrap_or((monitor.x as u32 + monitor.w, monitor.y as u32 + monitor.h));
    *CURRENT.lock().unwrap() = Some(Placement { rect, monitor, screen, reserved });
    Some(rect)
}

/// Release the reserved edge before hiding. Call on the main thread.
pub fn hide(_app: &AppHandle, win: &WebviewWindow) {
    FOCUS.next();
    *CURRENT.lock().unwrap() = None;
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

/// Ask the WM for keyboard focus on the dock.
pub fn focus(win: &WebviewWindow) {
    #[cfg(target_os = "linux")]
    if let Some(id) = x11::xid(win) {
        let _ = x11::activate(id);
    }
    let _ = win.set_focus();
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
