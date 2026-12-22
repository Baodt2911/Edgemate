#!/usr/bin/env bash
# The CI steps, with their commands, in one place. .github/workflows/ci.yml runs each one by name
# (`bash scripts/ci-steps.sh <step>`); scripts/ci-local.sh runs them all for the local OS.
# scripts/check-workflows.py checks that ci.yml runs exactly ALL_STEPS, then LINUX_STEPS on Ubuntu
# only, in this order.
#   bash scripts/ci-steps.sh <step>...   run the steps in order, stop at the first failure
#   bash scripts/ci-steps.sh --list      print ALL_STEPS, and LINUX_STEPS on a second line
set -euo pipefail

ALL_STEPS="versions npm-ci svelte-check frontend-tests rust-tests rust-build"
# WebKitGTK on Xvfb with mocked IPC. It says nothing about WebView2 or WKWebView.
LINUX_STEPS="workflow-checks frontend-build webkit-smoke focus-preview focus-approval focus-welcome focus-welcome-320 focus-install focus-install-320 focus-startfallback focus-list focus-list-320"

run_step() {
  printf '\n==> %s\n' "$1"
  case "$1" in
    versions) bash scripts/check-release-version.sh ;;
    npm-ci) npm ci ;;
    svelte-check) npm run check ;;
    frontend-tests) npm run test -- --maxWorkers=50% ;;
    rust-tests)
      # Build the unit and every integration test binary in one cargo call, in parallel (live_cli is
      # only compiled); one cargo call per suite would compile and link them one after another.
      cargo test --locked --manifest-path src-tauri/Cargo.toml --lib --tests --no-run
      cargo test --locked --manifest-path src-tauri/Cargo.toml --lib
      for f in src-tauri/tests/*.rs; do
        name="$(basename "$f" .rs)"
        if [ "$name" = "live_cli" ]; then
          continue # needs the real CLIs
        fi
        cargo test --locked --manifest-path src-tauri/Cargo.toml --test "$name"
      done
      ;;
    rust-build) cargo build --locked --manifest-path src-tauri/Cargo.toml ;;
    # The system Python: that is where the apt packages of ci.yml put PyYAML, GI and Xlib.
    workflow-checks) /usr/bin/python3 scripts/check-workflows.py ;;
    frontend-build) npm run build ;;
    webkit-smoke) npm run test:webkit ;;
    focus-preview) EDGE_CASE=preview npm run test:focus ;;
    focus-approval) EDGE_CASE=approval npm run test:focus ;;
    focus-welcome) EDGE_CASE=welcome npm run test:focus ;;
    focus-welcome-320) EDGE_WIDTH=320 EDGE_CASE=welcome npm run test:focus ;;
    focus-install) EDGE_CASE=install npm run test:focus ;;
    focus-install-320) EDGE_WIDTH=320 EDGE_CASE=install npm run test:focus ;;
    focus-startfallback) EDGE_CASE=startfallback npm run test:focus ;;
    focus-list) EDGE_CASE=list npm run test:focus ;;
    focus-list-320) EDGE_WIDTH=320 EDGE_CASE=list npm run test:focus ;;
    *) printf 'ci-steps: unknown step %s\n' "$1" >&2; exit 2 ;;
  esac
}

cd "$(dirname "$0")/.."
[ $# -gt 0 ] || { printf 'usage: bash scripts/ci-steps.sh <step>... | --list\n' >&2; exit 2; }
if [ "$1" = "--list" ]; then
  printf '%s\n%s\n' "$ALL_STEPS" "$LINUX_STEPS"
  exit 0
fi
for step in "$@"; do
  run_step "$step"
done
