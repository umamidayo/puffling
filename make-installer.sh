#!/usr/bin/env bash
# Builds Puffling-Setup.exe into the folder given, or the Downloads folder.
# The static C runtime means the app needs nothing else installed.
set -euo pipefail
cd "$(dirname "$0")"
out="${1:-$USERPROFILE/Downloads}/Puffling-Setup.exe"
RUSTFLAGS="-C target-feature=+crt-static" cargo build --release -p kanban --target-dir target/installer
target/installer/release/kanban.exe make-installer "$out"
ls -l "$out"
