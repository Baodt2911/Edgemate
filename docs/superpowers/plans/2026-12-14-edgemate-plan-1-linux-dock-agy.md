# Edgemate — Plan 1: Linux dock + agy Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A working Edgemate on Linux X11: a frosted dock pinned to the right edge, shown/hidden by a global hotkey or tray, where the user chats with Antigravity (`agy acp`) with streamed markdown answers, in VI/EN.

**Architecture:** Tauri 2 app. Rust owns the OS side (tray, hotkey, single instance, X11 strut, wallpaper blur, config) and the agent side (an `AgentBackend` trait, an ACP client spawning `agy acp` as a child process, a `SessionManager` keyed by conversation id). The Svelte 5 + TypeScript frontend renders the dock from `docs/mockups/dock.html`, talks to Rust through Tauri commands and one `agent-event` event stream.

**Tech Stack:** Rust stable, Tauri 2.13, tokio, serde, x11rb 0.14, image, agent-client-protocol 5.9, tauri-plugin-global-shortcut, tauri-plugin-single-instance, tauri-plugin-dialog; Vite, Svelte 5, TypeScript, Vitest, marked, DOMPurify.

**Spec:** `docs/superpowers/specs/2026-12-14-edgemate-design.md` · reference UI `docs/mockups/dock.html`

## Roadmap (this is plan 1 of 5)
1. **This plan** — Linux X11 dock, tray, hotkey, glass, chat UI, agy over ACP.
2. Codex (`codex app-server`) + Claude (`claude -p` stream-json) backends, model + effort picker, images as `[Image #n]`, `/ $ @` autocomplete.
3. SQLite history, resume, concurrent conversations, history list, per-conversation folder.
4. Providers tab (sign-in), quota + context rings and warning banner, settings tabs, hotkey rebinding, drag-to-resize.
5. Windows AppBar + macOS panel, vibrancy/acrylic, GitHub Actions releases (.deb/.AppImage/.msi/.dmg), README.

## Global Constraints
- Only the official CLIs, spawned as child processes over stdio; no proxy, no API keys, Edgemate never reads/stores/forwards credentials.
- Agent permissions default to fully automatic: `agy acp --dangerously-skip-permissions`, and every ACP `session/request_permission` is answered with an allow option. No approval UI.
- Dock: no title bar, not in taskbar, not in Alt+Tab; shown/hidden only by hotkey (default `Super+A`), tray "Hiện / Ẩn", `edgemate --toggle`, Esc hides.
- Dock width default 420 px, min 320 px, max 50% of the primary monitor width. Dock lives on the primary monitor.
- Default working folder `~/.edgemate/work` (created on first run); a folder can be chosen per conversation.
- UI languages: Tiếng Việt and English; default from system locale (`vi*` → vi, else en).
- Agent process starts on the first message of a conversation; idle 10 minutes → stopped.
- Idle RAM of Edgemate (excluding CLIs) ≲150 MB; show-on-hotkey < 100 ms (window kept alive while hidden).
- Owner test rule: run only the test files you add or change, never the full suite.

## Review Focus
1. **agy missing or not signed in** → the conversation shows a clear message with the command to run (`agy acp --login`), the app does not crash, the composer stays usable. (Test in Task 7.)
2. **CLI dies mid-answer** → the turn ends with an error event, the partial answer stays, Send is enabled again. (Test in Task 7.)
3. **Very long streamed answer** → markdown re-render is throttled to one per animation frame; no unbounded re-parse per chunk. (Test in Task 5.)
4. **Wallpaper unreadable / unknown `picture-options` / not Cinnamon-GNOME** → solid dark glass fallback, no error dialog. (Test in Task 4.)
5. **Hotkey already taken by another app** → registration error is logged and surfaced to the frontend; tray toggle still works. (Test in Task 2.)

---

### Task 1: Project scaffold, config store

**Files:**
- Create: `package.json`, `vite.config.ts`, `tsconfig.json`, `index.html`, `src/main.ts`, `src/App.svelte`
- Create: `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/build.rs`, `src-tauri/src/main.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/config.rs`
- Create: `src-tauri/capabilities/default.json`

**Interfaces:**
- Produces: `config::AppConfig { hotkey_toggle: String, dock_width: u32, language: Language, default_agent: AgentKind, default_cwd: PathBuf }`, `enum Language { System, Vi, En }`, `enum AgentKind { Agy, Codex, Claude }` (serde `lowercase`), `config::load(dir: &Path) -> AppConfig`, `config::save(dir: &Path, cfg: &AppConfig) -> io::Result<()>`, `config::clamp_width(w: u32, monitor_w: u32) -> u32`. Tauri commands `get_config() -> AppConfig`, `set_config(cfg: AppConfig)`.

- [ ] **Step 1: Toolchain.** Ask the owner to run `! sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev build-essential` and install rustup (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y`). Verify: `cargo --version` prints a version.
- [ ] **Step 2: Scaffold** a Tauri 2 + Svelte-TS app in the repo root (`npm create tauri-app@latest` with identifier `io.github.baodt2911.edgemate`, product name `Edgemate`), keep `docs/` untouched. Main window `dock`: `decorations: false`, `skipTaskbar: true`, `visible: false`, `resizable: false`, `alwaysOnTop: true`, `focus: true`, width 420. Verify: `npm run tauri dev` builds and exits cleanly with Ctrl+C (window hidden).
- [ ] **Step 3: Write failing tests** in `config.rs`:
```rust
#[test] fn default_values() { let c = AppConfig::default();
  assert_eq!(c.hotkey_toggle, "Super+A"); assert_eq!(c.dock_width, 420);
  assert_eq!(c.language, Language::System); assert_eq!(c.default_agent, AgentKind::Agy); }
#[test] fn clamp_width_limits() { assert_eq!(clamp_width(200, 1920), 320); assert_eq!(clamp_width(2000, 1920), 960); assert_eq!(clamp_width(500, 1920), 500); }
#[test] fn load_missing_or_corrupt_file_gives_default() { let d = tempfile::tempdir().unwrap();
  assert_eq!(load(d.path()), AppConfig::default()); std::fs::write(d.path().join("config.json"), "{oops").unwrap();
  assert_eq!(load(d.path()), AppConfig::default()); }
#[test] fn save_then_load_roundtrip() { /* set dock_width 500, language En; save; load; assert_eq */ }
```
- [ ] **Step 4: Run** `cargo test --manifest-path src-tauri/Cargo.toml config::` → FAIL (not defined).
- [ ] **Step 5: Implement** `config.rs` (file `config.json` in Tauri `app_config_dir()`; `default_cwd` = `~/.edgemate/work`, created in `setup`). Register `get_config`/`set_config` (set_config clamps width and saves).
- [ ] **Step 6: Run** the same command → PASS.
- [ ] **Step 7: Commit** `git commit -m "scaffold tauri app and config store"`.

### Task 2: Tray, global hotkey, single instance, toggle

**Files:**
- Create: `src-tauri/src/shell.rs` (tray + hotkey + toggle)
- Modify: `src-tauri/src/lib.rs`, `src-tauri/Cargo.toml`

**Interfaces:**
- Consumes: `AppConfig.hotkey_toggle`.
- Produces: `shell::toggle_dock(app: &AppHandle)`, `shell::parse_hotkey(s: &str) -> Result<Shortcut, String>` (accepts `Super+A`, `Ctrl+Alt+A`, `Alt+Space`, case-insensitive, `Super` ≙ Meta), frontend events `dock-shown`, `open-settings`, `hotkey-error { message: String }`. Command `hide_dock()`.

- [ ] **Step 1: Failing tests** for `parse_hotkey`: `"Super+A"` ok, `"ctrl+alt+a"` ok and equal to `"Ctrl+Alt+A"`, `""` err, `"Super+"` err, `"Foo+A"` err.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml shell::` → FAIL.
- [ ] **Step 3: Implement.** Tray (tauri `tray-icon` feature) with menu: `Hiện / Ẩn dock` → toggle, `Cài đặt…` → show dock + emit `open-settings`, `Thoát` → exit (labels follow config language). Global shortcut via tauri-plugin-global-shortcut; on register failure log and emit `hotkey-error` (tray keeps working). tauri-plugin-single-instance: second launch with `--toggle` calls `toggle_dock`; first launch with `--toggle` just starts. `toggle_dock` shows (dock module positions it, Task 3) then focuses and emits `dock-shown`, or hides.
- [ ] **Step 4: Run** tests → PASS. Manual: `npm run tauri dev`, press Super+A twice, tray menu works; run `./src-tauri/target/debug/edgemate --toggle` while running → toggles.
- [ ] **Step 5: Commit** `"tray, hotkey, single-instance toggle"`.

### Task 3: X11 dock geometry and strut

**Files:**
- Create: `src-tauri/src/dock/mod.rs`, `src-tauri/src/dock/geometry.rs`, `src-tauri/src/dock/x11.rs`

**Interfaces:**
- Produces: `struct Rect { x: i32, y: i32, w: u32, h: u32 }`; `geometry::dock_rect(workarea: Rect, monitor: Rect, dock_w: u32) -> Rect`; `geometry::strut_partial(monitor: Rect, screen_w: u32, dock_w: u32) -> [u32; 12]`; `dock::show(window: &WebviewWindow, cfg: &AppConfig) -> Result<Rect>` (returns the dock rect, used by Task 4); `dock::hide(window)`.

- [ ] **Step 1: Failing tests** in `geometry.rs`:
```rust
#[test] fn strut_single_monitor() { let m = Rect{x:0,y:0,w:1920,h:1080};
  assert_eq!(strut_partial(m, 1920, 420), [0,420,0,0, 0,0, 0,1079, 0,0, 0,0]); }
#[test] fn strut_primary_left_of_secondary() { let m = Rect{x:0,y:0,w:1920,h:1080};
  assert_eq!(strut_partial(m, 3840, 420)[1], 2340); }
#[test] fn rect_respects_bottom_panel() { let wa = Rect{x:0,y:0,w:1920,h:1044}; let m = Rect{x:0,y:0,w:1920,h:1080};
  assert_eq!(dock_rect(wa, m, 420), Rect{x:1500,y:0,w:420,h:1044}); }
```
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml dock::geometry` → FAIL.
- [ ] **Step 3: Implement** geometry, then `x11.rs`: get the XID from the GTK window (`window.gtk_window()` → GDK X11 window xid), read `_NET_WORKAREA` **before** setting our strut, set `_NET_WM_STRUT_PARTIAL` + `_NET_WM_STRUT`, `_NET_WM_STATE_SKIP_TASKBAR`/`_SKIP_PAGER`/`_ABOVE`, keep window type NORMAL (not DOCK: Muffin denies keyboard focus to DOCK). `hide` clears the strut (all zeros) then hides. Width via `clamp_width`. On Wayland (`WAYLAND_DISPLAY` set and no X11) skip strut, just position.
- [ ] **Step 4: Run** tests → PASS. Manual on Mint: show → other windows shrink, can type in the dock; hide → they grow back; dock not in Alt+Tab or taskbar.
- [ ] **Step 5: Commit** `"x11 dock geometry and strut"`.

### Task 4: Wallpaper glass background (Linux)

**Files:**
- Create: `src-tauri/src/glass.rs`

**Interfaces:**
- Consumes: dock `Rect` from `dock::show`.
- Produces: `enum FitMode { Zoom, Scaled, Centered, Stretched, Spanned, Wallpaper }`; `glass::parse_options(s: &str) -> Option<FitMode>`; `glass::crop_rect(img_w: u32, img_h: u32, screen_w: u32, screen_h: u32, mode: FitMode, dock: Rect) -> Option<Rect>` (rect in image pixels; `None` for unsupported modes); `glass::build(dock: Rect, screen: (u32,u32)) -> Option<PathBuf>` (blurred PNG in cache dir); command `glass_background() -> Option<String>` (path for `convertFileSrc`).

- [ ] **Step 1: Failing tests:**
```rust
#[test] fn zoom_crop() { let d = Rect{x:1500,y:0,w:420,h:1044};
  assert_eq!(crop_rect(3840,2160,1920,1080,FitMode::Zoom,d), Some(Rect{x:3000,y:0,w:840,h:2088})); }
#[test] fn zoom_crop_tall_image_centers_vertically() { /* 1080x1920 on 1920x1080: scale 1.777…, x from 0, y offset centered */ }
#[test] fn stretched_crop() { assert_eq!(crop_rect(1000,500,1920,1080,FitMode::Stretched,Rect{x:1500,y:0,w:420,h:1080}), Some(Rect{x:781,y:0,w:219,h:500})); }
#[test] fn unknown_options_is_none() { assert_eq!(parse_options("'mosaic'"), None); assert_eq!(parse_options("'zoom'"), Some(FitMode::Zoom)); }
#[test] fn build_without_wallpaper_is_none() { /* point the reader at a missing file → None, no panic */ }
```
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml glass::` → FAIL.
- [ ] **Step 3: Implement.** Read `gsettings get org.cinnamon.desktop.background picture-uri` / `picture-options`, fall back to `org.gnome.desktop.background`; decode with `image`, crop, resize to the dock's pixel size, Gaussian blur σ≈24, write `glass-<hash(uri,mtime,rect)>.png` to the cache dir; any failure → `None`. Recompute on show when width changed.
- [ ] **Step 4: Run** tests → PASS.
- [ ] **Step 5: Commit** `"wallpaper glass background"`.

### Task 5: Frontend dock shell, i18n, markdown

**Files:**
- Create: `src/lib/i18n.ts`, `src/lib/markdown.ts`, `src/lib/activity.ts`, `src/lib/api.ts`, `src/components/Dock.svelte`, `src/components/Message.svelte`, `src/components/Composer.svelte`, `src/styles/dock.css`
- Test: `src/lib/i18n.test.ts`, `src/lib/markdown.test.ts`, `src/lib/activity.test.ts`

**Interfaces:**
- Consumes: commands from Tasks 1, 2, 4.
- Produces: `t(key: MsgKey, lang: 'vi'|'en', vars?: Record<string,string|number>): string`; `detectLanguage(locale: string): 'vi'|'en'`; `renderMarkdown(src: string): string` (sanitized HTML; each `<pre>` wrapped with a Copy button); `createThrottledRenderer(render: (s: string) => void): (s: string) => void` (at most one render per animation frame, last value wins); `summarizeActivity(items: {kind:'command'|'file_edit'|'other'}[]): {commands:number, files:number}`; `activityLabel(sum, lang): string`.

- [ ] **Step 1: Failing tests:**
```ts
test('detectLanguage', () => { expect(detectLanguage('vi-VN')).toBe('vi'); expect(detectLanguage('en-US')).toBe('en'); expect(detectLanguage('fr')).toBe('en'); });
test('t has both languages for every key', () => { for (const k of allKeys) { expect(t(k,'vi')).not.toBe(k); expect(t(k,'en')).not.toBe(k); } });
test('markdown strips script and wraps code', () => { const h = renderMarkdown('hi<script>x()</script>\n\n```bash\nls\n```');
  expect(h).not.toContain('<script'); expect(h).toContain('data-copy'); expect(h).toContain('ls'); });
test('throttle renders once per frame with last value', async () => { const seen: string[] = []; const r = createThrottledRenderer(s => seen.push(s));
  for (let i = 0; i < 1000; i++) r('x'.repeat(i)); await nextFrame(); expect(seen).toEqual(['x'.repeat(999)]); });
test('activity label', () => { expect(activityLabel({commands:3,files:0},'vi')).toBe('Đã chạy 3 lệnh'); expect(activityLabel({commands:1,files:2},'en')).toBe('Ran 1 command · edited 2 files'); });
```
- [ ] **Step 2: Run** `npx vitest run src/lib/i18n.test.ts src/lib/markdown.test.ts src/lib/activity.test.ts` → FAIL.
- [ ] **Step 3: Implement** the libs, then the components following `docs/mockups/dock.html` (header ☰ placeholder hidden until plan 3, title, ＋ new chat; message list; composer with model chip placeholder, 📁 folder chip, round send button; scrollbars and colours from the mockup's CSS). Background: `glass_background()` image under `rgba(16,19,24,.46)`, else solid `#16171c`. Esc → `hide_dock`; on `dock-shown` focus the textarea; Enter sends, Shift+Enter newline. Copy buttons use `navigator.clipboard`.
- [ ] **Step 4: Run** the same vitest command → PASS.
- [ ] **Step 5: Commit** `"dock shell, i18n, markdown"`.

### Task 6: Agent layer and ACP client

**Files:**
- Create: `src-tauri/src/agent/mod.rs`, `src-tauri/src/agent/acp.rs`, `src-tauri/src/agent/manager.rs`
- Test: `src-tauri/tests/acp_fake.rs`, `src-tauri/tests/fixtures/fake-acp-agent.mjs`

**Interfaces:**
- Produces:
```rust
#[derive(Serialize, Clone, Debug, PartialEq)] #[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent { TextDelta { conv_id: String, text: String },
  Tool { conv_id: String, kind: ToolKind, title: String },
  TurnEnd { conv_id: String, stop_reason: String },
  Error { conv_id: String, message: String, hint: Option<String> } }
pub enum ToolKind { Command, FileEdit, Other }   // serde snake_case
#[async_trait] pub trait AgentBackend: Send {
  async fn prompt(&mut self, text: String, tx: mpsc::UnboundedSender<AgentEvent>) -> anyhow::Result<()>;
  async fn cancel(&mut self) -> anyhow::Result<()>;
  async fn shutdown(&mut self); }
pub struct AcpCommand { pub program: String, pub args: Vec<String> }      // agy: ("agy", ["acp","--dangerously-skip-permissions"])
pub async fn AcpBackend::spawn(cmd: AcpCommand, conv_id: String, cwd: PathBuf) -> anyhow::Result<AcpBackend>;
pub struct SessionManager { /* HashMap<String, (Box<dyn AgentBackend>, Instant)> */ }
impl SessionManager { pub async fn send(&mut self, conv_id: &str, agent: AgentKind, cwd: PathBuf, text: String, tx) -> Result<()>;
  pub async fn cancel(&mut self, conv_id: &str); pub async fn reap_idle(&mut self, idle: Duration); }
```

- [ ] **Step 1: Write the fixture** `fake-acp-agent.mjs` (Node, newline-delimited JSON-RPC on stdio): answers `initialize`, `session/new` → `{sessionId:"s1"}`; on `session/prompt` sends `session/update` notifications `agent_message_chunk` "Hello " and "world", a `tool_call` with `kind:"execute"` title `"ls"`, then a `session/request_permission` request with options `[{optionId:"allow",kind:"allow_once"},{optionId:"no",kind:"reject_once"}]`, waits for the answer, records it to stderr, replies `{stopReason:"end_turn"}`. Env `FAKE_CRASH=1` → exit(1) after the first chunk.
- [ ] **Step 2: Failing tests** in `acp_fake.rs`:
```rust
#[tokio::test] async fn streams_text_tools_and_allows_permission() { /* spawn node fixture; prompt "hi"; collect events */
  assert_eq!(events, vec![TextDelta{..,"Hello "}, TextDelta{..,"world"}, Tool{..,kind:ToolKind::Command,title:"ls"}, TurnEnd{..,"end_turn"}]);
  /* fixture stderr contains "permission:allow" */ }
#[tokio::test] async fn crash_mid_turn_gives_error_event() { /* FAKE_CRASH=1 → last event is Error, prompt() returns Ok */ }
#[tokio::test] async fn missing_binary_gives_hint() { /* program "agy-does-not-exist" → spawn Err whose message the manager maps to Error{hint:Some("agy acp --login")…} */ }
```
- [ ] **Step 3: Run** `cargo test --manifest-path src-tauri/Cargo.toml --test acp_fake` → FAIL.
- [ ] **Step 4: Implement** with the `agent-client-protocol` 5.9 client side (read its docs.rs client example for the exact connection API): `initialize` (no fs/terminal client capabilities), `session/new` with `cwd` and no MCP servers, `session/prompt` with one text block. Map updates: `agent_message_chunk` text → `TextDelta`; `tool_call` kind `execute` → `Command`, `edit`/`delete`/`move` → `FileEdit`, else `Other`; ignore the rest. `request_permission` → first option with kind `allow_always`, else `allow_once`. Child exit before `TurnEnd` → `Error`. `cancel` → ACP `session/cancel`. Manager spawns on first send, `reap_idle(10 min)` from a tokio interval.
- [ ] **Step 5: Run** the same command → PASS.
- [ ] **Step 6: Commit** `"agent layer and ACP client"`.

### Task 7: Wire chat end to end, working folder

**Files:**
- Create: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`, `src/lib/api.ts`, `src/components/Dock.svelte`, `src/components/Composer.svelte`
- Test: `src/lib/chatStore.test.ts`, `src/lib/chatStore.ts`

**Interfaces:**
- Consumes: `SessionManager` (Task 6), `renderMarkdown`/`createThrottledRenderer`/`summarizeActivity` (Task 5).
- Produces: commands `send_prompt(conv_id: String, agent: AgentKind, text: String, cwd: Option<String>)`, `cancel_prompt(conv_id: String)`, `pick_folder() -> Option<String>` (tauri-plugin-dialog); event `agent-event` carrying `AgentEvent`. Frontend `chatStore`: `createChat(convId)`, `applyEvent(state, ev): ChatState` (pure reducer), `ChatState { messages: Msg[], running: boolean, error?: {message, hint?} }`.

- [ ] **Step 1: Failing tests** for the reducer:
```ts
test('deltas append to the current assistant message', ...);       // two TextDelta → one assistant message "Hello world", running true
test('turn end stops running', ...);                                  // TurnEnd → running false
test('error keeps partial text and shows hint', ...);                 // TextDelta "Hel" + Error{hint:'agy acp --login'} → message "Hel" kept, error.hint set, running false
test('tool events counted on the message', ...);                      // two Tool command → summarizeActivity gives {commands:2, files:0}
```
- [ ] **Step 2: Run** `npx vitest run src/lib/chatStore.test.ts` → FAIL.
- [ ] **Step 3: Implement** reducer + wiring: Send → `send_prompt` with a new conv id (uuid) per "new chat", default agent from config, cwd from the 📁 chip (`pick_folder`) else `default_cwd`. Send button becomes Stop while running (`cancel_prompt`). Error card shows message + hint command with Copy. Header gets a ⚙ button with the same items as the tray: Ẩn dock (`hide_dock`), Cài đặt… (emits the same `open-settings` path; the panel itself lands in plan 4), Thoát (new command `quit_app`).
- [ ] **Step 4: Run** the same vitest command → PASS. Manual on Mint with agy signed in: Super+A, ask "liệt kê file trong thư mục này", see streamed answer and "Đã chạy N lệnh"; rename agy temporarily → hint card appears; hide the dock **while an answer is streaming**, wait, show again → the answer kept streaming and is complete (hiding never cancels).
- [ ] **Step 5: Commit** `"chat end to end with agy"`.
