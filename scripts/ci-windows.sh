#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
dist="${1:-dist}"
rm -rf "$dist"
target_dir="$(mktemp -d)"
trap 'rm -rf "$target_dir"' EXIT
CARGO_TARGET_DIR="$target_dir" scripts/windows.sh build
mkdir -p "$dist"
cp "$target_dir"/x86_64-pc-windows-gnu/release/ez-soundboard-*-windows-x86_64-portable.exe \
    "$target_dir"/x86_64-pc-windows-gnu/release/ez-soundboard-*-windows-x86_64.zip \
    LICENSE CREDITS.md "$dist/"
ls -l "$dist"
