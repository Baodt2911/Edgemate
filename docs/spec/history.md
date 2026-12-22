# History

| ID | Requirement | Status | Verification |
|---|---|---|---|
| HISTORY-1 | Conversations MUST be stored in SQLite (`history.sqlite`), written by Rust; the webview MUST NOT write to it directly. | Pass | `cargo test --lib history::`, `recorder::` |
| HISTORY-2 | The list MUST group by day, filter by agent with chips that never wrap at 320 px, and show a recent-chats row. | Pass | `src/lib/conversations.test.ts`, `EDGE_CASE=list npm run test:focus`, `EDGE_WIDTH=320 npm run test:webkit` |
| HISTORY-3 | Reopening a chat MUST show all messages and allow a follow-up; a follow-up with a different agent MUST carry the earlier context (handoff) of at most 16k tokens / 64 KB, with command output cut to 2,000 characters; text of earlier items MUST NOT be able to imitate the handoff's own markers (headers, end marker). | Pass | `cargo test --lib handoff::` |
| HISTORY-4 | `/resume` MUST let the user pick and continue an earlier session of the selected agent. | Not run | `src/lib/autocomplete.test.ts` only checks that `/resume` is listed; selecting and continuing a session is not tested |
| HISTORY-5 | Deleting a chat MUST remove it from SQLite and it MUST NOT come back after renderer recovery. | Pass | `cargo test --lib history::`, `recovery::` |
| HISTORY-6 | A long list MUST load more on scroll (`hasMore`) without freezing the UI. | Pass | `src/components/History.test.ts` |
| HISTORY-7 | A double-click on the chat title in the header (or Enter on it) MUST edit the name in place: Enter, leaving the field or hiding the dock saves, Esc does not and MUST NOT hide the dock. A typed name is one line of at most 60 characters, MUST be found by the history search, MUST NOT be replaced by a later question and MUST NOT change the chat's place in the list; an empty name brings back the automatic title. A chat with no message yet cannot be renamed. An entry read before a rename MUST NOT bring the old name back. | Pass | `cargo test --lib history::`, `src/lib/conversations.test.ts`, `src/components/Dock.history.test.ts`, `EDGE_CASE=rename npm run test:focus` |
| HISTORY-8 | The list entry of a chat whose answer is running, including one the agent started by itself, MUST say so from its start to its end, and the dock MUST be told when it changes. | Pass | `cargo test --lib recorder::`, `history::` (telling the dock of a self-started answer: no automated check) |
