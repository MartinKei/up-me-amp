#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --locked --quiet
uma="$PWD/target/debug/uma"
# Special characters exercise plist escaping and launchd argument boundaries.
scratch=$(mktemp -d)
work="$scratch/fixture & <test>"
mkdir "$work"
# A LaunchAgent cannot run a binary inside ~/Documents (macOS privacy protection: the
# agent starts but never syncs). Run a copy from the scratch folder instead.
cp "$uma" "$work/uma"
uma="$work/uma"
domain="gui/$(id -u)"
label="dev.up-me-amp.test.$(uuidgen)"
service="$domain/$label"
plist="$work/$label.plist"
export UMA_DB="$work/thread cache.db"
amp="$work/fake amp"
log="$work/sync log.txt"
loaded=0
cleanup() {
    if [[ $loaded == 1 ]]; then launchctl bootout "$service" >/dev/null 2>&1 || true; fi
    rm -rf "$scratch"
}
trap cleanup EXIT

printf 'running_tools\n' > "$work/state"
cat > "$amp" <<'AMP'
#!/bin/sh
set -eu
case "$1 $2" in
    'threads list')
        printf '%s\n' '[{"id":"T-fixture","title":"Fixture","updated":"2026-01-01T00:00:00Z","messageCount":1}]'
        ;;
    'threads export')
        read -r state < "${0%/*}/state"
        printf '{"meta":{"lastKnownAgentState":{"state":"%s"}}}\n' "$state"
        ;;
    *) exit 2 ;;
esac
AMP
chmod 700 "$amp"

"$uma" launchd plist --label "$label" --amp-bin "$amp" --log "$log" --interval 1 > "$plist"
plutil -lint "$plist"
[[ $(plutil -extract Label raw "$plist") == "$label" ]]
[[ $(plutil -extract ProgramArguments.0 raw "$plist") == "$uma" ]]
[[ $(plutil -extract ProgramArguments.1 raw "$plist") == sync ]]
[[ $(plutil -extract ProgramArguments.2 raw "$plist") == --watch ]]
[[ $(plutil -extract ProgramArguments.3 raw "$plist") == --interval ]]
[[ $(plutil -extract ProgramArguments.4 raw "$plist") == 1 ]]
[[ $(plutil -extract EnvironmentVariables.UMA_AMP_BIN raw "$plist") == "$amp" ]]
[[ $(plutil -extract EnvironmentVariables.UMA_DB raw "$plist") == "$UMA_DB" ]]
[[ $(plutil -extract StandardErrorPath raw "$plist") == "$log" ]]
[[ ! -e "$UMA_DB" && ! -e "$log" ]]
if "$uma" launchd plist --amp-bin "$amp" --log "$log" --interval 0 >/dev/null 2>&1; then
    echo 'accepted a zero interval' >&2; exit 1
fi

wait_for() {
    local i
    for ((i=0; i<80; i++)); do
        if "$@"; then return 0; fi
        sleep 0.25
    done
    printf 'Timed out: %s\n' "$1" >&2
    return 1
}
thread_is() {
    "$uma" get T-fixture 2>/dev/null | jq -e --arg state "$1" '.agent_state == $state' >/dev/null
}
stopped() {
    ! launchctl print "$service" >/dev/null 2>&1 && ! kill -0 "$pid" 2>/dev/null
}

# The test starts no app. The agent alone must populate and refresh the database.
launchctl bootstrap "$domain" "$plist"
loaded=1
wait_for thread_is running_tools
printf 'idle\n' > "$work/state.next"
mv "$work/state.next" "$work/state"
wait_for thread_is idle
pid=$(launchctl print "$service" | awk '$1 == "pid" && $2 == "=" { print $3 }')
[[ "$pid" =~ ^[0-9]+$ ]]
kill -0 "$pid"
wait_for grep -Eq 'synced 1 threads, exported 1, 1 events' "$log"
launchctl bootout "$service"
wait_for stopped
loaded=0
printf 'LaunchAgent: plist validated, two sync passes verified without the app, and service stopped\n'
