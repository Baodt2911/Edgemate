# Edgemate testing: Linux X11, Windows and macOS

From the repository root on Linux, run `npm run test:plans` before handing work over. When you only changed the UI, use `npm run test:plans -- ui`.

| Command | Scope |
| --- | --- |
| `npm run test:plans -- ui` | UI tests, type checks, frontend build, the dock on WebKitGTK, and renderer recovery checks |
| `npm run test:plans -- 4` | Group covering UI, config, context, quota, history, providers, shortcuts, width changes, fake CLIs |
| `npm run test:plans -- 5` | Group covering UI, CLI process discovery and management, guard, platform logic, Tauri config, workflows, versions, docs |
| `npm run test:plans -- stress` | Builds the frontend, runs `test:counts`, then 100 agent/model switches, 100 popup open/close cycles, 50 image previews and 100 hide/show cycles on WebKitGTK with fake IPC. Records RSS, 900 seconds at most |
| `npm run test:plans` | Union of groups 4 and 5, each shared step runs only once |

## Preparation and reading results

Install the [Linux build](../../README.md) dependencies and run `npm ci` after a fresh checkout. You also need Bash, util-linux, procps, Xvfb, xauth, dbus-run-session and a system Python with PyGObject for Gtk 3 and WebKit2 4.1. On Ubuntu the matching packages are `xvfb xauth dbus-daemon python3-gi python3-xlib gir1.2-atspi-2.0 at-spi2-core gir1.2-gtk-3.0 gir1.2-webkit2-4.1`. The Windows and macOS group (`5`) additionally needs PyYAML and `actionlint` in PATH.

The script prints the log directory on the `Logs` line. Open `summary.txt` to see the steps that passed. If a step fails, the script stops with a non-zero exit code, prints the tail of the log and keeps the full log of that step in the same directory. Treat a run as complete only when the `Local checks passed` line appears. If `Waiting for machine capacity` is shown, the script is waiting for 6 GiB of available RAM, a load lower than the core count and no other Jest/Vitest running.

The tests use fake CLIs. They never log in, send a real prompt, change the settings of a running app, create a tag or upload a package to GitHub. The WebKit test uses the frontend that was just built, in a virtual display, with simulated IPC. It checks the three Settings tabs, the colour of the quota toggle, drag events and saving the width, 30 context openings and agent/model selection with the X11 mouse and AT-SPI after a reply from each of the three fake agents, plus 10 hide/show cycles with focus recovery. A separate test kills the renderer twice, checks that it reloads itself, and that it waits for the window to be shown again if the failure repeats immediately.

## Full local CI (optional)

`bash scripts/ci-local.sh [<commit>]` (default `HEAD`) runs the CI steps of `scripts/ci-steps.sh`, the same ones `.github/workflows/ci.yml` runs by name, for the OS it runs on. It checks out the commit in a fresh worktree under `../.edgemate-ci-local/` beside the main checkout (each checkout keeps its own Cargo target dir there between runs, so worktrees do not wait for each other; `EDGEMATE_CI_LOCAL_CACHE` moves it), so nothing uncommitted, untracked or ignored in your checkout takes part. Before starting it checks Node 22.22.2+ (24.15+ and 26+ are accepted with a note), as `package.json` "engines" asks, Cargo and, on Linux, Xvfb, xauth, D-Bus and the system Python with PyGObject, WebKit2 4.1, AT-SPI, Xlib and PyYAML (the packages listed above plus `python3-yaml`). It stops at the first failing step. Before a push only the checks for what changed are required (CLAUDE.md, "Pushing"); this script is optional, for a release or a full local run. A run counts only when it ends with `ci-local: all steps passed on <sha>`; the commit is then recorded for every worktree of the repository, and the pre-push hook (`bash scripts/ci-local.sh --install-hook`, once per clone; an existing `pre-push` is kept as `pre-push.local`) lets only recorded commits out. On Windows and macOS the workflow checks, the frontend build and the WebKitGTK steps are skipped and named, as in CI. On Windows run it from Git Bash. The rule itself is in `CLAUDE.md` ("Pushing"). `npm run test:workflows` fails when `ci.yml` runs anything other than the `ci-steps.sh` steps in their order and conditions; `scripts/test_check_workflows.py` holds the mutations it must catch.

## Rules for recording results per operating system

- If a device, runtime version, real shortcut or real result is missing, record **NOT RUN**.
- A test that ran on Xvfb, with fake IPC or in CI may only be recorded as **SIMULATED PASS**, with the runtime stated as WebKitGTK. It is not a result for WebView2 or WKWebView.
- The three rows Linux X11 (WebKitGTK), Windows (WebView2) and macOS (WKWebView) in the [checklist](hardware-checklist.md) default to NOT RUN. Record each run's results in a copy, do not edit the template.
- `npm run test:workflows` checks the CI workflows (limited workers, the WebKit step runs on Linux only) and the NOT RUN rows in the checklist.

## Input background check while scrolling

The WebKit test compares the pixels inside the input box while the scrolled conversation content is shown and hidden, for both the normal and the multi-line input. By default this test runs against the build. To check the CSS served by Vite instead, with the dev server open on port 1420, run `EDGE_VITE=1 EDGE_WIDTH=437 npm run test:webkit`.

## Linux dock collapse check

`npm run test:rail` opens Edgemate in Xvfb together with the `metacity` window manager (as on a real machine, it enforces the reserved area and the minimum-size hints) and clicks the collapse button with the X11 mouse, 3 times. Set `EDGE_SAVED_WIDTH=387` to try a saved width other than 420 px. The window must go to 52 px flush against the right edge, the X11 reserved area must change accordingly, and then it must return to 420 px without changing the saved width. It needs a build with the UI embedded, no Vite: `npm run build` and then `cargo build --manifest-path src-tauri/Cargo.toml --locked --features tauri/custom-protocol`. A normal dev build only loads the UI from port 1420, so it cannot be used here. Windows and macOS use the same `set_dock_collapsed` command but have not been tried: **NOT RUN**.

## Linux window edge drag check

Run `npm run test:resize` separately after building with `cargo build --manifest-path src-tauri/Cargo.toml --locked -j 3` and, if it is not already running, start Vite with `npm run dev` on port 1420. The script opens the debug build of Edgemate in Xvfb with a temporary config and fake CLIs. It drags quickly across the left edge, reverses direction, releases the mouse before the next frame and double-clicks to return to 420 px. The test compares the window size, the right edge position, the X11 reserved area and the saved width.

## Parts to check on real hardware

### Linux X11

- [ ] While another application has focus, press the global shortcut 20 times to hide/show in pairs. Each time the dock opens you must be able to type at once, with no black dock. Also try the tray icon and the `--toggle` command.
- [ ] In a test chat, switch Claude → Antigravity → Codex several times, pick a model, hide and show again. Check the earlier messages, agent state, caret and draft. Switching agent never sends a message by itself.
- [ ] Drag the left edge to both limits, release the mouse, double-click to return to 420 px. Maximize another window to check the reserved area on the right. Hiding the dock must give this area back. Check the glass background after changing the wallpaper and after a restart.
- [ ] At 320 and 420 px, check the three Settings tabs, the switches, contrast, language change, folder selection and Esc. Try a conflicting shortcut. Note the old config, check that the save survives reopening, then revert.
- [ ] If a separate test environment is available, check autostart after OS login, the login flow and cancelling login. Do not log out an account that is in use to test this.

**Quota samples (formerly Task 16) are separate.** Only collect real samples after the account owner allows quota use. You need to capture Claude's `rate_limit_event`, Codex's `thread/tokenUsage/updated` and Antigravity's `UsageUpdate`. Remove emails, organizations and identifiers before putting a sample into a fixture. The script does not do this step. When you send again after switching agent, the chat history may be handed to the new provider, so use test data only.

### Windows and macOS

Follow the [Windows and macOS checklist](hardware-checklist.md) to check shortcuts, focus, screen areas, blur, clipboard, terminal, quitting the app and the installer. You need CI results on all three operating systems. Before a release, run the Release workflow manually to check the six packages. A pushed `v*` tag builds every package, uploads `SHA256SUMS.txt` and then publishes the release by itself (only when every build succeeded; otherwise it stays a draft).

## Linux focus check after a reply

Run `npm run build` to update the test UI. The standalone test `npm run test:focus` runs on Xvfb, using WebKitGTK with AT-SPI and simulated X11 mouse and keyboard. If the renderer dies, the test stops to preserve the traces of the failure. To run a single case, use an environment variable, for example `EDGE_CASE=saved npm run test:focus`.

| EDGE_CASE | Action after the fake reply |
| --- | --- |
| `history`, `outside` | Empty History, closed with Esc or by clicking outside |
| `saved`, `saved-outside` | History with the current conversation, closed with Esc or by clicking outside |
| `row` | Click the row of the current conversation again |
| `switch-chat` | Switch back and forth 10 times between two conversations, checking content, focus and draft; then a clicked notification (`open-chat`) opens its chat over Settings and over History, with the focus on the editor |
| `preview` | Open an old conversation, paste a PNG with Ctrl+V in Xvfb, open the image, try Enter, close with Esc, the ✕ button and by clicking outside, then remove the image |
| `tab` | Move across the buttons with Tab |
| `menu` | Open Settings, Provider, refresh, record and cancel a shortcut |
| `quota`, `dismiss` | Clicking "Use another agent" opens the model picker (same place, 8 px from the chat box), Esc closes it. Or dismiss the warning |
| `new` | Create a new chat from the top bar and from Context |
| `list` | Recent conversations row and History grouped by day, filtered by agent. Every round button must stay on one line (checked at 320 and 420 px with `EDGE_WIDTH`, in either language with `EDGE_LANG=vi` or `en`), filter and then select All again, open a conversation from the recent row. Only the running chat's dot blinks, in both lists, by opacity alone with nothing drawn around it, and its chip keeps its width and its title's place when the answer ends; a real mouse wheel scrolls the recent row to its end, its last chat is clear of the fade there and with the keyboard focus, and 30 conversations do not squeeze the filters. Real Tab and Shift+Tab stop at eight long titles, each wholly visible, also after a chat before it gets a longer title; when chats start under the focus (in the recent row, across days and under an agent filter) the same chat keeps it, or the editor or the search field takes it, and it is never dropped. CI runs it at 420 and 320 px |
| `overlays` | Shortcut warning, quit dialog with unsaved messages, History, Settings and image drag-and-drop at the same time: notices do not overlap, are not transparent, do not cover the search box, and the quit dialog is always clickable (run at 320 and 420 px) |
| `rail` | The collapse button at the start of the title bar brings the dock to the 52 px vertical rail: only the rail buttons remain, the draft and focus are intact, clicking the clock icon on the rail expands it and opens History, and a real double-click on the rail's empty space or a click on the agent icon expands it (the second press of a double-click on the icon lands on the send button of the open dock and must not send the draft) |
| `rename` | A real double-click on the chat title edits it in place with the old name selected and the header unmoved; Enter saves, Esc cancels and leaves the dock open, opening History or a new chat while editing saves, the keyboard can start it, and typing works after each |
| `queue` | While a held reply runs: Enter queues two messages above the composer (no overflow at the dock width), Ctrl+Enter sends the first into the running answer, removing the focused row keeps a live focus, the next queued message goes when the turn ends |
| `slash` | `/usage` shows a local card and keeps the editor focused, closing the card from its focused close button returns the focus to the editor, `/config` opens the agent's CLI in a terminal (`open_cli_terminal`) and sends nothing, `/nope` shows the unknown-command bar with the draft kept and "Send as message" sends it without leaving a caret in the bar |
| `approval` | A permission request in a held reply shows a card in the transcript (no overflow, buttons on one line) while the editor keeps the focus; keyboard Deny calls `answer_approval`, `approval_done` removes the card with the focus back on the editor and no caret left on the card |
| `startfallback` | The default agent (Codex) is missing and Claude installed, the reads arriving late: with the picker open on a model, the late fallback does not replace the focused control or change the agent under it, no install card flashes, and closing the picker moves the chat to Claude with the focus on a connected element |
| `welcome` | A first launch with no agent CLI shows the welcome in the empty chat: three agents with their install command or page, nothing overflows the dock; every install command shown is measured inside its box, the card and the dock (a text that does not fit on one line wraps, one that fits stays on one), also in the picker note (Codex) and in Settings → Provider, and CI runs it again at `EDGE_WIDTH=320`; keyboard "Check again" re-reads every CLI, finds the chosen agent, the welcome goes with the focus on the editor and no caret left behind |
| `install` | Antigravity missing (long install URL), Claude needing a manual sign-in, Codex working (so a new chat starts on Codex; the empty-chat card and the picker note are covered by `welcome`): the sign-in prompt, Settings → Provider and the chat error box after a "not found" each keep their install or sign-in command inside the box and the dock, wrapped only when it does not fit on one line; CI runs it at the default width and at `EDGE_WIDTH=320` |
| `update` | A newer release shows the update bar above the editor without taking the focus and without overflowing; keyboard Update asks Rust (`install_update`), the download hides the buttons and closing the bar removes it, and both times the focus is back on the editor with no caret left behind |
| `details` | A finished answer shows "Worked for Ns"; its tool-call summary is folded, opens to the list of calls, a call opens to its output, nothing overflows the dock, the draft is untouched |
| `actions` | Filter and delete history (only that conversation, draft kept), Copy code, paste text, drop and remove an image. IPC and clipboard are both fake |
| `stream` | While a reply is streaming: the model button is locked, no agent switch or extra send. Afterwards choose model, effort, folder (select, cancel, a late result does not change another chat) |

The `test:plans` suite runs `saved`, `saved-outside`, `row`, `switch-chat`, `preview`, `actions`, `stream`, `menu`, `quota`, `dismiss`, `tab`, `new`, `list`, `overlays`, `rail`, `rename`, `update`, `details`, `queue`, `slash`, `approval`, `welcome`, `install` and `startfallback` one after another after the build.

On Windows and macOS, repeat these actions with Narrator or VoiceOver on and off. After each action check that typing can continue, the caret position, the draft content, and whether the UI reloaded unexpectedly. The Xvfb test only represents Linux.

### Focus with mouse and keyboard

| Group | Left mousedown | Keyboard |
|---|---|---|
| Dock buttons, agent switch, model picker, thinking level, Context, Quota, folder | Keeps the caret by default for buttons and options | Tab then Enter or Space |
| History, delete confirmation, login, Settings, Copy including buttons generated from Markdown | Keeps the caret by default for buttons | Tab then Enter or Space |
| Suggestions | option keeps the caret | Arrow keys and Enter |
| Attached images, preview backdrop and the layer behind menus | keep | Tab to the button, Escape closes |
| Search, composer, slider, switch, label, link, selection area, edge drag | native | Tab, editing keys, arrows or Space depending on the control. The width can be changed in Settings |
| Shortcut recording | explicitly native | Tab then Enter, a new combination or Escape |

### Cross-process recovery

The three layers are recorded separately; passing one does not replace another.

| Layer | Command | Proves | Does not prove |
| --- | --- | --- | --- |
| Real Rust | `npm run test:renderer` | `watch_renderer` reloads after the web process dies and waits for the next show | The UI restoring the draft |
| UI, fake Rust | `npm run test:restore` | The new page fetches the snapshot, keeps the draft and the late-returning image, and does not send or stop the running turn again | The real Rust commands and recorder |
| End to end on a QA build | Manual, **NOT RUN** | Both at the same time | |

The end-to-end case: run the QA build with a temporary config directory and recorder plus fake CLIs. Open a chat that is replying, type a draft, paste an image, wait 1 second and then `kill` exactly the `WebKitWebProcess` of that QA build. Check that the window reloads once, the draft and image are intact, the reply is not duplicated, and the fake CLI receives no additional prompt.

### Incident triage and GPU trial

Use `python3 scripts/renderer-report.py` with stdin containing only the filtered signal and module name, for example `SIGSEGV libnvidia-eglcore.so`. The result only says that the frame appeared. Do not send cores, questions, paths or images. The dock log shows the reload, the wait for map and the completed recovery. A draft is only recovered up to the last Rust confirmation in RAM, and is lost on Quit. Check the history if a message was sent without a reply.

On the same NVIDIA QA machine with the same build, fixture and number of rounds, run Edgemate with defaults and then a separate process with `WEBKIT_DISABLE_COMPOSITING_MODE=1`. Record the driver version, WebKitGTK, number of rounds, signal, remaps and number of recoveries for each run. **NOT RUN** on NVIDIA. Xvfb with compositing disabled only checks functionality.

### Long conversations

Run `npm run build` and then `npm run test:long`. On Linux Xvfb, WebKitGTK 2.52.6, build 2bc53aa, 3 runs alternately opening two 500-message chats with 250 tables, 250 Copy buttons and 10 PNGs gave a median of 222 ms to the frame containing 9 images, P95 typing 17 ms and P95 scrolling 17 ms (30 samples of each kind per run). The total RSS of the fixture process tree before/after each run had a median of 553868/583432 KiB, which may double-count shared pages. The first open took 608 ms. No threshold is set and no memory leak is concluded from three runs.
