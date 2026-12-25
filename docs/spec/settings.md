# Settings

| ID | Requirement | Status | Verification |
|---|---|---|---|
| SETTINGS-1 | Settings MUST be a panel inside the dock (back arrow) with three tabs, General, Provider and Shortcuts; changes save immediately, with no Save button. | Pass | `npm run test:webkit` |
| SETTINGS-2 | `commit_config` MUST be the only writer of the config: save first, then memory, then the `config-updated` event. | Not run | Order lives in `src-tauri/src/lib.rs`; no test asserts the sequence |
| SETTINGS-3 | The General tab MUST offer language, default agent, default working folder, dock width, glass opacity, show quota, notifications (on until the user turns them off), start at login, check for updates automatically and Check now; glass opacity MUST be 70% until the user changes it. | Pass | `src/components/Settings.test.ts`, `cargo test --lib config::` |
| SETTINGS-4 | The Provider tab MUST show version, sign-in state, Sign in / Sign out (with confirmation) and refresh for each CLI. | Pass | `src/components/Settings.test.ts` |
| SETTINGS-5 | Shortcuts: a key other than F1-F24 MUST include Ctrl, Alt or Super; two actions MUST NOT share a key; recording MUST use `e.code`; Esc cancels recording. | Pass | `cargo test --lib commands::` (`set_hotkey_*`), `src/lib/hotkeys.test.ts`, `src/components/HotkeyField.test.ts` |
| SETTINGS-6 | Changing the global hotkey MUST register the new key before releasing the old one. | Pass | `cargo test --lib shell::` |
| SETTINGS-7 | Esc MUST close the topmost layer first (suggestions > key recording > lightbox/confirm > popover > Settings > hide dock). | Pass | `src/lib/escChain.test.ts` |
| SETTINGS-8 | Changing the language MUST apply at once to both the tray menu and the UI. | Pass | `cargo test --test tray_icon`, `src/lib/i18n.test.ts` |
| SETTINGS-9 | Start-at-login MUST be synced from the OS at startup, and if saving the config fails the OS setting MUST be put back. | Pass | `cargo test --lib commands::` (`autostart_*`, `set_autostart_*`) |
| SETTINGS-10 | macOS only: General MUST offer a switch (default on) for moving other windows aside when the dock shows, and while Accessibility permission is missing MUST say so and offer a button that opens the Accessibility pane. | Not run | `src/components/Settings.test.ts` (`macos_push_windows`), `cargo test --lib commands::` (`push_status_*`), `docs/testing/hardware-checklist.md` |
