# Hardware test checklist

Items for a tester with real hardware. Each phase 5 task appends `- [ ]` items below.

## Windows

- [ ] `cargo test` (lib + the fake-CLI suites, not `live_cli`) passes on Windows; list any test that needed to be skipped.
- [ ] `edgemate --toggle` with Edgemate not running starts it and shows the dock.

## macOS

- [ ] In the dock, `Cmd+N` starts a new chat and `Cmd+Shift+M` opens the model picker; `Ctrl+A`/`E` move the cursor in the input.
