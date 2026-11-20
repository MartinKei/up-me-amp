#!/usr/bin/env bash
# Phase 3 views and actions: checks without GUI, without global input, and without
# real Amp threads (fake amp, fake open, temp SQLite databases).
# Usage: bash tests/views-noninteractive.sh
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt -p up-me-amp -- --check
cargo clippy --locked -p up-me-amp --all-targets -- -D warnings
cargo clippy --locked -p up-me-amp --all-targets --features test-seam -- -D warnings
cargo test --locked -p up-me-amp
node --test app/web-tests/model.test.mjs
node --check app/web/app.js
cargo build --locked --release -p up-me-amp
# A normal release binary must not contain the test seam.
if strings target/release/up-me-amp | grep -q -e 'test mode ready' -e 'UMA_SHELL_NO_ACTIVATE' -e 'UMA_OPEN_BIN'; then
    printf 'The normal release binary contains the test seam\n' >&2
    exit 1
fi
printf 'Views checks passed; release binary has no test seam\n'
