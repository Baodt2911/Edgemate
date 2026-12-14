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

/// One change to the window. Position and size are set separately, so the order matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Move { x: i32, y: i32 },
    Resize { w: u32, h: u32 },
}

/// How to give the dock another width while its right edge stays where it is: widening moves
/// left first and then grows, narrowing shrinks first and then moves right, so no step ever
/// reaches past the right edge (off the screen).
pub fn resize_steps(old: Rect, new_w: u32) -> [Step; 2] {
    let right = old.x + old.w as i32;
    let mv = Step::Move { x: right - new_w as i32, y: old.y };
    let rs = Step::Resize { w: new_w, h: old.h };
    if new_w >= old.w { [mv, rs] } else { [rs, mv] }
}

/// Pick the current desktop's tuple from _NET_WORKAREA (4 values per desktop); desktop 0 if the
/// current one is unknown or out of range.
pub fn workarea_for(values: &[u32], current_desktop: Option<u32>) -> Option<Rect> {
    let n = values.len() / 4;
    if n == 0 {
        return None;
    }
    let i = current_desktop.map(|d| d as usize).filter(|&d| d < n).unwrap_or(0) * 4;
    Some(Rect { x: values[i] as i32, y: values[i + 1] as i32, w: values[i + 2], h: values[i + 3] })
}

/// _NET_WM_STRUT_PARTIAL for a right-edge dock on `monitor` (screen width `screen_w`).
/// None when the monitor is not at the screen's right edge: a right strut is measured from
/// the root window edge and would also reserve the monitors in between, so the dock floats instead.
/// Order: left, right, top, bottom, left_start_y, left_end_y, right_start_y, right_end_y,
/// top_start_x, top_end_x, bottom_start_x, bottom_end_x.
pub fn strut_partial(monitor: Rect, screen_w: u32, dock_w: u32) -> Option<[u32; 12]> {
    let right_edge = (monitor.x as i64 + monitor.w as i64).max(0) as u32;
    if right_edge < screen_w {
        return None;
    }
    let right = dock_w;
    let start_y = monitor.y.max(0) as u32;
    let end_y = start_y + monitor.h.saturating_sub(1);
    Some([0, right, 0, 0, 0, 0, start_y, end_y, 0, 0, 0, 0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strut_single_monitor() {
        let m = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        assert_eq!(strut_partial(m, 1920, 420), Some([0, 420, 0, 0, 0, 0, 0, 1079, 0, 0, 0, 0]));
    }

    #[test]
    fn no_strut_when_primary_is_left_of_another_monitor() {
        let m = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        assert_eq!(strut_partial(m, 3840, 420), None);
    }

    #[test]
    fn workarea_uses_the_current_desktop() {
        let v = [0, 0, 1920, 1040, 0, 30, 1920, 1010];
        assert_eq!(workarea_for(&v, Some(1)), Some(Rect { x: 0, y: 30, w: 1920, h: 1010 }));
        assert_eq!(workarea_for(&v, None), Some(Rect { x: 0, y: 0, w: 1920, h: 1040 }));
        assert_eq!(workarea_for(&v, Some(5)), Some(Rect { x: 0, y: 0, w: 1920, h: 1040 }));
        assert_eq!(workarea_for(&[], Some(0)), None);
    }

    #[test]
    fn rect_respects_bottom_panel() {
        let wa = Rect { x: 0, y: 0, w: 1920, h: 1044 };
        let m = Rect { x: 0, y: 0, w: 1920, h: 1080 };
        assert_eq!(dock_rect(wa, m, 420), Rect { x: 1500, y: 0, w: 420, h: 1044 });
    }

    /// Apply the steps one by one; no state may reach past the final right edge (off the screen).
    fn run(old: Rect, steps: [Step; 2]) -> Vec<Rect> {
        let mut r = old;
        let mut seen = vec![];
        for s in steps {
            match s {
                Step::Move { x, y } => { r.x = x; r.y = y; }
                Step::Resize { w, h } => { r.w = w; r.h = h; }
            }
            seen.push(r);
        }
        seen
    }

    #[test]
    fn resize_order_never_moves_right_edge() {
        let old = Rect { x: 1500, y: 0, w: 420, h: 1044 };
        let right = 1920;
        // Widening: move left first, then grow; narrowing: shrink first, then move right.
        let wide = resize_steps(old, 500);
        assert_eq!(wide, [Step::Move { x: 1420, y: 0 }, Step::Resize { w: 500, h: 1044 }]);
        let narrow = resize_steps(old, 400);
        assert_eq!(narrow, [Step::Resize { w: 400, h: 1044 }, Step::Move { x: 1520, y: 0 }]);
        for (steps, w) in [(wide, 500), (narrow, 400)] {
            let seen = run(old, steps);
            assert!(seen.iter().all(|r| r.x + r.w as i32 <= right), "an intermediate state reached past the edge: {seen:?}");
            let last = seen[1];
            assert_eq!((last.x + last.w as i32, last.w), (right, w));
        }
        // Same width: nothing changes whatever the order.
        let same = run(old, resize_steps(old, 420));
        assert_eq!(same[1], old);
    }
}
