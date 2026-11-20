#!/usr/bin/env bash
# Reproduces the vendored graph libraries from npm (build time only; the app never
# loads anything from the network). Usage: bash app/fetch-vendor.sh
set -euo pipefail
cd "$(dirname "$0")/web/vendor"
work=$(mktemp -d)
trap 'rm -f -- "$work"/*.tgz; rmdir -- "$work"' EXIT
(cd "$work" && npm pack sigma@4.0.6 graphology@0.26.0 --silent >/dev/null)
tar -xOzf "$work/sigma-4.0.6.tgz" package/dist/sigma.min.js > sigma.min.js
tar -xOzf "$work/sigma-4.0.6.tgz" package/LICENSE.txt > LICENSE-sigma.txt
tar -xOzf "$work/graphology-0.26.0.tgz" package/dist/graphology.umd.min.js > graphology.umd.min.js
tar -xOzf "$work/graphology-0.26.0.tgz" package/LICENSE.txt > LICENSE-graphology.txt
shasum -a 256 -c SHA256SUMS
