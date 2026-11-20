#!/usr/bin/env bash
# Desktop shell checks that post no global input and do not take the focus.
# Usage: bash tests/desktop-shell-noninteractive.sh [close-cycles]
set -euo pipefail
cd "$(dirname "$0")/.."
cycles=${1:-50}
cargo fmt -p up-me-amp -- --check
cargo clippy --locked --release -p up-me-amp -- -D warnings
cargo clippy --locked --release -p up-me-amp --features test-seam -- -D warnings
cargo build --locked --release -p up-me-amp
# A normal release binary must not contain the test seam.
if strings target/release/up-me-amp | grep -q -e 'test mode ready' -e 'UMA_SHELL_NO_ACTIVATE'; then
    printf 'The normal release binary contains the test seam\n' >&2
    exit 1
fi
printf 'Release binary: no test seam\n'
scratch=$(mktemp -d)
bash tests/desktop-shell-close.sh "$scratch" "$cycles"
