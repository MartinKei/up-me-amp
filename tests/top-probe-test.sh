#!/usr/bin/env bash
# Deterministic test of tests/top-probe.py with a fake `amp`: the `top` frames change, and
# the exports change while a `top` row stays the same. The report must be aggregate only
# (no thread IDs, titles, status text, paths), and the probe may call only
# `amp top --stream-jsonl` and `amp threads export <id>`.
#   bash tests/top-probe-test.sh
set -uo pipefail
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
cleanup() {
    rm -f -- "$scratch/amp" "$scratch/amp-slow" "$scratch/calls.log" "$scratch/report.json" "$scratch/stderr.txt"
    rm -f -- "$scratch"/count-* "$scratch/a2"
    rmdir -- "$scratch" 2>/dev/null || true
}
trap cleanup EXIT INT TERM
fail() { printf 'TOP PROBE TEST FAIL: %s\n' "$*" >&2; exit 1; }

A=T-0000000a-5ec7-0000-0000-000000000001
B=T-0000000b-5ec7-0000-0000-000000000002
C=T-0000000c-5ec7-0000-0000-000000000003
D=T-0000000d-5ec7-0000-0000-000000000004
row() { # id working status updatedAt [executorConnected]
    local exec=""
    [[ -n ${5:-} ]] && exec=",\"executorConnected\":$5"
    printf '{"id":"%s","project":"/SECRET/path/%s","status":"%s","title":"SECRET-TITLE-%s","updatedAt":"%s","url":"https://ampcode.com/threads/%s","working":%s%s}' \
        "$1" "$1" "$3" "$1" "$4" "$1" "$2" "$exec"
}
f1=$(printf '{"reconnecting":true,"threads":[],"updatedAt":"2026-01-01T00:00:00Z"}')
f2=$(printf '{"reconnecting":false,"threads":[],"updatedAt":"2026-01-01T00:00:01Z"}')
f3=$(printf '{"reconnecting":false,"threads":[%s,%s,%s],"updatedAt":"2026-01-01T00:00:02Z"}' \
    "$(row $A false SECRET-STATUS-idle 2026-01-01T00:00:00Z true)" \
    "$(row $B true running_tools 2026-01-01T00:00:00Z)" \
    "$(row $C false SECRET-STATUS-idle 2026-01-01T00:00:00Z false)")
f4=$(printf '{"reconnecting":false,"threads":[%s,%s,%s],"updatedAt":"2026-01-01T00:00:03Z"}' \
    "$(row $A true working 2026-01-01T00:00:09Z true)" \
    "$(row $B true running_tools 2026-01-01T00:00:00Z)" \
    "$(row $C false SECRET-STATUS-idle 2026-01-01T00:00:00Z false)")
# D: malformed experimental fields (status as a list, working not a bool, executorConnected text).
rowD=$(printf '{"id":"%s","project":"/SECRET/path/d","status":["SECRET-LIST"],"title":"SECRET-TITLE-D","updatedAt":"2026-01-01T00:00:00Z","url":"https://ampcode.com/threads/%s","working":"SECRET-YES","executorConnected":"SECRET-EC"}' "$D" "$D")
f5=$(printf '{"reconnecting":false,"threads":[%s,%s,%s],"updatedAt":"2026-01-01T00:00:04Z"}' \
    "$(row $A true working 2026-01-01T00:00:09Z true)" \
    "$(row $C false SECRET-STATUS-idle 2026-01-01T00:00:00Z false)" "$rowD")
# Exports by call number:
#   A: idle (runnerID null, executorType local) -> working without waitingOnInput; its 2nd export
#      marks a file and waits, and only then the stream sends A's change (drain before compare).
#   B: runner (runnerID set); its 2nd export has no agent state.
#   C: unknown executorType; idle -> idle+waiting -> awaiting_approval -> a slow export (cap).
#   D: no meta at all.
export_of() { # state waiting env-json executorType
    local agent="" waiting="" env=""
    [[ $1 != - ]] && agent=$(printf '"lastKnownAgentState":{"state":"%s"},' "$1")
    [[ $2 != - ]] && waiting=$(printf ',"waitingOnInput":%s' "$2")
    [[ $3 != - ]] && env=$(printf '"env":{"initial":%s},' "$3")
    printf '{"creatorUserID":"SECRET-USER",%s"meta":{%s"executorType":"%s","statusMessage":{"text":"SECRET-STATUS-TEXT"%s}},"messages":[]}' "$env" "$agent" "$4" "$waiting"
}
cat > "$scratch/amp" <<EOF
#!/bin/bash
d=$(printf %q "$scratch")
printf '%s\n' "\$*" >> "\$d/calls.log"
if [[ "\$*" == "top --stream-jsonl" ]]; then
    printf '%s\n' '$f1'; sleep 0.3
    printf '%s\n' '$f2'; sleep 0.3
    printf 'not json\n'
    printf '%s\n' '$f3'
    for _ in \$(seq 80); do [[ -e "\$d/a2" ]] && break; sleep 0.05; done
    printf '%s\n' '$f4'; sleep 1.2
    printf '%s\n' '$f5'
    exec sleep 60
fi
if [[ \$1 == threads && \$2 == export && \$# == 3 ]]; then
    n=\$(( \$(cat "\$d/count-\$3" 2>/dev/null || echo 0) + 1 )); echo \$n > "\$d/count-\$3"
    case "\$3:\$n" in
      $A:1) printf '%s' '$(export_of idle false '{"runnerID":null}' local)' ;;
      $A:2) touch "\$d/a2"; sleep 0.6; printf '%s' '$(export_of working - '{"runnerID":null}' local)' ;;
      $A:*) printf '%s' '$(export_of working false '{"runnerID":null}' local)' ;;
      $B:1) printf '%s' '$(export_of running_tools false '{"runnerID":"SECRET-RUNNER-5ec7"}' SECRET-EXEC-B)' ;;
      $B:*) printf '%s' '$(export_of - false '{"runnerID":"SECRET-RUNNER-5ec7"}' SECRET-EXEC-B)' ;;
      $C:1) printf '%s' '$(export_of idle false - SECRET-EXEC)' ;;
      $C:2) printf '%s' '$(export_of idle true - SECRET-EXEC)' ;;
      $C:3) printf '%s' '$(export_of awaiting_approval false - SECRET-EXEC)' ;;
      $C:*) printf '%s' '$(export_of awaiting_approval false - SECRET-EXEC)' ;;
      $D:*) printf '%s' '{"messages":[]}' ;;
    esac
    exit 0
fi
echo "fake amp: unexpected \$*" >&2; exit 3
EOF
chmod 755 "$scratch/amp"

start=$(date +%s)
python3 -I tests/top-probe.py --amp "$scratch/amp" --duration 5 --export-every 1 --max-exports 12 --max-threads 3 \
    > "$scratch/report.json" 2> "$scratch/stderr.txt" || fail "the probe exited with $?: $(cat "$scratch/stderr.txt")"
elapsed=$(( $(date +%s) - start ))
(( elapsed <= 9 )) || fail "the probe ran ${elapsed}s for a 5 s sample"

# Privacy: no IDs, titles, paths, status text, user, or URLs in the output.
for secret in 5ec7 SECRET ampcode.com/threads /SECRET RUNNER EXEC-B; do
    grep -q -- "$secret" "$scratch/report.json" "$scratch/stderr.txt" && fail "the output contains $secret"
done
# No mutations: only the two read-only command forms.
bad=$(grep -vxE "top --stream-jsonl|threads export T-[0-9a-f-]+" "$scratch/calls.log")
[[ -z $bad ]] || fail "unexpected amp calls: $bad"
grep -qx 'top --stream-jsonl' "$scratch/calls.log" || fail "the probe did not start amp top"
(( $(grep -c '^threads export' "$scratch/calls.log") <= 12 )) || fail "more exports than --max-exports"
pgrep -f "^$scratch/amp" >/dev/null && fail "the top process is still running"

python3 -I - "$scratch/report.json" <<'EOF' || exit 1
import json, sys
r = json.load(open(sys.argv[1]))
def check(path, want):
    v = r
    for k in path.split("."):
        v = v[k]
    if v != want:
        print(f"TOP PROBE TEST FAIL: {path} = {v!r}, want {want!r}", file=sys.stderr)
        sys.exit(1)
check("stream.lines", 6)
check("stream.parse_errors", 1)
check("stream.reconnecting_frames", 1)
check("stream.empty_frames", 2)
check("stream.first_nonempty_frame", 3)
check("stream.max_threads_in_frame", 3)
check("rows.omitted.executorConnected", 2)  # B in frames 3 and 4
check("rows.omitted.title", 0)
check("rows.non_bool_working", 1)
check("top_executor_connected_threads", {"true": 1, "false": 1, "missing": 1, "other": 1})
check("top_transitions.working_false_to_true", 1)
check("top_transitions.working_true_to_false", 0)
check("top_transitions.status_changes", 1)
check("top_transitions.updatedAt_changes", 1)
check("top_transitions.appeared", 4)
check("top_transitions.disappeared", 1)
check("status_values.other", 1)       # a status text that is not allowlisted: counted, never printed
check("status_values.non_string", 1)  # a malformed status list: counted, no crash
check("threads_seen", 4)
# Executor coverage: only runnerID classifies (a runner); everything else stays unknown.
check("executor_coverage.runner", 1)
check("executor_coverage.runner_id", {"set": 1, "null": 1, "missing": 2, "other": 0})
check("executor_coverage.executor_type.allowlisted", {"local": 1})
check("executor_coverage.executor_type.other", 2)
check("executor_coverage.executor_type.missing", 1)
assert r["executor_coverage"]["unknown"] == r["exports"]["threads_exported"] - 1, r["executor_coverage"]
# Absent fields are omissions, not false; changes count only between two known values.
assert r["exports"]["omitted"]["waiting_on_input"] >= 2, r["exports"]["omitted"]  # A 2nd, D
assert r["exports"]["omitted"]["agent_state"] >= 2, r["exports"]["omitted"]       # B 2nd, D
check("export_transitions.waiting_on_input_changes", 2)  # C only
assert r["export_transitions"]["agent_state_changes"] >= 2, r["export_transitions"]
# C changed while its top row did not; A's change arrived during its export (drained first).
assert r["export_changes_without_top_change"] >= 2, r
check("export_changes_with_top_change", 1)
assert "working_true_to_false" in r["not_observed"], r["not_observed"]
assert "awaiting_approval" in r["agreement"]["working=false"], r["agreement"]
print("top probe test: report OK")
EOF
# A hanging export ends at the end of the sample, not after --export-timeout.
slow_row=$(row $A false idle 2026-01-01T00:00:00Z true)
cat > "$scratch/amp-slow" <<SLOW
#!/bin/bash
if [[ "\$*" == "top --stream-jsonl" ]]; then
    printf '%s\n' '{"reconnecting":false,"threads":[$slow_row],"updatedAt":"x"}'
    exec sleep 60
fi
[[ \$1 == threads && \$2 == export ]] && exec sleep 20
exit 3
SLOW
chmod 755 "$scratch/amp-slow"
start=$(date +%s)
python3 -I tests/top-probe.py --amp "$scratch/amp-slow" --duration 3 --export-every 1 --export-timeout 30 \
    > "$scratch/report.json" 2> "$scratch/stderr.txt" || fail "the slow probe exited with $?"
elapsed=$(( $(date +%s) - start ))
(( elapsed <= 6 )) || fail "a hanging export ran past the 3 s sample: ${elapsed}s"
python3 -I -c 'import json,sys; e=json.load(open(sys.argv[1]))["exports"]; sys.exit(0 if e["timeouts"]==1 and e["calls"]==1 else "slow export: %r" % e)' "$scratch/report.json" \
    || fail "the hanging export was not capped by the sample end"
sleep 0.5
pgrep -f "^$scratch/amp-slow" >/dev/null && fail "a slow amp process is still running"
printf 'Slow export: capped at the sample end (%ss for a 3 s sample)\n' "$elapsed"
printf 'TOP PROBE TEST PASS\n'
