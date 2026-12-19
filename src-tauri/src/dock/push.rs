//! Pure geometry and bookkeeping for making room for the dock on macOS by moving other windows
//! (the Accessibility side lives in `macos_ax.rs`). Built and tested on every OS.
//!
//! All values are global points, origin top-left of the primary screen.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A window is never made narrower than this; it is moved left instead.
pub const MIN_WIDTH: f64 = 320.0;

/// How far a frame may differ from what Edgemate set and still count as "not moved by the user".
const TOLERANCE: f64 = 2.0;

impl Frame {
    fn right(&self) -> f64 {
        self.x + self.w
    }
}

fn close(a: Frame, b: Frame, tol: f64) -> bool {
    (a.x - b.x).abs() <= tol && (a.y - b.y).abs() <= tol && (a.w - b.w).abs() <= tol && (a.h - b.h).abs() <= tol
}

/// The frame that keeps `win` out of the strip `[screen.right - dock_w, screen.right]` on `screen`
/// (the visible frame). None when it does not overlap the strip, is not on `screen`, or would change by less than 1 point.
pub fn squeeze(win: Frame, screen: Frame, dock_w: f64) -> Option<Frame> {
    // A window overlapping `screen` at all counts as on it (also one wider than the screen); one
    // wholly on another screen is left alone.
    let (l, r) = (win.x.max(screen.x), win.right().min(screen.right()));
    let (t, b) = (win.y.max(screen.y), (win.y + win.h).min(screen.y + screen.h));
    if l >= r || t >= b {
        return None;
    }
    let strip_left = screen.right() - dock_w;
    if win.right() <= strip_left {
        return None;
    }
    let out = if strip_left - win.x >= MIN_WIDTH {
        Frame { w: strip_left - win.x, ..win }
    } else {
        let w = win.w.min(strip_left - screen.x);
        Frame { x: screen.x.max(strip_left - w), w, ..win }
    };
    if (out.x - win.x).abs() < 1.0 && (out.w - win.w).abs() < 1.0 {
        return None;
    }
    Some(out)
}

/// `Some(before)` when `now` is within 2 points of `after` (the user has not touched the window).
pub fn restore_to(before: Frame, after: Frame, now: Frame) -> Option<Frame> {
    close(after, now, TOLERANCE).then_some(before)
}

/// For a dock resize: when `now` is still `after`, the new frame computed from `before` (so
/// resizes do not compound), or `before` itself when it no longer overlaps; else None.
pub fn refit(before: Frame, after: Frame, now: Frame, screen: Frame, dock_w: f64) -> Option<Frame> {
    if !close(after, now, TOLERANCE) {
        return None;
    }
    Some(squeeze(before, screen, dock_w).unwrap_or(before))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Frame = Frame { x: 0., y: 25., w: 1440., h: 875. };

    #[test]
    fn a_maximized_window_ends_at_the_strip() {
        assert_eq!(squeeze(Frame { x: 0., y: 25., w: 1440., h: 875. }, SCREEN, 420.), Some(Frame { x: 0., y: 25., w: 1020., h: 875. }));
    }
    #[test]
    fn a_window_left_of_the_strip_is_left_alone() {
        assert_eq!(squeeze(Frame { x: 0., y: 25., w: 1000., h: 500. }, SCREEN, 420.), None);
    }
    #[test]
    fn a_narrow_window_inside_the_strip_moves_left_not_below_min_width() {
        assert_eq!(squeeze(Frame { x: 1140., y: 100., w: 300., h: 400. }, SCREEN, 420.), Some(Frame { x: 720., y: 100., w: 300., h: 400. }));
    }
    #[test]
    fn a_window_that_would_be_too_narrow_moves_instead() {
        assert_eq!(squeeze(Frame { x: 900., y: 25., w: 500., h: 400. }, SCREEN, 420.), Some(Frame { x: 520., y: 25., w: 500., h: 400. }));
    }
    #[test]
    fn a_window_wider_than_the_room_left_is_clamped_to_the_screen() {
        assert_eq!(squeeze(Frame { x: 900., y: 25., w: 1300., h: 400. }, SCREEN, 420.), Some(Frame { x: 0., y: 25., w: 1020., h: 400. }));
    }
    #[test]
    fn a_window_on_another_screen_is_left_alone() {
        assert_eq!(squeeze(Frame { x: 1500., y: 25., w: 800., h: 600. }, SCREEN, 420.), None);
    }
    #[test]
    fn restore_only_what_the_user_did_not_move() {
        let (b, a) = (Frame { x: 0., y: 25., w: 1440., h: 875. }, Frame { x: 0., y: 25., w: 1020., h: 875. });
        assert_eq!(restore_to(b, a, Frame { x: 1., y: 25., w: 1019., h: 875. }), Some(b));
        assert_eq!(restore_to(b, a, Frame { x: 40., y: 25., w: 1020., h: 875. }), None);
    }
    #[test]
    fn a_dock_resize_refits_from_the_original_frame() {
        let (b, a) = (Frame { x: 0., y: 25., w: 1440., h: 875. }, Frame { x: 0., y: 25., w: 1020., h: 875. });
        assert_eq!(refit(b, a, a, SCREEN, 600.), Some(Frame { x: 0., y: 25., w: 840., h: 875. }));
        assert_eq!(refit(b, a, Frame { x: 30., y: 25., w: 900., h: 875. }, SCREEN, 600.), None);
    }
}
