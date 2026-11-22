#!/usr/bin/env bash
# "Find in Herdr" menu races in a real, never-shown WKWebView with fixture data (see the
# .swift). No app start, no Herdr, no global input, no focus change.
#   bash tests/herdr-menu-live.sh
set -uo pipefail
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -f -- "$scratch/herdr-menu-live"; rmdir -- "$scratch" 2>/dev/null || true' EXIT INT TERM
/usr/bin/swiftc tests/herdr-menu-live.swift -o "$scratch/herdr-menu-live" 2>&1 | grep -v warning || true
[[ -x $scratch/herdr-menu-live ]] || { printf 'cannot compile\n' >&2; exit 1; }
"$scratch/herdr-menu-live" "$PWD/app/web"
