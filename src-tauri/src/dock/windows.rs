//! Windows dock platform: AppBar edge reservation, subclass message handling, WS_EX_TOOLWINDOW
//! enforcement, and Windows 11 22H2+ Acrylic glass.
#![cfg(windows)]

use super::geometry::{Rect, Step};
use super::platform::{DockPlatform, GlassMode};
use super::stub::monitor_work_area;
use super::win_logic::{
    appbar_rect, decide, fix_exstyle, fix_style, glass_for_build, Action, Reservation, WinGlass, WM_APP_BAR,
};
use super::{
    logical_screen_width, min_width_for, physical_width, plan_resize, work_area_dock_rect, Placement, CURRENT, LIVE, PENDING,
};
use crate::config::dock_bounds_for;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};
use windows::core::{w, PCWSTR};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage, SetWindowSubclass, ABE_RIGHT,
    ABM_ACTIVATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, ABM_WINDOWPOSCHANGED, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowLongPtrW, RegisterWindowMessageW, SetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, GWL_STYLE, HWND_BOTTOM, HWND_TOPMOST, STYLESTRUCT, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
};

/// Blur-behind for Windows 10 1809 up to Windows 11 21H2, through the undocumented
/// `SetWindowCompositionAttribute`. `window_vibrancy::apply_blur` makes the same call but ignores
/// its result, so a refused request would still be reported as glass; here it is `false`, and the
/// caller falls back to a solid background.
fn enable_blur_behind(hwnd: HWND) -> bool {
    #[repr(C)]
    struct AccentPolicy {
        accent_state: u32,
        accent_flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }
    #[repr(C)]
    struct CompositionAttribData {
        attrib: u32,
        data: *mut AccentPolicy,
        size: usize,
    }
    type SetWca = unsafe extern "system" fn(HWND, *mut CompositionAttribData) -> i32;
    const WCA_ACCENT_POLICY: u32 = 0x13;
    const ACCENT_ENABLE_BLURBEHIND: u32 = 3;
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return false };
        let Some(f) = GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute")) else { return false };
        let set: SetWca = std::mem::transmute(f);
        let mut policy = AccentPolicy { accent_state: ACCENT_ENABLE_BLURBEHIND, accent_flags: 2, gradient_color: 0, animation_id: 0 };
        let mut data = CompositionAttribData { attrib: WCA_ACCENT_POLICY, data: &mut policy, size: std::mem::size_of::<AccentPolicy>() };
        set(hwnd, &mut data) != 0
    }
}

/// Tao sizes the window by its client area and adds the frame it believes the window has, but the
/// client area is the whole window rect here (`Action::NoFrame`), so that frame would be 16 px of
/// extra width and 8 of height and would push the dock past the edge it reserved. The dock's rect
/// is its outer rect: place it as such.
fn put(win: &WebviewWindow, r: Rect) {
    let Some(hwnd) = hwnd_of(win) else {
        let _ = win.set_size(PhysicalSize::new(r.w, r.h));
        let _ = win.set_position(PhysicalPosition::new(r.x, r.y));
        return;
    };
    unsafe {
        let _ = SetWindowPos(hwnd, None, r.x, r.y, r.w as i32, r.h as i32, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn put_pos(win: &WebviewWindow, x: i32, y: i32) {
    match hwnd_of(win) {
        Some(hwnd) => unsafe {
            let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE);
        },
        None => {
            let _ = win.set_position(PhysicalPosition::new(x, y));
        }
    }
}

fn put_size(win: &WebviewWindow, w: u32, h: u32) {
    match hwnd_of(win) {
        Some(hwnd) => unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, w as i32, h as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE);
        },
        None => {
            let _ = win.set_size(PhysicalSize::new(w, h));
        }
    }
}

pub struct WindowsDock;

pub static WINDOWS: WindowsDock = WindowsDock;

const SUBCLASS_ID: usize = 0xED6E_0001;

struct BarState {
    res: Reservation,
    registered: bool,
    shown: bool,
    width_logical: u32,
    monitor: Option<Rect>,
    scale: f64,
    app: Option<AppHandle>,
}

impl Default for BarState {
    fn default() -> Self {
        Self {
            res: Reservation::default(),
            registered: false,
            shown: false,
            width_logical: 420,
            monitor: None,
            scale: 1.0,
            app: None,
        }
    }
}

static STATE: Mutex<BarState> = Mutex::new(BarState {
    res: Reservation::new(),
    registered: false,
    shown: false,
    width_logical: 420,
    monitor: None,
    scale: 1.0,
    app: None,
});
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static SUBCLASSED: AtomicBool = AtomicBool::new(false);

/// True when the Windows Explorer shell tray window exists (often absent on headless CI runners).
pub fn shell_tray_present() -> bool {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).is_ok_and(|h| !h.is_invalid()) }
}

fn hwnd_of(win: &WebviewWindow) -> Option<HWND> {
    win.hwnd().ok().map(|h| HWND(h.0))
}

fn abd_for(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: WM_APP_BAR,
        uEdge: ABE_RIGHT,
        rc: RECT::default(),
        lParam: LPARAM(0),
    }
}

fn ensure_registered(hwnd: HWND) -> bool {
    if !shell_tray_present() {
        return false;
    }
    if STATE.lock().unwrap().registered {
        return true;
    }
    // Never hold STATE across SHAppBarMessage: Explorer may synchronously dispatch a Win32 message
    // into subclass_proc on the UI thread, which would deadlock a non-reentrant Mutex.
    let mut abd = abd_for(hwnd);
    let ok = unsafe { SHAppBarMessage(ABM_NEW, &mut abd) } != 0;
    STATE.lock().unwrap().registered = ok;
    ok
}

fn remove_bar(hwnd: HWND) {
    let was_reg = {
        let mut st = STATE.lock().unwrap();
        st.res.forget();
        let r = st.registered;
        st.registered = false;
        r
    };
    if was_reg {
        let mut abd = abd_for(hwnd);
        unsafe {
            let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
        }
    }
}

fn apply_appbar_position(hwnd: HWND, monitor: Rect, phys_w: u32) -> Option<Rect> {
    if !ensure_registered(hwnd) {
        return None;
    }
    let mut abd = abd_for(hwnd);
    abd.rc = RECT {
        left: monitor.x,
        top: monitor.y,
        right: monitor.x + monitor.w as i32,
        bottom: monitor.y + monitor.h as i32,
    };
    unsafe {
        let _ = SHAppBarMessage(ABM_QUERYPOS, &mut abd);
    }
    let queried = Rect {
        x: abd.rc.left,
        y: abd.rc.top,
        w: (abd.rc.right - abd.rc.left).max(0) as u32,
        h: (abd.rc.bottom - abd.rc.top).max(0) as u32,
    };
    let final_rect = appbar_rect(monitor, queried, phys_w);

    let should = {
        let mut st = STATE.lock().unwrap();
        if !st.res.should_apply(final_rect) {
            false
        } else {
            st.res.begin_set(final_rect);
            true
        }
    };
    if should {
        abd.rc = RECT {
            left: final_rect.x,
            top: final_rect.y,
            right: final_rect.x + final_rect.w as i32,
            bottom: final_rect.y + final_rect.h as i32,
        };
        unsafe {
            let _ = SHAppBarMessage(ABM_SETPOS, &mut abd);
        }
        STATE.lock().unwrap().res.end_set();
    }
    Some(final_rect)
}

fn recompute_from_subclass(hwnd: HWND) {
    let (shown, width_logical, app_opt) = {
        let mut st = STATE.lock().unwrap();
        if !st.shown || !st.res.on_pos_changed() {
            return;
        }
        (st.shown, st.width_logical, st.app.clone())
    };
    if !shown {
        return;
    }
    let Some(app) = app_opt else { return };
    let Some((work, monitor, scale)) = monitor_work_area(&app) else { return };
    {
        let mut st = STATE.lock().unwrap();
        st.monitor = Some(monitor);
        st.scale = scale;
    }
    let w = physical_width(width_logical, scale, monitor.w);
    let rect = apply_appbar_position(hwnd, monitor, w).unwrap_or_else(|| work_area_dock_rect(work, monitor, w));
    if let Some(win) = app.get_webview_window(crate::shell::DOCK) {
        put(&win, rect);
    }
    *LIVE.lock().unwrap() = Some(rect);
    if let Some(p) = CURRENT.lock().unwrap().as_mut() {
        p.rect = rect;
        p.monitor = monitor;
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    umsg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    uidsubclass: usize,
    _dwrefdata: usize,
) -> LRESULT {
    let tc = TASKBAR_CREATED.load(Ordering::SeqCst);
    match decide(umsg, wparam.0, lparam.0, tc) {
        Action::Ignore => {}
        Action::FixExStyle => {
            if lparam.0 != 0 {
                let s = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
                s.styleNew = fix_exstyle(s.styleNew);
            }
        }
        Action::FixStyle => {
            if lparam.0 != 0 {
                let s = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
                s.styleNew = fix_style(s.styleNew);
            }
        }
        Action::NoFrame => return LRESULT(0),
        Action::Recompute => {
            recompute_from_subclass(hwnd);
        }
        Action::Register => {
            {
                let mut st = STATE.lock().unwrap();
                st.registered = false;
                st.res.forget();
            }
            recompute_from_subclass(hwnd);
        }
        Action::ActivateBar => {
            let mut abd = abd_for(hwnd);
            unsafe {
                let _ = SHAppBarMessage(ABM_ACTIVATE, &mut abd);
            }
        }
        Action::WindowPosChanged => {
            let mut abd = abd_for(hwnd);
            unsafe {
                let _ = SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut abd);
            }
        }
        Action::FullScreen(fs) => {
            let z = if fs { HWND_BOTTOM } else { HWND_TOPMOST };
            unsafe {
                let _ = SetWindowPos(hwnd, Some(z), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        Action::RemoveSync => {
            remove_bar(hwnd);
        }
        Action::RemoveAndUnsubclass => {
            remove_bar(hwnd);
            SUBCLASSED.store(false, Ordering::SeqCst);
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), uidsubclass);
            }
        }
    }
    unsafe { DefSubclassProc(hwnd, umsg, wparam, lparam) }
}

fn windows_build_number() -> u32 {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = RtlGetVersion(&mut info);
    }
    info.dwBuildNumber
}

impl DockPlatform for WindowsDock {
    fn prepare(&self, app: &AppHandle, win: &WebviewWindow) {
        STATE.lock().unwrap().app = Some(app.clone());
        let Some(hwnd) = hwnd_of(win) else { return };
        unsafe {
            let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, fix_exstyle(cur) as isize);
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, fix_style(style) as isize);
            let tc = RegisterWindowMessageW(w!("TaskbarCreated"));
            TASKBAR_CREATED.store(tc, Ordering::SeqCst);
            if !SUBCLASSED.swap(true, Ordering::SeqCst) {
                let _ = SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);
            }
        }
    }

    fn show(&self, app: &AppHandle, win: &WebviewWindow, width_logical: u32) -> Option<Rect> {
        let (work, monitor, scale) = self.work_area(app)?;
        let w = physical_width(width_logical, scale, monitor.w);
        let b = dock_bounds_for(logical_screen_width(monitor.w, scale));
        let screen_h = (monitor.h as f64 / scale.max(0.1)).round();
        let _ = win.set_min_size(Some(LogicalSize::new(min_width_for(width_logical, &b) as f64, 200.0)));
        let _ = win.set_max_size(Some(LogicalSize::new(b.max_width as f64, screen_h)));

        {
            let mut st = STATE.lock().unwrap();
            st.app = Some(app.clone());
            st.shown = true;
            st.width_logical = width_logical;
            st.monitor = Some(monitor);
            st.scale = scale;
        }

        let _ = win.show();
        let (rect, reserved) = if let Some(hwnd) = hwnd_of(win) {
            if let Some(r) = apply_appbar_position(hwnd, monitor, w) {
                (r, true)
            } else {
                (work_area_dock_rect(work, monitor, w), false)
            }
        } else {
            (work_area_dock_rect(work, monitor, w), false)
        };

        put(win, rect);
        *LIVE.lock().unwrap() = Some(rect);
        let screen = (monitor.x.max(0) as u32 + monitor.w, monitor.y.max(0) as u32 + monitor.h);
        *CURRENT.lock().unwrap() = Some(Placement { rect, monitor, screen, reserved });
        let _ = win.set_focus();
        Some(rect)
    }

    fn hide(&self, _app: &AppHandle, win: &WebviewWindow) {
        STATE.lock().unwrap().shown = false;
        if let Some(hwnd) = hwnd_of(win) {
            remove_bar(hwnd);
        }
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
        let bounds = dock_bounds_for(logical_screen_width(monitor.w, scale));
        let _ = win.set_min_size(Some(LogicalSize::new(min_width_for(width_logical, &bounds) as f64, 200.0)));
        let old = (*LIVE.lock().unwrap())?;
        let (steps, new) = plan_resize(old, phys_w);
        if new != old {
            for step in steps {
                match step {
                    Step::Move { x, y } => {
                        put_pos(win, x, y);
                    }
                    Step::Resize { w, h } => {
                        put_size(win, w, h);
                    }
                }
            }
            *LIVE.lock().unwrap() = Some(new);
        }
        if !final_commit {
            return Some(new);
        }
        STATE.lock().unwrap().width_logical = width_logical;
        let final_rect = if let Some(hwnd) = hwnd_of(win) {
            apply_appbar_position(hwnd, monitor, new.w).unwrap_or(new)
        } else {
            new
        };
        if final_rect != new {
            put(win, final_rect);
            *LIVE.lock().unwrap() = Some(final_rect);
        }
        if let Some(p) = CURRENT.lock().unwrap().as_mut() {
            p.rect = final_rect;
        }
        let _ = app.emit("dock-resized", ());
        Some(final_rect)
    }

    fn quit(&self, _app: &AppHandle, win: &WebviewWindow) {
        STATE.lock().unwrap().shown = false;
        if let Some(hwnd) = hwnd_of(win) {
            remove_bar(hwnd);
        }
    }

    fn work_area(&self, app: &AppHandle) -> Option<(Rect, Rect, f64)> {
        monitor_work_area(app)
    }

    fn glass(&self, win: &WebviewWindow) -> GlassMode {
        match glass_for_build(windows_build_number()) {
            WinGlass::Solid => return GlassMode::Solid,
            WinGlass::Blur => {
                return match hwnd_of(win) {
                    Some(hwnd) if enable_blur_behind(hwnd) => GlassMode::Native,
                    _ => GlassMode::Solid,
                };
            }
            WinGlass::Acrylic => {}
        }
        if let Some(hwnd) = hwnd_of(win) {
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            unsafe {
                let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            }
        }
        match window_vibrancy::apply_acrylic(win, None) {
            Ok(()) => GlassMode::Native,
            Err(_) => GlassMode::Solid,
        }
    }

    fn dialog_begin(&self, _win: &WebviewWindow) {}
    fn dialog_end(&self, _win: &WebviewWindow) {}
}
