#!/usr/bin/env bash
# PRIMARY ACCEPTANCE GATE for up-me-amp on macOS.
#   bash tests/acceptance.sh
# No real Amp writes, no agent install, no global HID input, no focus change in the
# operator's session, never the operator's herdr session. GUI stages use the no-focus test
# seam and targeted AX only, and skip (77) when the macOS session is locked.
# Exit: 0 = every stage passed; the first failing stage's code; 77 = a stage was skipped
# (the gate is then incomplete).
set -uo pipefail
cd "$(dirname "$0")/.."

# The combined result: the first real failure wins over everything; a skip (77) wins
# only over passes.
combine() { # current overall, stage code -> new overall
    local overall=$1 code=$2
    if [[ $code != 0 && $code != 77 ]]; then
        [[ $overall == 0 || $overall == 77 ]] && overall=$code
    elif [[ $code == 77 && $overall == 0 ]]; then
        overall=77
    fi
    printf '%s' "$overall"
}

if [[ ${1:-} == --self-test ]]; then
    ok=0
    check() { # expected, codes...
        local expected=$1 o=0 c; shift
        for c in "$@"; do o=$(combine "$o" "$c"); done
        if [[ $o != "$expected" ]]; then printf 'combine %s -> %s, expected %s\n' "$*" "$o" "$expected"; ok=1; fi
    }
    check 0 0 0 0
    check 77 0 77 0
    check 1 77 1
    check 1 1 77
    check 3 77 0 3 1
    check 101 0 101 77
    [[ $ok == 0 ]] && printf 'acceptance self-test: OK\n'
    exit "$ok"
fi

declare -a names=() results=()
overall=0
stage() { # name, command...
    local name=$1; shift
    printf '\n===== STAGE: %s\n$ %s\n' "$name" "$*"
    "$@"
    local code=$?
    names+=("$name"); results+=("$code")
    overall=$(combine "$overall" "$code")
}

stage "0 gate self-test" bash tests/acceptance.sh --self-test
stage "1 docs" bash tests/docs-check.sh
stage "2 unit+IPC+node+lint (app)" bash tests/views-noninteractive.sh
stage "2 core+cli tests" cargo test --locked -p uma-core -p uma
stage "2 core+cli fmt" cargo fmt -p uma-core -p uma -- --check
stage "2 core+cli clippy" cargo clippy --locked -p uma-core -p uma --all-targets -- -D warnings
stage "3 launchd (fake amp, GUI domain, cleanup)" bash tests/launchd-smoke.sh
stage "4 native shell close (no focus)" bash tests/desktop-shell-noninteractive.sh 20
stage "5 end-to-end WebKit (CLI sync+hooks -> app)" env UMA_LIVE_GUI=1 bash tests/e2e-webkit.sh
stage "5 table, menu, dialog (no focus)" env UMA_LIVE_GUI=1 bash tests/table-live.sh
stage "5 settings: theme, persistence, graph palette (no focus)" env UMA_LIVE_GUI=1 bash tests/settings-live.sh
stage "5 graph: cards, links, menu, theme, zoom (no focus)" env UMA_LIVE_GUI=1 bash tests/graph-live.sh
stage "5 focus: activation, cold open, refresh (no focus)" env UMA_LIVE_GUI=1 bash tests/focus-live.sh
stage "6 isolated herdr worktree actions" env UMA_LIVE_HERDR=1 bash tests/terminal-live.sh

printf '\n===== ACCEPTANCE SUMMARY\n'
for i in "${!names[@]}"; do
    case ${results[$i]} in
        0) word=PASS ;;
        77) word=SKIPPED ;;
        *) word="FAIL (${results[$i]})" ;;
    esac
    printf '%-48s %s\n' "${names[$i]}" "$word"
done
case $overall in
    0) printf 'ACCEPTANCE: PASS\n' ;;
    77) printf 'ACCEPTANCE: INCOMPLETE (a stage was skipped)\n' ;;
    *) printf 'ACCEPTANCE: FAIL (%s)\n' "$overall" ;;
esac
exit "$overall"
