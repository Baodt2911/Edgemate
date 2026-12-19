<!--
Title: <area>: <what changes, in plain words>, as in the commit log (for example "dock: a new chat starts on an installed agent").
One concern per PR. Code, comments, docs and commit messages in English.
-->

Fixes #

## What changed

<!-- What the user sees or what the code now does. Name the main files. -->

## Why

<!-- The problem, if the linked issue does not explain it. Decisions you made and alternatives you rejected. -->

## How it was tested

- Local CI (`bash scripts/ci-local.sh`) on the pushed commit: <!-- paste the last line, "ci-local: all steps passed on <sha>" -->
- Ran on: <!-- Linux X11 / Linux Wayland / Windows / macOS; and whether the WebKitGTK steps ran (Linux only) -->
- New or changed tests: <!-- name them; say which fail on the old code -->
- Manual check: <!-- what you did in `npm run tauri dev`, if anything -->

## Screenshots

<!-- For UI changes: before and after, at 320 px width too if layout changed. Delete this section otherwise. -->

## Checklist

- [ ] `scripts/ci-local.sh` ended with `ci-local: all steps passed on <sha>` for the exact commit pushed.
- [ ] New tests fail on the old code and pass on this branch.
- [ ] Behaviour changed: its row in `docs/spec/` is updated in the same commit.
- [ ] New UI strings have both `vi` and `en` in `src/lib/i18n.ts`.
- [ ] New Tauri command: registered in `generate_handler!` (`lib.rs`), wrapped in `src/lib/api.ts`, and added to every `vi.mock("$lib/api")` in `src/components/Dock.*.test.ts`.
- [ ] Focus or overlay change: follows the focus rules in `CLAUDE.md`; a new overlay has a case in `scripts/webkit-focus.js`.
- [ ] Platform-specific code (`dock/linux.rs`, `windows.rs`, `macos.rs`): CI is green on all three OSes.
- [ ] A CI command changed: it is in `scripts/ci-steps.sh`, and `ci.yml` runs the step by name (`npm run test:workflows` checks it).
- [ ] Not applicable items are ticked or removed, not left blank.
