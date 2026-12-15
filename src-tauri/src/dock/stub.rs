//! Fallback dock platform (used until per-OS Windows/macOS modules replace it).
use super::geometry::{Rect, Step};
use super::platform::{DockPlatform, GlassMode};
use super::{
    logical_screen_width, physical_width, plan_resize, work_area_dock_rect, Placement, CURRENT, LIVE, PENDING,
};
use crate::config::dock_bounds_for;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, LogicalSize, PhysicalPosition, PhysicalSize, WebviewWindow};

pub struct StubDock;

#[allow(dead_code)]
pub static STUB: StubDock = StubDock;

pub fn monitor_work_area(app: &AppHandle) -> Option<(Rect, Rect, f64)> {
    let m = app.primary_monitor().ok().flatten()?;
    let (mp, ms) = (m.position(), m.size());
    let monitor = Rect { x: mp.x, y: mp.y, w: ms.width, h: ms.height };
    let wa = m.work_area();
    let work = Rect { x: wa.position.x, y: wa.position.y, w: wa.size.width, h: wa.size.height };
    Some((work, monitor, m.scale_factor()))
}

impl DockPlatform for StubDock {
    fn prepare(&self, _app: &AppHandle, _win: &WebviewWindow) {}

    fn show(&self, app: &AppHandle, win: &WebviewWindow, width_logical: u32) -> Option<Rect> {
        let (work, monitor, scale) = self.work_area(app)?;
        let w = physical_width(width_logical, scale, monitor.w);
        let b = dock_bounds_for(logical_screen_width(monitor.w, scale));
        let screen_h = (monitor.h as f64 / scale.max(0.1)).round();
        let _ = win.set_min_size(Some(LogicalSize::new(b.min_width as f64, 200.0)));
        let _ = win.set_max_size(Some(LogicalSize::new(b.max_width as f64, screen_h)));
        let rect = work_area_dock_rect(work, monitor, w);
        let _ = win.set_size(PhysicalSize::new(rect.w, rect.h));
        let _ = win.set_position(PhysicalPosition::new(rect.x, rect.y));
        *LIVE.lock().unwrap() = Some(rect);
        let screen = (monitor.x.max(0) as u32 + monitor.w, monitor.y.max(0) as u32 + monitor.h);
        *CURRENT.lock().unwrap() = Some(Placement { rect, monitor, screen, reserved: false });
        let _ = win.show();
        let _ = win.set_focus();
        Some(rect)
    }

    fn hide(&self, _app: &AppHandle, win: &WebviewWindow) {
        *CURRENT.lock().unwrap() = None;
        *LIVE.lock().unwrap() = None;
        PENDING.store(0, Ordering::SeqCst);
        let _ = win.hide();
    }

    fn focus(&self, win: &WebviewWindow) {
        let _ = win.set_focus();
    }

    fn resize(&self, app: &AppHandle, win: &WebviewWindow, width_logical: u32, final_commit: bool) -> Option<Rect> {
        let (_, monitor, scale) = self.work_area(app)?;
        let phys_w = physical_width(width_logical, scale, monitor.w);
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
        if let Some(p) = CURRENT.lock().unwrap().as_mut() {
            p.rect = new;
        }
        let _ = app.emit("dock-resized", ());
        Some(new)
    }

    fn quit(&self, _app: &AppHandle, _win: &WebviewWindow) {}

    fn work_area(&self, app: &AppHandle) -> Option<(Rect, Rect, f64)> {
        monitor_work_area(app)
    }

    fn glass(&self, _win: &WebviewWindow) -> GlassMode {
        GlassMode::Solid
    }

    fn dialog_begin(&self, _win: &WebviewWindow) {}
    fn dialog_end(&self, _win: &WebviewWindow) {}
}
