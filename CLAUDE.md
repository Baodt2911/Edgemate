# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Edgemate is a Tauri 2 desktop app: a right-edge chat dock that drives the user's locally installed agent CLIs (`claude`, `codex`, `agy`). Svelte 5 + SvelteKit (static) frontend in `src/`, Rust backend in `src-tauri/`. Linux X11 is the verified platform; Windows and macOS code exists but is only built in CI and was never run on real hardware (see `docs/testing/hardware-checklist.md`).

## Commands

```bash
npm ci
npm run tauri dev          # the app. Vite is fixed to port 1420 and the Rust side only navigates to :1420 in debug builds
npm run build              # static frontend into build/ (the WebKit test scripts load this, rebuild before running them)
npm run check              # svelte-check
npm run test -- path/to/file.test.ts    # Vitest (jsdom); omit the path for all
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib dock::    # Rust, filter by module path
cargo test --locked --manifest-path src-tauri/Cargo.toml --test claude_fake  # integration suites in src-tauri/tests (never live_cli: it needs real CLIs)
npm run test:plans -- ui   # the Linux runner (also: 4, 5, all). See docs/testing/linux-test-runner.md for prerequisites
```

Real-WebKitGTK checks run on Xvfb with a mocked Tauri IPC and AT-SPI (each needs `npm run build` first):

```bash
npm run test:webkit                              # smoke: Settings, 8 replies, popovers, agent/model switches, hide/show
EDGE_CASE=rail npm run test:focus                # one focus/interaction case; cases are listed in docs/testing/linux-test-runner.md
EDGE_WIDTH=320 npm run test:webkit               # check narrow layouts
npm run test:stress | test:restore | test:long   # 100-cycle stress, renderer-loss recovery, 500-message chat
npm run test:resize | test:rail                  # drive the real debug binary under Xvfb (test:rail under metacity)
```

`test:resize` and `test:rail` start `src-tauri/target/debug/edgemate`; the page they load comes from Vite on 1420 for a plain debug build. Build with `npm run build` and `cargo build --features tauri/custom-protocol` to get a self-contained binary that needs no dev server. Cargo builds and `tauri dev` share that same binary path.

## Architecture

**Rust owns state; the page shows what Rust stored.** `commit_config` in `lib.rs` is the only writer of the config (save first, then memory, then the `config-updated` event). Conversation history is SQLite (`history.rs`, written by `recorder.rs`). Commands are registered in one `generate_handler!` list in `lib.rs`; the typed `invoke` wrappers and event listeners live in `src/lib/api.ts`. Adding a command means touching both.

**Agents** (`src-tauri/src/agent/`): `manager.rs` owns live sessions (MAX_LIVE = 4). Each CLI has its own adapter speaking its protocol: `claude.rs` (stream-json over stdio), `codex.rs` (app-server JSON-RPC), `acp.rs` (Antigravity, Agent Client Protocol). Each runs in its agent's permission mode (`launch::spec_for`; Full access by default); in the other modes a permission request waits for the user through `approval::BROKER` (a card in the transcript, answered by `answer_approval`). `catalog.rs` probes models/commands/skills from the CLIs; `launch.rs`/`login_path.rs` find the executables (also from a GUI launch with a minimal PATH); `guard.rs`/`process*.rs` make sure children die with the app. `handoff.rs` replays earlier turns to a different agent when a chat is switched mid-conversation.

**The dock window** (`src-tauri/src/dock/`): a `DockPlatform` trait with a per-OS implementation (`linux.rs` + `x11.rs` struts, `windows.rs` AppBar, `macos.rs` floating panel). Widths are logical px, clamped by `config::clamp_width` (320 px to half the screen). A collapsed "rail" is 52 px, tracked by `dock::COLLAPSED` and never touches the saved width; only the collapsed path may use widths below 320 (`physical_width`). Things that bit before: on Linux the window manager reads min-size hints asynchronously, so `linux.rs` keeps the minimum constant at the rail width; the window must get its size before `win.show()` or a changed width flashes at the old size; hiding the dock resets the collapsed state so each show opens whole.

**Frontend** (`src/components/Dock.svelte` is the one big component; `src/lib/*.ts` holds the pure, separately tested logic): `chatStore.ts` (events to transcript; `collapseSwitchNotices` is display-only), `picker.ts`, `quota.ts`, `recovery.ts`, `focus*.ts`, `escChain.ts`. Strings are in `lib/i18n.ts` with both `vi` and `en` for every key.

**Renderer crash recovery** (`src-tauri/src/recovery.rs`, `src/lib/recovery.ts`): the page checkpoints drafts to Rust RAM under an epoch lease (stale writers are rejected, deleted chats never come back); a reloaded WebKit view restores from it and must never replay a send. `watch_renderer` in `dock/linux.rs` reloads a dead renderer once and then waits for the next show.

## Focus rules (WebKitGTK crashes in AT-SPI otherwise)

Linux WebKitGTK aborts when focus or a document caret moves at the wrong time (closing History, switching model, previewing an image). The rules the code follows, and new UI must too: buttons never take the caret on mousedown (`installFocusPolicy`); move focus to a safe visible element before removing or hiding the focused one; hold focus on a `tabindex="-1"` container (rail, Settings), not on a button (a button shows a focus ring after a mouse click); never clear the document selection while an input/textarea is focused. Any new overlay needs a case in `scripts/webkit-focus.js` (`npm run test:focus`).

## Testing notes

- Every `src/components/Dock.*.test.ts` mocks `#lib/api` with `vi.mock`, and Vitest throws on any export missing from that mock. A new `api.ts` function must be added to each of those mocks.
- jsdom has no layout or CSS: geometry, visibility and focus-ring behaviour are only verified by the WebKit scripts. Add the check there, and make it fail on the old code first.
- The harness (`scripts/webkit-smoke.js` + `webkit-focus.js`, driven by `webkit-smoke.py`) mocks IPC per command; commands it does not mock fail the strict cases (`actions`, `stream`) by name.
- Tracked documents are in `docs/` (structure and naming rules: `docs/README.md`): `docs/testing/linux-test-runner.md` is the source for case names and what each script covers.

## Pushing

Push only after local CI passes on the exact commit you push. This holds for every push, docs-only ones included. `main` takes no direct pushes: its ruleset requires a pull request and the three CI jobs (`ubuntu-22.04`, `windows-latest`, `macos-latest`) green before a merge, with no bypass.

- Commit, then run `bash scripts/ci-local.sh` (or `bash scripts/ci-local.sh <commit>`; on Windows from Git Bash, since `npm run ci:local` may start WSL's bash, which the script refuses on a Windows drive). It checks out that commit in a fresh worktree next to the main checkout and runs the CI steps there, so uncommitted, untracked or ignored files in your checkout never take part. It must end with `ci-local: all steps passed on <sha>`; anything else is a failure: fix it, commit, rerun. Never push to "let CI check it", never skip a step. Rebasing or amending makes a new commit that needs a new run. A full run takes about as long as CI (10 to 15 minutes; each checkout keeps its own Cargo target dir between runs in `../.edgemate-ci-local/` beside the main checkout, so runs from different worktrees go in parallel; `EDGEMATE_CI_LOCAL_CACHE` moves it).
- A pass is recorded for that commit in the repository (all its worktrees). Once per clone, `bash scripts/ci-local.sh --install-hook` installs `.githooks/pre-push`, which rejects a branch or tag tip that has not passed; an existing `pre-push` hook is kept as `pre-push.local` and still runs, other hooks are untouched. Do not bypass it with `--no-verify`. It is a local safeguard; the ruleset on `main` is the enforcement.
- One exception (the owner's rule): when CI fails only in a Linux-only step (workflow checks, WebKitGTK smoke or focus cases) that local CI cannot run on Windows or macOS, a fix that touches only what that step checks (CSS, Svelte markup, `scripts/webkit-*.js`, the step's test data) may be pushed without a new local run, provided local CI passed on the commit before; CI on GitHub checks it.
- The commands live in one place, `scripts/ci-steps.sh`: `ci.yml` runs its steps by name and `ci-local.sh` runs them all, so a new CI command goes there. `scripts/check-workflows.py` (run in CI, tested by `scripts/test_check_workflows.py`) fails when `ci.yml` runs anything else, another order, another condition, or extra keys such as `env`.
- It covers this OS only. On Linux it runs everything (needs the apt packages of `ci.yml`'s "Install Linux dependencies" step for the system Python, Node 22.22.2+ and stable Rust); on Windows and macOS it skips the workflow checks, the frontend build and the WebKitGTK steps and names them. If the change touches UI, focus or layout and you are not on Linux, say in the PR that those steps were not run locally. Platform code (`dock/windows.rs`, `macos.rs`, `linux.rs`) is only compiled on its own OS: wait for CI on all three before merging.

## Language

The project is open source and written in English: docs, code comments, test names, scripts, commit messages. Only the app's UI strings are bilingual (`vi` and `en` in `src/lib/i18n.ts`).

## Product spec

`docs/spec/` is the tracked product specification (English, one file per area, one requirement per row with ID, status and verification; format in `docs/spec/README.md`). Change behaviour → change its row in the same commit. `src-tauri/tests/docs.rs` checks the format.

## Plans and specs

Superpowers plans and specs are local working files, never committed: write them to `.superpowers/plans/` and `.superpowers/specs/` (git-ignored, with the `sdd/` ledgers), not to `docs/superpowers/` (the default of the skills; this repository overrides it). Names: `YYYY-MM-DD-<topic>-plan.md` and `YYYY-MM-DD-<topic>-design.md`.
