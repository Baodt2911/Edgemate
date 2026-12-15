//! Linux X11/GTK dock platform implementation.
use super::geometry::{dock_rect, strut_partial, Rect, Step};
use super::platform::{DockPlatform, GlassMode};
use super::{
    logical_screen_width, physical_width, plan_resize, primary_monitor_rect, x11, Placement, CURRENT, FOCUS, LIVE, PENDING,
};
use crate::config::dock_bounds_for;
use gtk::prelude::*;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, LogicalSize, PhysicalPosition, PhysicalSize, WebviewWindow};

pub struct LinuxDock;

pub static LINUX: LinuxDock = LinuxDock;

impl DockPlatform for LinuxDock {
    fn prepare(&self, _app: &AppHandle, win: &WebviewWindow) {
        if let Ok(gw) = win.gtk_window() {
            gw.set_type_hint(gtk::gdk::WindowTypeHint::Dock);
            gw.realize();
        }
    }

    fn show(&self, app: &AppHandle, win: &WebviewWindow, width_logical: u32) -> Option<Rect> {
        let _ = win.show();
        let (workarea, monitor, scale) = self.work_area(app)?;
        let w = physical_width(width_logical, scale, monitor.w);
        let b = dock_bounds_for(logical_screen_width(monitor.w, scale));
        let screen_h = (monitor.h as f64 / scale.max(0.1)).round();
        let _ = win.set_min_size(Some(LogicalSize::new(b.min_width as f64, 200.0)));
        let _ = win.set_max_size(Some(LogicalSize::new(b.max_width as f64, screen_h)));

        let screen = x11::screen_size();
        let rect = dock_rect(workarea, monitor, w);
        let _ = win.set_size(PhysicalSize::new(rect.w, rect.h));
        let _ = win.set_position(PhysicalPosition::new(rect.x, rect.y));
        *LIVE.lock().unwrap() = Some(rect);

        if let Ok(gw) = win.gtk_window() {
            gw.set_skip_taskbar_hint(true);
            gw.set_skip_pager_hint(true);
            gw.set_keep_above(true);
        }
        let mut reserved = false;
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
        let _ = win.set_focus();
        Some(rect)
    }

    fn hide(&self, _app: &AppHandle, win: &WebviewWindow) {
        FOCUS.next();
        *CURRENT.lock().unwrap() = None;
        *LIVE.lock().unwrap() = None;
        PENDING.store(0, Ordering::SeqCst);
        if let Some(id) = x11::xid(win) {
            let _ = x11::set_strut(id, [0; 12]);
        }
        let _ = win.hide();
    }

    fn focus(&self, win: &WebviewWindow) {
        if let Some(id) = x11::xid(win) {
            let _ = x11::activate(id);
        }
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
        let placed = {
            let mut cur = CURRENT.lock().unwrap();
            if let Some(p) = cur.as_mut() {
                p.rect = new;
            }
            *cur
        };
        if let (Some(p), Some(id)) = (placed, x11::xid(win)) {
            let strut = if p.reserved { strut_partial(p.monitor, p.screen.0, new.w) } else { None };
            let _ = x11::set_strut(id, strut.unwrap_or([0; 12]));
        }
        let _ = app.emit("dock-resized", ());
        Some(new)
    }

    fn quit(&self, app: &AppHandle, win: &WebviewWindow) {
        self.hide(app, win);
    }

    fn work_area(&self, app: &AppHandle) -> Option<(Rect, Rect, f64)> {
        let (monitor, scale) = primary_monitor_rect(app)?;
        let workarea = x11::workarea().unwrap_or(monitor);
        Some((workarea, monitor, scale))
    }

    fn glass(&self, _win: &WebviewWindow) -> GlassMode {
        GlassMode::Image
    }

    fn dialog_begin(&self, _win: &WebviewWindow) {}
    fn dialog_end(&self, _win: &WebviewWindow) {}
}
