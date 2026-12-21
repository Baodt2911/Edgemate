//! Linux X11/GTK dock platform implementation.
use super::geometry::{dock_rect, strut_partial, Rect};
use super::platform::{DockPlatform, GlassMode};
use super::{
    logical_screen_width, physical_width, plan_resize, primary_monitor_rect, x11, Placement, CURRENT, FOCUS, LIVE, PENDING,
};
use crate::config::dock_bounds_for;
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::Instant;
#[cfg(test)]
use std::time::Duration;
use webkit2gtk::{WebView, WebViewExt};
use tauri::{AppHandle, Emitter, LogicalSize, PhysicalPosition, PhysicalSize, WebviewWindow};

pub struct LinuxDock;

/// The window is transparent (`tauri.linux.conf.json`): the glass is native when a compositor
/// blurs what is behind it, otherwise the dock paints the blurred wallpaper copy over it.
/// Main thread only; `blur::probe_cinnamon` must have run first.
fn compositor_blur(win: &WebviewWindow) -> bool {
    use super::blur;
    // Asked of KWin even when the mode is forced, so a forced native dock is still blurred there.
    let kde = blur::is_kde(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
        && x11::xid(win).is_some_and(x11::request_kde_blur);
    blur::forced(std::env::var("EDGEMATE_GLASS").ok().as_deref()).unwrap_or(kde || blur::cinnamon_blurs())
}

/// What shows where the page has not painted (startup, a dead renderer): the dock's solid colour,
/// or nothing when a compositor blur shows the desktop.
fn set_backing(win: &WebviewWindow, clear: bool) {
    let _ = win.with_webview(move |webview| {
        let rgba = if clear {
            gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0)
        } else {
            gtk::gdk::RGBA::new(0x16 as f64 / 255.0, 0x17 as f64 / 255.0, 0x1c as f64 / 255.0, 1.0)
        };
        webview.inner().set_background_color(&rgba);
    });
}

pub static LINUX: LinuxDock = LinuxDock;

// A dead renderer leaves GTK and the global shortcut alive. Recover the same
// webview, keeping the existing Tauri IPC setup and the running Rust sessions.
fn watch_renderer(view: &WebView) {
    use crate::recovery::{Action, ReloadGate};
    let gate = Rc::new(std::cell::RefCell::new(ReloadGate::default()));
    let retry = gate.clone();
    view.connect_map(move |view| {
        let action = retry.borrow_mut().mapped();
        if action == Action::Reload {
            eprintln!("Dock renderer action=reload-on-map");
            view.reload();
        }
    });
    let start = Instant::now();
    view.connect_web_process_terminated(move |view, reason| {
        let now = start.elapsed().as_millis() as u64;
        let visible = view.is_mapped();
        let elapsed_ms = gate.borrow().last.map_or(now, |t| now - t);
        let action = gate.borrow_mut().terminated(now, visible);
        eprintln!("Dock renderer reason={reason:?} elapsed_ms={elapsed_ms} visible={visible} action={action:?}");
        if action == Action::Reload { view.reload(); }
    });
}

// Tauri claims the outer 5 px of an undecorated WebView before the page
// receives pointerdown. Handle the dock's left edge before that GTK signal.
// X11 continues delivering the drag to the pressed widget outside its bounds.
fn watch_resize(view: &WebView, app: AppHandle) {
    use gtk::gdk::EventType::*;
    use gtk::glib::Propagation::{Proceed, Stop};
    use tauri::Manager;

    #[derive(Clone, Copy)]
    struct Drag {
        start_x: i32,
        width: i32,
        target: Option<(u32, i32)>,
    }

    fn finish(app: &AppHandle, drag: Option<Drag>) {
        if let Some((width, _)) = drag.and_then(|d| d.target) {
            let result = super::set_dock_width(app.clone(), width.into(), true);
            let _ = app.emit("dock-drag", if result.is_ok() { "end" } else { "failed" });
        }
    }

    let state = Rc::new(Cell::new(None::<Drag>));
    let cancel = {
        let state = state.clone();
        let app = app.clone();
        move || finish(&app, state.take())
    };
    let hidden = cancel.clone();
    view.connect_unmap(move |_| hidden());
    view.connect_grab_broken_event(move |_, event| {
        if !event.is_keyboard() {
            cancel();
        }
        Proceed
    });
    let queued = Rc::new(Cell::new(false));
    view.connect_event(move |view, event| {
        let kind = event.event_type();
        if state.get().is_none() && !matches!(kind, ButtonPress | DoubleButtonPress) {
            return Proceed;
        }
        let Some((x, y)) = event.coords() else { return Proceed };
        let Some((root_x, _)) = event.root_coords() else { return Proceed };
        if matches!(kind, ButtonPress | DoubleButtonPress) && event.button() == Some(1) && (0.0..10.0).contains(&x) {
            // The rail has no resize edge, but Tauri's own edge handling must not get it either.
            if super::COLLAPSED.load(std::sync::atomic::Ordering::SeqCst) {
                return Stop;
            }
            let mut drag = Drag { start_x: root_x as i32, width: view.allocated_width(), target: None };
            if kind == DoubleButtonPress {
                state.set(None);
                drag.target = Some((crate::config::WIDTH_DEFAULT, 0));
                finish(&app, Some(drag));
            } else {
                state.set(Some(drag));
            }
            return Stop;
        }
        let Some(mut drag) = state.get() else { return Proceed };
        let released = kind == ButtonRelease && event.button() == Some(1);
        if !released && kind != MotionNotify {
            return Proceed;
        }
        let delta = drag.start_x - root_x as i32;
        if drag.target.is_some() || delta.abs() >= 3 {
            drag.target = Some(((drag.width + delta).max(0) as u32, y as i32));
        }
        state.set(Some(drag));
        if released {
            // Use the release coordinate even if the last frame has not run.
            finish(&app, state.take());
        } else if drag.target.is_some() && !queued.replace(true) {
            let (state, queued, app) = (state.clone(), queued.clone(), app.clone());
            view.add_tick_callback(move |view, _| {
                queued.set(false);
                if let Some((width, y)) = state.get().and_then(|d| d.target) {
                    if let Some(win) = app.get_webview_window(crate::shell::DOCK) {
                        if let Some(rect) = LINUX.resize(&app, &win, width, false) {
                            let actual = rect.w / view.scale_factor().max(1) as u32;
                            let _ = app.emit("dock-drag", (actual, y));
                        }
                    }
                }
                gtk::glib::ControlFlow::Break
            });
        }
        Stop
    });
}

impl DockPlatform for LinuxDock {
    fn prepare(&self, app: &AppHandle, win: &WebviewWindow) {
        set_backing(win, false); // opaque until glass() finds a compositor blur
        let handle = app.clone();
        if let Err(err) = win.with_webview(move |webview| {
            watch_renderer(&webview.inner());
            watch_resize(&webview.inner(), handle);
        }) {
            eprintln!("Cannot monitor dock renderer: {err}");
        }
        if let Ok(gw) = win.gtk_window() {
            gw.set_type_hint(gtk::gdk::WindowTypeHint::Dock);
            gw.realize();
        }
    }

    fn show(&self, app: &AppHandle, win: &WebviewWindow, width_logical: u32) -> Option<Rect> {
        let Some((workarea, monitor, scale)) = self.work_area(app) else {
            let _ = win.show();
            return None;
        };
        let w = physical_width(width_logical, scale, monitor.w);
        let b = dock_bounds_for(logical_screen_width(monitor.w, scale));
        let screen_h = (monitor.h as f64 / scale.max(0.1)).round();
        // Always the rail's width: the window manager reads these hints asynchronously, so changing them
        // right before a resize leaves the old minimum in force (the dock then stays 320 px and sticks
        // out of the screen). The 320 px lower limit is kept by clamp_width.
        let _ = win.set_min_size(Some(LogicalSize::new(crate::config::RAIL_WIDTH as f64, 200.0)));
        let _ = win.set_max_size(Some(LogicalSize::new(b.max_width as f64, screen_h)));

        let screen = x11::screen_size();
        let rect = dock_rect(workarea, monitor, w);
        let _ = win.set_size(PhysicalSize::new(rect.w, rect.h));
        let _ = win.set_position(PhysicalPosition::new(rect.x, rect.y));
        *LIVE.lock().unwrap() = Some(rect);
        // Only now: mapped first, a dock that changes width would show up at its old size and jump.
        let _ = win.show();
        // Some window managers place a window by itself when it maps: say again where it belongs.
        let _ = win.set_position(PhysicalPosition::new(rect.x, rect.y));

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
        let (monitor, scale) = primary_monitor_rect(app)?;
        let phys_w = physical_width(width_logical, scale, monitor.w);
        let old = (*LIVE.lock().unwrap())?;
        let (_, new) = plan_resize(old, phys_w);
        if new != old {
            // One ConfigureWindow request keeps the right edge anchored. GDK
            // uses logical coordinates, while LIVE stores physical pixels.
            let window = win.gtk_window().ok()?.window()?;
            let factor = window.scale_factor().max(1);
            window.move_resize(new.x / factor, new.y / factor, new.w as i32 / factor, new.h as i32 / factor);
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

    fn glass(&self, win: &WebviewWindow) -> GlassMode {
        let native = compositor_blur(win);
        set_backing(win, native);
        if native { GlassMode::Native } else { GlassMode::Image }
    }

    fn dialog_begin(&self, _win: &WebviewWindow) {}
    fn dialog_end(&self, _win: &WebviewWindow) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use webkit2gtk::LoadEvent;

    #[test]
    #[ignore = "requires WebKitGTK and an isolated X display, run npm run test:renderer"]
    fn renderer_recovers_then_waits_for_remap() {
        gtk::init().unwrap();
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        let view = WebView::new();
        window.add(&view);
        window.show_all();
        watch_renderer(&view);
        let loads = Rc::new(Cell::new(0));
        let count = loads.clone();
        view.connect_load_changed(move |_, event| {
            if event == LoadEvent::Finished {
                count.set(count.get() + 1);
            }
        });
        let pump = |until: &dyn Fn() -> bool, timeout: Duration| {
            let start = Instant::now();
            while !until() && start.elapsed() < timeout {
                gtk::main_iteration_do(false);
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let wait_for = |n| {
            pump(&|| loads.get() >= n, Duration::from_secs(5));
            assert_eq!(loads.get(), n);
        };
        view.load_uri("data:text/html,<title>Dock</title>");
        wait_for(1);
        view.terminate_web_process();
        wait_for(2);
        view.terminate_web_process();
        pump(&|| false, Duration::from_millis(500));
        assert_eq!(loads.get(), 2);
        window.hide();
        window.show_all();
        wait_for(3);
    }
}
