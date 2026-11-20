#!/usr/bin/env bash
# Live WebKit check of view activation and focus with fixtures: cold open without stealing
# the focus, first row or card on activation (also the lazy Graph), an empty view, and the
# selection kept or moved to a nearby row on a sync refresh. No global input, no focus
# change of other apps (test seam); AX sets the focus only inside the test window.
#   UMA_LIVE_GUI=1 bash tests/focus-live.sh
set -uo pipefail
if [[ ${UMA_LIVE_GUI:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_GUI=1 (shows a test window without focus)\n'
    exit 77
fi
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
bundle="$scratch/up-me-amp.app"
check="$scratch/focus-live"
amp="$scratch/amp"
export UMA_DB="$scratch/cache.db"
# Own bundle identifier: WebKit storage stays apart from the installed app.
test_id=dev.up-me-amp.desktop.focus-live-test
ids=(A B C D)
cleanup() {
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    sleep 0.5
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$check" "$amp" "$UMA_DB" "$UMA_DB-wal" "$UMA_DB-shm" "$scratch/all.json" "$scratch/active.json"
    for k in "${ids[@]}"; do rm -f -- "$scratch/export-$k.json"; done
    rmdir -- "$scratch" 2>/dev/null || true
    rm -rf -- "$HOME/Library/WebKit/$test_id" "$HOME/Library/Caches/$test_id"
}
trap cleanup EXIT INT TERM
fail() { printf 'FOCUS FAIL: %s\n' "$*" >&2; exit 1; }
id() { printf 'T-0000000%s-0000-0000-0000-000000000000' "$(printf '%s' "$1" | tr 'ABCD' '1234')"; }
day() { printf '%s' "$1" | tr 'ABCD' '4321'; }
item() { printf '{"id":"%s","title":"Title %s","updated":"2026-01-0%sT00:00:00.000Z","tree":null,"messageCount":1}' "$(id "$1")" "$1" "$(day "$1")"; }
# The AX check edits all.json and active.json between syncs (a rename, an archive).
printf '[%s,%s,%s,%s]' "$(item A)" "$(item B)" "$(item C)" "$(item D)" > "$scratch/all.json"
cp "$scratch/all.json" "$scratch/active.json"
for k in "${ids[@]}"; do
    printf '{"creatorUserID":"u-me","meta":{"lastKnownAgentState":{"state":"idle"}},"messages":[]}' > "$scratch/export-$k.json"
done
{
    printf '#!/bin/sh\nd=%q\ncase "$*" in\n' "$scratch"
    printf '  "threads list --json --limit 500 --offset 0 --include-archived") cat "$d/all.json" ;;\n'
    printf '  "threads list --json --limit 500 --offset 0") cat "$d/active.json" ;;\n'
    for k in "${ids[@]}"; do printf '  "threads export %s") cat "$d/export-%s.json" ;;\n' "$(id "$k")" "$k"; done
    printf '  "account list --json") printf %s ;;\n' "'{\"accounts\":[{\"userID\":\"u-me\",\"active\":true}]}'"
    printf '  *) echo "fake amp: unexpected $*" >&2; exit 3 ;;\nesac\n'
} > "$amp"
chmod 755 "$amp"
export UMA_AMP_BIN="$amp"
cargo build --locked --release -p uma >/dev/null 2>&1 || fail "cannot build uma"
cargo build --locked --release -p up-me-amp --features test-seam --target-dir "$PWD/target/test-seam" >/dev/null 2>&1 || fail "cannot build the app"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $test_id" "$bundle/Contents/Info.plist"
cp target/test-seam/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle" >/dev/null 2>&1
/usr/bin/swiftc tests/focus-live.swift -o "$check" || fail "cannot compile the AX check"
# No cache yet: the first snapshot has no rows; the app's own Sync creates the cache.
"$check" "$bundle/Contents/MacOS/up-me-amp" "$scratch" "$PWD/target/release/uma"
