# Dock

| ID | Requirement | Status | Verification |
|---|---|---|---|
| DOCK-1 | The dock MUST sit flush against the right edge of the primary monitor, span the work area, and reserve its space (strut) so other windows are not covered. | Pass | `npm run test:resize` |
| DOCK-2 | Width MUST stay between 320 px and half the primary monitor width, in logical px; values outside are clamped. | Pass | `cargo test --lib config::`, `cargo test --lib dock::` |
| DOCK-3 | Dragging the 6 px strip on the left edge MUST change the width; strut and glass are recomputed only on release; double-click returns to 420 px; the width is remembered. | Pass | `npm run test:resize` |
| DOCK-4 | The `»` button at the start of the header MUST collapse the dock to a vertical rail 52 px wide with an expand button, a `+` button and a history button; a double-click on the rail's empty space or a click on the agent icon at its foot MUST also expand it, and the second click of a double-click that expanded it MUST NOT press a control of the expanded dock; the saved width MUST NOT change when collapsing. | Pass | `npm run test:rail`, `EDGE_CASE=rail npm run test:focus`, `src/components/Dock.history.test.ts` |
| DOCK-5 | While collapsed, dragging the left edge MUST NOT shrink the width below 52 px or save 52 px as the width. | Pass | `npm run test:rail` (drag to 52) |
| DOCK-6 | Showing the dock (hotkey, tray, `--toggle`) MUST always open it fully, even if it was collapsed; hiding MUST clear the collapsed state. | Pass | `cargo test --lib dock::`, `src/components/Dock.history.test.ts`, `npm run test:rail` |
| DOCK-7 | On show, the window MUST have its final size before it is mapped; the user MUST NOT see a small frame that then grows. | Pass | `npm run test:rail` (window-width watcher during show) |
| DOCK-8 | On Linux the minimum-size hint MUST stay constant at the rail width (window managers read it asynchronously). | Pass | `npm run test:rail` under metacity |
| DOCK-9 | The global hotkey (default `Ctrl+Alt+A`) and `edgemate --toggle` MUST show/hide the dock; hiding MUST NOT stop a running turn. | Not run | Real hotkey and `--toggle`: `docs/testing/hardware-checklist.md`; `npm run test:webkit` only exercises mocked hide/show |
| DOCK-10 | The glass background MUST follow what is behind the dock and refresh when the width changes; without glass it MUST fall back to a solid background. | Pass | `src/lib/glass.test.ts` |
| DOCK-11 | Windows: the dock MUST be an AppBar reserving the right edge, and `show()` MUST set size before showing. | Not run | `docs/testing/hardware-checklist.md` |
| DOCK-12 | macOS: the dock MUST be a floating panel against the right edge that does not cover the Dock or menu bar. | Not run | `docs/testing/hardware-checklist.md` |
| DOCK-13 | In a release build the page MUST cancel the webview's page menu (except on fields and on selected text under the pointer) and its page shortcuts: F3, F5, BrowserBack/Forward/Refresh, mouse Back/Forward, Ctrl+R/P/S/F/U/G and Alt+Left/Right (Command+R/P/S/F/U/G on macOS, where Control and Option keep moving the caret), never while an IME composes; a dev build keeps both. | Pass | `src/lib/browserChrome.test.ts` |
| DOCK-14 | Windows: a release window MUST have WebView2's browser accelerator keys off; a dev window keeps them. On the installed app of each OS, right-click, the page shortcuts and the mouse Back/Forward buttons MUST do nothing on messages. | Not run | `shell::tests::a_release_window_has_no_browser_shortcuts_and_a_dev_one_keeps_them`; installed apps: `docs/testing/hardware-checklist.md` |
