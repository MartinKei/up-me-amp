#!/usr/bin/env bash
# End-to-end acceptance flow with fixtures, through the real CLI and the real Tauri WebKit
# app on ONE SQLite cache:
#   CLI `uma sync --hooks` -> `uma ls/get` -> hook on running_tools->idle -> app (no-focus test
#   seam, targeted AX): tree, archive, graph with Amp + local links, Mine/All, UI Archive
#   action -> fake amp -> app sync -> CLI `uma get` sees it archived.
# No real Amp, no global input, no focus change; skips (77) when the session is locked.
#   UMA_LIVE_GUI=1 bash tests/e2e-webkit.sh
set -uo pipefail
if [[ ${UMA_LIVE_GUI:-} != 1 ]]; then
    printf 'skipped: set UMA_LIVE_GUI=1 (shows a test window without focus)\n'
    exit 77
fi
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
bundle="$scratch/up-me-amp.app"
check="$scratch/e2e-webkit"
amp="$scratch/amp"
hook="$scratch/hook"
export UMA_DB="$scratch/cache.db"
# Own bundle identifier: WebKit storage stays apart from the installed app.
test_id=dev.up-me-amp.desktop.e2e-webkit-test
ids=(A B C Z)
cleanup() {
    pkill -f "^$bundle/Contents/MacOS/up-me-amp" >/dev/null 2>&1 || true
    sleep 0.5
    pkill -9 -f "^$scratch/" >/dev/null 2>&1 || true
    rm -rf -- "$bundle"
    rm -f -- "$check" "$amp" "$hook" "$UMA_DB" "$UMA_DB-wal" "$UMA_DB-shm" "$scratch/hooks.toml" "$scratch/hook.log" \
        "$scratch/all.json" "$scratch/active.json" "$scratch/active-archived.json" "$scratch/accounts.json" "$scratch/amp.log"
    for k in "${ids[@]}"; do rm -f -- "$scratch/export-$k.json"; done
    rmdir -- "$scratch" 2>/dev/null || true
    rm -rf -- "$HOME/Library/WebKit/$test_id" "$HOME/Library/Caches/$test_id"
}
trap cleanup EXIT INT TERM

id() { printf 'T-0000000%s-0000-0000-0000-000000000000' "$(printf '%s' "$1" | tr 'ABCZ' '1234')"; }
declare -A day=([A]=04 [B]=03 [C]=02 [Z]=01)
declare -A creator=([A]=u-me [B]=u-other [C]=u-me [Z]=u-me)
item() { printf '{"id":"%s","title":"Title %s","updated":"2026-01-%sT00:00:00.000Z","tree":"file:///work/repo","messageCount":1}' "$(id "$1")" "$1" "${day[$1]}"; }
export_of() { # thread, state, Amp parent or empty
    local parent=null
    [[ -n ${3:-} ]] && parent="\"$(id "$3")\""
    printf '{"creatorUserID":"%s","meta":{"lastKnownAgentState":{"state":"%s"}},"messages":[{"meta":{"fromExecutorThreadID":%s}}]}' "${creator[$1]}" "$2" "$parent" > "$scratch/export-$1.json"
}
# Active A, B (Amp child of A), C (running_tools); archived Z.
printf '[%s,%s,%s,%s]' "$(item A)" "$(item B)" "$(item C)" "$(item Z)" > "$scratch/all.json"
printf '[%s,%s,%s]' "$(item A)" "$(item B)" "$(item C)" > "$scratch/active.json"
printf '[%s,%s]' "$(item A)" "$(item B)" > "$scratch/active-archived.json"
export_of A idle; export_of B idle A; export_of C running_tools; export_of Z idle
printf '{"accounts":[{"userID":"u-me","email":"fake@example.invalid","active":true}]}' > "$scratch/accounts.json"
{
    printf '#!/bin/sh\nd=%q\nprintf "%%s\\n" "$*" >> "$d/amp.log"\ncase "$*" in\n' "$scratch"
    printf '  "threads list --json --limit 500 --offset 0 --include-archived") cat "$d/all.json" ;;\n'
    printf '  "threads list --json --limit 500 --offset 0") cat "$d/active.json" ;;\n'
    printf '  "account list --json") cat "$d/accounts.json" ;;\n'
    printf '  "threads archive %s") cp "$d/active-archived.json" "$d/active.json" ;;\n' "$(id C)"
    for k in "${ids[@]}"; do printf '  "threads export %s") cat "$d/export-%s.json" ;;\n' "$(id "$k")" "$k"; done
    printf '  *) echo "fake amp: unexpected $*" >&2; exit 3 ;;\nesac\n'
} > "$amp"
printf '#!/bin/sh\nprintf "%%s %%s %%s->%%s\\n" "$AMP_THREAD_ID" "$AMP_FIELD" "$AMP_OLD" "$AMP_NEW" >> %q/hook.log\n' "$scratch" > "$hook"
chmod 755 "$amp" "$hook"
printf '[[hook]]\non = "agent_state:running_tools->idle"\nrun = "%s"\n' "$hook" > "$scratch/hooks.toml"

fail() { printf 'E2E FAIL: %s\n' "$*" >&2; exit 1; }
cargo build --locked --release -p uma >/dev/null 2>&1 || fail "cannot build uma"
uma=target/release/uma
export UMA_AMP_BIN="$amp"

# 1. CLI: first snapshot (no events), read back.
"$uma" sync --hooks "$scratch/hooks.toml" || fail "first sync"
active=$("$uma" ls --json | jq -r '[.[].id] | sort | join(",")')
[[ $active == "$(id A),$(id B),$(id C)" ]] || fail "uma ls: $active"
[[ $("$uma" ls --archived --json | jq -r '.[0].id') == "$(id Z)" ]] || fail "uma ls --archived"
[[ $("$uma" get "$(id B)" | jq -r '.parent_id') == "$(id A)" ]] || fail "Amp parent of B"
[[ ! -s "$scratch/hook.log" ]] || fail "a hook ran on the first snapshot"
printf 'CLI: synced; ls = 3 active, 1 archived; B parent = A; no hook on the first snapshot\n'

# 2. CLI: C turns idle -> the hook gets exactly that event.
export_of C idle
"$uma" sync --hooks "$scratch/hooks.toml" || fail "second sync"
[[ $(cat "$scratch/hook.log") == "$(id C) agent_state running_tools->idle" ]] || fail "hook log: $(cat "$scratch/hook.log")"
printf 'CLI hook: C agent_state running_tools->idle delivered once\n'

# A local fork link A->C (the app writes these through the sync writer; fixture here).
sqlite3 "$UMA_DB" "INSERT INTO links (from_id, to_id, kind, source, created_at) VALUES ('$(id A)', '$(id C)', 'fork', 'local', '1');" || fail "link fixture"

# 3. The real app on the same cache (no-focus test seam).
cargo build --locked --release -p up-me-amp --features test-seam --target-dir "$PWD/target/test-seam" >/dev/null 2>&1 || fail "cannot build the app"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $test_id" "$bundle/Contents/Info.plist"
cp target/test-seam/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle" >/dev/null 2>&1
/usr/bin/swiftc tests/e2e-webkit.swift -o "$check" || fail "cannot compile the AX check"
"$check" "$bundle/Contents/MacOS/up-me-amp"
status=$?
[[ $status == 0 ]] || exit "$status"

# 4. Back in the CLI: the UI Archive action reached Amp and the shared cache.
grep -qx "threads archive $(id C)" "$scratch/amp.log" || fail "the app did not call amp threads archive"
[[ $("$uma" get "$(id C)" | jq -r '.archived') == true ]] || fail "uma get C is not archived"
printf 'CLI after the UI action: C archived = true\n'
printf 'E2E PASS\n'
