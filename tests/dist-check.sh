#!/usr/bin/env bash
# Audits the local release in dist/ (made by release/dist-macos.sh): checksums, licenses and
# notices, arm64 Mach-O files with valid signatures, no machine paths in the binaries or in the
# source archive, and a complete source archive (vendored dependencies, no .git).
#   bash tests/dist-check.sh                       # audit
#   DIST_BUILD_SOURCE=1 bash tests/dist-check.sh   # also build the source archive offline
set -uo pipefail
cd "$(dirname "$0")/.."
repo=$PWD
version=$(sed -n 's/^version = "\(.*\)"/\1/p' app/Cargo.toml | head -1)
bin_archive="up-me-amp-$version-aarch64-apple-darwin.tar.gz"
src_archive="up-me-amp-$version-source.tar.gz"
scratch=$(cd "$(mktemp -d)" && pwd -P)
cleanup() { chmod -R u+w "$scratch" 2>/dev/null; rm -rf -- "$scratch/bin" "$scratch/src"; rmdir -- "$scratch" 2>/dev/null || true; }
trap cleanup EXIT INT TERM
fail=0
bad() { printf 'DIST FAIL: %s\n' "$*" >&2; fail=1; }

[[ -f dist/$bin_archive && -f dist/$src_archive && -f dist/SHA256SUMS ]] || { printf 'DIST FAIL: dist/ lacks %s, %s, or SHA256SUMS\n' "$bin_archive" "$src_archive" >&2; exit 1; }
(cd dist && shasum -a 256 -c SHA256SUMS >/dev/null) || bad "SHA256SUMS does not match"
[[ $(wc -l < dist/SHA256SUMS) -eq 2 ]] || bad "SHA256SUMS must list exactly the two archives"
printf 'checksums: OK\n'

# Machine paths that must not appear anywhere.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
tmp_root=$(cd "${TMPDIR:-/tmp}" && pwd -P)
needles=("$HOME" "/Users/$(id -un)" "$repo" "$cargo_home" "$rustup_home" "$tmp_root" "/private$tmp_root" "$(id -un)")
leaks() { # file -> prints the needles that occur
    local f=$1 n
    for n in "${needles[@]}"; do LC_ALL=C grep -aqF -- "$n" "$f" && printf '%s\n' "$n"; done
}

# Archive headers: no account name as owner, no macOS metadata files.
for a in "$bin_archive" "$src_archive"; do
    owners=$(tar -tvzf "dist/$a" | awk '{print $3, $4}' | sort -u | tr '\n' ' ')
    grep -qw -- "$(id -un)" <<<"$owners" && bad "$a stores the account name as owner ($owners)"
    tar -tzf "dist/$a" | grep -q '/\._' && bad "$a contains macOS metadata files (._*)"
done
printf 'archive headers: owners %s\n' "$(tar -tvzf "dist/$bin_archive" | awk '{print $3"/"$4}' | sort -u | tr '\n' ' ')"

mkdir "$scratch/bin" "$scratch/src"
tar -xzf "dist/$bin_archive" -C "$scratch/bin" || bad "cannot unpack $bin_archive"
root="$scratch/bin/up-me-amp-$version-aarch64-apple-darwin"
for f in up-me-amp.app/Contents/MacOS/up-me-amp uma COPYING LICENSE THIRD-PARTY-NOTICES.txt README.txt; do
    [[ -e $root/$f ]] || bad "binary archive lacks $f"
done
head -3 "$root/COPYING" 2>/dev/null | grep -q 'Version 3, 29 June 2007' || bad "COPYING is not the GPLv3 text"
head -3 "$root/LICENSE" 2>/dev/null | grep -q 'Version 2, June 1991' || bad "LICENSE is not the GPLv2 text"
grep -q 'tao' "$root/THIRD-PARTY-NOTICES.txt" 2>/dev/null && grep -q 'Apache License' "$root/THIRD-PARTY-NOTICES.txt" || bad "THIRD-PARTY-NOTICES.txt lacks tao or the Apache License"
grep -q "$src_archive" "$root/README.txt" 2>/dev/null || bad "README.txt does not name the source archive"
grep -q 'ad-hoc signature' "$root/README.txt" 2>/dev/null && grep -q 'not notarized' "$root/README.txt" || bad "README.txt does not state the ad-hoc signature and no notarization"
for m in "$root/up-me-amp.app/Contents/MacOS/up-me-amp" "$root/uma"; do
    name=${m#"$root/"}
    [[ $(lipo -archs "$m" 2>/dev/null) == arm64 ]] || bad "$name is not arm64 only"
    found=$(leaks "$m")
    [[ -z $found ]] || bad "$name contains machine paths: $(tr '\n' ' ' <<<"$found")"
    printf '%s: %s, %s bytes, machine paths: %s\n' "$name" "$(lipo -archs "$m" 2>/dev/null)" "$(stat -f %z "$m")" "${found:-none}"
done
codesign --verify --strict --deep "$root/up-me-amp.app" 2>/dev/null || bad "codesign: up-me-amp.app"
codesign --verify --strict "$root/uma" 2>/dev/null || bad "codesign: uma"
printf 'codesign: checked\n'

tar -xzf "dist/$src_archive" -C "$scratch/src" || bad "cannot unpack $src_archive"
srcroot="$scratch/src/up-me-amp-$version"
compgen -G "$srcroot/vendor/tao-*" >/dev/null || bad "source archive lacks vendor/tao-*"
for f in Cargo.toml Cargo.lock LICENSE COPYING THIRD-PARTY-NOTICES.txt .cargo/config.toml app/bundle-macos.sh release/dist-macos.sh; do
    [[ -e $srcroot/$f ]] || bad "source archive lacks $f"
done
for d in .git target dist; do [[ ! -e $srcroot/$d ]] || bad "source archive contains $d"; done
# Exactly the tracked files plus the explicit release files (never other untracked files).
extra=$(sed -n 's/^extra=(\(.*\))$/\1/p' release/dist-macos.sh | tr ' ' '\n')
want=$( { git ls-files --cached; printf '%s\n' "$extra"; } | grep -v '^$' | sort -u)
have=$(cd "$srcroot" && find . -type f ! -path './vendor/*' ! -path './.cargo/config.toml' ! -path './THIRD-PARTY-NOTICES.txt' | sed 's|^\./||' | sort)
[[ $have == "$want" ]] || bad "source files differ from tracked + explicit files: $(comm -3 <(echo "$have") <(echo "$want") | head -5 | tr '\n' ' ')"
grep -q 'vendored-sources' "$srcroot/.cargo/config.toml" 2>/dev/null || bad "the source archive does not use the vendored sources"
# In source text the bare account name is also an ordinary word: check paths only.
path_needles=("${needles[@]:0:7}")
src_leaks=$(cd "$srcroot" && for n in "${path_needles[@]}"; do LC_ALL=C grep -rlaF -- "$n" . 2>/dev/null | sed "s|^|$n: |"; done | sort -u)
[[ -z $src_leaks ]] || bad "source archive contains machine paths: $(head -5 <<<"$src_leaks" | tr '\n' ' ')"
printf 'source archive: %s files, machine paths: %s\n' "$(find "$srcroot" -type f | wc -l | tr -d ' ')" "$( [[ -z $src_leaks ]] && echo none || echo found)"

if [[ ${DIST_BUILD_SOURCE:-} == 1 && $fail == 0 ]]; then
    (cd "$srcroot" && CARGO_HOME="$scratch/cargo-home" cargo build --locked --offline --release -p uma -p up-me-amp >/dev/null 2>&1) \
        || bad "the source archive does not build offline"
    rm -rf -- "$scratch/cargo-home"
    printf 'offline build of the source archive: %s\n' "$([[ $fail == 0 ]] && echo OK || echo FAILED)"
fi
[[ $fail == 0 ]] && printf 'DIST PASS\n'
exit "$fail"
