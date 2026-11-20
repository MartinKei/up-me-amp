#!/usr/bin/env bash
# Live WebKit check of the UI follow-up with fake data: graph row order, sync indicator,
# Mine/All filter, and a window screenshot. No global input, no focus (test seam).
#   UMA_LIVE_GUI=1 bash tests/ui-live.sh [screenshot.png]
set -euo pipefail
if [[ ${UMA_LIVE_GUI:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_GUI=1 (shows a test window)\n'
    exit 77
fi
cd "$(dirname "$0")/.."
shot=${1:-}
scratch=$(cd "$(mktemp -d)" && pwd -P)
bundle="$scratch/up-me-amp.app"
check="$scratch/ui-live"
amp="$scratch/amp"
export UMA_DB="$scratch/cache.db"
# Own bundle identifier: WebKit storage stays apart from the installed app.
test_id=dev.up-me-amp.desktop.ui-live-test
ids=(A B C D F L Z)
cleanup() {
    # Keep the screenshot also when a check failed: it is the evidence.
    if [[ -n $shot && -f "$scratch/window.png" ]]; then cp "$scratch/window.png" "$shot"; fi
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    sleep 0.5
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$check" "$amp" "$UMA_DB" "$UMA_DB-wal" "$UMA_DB-shm" "$scratch/all.json" "$scratch/active.json" "$scratch/accounts.json" "$scratch/slow" "$scratch/window.png"
    for k in "${ids[@]}"; do rm -f -- "$scratch/export-$k.json"; done
    rmdir -- "$scratch" 2>/dev/null || true
    rm -rf -- "$HOME/Library/WebKit/$test_id" "$HOME/Library/Caches/$test_id"
}
trap cleanup EXIT INT TERM

id() { printf 'T-0000000%s-0000-0000-0000-000000000000' "$(printf '%s' "$1" | tr 'ABCDFLZ' '1234567')"; }
# Newest first: A, B, C, then D and F at the same time (tie by ID: D first), then L.
declare -A day=([A]=06 [B]=05 [C]=04 [D]=03 [F]=03 [L]=01 [Z]=02)
declare -A creator=([A]=u-me [B]=u-other [C]=u-me [D]=u-me [F]=u-other [L]=u-me [Z]=u-me)
item() { printf '{"id":"%s","title":"Title %s","updated":"2026-01-%sT00:00:00.000Z","tree":"file:///work/repo","messageCount":1}' "$(id "$1")" "$1" "${day[$1]}"; }
export_of() { # $1 thread, $2 Amp parent or empty
    local parent=null
    [[ -n ${2:-} ]] && parent="\"$(id "$2")\""
    printf '{"creatorUserID":"%s","meta":{"lastKnownAgentState":{"state":"idle"}},"messages":[{"meta":{"fromExecutorThreadID":%s}}]}' "${creator[$1]}" "$parent" > "$scratch/export-$1.json"
}
printf '[%s,%s,%s,%s,%s,%s,%s]' "$(item A)" "$(item B)" "$(item C)" "$(item D)" "$(item F)" "$(item L)" "$(item Z)" > "$scratch/all.json"
printf '[%s,%s,%s,%s,%s,%s]' "$(item A)" "$(item B)" "$(item C)" "$(item D)" "$(item F)" "$(item L)" > "$scratch/active.json"
export_of A; export_of B A; export_of C; export_of D A; export_of F A; export_of L; export_of Z
printf '{"accounts":[{"userID":"u-me","email":"fake@example.invalid","active":true}]}' > "$scratch/accounts.json"
{
    printf '#!/bin/sh\nd=%q\ncase "$*" in\n' "$scratch"
    # A file "slow" makes the next sync slow, so the indicator can be observed.
    printf '  "threads list --json --limit 500 --offset 0 --include-archived") [ -f "$d/slow" ] && sleep 3; cat "$d/all.json" ;;\n'
    printf '  "threads list --json --limit 500 --offset 0") cat "$d/active.json" ;;\n'
    printf '  "account list --json") cat "$d/accounts.json" ;;\n'
    for k in "${ids[@]}"; do printf '  "threads export %s") cat "$d/export-%s.json" ;;\n' "$(id "$k")" "$k"; done
    printf '  *) echo "fake amp: unexpected $*" >&2; exit 3 ;;\nesac\n'
} > "$amp"
chmod 755 "$amp"

cargo build --locked --release -p uma
UMA_AMP_BIN="$amp" target/release/uma sync
sqlite3 "$UMA_DB" "INSERT INTO links (from_id, to_id, kind, source, created_at) VALUES
  ('$(id A)', '$(id C)', 'fork', 'local', '1'),
  ('$(id A)', '$(id D)', 'fork', 'local', '2'),
  ('$(id C)', '$(id F)', 'fork', 'local', '3');"

cargo build --locked --release -p up-me-amp --features test-seam --target-dir "$PWD/target/test-seam"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $test_id" "$bundle/Contents/Info.plist"
cp target/test-seam/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle"
/usr/bin/swiftc tests/ui-live.swift -o "$check"
UMA_AMP_BIN="$amp" "$check" "$bundle/Contents/MacOS/up-me-amp" "$scratch"
[[ -n $shot ]] && printf 'Screenshot (fake data): %s\n' "$shot"
printf 'UI live test passed\n'
