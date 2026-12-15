# Documentation

What is committed, and where it lives. A document that does not fit one of these places does not belong in the repository.

| Place | What | In git |
|---|---|---|
| `README.md`, `README.vi.md` (repo root) | The product for users: install, shortcuts, limits, privacy, build from source. Same sections in both languages | yes |
| `docs/spec/` | **Đặc tả sản phẩm của dự án** (tiếng Việt): mỗi vùng một file `<vùng>.vi.md`, mỗi yêu cầu một hàng có ID, trạng thái và cách xác minh. Định dạng ở `docs/spec/README.md`. Đây là nguồn sự thật về hành vi; sửa cùng thay đổi code | yes |
| `docs/testing/` | How the project is tested. `linux-test-runner.vi.md`: what each `npm run test:*` script covers, its prerequisites and how to read the result. `hardware-checklist.md`: manual checks on real Linux, Windows and macOS machines, every runtime row **NOT RUN** until someone really ran it (simulated runs are **SIMULATED PASS**) | yes |
| `docs/design/` | Design references. `mockups/`: `dock.html` is the source of truth for the dock layout, `files/` its icons | yes |
| `.superpowers/plans/` | Implementation plans of the superpowers workflow | **no** (git-ignored) |
| `.superpowers/specs/` | Design specs the plans argue from. They are inputs only: what stays true is written into `docs/spec/` | **no** |
| `.superpowers/sdd/`, `.superpowers/brainstorm/` | Execution ledgers and brainstorm scratch files the skills create | **no** |

## Rules

- **Plans and specs are never committed.** They are working files: keep them in `.superpowers/plans/` and `.superpowers/specs/` (the folder is in `.gitignore`), not under `docs/`. When the work is done, what is still true goes into the tracked documents above or into code comments; the plan itself can be deleted. History lives in git.
- **The product spec is tracked, the superpowers spec is not.** `docs/spec/` is the project's own specification and is updated in the same change as the behaviour it states; `.superpowers/specs/` are working designs for one piece of work.
- **Tracked documents describe the present.** Update them in the same change that alters the behaviour they describe (a new test script or case goes into `docs/testing/linux-test-runner.vi.md`). No phase or plan numbers in their names or text.
- **Names** are lower-case kebab-case, describe the content, and carry a language mark only when it is not English: `name.vi.md` for Vietnamese, `name.md` for English. Folders are kebab-case too. `README.md` is the only upper-case name.
- **Plans and specs** (local) are named `YYYY-MM-DD-<topic>-plan.md` (`-plan-<part>.md` when split) and `YYYY-MM-DD-<topic>-design.md`, so they sort by date and a plan sits next to its spec by topic.
- **Not documents**: test logs, benchmark output and screenshots made by test runs are never committed; `docs/screenshot.png` (referenced by the READMEs) is the one product picture.

`src-tauri/tests/docs.rs` checks this structure: no `docs/superpowers`, `.superpowers/` ignored, this file present, `docs/spec/` format (IDs per area, valid status, verification), and every name under `docs/` in the form above.
