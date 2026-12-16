// The dock is a page in the system webview (WebView2, WebKitGTK, WKWebView), which keeps a
// browser's page menu (Back, Reload, Save as, Print) and its shortcuts in a release build.
// Reloading mid-chat runs crash recovery; none of them belong in a desktop app.

type KeyLike = Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">;

const PAGE_KEYS = new Set(["r", "p", "s", "f", "u", "g"]);

export function isBrowserShortcut(e: KeyLike): boolean {
  if (e.key === "F5" || e.key === "BrowserBack" || e.key === "BrowserForward" || e.key === "BrowserRefresh") return true;
  if (e.altKey && !e.ctrlKey && !e.metaKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) return true;
  return (e.ctrlKey || e.metaKey) && !e.altKey && PAGE_KEYS.has(e.key.toLowerCase());
}

// The menu stays where it edits or copies: in a field, or on text the user selected.
export function keepsContextMenu(target: EventTarget | null): boolean {
  if (!(target instanceof Node)) return false;
  const el = target instanceof Element ? target : target.parentElement;
  if (el?.closest('input, textarea, [contenteditable]:not([contenteditable="false"])')) return true;
  const sel = window.getSelection();
  if (!sel || sel.isCollapsed || sel.rangeCount === 0 || !sel.toString()) return false;
  for (let i = 0; i < sel.rangeCount; i++) if (sel.getRangeAt(i).intersectsNode(target)) return true;
  return false;
}

// Add after the dock's own key handlers: a hotkey the user bound to one of these keys still runs.
export function installBrowserGuards(win: Window, opts: { dev: boolean }): () => void {
  if (opts.dev) return () => {};
  const menu = (e: MouseEvent) => { if (!keepsContextMenu(e.target)) e.preventDefault(); };
  const keys = (e: KeyboardEvent) => { if (isBrowserShortcut(e)) e.preventDefault(); };
  // Mouse buttons 3 and 4 are Back and Forward.
  const nav = (e: MouseEvent) => { if (e.button === 3 || e.button === 4) e.preventDefault(); };
  win.addEventListener("contextmenu", menu);
  win.addEventListener("keydown", keys);
  win.addEventListener("mouseup", nav);
  win.addEventListener("auxclick", nav);
  return () => {
    win.removeEventListener("contextmenu", menu);
    win.removeEventListener("keydown", keys);
    win.removeEventListener("mouseup", nav);
    win.removeEventListener("auxclick", nav);
  };
}
