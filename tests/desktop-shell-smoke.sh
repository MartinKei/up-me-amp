#!/usr/bin/env bash
# Usage: bash tests/desktop-shell-smoke.sh [empty-scratch-dir]
# Without an argument, the script creates its own scratch dir with mktemp.
# Cleanup stops the test app and the test LaunchAgent, and deletes only the files
# that this script creates. Safe to rerun.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# -ge 1 ]]; then
    [[ -d $1 && -z $(ls -A "$1") ]] || { printf 'Scratch dir must be an existing empty dir: %s\n' "$1" >&2; exit 2; }
    raw=$1
else
    raw=$(mktemp -d)
fi
# Canonical path: AppKit reports /private/var, not the /var symlink that mktemp prints.
scratch=$(cd "$raw" && pwd -P)
bundle="$scratch/up-me-amp.app"
verify="$scratch/verify"
label="dev.up-me-amp.desktop.test.$(uuidgen)"
plist="$scratch/$label.plist"
domain="gui/$(id -u)"
service="$domain/$label"
export UMA_DB="$scratch/not-created.db"
loaded=0
cleanup() {
    if [[ $loaded == 1 ]]; then launchctl bootout "$service" >/dev/null 2>&1 || true; fi
    # Stop every test instance, also after a failed step, so a rerun starts clean.
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        pgrep -f "^$scratch/" >/dev/null 2>&1 || break
        sleep 0.2
    done
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -u "$bundle" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$verify" "$plist" "$UMA_DB"
    rmdir -- "$scratch" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

bash app/bundle-macos.sh "$bundle"
# Register the bundle like an install does, so the timed cold start is not the
# first-ever LaunchServices registration of a new path.
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$bundle"
/usr/bin/swiftc tests/desktop-shell.swift -o "$verify"
"$verify" "$bundle" cold
[[ ! -e "$UMA_DB" ]]
bash app/login-plist.sh "$bundle" "$label" > "$plist"
plutil -lint "$plist"
[[ $(plutil -extract RunAtLoad raw "$plist") == true ]]
[[ $(plutil -extract ProgramArguments.0 raw "$plist") == "$bundle/Contents/MacOS/up-me-amp" ]]
[[ $(plutil -extract ProgramArguments.1 raw "$plist") == --background ]]
[[ $(plutil -extract ProcessType raw "$plist") == Interactive ]]
launchctl bootstrap "$domain" "$plist"
loaded=1
"$verify" "$bundle" login
launchctl bootout "$service"
loaded=0
[[ ! -e "$UMA_DB" ]]
printf 'Desktop login plist loaded and stopped in the test GUI domain\n'
