#!/usr/bin/env bash
# Linux host runner. Keep selectors explicit so live_cli can never be selected.
set -euo pipefail
cd "$(dirname "$0")/.."
mode=${1:-all}
if [[ $# -gt 1 || ! $mode =~ ^(all|4|5|ui|stress)$ ]]; then
  echo 'Usage: npm run test:plans -- [4|5|ui|stress|all]' >&2
  exit 2
fi
[[ $(uname -s) == Linux ]] || { echo "Use the Linux runner or the native CI matrix." >&2; exit 2; }
export LC_ALL=C.UTF-8
cores=$(nproc)
workers=$((cores / 2))
(( workers > 0 )) || workers=1
(( workers <= 3 )) || workers=3
export CARGO_BUILD_JOBS=$workers RUST_TEST_THREADS=$workers
exec 9>"${XDG_RUNTIME_DIR:-/tmp}/edgemate-tests-$UID.lock"
flock 9
report=$(mktemp -d "${TMPDIR:-/tmp}/edgemate-plans.XXXXXX")
echo "Logs: $report"
echo "Mode $mode, $(git rev-parse --short HEAD), $(uname -sr), $(date -Is)" | tee "$report/summary.txt"
step() {
  local label=$1
  shift
  while :; do
    local available load
    available=$(free -m | awk '/^Mem:/ {print $7}')
    load=$(uptime | awk -F'load average: ' '{print $2}' | cut -d, -f1)
    if (( available >= 6144 )) && awk -v n="$cores" -v l="$load" 'BEGIN {exit !(l+0 < n && l != "")}' &&
       ! ps -eo comm=,args= | grep -E '^(jest|vitest)|^(node|npm|pnpm).*[/ ](jest|vitest)([./ ]|$)' >/dev/null; then
      break
    fi
    echo "Waiting for machine capacity ($available MiB available, load $load / $cores, Jest/Vitest must be idle)"
    sleep 10
  done
  echo "Running $label"
  if "$@" >"$report/$label.log" 2>&1; then
    if grep -q '^test result: ok. 0 passed' "$report/$label.log"; then
      echo "FAIL $label (no tests ran)" | tee -a "$report/summary.txt"
      exit 1
    fi
    echo "PASS $label" | tee -a "$report/summary.txt"
    grep -E 'test result:|Tests +[0-9]+ passed|^PASS:|^WEBKIT PASS|^RESTORE PASS' "$report/$label.log" || true
  else
    echo "FAIL $label" | tee -a "$report/summary.txt"
    tail -45 "$report/$label.log"
    exit 1
  fi
}

if [[ $mode == stress ]]; then
  step frontend-build npm run build
  step counts npm run test:counts
  step stress npm run test:stress
  grep -E '^STRESS|^MEM (startup|end)' "$report/stress.log" | tee -a "$report/summary.txt"
  echo "Stress cycles ran against mock IPC. Real windows, hotkeys and GPU are excluded." | tee -a "$report/summary.txt"
  exit 0
fi

cargo_args=(--locked --manifest-path src-tauri/Cargo.toml)
if [[ $mode != ui ]]; then
  modules=(recovery:: config:: shell:: dock:: terminal:: commands:: agent::catalog:: agent::probe:: agent::manager:: agent::claude::)
  suites=(acp_fake catalog_fake claude_fake codex_fake provider_fake)
  if [[ $mode != 5 ]]; then
    modules+=(context:: quota:: provider:: history:: recorder:: agent::telemetry:: agent::tests agent::codex:: agent::acp::)
  fi
  if [[ $mode != 4 ]]; then
    modules+=(glass:: agent::process:: agent::launch:: agent::guard:: agent::login_path:: attachments::)
    suites=(jsonl "${suites[@]}" spawn_rule portability guard os_config tray_icon versions docs)
    step release-version bash scripts/check-release-version.test.sh
    step workflows python3 scripts/check-workflows.py
    step actionlint actionlint .github/workflows/{ci,release}.yml
  fi
  step rust-modules cargo test "${cargo_args[@]}" --lib -- "${modules[@]}"
  for suite in "${suites[@]}"; do
    step "$suite" cargo test "${cargo_args[@]}" --test "$suite" -- --test-threads=1
  done
  step rust-build cargo build "${cargo_args[@]}"
fi
step dock npm run test -- --maxWorkers=50% src/components/Dock.history.test.ts
step ui npm run test -- --maxWorkers=50% src/components/{ContextRing,Dock.picker,Dock.quota,Dock.settings,HotkeyField,QuotaBanner,QuotaRing,ResizeHandle,Settings,SignIn,SwitchAgent,Welcome}.test.ts src/components/{Picker.install,Settings.focus}.svelte.test.ts src/lib/{browserChrome,dockWidth,escChain,focus,focusReturn,glass,hotkeys,i18n,install,path,picker,quota,recovery,ticker,welcome}.test.ts
step types npm run check
step frontend-build npm run build
step webkit npm run test:webkit
for scenario in saved saved-outside row switch-chat preview actions stream menu quota dismiss tab new list overlays rail rename update details queue slash approval welcome install startfallback; do
  step "history-$scenario" env EDGE_CASE="$scenario" npm run test:focus
done
step renderer npm run test:renderer
step restore npm run test:restore
echo "Local checks passed. Live CLI, real desktop integration, Windows/macOS and release uploads are excluded." | tee -a "$report/summary.txt"
