#!/usr/bin/env bash
# Live WebKit check of the Graph tab with fake data: cards, lanes, links, the shared menu
# and dialog, both themes (pixels), lazy mount. It shows a test window, but it posts no
# global input and takes no focus (test seam). No real Amp, no real threads.
#   UMA_LIVE_GUI=1 bash tests/graph-live.sh
set -euo pipefail
if [[ ${UMA_LIVE_GUI:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_GUI=1 (shows a test window)\n'
    exit 77
fi
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
bundle="$scratch/up-me-amp.app"
check="$scratch/graph-live"
amp="$scratch/amp"
export UMA_DB="$scratch/cache.db"
# Own bundle identifier: WebKit storage stays apart from the installed app.
test_id=dev.up-me-amp.desktop.graph-live-test
fixtures=(all.json active.json)
ids=(A B C D F L Z)
cleanup() {
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    sleep 0.5
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$check" "$amp" "$UMA_DB" "$UMA_DB-wal" "$UMA_DB-shm" "$scratch/window.png"
    for f in "${fixtures[@]}"; do rm -f -- "$scratch/$f"; done
    for k in "${ids[@]}"; do rm -f -- "$scratch/export-$k.json"; done
    rmdir -- "$scratch" 2>/dev/null || true
    rm -rf -- "$HOME/Library/WebKit/$test_id" "$HOME/Library/Caches/$test_id"
}
trap cleanup EXIT INT TERM

id() { printf 'T-0000000%s-0000-0000-0000-000000000000' "$(printf '%s' "$1" | tr 'ABCDFLZ' '1234567')"; }
LONG="Title L is a long thread title that must wrap inside its graph card and stay complete"
item() { # $1 = thread; L gets the long title
    local title="Title $1"
    [[ $1 == L ]] && title=$LONG
    printf '{"id":"%s","title":"%s","updated":"2026-01-01T00:00:00.000Z","tree":"file:///work/repo","messageCount":1}' "$(id "$1")" "$title"
}
export_of() { # $1 = thread, $2 = Amp parent thread or empty
    local parent=null
    [[ -n ${2:-} ]] && parent="\"$(id "$2")\""
    printf '{"meta":{"lastKnownAgentState":{"state":"idle"}},"messages":[{"meta":{"fromExecutorThreadID":%s}}]}' "$parent" > "$scratch/export-$1.json"
}
# Active: A, B (Amp parent A), C, D (Amp parent A), F (Amp parent A), L (no links).
# Archived: Z.
printf '[%s,%s,%s,%s,%s,%s,%s]' "$(item A)" "$(item B)" "$(item C)" "$(item D)" "$(item F)" "$(item L)" "$(item Z)" > "$scratch/all.json"
printf '[%s,%s,%s,%s,%s,%s]' "$(item A)" "$(item B)" "$(item C)" "$(item D)" "$(item F)" "$(item L)" > "$scratch/active.json"
export_of A; export_of B A; export_of C; export_of D A; export_of F A; export_of L; export_of Z
{
    printf '#!/bin/sh\nd=%q\ncase "$*" in\n' "$scratch"
    printf '  "threads list --json --limit 500 --offset 0 --include-archived") cat "$d/all.json" ;;\n'
    printf '  "threads list --json --limit 500 --offset 0") cat "$d/active.json" ;;\n'
    for k in "${ids[@]}"; do printf '  "threads export %s") cat "$d/export-%s.json" ;;\n' "$(id "$k")" "$k"; done
    printf '  *) echo "fake amp: unexpected $*" >&2; exit 3 ;;\nesac\n'
} > "$amp"
chmod 755 "$amp"

cargo build --locked --release -p uma
UMA_AMP_BIN="$amp" target/release/uma sync
# Local links: A->C (local only), A->D (same pair as the Amp parent: both), C->F (a
# second parent for F), and links to an archived (Z) and a missing thread.
sqlite3 "$UMA_DB" "INSERT INTO links (from_id, to_id, kind, source, created_at) VALUES
  ('$(id A)', '$(id C)', 'fork', 'local', '1'),
  ('$(id A)', '$(id D)', 'fork', 'local', '2'),
  ('$(id C)', '$(id F)', 'fork', 'local', '3'),
  ('$(id A)', '$(id Z)', 'fork', 'local', '4'),
  ('$(id Z)', '$(id A)', 'fork', 'local', '5'),
  ('$(id A)', 'T-99999999-0000-0000-0000-000000000000', 'fork', 'local', '6');"

cargo build --locked --release -p up-me-amp --features test-seam --target-dir "$PWD/target/test-seam"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $test_id" "$bundle/Contents/Info.plist"
cp target/test-seam/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle"
/usr/bin/swiftc tests/graph-live.swift -o "$check"
UMA_AMP_BIN="$amp" "$check" "$bundle/Contents/MacOS/up-me-amp" "$scratch/window.png"
printf 'Graph live test passed\n'
