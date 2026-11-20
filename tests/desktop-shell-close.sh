#!/usr/bin/env bash
# Close-path test without global input and without focus changes.
# Usage: bash tests/desktop-shell-close.sh [empty-scratch-dir] [cycles]
# Cleanup stops the test app and deletes only the files that this script creates.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# -ge 1 && -n $1 ]]; then
    [[ -d $1 && -z $(ls -A "$1") ]] || { printf 'Scratch dir must be an existing empty dir: %s\n' "$1" >&2; exit 2; }
    raw=$1
else
    raw=$(mktemp -d)
fi
cycles=${2:-50}
[[ $cycles =~ ^[1-9][0-9]*$ ]] || { printf 'cycles must be a positive integer\n' >&2; exit 2; }
scratch=$(cd "$raw" && pwd -P)
bundle="$scratch/up-me-amp.app"
check="$scratch/close-test"
export UMA_DB="$scratch/not-created.db"
cleanup() {
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        pgrep -f "^$scratch/" >/dev/null 2>&1 || break
        sleep 0.2
    done
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$check" "$UMA_DB"
    rmdir -- "$scratch" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

# The seam exists only with --features test-seam. Build it into its own target dir,
# so the normal target/release binary never contains it.
cargo build --locked --release -p up-me-amp --features test-seam --target-dir "$PWD/target/test-seam"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
cp target/test-seam/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle"
/usr/bin/swiftc tests/desktop-shell-close.swift -o "$check"
"$check" "$bundle/Contents/MacOS/up-me-amp" "$cycles"
[[ ! -e "$UMA_DB" ]]
printf 'Close test passed: %s cycles\n' "$cycles"
