//! Pure Windows AppBar, ex-style, message-dispatch, and Acrylic build decisions (tested on Linux).
use super::geometry::Rect;

/// Private AppBar callback message (`WM_APP + 1`).
pub const WM_APP_BAR: u32 = 0x8001;

const ABN_POSCHANGED: usize = 1;
const ABN_FULLSCREENAPP: usize = 2;

const WM_DESTROY: u32 = 0x0002;
const WM_ACTIVATE: u32 = 0x0006;
const WM_ENDSESSION: u32 = 0x0016;
const WM_WINDOWPOSCHANGED: u32 = 0x0047;
const WM_STYLECHANGING: u32 = 0x007C;
const WM_NCCALCSIZE: u32 = 0x0083;
const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_DPICHANGED: u32 = 0x02E0;

const GWL_EXSTYLE_WPARAM: usize = (-20isize) as usize;
const GWL_STYLE_WPARAM: usize = (-16isize) as usize;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_APPWINDOW: u32 = 0x0004_0000;
const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
const WS_MINIMIZEBOX: u32 = 0x0002_0000;
const WS_SYSMENU: u32 = 0x0008_0000;

/// Compute the final right-edge AppBar rectangle from the primary monitor rect, the rect
/// returned by `ABM_QUERYPOS`, and the desired physical dock width.
pub fn appbar_rect(monitor: Rect, queried: Rect, width: u32) -> Rect {
    let mon_right = monitor.x + monitor.w as i32;
    let q_right = queried.x + queried.w as i32;
    let right = q_right.min(mon_right);
    Rect {
        x: right - width as i32,
        y: queried.y,
        w: width,
        h: queried.h,
    }
}

/// Tracks the currently registered AppBar rect and prevents `ABM_SETPOS` → `ABN_POSCHANGED`
/// feedback loops.
#[derive(Default, Debug)]
pub struct Reservation {
    registered: Option<Rect>,
    busy: bool,
}

impl Reservation {
    pub const fn new() -> Self {
        Self { registered: None, busy: false }
    }

    pub fn should_apply(&self, new: Rect) -> bool {
        self.registered != Some(new)
    }

    pub fn begin_set(&mut self, new: Rect) {
        self.registered = Some(new);
        self.busy = true;
    }

    pub fn end_set(&mut self) {
        self.busy = false;
    }

    /// Returns `true` when `ABN_POSCHANGED` should trigger a recompute (false during our own `ABM_SETPOS`).
    pub fn on_pos_changed(&mut self) -> bool {
        !self.busy
    }

    pub fn forget(&mut self) {
        self.registered = None;
        self.busy = false;
    }
}

/// Ensure `WS_EX_TOOLWINDOW` is set and `WS_EX_APPWINDOW` is cleared while keeping all other bits.
pub fn fix_exstyle(style: u32) -> u32 {
    (style | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW
}

/// The dock has no caption, so it must not own the system caption buttons either. Tao keeps
/// `WS_CAPTION` on an undecorated window (for its shadow) and `WS_SYSMENU` with it, and DWM then
/// draws the red close button in the top-right corner while the window is active (seen on
/// Windows 10). Other style bits (the resize frame) are kept.
pub fn fix_style(style: u32) -> u32 {
    style & !(WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX)
}

/// What the Windows subclass procedure should do for a received window message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Ignore,
    Recompute,
    Register,
    ActivateBar,
    WindowPosChanged,
    FullScreen(bool),
    FixExStyle,
    FixStyle,
    /// The client area is the whole window rect: no frame, caption or invisible resize border.
    NoFrame,
    RemoveSync,
    RemoveAndUnsubclass,
}

pub fn decide(msg: u32, wparam: usize, lparam: isize, taskbar_created: u32) -> Action {
    if taskbar_created != 0 && msg == taskbar_created {
        return Action::Register;
    }
    match msg {
        WM_APP_BAR => match wparam {
            ABN_POSCHANGED => Action::Recompute,
            ABN_FULLSCREENAPP => Action::FullScreen(lparam != 0),
            _ => Action::Ignore,
        },
        WM_ACTIVATE => Action::ActivateBar,
        WM_WINDOWPOSCHANGED => Action::WindowPosChanged,
        WM_DISPLAYCHANGE | WM_DPICHANGED => Action::Recompute,
        WM_STYLECHANGING if wparam == GWL_EXSTYLE_WPARAM => Action::FixExStyle,
        WM_STYLECHANGING if wparam == GWL_STYLE_WPARAM => Action::FixStyle,
        WM_NCCALCSIZE if wparam != 0 => Action::NoFrame,
        WM_ENDSESSION if wparam != 0 => Action::RemoveSync,
        WM_DESTROY => Action::RemoveAndUnsubclass,
        _ => Action::Ignore,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinGlass {
    Acrylic,
    /// Legacy `SetWindowCompositionAttribute` blur: Windows 10 1809 (build 17763) up to Windows 11 21H2.
    Blur,
    Solid,
}

/// Official DWM Acrylic (`DWMSBT_TRANSIENTWINDOW`) is available on Windows 11 22H2 (build 22621)+.
pub fn glass_for_build(build: u32) -> WinGlass {
    if build >= 22621 {
        WinGlass::Acrylic
    } else if build >= 17763 {
        WinGlass::Blur
    } else {
        WinGlass::Solid
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::geometry::Rect;

    #[test]
    fn rect_uses_the_queried_right_when_explorer_moves_it() {
        let mon = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let queried = Rect { x: 0, y: 0, w: 1872, h: 1080 };
        let r = appbar_rect(mon, queried, 420);
        assert_eq!(r, Rect { x: 1452, y: 0, w: 420, h: 1080 });
    }

    #[test]
    fn rect_never_passes_the_primary_right_edge() {
        let mon = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let queried = Rect { x: 0, y: 0, w: 2500, h: 1080 };
        let r = appbar_rect(mon, queried, 420);
        assert_eq!(r.x + r.w as i32, 1920);
    }

    #[test]
    fn primary_left_of_a_second_monitor_keeps_its_own_edge() {
        let mon = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let queried = Rect { x: 0, y: 0, w: 3840, h: 1080 };
        let r = appbar_rect(mon, queried, 420);
        assert_eq!(r.x + r.w as i32, 1920);
        assert_eq!(r.x, 1500);
    }

    #[test]
    fn rect_follows_a_taskbar_at_the_top() {
        let mon = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        let queried = Rect { x: 0, y: 40, w: 1920, h: 1040 };
        let r = appbar_rect(mon, queried, 420);
        assert_eq!(r, Rect { x: 1500, y: 40, w: 420, h: 1040 });
    }

    #[test]
    fn same_rect_is_not_applied_twice() {
        let r = Rect { x: 1500, y: 0, w: 420, h: 1080 };
        let mut res = Reservation::default();
        assert!(res.should_apply(r));
        res.begin_set(r);
        res.end_set();
        assert!(!res.should_apply(r));
    }

    #[test]
    fn a_different_rect_is_applied() {
        let r1 = Rect { x: 1500, y: 0, w: 420, h: 1080 };
        let r2 = Rect { x: 1420, y: 0, w: 500, h: 1080 };
        let mut res = Reservation::default();
        res.begin_set(r1);
        res.end_set();
        assert!(res.should_apply(r2));
    }

    #[test]
    fn poschanged_during_own_setpos_is_ignored() {
        let r = Rect { x: 1500, y: 0, w: 420, h: 1080 };
        let mut res = Reservation::default();
        res.begin_set(r);
        assert!(!res.on_pos_changed());
        res.end_set();
    }

    #[test]
    fn poschanged_after_setpos_recomputes() {
        let r = Rect { x: 1500, y: 0, w: 420, h: 1080 };
        let mut res = Reservation::default();
        res.begin_set(r);
        res.end_set();
        assert!(res.on_pos_changed());
    }

    #[test]
    fn forget_allows_registering_again() {
        let r = Rect { x: 1500, y: 0, w: 420, h: 1080 };
        let mut res = Reservation::default();
        res.begin_set(r);
        res.end_set();
        assert!(!res.should_apply(r));
        res.forget();
        assert!(res.should_apply(r));
    }

    #[test]
    fn exstyle_gets_toolwindow_and_loses_appwindow() {
        assert_eq!(fix_exstyle(0x40000 | 0x8), 0x80 | 0x8);
    }

    #[test]
    fn exstyle_is_idempotent() {
        let s = fix_exstyle(0x40000 | 0x8);
        assert_eq!(fix_exstyle(s), s);
    }

    #[test]
    fn fix_style_drops_caption_buttons_and_keeps_the_rest() {
        let thickframe = 0x0004_0000;
        let s = fix_style(thickframe | 0x0008_0000 | 0x0002_0000 | 0x0001_0000 | 0x1000_0000);
        assert_eq!(s, thickframe | 0x1000_0000);
        assert_eq!(fix_style(s), s);
    }

    #[test]
    fn decide_covers_every_row_of_the_message_table() {
        let tc = 0xC123;
        assert_eq!(decide(WM_APP_BAR, 1, 0, tc), Action::Recompute);
        assert_eq!(decide(WM_APP_BAR, 2, 1, tc), Action::FullScreen(true));
        assert_eq!(decide(WM_APP_BAR, 2, 0, tc), Action::FullScreen(false));
        assert_eq!(decide(0x0006, 0, 0, tc), Action::ActivateBar);
        assert_eq!(decide(0x0047, 0, 0, tc), Action::WindowPosChanged);
        assert_eq!(decide(tc, 0, 0, tc), Action::Register);
        assert_eq!(decide(0x007E, 0, 0, tc), Action::Recompute);
        assert_eq!(decide(0x02E0, 0, 0, tc), Action::Recompute);
        assert_eq!(decide(0x007C, (-20isize) as usize, 0, tc), Action::FixExStyle);
        assert_eq!(decide(0x007C, (-16isize) as usize, 0, tc), Action::FixStyle);
        assert_eq!(decide(0x007C, (-21isize) as usize, 0, tc), Action::Ignore);
        assert_eq!(decide(0x0083, 1, 0, tc), Action::NoFrame);
        assert_eq!(decide(0x0083, 0, 0, tc), Action::Ignore);
        assert_eq!(decide(0x0016, 1, 0, tc), Action::RemoveSync);
        assert_eq!(decide(0x0016, 0, 0, tc), Action::Ignore);
        assert_eq!(decide(0x0002, 0, 0, tc), Action::RemoveAndUnsubclass);
        assert_eq!(decide(0x000F, 0, 0, tc), Action::Ignore);
        // Zero taskbar_created (failed RegisterWindowMessageW) must not match WM_NULL.
        assert_eq!(decide(0, 0, 0, 0), Action::Ignore);
    }

    #[test]
    fn glass_for_build_needs_22621() {
        assert_eq!(glass_for_build(17762), WinGlass::Solid);
        assert_eq!(glass_for_build(17763), WinGlass::Blur);
        assert_eq!(glass_for_build(19045), WinGlass::Blur);
        assert_eq!(glass_for_build(22000), WinGlass::Blur);
        assert_eq!(glass_for_build(22620), WinGlass::Blur);
        assert_eq!(glass_for_build(22621), WinGlass::Acrylic);
        assert_eq!(glass_for_build(26100), WinGlass::Acrylic);
    }
}
