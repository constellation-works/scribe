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
command -v openssl >/dev/null 2>&1 ||
  fail "openssl is required to verify the release checksum signature"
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
# Verify the signed checksum list before trusting any digest in it
# (scribe-release-key-2; the public half is release-signing.pub at the repo
# root). The test/operations override replaces that trust only with an
# explicit acknowledgement, as Orbit's installer does.
signing_pub="$scratch/release-signing.pub"
if [ -n "${SCRIBE_RELEASE_PUBLIC_KEY_FILE:-}" ]; then
  [ "${SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE:-}" = "1" ] ||
    fail "set SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1 to trust it"
  [ -f "$SCRIBE_RELEASE_PUBLIC_KEY_FILE" ] ||
    fail "SCRIBE_RELEASE_PUBLIC_KEY_FILE does not exist: $SCRIBE_RELEASE_PUBLIC_KEY_FILE"
  cat "$SCRIBE_RELEASE_PUBLIC_KEY_FILE" >"$signing_pub"
else
  cat >"$signing_pub" <<'SIGNING_PUB'
-----BEGIN PUBLIC KEY-----
MIIBojANBgkqhkiG9w0BAQEFAAOCAY8AMIIBigKCAYEA524vl0Mb5eBHF0hYXb9U
QRJB9zG4sNX75hk2ruuw9fn6PUHSgeVUvAI1pShbBfgaC9oBk9DyTM8NkMOnMKHO
mYk4+8zvk8N66APtJxpFgtnWTcrBehOqKYP8l1aIAs/Bz9uV95qvlYs7QmK3F9xg
UrxOzK116z+Fk83OycOVVxzXDPNFMzQH6BEb4AkysQLj2nb8v+FVFg16hiA/XeWu
TJXauklDZMgGBM8JHryJ2UkfcxcBedYtVsVQ7fNiS65tOIPRAiQmb84BvWcsIY7c
kJ+A3P2ZJCu0GUxUnMUnZjuOFYp8ECZlIF7kQAYafrFe97vS5N+YmhiVWJUhpBiB
oAXZZ0QZU+2SsMQZmJyEF6a0QHUUIEFHHCjSfWgaeMGKVNkrmE6EjfV+yUEYGUBn
deAlohKiM/hVW77SY0F62nUb1FqCfCj+77ZIJpUHfu1gH3QRzHbhatBQ1ml7bLnz
UK0VccdrcAr9lmMbKrUGJSOxuslLV3YcCieGFTJTIqVbAgMBAAE=
-----END PUBLIC KEY-----
SIGNING_PUB
fi
download "$release_url/scribe-checksums.txt" "$scratch/scribe-checksums.txt"
download "$release_url/scribe-checksums.txt.sig" "$scratch/scribe-checksums.txt.sig"
openssl dgst -sha256 -verify "$signing_pub" \
  -signature "$scratch/scribe-checksums.txt.sig" \
  "$scratch/scribe-checksums.txt" >/dev/null 2>&1 ||
  fail "release checksum signature verification failed for scribe-checksums.txt"
awk -v tag="$version" '
  /^# scribe-release / { count++; valid = ($0 == "# scribe-release " tag) }
  END { exit !(count == 1 && valid) }
' "$scratch/scribe-checksums.txt" ||
  fail "signed release tag mismatch or missing tag in an older list. Nothing was replaced."
expected=$(awk -v asset="$asset" '
  /\r/ { carriage_return = 1; exit }
  /^# scribe-release / { next }
  {
    name = $2
    sub(/^\*/, "", name)
    sub(/.*\//, "", name)
    if (name in seen) { duplicate = 1; exit }
    seen[name] = 1
  }
  NF != 2 || length($1) != 64 || $1 !~ /^[0-9a-f]+$/ ||
    $2 !~ /^[A-Za-z0-9._-]+$/ || $0 != ($1 "  " $2) { bad = 1 }
  $2 == asset { digest = $1 }
  END {
    if (carriage_return) exit 4
    if (duplicate) exit 3
    if (bad || digest == "") exit 1
    print digest
  }
' "$scratch/scribe-checksums.txt") || case $? in
  3) fail "scribe-checksums.txt names more than one checksum for a file. Nothing was replaced." ;;
  4) fail "scribe-checksums.txt holds a carriage return. Nothing was replaced." ;;
  *) fail "missing or ambiguous signed checksum for $asset. Nothing was replaced." ;;
esac

download "$release_url/$asset" "$scratch/scribe"
actual=$(checksum <"$scratch/scribe")
[ "${actual%% *}" = "$expected" ] || fail "SHA-256 mismatch for $asset"

mkdir -p "$install_dir"
install_dir=$(cd "$install_dir" && pwd -P)
lock_dir=$(dirname "$install_dir")
[ "$lock_dir" != / ] || lock_dir=
destination="$install_dir/scribe"
staged=$(mktemp "$install_dir/.scribe.XXXXXX")
install -m 0755 "$scratch/scribe" "$staged"
# The receipt records what this installer wrote, so `scribe update` can
# replace this binary later and leaves any other one alone.
receipt="$install_dir/.scribe-installed.sha256"
install_lock="$install_dir/.scribe-install.lock"
[ "$install_dir" != / ] || install_lock=/.scribe-install.lock
staged_receipt=$(mktemp "$install_dir/.scribe-receipt.XXXXXX")
printf '%s\n' "$expected" >"$staged_receipt"
chmod 0644 "$staged_receipt"

# Take the preceding generation's parent lock first, then the current lock.
# An absent parent lock may be skipped only when its creation is denied, by
# permission or by a read-only filesystem, and it is still absent.
# Never remove either lock: another writer could lock a different inode.
perl -e '
    use strict;
    use warnings;
    use Fcntl qw(:DEFAULT :flock O_NOFOLLOW);
    use Errno qw(EACCES ENOENT EROFS);
    my ($legacy, $lock, $binary, $destination, $receipt_stage, $receipt) = @ARGV;
    sub acquire {
        my ($path, $optional) = @_;
        unless (sysopen(my $probe, $path, O_RDWR | O_CREAT | O_NOFOLLOW, 0600)) {
            my $denied = $! == EACCES || $! == EROFS;
            my $open_error = "$!";
            my @entry = lstat($path);
            return undef if $optional && $denied && !@entry && $! == ENOENT;
            die "cannot open installation lock: $open_error\n";
        } else {
            my @status = stat($probe);
            @status && -f _ && $status[4] == $> && ($status[2] & 077) == 0 && $status[3] == 1
                or die "unsafe installation lock\n";
            local $SIG{ALRM} = sub { die "installation lock timed out\n" };
            alarm 10;
            flock($probe, LOCK_EX) or die "cannot lock installation: $!\n";
            alarm 0;
            @status = stat($probe);
            $status[3] == 1 or die "unsafe installation lock\n";
            return $probe;
        }
    }
    my $old_fh = $legacy ne $lock ? acquire($legacy, 1) : undef;
    my $fh = acquire($lock, 0);
    for my $path ($destination, $receipt) {
        !-l $path && !-d $path or die "refusing to replace $path\n";
    }
    rename($binary, $destination) or die "cannot replace $destination: $!\n";
    rename($receipt_stage, $receipt)
        or die "cannot replace $receipt: $!; reinstall with install.sh\n";
' "$lock_dir/.scribe-install.lock" "$install_lock" "$staged" "$destination" \
  "$staged_receipt" "$receipt" ||
  fail "installation failed"
staged=
staged_receipt=
printf 'Installed Scribe %s to %s\n' "$version" "$destination"
