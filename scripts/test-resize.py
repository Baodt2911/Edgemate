"""Drag a private debug dock on Xvfb. Requires the Vite dev server."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from Xlib import X, display
from Xlib.ext import xtest


def wait_for(read):
    for _ in range(550):
        result = read()
        if result:
            return result
        time.sleep(.02)
    raise AssertionError("Timed out waiting for dock")


def check(home):
    d = display.Display()
    root = d.screen().root
    config = Path(home, ".config/io.github.baodt2911.edgemate/config.json")
    window = wait_for(lambda: next((w for w in root.query_tree().children
                                    if w.get_wm_name() == "Edgemate" and w.get_geometry().width == 420), None))
    time.sleep(1.5)

    def move(x):
        xtest.fake_input(d, X.MotionNotify, x=x, y=500)
        d.sync()

    def strut():
        return window.get_full_property(d.intern_atom("_NET_WM_STRUT_PARTIAL"), X.AnyPropertyType).value[1]

    def drag(offset, delta, burst=False):
        before = window.get_geometry()
        start = before.x + offset
        move(start)
        xtest.fake_input(d, X.ButtonPress, 1)
        d.sync()
        time.sleep(.05)
        if burst:
            for dx in [65, 460, 185, 390, 226, 525]:
                move(start - dx)
                time.sleep(.008)
        else:
            move(start - delta)
        time.sleep(.15)
        assert strut() == before.width
        live = window.get_geometry()
        if burst:
            move(start - delta)
        xtest.fake_input(d, X.ButtonRelease, 1)
        d.sync()
        time.sleep(.35)
        final = window.get_geometry()
        saved = json.loads(config.read_text())["dock_width"] if config.exists() else None
        expected = min(960, max(320, before.width + delta))
        print(f"drag {offset=} {delta=} {expected=} preview={live.width} final={final.width} {saved=}", flush=True)
        return (live.width == (before.width + 525 if burst else expected)
                and final.width == expected == saved == strut() and final.x + final.width == 1920)

    results = [drag(3, 350), drag(4, -180), drag(2, 900), drag(5, -740)]
    results.append(drag(9, 233, burst=True))
    assert all(results)
    move(window.get_geometry().x + 3)
    for _ in range(2):
        xtest.fake_input(d, X.ButtonPress, 1)
        xtest.fake_input(d, X.ButtonRelease, 1)
        d.sync()
        time.sleep(.05)
    wait_for(lambda: window.get_geometry().width == 420 and strut() == 420)
    assert json.loads(config.read_text())["dock_width"] == 420
    print("PASS: native resize, release, reserved area and double click")


if __name__ == "__main__":
    assert os.environ.get("EDGE_TEST_DISPLAY") == "Xvfb"
    with tempfile.TemporaryDirectory() as home:
        # Shadow installed agents even on machines with system-wide CLIs.
        for name in ("agy", "codex", "claude"):
            Path(home, name).symlink_to("/usr/bin/false")
        env = dict(os.environ, XDG_RUNTIME_DIR=home, GIO_USE_VFS="local", GTK_USE_PORTAL="0",
                   HOME=home, PATH=home + ":/usr/bin:/bin", XDG_CONFIG_HOME=home + "/.config",
                   XDG_CACHE_HOME=home + "/.cache", XDG_DATA_HOME=home + "/.local/share")
        with subprocess.Popen(["src-tauri/target/debug/edgemate", "--toggle"], env=env) as app:
            try:
                check(home)
            finally:
                app.terminate()
