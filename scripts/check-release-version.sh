#!/usr/bin/env bash
set -euo pipefail

ROOT="${ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
TAG="${1:-}"

ROOT="$ROOT" TAG="$TAG" node -e '
const fs = require("fs");
const path = require("path");
const root = process.env.ROOT;
const tag = process.env.TAG;

const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8")).version;
const tauri = JSON.parse(fs.readFileSync(path.join(root, "src-tauri", "tauri.conf.json"), "utf8")).version;
const cargoToml = fs.readFileSync(path.join(root, "src-tauri", "Cargo.toml"), "utf8");
let inPkg = false, cargo = null;
for (const raw of cargoToml.split(/\r?\n/)) {
  const line = raw.trim();
  if (line.startsWith("[")) { inPkg = (line === "[package]"); continue; }
  if (inPkg) {
    const m = /^version\s*=\s*"([^"]+)"/.exec(line);
    if (m) { cargo = m[1]; break; }
  }
}

if (!pkg || !tauri || !cargo || pkg !== tauri || pkg !== cargo) {
  console.error(`Version mismatch: package.json=${pkg} tauri.conf.json=${tauri} Cargo.toml=${cargo}`);
  process.exit(1);
}
if (tag && tag !== `v${pkg}`) {
  console.error(`Tag mismatch: got ${tag}, expected v${pkg}`);
  process.exit(1);
}
console.log(`Versions match: v${pkg}`);
'
