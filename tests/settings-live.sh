#!/usr/bin/env bash
# Live WebKit check of the Settings page with fixtures: defaults, theme (pixels), persistence
# across a restart, the graph under the light theme. No global input, no focus (test seam).
# The test bundle has its own bundle identifier, so WebKit keeps its settings apart from the
# installed app; the cleanup deletes that test storage.
#   UMA_LIVE_GUI=1 bash tests/settings-live.sh
set -uo pipefail
if [[ ${UMA_LIVE_GUI:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_GUI=1 (shows a test window without focus)\n'
    exit 77
fi
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
bundle="$scratch/up-me-amp.app"
check="$scratch/settings-live"
amp="$scratch/amp"
export UMA_DB="$scratch/cache.db"
test_id=dev.up-me-amp.desktop.settings-test
cleanup() {
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    sleep 0.5
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$check" "$amp" "$UMA_DB" "$UMA_DB-wal" "$UMA_DB-shm" "$scratch/window.png"
    rmdir -- "$scratch" 2>/dev/null || true
    rm -rf -- "$HOME/Library/WebKit/$test_id" "$HOME/Library/Caches/$test_id"
}
trap cleanup EXIT INT TERM
fail() { printf 'SETTINGS FAIL: %s\n' "$*" >&2; exit 1; }
A=T-00000001-0000-0000-0000-000000000000
B=T-00000002-0000-0000-0000-000000000000
cat > "$amp" <<EOF
#!/bin/sh
case "\$*" in
  "threads list --json --limit 500 --offset 0 --include-archived"|"threads list --json --limit 500 --offset 0")
    printf '[{"id":"$A","title":"Title A","updated":"2026-01-02T00:00:00.000Z","tree":null,"messageCount":1},{"id":"$B","title":"Title B","updated":"2026-01-01T00:00:00.000Z","tree":null,"messageCount":1}]' ;;
  "threads export $A") printf '{"creatorUserID":"u-me","meta":{"lastKnownAgentState":{"state":"idle"}},"messages":[]}' ;;
  "threads export $B") printf '{"creatorUserID":"u-me","meta":{"lastKnownAgentState":{"state":"idle"}},"messages":[{"meta":{"fromExecutorThreadID":"$A"}}]}' ;;
  "account list --json") printf '{"accounts":[{"userID":"u-me","active":true}]}' ;;
  *) echo "fake amp: unexpected \$*" >&2; exit 3 ;;
esac
EOF
chmod 755 "$amp"
export UMA_AMP_BIN="$amp"
cargo build --locked --release -p uma >/dev/null 2>&1 || fail "cannot build uma"
target/release/uma sync >/dev/null 2>&1 || fail "fixture sync"
cargo build --locked --release -p up-me-amp --features test-seam --target-dir "$PWD/target/test-seam" >/dev/null 2>&1 || fail "cannot build the app"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $test_id" "$bundle/Contents/Info.plist"
rm -rf -- "$HOME/Library/WebKit/$test_id" "$HOME/Library/Caches/$test_id"
cp target/test-seam/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle" >/dev/null 2>&1
/usr/bin/swiftc tests/settings-live.swift -o "$check" || fail "cannot compile the AX check"
"$check" "$bundle/Contents/MacOS/up-me-amp" "$scratch/window.png"
