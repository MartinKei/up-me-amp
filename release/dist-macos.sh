#!/usr/bin/env bash
# Builds the local macOS release for the host target (Apple Silicon) into dist/:
#   up-me-amp-<version>-aarch64-apple-darwin.tar.gz  the app bundle and uma (GPL-3.0 terms)
#   up-me-amp-<version>-source.tar.gz                the corresponding source
#   SHA256SUMS
# The source snapshot is made first (tracked files plus the explicit release files below,
# never other untracked files), the crates are vendored into it, and the binaries are built
# offline from exactly that snapshot. Nothing is installed. Check: bash tests/dist-check.sh
set -euo pipefail
cd "$(dirname "$0")/.."
repo=$PWD
target=aarch64-apple-darwin
[[ $(rustc -vV | sed -n 's/^host: //p') == "$target" ]] || { echo "build on an Apple Silicon Mac ($target)" >&2; exit 1; }
version=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)
name="up-me-amp-$version-$target"
srcname="up-me-amp-$version"
# Release files that are part of the source before they are committed (no other untracked file).
extra=(LICENSE COPYING release/about.toml release/about.hbs release/dist-macos.sh tests/dist-check.sh)
stage=$(mktemp -d)
trap 'chmod -R u+w "$stage" 2>/dev/null; rm -rf -- "$stage"' EXIT
mkdir -p dist
rm -f -- "dist/$name.tar.gz" "dist/$srcname-source.tar.gz" dist/SHA256SUMS

# 1. The source snapshot: tracked files (their current content) and the explicit release
#    files, without .git; then every crate, vendored, and a cargo config that uses them.
src="$stage/$srcname"
mkdir -p "$src/.cargo"
{ git ls-files -z --cached; printf '%s\0' "${extra[@]}"; } | sort -zu \
    | (cd "$repo" && xargs -0 tar -cf - --no-mac-metadata) | tar -xf - -C "$src"
(cd "$src" && cargo vendor --locked --versioned-dirs vendor > .cargo/config.toml 2>/dev/null)

# 2. License notices of every crate in the binaries.
(cd "$src" && cargo about generate --locked --offline --target "$target" -c release/about.toml \
    release/about.hbs -o "$stage/THIRD-PARTY-NOTICES.txt" 2>/dev/null)
cp "$stage/THIRD-PARTY-NOTICES.txt" "$src/"

# 3. Build from the snapshot, offline, without machine paths: rustc (encoded flags, so paths
#    with spaces work) and C compilers map the folders to neutral names; the most specific
#    map comes last (it wins). No symbols, no debug info.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
tmp_root=$(cd "${TMPDIR:-/tmp}" && pwd -P)
maps=("$tmp_root=/tmp" "$HOME=/home" "$rustup_home=/rustup" "$cargo_home=/cargo"
      "$repo=/build/up-me-amp" "$src=/build/up-me-amp")
rustflags=(-C strip=symbols)
cflags=()
for m in "${maps[@]}"; do
    rustflags+=("--remap-path-prefix=$m")
    [[ $m == *" "* ]] || cflags+=("-ffile-prefix-map=$m") # cc splits CFLAGS on spaces
done
(cd "$src" && CARGO_ENCODED_RUSTFLAGS="$(IFS=$'\x1f'; echo "${rustflags[*]}")" \
    CFLAGS="${cflags[*]}" CXXFLAGS="${cflags[*]}" CARGO_PROFILE_RELEASE_DEBUG=0 \
    cargo build --locked --offline --release --target "$target" --target-dir "$repo/target/dist" -p uma -p up-me-amp)
out="$repo/target/dist/$target/release"

# 4. The binary archive.
root="$stage/$name"
app="$root/up-me-amp.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$src/app/Info.plist" "$app/Contents/Info.plist"
cp "$out/up-me-amp" "$app/Contents/MacOS/up-me-amp"
cp "$src/app/icon/up-me-amp.icns" "$app/Contents/Resources/up-me-amp.icns"
codesign --sign - --force "$app" 2>/dev/null
cp "$out/uma" "$root/uma"
codesign --sign - --force "$root/uma" 2>/dev/null
cp "$src/COPYING" "$src/LICENSE" "$stage/THIRD-PARTY-NOTICES.txt" "$root/"
cat > "$root/README.txt" <<EOF
up-me-amp $version for macOS on Apple Silicon ($target)

up-me-amp.app is the desktop app; uma is the command-line tool. Setup: README.md in the source.

Signature: both programs have an ad-hoc signature only. They are not notarized by Apple, so
macOS can block the first start. Install them outside ~/Documents (see README.md).

License: the up-me-amp source is GPL-2.0-or-later (LICENSE). These binaries also contain
Apache-2.0 code (tao, dpi), so they are distributed under the terms of the GNU GPL version 3
(COPYING). THIRD-PARTY-NOTICES.txt has the licenses of all included crates.

Corresponding source: $srcname-source.tar.gz, published together with this archive. The
binaries were built from exactly that source. It contains Cargo.lock and every crate
(vendor/), and builds offline with:
  cargo build --locked --offline --release -p uma -p up-me-amp
SHA256SUMS lists the checksums of both archives.
EOF

# 5. Archives with neutral owners and no macOS metadata, then checksums.
pack() { (cd "$stage" && COPYFILE_DISABLE=1 tar -czf "$repo/dist/$2" --no-mac-metadata --uid 0 --gid 0 --uname root --gname wheel "$1"); }
pack "$name" "$name.tar.gz"
pack "$srcname" "$srcname-source.tar.gz"
(cd dist && shasum -a 256 "$name.tar.gz" "$srcname-source.tar.gz" > SHA256SUMS)
printf 'wrote dist/%s.tar.gz, dist/%s-source.tar.gz, dist/SHA256SUMS\n' "$name" "$srcname"
