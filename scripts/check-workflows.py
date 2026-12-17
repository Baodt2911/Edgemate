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


def check_ci() -> None:
    ci, text = load_yaml(CI_PATH)
    assert ci.get("permissions") == {"contents": "read"}, f"ci.yml permissions: {ci.get('permissions')}"
    check_uses_and_secrets(ci, text, "ci.yml")

    jobs = ci.get("jobs", {})
    assert jobs, "ci.yml has no jobs"
    all_runs = []
    os_set = set()
    for job in jobs.values():
        matrix = job.get("strategy", {}).get("matrix", {})
        for entry in matrix.get("os", []) + [x.get("os") for x in matrix.get("include", []) if isinstance(x, dict)]:
            if entry:
                os_set.add(entry)
        for step in job.get("steps", []):
            if "run" in step:
                all_runs.append(step["run"])

    assert {"ubuntu-22.04", "windows-latest", "macos-latest"}.issubset(os_set), f"CI matrix OSes: {os_set}"
    joined = "\n".join(all_runs)
    for required in ["npm ci", "npm run check", "cargo test", "cargo build", "check-release-version.sh"]:
        assert required in joined, f"ci.yml missing required command: {required}"
    assert "npm run test -- --maxWorkers=50%" in joined
    assert "npx vitest run" not in joined
    assert "npm run test:webkit" in joined
    assert "EDGE_CASE=preview" in joined
    assert "live_cli" in joined, "ci.yml must explicitly exclude live_cli from cargo test"
    assert "--test live_cli" not in joined, "ci.yml must never run --test live_cli"
    # The WebKitGTK fixture only describes Linux: no other OS may claim it.
    for job in jobs.values():
        for step in job.get("steps", []):
            if "webkit" in str(step.get("run", "")).lower() or "EDGE_CASE" in str(step.get("run", "")):
                assert "ubuntu" in str(step.get("if", "")), f"WebKitGTK step must be Linux only: {step.get('name')}"
    qa = (ROOT / "docs/testing/hardware-checklist.md").read_text(encoding="utf-8")
    for runtime in ["WebKitGTK", "WebView2", "WKWebView"]:
        assert any(runtime in line and "NOT RUN" in line for line in qa.splitlines()), f"checklist lacks NOT RUN row for {runtime}"
    assert "SIMULATED PASS" in qa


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
    check_release()
    # The release verifier's own tests.
    import subprocess, sys
    subprocess.run([sys.executable, "-I", str(ROOT / "scripts" / "test_verify_updater_release.py")], check=True)
    print("PASS: ci.yml and release.yml validated")
    return 0


if __name__ == "__main__":
    sys.exit(main())
