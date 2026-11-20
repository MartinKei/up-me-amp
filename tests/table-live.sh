#!/usr/bin/env bash
# Live WebKit check of the Threads/Archive table, the shared context menu, and the Fork
# dialog, with fixtures. No global input, no focus (test seam); targeted AX only. It never
# presses Mine/All (the test app shares its WebKit storage with the installed app).
#   UMA_LIVE_GUI=1 bash tests/table-live.sh
set -uo pipefail
if [[ ${UMA_LIVE_GUI:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_GUI=1 (shows a test window without focus)\n'
    exit 77
fi
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
bundle="$scratch/up-me-amp.app"
check="$scratch/table-live"
amp="$scratch/amp"
export UMA_DB="$scratch/cache.db"
# Own bundle identifier: WebKit storage stays apart from the installed app.
test_id=dev.up-me-amp.desktop.table-live-test
ids=(A B C Z N)
cleanup() {
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    sleep 0.5
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$check" "$amp" "$UMA_DB" "$UMA_DB-wal" "$UMA_DB-shm" "$scratch/all.json" "$scratch/active.json" "$scratch/accounts.json" "$scratch/amp.log"
    for k in "${ids[@]}"; do rm -f -- "$scratch/export-$k.json"; done
    rmdir -- "$scratch" 2>/dev/null || true
    rm -rf -- "$HOME/Library/WebKit/$test_id" "$HOME/Library/Caches/$test_id"
}
trap cleanup EXIT INT TERM
fail() { printf 'TABLE FAIL: %s\n' "$*" >&2; exit 1; }

id() { printf 'T-0000000%s-0000-0000-0000-000000000000' "$(printf '%s' "$1" | tr 'ABCZN' '12345')"; }
declare -A day=([A]=05 [B]=04 [C]=03 [Z]=02)
item() { printf '{"id":"%s","title":"Title %s","updated":"2026-01-%sT00:00:00.000Z","tree":"file:///work/repo","messageCount":1}' "$(id "$1")" "$1" "${day[$1]}"; }
export_of() { # thread, state, Amp parent or empty
    local parent=null
    [[ -n ${3:-} ]] && parent="\"$(id "$3")\""
    printf '{"creatorUserID":"u-me","meta":{"lastKnownAgentState":{"state":"%s"}},"messages":[{"meta":{"fromExecutorThreadID":%s}}]}' "$2" "$parent" > "$scratch/export-$1.json"
}
# A (idle) > B (running_tools) > C (idle); Z archived. All created by the current user.
printf '[%s,%s,%s,%s]' "$(item A)" "$(item B)" "$(item C)" "$(item Z)" > "$scratch/all.json"
printf '[%s,%s,%s]' "$(item A)" "$(item B)" "$(item C)" > "$scratch/active.json"
export_of A idle; export_of B running_tools A; export_of C idle B; export_of Z idle
printf '{"accounts":[{"userID":"u-me","active":true}]}' > "$scratch/accounts.json"
{
    printf '#!/bin/sh\nd=%q\nprintf "%%s\\n" "$1 $2 $3" >> "$d/amp.log"\n' "$scratch"
    printf 'case "$1 $2" in\n'
    printf '  "threads new") echo "https://ampcode.com/threads/%s"; exit 0 ;;\n' "$(id N)"
    printf '  "threads continue") echo "first turn done"; exit 0 ;;\nesac\n'
    printf 'case "$*" in\n'
    printf '  "threads list --json --limit 500 --offset 0 --include-archived") cat "$d/all.json" ;;\n'
    printf '  "threads list --json --limit 500 --offset 0") cat "$d/active.json" ;;\n'
    printf '  "account list --json") cat "$d/accounts.json" ;;\n'
    for k in A B C Z; do printf '  "threads export %s") cat "$d/export-%s.json" ;;\n' "$(id "$k")" "$k"; done
    printf '  "threads export %s") cat "$d/export-A.json" ;;\n' "$(id N)"
    printf '  *) echo "fake amp: unexpected $*" >&2; exit 3 ;;\nesac\n'
} > "$amp"
chmod 755 "$amp"
export UMA_AMP_BIN="$amp"

cargo build --locked --release -p uma >/dev/null 2>&1 || fail "cannot build uma"
target/release/uma sync >/dev/null 2>&1 || fail "fixture sync"
cargo build --locked --release -p up-me-amp --features test-seam --target-dir "$PWD/target/test-seam" >/dev/null 2>&1 || fail "cannot build the app"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $test_id" "$bundle/Contents/Info.plist"
cp target/test-seam/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle" >/dev/null 2>&1
/usr/bin/swiftc tests/table-live.swift -o "$check" || fail "cannot compile the AX check"
"$check" "$bundle/Contents/MacOS/up-me-amp"
status=$?
[[ $status == 0 ]] || exit "$status"
grep -q "^threads new" "$scratch/amp.log" || fail "the Fork dialog did not create a thread"
grep -q "^threads continue $(id N)" "$scratch/amp.log" || fail "the Fork first turn did not run"
printf 'Fork from the dialog: amp threads new + first turn on the new thread\n'
printf 'TABLE PASS\n'
