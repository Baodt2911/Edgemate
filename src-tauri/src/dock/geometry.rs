//! Pure geometry for the right-edge dock.
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// Dock rectangle: flush with the monitor's right edge, vertically inside the work area.
pub fn dock_rect(workarea: Rect, monitor: Rect, dock_w: u32) -> Rect {
    let top = workarea.y.max(monitor.y);
    let bottom = (workarea.y + workarea.h as i32).min(monitor.y + monitor.h as i32);
    Rect {
        x: monitor.x + monitor.w as i32 - dock_w as i32,
        y: top,
        w: dock_w,
        h: (bottom - top).max(0) as u32,
    }
}

/// _NET_WM_STRUT_PARTIAL for a right-edge dock on `monitor` (screen width `screen_w`).
/// Order: left, right, top, bottom, left_start_y, left_end_y, right_start_y, right_end_y,
/// top_start_x, top_end_x, bottom_start_x, bottom_end_x.
pub fn strut_partial(monitor: Rect, screen_w: u32, dock_w: u32) -> [u32; 12] {
    let right_edge = (monitor.x as i64 + monitor.w as i64).max(0) as u32;
    let right = screen_w.saturating_sub(right_edge) + dock_w;
    let start_y = monitor.y.max(0) as u32;
    let end_y = start_y + monitor.h.saturating_sub(1);
    [0, right, 0, 0, 0, 0, start_y, end_y, 0, 0, 0, 0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strut_single_monitor() {
        let m = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        assert_eq!(strut_partial(m, 1920, 420), [0, 420, 0, 0, 0, 0, 0, 1079, 0, 0, 0, 0]);
    }

    #[test]
    fn strut_primary_left_of_secondary() {
        let m = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        assert_eq!(strut_partial(m, 3840, 420)[1], 2340);
    }

    #[test]
    fn rect_respects_bottom_panel() {
        let wa = Rect { x: 0, y: 0, w: 1920, h: 1044 };
        let m = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        assert_eq!(dock_rect(wa, m, 420), Rect { x: 1500, y: 0, w: 420, h: 1044 });
    }
}
