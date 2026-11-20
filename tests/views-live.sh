#!/usr/bin/env bash
# Opt-in live UI test for the phase 3 views (selection, Open in Amp, archive, unarchive).
# It shows a test window, but it posts no global input and takes no focus. It uses
# a fake `amp` and a fake `open`: no real thread changes and no real Amp window.
# Run it only in an isolated GUI session:
#   UMA_LIVE_GUI=1 bash tests/views-live.sh
set -euo pipefail
if [[ ${UMA_LIVE_GUI:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_GUI=1 in an isolated GUI session\n'
    exit 77
fi
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
bundle="$scratch/up-me-amp.app"
check="$scratch/views-live"
amp="$scratch/amp"
open_fake="$scratch/open"
export UMA_DB="$scratch/cache.db"
# Own bundle identifier: WebKit storage stays apart from the installed app.
test_id=dev.up-me-amp.desktop.views-live-test
fixtures=(all.json active.json active-archived.json export-a.json export-b.json amp-calls.log open-calls.log)
cleanup() {
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    sleep 0.5
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$check" "$amp" "$open_fake" "$UMA_DB" "$UMA_DB-wal" "$UMA_DB-shm"
    for f in "${fixtures[@]}"; do rm -f -- "$scratch/$f"; done
    rmdir -- "$scratch" 2>/dev/null || true
    rm -rf -- "$HOME/Library/WebKit/$test_id" "$HOME/Library/Caches/$test_id"
}
trap cleanup EXIT INT TERM

A=T-aaaa0001-0000-0000-0000-000000000001
B=T-bbbb0002-0000-0000-0000-000000000002
item() { printf '{"id":"%s","title":"Title %s","updated":"2026-01-01T00:00:00.000Z","tree":"file:///work/repo","messageCount":1}' "$1" "$1"; }
printf '[%s,%s]' "$(item $A)" "$(item $B)" > "$scratch/all.json"
cp "$scratch/all.json" "$scratch/active.json"
printf '[%s]' "$(item $A)" > "$scratch/active-archived.json"
printf '{"meta":{"lastKnownAgentState":{"state":"idle"}},"messages":[]}' > "$scratch/export-a.json"
printf '{"meta":{"lastKnownAgentState":{"state":"idle"}},"messages":[{"meta":{"fromExecutorThreadID":"%s"}}]}' "$A" > "$scratch/export-b.json"
cat > "$amp" <<EOF
#!/bin/sh
d='$scratch'
printf '%s\n' "\$*" >> "\$d/amp-calls.log"
case "\$*" in
  "threads list --json --limit 500 --offset 0 --include-archived") cat "\$d/all.json" ;;
  "threads list --json --limit 500 --offset 0") cat "\$d/active.json" ;;
  "threads export $A") cat "\$d/export-a.json" ;;
  "threads export $B") cat "\$d/export-b.json" ;;
  "threads archive $B") cp "\$d/active-archived.json" "\$d/active.json" ;;
  "threads archive --unarchive $B") cp "\$d/all.json" "\$d/active.json" ;;
  *) echo "fake amp: unexpected \$*" >&2; exit 3 ;;
esac
EOF
printf '#!/bin/sh\nprintf "%%s\\n" "$*" >> %q/open-calls.log\n' "$scratch" > "$open_fake"
chmod 755 "$amp" "$open_fake"

cargo build --locked --release -p uma
UMA_AMP_BIN="$amp" target/release/uma sync
cargo build --locked --release -p up-me-amp --features test-seam --target-dir "$PWD/target/test-seam"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $test_id" "$bundle/Contents/Info.plist"
cp target/test-seam/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle"
/usr/bin/swiftc tests/views-live.swift -o "$check"
UMA_AMP_BIN="$amp" UMA_OPEN_BIN="$open_fake" "$check" "$bundle/Contents/MacOS/up-me-amp" "$scratch" "$B"
printf 'Views live test passed\n'
