# Agents

| ID | Requirement | Status | Verification |
|---|---|---|---|
| AGENTS-1 | Each CLI MUST have its own adapter: Claude (stream-json over stdio), Codex (app-server JSON-RPC), agy (Agent Client Protocol). | Pass | `cargo test --test claude_fake`, `--test codex_fake`, `--test acp_fake` |
| AGENTS-2 | At most 4 sessions MUST be live (`MAX_LIVE`); when full, an idle session MUST be stopped to make room; if all 4 are running the request MUST be refused (Busy) and a running session MUST NOT be stopped. | Pass | `cargo test --lib agent::manager` |
| AGENTS-3 | Child processes MUST die with the app, even if the app is killed. | Pass | `cargo test --test guard` |
| AGENTS-4 | Finding the executables MUST work when launched from a GUI with a minimal PATH, and MUST give an absolute path: relative and empty PATH entries are skipped, and agent children and sign-in terminals inherit a PATH without them (never an empty one). On Windows they also get `NoDefaultCurrentDirectoryInExePath=1` and the nested shell by its absolute `%ComSpec%`. | Pass | `cargo test --lib agent::launch`, `agent::process`, `terminal::`, `agent::login_path` (the Windows environment part: Not run, no Windows host) |
| AGENTS-5 | The catalog of models, commands and skills MUST come from the CLI; a missing CLI MUST show "not installed" with `which <cli>`. A catalog probe never gets a prompt and MUST start the CLI without the automatic-permission flags. | Pass | `cargo test --lib agent::catalog`, `agent::launch`, `cargo test --test catalog_fake` |
| AGENTS-6 | Sign-in MUST run outside `MAX_LIVE`, open only `https` URLs, and MUST NOT send the sign-in URL to the webview. | Pass | `cargo test --lib provider::`, `terminal::` |
| AGENTS-7 | Signing out MUST stop every session of that agent and delete its stored quota. | Pass | `cargo test --lib agent::`, `cargo test --test provider_fake` |
| AGENTS-8 | An `auth_required` error MUST show a Sign in button and MUST NOT resend the question after sign-in. | Pass | `src/components/SignIn.test.ts` |
| AGENTS-9 | A sent turn MUST NOT be resent automatically (lost session, renderer reload, sign-in). | Pass | `cargo test --test claude_fake`, `npm run test:restore` |
| AGENTS-10 | Helper processes that belong to no chat folder (the Codex sign-in server) MUST run in a private folder of the user (0700, not a link, owned by the user), never in the shared system temp folder; without one the helper is not started. | Pass | `cargo test --lib private_dir::`, `cargo test --test provider_fake` |
| AGENTS-11 | A finished sign-in or sign-out MUST stop the agent's chats and probes, forget its catalogs and drop its stored quota before reading again; a quota read started under the previous account MUST NOT be stored. A failed sign-out MUST keep everything. | Not run | `cargo test --lib quota::` covers the stale-read guard; the sign-in sequence (`commands::agent_changed`) has no automated check |
| AGENTS-12 | An agy permission request during a turn MUST be answered with a one-time grant when the agent offers one (never a standing grant first). | Pass | `cargo test --lib agent::acp`, `cargo test --test acp_fake` |
