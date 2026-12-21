//! X11: reserve the right edge with _NET_WM_STRUT(_PARTIAL) and read the work area.
use super::geometry::Rect;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, InputFocus, PropMode};
use x11rb::CURRENT_TIME;
use x11rb::wrapper::ConnectionExt as _;

fn atom(conn: &impl Connection, name: &str) -> Option<u32> {
    conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok().map(|r| r.atom)
}

/// XID of the window, or None when not running on X11 (e.g. Wayland).
pub fn xid(win: &impl raw_window_handle::HasWindowHandle) -> Option<u32> {
    match win.window_handle().ok()?.as_raw() {
        raw_window_handle::RawWindowHandle::Xlib(h) => Some(h.window as u32),
        raw_window_handle::RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

/// Root window size (always known when X11 is reachable).
pub fn screen_size() -> Option<(u32, u32)> {
    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let s = &conn.setup().roots[screen_num];
    Some((s.width_in_pixels as u32, s.height_in_pixels as u32))
}

/// Work area of the current desktop, or None when the WM does not publish one.
pub fn workarea() -> Option<Rect> {
    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen_num].root;
    let cur_atom = atom(&conn, "_NET_CURRENT_DESKTOP")?;
    let current = conn
        .get_property(false, root, cur_atom, AtomEnum::CARDINAL, 0, 1)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().and_then(|mut v| v.next()));
    let wa_atom = atom(&conn, "_NET_WORKAREA")?;
    // Read the current desktop's four values at their offset; fall back to desktop 0.
    let read = |desk: u32| -> Option<Vec<u32>> {
        let r = conn.get_property(false, root, wa_atom, AtomEnum::CARDINAL, desk * 4, 4).ok()?.reply().ok()?;
        let v: Vec<u32> = r.value32()?.collect();
        (v.len() == 4).then_some(v)
    };
    let v = current.and_then(read).or_else(|| read(0))?;
    super::geometry::workarea_for(&v, Some(0))
}

/// Set (or clear, with zeros) the strut on a window.
pub fn set_strut(xid: u32, partial: [u32; 12]) -> Option<()> {
    let (conn, _) = x11rb::connect(None).ok()?;
    let p = atom(&conn, "_NET_WM_STRUT_PARTIAL")?;
    let s = atom(&conn, "_NET_WM_STRUT")?;
    // check() waits for the server's reply, so the requests land before the connection drops.
    conn.change_property32(PropMode::REPLACE, xid, p, AtomEnum::CARDINAL, &partial).ok()?.check().ok()?;
    conn.change_property32(PropMode::REPLACE, xid, s, AtomEnum::CARDINAL, &partial[..4]).ok()?.check().ok()?;
    Some(())
}

/// Ask KWin to blur everything behind the window (an empty region means the whole window).
/// True only when KWin's blur is running: it then announces the property on the root window.
pub fn request_kde_blur(xid: u32) -> bool {
    let request = || -> Option<bool> {
        let (conn, screen_num) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots[screen_num].root;
        let a = atom(&conn, "_KDE_NET_WM_BLUR_BEHIND_REGION")?;
        conn.change_property32(PropMode::REPLACE, xid, a, AtomEnum::CARDINAL, &[]).ok()?.check().ok()?;
        let announced = conn.list_properties(root).ok()?.reply().ok()?.atoms;
        Some(announced.contains(&a))
    };
    request().unwrap_or(false)
}

/// Give a DOCK-type window keyboard focus: ask the WM (_NET_ACTIVE_WINDOW, source = pager)
/// and set X input focus directly, since many WMs do not focus dock windows on their own.
pub fn activate(xid: u32) -> Option<()> {
    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen_num].root;
    let active = atom(&conn, "_NET_ACTIVE_WINDOW")?;
    let ev = ClientMessageEvent::new(32, xid, active, [2u32, CURRENT_TIME, 0, 0, 0]);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev).ok()?.check().ok()?;
    conn.set_input_focus(InputFocus::PARENT, xid, CURRENT_TIME).ok()?.check().ok()?;
    Some(())
}
