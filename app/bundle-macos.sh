#!/usr/bin/env bash
set -euo pipefail
bundle=${1:?Usage: bash app/bundle-macos.sh /absolute/path/up-me-amp.app}
[[ $bundle == /*.app && ! -e $bundle ]]
cd "$(dirname "$0")/.."
# Release build: the acceptance timings apply to the binary that ships.
cargo build --locked --release -p up-me-amp --target-dir "$PWD/target"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp app/Info.plist "$bundle/Contents/Info.plist"
cp target/release/up-me-amp "$bundle/Contents/MacOS/up-me-amp"
# The Finder and Dock icon (CFBundleIconFile); built by app/icon/build-icon.sh.
cp app/icon/up-me-amp.icns "$bundle/Contents/Resources/up-me-amp.icns"
codesign --sign - --force "$bundle"
