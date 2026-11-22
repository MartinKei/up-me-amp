#!/usr/bin/env bash
# App checks (phase 3 views and actions, phase 4 graph, Fork, Spawn) without GUI,
# without global input, and without real Amp threads (fake amp, fake open, temp SQLite
# databases). The live Fork/Spawn test is ignored here; see app/tests/fork_spawn_live.rs.
# Usage: bash tests/views-noninteractive.sh
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt -p up-me-amp -- --check
cargo clippy --locked -p up-me-amp --all-targets -- -D warnings
cargo clippy --locked -p up-me-amp --all-targets --features test-seam -- -D warnings
cargo test --locked -p up-me-amp
node --test app/web-tests/model.test.mjs app/web-tests/actions.test.mjs app/web-tests/graph-model.test.mjs app/web-tests/graph-lazy.test.mjs app/web-tests/graph-controller.test.mjs app/web-tests/graph-ui.test.mjs app/web-tests/ui-followup.test.mjs app/web-tests/terminal.test.mjs app/web-tests/table.test.mjs app/web-tests/table-ui.test.mjs app/web-tests/settings.test.mjs app/web-tests/focus.test.mjs app/web-tests/tab-shortcuts.test.mjs app/web-tests/page-keys.test.mjs app/web-tests/herdr-find.test.mjs
for f in app.js model.mjs menu.mjs settings.mjs graph.mjs graph-model.mjs graph-controller.mjs; do node --check "app/web/$f"; done
cargo build --locked --release -p up-me-amp
# A normal release binary must not contain the test seam.
if strings target/release/up-me-amp | grep -q -e 'test mode ready' -e 'UMA_SHELL_NO_ACTIVATE' -e 'UMA_OPEN_BIN'; then
    printf 'The normal release binary contains the test seam\n' >&2
    exit 1
fi
printf 'Views checks passed; release binary has no test seam\n'
