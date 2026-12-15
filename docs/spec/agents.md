# Agents

| ID | Requirement | Status | Verification |
|---|---|---|---|
| AGENTS-1 | Each CLI MUST have its own adapter: Claude (stream-json over stdio), Codex (app-server JSON-RPC), agy (Agent Client Protocol). | Pass | `cargo test --test claude_fake`, `--test codex_fake`, `--test acp_fake` |
| AGENTS-2 | At most 4 sessions MUST be live (`MAX_LIVE`); when full, an idle session MUST be stopped to make room; if all 4 are running the request MUST be refused (Busy) and a running session MUST NOT be stopped. | Pass | `cargo test --lib agent::manager` |
| AGENTS-3 | Child processes MUST die with the app, even if the app is killed. | Pass | `cargo test --test guard` |
| AGENTS-4 | Finding the executables MUST work when launched from a GUI with a minimal PATH. | Pass | `cargo test --lib agent::launch`, `agent::login_path` |
| AGENTS-5 | The catalog of models, commands and skills MUST come from the CLI; a missing CLI MUST show "not installed" with `which <cli>`. | Pass | `cargo test --lib agent::catalog`, `cargo test --test catalog_fake` |
| AGENTS-6 | Sign-in MUST run outside `MAX_LIVE`, open only `https` URLs, and MUST NOT send the sign-in URL to the webview. | Pass | `cargo test --lib provider::`, `terminal::` |
| AGENTS-7 | Signing out MUST stop every session of that agent and delete its stored quota. | Pass | `cargo test --lib agent::`, `cargo test --test provider_fake` |
| AGENTS-8 | An `auth_required` error MUST show a Sign in button and MUST NOT resend the question after sign-in. | Pass | `src/components/SignIn.test.ts` |
| AGENTS-9 | A sent turn MUST NOT be resent automatically (lost session, renderer reload, sign-in). | Pass | `cargo test --test claude_fake`, `npm run test:restore` |
