# Settings

| ID | Requirement | Status | Verification |
|---|---|---|---|
| SETTINGS-1 | Settings MUST be a panel inside the dock (back arrow) with three tabs, General, Provider and Shortcuts; changes save immediately, with no Save button. | Pass | `npm run test:webkit` |
| SETTINGS-2 | Only `commit_config` may write the config: save first, then memory, then the `config-updated` event. | Pass | `cargo test --lib config::` |
| SETTINGS-3 | The General tab MUST offer language, default agent, default working folder, dock width, glass opacity, show quota and start at login. | Pass | `src/components/Settings.test.ts` |
| SETTINGS-4 | The Provider tab MUST show version, sign-in state, Sign in / Sign out (with confirmation) and refresh for each CLI. | Pass | `src/components/Settings.test.ts` |
| SETTINGS-5 | Shortcuts: a key other than F1-F24 MUST include Ctrl, Alt or Super; two actions MUST NOT share a key; recording MUST use `e.code`; Esc cancels recording. | Pass | `cargo test --lib commands::` (`set_hotkey_*`), `src/lib/hotkeys.test.ts`, `src/components/HotkeyField.test.ts` |
| SETTINGS-6 | Changing the global hotkey MUST register the new key before releasing the old one. | Pass | `cargo test --lib commands::` |
| SETTINGS-7 | Esc MUST close the topmost layer first (suggestions > key recording > lightbox/confirm > popover > Settings > hide dock). | Pass | `src/lib/escChain.test.ts` |
| SETTINGS-8 | Changing the language MUST apply at once to both the tray menu and the UI. | Pass | `cargo test --test tray_icon`, `src/lib/i18n.test.ts` |
