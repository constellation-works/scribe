#!/bin/sh

set -eu

fail() {
    printf 'scribe installer: %s\n' "$*" >&2
    exit 1
}

usage() {
    printf '%s\n' 'Usage: sh install.sh vMAJOR.MINOR.PATCH' \
        'Installs the matching GitHub release binary in $SCRIBE_INSTALL_DIR or $HOME/.cargo/bin.'
}

if [ "$#" -eq 1 ] && [ "$1" = "--help" ]; then
    usage
    exit 0
fi

[ "$#" -eq 1 ] || fail "pass a release tag such as v0.3.0"
version=$1
case "$version" in
    *[!v0-9.]*) fail "invalid release tag: $version" ;;
esac
printf '%s\n' "$version" | grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' ||
    fail "invalid release tag: $version"

case "$(uname -m)" in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "unsupported CPU architecture" ;;
esac
case "$(uname -s)" in
    Darwin) target="$arch-apple-darwin" ;;
    Linux) target="$arch-unknown-linux-gnu" ;;
    *) fail "supported systems are macOS and Linux" ;;
esac

if command -v sha256sum >/dev/null 2>&1; then
    checksum() { sha256sum; }
elif command -v shasum >/dev/null 2>&1; then
    checksum() { shasum -a 256; }
else
    fail "sha256sum or shasum is required"
fi

command -v curl >/dev/null 2>&1 || fail "curl is required"
install_dir=${SCRIBE_INSTALL_DIR:-"${HOME:?HOME is not set}/.cargo/bin"}
case "$install_dir" in
    /*) ;;
    *) install_dir="$PWD/$install_dir" ;;
esac

scratch=$(mktemp -d "${TMPDIR:-/tmp}/scribe-install.XXXXXX")
staged=
cleanup() {
    if [ -n "$staged" ]; then
        rm -f "$staged"
    fi
    rm -rf "$scratch"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

download() {
    curl --disable --fail --silent --show-error --location --retry 3 \
        --proto '=https' --proto-redir '=https' --output "$2" "$1" ||
        fail "could not download $1"
}

asset="scribe-$target"
release_url="https://github.com/constellation-works/scribe/releases/download/$version"
download "$release_url/$asset.sha256" "$scratch/checksum"
expected=$(cat "$scratch/checksum")
case "$expected" in
    '' | *[!0-9a-f]*) fail "invalid SHA-256 for $asset" ;;
esac
[ "${#expected}" -eq 64 ] || fail "invalid SHA-256 length for $asset"

download "$release_url/$asset" "$scratch/scribe"
actual=$(checksum < "$scratch/scribe")
[ "${actual%% *}" = "$expected" ] || fail "SHA-256 mismatch for $asset"

mkdir -p "$install_dir"
destination="$install_dir/scribe"
[ ! -L "$destination" ] && [ ! -d "$destination" ] ||
    fail "refusing to replace $destination"

staged=$(mktemp "$install_dir/.scribe.XXXXXX")
install -m 0755 "$scratch/scribe" "$staged"
mv -f "$staged" "$destination"
staged=

# The receipt records what this installer wrote, so `scribe update` can
# replace this binary later and leaves any other one alone.
receipt="$install_dir/.scribe-installed.sha256"
[ ! -L "$receipt" ] && [ ! -d "$receipt" ] ||
    fail "refusing to replace $receipt"
staged=$(mktemp "$install_dir/.scribe-receipt.XXXXXX")
printf '%s\n' "$expected" > "$staged"
chmod 0644 "$staged"
mv -f "$staged" "$receipt"
staged=
printf 'Installed Scribe %s to %s\n' "$version" "$destination"
