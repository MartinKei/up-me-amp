#!/usr/bin/env bash
# Docs check for the acceptance gate: the user guide must have the required sections, it
# must not claim the executor picker as shipped, and every test script it names must exist.
set -uo pipefail
cd "$(dirname "$0")/.."
doc=docs/README.md
fail=0
[[ -f $doc ]] || { printf 'missing %s\n' "$doc"; exit 1; }
for heading in "## Install" "## Use" "## Current limitations" "## Phase reports" "## Test commands" "## Not shipped: executor picker and badges"; do
    if ! grep -qxF "$heading" "$doc"; then printf 'missing heading: %s\n' "$heading"; fail=1; fi
done
grep -qF 'bash tests/acceptance.sh' "$doc" || { printf 'the primary gate command is not documented\n'; fail=1; }
# Every tests/*.sh and tests/*.swift that the guide names must exist.
while read -r script; do
    [[ -f $script ]] || { printf 'documented script missing: %s\n' "$script"; fail=1; }
done < <(grep -oE 'tests/[A-Za-z0-9_.-]+\.(sh|swift)' "$doc" | sort -u)
# The picker and badges are not shipped: the guide must say so, never the opposite.
section=$(awk '/^## Not shipped: executor picker and badges$/{on=1;next} /^## /{on=0} on' "$doc")
grep -qi 'not shipped' <<<"$section" || { printf 'the picker section must say "not shipped"\n'; fail=1; }
if grep -qiE 'executor picker (is|was) (shipped|available|done)' "$doc"; then printf 'the guide claims the picker shipped\n'; fail=1; fi
# The documented commands must be usable with the real CLI.
cargo build --locked --quiet -p uma || { printf 'cannot build uma\n'; exit 1; }
uma=target/debug/uma
subcommands=$("$uma" --help | awk '/^Commands:/{on=1;next} on && NF{print $1}')
while read -r sub; do
    grep -qx "$sub" <<<"$subcommands" || { printf 'documented `uma %s` is not a uma command\n' "$sub"; fail=1; }
done < <(grep -oE '(^|[ `/])uma (ls|get|sync|launchd|[a-z]+)\b' "$doc" | awk '{print $NF}' | grep -vxE 'is|and|the|reads|keeps' | sort -u)
required=$("$uma" launchd plist --help | grep -m1 '^Usage:' | sed 's/.*\[OPTIONS\]//' | grep -oE -- '--[a-z-]+')
while IFS= read -r line; do
    for flag in $required; do
        grep -qF -- "$flag" <<<"$line" || { printf 'launchd example lacks %s: %s\n' "$flag" "$line"; fail=1; }
    done
done < <(grep -E 'uma launchd plist' "$doc" | grep -vE '^\|')
while read -r script; do
    [[ -f $script ]] || { printf 'documented script missing: %s\n' "$script"; fail=1; }
done < <(grep -oE 'app/[A-Za-z0-9_.-]+\.sh' "$doc" | sort -u)
first_bootstrap=$(grep -n 'launchctl bootstrap' "$doc" | head -1 | cut -d: -f1)
first_mkdir=$(grep -n 'mkdir -p .*LaunchAgents' "$doc" | head -1 | cut -d: -f1)
if [[ -z $first_mkdir || ( -n $first_bootstrap && $first_mkdir -gt $first_bootstrap ) ]]; then
    printf 'create ~/Library/LaunchAgents (mkdir -p) before the first launchctl bootstrap\n'; fail=1
fi
grep -qiE 'generator does not enable hooks|does not enable hooks' "$doc" || { printf 'state that the LaunchAgent generator does not enable hooks\n'; fail=1; }
# Optional delta sync: the exact command in both guides, and only real `uma sync` flags.
delta_cmd='uma sync --watch --delta --interval 60 --reconcile-interval 300'
for guide in README.md "$doc"; do
    grep -qF -- "$delta_cmd" "$guide" || { printf '%s lacks the delta command: %s\n' "$guide" "$delta_cmd"; fail=1; }
done
sync_flags=$("$uma" sync --help | grep -oE -- '--[a-z-]+' | sort -u)
while read -r flag; do
    grep -qx -- "$flag" <<<"$sync_flags" || { printf 'documented `uma sync %s` is not a uma sync flag\n' "$flag"; fail=1; }
done < <(grep -hoE 'uma sync( --?[a-z-]+( [^ `-][^ `]*)?)+' README.md "$doc" | grep -oE -- '--[a-z-]+' | sort -u)
grep -qi 'not an event log' "$doc" || { printf 'state that hooks are not an event log\n'; fail=1; }
[[ $fail == 0 ]] && printf 'docs check: OK\n'
exit "$fail"
