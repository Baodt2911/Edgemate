"""Run the built dock in a fresh WebKitGTK view on the runner's virtual display."""
import base64
import os
import json
import statistics
import threading
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from Xlib import X, XK, display
from Xlib.ext import xtest
import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
gi.require_version("GdkX11", "3.0")
gi.require_version("Atspi", "2.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk, WebKit2, Atspi, GdkX11


class Assets(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def rss_kib(pid):
    proc = Path("/proc") / str(pid)
    try:
        status = (proc / "status").read_text().splitlines()
        rss = next((int(l.split()[1]) for l in status if l.startswith("VmRSS:")), 0)
        children = set()
        for file in (proc / "task").glob("*/children"):
            children.update(file.read_text().split())
    except (FileNotFoundError, ProcessLookupError):
        return 0
    return rss + sum(rss_kib(child) for child in children)


def main():
    if os.environ.get("EDGE_TEST_DISPLAY") != "Xvfb":
        raise RuntimeError("Run through npm run test:webkit")
    root = Path(__file__).resolve().parents[1]
    script = (root / "scripts/webkit-smoke.js").read_text(encoding="utf-8")
    if os.getenv("EDGE_FOCUS_AUDIT"):
        case = os.environ.get("EDGE_CASE", "")
        if case not in ("", "history", "menu", "quota", "dismiss", "new", "tab", "outside", "row", "saved", "saved-outside", "switch-chat", "preview", "actions", "stream", "list", "overlays", "rail", "rename", "details", "queue", "slash", "approval", "welcome", "install", "startfallback", "update"):
            raise ValueError(case)
        if case == "preview":
            # Only populate the private Xvfb clipboard, never the desktop's.
            number = os.environ["DISPLAY"].split(":")[-1].split(".")[0]
            pid = int(Path(f"/tmp/.X{number}-lock").read_text())
            if Path(f"/proc/{pid}/comm").read_text().strip() != "Xvfb":
                raise RuntimeError("Preview test requires Xvfb")
            icon = root / "src-tauri/icons/128x128.png"
            clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
            clipboard.set_image(GdkPixbuf.Pixbuf.new_from_file(str(icon)))
            png = base64.b64encode(icon.read_bytes()).decode("ascii")
            script = f"window.previewImage = 'data:image/png;base64,{png}';\n" + script
        script = f"window.focusCase = '{case}';\n" + (root / "scripts/webkit-focus.js").read_text(encoding="utf-8") + "\n" + script
    if os.getenv("EDGE_LANG"):
        if os.environ["EDGE_LANG"] not in ("vi", "en"):
            raise ValueError(os.environ["EDGE_LANG"])
        script = f"window.testLang = '{os.environ['EDGE_LANG']}';\n" + script
    if os.getenv("EDGE_LONG") or os.getenv("EDGE_RESTORE") or os.getenv("EDGE_CASE") == "actions":
        png = base64.b64encode((root / "src-tauri/icons/128x128.png").read_bytes()).decode("ascii")
        script = f"window.previewImage = 'data:image/png;base64,{png}';\n" + ((root / "scripts/webkit-long.js").read_text() if os.getenv("EDGE_LONG") else "") + "\n" + script
    if os.getenv("EDGE_STRESS"):
        source = (root / "scripts/webkit-stress.js").read_text(encoding="utf-8")
        for prefix in ("export function ", "export async function "):
            source = source.replace(prefix, prefix.removeprefix("export "))
        png = base64.b64encode((root / "src-tauri/icons/128x128.png").read_bytes()).decode("ascii")
        script = f"window.previewImage = 'data:image/png;base64,{png}';\n" + source + "\n" + script
    restore = bool(os.getenv("EDGE_RESTORE"))
    # Fixture state that outlives the renderer, standing in for the Rust process. Never logged.
    bridge = {"snapshot": None, "send": 0, "cancel": 0, "ready": 0}
    expecting, terminated = False, 0
    if restore:
        script += "\n" + (root / "scripts/webkit-recovery.js").read_text(encoding="utf-8")
    os.chdir(root / "build")
    manager = WebKit2.UserContentManager()

    def inject():
        state = f"window.restoreState = {json.dumps(bridge)};\n" if restore else ""
        manager.remove_all_scripts()
        manager.add_script(WebKit2.UserScript.new(
            state + script, WebKit2.UserContentInjectedFrames.TOP_FRAME,
            WebKit2.UserScriptInjectionTime.START, None, None,
        ))

    inject()
    view = WebKit2.WebView.new_with_user_content_manager(manager)
    window = Gtk.Window()
    window.set_default_size(int(os.environ.get("EDGE_WIDTH", 420)), 900)
    window.add(view)
    window.show_all()
    window.present()
    view.grab_focus()
    x = display.Display()
    x.create_resource_object("window", window.get_window().get_xid()).set_input_focus(X.RevertToParent, X.CurrentTime)
    # The crash depends on WebKit sending selection changes to AT-SPI.
    Atspi.init()
    listener = Atspi.EventListener.new(lambda *args: None)
    listener.register("object:text-caret-moved")
    listener.register("object:text-selection-changed")
    listener.register("object:state-changed:focused")
    x.sync()
    passed = False
    view.get_accessible()

    def finish(message):
        nonlocal passed
        print(message, flush=True)
        passed = message.startswith("RESTORE PASS" if restore else "WEBKIT PASS")
        Gtk.main_quit()

    samples = {}
    metrics = []

    def on_title(webview, _):
        title = webview.get_title() or ""
        if title.startswith("BASE "):
            samples["before"] = rss_kib(os.getpid())
        if title.startswith("LONG "):
            data = json.loads(title[5:])
            data.update(beforeKiB=samples["before"], rssKiB=rss_kib(os.getpid()))
            metrics.append(data)
            print("LONG", json.dumps(data), flush=True)
            if len(metrics) == 3:
                print("MEDIAN", {key: statistics.median(m[key] for m in metrics) for key in data})
        if title.startswith("MEM "):
            print(title, "rssKiB", rss_kib(os.getpid()), flush=True)
        if title.startswith("STRESS "):
            print(title, f"seconds={time.monotonic() - started:.0f}", flush=True)
        if title.startswith("GLASS "):
            _, stage, name, *bounds = title.split()
            pixels = Gdk.pixbuf_get_from_window(window.get_window(), *map(int, bounds)).get_pixels()
            if stage == "visible":
                samples[name] = pixels
            elif samples.pop(name) != pixels:
                finish("WEBKIT FAIL transcript visible through " + name + " composer")
        if title.startswith("RESIZE ") and title[7:].isdigit():
            # The dock keeps its right edge (as Rust does), so what is under a still pointer changes.
            width = int(title[7:])
            window.move(window.get_position()[0] + window.get_size()[0] - width, window.get_position()[1])
            window.resize(width, 900)
        if title.startswith("SNAP toolbar-") and title[13:].isdigit() and os.environ.get("EDGE_CAPTURE"):
            path = Path(os.environ["EDGE_CAPTURE"]) / (title.split()[1] + ".png")
            w, h = window.get_size()
            Gdk.pixbuf_get_from_window(window.get_window(), 0, h-170, w, 170).savev(str(path), "png", [], [])
        if title in ("SNAP floating", "SNAP scrolling", "SNAP single", "SNAP context", "SNAP quota", "SNAP picker", "SNAP picker-banner", "SNAP history") and os.environ.get("EDGE_CAPTURE"):
            path = Path(os.environ["EDGE_CAPTURE"]) / (title.split()[1] + ".png")
            w, h = window.get_size()
            height = min(h, 680 if "picker" in title or title == "SNAP history" else 340 if title in ("SNAP floating", "SNAP scrolling", "SNAP single") else 520)
            top = 0 if title == "SNAP history" else h - height
            Gdk.pixbuf_get_from_window(window.get_window(), 0, top, w, height).savev(str(path), "png", [], [])
        if title.startswith("SNAP ov-") and os.environ.get("EDGE_CAPTURE"):
            w, h = window.get_size()
            Gdk.pixbuf_get_from_window(window.get_window(), 0, 0, w, min(h, 720)).savev(str(Path(os.environ["EDGE_CAPTURE"]) / (title[5:] + ".png")), "png", [], [])
        if title.startswith("AUDIT "):
            print(title, flush=True)
        if title == "PASTE IMAGE":
            ctrl = x.keysym_to_keycode(XK.XK_Control_L)
            v = x.keysym_to_keycode(XK.XK_v)
            xtest.fake_input(x, X.KeyPress, ctrl)
            xtest.fake_input(x, X.KeyPress, v)
            xtest.fake_input(x, X.KeyRelease, v)
            xtest.fake_input(x, X.KeyRelease, ctrl)
            x.sync()
        if title.startswith(("KEY Escape ", "KEY Tab ", "KEY Return ", "KEY ctrl+Return ", "KEY shift+Tab ")):
            name = title.split()[1]
            held = XK.XK_Control_L if name.startswith("ctrl+") else XK.XK_Shift_L if name.startswith("shift+") else None
            code = x.keysym_to_keycode(XK.string_to_keysym(name.split("+")[-1]))
            if held:
                xtest.fake_input(x, X.KeyPress, x.keysym_to_keycode(held))
            xtest.fake_input(x, X.KeyPress, code)
            xtest.fake_input(x, X.KeyRelease, code)
            if held:
                xtest.fake_input(x, X.KeyRelease, x.keysym_to_keycode(held))
            x.sync()
        if title.startswith("TYPE "):
            for char in title.split()[1]:
                code = x.keysym_to_keycode(XK.string_to_keysym(char))
                xtest.fake_input(x, X.KeyPress, code)
                xtest.fake_input(x, X.KeyRelease, code)
            x.sync()
        if title.startswith("CLICK "):
            _, px, py, _ = title.split()
            _, left, top = window.get_window().get_origin()
            xtest.fake_input(x, X.MotionNotify, x=left + int(px), y=top + int(py))
            xtest.fake_input(x, X.ButtonPress, 1)
            xtest.fake_input(x, X.ButtonRelease, 1)
            x.sync()
        if title.startswith("WHEEL "):
            # Three notches down of a plain mouse wheel (X button 5).
            _, px, py, _ = title.split()
            _, left, top = window.get_window().get_origin()
            xtest.fake_input(x, X.MotionNotify, x=left + int(px), y=top + int(py))
            for _ in range(3):
                xtest.fake_input(x, X.ButtonPress, 5)
                xtest.fake_input(x, X.ButtonRelease, 5)
            x.sync()
        if title.startswith("DBLCLICK "):
            _, px, py, _ = title.split()
            _, left, top = window.get_window().get_origin()
            xtest.fake_input(x, X.MotionNotify, x=left + int(px), y=top + int(py))
            def press_once():
                xtest.fake_input(x, X.ButtonPress, 1)
                xtest.fake_input(x, X.ButtonRelease, 1)
                x.sync()
                return False
            press_once()
            GLib.timeout_add(180, press_once)  # a hand's double-click: the dock has opened in between
        if title.startswith("WEBKIT PASS") and os.getenv("EDGE_STRESS"):
            # A renderer that dies right after the last cycle must still fail the run.
            GLib.timeout_add(1500, finish, title)
        elif title.startswith(("WEBKIT PASS", "WEBKIT FAIL", "RESTORE PASS")):
            finish(title)

    def on_restore(_, result):
        nonlocal expecting
        data = json.loads(result.get_js_value().to_string())
        if data["type"] == "save":
            bridge["snapshot"] = data["snapshot"]
        elif data["type"] == "count" and data["cmd"] in ("send", "cancel", "ready"):
            bridge[data["cmd"]] += 1
        elif data["type"] == "ready-to-crash" and not terminated:
            expecting = True
            view.terminate_web_process()

    def on_terminated(_, reason):
        nonlocal expecting, terminated
        # Only the one termination the fixture asked for is survivable.
        if not expecting or reason != WebKit2.WebProcessTerminationReason.TERMINATED_BY_API:
            finish(f"CRASH {reason}")
            return
        expecting, terminated = False, terminated + 1
        inject()
        GLib.idle_add(view.reload)

    if restore:
        manager.connect("script-message-received::restore", on_restore)
        manager.register_script_message_handler("restore")
    view.connect("notify::title", on_title)
    view.connect("web-process-terminated", on_terminated)
    started = time.monotonic()
    limit = 900 if os.getenv("EDGE_STRESS") else 180 if os.getenv("EDGE_LONG") else 45
    GLib.timeout_add_seconds(limit, lambda: finish(f"TIMEOUT waiting for the dock at {view.get_title()}"))
    with ThreadingHTTPServer(("127.0.0.1", 0), Assets) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        port = 1420 if os.getenv("EDGE_VITE") else server.server_port
        view.load_uri(f"http://127.0.0.1:{port}/")
        Gtk.main()
        server.shutdown()
    window.destroy()
    if restore and (terminated, bridge["send"], bridge["cancel"], bridge["ready"]) != (1, 0, 0, 1):
        print("RESTORE FAIL", terminated, {k: bridge[k] for k in ("send", "cancel", "ready")})
        return 1
    return 0 if passed and (not os.getenv("EDGE_LONG") or len(metrics) == 3) else 1


if __name__ == "__main__":
    raise SystemExit(main())
