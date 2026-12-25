# Hardware test checklist

Items for a tester with real hardware. Each phase 5 task appends `- [ ]` items below. When done, report results to the maintainer with your exact OS version and build number.

## WebView matrix (phase 6)

Fill a copy of this table per run and never edit the defaults below. **NOT RUN** is the only valid state without the device, runtime version, real hotkey and a real result. Xvfb, mocked IPC and CI runs are **SIMULATED PASS** at best and never turn a row into PASS.

| OS | Runtime | Accessibility | Build | Actions | Result | Filtered log |
| --- | --- | --- | --- | --- | --- | --- |
| Linux X11 | WebKitGTK (version: ?) | AT-SPI on, then off | ? | all below | NOT RUN | |
| Windows | WebView2 (version: ?) | Narrator on, then off | ? | all below | NOT RUN | |
| macOS | WKWebView (version: ?) | VoiceOver on, then off | ? | all below | NOT RUN | |

Actions on each row, with accessibility on and off:

- [ ] Vietnamese Telex typing, including Esc while composing; Tab and Shift+Tab through every control.
- [ ] Image preview: paste, open, close three ways, remove; the draft and caret survive.
- [ ] Modals and popups: history, Context, Quota, model picker, Settings tabs, hotkey recorder.
- [ ] Folder picker: choose, then cancel; a late result never changes another chat.
- [ ] Drag a folder, a text file and an image from the real file manager onto the dock: the folder and the file become `@path` mentions at the caret (nothing copied), the image is attached; a path with spaces is quoted.
- [ ] Fake deletion of a history entry (test data only); the other drafts stay.
- [ ] Streaming: while a fixture reply runs the picker is locked, nothing is sent twice.
- [ ] 100 cycles of the native global hotkey (hide, show): each time the content is visible, typing works at once and the draft is the right one.
- [ ] Kill only the WebView process of a QA build during a running chat: one reload, draft and image back, no request replayed.
- [ ] Installed release build (not dev), with a chat open and a draft typed: right-click a message shows no page menu, right-click in the composer and on selected text still offers Copy/Paste; F5, Ctrl+R (Command+R on macOS), Ctrl+Shift+R, Ctrl+P, Ctrl+F, F3, Alt+Left (Windows/Linux) and the mouse Back/Forward buttons do nothing: no reload (the draft stays, no recovery notice), no print, find or save dialog. On macOS Option+Left and Control+F still move the caret in the composer.
- [ ] Linux only: `npm run test:resize` on Xvfb as prerequisite, then drag the real window edge on the desktop and record sizes. Windows and macOS: measure the same drag by hand.

Record per run: OS version, runtime version, whether the accessibility tool was on, build id, each action as PASS / FAIL / NOT RUN with a filtered log (no chat text, paths, tokens or ids).

## Windows

- [ ] `cargo test` (lib + the fake-CLI suites, not `live_cli`) passes on Windows; list any test that needed to be skipped.
- [ ] `edgemate --toggle` with Edgemate not running starts it and shows the dock.
- [ ] `Ctrl+Alt+A` while another (non-Administrator) app has focus shows the dock and typing works at once.
- [ ] The dock reserves the right edge (maximize a window: it stops at the dock); hiding releases the strip.
- [ ] After 20 show/hide cycles the dock is still absent from the taskbar and Alt+Tab (`GetWindowLong(GWL_EXSTYLE)` has `TOOLWINDOW`, not `APPWINDOW`).
- [ ] Restart `explorer.exe` while the dock is shown: the strip comes back. Change resolution/scale/taskbar side: the dock follows. Sign out while shown: the strip is gone after login.
- [ ] Kill Edgemate in Task Manager during an answer: no `claude`/`codex`/`agy`/`node` process remains. Quit does the same.
- [ ] Windows 11 22H2+: Acrylic stays blurred when the dock has no focus; Windows 10: solid dark.
- [ ] Sign-in opens Windows Terminal (or `cmd`), including a CLI path with spaces; the terminal survives Edgemate quitting.
- [ ] No console window flashes for any CLI; every CLI answers one prompt including `agy`.
- [ ] Unsigned `.msi` / `.exe` installs through the Windows SmartScreen ("More info → Run anyway") flow.
- [ ] Folder picker appears in front of the dock and returns cleanly.
- [ ] The dock window has no title bar or border, is transparent where the glass shows, and is not resizable by the OS frame.
- [ ] After the maintainer creates the repo: CI green on all three OSes; run Release via `workflow_dispatch` and confirm six packages in the artifacts; only then a real tag (`v<version>`); the draft has six packages and `SHA256SUMS.txt`.
- [ ] Installed build, dock hidden, an answer ends: a notification shows Edgemate's logo, the title "Edgemate" and the start of the answer once; a click brings the dock up with that chat. Repeat with 3 chats ending together. Record what a click does once the toast has moved to the notification center.

## macOS

- [ ] In the dock, `Cmd+N` starts a new chat and `Cmd+Shift+M` opens the model picker; `Ctrl+A`/`E` move the cursor in the input.
- [ ] `kill -9` Edgemate during an answer: no `claude`/`codex`/`agy`/`node` process remains (guard). `Cmd+Q` and logout still stop agents and save history.
- [ ] Launched from Finder (not a terminal), the dock finds `claude`, `codex` and `agy`, including `node` from `nvm`/`fnm`/`volta`; the first catalog probe does not report "not installed".
- [ ] Sign-in opens Terminal through the `.command` file with no Automation permission prompt; the file is gone afterwards.
- [ ] `⌃⌥A` shows the dock and typing works at once; no Dock icon, not in `Cmd+Tab`, after 20 show/hide cycles.
- [ ] The dock covers the right edge of the visible frame (below the menu bar, beside the Dock) of the primary screen.
- [ ] Moving windows aside (Accessibility): with a maximized Chrome, showing the dock narrows Chrome to the strip's left edge (same top and height) and hiding the dock restores it; a 300 pt wide window at the right edge moves left instead of shrinking; a window dragged by hand while the dock shows stays where it was put when the dock hides (the others go back); the permission prompt appears once per run and refusing it leaves the dock floating with the Settings hint and a working **Open Settings** button; turning the switch off restores at once; resizing the dock refits the windows without compounding; Quit puts them back.
- [ ] Moving windows aside, keeping them out: open a new Chrome window, and maximize (green button) a pushed window, while the dock shows: within about 3 s each ends left of the strip, without flicker or a fight while dragging a window. Windows on another Space are not touched; switching to it with the dock up shows it under the strip until the next scan, then it is pushed.
- [ ] Moving windows aside, failures: a fixed-size window (e.g. a small utility panel) flush right moves left and returns on hide; an app with a large minimum width (clamps the shrink) ends beside the strip, not under it; a beachballing app does not delay the dock appearing, hiding, collapsing to the rail or quitting (Quit returns within about 2 s); a minimized or full-screen window is left alone and back as it was.
- [ ] Moving windows aside, permission: show the dock with Accessibility off (it floats, Settings shows the hint), grant it from **Open Settings** and return with the dock still open: windows are pushed without hiding the dock and the hint goes (keyboard focus stays in Settings); revoke it again while open and hide the dock, then grant it: the windows come back.
- [ ] Moving windows aside, crash: `kill -9` Edgemate while windows are pushed, start it again: the windows return to their old size once Accessibility allows it (the ones moved by hand since stay). Collapse to the rail, then show Settings from the tray: windows follow the full width again.
- [ ] Vibrancy stays blurred when the dock is not the active app; menu-bar icon is a monochrome template and follows light/dark.
- [ ] Paste text and a PNG-only clipboard image (screenshot to clipboard) with `Cmd+V` in the input.
- [ ] Folder picker appears in front of the dock and the dock returns to floating afterwards.
- [ ] Send one prompt to each CLI (`claude`, `codex`, `agy`) and confirm Quit stops every running agent.
- [ ] Record whether showing the dock pulls the user out of a full-screen Space; try the `tauri-nspanel` experiment of spec 6.1 and report.
- [ ] Intel `.dmg`: ad-hoc signed app opens after download (Open Anyway flow).
- [ ] The dock window has no title bar or border, is transparent where the glass shows, and is not resizable by the OS frame.
- [ ] After the maintainer creates the repo: CI green on all three OSes; run Release via `workflow_dispatch` and confirm six packages in the artifacts; only then a real tag (`v<version>`); the draft has six packages and `SHA256SUMS.txt`.
- [ ] Installed build, dock hidden, an answer ends: a notification shows Edgemate's logo, the title "Edgemate" and the start of the answer once; a click brings the dock up with that chat. Repeat with 3 chats ending together. The first one asks for permission: test both answers. With another chat open and Edgemate the active application the banner still shows. Opening the chat removes its notification.
