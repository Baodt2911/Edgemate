# Chat

| ID | Requirement | Status | Verification |
|---|---|---|---|
| CHAT-1 | Sending MUST scroll to the end; if the send is refused, the previous reading position MUST be restored. | Pass | `src/components/Dock.history.test.ts`, `npm run test:webkit` |
| CHAT-2 | While a turn runs, the Send button MUST become a large centred Stop square. | Pass | `EDGE_CASE=stream npm run test:focus` |
| CHAT-13 | Stop MUST stop the turn within 5 seconds and a half-typed draft MUST NOT be lost. | Not run | No automated deadline or draft check yet; `EDGE_CASE=stream` only releases a fake reply |
| CHAT-3 | A message MUST accept at most 10 images of at most 5 MB each; over the limit MUST give a clear error, never silently drop an image. | Pass | `src/lib/attachments.test.ts` |
| CHAT-4 | Typing `/`, `$` or `@` MUST suggest the selected agent's commands, skills and files (including `/resume`). | Pass | `src/lib/autocomplete.test.ts` |
| CHAT-5 | Every answer MUST carry a label with the agent icon and a dim model name. | Pass | `src/components/Message.test.ts` |
| CHAT-6 | Switching agent mid-chat MUST show one thin line "Switched to ..."; consecutive switches MUST collapse into one line. | Pass | `src/lib/chatStore.test.ts`, `npm run test:webkit` (exactly 8 switch lines) |
| CHAT-7 | The agent MUST NOT be switchable while a turn is running; the button is dimmed with a hint. | Pass | `src/components/SwitchAgent.test.ts` |
| CHAT-8 | The context ring MUST show `used/window` for the open (chat, agent); grey when unknown; yellow from 70%, red from 85%. | Pass | `src/lib/quota.test.ts`, `src/components/ContextRing.test.ts` |
| CHAT-9 | The quota ring MUST show the highest effective window of the agent; an expired window MUST NOT colour it; agy reports no quota, so the ring is hidden. | Pass | `src/lib/quota.test.ts`, `src/components/QuotaRing.test.ts` |
| CHAT-10 | Exhausted quota MUST show a dismissible banner and a "Use another agent" button that opens the model picker (not a small menu); choosing MUST NOT send anything. | Pass | `EDGE_CASE=quota npm run test:focus` |
| CHAT-11 | A turn error MUST be shown as a translated string chosen by error code, never the CLI's raw error text. | Pass | `src/lib/chatStore.test.ts` |
| CHAT-12 | A chat of 500 messages MUST still scroll and accept typing smoothly, without losing messages. | Pass | `npm run test:long` |
| CHAT-14 | A running answer MUST show "Working for Ns", counting up once a second only while the dock is visible; a finished answer MUST show "Worked for Ns" (or "Failed after" / "Interrupted after"), kept when the chat is reopened; a chat reopened while its answer still runs counts from the real start. | Pass | `src/lib/turnStatus.test.ts`, `src/components/Message.details.test.ts`, `EDGE_CASE=stream npm run test:focus` |
| CHAT-15 | While running, the answer MUST show what the agent does (Thinking, Running a command, Editing a file, Using a tool or skill by name, or Working) with an animated dot. | Pass | `src/lib/turnStatus.test.ts`, `src/components/Message.details.test.ts`, `EDGE_CASE=stream npm run test:focus` |
| CHAT-16 | The summary of an answer's tool calls MUST be folded by default and open on press to a list of calls (command line, file paths, tool or skill name with its main argument) with a mark for success or failure; pressing a call MUST show the end of its output. | Pass | `src/components/Message.details.test.ts`, `EDGE_CASE=details npm run test:focus` |
| CHAT-17 | The dock MUST receive at most 300 characters of a tool title and the last 8 KB of its output, and MUST NOT receive the agent's session ids; output is shown as the command printed it (it is not redacted), and only after the user opens it. | Pass | `cargo test --lib commands::`, `cargo test --lib history::` |
| CHAT-18 | The working animation SHOULD stop when the system asks for reduced motion. | Not run | CSS only (`prefers-reduced-motion` in `src/styles/dock.css`); no automated check |
| CHAT-19 | Dropping folders or non-image files on the dock MUST add `@path` mentions to the message at the caret (relative to the working folder when inside it, quoted when the path has spaces), at most 20 per drop, and MUST NOT copy or read them; images keep being attached. | Pass | `cargo test --lib attachments::`, `src/lib/mentions.test.ts`, `src/components/Dock.picker.test.ts`, `EDGE_CASE=details npm run test:focus` |
| CHAT-20 | A real drag of a folder from a file manager onto the dock MUST work on Linux, Windows and macOS. | Not run | Only the Rust drop handler is mocked in tests; check by hand (`docs/testing/hardware-checklist.md`) |
