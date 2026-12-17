# Edgemate product specification

This is the project's own specification: what Edgemate MUST do, how far it has got, and how each point is verified. It is tracked in git and is the source of truth for current behaviour. It is not the same as the superpowers specs and plans, which are local working files in `.superpowers/` and are never committed.

## How to use it

- Read by area: one file per area (`dock.md` for the dock window, and so on).
- Change behaviour, change its row **in the same commit**. The spec describes the present: no history, no plan or phase numbers.
- Superpowers specs and plans are only inputs. Do not link to them from here.

## Areas

| File | Area |
|---|---|
| `product.md` | Goals, non-goals, platforms, privacy |
| `dock.md` | The dock window: position, width, collapsed rail, hide/show, global hotkey |
| `chat.md` | The chat: send, stop, images, `/ $ @` suggestions, agent switch, context and quota |
| `agents.md` | Agent CLI connections, permissions, sessions, sign-in, catalog |
| `history.md` | History, reopening, `/resume`, handoff to another agent |
| `settings.md` | Settings and shortcuts |
| `reliability.md` | Stability: WebKit focus rules, renderer recovery, process cleanup |
| `updates.md` | Checking for a newer release, the update bar, installing and restarting |

## Requirement format

Each file is Markdown tables, one requirement per row:

```
| ID | Requirement | Status | Verification |
```

- **ID** is `AREA-N`: `AREA` is the file name in upper case (`DOCK`, `CHAT`, ...), `N` an increasing number. IDs are never reused; when a requirement is dropped, delete the row and leave the number unused.
- **Requirement** is one checkable sentence using **MUST**, **MUST NOT** or **SHOULD** (wanted, does not block a release). One idea per row; put concrete numbers (px, seconds, limits) in the sentence.
- **Status** is one of:
  - `Pass`: covered by an automated check, or really run by hand on Linux X11, and green.
  - `Not run`: the code exists but has never run on real hardware (Windows, macOS) or cannot be checked automatically yet.
  - `Not built`: required, but the code does not exist yet.
- **Verification** names how to check it: a test command (`npm run test:rail`, `cargo test ... dock::`), a Vitest file, an `EDGE_CASE=...` case, or an entry in `docs/testing/hardware-checklist.md`. Never empty. `cargo` commands run from `src-tauri/` (or add `--manifest-path src-tauri/Cargo.toml`).

`src-tauri/tests/docs.rs` checks this format: every area above has a file, every row has exactly four non-empty fields, IDs match their area and are unique, the requirement uses MUST / MUST NOT / SHOULD, the status is valid, and every file or `EDGE_CASE` named in Verification exists. It does not check that the claim is true; that is review work.
