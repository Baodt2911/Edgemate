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
