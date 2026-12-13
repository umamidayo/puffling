#!/usr/bin/env bash
# Films the app and remakes the README's GIFs. Needs ffmpeg and Python with Pillow and numpy.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FILM_DIR="${1:-$(mktemp -d)}"
cargo test --release -p kanban --target-dir target/film film:: -- --ignored --test-threads 1
python docs/readme/film.py "$FILM_DIR"
