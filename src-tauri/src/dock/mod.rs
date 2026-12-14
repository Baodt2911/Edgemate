//! Dock placement on the primary monitor's right edge.
pub mod geometry;
#[cfg(target_os = "linux")]
pub mod x11;

#[cfg(target_os = "linux")]
use gtk::prelude::*;
use crate::config::{clamp_width, dock_bounds_for, DockBounds};
use crate::AppState;
use geometry::{dock_rect, resize_steps, strut_partial, Rect, Step};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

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

/// Where the window is right now (physical px) while shown; it differs from `CURRENT.rect`
/// during a drag, because the strut and the glass follow only when the width is committed.
static LIVE: Mutex<Option<Rect>> = Mutex::new(None);

/// A width asked for by a drag that the main thread has not applied yet (0 = none) and whether a
/// job for it is queued: many requests between two frames become one resize.
static PENDING: AtomicU32 = AtomicU32::new(0);
static QUEUED: AtomicBool = AtomicBool::new(false);

/// The monitor's width in logical px (the unit of the saved width and its limits).
fn logical_screen_width(monitor_w: u32, scale: f64) -> u32 {
    (monitor_w as f64 / scale.max(0.1)).floor() as u32
}

/// A logical dock width as physical px on this monitor: clamped as logical px first, then scaled.
pub fn physical_width(logical_w: u32, scale: f64, monitor_w: u32) -> u32 {
    let logical = clamp_width(logical_w, logical_screen_width(monitor_w, scale));
    (logical as f64 * scale).round() as u32
}

/// The width the page sent, as a number the clamp can take (negative or beyond u32 is refused).
pub fn checked_width(v: i64) -> Result<u32, String> {
    u32::try_from(v).map_err(|_| "invalid_width".to_string())
}

/// The steps that give `old` the width `new_w` with the same right edge, and the rect after them.
pub fn plan_resize(old: Rect, new_w: u32) -> ([Step; 2], Rect) {
    let steps = resize_steps(old, new_w);
    let right = old.x + old.w as i32;
    (steps, Rect { x: right - new_w as i32, y: old.y, w: new_w, h: old.h })
}

fn primary_monitor_rect(app: &AppHandle) -> Option<(Rect, f64)> {
    let m = app.primary_monitor().ok().flatten()?;
    let (p, s) = (m.position(), m.size());
    Some((Rect { x: p.x, y: p.y, w: s.width, h: s.height }, m.scale_factor()))
}

/// Position the dock, reserve the edge (X11), and return its rect. Call on the main thread.
pub fn show(app: &AppHandle, win: &WebviewWindow) -> Option<Rect> {
    let (monitor, scale) = primary_monitor_rect(app)?;
    let logical_w = app.state::<AppState>().config.lock().unwrap().dock_width;
    let w = physical_width(logical_w, scale, monitor.w);
    // The window is resizable (so a new width may be set from code), within the limits for this screen.
    let b = dock_bounds_for(logical_screen_width(monitor.w, scale));
    let screen_h = (monitor.h as f64 / scale.max(0.1)).round();
    let _ = win.set_min_size(Some(LogicalSize::new(b.min_width as f64, 200.0)));
    let _ = win.set_max_size(Some(LogicalSize::new(b.max_width as f64, screen_h)));

    #[cfg(target_os = "linux")]
    let (screen, workarea) = (x11::screen_size(), x11::workarea().unwrap_or(monitor));
    #[cfg(not(target_os = "linux"))]
    let (screen, workarea): (Option<(u32, u32)>, Rect) = (None, monitor);

    let rect = dock_rect(workarea, monitor, w);
    let _ = win.set_size(PhysicalSize::new(rect.w, rect.h));
    let _ = win.set_position(PhysicalPosition::new(rect.x, rect.y));
    *LIVE.lock().unwrap() = Some(rect);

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

/// Give the shown window the width `phys_w` (physical px), right edge fixed. With `commit` the
/// placement the glass reads and the reserved strip follow too. Call on the main thread.
fn apply_width(app: &AppHandle, phys_w: u32, commit: bool) {
    let Some(win) = app.get_webview_window(crate::shell::DOCK) else { return };
    let Some(old) = *LIVE.lock().unwrap() else { return }; // hidden: the next show uses the saved width
    let (steps, new) = plan_resize(old, phys_w);
    if new != old {
        for step in steps {
            match step {
                Step::Move { x, y } => { let _ = win.set_position(PhysicalPosition::new(x, y)); }
                Step::Resize { w, h } => { let _ = win.set_size(PhysicalSize::new(w, h)); }
            }
        }
        *LIVE.lock().unwrap() = Some(new);
    }
    if !commit {
        return;
    }
    let placed = {
        let mut cur = CURRENT.lock().unwrap();
        if let Some(p) = cur.as_mut() { p.rect = new; }
        *cur
    };
    #[cfg(target_os = "linux")]
    if let (Some(p), Some(id)) = (placed, x11::xid(&win)) {
        let strut = if p.reserved { strut_partial(p.monitor, p.screen.0, new.w) } else { None };
        let _ = x11::set_strut(id, strut.unwrap_or([0; 12]));
    }
    let _ = placed;
    let _ = app.emit("dock-resized", ());
}

/// The width limits for the primary monitor, in logical px.
#[tauri::command]
pub fn dock_bounds(app: AppHandle) -> DockBounds {
    let w = primary_monitor_rect(&app).map(|(m, s)| logical_screen_width(m.w, s)).unwrap_or(1920);
    dock_bounds_for(w)
}

/// Give the dock another width (logical px, clamped; the answer is the width used). While
/// dragging (`commit == false`) only the window follows; `commit == true` saves the width, moves
/// the reserved strip, updates what the glass reads and announces `dock-resized`.
#[tauri::command]
pub fn set_dock_width(app: AppHandle, width: i64, commit: bool) -> Result<u32, String> {
    let wanted = checked_width(width)?;
    let (monitor, scale) = primary_monitor_rect(&app).ok_or("no_monitor")?;
    let logical = clamp_width(wanted, logical_screen_width(monitor.w, scale));
    let phys = physical_width(logical, scale, monitor.w);
    let h = app.clone();
    if commit {
        // Saved first: a refused save changes nothing on screen.
        PENDING.store(0, Ordering::SeqCst); // a drag step still queued must not undo the final width
        if let Err(e) = crate::commit_config(&app, |c| c.dock_width = logical) {
            // A drag may have moved the window: put it back to the width that stays saved.
            let kept = CURRENT.lock().unwrap().map(|p| p.rect.w);
            if let Some(w) = kept {
                let back = app.clone();
                let _ = app.run_on_main_thread(move || apply_width(&back, w, false));
            }
            return Err(e);
        }
        app.run_on_main_thread(move || apply_width(&h, phys, true)).map_err(|e| e.to_string())?;
    } else {
        PENDING.store(phys, Ordering::SeqCst);
        if !QUEUED.swap(true, Ordering::SeqCst) {
            app.run_on_main_thread(move || {
                QUEUED.store(false, Ordering::SeqCst);
                let w = PENDING.swap(0, Ordering::SeqCst);
                if w != 0 { apply_width(&h, w, false); }
            })
            .map_err(|e| { QUEUED.store(false, Ordering::SeqCst); e.to_string() })?;
        }
    }
    Ok(logical)
}

/// Release the reserved edge before hiding. Call on the main thread.
pub fn hide(_app: &AppHandle, win: &WebviewWindow) {
    FOCUS.next();
    *CURRENT.lock().unwrap() = None;
    *LIVE.lock().unwrap() = None;
    PENDING.store(0, Ordering::SeqCst);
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

    #[test]
    fn show_converts_logical_width_to_physical_after_clamping() {
        // 3840 physical px at scale 2 = 1920 logical: 2000 is cut to 960 logical = 1920 physical.
        assert_eq!(physical_width(2000, 2.0, 3840), 1920);
        assert_eq!(physical_width(420, 2.0, 3840), 840);
        assert_eq!(physical_width(420, 1.0, 1920), 420);
        assert_eq!(physical_width(420, 1.25, 2400), 525);
        assert_eq!(physical_width(10, 2.0, 3840), 640);
    }

    #[test]
    fn logical_screen_width_rounds_down_on_fractional_scales() {
        // 1366 px at 1.25 is 1092.8 logical px: the limits use the whole pixels that exist.
        assert_eq!(logical_screen_width(1366, 1.25), 1092);
        assert_eq!(logical_screen_width(1920, 1.0), 1920);
        assert_eq!(logical_screen_width(3840, 2.0), 1920);
    }

    #[test]
    fn set_dock_width_rejects_non_numeric_via_try_from() {
        assert_eq!(checked_width(420), Ok(420));
        assert!(checked_width(-1).is_err());
        assert!(checked_width(i64::MAX).is_err());
        assert!(checked_width(u32::MAX as i64 + 1).is_err());
        // Anything that is a number is clamped later, not refused.
        assert_eq!(checked_width(5_000_000), Ok(5_000_000));
    }

    #[test]
    fn live_rect_follows_the_steps_and_keeps_the_right_edge() {
        let old = Rect { x: 1500, y: 20, w: 420, h: 1000 };
        let (steps, new) = plan_resize(old, 500);
        assert_eq!(new, Rect { x: 1420, y: 20, w: 500, h: 1000 });
        assert_eq!(steps[0], geometry::Step::Move { x: 1420, y: 20 });
    }
}
