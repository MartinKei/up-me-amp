#!/usr/bin/env bash
# Live Spawn on the operator's EXISTING runner, in one disposable served directory.
# It adds one empty temp directory to the runner, runs
# fork_spawn_live::live_spawn_on_the_existing_runner against exactly that directory, then
# removes only that directory and verifies that the runner inventory equals the state
# before. It never starts, restarts, or stops the runner. Needs operator approval:
#   UMA_LIVE_AMP_WRITE=1 bash tests/runner-spawn-live.sh
# Exit: the test's exit code if it failed; 3 if the test passed but the cleanup could
# not be verified; 0 only when both passed.
set -uo pipefail
if [[ ${UMA_LIVE_AMP_WRITE:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_AMP_WRITE=1 (operator approval: changes the runner directories)\n'
    exit 77
fi
cd "$(dirname "$0")/.."

# Fingerprint of the runner inventory (no paths or IDs are printed).
fingerprint() {
    amp runner list --json | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const r=JSON.parse(s).runners;const h=require("crypto").createHash("sha256").update(JSON.stringify(r.map(x=>[x.runnerId,(x.directories||[]).map(d=>d.path).sort()]))).digest("hex").slice(0,16);console.log(`runners=${r.length} dirs=${r.map(x=>(x.directories||[]).length).join(",")} fingerprint=${h}`)})'
}
listed() {
    amp runner list --json | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const ok=JSON.parse(s).runners.some(r=>(r.directories||[]).some(d=>d.path===process.argv[1]));console.log(ok?"yes":"no")})' "$1"
}

before=$(fingerprint) || { printf 'cannot read the runner inventory\n' >&2; exit 2; }
printf 'BEFORE: %s\n' "$before"
dir=$(cd "$(mktemp -d)" && pwd -P)
printf 'test directory: %s\n' "$dir"
added=0
test_status=1
cleanup_ok=0

cleanup() {
    if [[ $added == 1 ]]; then
        if amp runner dirs remove "$dir" >/dev/null 2>&1; then printf 'runner dirs remove: ok\n'; else printf 'runner dirs remove: FAILED\n'; fi
    fi
    local still after
    still=$(listed "$dir")
    after=$(fingerprint)
    printf 'test directory still listed: %s\nAFTER: %s\n' "$still" "$after"
    if [[ $still == no && $after == "$before" ]]; then
        printf 'CLEANUP VERIFIED: runner inventory equals the state before\n'
        cleanup_ok=1
    else
        printf 'CLEANUP NOT VERIFIED\n'
    fi
    if rmdir "$dir" 2>/dev/null; then printf 'temp directory removed (it was empty)\n'; else printf 'temp directory NOT removed (not empty?)\n'; cleanup_ok=0; fi
}

finish() {
    cleanup
    if [[ $test_status != 0 ]]; then
        printf 'RESULT: test failed (exit %s)\n' "$test_status"
        exit "$test_status"
    elif [[ $cleanup_ok != 1 ]]; then
        printf 'RESULT: test passed, cleanup NOT verified (exit 3)\n'
        exit 3
    fi
    printf 'RESULT: test passed and cleanup verified (exit 0)\n'
    exit 0
}
trap finish EXIT
trap 'exit 130' INT TERM

if amp runner dirs add "$dir" >/dev/null; then added=1; printf 'runner dirs add: ok\n'; else printf 'runner dirs add: FAILED\n'; exit 2; fi
printf 'test directory listed after add: %s\n' "$(listed "$dir")"
UMA_LIVE_RUNNER_DIR="$dir" cargo test -p up-me-amp --test fork_spawn_live live_spawn_on_the_existing_runner \
    -- --ignored --nocapture --exact 2>&1 | grep -vE 'Compiling|Finished|Running'
test_status=${PIPESTATUS[0]}
