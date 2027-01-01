#!/bin/sh
# Run from anywhere. Set MORPHEUS_BROWSER=1 for the optional Playwright pass.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
binary="${CARGO_TARGET_DIR:-target}/release/morpheus"
python3 tests/acceptance.py "$binary"
python3 tests/project.py "$binary"
python3 tests/studio.py "$binary"
python3 tests/preview_cache.py
if [ "${MORPHEUS_BROWSER:-0}" = 1 ]; then
    python3 tests/browser.py "$binary"
fi
