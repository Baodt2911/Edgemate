//! Dock placement on the primary monitor's right edge.
#[cfg(target_os = "linux")]
pub mod blur;
pub mod geometry;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub mod macos_ax;
pub mod platform;
pub mod push;
pub mod push_engine;
pub mod stub;
pub mod win_logic;
#[cfg(windows)]
pub mod windows;
#[cfg(target_os = "linux")]
pub mod x11;

use crate::config::{clamp_width, dock_bounds_for, DockBounds, RAIL_WIDTH};
use crate::AppState;
use geometry::{resize_steps, Rect, Step};
use platform::DockPlatform;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, WebviewWindow};

/// Active OS dock platform implementation.
pub fn platform() -> &'static dyn DockPlatform {
    #[cfg(target_os = "linux")]
    {
        &linux::LINUX
    }
    #[cfg(windows)]
    {
        &windows::WINDOWS
    }
    #[cfg(target_os = "macos")]
    {
        &macos::MACOS
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        &stub::STUB
    }
}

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
pub(crate) static LIVE: Mutex<Option<Rect>> = Mutex::new(None);

/// A logical width asked for by a drag that the main thread has not applied yet (0 = none) and
/// whether a job for it is queued: many requests between two frames become one resize.
pub(crate) static PENDING: AtomicU32 = AtomicU32::new(0);
static QUEUED: AtomicBool = AtomicBool::new(false);

/// The dock is collapsed to its rail (kept while the app runs, also across hide and show; the
/// saved width is never touched, so expanding brings the old width back).
pub(crate) static COLLAPSED: AtomicBool = AtomicBool::new(false);

/// The logical width the dock should have: the rail while collapsed, else the saved width.
pub fn width_for(collapsed: bool, saved: u32) -> u32 {
    if collapsed { RAIL_WIDTH } else { saved }
}

/// A hidden dock is not collapsed any more: the page opens up while nobody sees it, so the next
/// show starts from the whole dock instead of the rail.
pub fn forget_collapsed(collapsed: &AtomicBool) {
    collapsed.store(false, Ordering::SeqCst);
}

/// The width a dock gets when it is shown: always the full saved one. Showing (hotkey, tray,
/// `--toggle`) clears the collapsed state, since whoever asks for the dock wants all of it.
pub fn width_on_show(collapsed: &AtomicBool, saved: u32) -> u32 {
    collapsed.store(false, Ordering::SeqCst);
    saved
}

/// The smallest width the window may be given: the rail's while collapsed, else the normal minimum.
pub fn min_width_for(width_logical: u32, bounds: &DockBounds) -> u32 {
    if width_logical == RAIL_WIDTH { RAIL_WIDTH } else { bounds.min_width }
}

/// Whether the dock is collapsed (a reloaded page asks, so it never disagrees with the window).
#[tauri::command]
pub fn dock_collapsed() -> bool {
    COLLAPSED.load(Ordering::SeqCst)
}

/// Set the collapsed flag, resize with it, and keep it only when the resize worked. The flag
/// goes first because the resize reads it (through `physical_width`). A hidden dock (`live` is
/// false) has no window to resize: the state is kept for the next show.
pub(crate) fn collapse_transition(
    flag: &AtomicBool,
    collapsed: bool,
    live: bool,
    resize: impl FnOnce() -> bool,
) -> Result<(), String> {
    let previous = flag.swap(collapsed, Ordering::SeqCst);
    if !live || resize() {
        return Ok(());
    }
    flag.store(previous, Ordering::SeqCst);
    Err("resize_failed".into())
}

/// Collapse the dock to its rail, or bring the saved width back. The right edge stays put and
/// the reserved strip follows. The answer is the width now in use (logical px); it comes only
/// after the native resize has happened, and an error leaves everything as it was.
#[tauri::command]
pub async fn set_dock_collapsed(app: AppHandle, collapsed: bool) -> Result<u32, String> {
    PENDING.store(0, Ordering::SeqCst); // a drag step still queued must not undo this
    let saved = app.state::<AppState>().config.lock().unwrap().dock_width;
    let logical = width_for(collapsed, saved);
    let (tx, rx) = tokio::sync::oneshot::channel();
    let h = app.clone();
    app.run_on_main_thread(move || {
        let live = LIVE.lock().unwrap().is_some();
        let outcome = collapse_transition(&COLLAPSED, collapsed, live, || {
            h.get_webview_window(crate::shell::DOCK)
                .is_some_and(|win| platform().resize(&h, &win, logical, true).is_some())
        });
        let _ = tx.send(outcome);
    })
    .map_err(|e| e.to_string())?;
    match tokio::time::timeout(std::time::Duration::from_secs(3), rx).await {
        Ok(Ok(outcome)) => {
            if !collapsed && outcome.is_ok() {
                crate::notify::seen(&app);
            }
            outcome.map(|_| logical)
        }
        _ => Err("resize_timeout".into()),
    }
}

/// The monitor's width in logical px (the unit of the saved width and its limits).
pub(crate) fn logical_screen_width(monitor_w: u32, scale: f64) -> u32 {
    (monitor_w as f64 / scale.max(0.1)).floor() as u32
}

/// A logical dock width as physical px on this monitor: clamped as logical px first, then scaled.
pub fn physical_width(logical_w: u32, scale: f64, monitor_w: u32) -> u32 {
    physical_width_in(COLLAPSED.load(Ordering::SeqCst), logical_w, scale, monitor_w)
}

/// Like `physical_width`, for a known collapsed state. Only a collapsed dock may be as narrow as
/// the rail; an expanded one (a drag, a saved width) always obeys the normal limits.
pub fn physical_width_in(collapsed: bool, logical_w: u32, scale: f64, monitor_w: u32) -> u32 {
    let screen = logical_screen_width(monitor_w, scale);
    let logical = if collapsed && logical_w == RAIL_WIDTH { RAIL_WIDTH } else { clamp_width(logical_w, screen) };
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

/// Dock rectangle on the right edge of `work_area` within `monitor` (physical px, top-left origin).
pub fn work_area_dock_rect(work_area: Rect, monitor: Rect, dock_w: u32) -> Rect {
    let top = work_area.y.max(monitor.y);
    let bottom = (work_area.y + work_area.h as i32).min(monitor.y + monitor.h as i32);
    let mon_right = monitor.x + monitor.w as i32;
    let wa_right = work_area.x + work_area.w as i32;
    let right = if wa_right > monitor.x && wa_right <= mon_right { wa_right } else { mon_right };
    Rect {
        x: right - dock_w as i32,
        y: top,
        w: dock_w,
        h: (bottom - top).max(0) as u32,
    }
}

pub(crate) fn primary_monitor_rect(app: &AppHandle) -> Option<(Rect, f64)> {
    let m = app.primary_monitor().ok().flatten()?;
    let (p, s) = (m.position(), m.size());
    Some((Rect { x: p.x, y: p.y, w: s.width, h: s.height }, m.scale_factor()))
}

/// The width limits for the primary monitor, in logical px.
#[tauri::command]
pub fn dock_bounds(app: AppHandle) -> DockBounds {
    let w = platform()
        .work_area(&app)
        .map(|(_, m, s)| logical_screen_width(m.w, s))
        .unwrap_or(1920);
    dock_bounds_for(w)
}

/// Give the dock another width (logical px, clamped; the answer is the width used). While
/// dragging (`commit == false`) only the window follows; `commit == true` saves the width, moves
/// the reserved strip, updates what the glass reads and announces `dock-resized`.
#[tauri::command]
pub fn set_dock_width(app: AppHandle, width: i64, commit: bool) -> Result<u32, String> {
    let wanted = checked_width(width)?;
    #[cfg(target_os = "linux")]
    let (monitor, scale) = primary_monitor_rect(&app).ok_or("no_monitor")?;
    #[cfg(not(target_os = "linux"))]
    let (_, monitor, scale) = platform().work_area(&app).ok_or("no_monitor")?;
    let logical = clamp_width(wanted, logical_screen_width(monitor.w, scale));
    let h = app.clone();
    if commit {
        // Saved first: a refused save changes nothing on screen.
        PENDING.store(0, Ordering::SeqCst); // a drag step still queued must not undo the final width
        let prev = app.state::<AppState>().config.lock().unwrap().dock_width;
        if let Err(e) = crate::commit_config(&app, |c| c.dock_width = logical) {
            // A drag may have moved the window: put it back to the width that stays saved.
            let back = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(win) = back.get_webview_window(crate::shell::DOCK) {
                    let _ = platform().resize(&back, &win, prev, false);
                }
            });
            return Err(e);
        }
        app.run_on_main_thread(move || {
            if let Some(win) = h.get_webview_window(crate::shell::DOCK) {
                let _ = platform().resize(&h, &win, logical, true);
            }
        })
        .map_err(|e| e.to_string())?;
    } else {
        PENDING.store(logical, Ordering::SeqCst);
        if !QUEUED.swap(true, Ordering::SeqCst) {
            app.run_on_main_thread(move || {
                QUEUED.store(false, Ordering::SeqCst);
                let w = PENDING.swap(0, Ordering::SeqCst);
                if w != 0 {
                    if let Some(win) = h.get_webview_window(crate::shell::DOCK) {
                        let _ = platform().resize(&h, &win, w, false);
                    }
                }
            })
            .map_err(|e| {
                QUEUED.store(false, Ordering::SeqCst);
                e.to_string()
            })?;
        }
    }
    Ok(logical)
}

/// Realize / initialize the native dock window early.
pub fn prepare(app: &AppHandle, win: &WebviewWindow) {
    platform().prepare(app, win);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapsing_swaps_the_width_but_never_the_saved_one() {
        assert_eq!(width_for(false, 500), 500);
        assert_eq!(width_for(true, 500), crate::config::RAIL_WIDTH);
    }

    #[test]
    fn showing_the_dock_always_gives_it_its_full_saved_width() {
        use std::sync::atomic::AtomicBool;
        let flag = AtomicBool::new(true); // collapsed when it was hidden
        assert_eq!(width_on_show(&flag, 387), 387);
        assert!(!flag.load(Ordering::SeqCst)); // and it is not collapsed any more
        assert_eq!(width_on_show(&flag, 420), 420);
    }

    #[test]
    fn hiding_the_dock_forgets_that_it_was_collapsed() {
        use std::sync::atomic::AtomicBool;
        let flag = AtomicBool::new(true);
        forget_collapsed(&flag);
        assert!(!flag.load(Ordering::SeqCst));
    }

    #[test]
    fn only_a_collapsed_dock_may_be_as_narrow_as_the_rail() {
        // Expanded, a width of 52 (a drag to the edge) is lifted to the 320 minimum.
        assert_eq!(physical_width_in(false, RAIL_WIDTH, 1.5, 1920), 480);
        assert_eq!(physical_width_in(true, RAIL_WIDTH, 1.5, 1920), 78);
        assert_eq!(physical_width_in(true, 500, 1.0, 1920), 500);
    }

    #[test]
    fn the_collapsed_flag_is_set_before_the_resize_and_undone_when_it_fails() {
        use std::sync::atomic::AtomicBool;
        let flag = AtomicBool::new(false);
        // The resize reads the flag (through physical_width), so it must already be true.
        assert!(collapse_transition(&flag, true, true, || flag.load(Ordering::SeqCst)).is_ok());
        assert!(flag.load(Ordering::SeqCst));
        // A failed resize leaves the state as it was and says so.
        assert!(collapse_transition(&flag, false, true, || false).is_err());
        assert!(flag.load(Ordering::SeqCst));
        let other = AtomicBool::new(false);
        assert!(collapse_transition(&other, true, true, || false).is_err());
        assert!(!other.load(Ordering::SeqCst));
    }

    #[test]
    fn a_hidden_dock_only_remembers_the_state_for_the_next_show() {
        use std::sync::atomic::AtomicBool;
        let flag = AtomicBool::new(false);
        let mut resized = false;
        assert!(collapse_transition(&flag, true, false, || { resized = true; true }).is_ok());
        assert!(flag.load(Ordering::SeqCst));
        assert!(!resized);
    }

    #[test]
    fn the_window_may_shrink_to_the_rail_only_while_collapsed() {
        let b = dock_bounds_for(1920);
        assert_eq!(min_width_for(RAIL_WIDTH, &b), RAIL_WIDTH);
        assert_eq!(min_width_for(420, &b), 320);
    }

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

    #[test]
    fn glass_mode_serializes_snake_case() {
        use platform::GlassMode;
        assert_eq!(serde_json::to_string(&GlassMode::Image).unwrap(), "\"image\"");
        assert_eq!(serde_json::to_string(&GlassMode::Native).unwrap(), "\"native\"");
        assert_eq!(serde_json::to_string(&GlassMode::Solid).unwrap(), "\"solid\"");
    }

    #[test]
    fn work_area_dock_rect_leaves_the_taskbar() {
        let mon = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let work = Rect { x: 0, y: 0, w: 1920, h: 1040 };
        let r = work_area_dock_rect(work, mon, 420);
        assert_eq!(r, Rect { x: 1500, y: 0, w: 420, h: 1040 });
    }

    #[test]
    fn work_area_dock_rect_leaves_the_menu_bar() {
        let mon = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let work = Rect { x: 0, y: 25, w: 1920, h: 1055 };
        let r = work_area_dock_rect(work, mon, 420);
        assert_eq!(r, Rect { x: 1500, y: 25, w: 420, h: 1055 });
    }

    #[test]
    fn dock_stays_on_the_primary_monitor_when_a_second_one_is_left_of_it() {
        let mon = Rect { x: 1920, y: 0, w: 1920, h: 1080 };
        let work = Rect { x: 1920, y: 0, w: 1920, h: 1080 };
        let r = work_area_dock_rect(work, mon, 420);
        assert_eq!(r.x + r.w as i32, 3840);
        assert_eq!(r, Rect { x: 3420, y: 0, w: 420, h: 1080 });
    }
}
