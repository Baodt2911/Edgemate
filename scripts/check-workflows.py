#!/usr/bin/env python3
"""Validate .github/workflows/ci.yml and .github/workflows/release.yml against the phase 5 spec."""

import pathlib
import re
import sys
import yaml

ROOT = pathlib.Path(__file__).resolve().parent.parent
CI_PATH = ROOT / ".github" / "workflows" / "ci.yml"
REL_PATH = ROOT / ".github" / "workflows" / "release.yml"

SHA_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+@[0-9a-f]{40}$")
SECRET_RE = re.compile(r"secrets\.([A-Za-z0-9_]+)")


def load_yaml(path: pathlib.Path) -> tuple[dict, str]:
    if not path.is_file():
        raise AssertionError(f"missing workflow file: {path}")
    text = path.read_text(encoding="utf-8")
    data = yaml.safe_load(text)
    if not isinstance(data, dict):
        raise AssertionError(f"{path}: expected mapping")
    return data, text


def check_uses_and_secrets(data: dict, text: str, name: str, allowed: tuple = ("GITHUB_TOKEN",)) -> None:
    for m in SECRET_RE.finditer(text):
        sec = m.group(1)
        assert sec in allowed, f"{name}: forbidden secret secrets.{sec}"

    jobs = data.get("jobs", {})
    for jname, job in jobs.items():
        for step in job.get("steps", []):
            uses = step.get("uses")
            if uses is not None:
                assert SHA_RE.match(uses.strip()), f"{name} job {jname}: uses not pinned to 40-hex SHA: {uses!r}"


STEPS_PATH = ROOT / "scripts" / "ci-steps.sh"
LOCAL_PATH = ROOT / "scripts" / "ci-local.sh"
LINUX_IF = "matrix.os == 'ubuntu-22.04'"
STEP_RUN = re.compile(r"^bash scripts/ci-steps\.sh ([a-z][a-z0-9-]*)$")
# Keys a ci-steps step may have: anything else (env, working-directory, continue-on-error, ...)
# would make CI run the step differently from ci-local.sh.
STEP_KEYS = {"name", "if", "shell", "run"}


def step_lists(steps_text: str) -> tuple[list, list]:
    def words(var: str) -> list:
        m = re.search(rf'^{var}="([a-z0-9 -]*)"$', steps_text, re.M)
        assert m, f"ci-steps.sh lacks {var}"
        return m.group(1).split()

    return words("ALL_STEPS"), words("LINUX_STEPS")


def check_ci(ci_path=CI_PATH, steps_path=STEPS_PATH, local_path=LOCAL_PATH) -> None:
    ci, text = load_yaml(ci_path)
    assert ci.get("permissions") == {"contents": "read"}, f"ci.yml permissions: {ci.get('permissions')}"
    check_uses_and_secrets(ci, text, "ci.yml")

    jobs = ci.get("jobs", {})
    assert len(jobs) == 1, f"ci.yml must have one job, has {list(jobs)}"
    job = next(iter(jobs.values()))
    os_set = set(job.get("strategy", {}).get("matrix", {}).get("os", []))
    assert os_set == {"ubuntu-22.04", "windows-latest", "macos-latest"}, f"CI matrix OSes: {os_set}"

    steps_raw = steps_path.read_bytes()
    assert b"\r" not in steps_raw, "ci-steps.sh must have LF line endings"
    steps_text = steps_raw.decode("utf-8")
    all_steps, linux_steps = step_lists(steps_text)
    for name in all_steps + linux_steps:
        assert re.search(rf"^    {re.escape(name)}\)", steps_text, re.M), f"ci-steps.sh has no case for step {name}"
    assert len(set(all_steps + linux_steps)) == len(all_steps + linux_steps), "ci-steps.sh lists a step twice"

    # ci.yml runs exactly ALL_STEPS on every OS, then LINUX_STEPS on Ubuntu only, one per step, in order.
    ran = []
    for step in job.get("steps", []):
        if "run" not in step:
            continue
        if step.get("name") == "Install Linux dependencies":
            assert step.get("if") == LINUX_IF, "the apt step must be Linux only"
            continue
        extra = set(step) - STEP_KEYS
        assert not extra, f"ci.yml step {step.get('name')!r} has {sorted(extra)}: ci-local.sh would run it differently"
        assert step.get("shell") == "bash", f"ci.yml step {step.get('name')!r} must use shell: bash"
        m = STEP_RUN.match(str(step["run"]).strip())
        assert m, f"ci.yml step {step.get('name')!r} must run one ci-steps.sh step, runs {step['run']!r}"
        ran.append((m.group(1), step.get("if")))
    expected = [(s, None) for s in all_steps] + [(s, LINUX_IF) for s in linux_steps]
    assert ran == expected, f"ci.yml steps {ran} differ from ci-steps.sh {expected}"

    # The commands themselves.
    for required in ["npm ci", "npm run check", "cargo test --locked", "cargo build --locked", "check-release-version.sh",
                     "npm run test -- --maxWorkers=50%", "npm run test:webkit", "/usr/bin/python3 scripts/check-workflows.py"]:
        assert required in steps_text, f"ci-steps.sh missing required command: {required}"
    assert "npx vitest run" not in steps_text
    for case in ("preview", "approval", "welcome", "list"):
        assert f"focus-{case}" in linux_steps, f"ci-steps.sh missing the {case} focus case"
    # Each focus-<case>[-<width>] step runs exactly that case (at that width).
    for name in linux_steps:
        m = re.fullmatch(r"focus-([a-z]+)(?:-(\d+))?", name)
        if not m:
            continue
        body = re.search(rf"^    {re.escape(name)}\)(.*?);;", steps_text, re.M | re.S).group(1).strip()
        want = (f"EDGE_WIDTH={m.group(2)} " if m.group(2) else "") + f"EDGE_CASE={m.group(1)} npm run test:focus"
        assert body == want, f"ci-steps.sh step {name} runs {body!r}, expected {want!r}"
    assert '"$name" = "live_cli"' in steps_text, "ci-steps.sh must explicitly exclude live_cli from cargo test"
    assert "--test live_cli" not in steps_text, "ci-steps.sh must never run --test live_cli"
    # WebKitGTK and anything run through EDGE_CASE only describe Linux.
    for name in all_steps:
        body = re.search(rf"^    {re.escape(name)}\)(.*?);;", steps_text, re.M | re.S).group(1)
        assert "webkit" not in body.lower() and "EDGE_CASE" not in body, f"WebKitGTK step {name} must be in LINUX_STEPS"

    # ci-local.sh runs the lists of the tested commit's ci-steps.sh, the Linux one only on Linux.
    local_raw = local_path.read_bytes()
    assert b"\r" not in local_raw, "ci-local.sh must have LF line endings"
    # Indentation does not matter: compare the lines stripped.
    local = "\n".join(line.strip() for line in local_raw.decode("utf-8").splitlines()) + "\n"
    for needed in ['bash "$WT/scripts/ci-steps.sh" --list', 'bash "$WT/scripts/ci-steps.sh" $all_steps',
                   'bash "$WT/scripts/ci-steps.sh" $linux_steps', "SKIPPED (Linux only): %s"]:
        assert needed in local, f"ci-local.sh lacks {needed!r}"
    gate = 'if [ "$LINUX" = 1 ]; then\n# shellcheck disable=SC2086\nbash "$WT/scripts/ci-steps.sh" $linux_steps'
    common = 'bash "$WT/scripts/ci-steps.sh" $all_steps\n'
    assert gate in local and common in local and local.index(common) < local.index(gate), \
        "ci-local.sh must run ALL_STEPS, then LINUX_STEPS inside the Linux gate"

    qa = (ROOT / "docs/testing/hardware-checklist.md").read_text(encoding="utf-8")
    for runtime in ["WebKitGTK", "WebView2", "WKWebView"]:
        assert any(runtime in line and "NOT RUN" in line for line in qa.splitlines()), f"checklist lacks NOT RUN row for {runtime}"
    assert "SIMULATED PASS" in qa


def check_line_endings() -> None:
    """Bash refuses CRLF scripts on Linux: every tracked shell script and hook is LF."""
    paths = list((ROOT / "scripts").glob("*.sh")) + list((ROOT / ".githooks").glob("*"))
    for path in paths:
        assert b"\r" not in path.read_bytes(), f"{path.relative_to(ROOT)} has CRLF line endings"


def check_release() -> None:
    rel, text = load_yaml(REL_PATH)
    # The release also signs the updater packages (the key never reaches ci.yml).
    check_uses_and_secrets(rel, text, "release.yml", ("GITHUB_TOKEN", "TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD"))

    # YAML 1.1 parses bare `on` as boolean True
    triggers = rel.get("on", rel.get(True))
    assert isinstance(triggers, dict), f"release.yml triggers: {triggers!r}"
    assert triggers.get("push", {}).get("tags") == ["v*"], f"push.tags: {triggers.get('push')}"
    assert "workflow_dispatch" in triggers, "release.yml missing workflow_dispatch"
    assert rel.get("permissions") == {"contents": "read"}, f"release.yml top-level permissions: {rel.get('permissions')}"

    jobs = rel.get("jobs", {})
    for j in ("verify", "create-release", "build", "checksums"):
        assert j in jobs, f"release.yml missing job {j}"

    # Only jobs that touch GitHub Releases may have contents: write; verify never does.
    assert jobs["verify"].get("permissions") in (None, {"contents": "read"}), "verify must not have contents: write"
    assert jobs["create-release"].get("permissions") == {"contents": "write"}, "create-release needs contents: write"
    assert jobs["checksums"].get("permissions") == {"contents": "write"}, "checksums needs contents: write"
    assert jobs["build"].get("permissions") in (None, {"contents": "read"}, {"contents": "write"}), "build permissions"

    # workflow_dispatch must never create a Release or run checksums.
    cr_if = str(jobs["create-release"].get("if", ""))
    cs_if = str(jobs["checksums"].get("if", ""))
    assert "push" in cr_if or "workflow_dispatch" in cr_if, f"create-release must be gated off workflow_dispatch: {cr_if!r}"
    assert "push" in cs_if or "workflow_dispatch" in cs_if, f"checksums must be gated off workflow_dispatch: {cs_if!r}"

    build = jobs["build"]
    include = build.get("strategy", {}).get("matrix", {}).get("include", [])
    assert len(include) == 4, f"build matrix must have 4 entries, got {len(include)}"
    args_list = [str(e.get("args", "")) for e in include]
    for expected in ["deb,appimage", "msi,nsis", "--target aarch64-apple-darwin", "--target x86_64-apple-darwin"]:
        assert any(expected in a for a in args_list), f"build matrix missing args containing {expected!r}: {args_list}"
    # macOS: the updater archive comes only from an explicit `app` bundle (a dmg alone has none).
    for e in include:
        if "apple-darwin" in str(e.get("args", "")):
            assert "--bundles app,dmg" in str(e.get("args", "")), f"macOS build must pass --bundles app,dmg: {e}"

    steps = build.get("steps", [])
    tauri_steps = [s for s in steps if "tauri-apps/tauri-action@" in str(s.get("uses", ""))]
    assert len(tauri_steps) == 1, f"expected one tauri-action step in build: {tauri_steps}"
    ts = tauri_steps[0]
    assert ts.get("with", {}).get("retryAttempts") == 3, f"retryAttempts must be 3: {ts.get('with')}"
    assert "release_id" in str(ts.get("with", {}).get("releaseId", "")), "tauri-action must pass releaseId"
    assert "push" in str(ts.get("if", "")), "tauri-action step must only run on push, not workflow_dispatch"

    # Updater: both builds turn on the signed updater artifacts and get the signing key from secrets.
    dry = [s for s in steps if "npx tauri build" in str(s.get("run", ""))]
    assert dry, "workflow_dispatch must have an npx tauri build step"
    release_conf = "--config src-tauri/tauri.release.conf.json"
    assert release_conf in str(ts.get("with", {}).get("args", "")), "tauri-action args must pass " + release_conf
    assert release_conf in str(dry[0].get("run", "")), "the dry-run build must pass " + release_conf
    for step in (ts, dry[0]):
        env = step.get("env", {}) or {}
        for k in ("TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD"):
            assert env.get(k) == "${{ secrets.%s }}" % k, f"{step.get('name')} must take {k} from secrets"

    upload_steps = [s for s in steps if "actions/upload-artifact@" in str(s.get("uses", ""))]
    assert upload_steps, "build must upload artifacts on workflow_dispatch"
    assert any("workflow_dispatch" in str(s.get("if", "")) for s in upload_steps), "upload-artifact must be gated to workflow_dispatch"

    build_runs = "\n".join(str(s.get("run", "")) for s in steps)
    assert "rustup target add x86_64-apple-darwin" in build_runs, "macOS Intel build must add x86_64-apple-darwin target"
    assert "npx tauri build" in build_runs, "workflow_dispatch must run npx tauri build"

    cs_runs = "\n".join(str(s.get("run", "")) for s in jobs["checksums"].get("steps", []))
    assert "SHA256SUMS.txt" in cs_runs and "sha256sum" in cs_runs, "checksums job must generate SHA256SUMS.txt with sha256sum"
    # The checksums job has no checkout, so every gh call must name the repository.
    for line in cs_runs.splitlines():
        if line.strip().startswith("gh release"):
            assert "--repo" in line, f"gh release without --repo in the checksums job: {line.strip()}"
    # latest.json is written by four parallel builds and signed in CI: publish only when every
    # installer entry is there and verifies against the key the app carries.
    after_upload = cs_runs.split("gh release upload", 1)[-1]
    v_at = after_upload.find("scripts/verify-updater-release.py")
    assert 0 <= v_at < after_upload.find("--draft=false"), "checksums job must run verify-updater-release.py before publishing"
    assert "src-tauri/tauri.conf.json" in after_upload, "the verification must use the key in src-tauri/tauri.conf.json"
    cs_steps = jobs["checksums"].get("steps", [])
    assert any("actions/checkout@" in str(st.get("uses", "")) for st in cs_steps), "checksums job needs a checkout for the verifier"
    # Dry runs fail when a build produced no updater signature.
    assert any(".sig" in str(st.get("run", "")) and "workflow_dispatch" in str(st.get("if", "")) for st in steps), "dry run must require updater signatures"
    # The release is published only after every package and SHA256SUMS.txt are on it.
    assert "--draft=false" in cs_runs.split("gh release upload", 1)[-1], "checksums job must publish the release after uploading SHA256SUMS.txt"


def main() -> int:
    check_ci()
    check_line_endings()
    check_release()
    # The release verifier's own tests.
    import subprocess, sys
    for tests in ("test_verify_updater_release.py", "test_check_workflows.py"):
        subprocess.run([sys.executable, "-I", str(ROOT / "scripts" / tests)], check=True)
    print("PASS: ci.yml, ci-steps.sh, ci-local.sh and release.yml validated")
    return 0


if __name__ == "__main__":
    sys.exit(main())
