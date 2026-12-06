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
command -v perl >/dev/null 2>&1 || fail "perl is required to lock the installation"
install_dir=${SCRIBE_INSTALL_DIR:-"${HOME:?HOME is not set}/.cargo/bin"}
case "$install_dir" in
    /*) ;;
    *) install_dir="$PWD/$install_dir" ;;
esac

scratch=$(mktemp -d "${TMPDIR:-/tmp}/scribe-install.XXXXXX")
staged=
staged_receipt=
cleanup() {
    if [ -n "$staged" ]; then
        rm -f "$staged"
    fi
    if [ -n "$staged_receipt" ]; then
        rm -f "$staged_receipt"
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
install_dir=$(cd "$install_dir" && pwd -P)
destination="$install_dir/scribe"
staged=$(mktemp "$install_dir/.scribe.XXXXXX")
install -m 0755 "$scratch/scribe" "$staged"
# The receipt records what this installer wrote, so `scribe update` can
# replace this binary later and leaves any other one alone.
receipt="$install_dir/.scribe-installed.sha256"
staged_receipt=$(mktemp "$install_dir/.scribe-receipt.XXXXXX")
printf '%s\n' "$expected" > "$staged_receipt"
chmod 0644 "$staged_receipt"

# Use the same persistent flock as scribe update. It lives in the install
# directory, beside the receipt, because that is the directory this installer
# must already write: its parent may belong to someone else or be read-only.
# Never remove it: deleting it would let another writer lock a different inode.
perl -e '
    use strict; use warnings; use Fcntl qw(:DEFAULT :flock O_NOFOLLOW);
    my ($lock, $binary, $destination, $receipt_stage, $receipt) = @ARGV;
    sysopen(my $fh, $lock, O_RDWR | O_CREAT | O_NOFOLLOW, 0600)
        or die "cannot open installation lock: $!\n";
    my @s = stat($fh);
    @s && -f _ && $s[4] == $> && ($s[2] & 077) == 0 && $s[3] == 1
        or die "unsafe installation lock\n";
    local $SIG{ALRM} = sub { die "installation lock timed out\n" };
    alarm 10;
    flock($fh, LOCK_EX) or die "cannot lock installation: $!\n";
    alarm 0;
    @s = stat($fh);
    $s[3] == 1 or die "unsafe installation lock\n";
    for my $path ($destination, $receipt) {
        !-l $path && !-d $path or die "refusing to replace $path\n";
    }
    rename($binary, $destination) or die "cannot replace $destination: $!\n";
    rename($receipt_stage, $receipt) or die "cannot replace $receipt: $!; reinstall with install.sh\n";
' "$install_dir/.scribe-install.lock" "$staged" "$destination" "$staged_receipt" "$receipt" ||
    fail "installation failed"
staged=
staged_receipt=
printf 'Installed Scribe %s to %s\n' "$version" "$destination"
