"""check-workflows.py keeps ci.yml, ci-steps.sh and ci-local.sh in step: each mutation must fail, cosmetic edits must pass."""

import importlib.util
import pathlib
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_workflows", HERE / "check-workflows.py")
cw = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cw)

CI = cw.CI_PATH.read_text(encoding="utf-8")
STEPS = cw.STEPS_PATH.read_text(encoding="utf-8")
LOCAL = cw.LOCAL_PATH.read_text(encoding="utf-8")


def run(ci=CI, steps=STEPS, local=LOCAL, newline="\n"):
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        paths = []
        for name, text in (("ci.yml", ci), ("ci-steps.sh", steps), ("ci-local.sh", local)):
            p = d / name
            p.write_bytes(text.replace("\n", newline if name == "ci-steps.sh" else "\n").encode("utf-8"))
            paths.append(p)
        cw.check_ci(*paths)


def once(text, old, new):
    assert text.count(old) >= 1, f"fixture text not found: {old!r}"
    return text.replace(old, new, 1)


class Passes(unittest.TestCase):
    def test_the_repository_as_it_is(self):
        run()

    def test_a_renamed_step_is_only_cosmetic(self):
        run(ci=once(CI, "name: Workflow checks (Linux)", "name: Validate workflows (Linux)"))


class Fails(unittest.TestCase):
    def fails(self, **kw):
        with self.assertRaises(AssertionError):
            run(**kw)

    def test_a_step_ci_yml_skips(self):
        self.fails(ci=once(CI, "        run: bash scripts/ci-steps.sh svelte-check\n", "        run: echo skipped\n"))

    def test_a_step_behind_an_always_false_condition(self):
        self.fails(ci=once(CI, "      - name: Svelte check\n", "      - name: Svelte check\n        if: false\n"))

    def test_a_step_run_twice(self):
        block = "      - name: Install npm dependencies\n        shell: bash\n        run: bash scripts/ci-steps.sh npm-ci\n\n"
        self.fails(ci=once(CI, block, block + block))

    def test_steps_in_another_order(self):
        a = "        run: bash scripts/ci-steps.sh npm-ci\n"
        b = "        run: bash scripts/ci-steps.sh svelte-check\n"
        self.fails(ci=CI.replace(a, "@A@").replace(b, a).replace("@A@", b))

    def test_a_linux_step_on_every_os(self):
        self.fails(ci=once(CI, "        if: matrix.os == 'ubuntu-22.04'\n        shell: bash\n        run: bash scripts/ci-steps.sh webkit-smoke",
                           "        shell: bash\n        run: bash scripts/ci-steps.sh webkit-smoke"))

    def test_a_linux_condition_turned_around(self):
        self.fails(ci=once(CI, "if: matrix.os == 'ubuntu-22.04'\n        shell: bash\n        run: bash scripts/ci-steps.sh focus-welcome",
                           "if: matrix.os != 'ubuntu-22.04'\n        shell: bash\n        run: bash scripts/ci-steps.sh focus-welcome"))

    def test_an_env_only_ci_has(self):
        self.fails(ci=once(CI, "      - name: Rust build\n", "      - name: Rust build\n        env:\n          RUSTFLAGS: -D warnings\n"))

    def test_a_command_outside_ci_steps(self):
        self.fails(ci=once(CI, "run: bash scripts/ci-steps.sh rust-build", "run: bash scripts/ci-steps.sh rust-build && cargo clippy"))

    def test_a_new_step_ci_steps_does_not_list(self):
        self.fails(ci=CI + "\n      - name: Lint\n        shell: bash\n        run: bash scripts/ci-steps.sh lint\n")

    def test_a_listed_step_without_commands(self):
        self.fails(steps=once(STEPS, "    rust-build) ", "    rust-built) "))

    def test_a_dropped_focus_case(self):
        self.fails(steps=once(STEPS, "    focus-welcome) EDGE_CASE=welcome npm run test:focus ;;\n", "    focus-welcome) true ;;\n"))

    def test_webkit_on_every_os(self):
        self.fails(steps=once(STEPS, "    svelte-check) npm run check ;;", "    svelte-check) npm run check && npm run test:webkit ;;"))

    def test_live_cli_no_longer_excluded(self):
        self.fails(steps=once(STEPS, '"$name" = "live_cli"', '"$name" = "none"'))

    def test_crlf_steps(self):
        self.fails(newline="\r\n")

    def test_local_ci_without_the_linux_gate(self):
        self.fails(local=once(LOCAL, 'if [ "$LINUX" = 1 ]; then\n    # shellcheck', 'if true; then\n    # shellcheck'))

    def test_local_ci_that_skips_the_common_steps(self):
        self.fails(local=once(LOCAL, 'bash "$WT/scripts/ci-steps.sh" $all_steps', 'true'))


if __name__ == "__main__":
    unittest.main()
