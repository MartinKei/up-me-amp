#!/usr/bin/env bash
# Live "Open terminal" check in an ISOLATED headless herdr session with a disposable Git
# repository. Never uses the operator's session, never opens a terminal window.
#   UMA_LIVE_HERDR=1 bash tests/terminal-live.sh
# Exit: the test's exit code if it failed; 3 if cleanup could not be verified; else 0.
set -uo pipefail
if [[ ${UMA_LIVE_HERDR:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_HERDR=1 (starts an isolated herdr session)\n'
    exit 77
fi
cd "$(dirname "$0")/.."
command -v herdr >/dev/null 2>&1 || { printf 'skipped: herdr is not installed\n'; exit 77; }
session="uma-iso-$(head -c4 /dev/urandom | od -An -tx1 | tr -d ' \n')"
base=$(cd "$(mktemp -d)" && pwd -P)
log="$base/server.log"
server_pid=""
test_status=1
cleanup_ok=0

finish() {
    herdr --session "$session" server stop >/dev/null 2>&1
    [[ -n $server_pid ]] && wait "$server_pid" 2>/dev/null
    local status
    status=$(herdr --session "$session" status server --json 2>/dev/null | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{try{console.log(JSON.parse(s).status)}catch{console.log("unknown")}})')
    herdr session delete "$session" >/dev/null 2>&1
    local listed
    listed=$(herdr session list 2>/dev/null | grep -c "$session")
    rm -rf -- "$base/src" "$base/plain"
    rm -f -- "$log"
    rmdir -- "$base" 2>/dev/null
    printf 'isolated session %s: status %s, still listed %s; disposable folder removed: %s\n' "$session" "$status" "$listed" "$([[ -e $base ]] && echo no || echo yes)"
    [[ $status == not_running && $listed == 0 && ! -e $base ]] && cleanup_ok=1
    if [[ $test_status != 0 ]]; then printf 'RESULT: test failed (exit %s)\n' "$test_status"; exit "$test_status"; fi
    if [[ $cleanup_ok != 1 ]]; then printf 'RESULT: test passed, cleanup NOT verified (exit 3)\n'; exit 3; fi
    printf 'RESULT: test passed and cleanup verified (exit 0)\n'
    exit 0
}
trap finish EXIT
trap 'exit 130' INT TERM

# Disposable repository: src/myrepo with a committed subfolder, and a plain folder.
mkdir -p "$base/src" "$base/plain"
git -C "$base/src" init -q myrepo
mkdir -p "$base/src/myrepo/sub" && printf 'a\n' > "$base/src/myrepo/sub/a.txt"
git -C "$base/src/myrepo" add . && git -C "$base/src/myrepo" -c user.name=t -c user.email=t@example.invalid commit -q -m one

herdr --session "$session" server > "$log" 2>&1 &
server_pid=$!
for _ in $(seq 1 40); do
    herdr --session "$session" status server --json 2>/dev/null | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{try{const j=JSON.parse(s);process.exit(j.running===true&&j.compatible===true?0:1)}catch{process.exit(1)}})' && break
    perl -e 'select(undef,undef,undef,0.25)'
done
printf 'isolated session %s started\n' "$session"
UMA_LIVE_HERDR_SESSION="$session" UMA_LIVE_HERDR_DIR="$base" cargo test -p up-me-amp --test terminal_live -- --ignored --nocapture 2>&1 | grep -vE 'Compiling|Finished|Running'
test_status=${PIPESTATUS[0]}
