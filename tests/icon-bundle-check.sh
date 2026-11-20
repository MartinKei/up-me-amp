#!/usr/bin/env bash
# Builds a scratch app bundle with app/bundle-macos.sh and checks the app icon wiring. It never
# starts the app and never touches the installed bundle or any LaunchAgent.
#   bash tests/icon-bundle-check.sh
set -uo pipefail
cd "$(dirname "$0")/.."
scratch=$(cd "$(mktemp -d)" && pwd -P)
bundle="$scratch/up-me-amp.app"
cleanup() {
    rm -rf -- "$bundle" "$scratch/check.iconset"
    rmdir -- "$scratch" 2>/dev/null || true
}
trap cleanup EXIT INT TERM
fail() { printf 'ICON FAIL: %s\n' "$*" >&2; exit 1; }

plutil -lint app/Info.plist >/dev/null || fail "app/Info.plist does not lint"
bash app/bundle-macos.sh "$bundle" >/dev/null 2>&1 || fail "bundle-macos.sh failed"
plist="$bundle/Contents/Info.plist"
icns="$bundle/Contents/Resources/up-me-amp.icns"
plutil -lint "$plist" >/dev/null || fail "the bundle Info.plist does not lint"
[[ $(plutil -extract CFBundleIconFile raw "$plist") == up-me-amp ]] || fail "CFBundleIconFile is not up-me-amp"
[[ -f $icns ]] || fail "Contents/Resources/up-me-amp.icns is missing"
cmp -s app/icon/up-me-amp.icns "$icns" || fail "the bundle icon differs from app/icon/up-me-amp.icns"
printf 'icns: %s bytes, identical to app/icon/up-me-amp.icns\n' "$(stat -f %z "$icns")"
iconutil -c iconset "$icns" -o "$scratch/check.iconset" || fail "iconutil cannot read the icns"
sizes=$(ls "$scratch/check.iconset" | sort | tr '\n' ' ')
want="icon_128x128.png icon_128x128@2x.png icon_16x16.png icon_16x16@2x.png icon_256x256.png icon_256x256@2x.png icon_32x32.png icon_32x32@2x.png icon_512x512.png icon_512x512@2x.png "
[[ $sizes == "$want" ]] || fail "icns sizes: $sizes"
printf 'icns sizes: 16, 32, 128, 256, 512 at 1x and 2x\n'
codesign --verify --strict --deep "$bundle" 2>/dev/null || fail "codesign --verify failed"
codesign -dv "$bundle" 2>&1 | grep -q '^Sealed Resources' || fail "the signature does not seal the resources"
printf 'codesign: valid, resources sealed\n'
printf 'ICON PASS\n'
