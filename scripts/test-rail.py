"""Collapse and expand a private dock on Xvfb. Needs a binary built with tauri/custom-protocol (its page is embedded, no dev server)."""
import json
import os
from pathlib import Path
import subprocess
import threading
import tempfile
import time
from Xlib import X, display
from Xlib.ext import xtest

RAIL = 52
SAVED = int(os.environ.get("EDGE_SAVED_WIDTH", 420))


def wait_for(read, what):
    for _ in range(550):
        result = read()
        if result:
            return result
        time.sleep(.02)
    raise AssertionError("Timed out waiting for " + what)


def check(home, wm_proc=None, env=None):
    d = display.Display()
    root = d.screen().root
    config = Path(home, ".config/io.github.baodt2911.edgemate/config.json")
    window = wait_for(lambda: next((w for w in root.query_tree().children
                                    if w.get_wm_name() == "Edgemate" and w.get_geometry().width == SAVED), None), "dock")
    time.sleep(int(os.environ.get("EDGE_LOAD_WAIT", 4)))  # the page must be loaded before the first click

    def strut():
        return window.get_full_property(d.intern_atom("_NET_WM_STRUT_PARTIAL"), X.AnyPropertyType).value[1]

    def click(dx, dy):
        g = window.get_geometry()
        xtest.fake_input(d, X.MotionNotify, x=g.x + dx, y=g.y + dy)
        xtest.fake_input(d, X.ButtonPress, 1)
        xtest.fake_input(d, X.ButtonRelease, 1)
        d.sync()

    for cycle in range(3):
        click(29, 27)  # the collapse button, first in the header
        wait_for(lambda: window.get_geometry().width == RAIL, f"rail width, cycle {cycle}")
        wait_for(lambda: strut() == RAIL, f"rail strip, cycle {cycle}")
        g = window.get_geometry()
        assert g.x + g.width == 1920, g
        # The left edge is the resize handle of an open dock; on the rail it must do nothing.
        for _ in range(2):
            click(3, 300)
            time.sleep(.05)
        time.sleep(.6)
        assert window.get_geometry().width == RAIL and strut() == RAIL, f"the edge handle resized the rail: {window.get_geometry().width} strut {strut()} cycle {cycle}"
        click(26, 28)  # the expand button, first in the rail
        wait_for(lambda: window.get_geometry().width == SAVED, f"expanded width, cycle {cycle}")
        wait_for(lambda: strut() == SAVED, f"expanded strip, cycle {cycle}")
        g = window.get_geometry()
        assert g.x + g.width == 1920, f"expanded dock is not on the right edge: x={g.x} w={g.width}"
        time.sleep(.6)  # the content is still sliding in; a click during the move is ignored on purpose
        print(f"cycle {cycle}: rail {RAIL}px and back to {SAVED}px, strip followed", flush=True)
    # Showing the dock again (hotkey, tray, --toggle) while it is collapsed opens it fully.
    click(29, 27)
    wait_for(lambda: window.get_geometry().width == RAIL, "rail before hide")
    subprocess.run(["src-tauri/target/debug/edgemate", "--toggle"], env=env, timeout=20)  # hide
    time.sleep(1.2)
    # Watch the window while it comes back: it must never be on screen at the rail's width.
    seen = []
    stop = threading.Event()

    def watch():
        probe = display.Display()  # its own connection: Xlib is not thread safe
        win = probe.create_resource_object("window", window.id)
        while not stop.is_set():
            try:
                if win.get_attributes().map_state == X.IsViewable:
                    seen.append(win.get_geometry().width)
            except Exception:
                pass
    watcher = threading.Thread(target=watch)
    watcher.start()
    subprocess.run(["src-tauri/target/debug/edgemate", "--toggle"], env=env, timeout=20)  # show
    time.sleep(1.2)
    stop.set()
    watcher.join()
    assert seen, "the watcher never saw the window on screen"
    assert set(seen) == {SAVED}, f"the dock was on screen at widths {sorted(set(seen))} while showing"
    wait_for(lambda: window.get_geometry().width == SAVED and strut() == SAVED, "full width after show")
    g = window.get_geometry()
    assert g.x + g.width == 1920, f"shown dock is not on the right edge: x={g.x} w={g.width}"
    print("show after collapse: full width", flush=True)
    # The seeded file must still be there and still say the same: nothing in the cycles saved a width.
    assert config.exists(), "the seeded config disappeared"
    assert json.loads(config.read_text())["dock_width"] == SAVED, json.loads(config.read_text())
    # Dragging the left edge of the EXPANDED dock down to the rail's width must stop at the 320 px
    # minimum, also in the saved width (52 would squeeze the dock for good).
    g = window.get_geometry()
    xtest.fake_input(d, X.MotionNotify, x=g.x + 3, y=500)
    xtest.fake_input(d, X.ButtonPress, 1)
    d.sync()
    time.sleep(.05)
    for step in range(1, 11):
        xtest.fake_input(d, X.MotionNotify, x=g.x + 3 + (SAVED - RAIL) * step // 10, y=500)
        d.sync()
        time.sleep(.02)
    xtest.fake_input(d, X.ButtonRelease, 1)
    d.sync()
    time.sleep(.6)
    final = window.get_geometry()
    assert final.width == 320 and strut() == 320, f"dragging to the rail width gave {final.width}"
    assert json.loads(config.read_text())["dock_width"] == 320, json.loads(config.read_text())
    if wm_proc is not None:
        assert wm_proc.poll() is None, "the window manager died: the run proved nothing"
    print("PASS: native collapse to the rail and back, reserved area followed, a drag cannot squeeze the expanded dock")


if __name__ == "__main__":
    assert os.environ.get("EDGE_TEST_DISPLAY") == "Xvfb"
    with tempfile.TemporaryDirectory() as home:
        for name in ("agy", "codex", "claude"):
            Path(home, name).symlink_to("/usr/bin/false")
        env = dict(os.environ, XDG_RUNTIME_DIR=home, GIO_USE_VFS="local", GTK_USE_PORTAL="0",
                   HOME=home, PATH=home + ":/usr/bin:/bin", XDG_CONFIG_HOME=home + "/.config",
                   XDG_CACHE_HOME=home + "/.cache", XDG_DATA_HOME=home + "/.local/share")
        Path(home, ".config/io.github.baodt2911.edgemate").mkdir(parents=True)
        Path(home, ".config/io.github.baodt2911.edgemate/config.json").write_text(json.dumps({"dock_width": SAVED}))
        wm = os.environ.get("EDGE_WM")  # a real window manager, as on a desktop: it enforces struts and size hints
        wm_proc = subprocess.Popen(wm.split(), env=env) if wm else None
        if wm_proc:
            time.sleep(2)
        with subprocess.Popen(["src-tauri/target/debug/edgemate", "--toggle"], env=env) as app:
            try:
                check(home, wm_proc, env)
            finally:
                app.terminate()
                if wm_proc:
                    wm_proc.terminate()
