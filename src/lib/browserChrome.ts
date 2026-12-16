// The dock is a page in the system webview (WebView2, WebKitGTK, WKWebView), which keeps a
// browser's page menu (Back, Reload, Save as, Print) and its shortcuts in a release build.
// Reloading mid-chat runs crash recovery; none of them belong in a desktop app.
// On Windows the release window also has WebView2's accelerators off (`shell::release_context`).

type KeyLike = Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey" | "isComposing" | "keyCode">;

const PAGE_KEYS = new Set(["r", "p", "s", "f", "u", "g"]);
const ALWAYS = new Set(["F3", "F5", "BrowserBack", "BrowserForward", "BrowserRefresh"]);

export const isMac = (nav: Pick<Navigator, "userAgent"> = navigator) => /Mac/.test(nav.userAgent);

// `mac`: page shortcuts use Command there, and Control+F/P and Option+Left/Right move the caret.
export function isBrowserShortcut(e: KeyLike, mac: boolean): boolean {
  // An IME may use any key while composing; the editor and the dock leave those alone too.
  if (e.isComposing || e.keyCode === 229) return false;
  if (ALWAYS.has(e.key)) return true;
  if (!mac && e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) return true;
  const primary = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
  if (!primary || e.altKey) return false;
  const k = e.key.toLowerCase();
  // Shift only for the hard reload; Ctrl+Shift+F and the like are not page shortcuts.
  return PAGE_KEYS.has(k) && (!e.shiftKey || k === "r");
}

function editable(el: Element | null): boolean {
  if (!el) return false;
  if (el.closest("input, textarea")) return true;
  // The nearest contenteditable decides: a contenteditable="false" island in an editor is not editable.
  const ce = el.closest("[contenteditable]");
  return !!ce && ce.getAttribute("contenteditable") !== "false";
}

function onSelection(sel: Selection, e: Pick<MouseEvent, "button" | "clientX" | "clientY" | "target">): boolean {
  for (let i = 0; i < sel.rangeCount; i++) {
    const range = sel.getRangeAt(i);
    // A right-click must land on the selected text itself, not on blank space in an ancestor of it.
    if (e.button === 2) {
      for (const r of Array.from(range.getClientRects?.() ?? []))
        if (e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom) return true;
    } else if (e.target instanceof Node && range.intersectsNode(e.target)) {
      // From the keyboard (menu key, Shift+F10) there is no point: the menu is for the selection.
      return true;
    }
  }
  return false;
}

// The menu stays where it edits or copies: in a field, or on text the user selected.
export function keepsContextMenu(e: Pick<MouseEvent, "button" | "clientX" | "clientY" | "target">): boolean {
  const t = e.target;
  if (!(t instanceof Node)) return false;
  if (editable(t instanceof Element ? t : t.parentElement)) return true;
  const sel = window.getSelection();
  if (!sel || sel.isCollapsed || sel.rangeCount === 0 || !sel.toString()) return false;
  return onSelection(sel, e);
}

// Add after the dock's own key handlers: a hotkey the user bound to one of these keys still runs.
export function installBrowserGuards(win: Window, opts: { dev: boolean; mac: boolean }): () => void {
  if (opts.dev) return () => {};
  const menu = (e: MouseEvent) => { if (!keepsContextMenu(e)) e.preventDefault(); };
  const keys = (e: KeyboardEvent) => { if (isBrowserShortcut(e, opts.mac)) e.preventDefault(); };
  // Mouse buttons 3 and 4 are Back and Forward.
  const nav = (e: MouseEvent) => { if (e.button === 3 || e.button === 4) e.preventDefault(); };
  const types = [["contextmenu", menu], ["keydown", keys], ["mousedown", nav], ["mouseup", nav], ["auxclick", nav]] as const;
  for (const [type, fn] of types) win.addEventListener(type, fn as EventListener);
  return () => { for (const [type, fn] of types) win.removeEventListener(type, fn as EventListener); };
}
