#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SCRIPT="$ROOT/scripts/check-release-version.sh"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/src-tauri/Cargo.toml" | head -1)

# 1. Without a tag: versions match -> exit 0
bash "$SCRIPT"

# 2. With the matching tag -> exit 0
bash "$SCRIPT" "v$VERSION"

# 3. With a mismatched tag -> exit 1 and output mentions the real version
set +e
out=$(bash "$SCRIPT" v99.0.0 2>&1)
rc=$?
set -e
if [ "$rc" -eq 0 ]; then
  echo "FAIL: expected non-zero exit for v99.0.0" >&2
  exit 1
fi
if ! echo "$out" | grep -qF "v$VERSION"; then
  echo "FAIL: expected mismatch output to mention v$VERSION, got: $out" >&2
  exit 1
fi

# 4. Temp copy where Cargo.toml has a different version -> exit 1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/src-tauri"
cp "$ROOT/package.json" "$tmp/package.json"
cp "$ROOT/src-tauri/tauri.conf.json" "$tmp/src-tauri/tauri.conf.json"
sed 's/^version = ".*"/version = "9.9.9"/' "$ROOT/src-tauri/Cargo.toml" > "$tmp/src-tauri/Cargo.toml"

set +e
out2=$(ROOT="$tmp" bash "$SCRIPT" 2>&1)
rc2=$?
set -e
if [ "$rc2" -eq 0 ]; then
  echo "FAIL: expected non-zero exit when Cargo.toml version mismatches" >&2
  exit 1
fi

echo "PASS: check-release-version tests"
