#!/usr/bin/env bash
# Local CI: runs the CI steps of scripts/ci-steps.sh (the ones .github/workflows/ci.yml runs) for this
# OS on one commit, in a fresh worktree checked out at that commit, so nothing uncommitted, untracked
# or ignored in your checkout takes part. A pass is recorded for that commit, for every worktree of
# the repository; the pre-push hook (.githooks/pre-push) lets out only recorded commits.
#   bash scripts/ci-local.sh [<commit>]   test <commit> (default HEAD)
#   bash scripts/ci-local.sh --install-hook   install the pre-push hook (an existing one is kept and chained)
# The WebKitGTK steps only run on Linux, as in CI; elsewhere they are skipped and named.
set -euo pipefail
# Everything runs inside main, which bash reads whole before starting: editing or checking out
# another version of this file during a run (a long one) cannot change what the run executes.
main() {

  die() { printf '\nci-local: FAILED: %s\n' "$1" >&2; exit 1; }
  need() { command -v "$1" >/dev/null 2>&1 || die "$1 is not on PATH ($2)"; }
  HOOK_MARK="edgemate-ci-local-hook"

  need git "install Git"
  REPO="$(git rev-parse --show-toplevel 2>/dev/null)" || die "run it from inside an Edgemate checkout"
  COMMON="$(cd "$(git rev-parse --git-common-dir)" && pwd)"
  LEDGER="$COMMON/ci-local-passed"
  HOOKS="$(git rev-parse --git-path hooks)" # honours core.hooksPath, shared by all worktrees

  hook_installed() { [ -f "$HOOKS/pre-push" ] && grep -q "$HOOK_MARK" "$HOOKS/pre-push"; }

  if [ "${1:-}" = "--install-hook" ]; then
    [ -f "$REPO/.githooks/pre-push" ] || die "this checkout has no .githooks/pre-push"
    mkdir -p "$HOOKS"
    if [ -f "$HOOKS/pre-push" ] && ! hook_installed; then
      [ ! -e "$HOOKS/pre-push.local" ] || die "$HOOKS has both pre-push and pre-push.local; merge them by hand"
      mv "$HOOKS/pre-push" "$HOOKS/pre-push.local"
      printf 'ci-local: your existing pre-push is now %s/pre-push.local and still runs after the check\n' "$HOOKS"
    fi
    cp "$REPO/.githooks/pre-push" "$HOOKS/pre-push"
    chmod +x "$HOOKS/pre-push"
    printf 'ci-local: pre-push hook installed in %s (other hooks untouched)\n' "$HOOKS"
    printf 'To remove it: rm "%s/pre-push", and rename pre-push.local back if there is one.\n' "$HOOKS"
    exit 0
  fi

  REV="${1:-HEAD}"
  TESTED="$(git rev-parse --verify --quiet "$REV^{commit}")" || die "not a commit: $REV"

  # npm on Windows can start WSL's bash instead of Git Bash: that would test a Linux build of a Windows checkout.
  if [ -r /proc/version ] && grep -qi microsoft /proc/version; then
    case "$(stat -f -c %T "$REPO" 2>/dev/null || true)" in
      v9fs | 9p | drvfs) die "this is WSL bash on a Windows drive; run it from Git Bash: bash scripts/ci-local.sh" ;;
    esac
  fi

  LINUX=0
  [ "$(uname -s)" = "Linux" ] && LINUX=1

  # The tools CI sets up: Node 22, stable Rust; on Linux the apt packages of ci.yml, used through
  # the system Python. Node must also satisfy package.json "engines" (^22.22.2 || ^24.15.0 || >=26).
  need node "Node.js 22"
  need npm "Node.js 22"
  need cargo "Rust stable, https://rustup.rs"
  node_v="$(node -p 'process.versions.node')"
  node_major="${node_v%%.*}"
  node_rest="${node_v#*.}"
  node_minor="${node_rest%%.*}"
  node_patch="${node_rest#*.}"
  node_num=$((node_minor * 1000 + ${node_patch%%[!0-9]*}))
  case "$node_major" in
    22) [ "$node_num" -ge 22002 ] || die "Node.js $node_v found; use 22.22.2 or later (CI uses the latest 22)" ;;
    24) [ "$node_num" -ge 15000 ] || die "Node.js $node_v found; use 24.15.0 or later" ;;
    *) [ "$node_major" -ge 26 ] || die "Node.js $node_v is not supported; use 22.22.2+ (as CI), 24.15+ or 26+" ;;
  esac
  [ "$node_major" = 22 ] || printf 'ci-local: note: Node.js %s here, CI uses 22\n' "$node_v"
  if command -v rustup >/dev/null 2>&1; then
    case "$(rustup show active-toolchain 2>/dev/null)" in
      stable*) ;;
      *) printf 'ci-local: note: the active Rust toolchain is not stable, CI uses stable\n' ;;
    esac
  fi
  if [ "$LINUX" = 1 ]; then
    for tool in xvfb-run Xvfb xauth dbus-run-session; do
      need "$tool" "apt install xvfb xauth dbus-daemon"
    done
    /usr/bin/python3 -c 'import gi, yaml, Xlib; gi.require_version("Gtk", "3.0"); gi.require_version("WebKit2", "4.1"); gi.require_version("Atspi", "2.0")' 2>/dev/null \
      || die "the system Python (/usr/bin/python3) lacks PyGObject, WebKit2 4.1, AT-SPI, Xlib or PyYAML (apt install python3-gi python3-xlib python3-yaml gir1.2-gtk-3.0 gir1.2-webkit2-4.1 gir1.2-atspi-2.0 at-spi2-core)"
  fi

  if [ -n "$(git status --porcelain)" ]; then
    printf 'ci-local: note: uncommitted changes in this checkout are NOT tested, only the commit %s\n' "$TESTED"
  fi

  # A fresh worktree per run, next to the main checkout (not under .git, which tools skip, and on
  # the drive the repository is on), plus a Cargo target dir per checkout kept between its runs, so
  # dependencies are built once per checkout and runs from different worktrees do not wait for each other.
  CACHE="${EDGEMATE_CI_LOCAL_CACHE:-$(dirname "$(dirname "$COMMON")")/.edgemate-ci-local/$(basename "$(dirname "$COMMON")")}"
  mkdir -p "$CACHE"
  # A run that died (killed, out of time) leaves its worktree behind: remove the ones no live run owns.
  for old in "$CACHE"/run-*; do
    [ -d "$old" ] || continue
    kill -0 "${old##*-}" 2>/dev/null && continue
    git -C "$REPO" worktree remove --force "$old" >/dev/null 2>&1 || rm -rf "$old"
  done
  git -C "$REPO" worktree prune >/dev/null 2>&1 || true
  WT="$CACHE/run-$$"
  cleanup() {
    git -C "$REPO" worktree remove --force "$WT" >/dev/null 2>&1 || rm -rf "$WT"
    git -C "$REPO" worktree prune >/dev/null 2>&1 || true
  }
  trap cleanup EXIT
  git worktree add --detach --quiet "$WT" "$TESTED"
  printf 'ci-local: testing %s in %s\n' "$TESTED" "$WT"

  if [ ! -f "$WT/scripts/ci-steps.sh" ]; then
    # A branch from before ci-steps.sh: run today's steps on it, and say so.
    cp "$REPO/scripts/ci-steps.sh" "$WT/scripts/ci-steps.sh"
    printf 'ci-local: note: %s has no scripts/ci-steps.sh; using the one from %s\n' "$TESTED" "$REPO"
  fi

  # Settings left over from a debugging session would change what the checks test.
  unset ROOT EDGE_VITE EDGE_FOCUS_AUDIT EDGE_CASE EDGE_LONG EDGE_RESTORE EDGE_STRESS EDGE_WIDTH EDGE_CAPTURE
  export CI=true
  export CARGO_TARGET_DIR="$CACHE/target-$(basename "$REPO")"

  lists="$(bash "$WT/scripts/ci-steps.sh" --list)"
  all_steps="$(printf '%s\n' "$lists" | sed -n 1p)"
  linux_steps="$(printf '%s\n' "$lists" | sed -n 2p)"
  # shellcheck disable=SC2086 # the step lists are space-separated words
  bash "$WT/scripts/ci-steps.sh" $all_steps
  if [ "$LINUX" = 1 ]; then
    # shellcheck disable=SC2086
    bash "$WT/scripts/ci-steps.sh" $linux_steps
  else
    printf '\nSKIPPED (Linux only): %s\n' "$linux_steps"
  fi

  printf '%s %s\n' "$TESTED" "$(uname -s)" >>"$LEDGER"
  printf '\nci-local: all steps passed on %s\n' "$TESTED"
  if hook_installed; then
    printf 'ci-local: pre-push hook: installed\n'
  else
    printf 'ci-local: pre-push hook: NOT installed, pushes are not checked (bash scripts/ci-local.sh --install-hook)\n'
  fi
}
main "$@"
exit
