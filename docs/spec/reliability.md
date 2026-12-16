# Reliability

| ID | Requirement | Status | Verification |
|---|---|---|---|
| RELIABILITY-1 | Buttons MUST NOT take the caret on mousedown; before removing or hiding the focused element, focus MUST move to a safe visible element. | Pass | `npm run test:focus`, `src/lib/focus.test.ts` |
| RELIABILITY-2 | The rail and Settings MUST hold focus on a `tabindex="-1"` container, not a button (no focus ring after a mouse click). | Pass | `EDGE_CASE=rail npm run test:focus` |
| RELIABILITY-3 | The document selection MUST NOT be cleared while an input or textarea is focused. | Pass | `src/lib/focus.test.ts` |
| RELIABILITY-4 | Every new overlay MUST have a case in `scripts/webkit-focus.js`. | Not run | Convention only; no inventory check that every overlay has a case (`npm run test:focus` runs the existing ones) |
| RELIABILITY-5 | A dead renderer MUST be reloaded once, then wait for the next show; drafts MUST be restored from Rust RAM; a send MUST NOT be replayed. | Pass | `npm run test:restore`, `cargo test --lib recovery::` |
| RELIABILITY-6 | A stale writer (expired epoch) MUST be rejected when checkpointing a draft. | Pass | `cargo test --lib recovery::`, `src/lib/recovery.test.ts` |
| RELIABILITY-7 | 100 consecutive hide/show/agent/model cycles MUST NOT crash WebKit. | Pass | `npm run test:stress` |
| RELIABILITY-8 | The webview MUST only navigate to the app's own page (debug builds also allow `localhost:1420`). | Pass | `cargo test --lib shell::` |
| RELIABILITY-9 | Assistant markdown MUST be sanitized before it is shown: no script, images, forms, styles or data attributes; links only `http(s)` and `mailto` without a query, opened in the system browser. | Pass | `src/lib/markdown.test.ts` |
| RELIABILITY-10 | The dock webview MUST only get the permissions the page uses: app commands, listening to events, and opening `http(s)`/`mailto`/`tel` links. | Not run | Reviewed in `src-tauri/capabilities/default.json`; checked by hand in `npm run tauri dev` (no automated check) |
| RELIABILITY-11 | Edgemate's data and config folders MUST be private to the user (0700 on Unix; a link or a folder of another user is refused), and files it rewrites MUST go through a new, unpredictable temp file that is never reached through a symlink; stale temp files over an hour old are removed. | Pass | `cargo test --lib private_dir::`, `config::` (folder setup at startup: checked by hand in `npm run tauri dev`) |
| RELIABILITY-12 | `image_data` MUST give the same error for every path outside Edgemate's attachments folder, whether the path exists or not; a dropped image MUST be read without following a symlink (Unix `O_NOFOLLOW`, Windows reparse points refused). | Pass | `cargo test --lib commands::`, `attachments::` (the race itself and the Windows part: Not run) |
