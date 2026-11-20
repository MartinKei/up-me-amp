#!/usr/bin/env bash
# Prints a login LaunchAgent plist for the app bundle. It does not install or load it.
# Usage: bash app/login-plist.sh /absolute/path/up-me-amp.app [label]
set -euo pipefail
bundle=${1:?Usage: bash app/login-plist.sh /absolute/path/up-me-amp.app [label]}
label=${2:-dev.up-me-amp.desktop}
binary="$bundle/Contents/MacOS/up-me-amp"
[[ $bundle == /*.app && -x $binary && $label =~ ^[A-Za-z0-9._-]+$ ]]
# plutil encodes paths and arguments as plist values, not as shell or XML text.
plist=$(mktemp)
trap 'rm -f -- "$plist"' EXIT
/usr/bin/plutil -create xml1 "$plist"
/usr/bin/plutil -insert Label -string "$label" "$plist"
/usr/bin/plutil -insert ProgramArguments -array "$plist"
/usr/bin/plutil -insert ProgramArguments.0 -string "$binary" "$plist"
/usr/bin/plutil -insert ProgramArguments.1 -string --background "$plist"
/usr/bin/plutil -insert RunAtLoad -bool true "$plist"
# A GUI app: no launchd resource limits, and only in the logged-in Aqua session.
/usr/bin/plutil -insert ProcessType -string Interactive "$plist"
/usr/bin/plutil -insert LimitLoadToSessionType -string Aqua "$plist"
cat "$plist"
