#!/usr/bin/env bash
set -euo pipefail
bundle=${1:?Usage: bash app/bundle-macos.sh /absolute/path/up-me-amp.app}
[[ $bundle == /*.app && ! -e $bundle ]]
cd "$(dirname "$0")/.."
# Release build: the acceptance timings apply to the binary that ships.
cargo build --locked --release -p up-me-amp --target-dir "$PWD/target"
mkdir -p "$bundle/Contents/MacOS"
cp app/Info.plist "$bundle/Contents/Info.plist"
cp target/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
codesign --sign - --force "$bundle"
