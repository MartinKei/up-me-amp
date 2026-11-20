#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

# Verify that an environment without External API credentials can still sync.
code=0
probe=$(env -u UMA_AMP_ACCESS_TOKEN python3 tests/probe-amp-api.py) || code=$?
printf '%s\n' "$probe"
[[ $code == 77 ]]
for endpoint in list metadata sse; do
    grep -Eq "^${endpoint}: HTTP (401|403)$" <<< "$probe"
done

cargo build --locked --quiet
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
export UMA_DB="$scratch/uma.db"
unset UMA_AMP_BIN UMA_AMP_TIMEOUT_MS
# Suppress the CLI streams so a failed Amp command cannot expose private data.
for pass in first second; do
    if ! target/debug/uma sync >/dev/null 2>&1; then
        printf '%s CLI sync failed\n' "$pass" >&2
        exit 1
    fi
done
if ! target/debug/uma ls --all --json 2>/dev/null | jq -e 'type == "array" and length > 0' >/dev/null 2>&1; then
    printf 'CLI cache did not contain a nonempty thread list\n' >&2
    exit 1
fi
printf 'CLI fallback: two live syncs and nonempty cache verified\n'
