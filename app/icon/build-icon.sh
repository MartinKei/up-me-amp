#!/usr/bin/env bash
# Builds the app icon from app/icon/make-icon.swift: the 1024 px preview PNG and the
# multi-size app/icon/up-me-amp.icns (built-in tools only: swiftc, iconutil).
#   bash app/icon/build-icon.sh
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -f -- "$work"/make-icon "$work"/up-me-amp.iconset/*.png; rmdir -- "$work/up-me-amp.iconset" "$work" 2>/dev/null || true' EXIT
/usr/bin/swiftc -O make-icon.swift -o "$work/make-icon"
mkdir "$work/up-me-amp.iconset"
for px in 16 32 128 256 512; do
    "$work/make-icon" "$px" "$work/up-me-amp.iconset/icon_${px}x${px}.png"
    "$work/make-icon" $((px * 2)) "$work/up-me-amp.iconset/icon_${px}x${px}@2x.png"
done
"$work/make-icon" 1024 up-me-amp-icon.png
/usr/bin/iconutil -c icns "$work/up-me-amp.iconset" -o up-me-amp.icns
printf 'wrote app/icon/up-me-amp-icon.png and app/icon/up-me-amp.icns\n'
