# Edgemate — Plan 2: Codex + Claude, model picker, images, `/ $ @` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Chat with Codex and Claude Code through their official CLIs next to agy, pick agent · model · effort in the composer, paste images as `[Image #n]`, and get `/ $ @` suggestions.

**Architecture:** Two new `AgentBackend` implementations (`CodexBackend` over `codex app-server`, `ClaudeBackend` over `claude -p` stream-json) share a JSON-lines stdio transport; `SessionManager` builds the backend for a conversation's `AgentKind` through a factory. A `catalog` module fetches models, efforts, `/` commands and `$` skills with short-lived CLI processes (no prompt). The frontend adds a picker popover, attachment strip with token sync, and an autocomplete popup, all driven by small pure TS modules with tests.

**Tech Stack:** as plan 1 (Tauri 2.13, tokio, serde_json, agent-client-protocol 5.9, Svelte 5, Vitest) plus the `ignore` crate (gitignore-aware walk) and `uuid`.

**Spec:** `docs/superpowers/specs/2026-12-14-edgemate-plan-2-design.md` (batch spec; protocol facts in its section 4) · overall spec `docs/superpowers/specs/2026-12-14-edgemate-design.md` · reference UI `docs/mockups/dock.html` (`#mchip`, `#picker`, `#agents`, `#models`, `#seg`, `#atts`, `#lb`, `#ac`).

## Global Constraints
- Only official CLIs as child processes on stdio; no proxy, no API keys; Edgemate never reads, stores or forwards credentials.
- Permissions fully automatic: Codex `thread/start` with `sandbox: "danger-full-access"`, `approvalPolicy: "never"`; Claude `--permission-mode bypassPermissions`; agy as plan 1. Any approval request that still arrives is answered allow, except after Stop (deny/cancel).
- One CLI process per conversation; started on the first message; idle 10 min → stopped; Quit stops all; on Linux every agent is launched through `setpriv --pdeathsig KILL` (`acp::launch_parts`).
- Stop: official stop message (Codex `turn/interrupt`, Claude control `interrupt`, ACP `session/cancel`), 5 s grace, then the process is killed. A Stop only reaches the turn whose id it quotes (plan 1 turn ids).
- Picker shows **names only** (no descriptions) and only the efforts the CLI reports for that model.
- Images: png/jpeg/gif/webp, ≤ 5 MB each, ≤ 10 per message, saved to `<app data>/attachments/<uuid>.<ext>`; text keeps `[Image #n]` tokens, images sent in token order.
- Errors shown with fixed hints only (`hint_for`): not found → `which codex` / `which claude`; auth → `codex login` / `claude auth login`. Raw CLI output never reaches the UI.
- UI strings in both VI and EN (`src/lib/i18n.ts`).
- Owner test rule: run only the test files you add or change plus the direct test of each changed module; never the full suite.

## Review Focus
1. **Stop during a Codex/Claude turn whose CLI ignores the stop message** → turn ends "cancelled" within grace + 1 s and the process is gone. (Tests in Tasks 3 and 4.)
2. **CLI exits mid-turn or emits a malformed line** → Error `crashed` (exit) or the line is skipped (malformed), partial text kept, Send usable again. (Tests in Tasks 2–4.)
3. **Deleting a `[Image #2]` token by hand / removing image 1 with ✕** → attachments and token numbers stay in sync (#1..#n contiguous, order by position in text). (Test in Task 7.)
4. **Catalog probe for a CLI that is missing, hangs, or is signed out** → that agent's tab says why, other agents unaffected, no zombie probe process (20 s timeout kills it). (Test in Task 6.)
5. **Switching agent while a turn runs / with a draft and images** → refused while running; otherwise new conversation keeps draft text and attachments. (Test in Task 9.)

---

### Task 1: Prompt type, backend factory, shared launcher

**Files:**
- Modify: `src-tauri/src/agent/mod.rs`, `src-tauri/src/agent/manager.rs`, `src-tauri/src/agent/acp.rs`, `src-tauri/src/commands.rs`
- Create: `src-tauri/src/agent/launch.rs`
- Test: `src-tauri/tests/acp_fake.rs` (existing tests keep passing), unit tests in `launch.rs`

**Interfaces:**
- Produces: `agent::Prompt { text: String, images: Vec<PathBuf>, skills: Vec<SkillRef>, model: Option<String>, effort: Option<String> }`, `agent::SkillRef { name: String, path: String }`.
- `AgentBackend::prompt(&self, p: Prompt, tx: EventTx, cancelled: Arc<AtomicBool>)` (replaces `text: String`).
- `launch::LaunchSpec { kind: AgentKind, program: String, args: Vec<String>, envs: Vec<(String,String)> }`; `launch::resolve(spec) -> Result<(PathBuf, Vec<String>), StartError>` = `find_program` + `launch_parts` (pdeathsig) moved here from `acp.rs`.
- `SessionManager::new(impl Fn(AgentKind) -> LaunchSpec + Send + Sync + 'static)`; `manager::default_spec(kind) -> LaunchSpec` (agy: `agy acp --dangerously-skip-permissions`; codex: `codex app-server`; claude: `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-mode bypassPermissions`).
- `SessionManager::run_reserved(conv_id, agent, cwd, prompt: Prompt, tx)`; manager spawns via `backend_for(spec, conv_id, cwd, opts, cancel_rx, first: &Prompt)` matching `spec.kind` (Codex/Claude arms return `StartError::Failed(StartFailed)` until Tasks 3–4).
- `send_prompt(conv_id, agent, text, cwd, images: Vec<String>, skills: Vec<SkillRef>, model: Option<String>, effort: Option<String>) -> Result<u64, String>`.

- [ ] **Step 1: Write failing tests** in `launch.rs`: `default_specs_use_official_clis` (assert program/args of the three `default_spec` values exactly as above) and move `agents_die_with_edgemate_on_linux` / `without_a_guard_the_agent_runs_directly` there. Update `acp_fake.rs` helper `cmd()` to build a `LaunchSpec { kind: AgentKind::Agy, .. }` and every `b.prompt("hi".into(), …)` call to `b.prompt(Prompt::text("hi"), …)`.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --lib agent::launch::` → FAIL (module missing).
- [ ] **Step 3: Implement** `launch.rs`, `Prompt::text(s)` helper, trait change, factory in manager, `send_prompt` signature (frontend `api.sendPrompt` passes `images: [], skills: [], model: null, effort: null` for now).
- [ ] **Step 4: Run** `--lib agent::` and `--test acp_fake -- --test-threads 3` → all PASS (24 tests).
- [ ] **Step 5: Commit** `agent: Prompt type, backend factory, shared launcher`.

### Task 2: JSON-lines stdio transport

**Files:** Create `src-tauri/src/agent/jsonl.rs`, `src-tauri/tests/fixtures/jsonl-echo.mjs`; Test: `src-tauri/tests/jsonl.rs`.

**Interfaces:**
- Produces: `jsonl::Child::spawn(program: PathBuf, args, envs, cwd) -> io::Result<(Child, mpsc::UnboundedReceiver<serde_json::Value>)>`; `Child::send(&self, v: &Value) -> io::Result<()>` (one line + `\n`, flushed); `Child::closed(&self) -> bool`; `Child::kill_and_wait(&self)` (kills the whole process group, awaits exit); receiver ends when stdout closes. Child is spawned in its own process group and killed on `Drop`. Stderr is drained and discarded. A line that is not JSON is skipped (counted in `Child::skipped()` for tests).

- [ ] **Step 1: Failing tests** in `tests/jsonl.rs` against `jsonl-echo.mjs` (echoes each JSON line back as `{"echo": <value>}`, prints one garbage line first when `ECHO_GARBAGE=1`, exits on `{"exit":true}`): `round_trips_lines`, `skips_malformed_lines` (`skipped()==1`, next value still arrives), `receiver_ends_when_child_exits`, `drop_kills_the_process` (pid from the fixture's first line `{"pid":N}`; `/proc/N` gone within 1 s).
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --test jsonl` → FAIL.
- [ ] **Step 3: Implement** with `tokio::process::Command` (`process_group(0)`, `kill_on_drop(true)`, stdin/stdout piped, stderr null), a reader task with `BufReader::lines()`.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `agent: JSON-lines stdio transport`.

### Task 3: Codex backend

**Files:** Create `src-tauri/src/agent/codex.rs`, `src-tauri/tests/fixtures/fake-codex.mjs`, `src-tauri/tests/fixtures/recorded/codex-turn.jsonl`; Test: `src-tauri/tests/codex_fake.rs`.

**Interfaces:**
- Consumes: `jsonl::Child`, `launch::resolve`, `Prompt`.
- Produces: `CodexBackend::spawn(spec, conv_id, cwd, opts, cancel) -> Result<CodexBackend, StartError>` implementing `AgentBackend`. Start = `initialize` → `initialized` → `thread/start { cwd, sandbox: "danger-full-access", approvalPolicy: "never" }`. Prompt → `turn/start { threadId, input, model?, effort? }` with input = text (`text_elements: []`) + one `localImage` per image + one `skill` per skill. Events: `item/agentMessage/delta` → TextDelta; `item/started` commandExecution → Tool Command (title = command), fileChange → Tool FileEdit (title = first changed path), others → Tool Other (title = item type); `turn/completed` → TurnEnd (`completed` → "end_turn", `interrupted` → "cancelled", `failed` → Error RequestFailed or AuthRequired when the error is unauthorized); server requests `item/*/requestApproval`, `execCommandApproval`, `applyPatchApproval` → accept (decline after Stop). Stop → `turn/interrupt { threadId, turnId }` then grace then kill.

- [ ] **Step 0: Record** one real short turn on the dev machine (owner approved quota use when approving this plan): run `codex app-server`, `initialize`, `thread/start` in a temp dir, `turn/start` with text "Reply with the single word ok", save every line to `recorded/codex-turn.jsonl`. The fake replays this shape.
- [ ] **Step 1: Failing tests** in `codex_fake.rs` (fixture modes via env, like `fake-acp-agent.mjs`: `FAKE_LOG`, `FAKE_HANG_TURN`, `FAKE_IGNORE_INTERRUPT`, `FAKE_CRASH`, `FAKE_AUTH_ERR`, `FAKE_APPROVAL`): `streams_text_and_tools` (exact event list: TextDelta "Hello ", TextDelta "world", Tool Command "ls", TurnEnd "end_turn"), `sends_images_and_skills_as_user_input` (fixture logs the `input` array; assert `[{type:"text"…},{type:"localImage",path:"/tmp/a.png"},{type:"skill",name:"s",path:"/p"}]`), `passes_model_and_effort_per_turn`, `stop_interrupts_the_turn` (TurnEnd "cancelled", log has `interrupt`), `stop_kills_a_codex_that_ignores_interrupt` (grace 300 ms; pid gone), `crash_mid_turn_is_crashed`, `unauthorized_turn_gets_login_hint` (via manager; hint "codex login"), `approval_requests_are_accepted`, `missing_codex_is_not_found` (hint "which codex").
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --test codex_fake` → FAIL.
- [ ] **Step 3: Implement** `codex.rs`; wire the Codex arm of `backend_for`.
- [ ] **Step 4: Run** → PASS; re-run `--test acp_fake -- --test-threads 3` → PASS.
- [ ] **Step 5: Commit** `agent: Codex backend over codex app-server`.

### Task 4: Claude backend

**Files:** Create `src-tauri/src/agent/claude.rs`, `src-tauri/tests/fixtures/fake-claude.mjs`, `src-tauri/tests/fixtures/recorded/claude-turn.jsonl`; Test: `src-tauri/tests/claude_fake.rs`.

**Interfaces:**
- Produces: `ClaudeBackend::spawn(spec, conv_id, cwd, opts, cancel, first: &Prompt)` — args get `--model M` / `--effort E` from the first prompt when set; start = control `initialize` (wait for its `control_response`, start timeout applies). Prompt → `{"type":"user","message":{"role":"user","content":[{"type":"text","text"}, {"type":"image","source":{"type":"base64","media_type","data"}}…]}}` (images read from their paths; media type from extension). Model change between turns → control `set_model {model}`; effort change → control `update_settings {effortLevel}` (a refusal becomes Notice code "effort_next_chat"). Events: `stream_event` `content_block_delta` with `text_delta` → TextDelta; `assistant` message `tool_use` blocks → Tool (Bash → Command `input.command`; Edit/Write/MultiEdit/NotebookEdit → FileEdit `input.file_path`; else Other name); `result` → TurnEnd ("end_turn", or "cancelled" after Stop) or Error (`is_error`: AuthRequired when the result/error mentions authentication per the recorded shape, else RequestFailed); control request `can_use_tool` → allow (deny after Stop). Stop → control `interrupt`, grace, kill.

- [ ] **Step 0: Record** one real short turn (same prompt) with the command line from Task 1 in a temp dir, plus the `initialize` exchange, into `recorded/claude-turn.jsonl`; also record an `interrupt` during a longer prompt ("Count slowly from 1 to 50") to learn the post-interrupt `result` shape.
- [ ] **Step 1: Failing tests** (`claude_fake.rs`; modes `FAKE_LOG`, `FAKE_HANG_TURN`, `FAKE_IGNORE_INTERRUPT`, `FAKE_CRASH`, `FAKE_AUTH_ERR`, `FAKE_ASK_PERMISSION`): `streams_text_and_tools`, `sends_images_as_base64_blocks` (fixture logs content types and media types: `["text","image"]`, `"image/png"`), `first_prompt_sets_model_and_effort_flags` (fixture logs argv), `model_change_uses_set_model`, `stop_interrupts_the_turn`, `stop_kills_a_claude_that_ignores_interrupt`, `crash_mid_turn_is_crashed`, `auth_error_gets_login_hint` ("claude auth login"), `permission_requests_are_allowed`, `missing_claude_is_not_found`.
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --test claude_fake` → FAIL.
- [ ] **Step 3: Implement** `claude.rs`; wire the Claude arm.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `agent: Claude backend over claude -p stream-json`.

### Task 5: agy extras — images, model/effort, `/` commands

**Files:** Modify `src-tauri/src/agent/acp.rs`, `src-tauri/tests/fixtures/fake-acp-agent.mjs`; Test: `src-tauri/tests/acp_fake.rs`.

**Interfaces:**
- Prompt images → ACP `ContentBlock::Image` (base64 + mime) when `initialize` reported `promptCapabilities.image`; otherwise the turn ends with Error RequestFailed and Notice code "images_unsupported" before any prompt is sent.
- `prompt.model` / `prompt.effort` differing from the session's current values → `session/set_config_option` (`configId` "model" / "thought_level") before `session/prompt`.
- `available_commands_update` → stored in the backend; `AcpBackend::commands() -> Vec<CommandInfo>` (`CommandInfo { name, description }`, used by Task 6).

- [ ] **Step 1: Failing tests:** `images_are_sent_as_image_blocks` (fixture logs block types), `images_refused_when_agent_has_no_image_support` (`FAKE_NO_IMAGE=1`), `model_and_effort_use_set_config_option` (fixture logs `config:model=…`, `config:thought_level=…`, and not again when unchanged), `available_commands_are_kept`.
- [ ] **Step 2: Run** `--test acp_fake` → the four FAIL. If `SetSessionConfigOptionRequest` needs a crate feature, enable it and ledger a Ruling.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `--test acp_fake -- --test-threads 3` → PASS.
- [ ] **Step 5: Commit** `agent: agy images, model/effort, commands`.

### Task 6: Catalog (models, efforts, `/` commands, `$` skills)

**Files:** Create `src-tauri/src/agent/catalog.rs`; Modify `src-tauri/src/lib.rs`, `src-tauri/src/commands.rs`, fixtures (add catalog replies); Test: `src-tauri/tests/catalog_fake.rs`.

**Interfaces:**
- Produces: `Catalog { agent: AgentKind, status: CatalogStatus, models: Vec<ModelInfo>, commands: Vec<CommandInfo>, skills: Vec<SkillInfo>, fetched_at: u64 }`; `enum CatalogStatus { Ready, Loading, NotFound, SignedOut, Failed }`; `ModelInfo { id, name, efforts: Vec<String>, default_effort: Option<String>, is_default: bool, images: bool }`; `SkillInfo { name, description, path }`.
- `catalog::fetch(spec: &LaunchSpec, cwd: &Path, timeout: Duration) -> Catalog` — Codex: `initialize`, `model/list` (drop `hidden`), `skills/list { cwds:[cwd] }` (only `enabled`), `account/read` (no account → SignedOut); Claude: control `initialize` → `models` without `overflow` (`value`→id, `displayName`→name, `supportedEffortLevels`), `commands`, `account` null → SignedOut; agy: `initialize` + `session/new` → `configOptions` "model" options (efforts = "thought_level" options for every model) + first `available_commands_update` within 3 s. Process killed after reply or timeout.
- `CatalogStore` (Tauri state): memory map + `catalog.json` in the config dir; `get(agent)` returns cached value (Loading if none) and triggers a background refresh when older than 10 min; refresh of all three at startup. Emits `catalog-updated` with the agent.
- Tauri commands: `agent_catalog(agent) -> Catalog`, `refresh_catalog(agent)`.

- [ ] **Step 1: Failing tests** (fixtures answer catalog requests): `codex_catalog_lists_visible_models_with_efforts`, `codex_catalog_lists_enabled_skills`, `claude_catalog_reads_models_and_commands` (no `overflow` models), `agy_catalog_reads_config_options_and_commands`, `signed_out_cli_is_reported`, `missing_cli_is_not_found`, `hung_probe_times_out_and_is_killed` (timeout 500 ms; pid gone), `store_serves_cache_and_refreshes_when_stale` (unit test with an injected clock).
- [ ] **Step 2: Run** `cargo test --manifest-path src-tauri/Cargo.toml --test catalog_fake` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `agent: catalog of models, efforts, commands, skills`.

### Task 7: Images — attachments, tokens, thumbnails, preview

**Files:** Create `src/lib/attachments.ts`, `src/lib/attachments.test.ts`, `src/components/Attachments.svelte`, `src/components/Lightbox.svelte`, `src-tauri/src/attachments.rs`; Modify `Composer.svelte`, `Message.svelte`, `chatStore.ts` (+ its test), `api.ts`, `i18n.ts`, `lib.rs`, `dock.css`.

**Interfaces:**
- Rust: `save_attachment(bytes: Vec<u8>, mime: String) -> Result<String, String>` (path); rejects mime outside png/jpeg/gif/webp ("unsupported") and > 5 MB ("too_large"); unit tests `rejects_unsupported_types`, `rejects_large_files`, `writes_under_attachments_dir`.
- TS: `type Att = { id: string; path: string; url: string }` (url = object URL for display); `insertImage(text: string, caret: number, atts: Att[], att: Att) -> { text, caret, atts }`; `syncTokens(text: string, atts: Att[]) -> { text, atts }` (drops atts whose token vanished, renumbers tokens 1..n by position, keeps att order = token order); `removeImage(text, atts, id) -> { text, atts }`; `imagesInOrder(text, atts) -> string[]` (paths for send).
- Msg gains `images?: string[]` (urls) for the sent strip; `userMessage(s, text, images)`.

- [ ] **Step 1: Failing tests** in `attachments.test.ts`: `inserts token at caret`, `deleting a token by hand drops its image and renumbers` (text "a [Image #1] b [Image #2]" with #1 deleted → atts length 1, text "a  b [Image #1]"), `removing image 1 removes its token and renumbers`, `images are sent in token order`, `at most 10 images`. Rust unit tests above.
- [ ] **Step 2: Run** `npx vitest run src/lib/attachments.test.ts` and `cargo test … --lib attachments::` → FAIL.
- [ ] **Step 3: Implement** logic, then UI: paste/drop handler in Composer (reads files, `save_attachment`, `insertImage`), `#atts` thumbnails with #n label and ✕, Lightbox (`#lb`) with ✕/Esc (Esc consumed, dock stays), sent-message strip and token chips with hover preview (mockup v7).
- [ ] **Step 4: Run** the two test commands → PASS; `npm run check` → 0 errors.
- [ ] **Step 5: Commit** `ui: images as [Image #n] with thumbnails and preview`.

### Task 8: Autocomplete `/ $ @` and file search

**Files:** Create `src/lib/autocomplete.ts` (+ `.test.ts`), `src/components/Suggest.svelte`, `src-tauri/src/files.rs`; Modify `Composer.svelte`, `lib.rs`, `Cargo.toml` (`ignore = "0.4"`), `i18n.ts`, `dock.css`.

**Interfaces:**
- Rust: `search_files(cwd: String, query: String) -> Vec<FileHit>` (`FileHit { path: String /* relative */, dir: bool }`), gitignore-aware walk (`ignore::WalkBuilder`, hidden skipped), stops after 5 000 entries, max 20 hits, score = subsequence match on the relative path with a bonus for basename prefix. Unit tests `finds_by_basename_prefix_first`, `respects_gitignore`, `skips_hidden`, `caps_results_at_20`.
- TS: `trigger(text: string, caret: number) -> { char: "/" | "$" | "@"; query: string; start: number } | null` (char at start or after whitespace; query up to caret, no whitespace); `rank(items: {name: string; description?: string}[], query) -> items` (subsequence, prefix first, max 50); `accept(text, caret, t, insert: string) -> { text, caret }` (replaces trigger+query with `insert + " "`); `edgemateCommands = ["new","model","clear"]`.
- Sources: `/` = Edgemate commands + `Catalog.commands` of the current agent; `$` = `Catalog.skills` (Codex only); `@` = `search_files` (debounced 120 ms). On send, `$name` tokens still present map to `SkillRef`s from the catalog.

- [ ] **Step 1: Failing tests:** `trigger only at start or after space`, `no trigger inside a word (email@host)`, `rank puts prefix matches first`, `accept replaces the query and adds a space`, `skills found in text map to refs`; Rust tests above.
- [ ] **Step 2: Run** `npx vitest run src/lib/autocomplete.test.ts`, `cargo test … --lib files::` → FAIL.
- [ ] **Step 3: Implement** logic and `Suggest.svelte` (`#ac`): ↑↓, Enter/Tab accept, Esc closes (consumed; dock stays), max 8 visible rows, one-line truncated description. Edgemate commands act immediately (`/new`, `/clear` → new chat; `/model` → open picker).
- [ ] **Step 4: Run** → PASS; `npm run check`.
- [ ] **Step 5: Commit** `ui: / $ @ suggestions and file search`.

### Task 9: Agent · model · effort picker and send pipeline

**Files:** Create `src/lib/picker.ts` (+ `.test.ts`), `src/components/Picker.svelte`, `src/assets/agents/{claude.svg,openai.svg,antigravity.png}` (copied from `docs/mockups/files/`); Modify `Dock.svelte`, `Composer.svelte`, `api.ts`, `config.rs` (+ test), `i18n.ts`, `dock.css`.

**Interfaces:**
- `AppConfig` gains `last_agent: AgentKind` and `choices: HashMap<AgentKind, Choice>` with `Choice { model: String, effort: Option<String> }` (serde default → empty); test `old_config_files_still_load` (a plan-1 config.json without the new keys loads with defaults).
- TS: `resolveChoice(cat: Catalog, saved?: Choice) -> Choice` (saved if the model still exists and effort still allowed; else default model + its default effort); `effortsFor(cat, modelId) -> string[]`; `chipLabel(cat, choice) -> string` ("Opus 5.5 · high"); `imagesAllowed(cat, choice) -> boolean` (model's `images` flag; agy and Claude true); `canSwitchAgent(chat) -> boolean` (false while running).
- Dock: current agent/choice state; chip `#mchip` opens `Picker` (`#picker`: agent tabs with icons, `#models` names only, `#seg` efforts); choosing saves to config; switching agent = new conversation keeping draft text + attachments; `send` passes agent, model, effort, image paths, skills; chip locked while running; empty state shows the agent icon and name.

- [ ] **Step 1: Failing tests:** `picker.test.ts` — `saved choice kept when still offered`, `falls back to default model and effort when the saved model vanished`, `efforts limited to the model's list`, `chip label shows name and effort`, `switching agent is refused while a turn runs`, `images refused for a text-only model` (send shows the i18n notice and nothing is sent); Rust `old_config_files_still_load`.
- [ ] **Step 2: Run** `npx vitest run src/lib/picker.test.ts`, `cargo test … --lib config::` → FAIL.
- [ ] **Step 3: Implement** logic and UI (match mockup v7 picker).
- [ ] **Step 4: Run** → PASS; `npm run check`; `cargo build`.
- [ ] **Step 5: Commit** `ui: agent, model and effort picker`.

### Task 10: Live check with the real CLIs

**Files:** Modify `.superpowers/sdd/<plan>/progress.md` only (results), fix code where a live check fails (each fix test-first in the owning task's test file).

- [ ] **Step 1:** With the owner's running instance stopped by the owner (or with the owner's consent), run the app and, for each of Claude, Codex, agy: send "Reply with the single word ok" → streamed "ok", TurnEnd; send a prompt with one pasted image ("What colour is this image? One word.") → sensible answer; press Stop during "Count slowly from 1 to 50" → stops within 5 s; change model and effort, send again → still answers; `/` shows that agent's commands; `$` (Codex) shows skills; `@` lists repo files when the folder is this repo.
- [ ] **Step 2:** Quit → `pgrep -f "codex app-server|claude -p|agy acp"` prints nothing.
- [ ] **Step 3:** Record each result line in the ledger; commit any fixes.

## After the last task
- Run each test file touched in this plan once more (commands from each task), `npm run check`, `cargo build`.
- Codex review per owner rule: Orca worktree, `--agent codex --model gpt-6.3-astra --effort max`, superpowers code review of `main..HEAD`, then close the worktree; one fix pass with RED→GREEN tests.
