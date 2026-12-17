# Updates

Edgemate looks for a newer release on GitHub (`latest.json` of the latest release) and, when the user asks, installs it and restarts.

| ID | Requirement | Status | Verification |
|---|---|---|---|
| UPDATES-1 | The app MUST check for a newer release 15 s after start and then every 24 h only while "Check for updates automatically" is on (on by default); "Check now" in Settings MUST work with it off and show its own result (up to date, the new version, or could not check). | Pass | `cargo test --lib updater::`, `cargo test --lib config::`, `src/components/Settings.test.ts` |
| UPDATES-2 | A newer version MUST show a bar above the editor and MUST NOT install without a click; × hides it for that version; a failed or same-version check MUST NOT show it. | Pass | `cargo test --lib updater::`, `src/components/UpdateBar.test.ts`, `EDGE_CASE=update npm run test:focus` |
| UPDATES-3 | AppImage, `.deb` (password asked by pkexec), MSI, NSIS and macOS app installs MUST update in-app; any other build MUST offer the release page in the browser instead. | Pass | `cargo test --lib updater::` (`install_kind_follows_the_bundle`) |
| UPDATES-4 | Installing MUST be refused while a turn runs, and MUST happen through the Quit shutdown (agents stopped, the unsaved-answers question included) before the app restarts. | Not run | Install and restart passed by hand on Linux 2026-12-17 (AppImage 0.1.1 → 0.1.2 from a local `latest.json`: the file was replaced and the new copy started); the refusal is only unit-tested (`cargo test --lib agent::manager::`, `any_running`) and the unsaved-answers question was not exercised |
| UPDATES-5 | A package MUST be installed only if its signature matches the public key in `src-tauri/tauri.conf.json`; the page MUST get no updater permission of its own. | Pass | By hand on Linux 2026-12-17: a 0.1.2 AppImage signed with another key was refused ("The update could not be installed"), the file stayed unchanged and 0.1.1 kept running; `git diff src-tauri/capabilities/` empty on this branch |
| UPDATES-6 | A release MUST NOT be published unless every package is signed and `latest.json` lists linux-x86_64, windows-x86_64, darwin-aarch64 and darwin-x86_64. | Pass | `npm run test:workflows` |
