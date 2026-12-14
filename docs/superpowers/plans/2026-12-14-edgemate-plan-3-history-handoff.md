# Edgemate — Plan 3: history, resume, concurrent chats, in-chat agent handoff Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every conversation is kept in a local SQLite history that the user can search, reopen and continue (the CLI session is resumed); several conversations run at once; switching agent inside a conversation hands the earlier chat (with command output) to the new agent together with the next question.

**Architecture:** A Rust `history` module owns `<app data>/history.sqlite` (rusqlite, bundled). Every agent event passes a `Recorder` that writes it to SQLite before `ui_event` forwards the safe part to the webview. Backends learn to resume a native session and to report command output and their session id as new events. `SessionManager` keys processes by (conversation, agent), caps them at 4, and on a failed resume starts fresh with a fallback prompt. A pure `handoff` module builds the history text (T3 Code's budget and priority order). The dock keeps one open conversation plus per-conversation drafts, and a ☰ panel lists conversations.

**Tech Stack:** as plan 2 (Tauri 2.13, tokio, serde_json, agent-client-protocol 5.9, Svelte 5, Vitest) plus `rusqlite` with feature `bundled`.

**Spec:** `docs/superpowers/specs/2026-12-14-edgemate-plan-3-design.md` (sections 5, 6 and 11 are binding; protocol facts in section 4) · overall spec `docs/superpowers/specs/2026-12-14-edgemate-design.md` · reference implementation of the handoff budget: T3 Code `packages/provider-core/src/server/handoffBudget.ts` (read only; do not copy code, the rules below are what counts).

## Global Constraints
- Only official CLIs on stdio; no proxy, no API keys, no credential access. Permissions automatic as plan 2.
- History is local only; kept forever until the user deletes it. The only data that leaves the machine is the handoff text sent to the agent the user switched to (spec 11.7, no redaction).
- Tool titles, command lines and command output **never reach the webview**: `ui_event` drops or blanks them (plan 2 rule). They live only in SQLite and in handoff text.
- Only Rust writes `history.sqlite`; every webview command is validated in Rust (conversation exists, agent valid, not running when switching agent).
- At most 4 live agent processes in total; a 5th takes the place of the longest idle one; if all 4 have a running turn the send is refused with `"limit"`. Idle 10 min → stopped. Quit stops all.
- Handoff: default budget 16 000 tokens counted as 4 bytes/token → 64 000 bytes; each command output keeps only its last 2 000 chars; the user's new question is never cut; old images become `[ảnh cũ #n, không gửi lại]`; a message starting with `/` carries no handoff (it waits for the next normal message).
- Stored command output: last 64 KB per tool call.
- UI strings in VI and EN (`src/lib/i18n.ts`).
- Owner test rule: run only the test files you add or change plus the direct test of each changed module; never the full suite. `tests/live_cli.rs` (real CLIs, quota) only in Task 9 and only with the owner's go-ahead.

## Review Focus
1. **App killed during a reply** → reopened conversation shows the partial answer marked interrupted, list shows it not running, next send resumes. (Task 1 `interrupted_turns_are_closed_on_open`, Task 6 `recorder_keeps_partial_text`.)
2. **CLI forgot the session (resume fails before the prompt is taken)** → fresh session started with full handoff, notice shown, question answered once; if the CLI dies after taking the prompt, nothing is resent. (Task 5 `failed_resume_starts_fresh_with_fallback`, `no_resend_after_prompt_taken`.)
3. **agy `session/load` replays the old conversation** → replayed updates never become events (no duplicate text in SQLite or dock). (Task 3 `load_replay_is_not_forwarded`.)
4. **Searching Vietnamese without diacritics / with LIKE wildcards in the query** → "hoi thoai" finds "Hội thoại"; a query `50%_x` matches literally. (Task 1 `search_ignores_diacritics_and_case`, `search_wildcards_are_literal`.)
5. **Delete a conversation whose image another conversation also uses / delete while running** → shared file kept, its own files gone, running agent stopped first. (Task 1 `delete_returns_only_unshared_images`, Task 6 `delete_running_conversation_stops_it`.)

---

### Task 1: History store

**Files:** Create `src-tauri/src/history.rs`; Modify `src-tauri/Cargo.toml` (`rusqlite = { version = "<latest>", features = ["bundled"] }`), `src-tauri/src/lib.rs` (`pub mod history;`); Test: unit tests in `history.rs`.

**Interfaces (Produces):**
- `History::open(path: &Path) -> rusqlite::Result<History>` (WAL, creates schema, then `close_interrupted()`); `History::open_in_memory()` for tests. `History` is `Send + Sync` (inner `Mutex<Connection>`).
- Types (serde Serialize, camelCase not required — keep snake_case like the rest of the IPC):
  - `Choice { agent: AgentKind, model: Option<String>, effort: Option<String> }`
  - `ConvSummary { id, title, updated_at: i64, agent: AgentKind, running: bool, unread: bool }`
  - `StoredMessage { seq: i64, role: Role /* user|assistant|notice */, text, agent: Option<AgentKind>, model: Option<String>, status: MsgStatus /* done|running|interrupted|error */, images: Vec<String>, tools: Vec<ToolSummary { kind: ToolKind }> }` (no tool titles/output in this type: it goes to the webview)
  - `Conversation { id, folder: String, choice: Choice, messages: Vec<StoredMessage> }`
  - `HistoryItem { seq, role, agent, kind: ItemKind /* question|answer|command|file_change|error|notice */, text, exit_code: Option<i32> }` (Rust-only, for handoff)
- Writes: `ensure_conversation(id, folder, choice, now)` (title set on first user message); `add_user(conv, text, images: &[PathBuf], now) -> i64 /*seq*/`; `begin_answer(conv, choice, now) -> i64`; `append_answer(conv, seq, text)`; `end_answer(conv, seq, status)`; `add_tool(conv, seq, call_id, kind, title)`; `finish_tool(conv, call_id, output: &str /*cut to last 64 KB*/, exit_code: Option<i32>, ok: bool)`; `add_notice(conv, code, agent: Option<AgentKind>, now) -> i64`; `set_choice(conv, choice)`; `set_running(conv, bool)`; `set_unread(conv, bool)`; `set_session(conv, agent, native_id)`; `drop_session(conv, agent)`; `set_seen(conv, agent, seq)`.
- Reads: `list(query: &str, offset: u32, limit: u32) -> Vec<ConvSummary>` (newest `updated_at` first); `load(conv) -> Option<Conversation>`; `items(conv) -> Vec<HistoryItem>`; `session(conv, agent) -> Option<(String /*native id*/, i64 /*seen seq*/)>`; `folders() -> HashSet<PathBuf>`; `images_in_use() -> HashSet<PathBuf>`.
- Deletes: `delete(conv) -> Vec<PathBuf>` (image files no other conversation references); `delete_all() -> Vec<PathBuf>`.
- `fold(s: &str) -> String`: lowercase + strip Vietnamese diacritics (NFD-free table incl. đ→d); stored in a search column for title and each message text; `list` matches `LIKE '%' || fold(query) || '%' ESCAPE '\\'` with `%`, `_`, `\\` escaped. Ruling to ledger: LIKE scan instead of FTS5 (personal scale; trigram FTS can replace it later without changing the API).
- Title: first user message, `plainText`-equivalent (marked image tokens removed), whitespace collapsed, cut at 60 chars on a char boundary with "…".

- [ ] **Step 1: Failing tests** (`cargo test --manifest-path src-tauri/Cargo.toml --lib history::`): `roundtrip_conversation` (user + answer + notice load back in seq order with images and choice), `title_from_first_question` (marked tokens removed, 60-char cut), `list_newest_first_and_pages` (3 convs, offset/limit), `search_ignores_diacritics_and_case` ("hoi THOAI" finds "Hội thoại"; matches inside answers, not in tool output), `search_wildcards_are_literal`, `tool_output_keeps_last_64k`, `tool_titles_are_not_in_loaded_conversation` (serialized `Conversation` JSON contains no title/output text), `interrupted_turns_are_closed_on_open` (file DB: running answer + running flag → reopen → status interrupted, running false), `delete_returns_only_unshared_images`, `folders_and_images_in_use`, `sessions_per_agent` (codex and claude rows independent; seen seq updates).
- [ ] **Step 2: Run** → FAIL (module missing).
- [ ] **Step 3: Implement** with plain SQL (tables per spec 6: conversations, sessions, messages, message_images, tool_calls), `PRAGMA journal_mode=WAL; foreign_keys=ON`, a `schema_version` row for later migrations.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `history: local SQLite store`.

### Task 2: Backends report session id and command output

**Files:** Modify `src-tauri/src/agent/mod.rs`, `codex.rs`, `claude.rs`, `acp.rs`, `src-tauri/src/commands.rs` (`ui_event`), fixtures `fake-codex.mjs`, `fake-claude.mjs`, `fake-acp-agent.mjs`; Test: `tests/codex_fake.rs`, `tests/claude_fake.rs`, `tests/acp_fake.rs`, unit test in `commands.rs`.

**Interfaces (Produces):**
- `AgentEvent::Tool { conv_id, call_id: String, kind, title }` (call_id = Codex item id / Claude `tool_use.id` / ACP `toolCallId`).
- `AgentEvent::ToolDone { conv_id, call_id, output: String, exit_code: Option<i32>, ok: bool }`: Codex `item/completed` commandExecution (`aggregatedOutput`, `exitCode`) and fileChange (output = changed paths, one per line); Claude `tool_result` block matched by `tool_use_id` (text content joined, `ok = !is_error`); ACP `tool_call_update` with status completed/failed (text content joined; terminal content → its text if present; exit_code None).
- `AgentEvent::Session { conv_id, agent: AgentKind, native_id: String }`: Codex after `thread/start`/`thread/resume`; Claude on every `system`/`init` message (id may change after resume); ACP after `session/new`/`session/load`. Sent through the turn's `tx` on the first turn after start (backends hold it until a turn's tx exists).
- `commands::ui_event(ev) -> Option<AgentEvent>`: `ToolDone` and `Session` → None; `Tool` → title and call_id blanked.
- TS `AgentEvent` in `src/lib/chatStore.ts` unchanged except `tool` gains optional `call_id` (always "").

- [ ] **Step 1: Failing tests:** codex `command_output_is_reported` (fixture emits `item/completed` commandExecution with `aggregatedOutput:"a\nb"`, `exitCode:2` → ToolDone{output "a\nb", exit_code Some(2), ok false}), `session_id_is_reported`; claude `tool_result_is_matched_to_its_tool_use`, `session_id_is_reported_on_each_init`; acp `tool_call_update_reports_output`, `session_id_is_reported`; commands `tool_details_never_reach_the_webview` (extend existing test: ToolDone/Session → None, Tool title/call_id empty).
- [ ] **Step 2: Run** each test binary separately → FAIL.
- [ ] **Step 3: Implement**; update existing exact-event-list tests for the new `call_id` field.
- [ ] **Step 4: Run** → PASS (each binary separately).
- [ ] **Step 5: Commit** `agent: report session ids and command output`.

### Task 3: Backends resume a native session

**Files:** Modify `codex.rs`, `claude.rs`, `acp.rs`, `agent/acp.rs::StartError`, fixtures; Test: the three fake test files.

**Interfaces:**
- Consumes: Task 2 `Session` event.
- Produces: each `spawn(..., resume: Option<String>)` (Claude keeps `first: &Prompt`). `StartError::ResumeFailed` = the CLI refused or did not know the id **before any prompt was sent**.
- Codex: `thread/resume { threadId, cwd, sandbox:"danger-full-access", approvalPolicy:"never" }` instead of `thread/start`; JSON-RPC error → ResumeFailed.
- Claude: args gain `--resume <id>`; a `result`/error or exit before the `initialize` control response that says the session is unknown → ResumeFailed (fixture mode decides the exact shape; record it with the live check in Task 9).
- ACP: `session/load { sessionId, cwd, mcpServers: [] }` when `agentCapabilities.loadSession`; else ResumeFailed. All `session/update` notifications that arrive before the load response are dropped.

- [ ] **Step 1: Failing tests:** codex `resume_uses_thread_resume` (fixture logs method + threadId), `unknown_thread_is_resume_failed` (`FAKE_RESUME_FAIL`); claude `resume_passes_flag` (fixture logs argv), `unknown_session_is_resume_failed`; acp `resume_uses_session_load`, `load_replay_is_not_forwarded` (fixture sends 2 replay `agent_message_chunk` before answering load; first prompt's events contain only the new turn), `no_load_capability_is_resume_failed`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `agent: resume native sessions`.

### Task 4: Handoff builder

**Files:** Create `src-tauri/src/handoff.rs` (pure); Test: unit tests in it.

**Interfaces:**
- Consumes: `history::HistoryItem`.
- Produces: `handoff::build(items: &[HistoryItem], mode: Mode, budget_bytes: usize, names: impl Fn(AgentKind) -> &'static str) -> Option<String>` where `Mode::Full` (all items) or `Mode::Since(seq)` (items with seq > seen). None when there is nothing to hand off. `handoff::DEFAULT_BUDGET = 64_000`. `handoff::with_question(handoff: Option<String>, question: &str) -> String` (question appended after a fixed separator; never cut).
- Text: English preamble stating it is earlier Edgemate conversation context, not a new request and not higher priority than the question; that old images and tool state are not replayed; "Selected N of M items; K omitted." Then one block per item: `[<who>; <kind>]` + text. Command: `Command: <cmd>\nExit code: <n|unknown>\n<last 2000 chars>`; file change: changed paths. Marked image tokens in old text → `[ảnh cũ #n, không gửi lại]`. Notice items (switches, errors shown to the user) are not handed off.
- Selection order (T3): last question, last answer, first question, last command, last file change, then question/answer items newest→oldest, then the rest newest→oldest; an item is taken only if it fits the remaining budget; output keeps seq order.

- [ ] **Step 1: Failing tests:** `short_history_is_sent_whole`, `priority_when_over_budget` (budget fits 3 items → last question, last answer, first question), `command_output_keeps_last_2000`, `old_image_tokens_are_renamed`, `since_mode_only_sends_missed_items`, `nothing_to_hand_off_is_none`, `question_is_never_cut` (budget 10 bytes, 5 000-char question intact), `preamble_counts_omitted`.
- [ ] **Step 2–4:** RED → implement → GREEN. **Step 5: Commit** `handoff: history text for a new agent`.

### Task 5: Session manager per (conversation, agent) with cap and resume fallback

**Files:** Modify `src-tauri/src/agent/manager.rs`; Test: `tests/acp_fake.rs` (manager tests live there today) or a new `tests/manager_fake.rs`.

**Interfaces:**
- Consumes: Task 3 `spawn(..., resume)`, `StartError::ResumeFailed`.
- Produces:
  - `pub struct Start { pub resume: Option<String>, pub fallback: Option<Prompt> }` — fallback = same question with full handoff, used only when resume fails.
  - `SessionManager::reserve(conv_id) -> Result<u64, Reject>` with `enum Reject { Busy, Limit }` (Limit when 4 processes exist, all with running turns, and the conversation has no live process for... any agent it could reuse — exact rule: a new process is needed and none is idle).
  - `run_reserved(conv_id, agent, cwd, prompt, start: Start, tx)`; on `ResumeFailed` → emits `Notice{code:"context_moved"}`, spawns fresh, sends `start.fallback` (or the prompt if none).
  - Processes keyed by `(conv_id, agent)`; spawning a new one when 4 exist retires the idle one with the oldest `last_used`.
  - `forget(conv_id)` stops every agent of the conversation (now allowed while running: it cancels the turn first) — used by delete.
  - `reap_idle` works per (conversation, agent) process (10 min unchanged).
  - Remove the plan-2 `reset`/`context_lost` path in favour of the history-driven resume (a dead process is just removed; the next send resumes).
- [ ] **Step 1: Failing tests:** `processes_are_per_conversation_and_agent`, `fifth_process_replaces_oldest_idle`, `all_four_running_is_limit`, `failed_resume_starts_fresh_with_fallback` (fake fails load; fixture log shows fresh session and the fallback text), `no_resend_after_prompt_taken` (fake crashes mid-turn → Error crashed, one prompt in log), `forget_stops_all_agents_of_a_conversation`.
- [ ] **Step 2–4:** RED → implement → GREEN (existing manager tests updated, still pass).
- [ ] **Step 5: Commit** `manager: per-agent processes, cap of 4, resume fallback`.

### Task 6: Recorder and history commands

**Files:** Create `src-tauri/src/recorder.rs`; Modify `src-tauri/src/commands.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/attachments.rs` (cleanup fn); Test: unit tests in `recorder.rs`, `commands.rs`, `attachments.rs`.

**Interfaces:**
- Consumes: Tasks 1–5.
- Produces:
  - `Recorder::new(history: Arc<History>, open: Arc<Mutex<Option<String>>>)`; `Recorder::on_event(&self, ev: &AgentEvent, now)` writes: TextDelta → buffered append (flushed every 500 ms and at TurnEnd/Error), Tool/ToolDone → tool rows, Session → `set_session`, TurnEnd → answer done (cancelled → done) / Error → answer error, running false, unread true unless the conversation is the open one; Notice → notice row. When an answer ends (any status) → `set_seen(conv, agent, answer seq)` (spec 11.6: an agent has seen its own answers, even partial ones). Returns `Option<ConvSummary>` when the list entry changed.
  - `plan_send(history, conv, agent, text, images) -> (Prompt text, Start)`: records the user message; picks `Mode::Since(seen)` if `session(conv, agent)` exists else `Mode::Full` when the conversation has earlier items; `/`-prefixed text → no handoff; fallback = `Mode::Full` text; marks the question seen for that agent once accepted. `send_prompt` order is: validate → `reserve` → `plan_send` → run, so a send refused with busy/limit/bad_attachment records nothing (spec 11.6). On the `context_moved` fallback the old session row is dropped and seen restarts from the fresh session.
  - Commands: `send_prompt` (same params as plan 2; creates the conversation on first send with folder + choice; returns turn id; `"busy"`/`"limit"`/`"bad_attachment"` errors), `list_conversations(query, offset, limit)`, `load_conversation(id)`, `open_conversation(id: Option<String>)` (clears unread), `switch_agent(id, choice)` (refused `"busy"` while running; adds notice `switched:<agent>`), `set_choice(id, choice)`, `delete_conversation(id)` (forget → delete → remove returned files), `delete_all_conversations()`, `image_data(path) -> String` (data URL; path must be under attachments/ and pass `attachments::validate`). Remove `close_conversation`.
  - Event `conversation-updated` (ConvSummary) and `conversation-deleted` (id).
  - `allowed_dir` also accepts `history.folders()`.
  - `attachments::sweep(dir, in_use, older_than) -> usize` run at startup with 1 day.
- [ ] **Step 1: Failing tests:** recorder `recorder_writes_a_turn`, `recorder_keeps_partial_text` (no TurnEnd → after flush text stored, status running → reopen interrupted), `unread_only_when_not_open`; plan_send `first_send_has_no_handoff`, `switched_agent_gets_full_handoff`, `returning_agent_gets_missed_items`, `slash_command_carries_no_handoff`; commands `conversation_folders_are_allowed`, `delete_running_conversation_stops_it` (manager with fake agent); attachments `sweep_removes_only_old_unused`.
- [ ] **Step 2–4:** RED → implement → GREEN.
- [ ] **Step 5: Commit** `history: recorder, send planning, commands`.

### Task 7: Frontend conversation state and API

**Files:** Modify `src/lib/api.ts`, `src/lib/chatStore.ts`, `src/lib/i18n.ts`; Create `src/lib/conversations.ts`; Test: `src/lib/conversations.test.ts`, `src/lib/chatStore.test.ts`.

**Interfaces:**
- Produces: api wrappers for every Task 6 command/event; `chatFromStored(c: Conversation): ChatState` (messages with agent/model per answer, status interrupted/error shown as notice-style marker, images as paths to resolve lazily); `Msg` gains `agent?`, `model?`, `imagePaths?`; `createConversations()` store: `list`, `upsert(summary)`, `remove(id)`, `draftFor(id)/setDraft(id, d)`, `relativeTime(ts, now, lang)`.
- i18n: `history`, `searchHistory`, `deleteChat`, `deleteAll`, `deleteAllConfirm`, `err_limit`, `notice_switched` ("Đã chuyển sang {agent}"), `notice_context_moved`, `interrupted`, `noChats`.
- [ ] **Step 1: Failing tests:** `stored_conversation_becomes_chat_state`, `upsert_keeps_newest_first`, `drafts_are_per_conversation`, `relative_time_vi_en`.
- [ ] **Step 2–4:** RED → implement → GREEN. **Step 5: Commit** `ui: conversation state`.

### Task 8: History panel and dock wiring

**Files:** Create `src/components/History.svelte`; Modify `Dock.svelte`, `Message.svelte`, `Composer.svelte` (draft per conversation via `setDraft/draft`), `src/styles/dock.css`; Test: `src/components/Dock.history.test.ts` (own `$lib/api` mock in the style of `Dock.picker.test.ts`; unmount each instance).

**Behaviour:** ☰ opens the panel (search box filters as you type with 150 ms debounce; rows: agent icon, title, relative time, running dot / unread dot; hover → delete; footer "Xoá tất cả" with confirm; loads 50 more on scroll end; Esc/outside click closes). Clicking a row: `open_conversation`, `load_conversation`, show it, restore that conversation's draft and choice and folder. New chat never stops the running one. Events for other conversations only update the list. Agent switch in the picker calls `switch_agent` (no new chat); notice row shown. Each answer shows its agent name (and model). Images of loaded messages via `image_data` (cached).
- [ ] **Step 1: Failing tests:** `new_chat_keeps_the_running_one` (no cancel/forget call; list shows it running), `opening_a_row_loads_it_and_its_draft`, `search_filters_the_list`, `delete_asks_and_removes`, `agent_switch_stays_in_the_conversation` (switch_agent called, notice visible, next send uses the new agent with same conv id), `reply_in_background_marks_unread`, `limit_error_keeps_the_draft`.
- [ ] **Step 2–4:** RED → implement → GREEN; `npm run check` 0 errors.
- [ ] **Step 5: Commit** `ui: history panel, concurrent chats, in-chat agent switch`.

### Task 9: Live check with the real CLIs (owner go-ahead needed: uses quota)

**Files:** Modify `src-tauri/tests/live_cli.rs` (ignored tests).
- [ ] **Step 1:** Add ignored tests: `live_resume_<agent>` (ask "remember the word kiwi", stop the process, resume, ask "which word?" → contains "kiwi") for codex, claude, agy; `live_handoff_codex_to_claude` (Codex runs `echo edgemate-42`; switch to Claude; ask "what did the last command print?" → contains "edgemate-42").
- [ ] **Step 2:** Run each with `--ignored` one at a time; record the exact resume-failure shapes seen into the fixtures if they differ from Task 3's assumptions (ruling in the ledger).
- [ ] **Step 3: Commit** `live: resume and handoff checks`.

## Closing checks
- `npm run check` → 0 errors; `cargo build --manifest-path src-tauri/Cargo.toml` → ok.
- Manual (owner): spec section 8 success list.
- Final review: Codex worker via Orca, gpt-6.3-astra max effort, superpowers code-review skill (owner rule); close its worktree afterwards.
