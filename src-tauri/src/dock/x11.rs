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

/// Screen size and current work area (first desktop) from the root window.
pub fn screen_and_workarea() -> Option<((u32, u32), Rect)> {
    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let screen = &conn.setup().roots[screen_num];
    let size = (screen.width_in_pixels as u32, screen.height_in_pixels as u32);
    let wa_atom = atom(&conn, "_NET_WORKAREA")?;
    let reply = conn
        .get_property(false, screen.root, wa_atom, AtomEnum::CARDINAL, 0, 4)
        .ok()?
        .reply()
        .ok()?;
    let v: Vec<u32> = reply.value32()?.collect();
    let wa = if v.len() >= 4 {
        Rect { x: v[0] as i32, y: v[1] as i32, w: v[2], h: v[3] }
    } else {
        Rect { x: 0, y: 0, w: size.0, h: size.1 }
    };
    Some((size, wa))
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
