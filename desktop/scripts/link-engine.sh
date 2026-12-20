#!/usr/bin/env bash
# Copy a built tomada-mcp into src-tauri/binaries/ under the name Tauri's
# sidecar expects: tomada-mcp-<host target triple>[.exe].
#
#   scripts/link-engine.sh [path/to/tomada-mcp]
#
# Default source: ../target/release/tomada-mcp (the engine built at the repo
# root with `cargo build --release --bin tomada-mcp`). The pinned engine
# commit is in engine-pin.json. Set TARGET_TRIPLE to override the triple.
# The copy is gitignored.
set -euo pipefail

cd "$(dirname "$0")/.."

if [[ -n "${TARGET_TRIPLE:-}" ]]; then
  triple="$TARGET_TRIPLE"
else
  command -v rustc >/dev/null || { echo "rustc not found: install Rust (rustup) first" >&2; exit 1; }
  # Ask the host's own toolchain (src-tauri pins it) for the triple.
  triple="$(cd src-tauri && rustc -vV | sed -n 's/^host: //p')"
fi
[[ -n "$triple" ]] || { echo "couldn't read the host triple from rustc -vV" >&2; exit 1; }

ext=""
[[ "$triple" == *windows* ]] && ext=".exe"

src="${1:-../target/release/tomada-mcp$ext}"
if [[ ! -f "$src" ]]; then
  echo "engine not found: $src" >&2
  echo "build it at the repo root: cargo build --release --bin tomada-mcp" >&2
  exit 1
fi

dest="src-tauri/binaries/tomada-mcp-$triple$ext"
mkdir -p src-tauri/binaries
cp -f "$src" "$dest"
chmod +x "$dest"
echo "linked $src"
echo "    -> $dest"
sed -n 's/.*"engineCommit": *"\([0-9a-f]\{12\}\).*/    this desktop expects engine \1/p' engine-pin.json
