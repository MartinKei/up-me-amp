#!/usr/bin/env bash
# Live check: the production "Open in Amp" route shows the right thread in the real
# Amp desktop app, on a cold start (Amp quit gracefully first) and warm.
# It quits and opens Amp. It writes no thread data: it only lists and exports threads
# into a temp cache. It prints no thread titles or IDs.
# Run it only with the operator's approval:
#   UMA_LIVE_AMP=1 bash tests/amp-open-live.sh
set -euo pipefail
if [[ ${UMA_LIVE_AMP:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_AMP=1 (this quits and opens the Amp desktop app)\n'
    exit 77
fi
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
bundle="$scratch/up-me-amp.app"
check="$scratch/amp-open-live"
export UMA_DB="$scratch/cache.db"
# Own bundle identifier: WebKit storage stays apart from the installed app.
test_id=dev.up-me-amp.desktop.amp-open-live-test
cleanup() {
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    sleep 0.5
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$check" "$UMA_DB" "$UMA_DB-wal" "$UMA_DB-shm"
    rmdir -- "$scratch" 2>/dev/null || true
    rm -rf -- "$HOME/Library/WebKit/$test_id" "$HOME/Library/Caches/$test_id"
}
trap cleanup EXIT INT TERM

cargo build --locked --release -p uma
target/release/uma sync >/dev/null
printf 'Cache: %s threads\n' "$(sqlite3 "$UMA_DB" 'select count(*) from threads')"

# Stop before any quit if an active thread may run inside the desktop app.
for id in $(sqlite3 "$UMA_DB" "select id from threads where archived = 0 and ifnull(agent_state, '') <> 'idle'"); do
    client=$(amp threads export "$id" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).env?.initial?.platform?.clientType ?? "unknown"))')
    if [[ $client != cli ]]; then
        printf 'An active thread runs in client type "%s"; not quitting Amp. Stopped.\n' "$client" >&2
        exit 4
    fi
done
printf 'Active work check: no active desktop-app thread\n'

# Two active threads with distinct, unique titles (kept in memory, never printed).
mapfile -t picks < <(sqlite3 -separator $'\x1f' "$UMA_DB" \
    "select title from threads where archived = 0 and title <> '' and title in
       (select title from threads group by title having count(*) = 1)
     order by updated_at desc limit 2")
[[ ${#picks[@]} == 2 ]] || { printf 'Need two active threads with unique titles\n' >&2; exit 2; }

cargo build --locked --release -p up-me-amp --features test-seam --target-dir "$PWD/target/test-seam"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $test_id" "$bundle/Contents/Info.plist"
cp target/test-seam/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle"
/usr/bin/swiftc tests/amp-open-live.swift -o "$check"
UMA_TITLE_A="${picks[0]}" UMA_TITLE_B="${picks[1]}" "$check" "$bundle/Contents/MacOS/up-me-amp"
printf 'Amp open live check passed\n'
