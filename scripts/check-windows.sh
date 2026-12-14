#!/usr/bin/env bash
# Compile-check the Rust crate for Windows from Linux.
# Exit 0 = compiled, 3 = SKIPPED (no C compiler for the target), other = compile error.
set -e
cd "$(dirname "$0")/.."
rustup target add x86_64-pc-windows-gnu
if ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
  echo "SKIPPED: no C compiler for x86_64-pc-windows-gnu"
  exit 3
fi
cargo check --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-gnu --all-targets
