#!/usr/bin/env bash
# Table keyboard scrolling in a real, never-shown WKWebView with fixture data (see the .swift).
# No app start, no global input, no focus change.
#   bash tests/table-scroll-live.sh
set -uo pipefail
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -f -- "$scratch/table-scroll-live"; rmdir -- "$scratch" 2>/dev/null || true' EXIT INT TERM
/usr/bin/swiftc tests/table-scroll-live.swift -o "$scratch/table-scroll-live" || { printf 'cannot compile\n' >&2; exit 1; }
"$scratch/table-scroll-live" "$PWD/app/web"
