#!/bin/sh

# Exercise the installer against the native artifact without network access.
set -eu

artifact=$1
version=$2
asset=${artifact##*/}
case "$artifact" in
  /*) ;;
  *) artifact="$PWD/$artifact" ;;
esac

fixture=$(mktemp -d "${TMPDIR:-/tmp}/scribe-test-install.XXXXXX")
trap 'rm -rf "$fixture"' EXIT
# The installer reports physical paths. macOS temporary directories sit behind
# a symlink (/var -> /private/var), so compare against the resolved fixture.
fixture=$(cd "$fixture" && pwd -P)
mkdir "$fixture/bin" "$fixture/assets"
cp "$artifact" "$artifact.sha256" "$fixture/assets/"

# A throwaway signing pair for the signed checksum list: the installer
# trusts this public half through its acknowledged override, and the fake
# release below is signed with the private half.
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 \
  -out "$fixture/signing-private.pem" 2>/dev/null
openssl pkey -in "$fixture/signing-private.pem" -pubout \
  -out "$fixture/signing-public.pem"
printf '%s  %s\n' "$(cat "$artifact.sha256")" "$asset" \
  >"$fixture/assets/scribe-checksums.txt"
printf '# scribe-release %s\n' "$version" >>"$fixture/assets/scribe-checksums.txt"
openssl dgst -sha256 -sign "$fixture/signing-private.pem" \
  -out "$fixture/assets/scribe-checksums.txt.sig" \
  "$fixture/assets/scribe-checksums.txt"
export SCRIBE_RELEASE_PUBLIC_KEY_FILE="$fixture/signing-public.pem"
export SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1

cat >"$fixture/bin/curl" <<'FETCH'
#!/bin/sh
set -eu
while [ "$1" != "--output" ]; do shift; done
output=$2
url=$3
release=https://github.com/constellation-works/scribe/releases/download/"$EXPECTED_TAG"
case "$url" in
    "$release/$EXPECTED_ASSET")
        cp "$FIXTURE_ASSETS/${url##*/}" "$output"
        ;;
    "$release/$EXPECTED_ASSET.sha256")
        if [ "${CURL_MODE:-download}" = interrupt ]; then
            kill -TERM "$PPID"
            exit 0
        fi
        cp "$FIXTURE_ASSETS/${url##*/}" "$output"
        ;;
    "$release/scribe-checksums.txt" | "$release/scribe-checksums.txt.sig")
        cp "$FIXTURE_ASSETS/${url##*/}" "$output"
        ;;
    *)
        printf 'Unexpected installer URL: %s\n' "$url" >&2
        exit 1
        ;;
esac
FETCH
chmod +x "$fixture/bin/curl"

# Exercise the exact README bootstrap offline, including a tampered installer.
mkdir "$fixture/bootstrap"
mkdir "$fixture/bootstrap-tmp"
mkdir "$fixture/home"
printf 'caller installer\n' >"$fixture/bootstrap/install.sh"
printf 'caller checksum\n' >"$fixture/bootstrap/install.sh.sha256"
printf '#!/bin/sh\nprintf ran > "$BOOTSTRAP_MARKER"\n' >"$fixture/assets/install.sh"
if command -v sha256sum >/dev/null 2>&1; then
  sha256sum <"$fixture/assets/install.sh" | cut -d ' ' -f 1 >"$fixture/assets/install.sh.sha256"
else
  shasum -a 256 <"$fixture/assets/install.sh" | cut -d ' ' -f 1 >"$fixture/assets/install.sh.sha256"
fi
awk \
  '/^<summary>Install without npm<\/summary>$/ { quick=1; next } quick && /^```sh$/ { block=1; next } block && /^```$/ { exit } block { print }' \
  README.md >"$fixture/bootstrap.sh"
printf '#!/bin/sh\nexit 0\n' >"$fixture/bin/scribe"
chmod +x "$fixture/bin/scribe"
export SCRIBE_BOOTSTRAP_KEY="$fixture/signing-public.pem"
mv "$fixture/assets/scribe-checksums.txt" "$fixture/binary-list"
mv "$fixture/assets/scribe-checksums.txt.sig" "$fixture/binary-sig"
printf '%s  install.sh\n# scribe-release vX.Y.Z\n' "$(cat "$fixture/assets/install.sh.sha256")" \
  >"$fixture/assets/scribe-checksums.txt"
openssl dgst -sha256 -sign "$fixture/signing-private.pem" \
  -out "$fixture/assets/scribe-checksums.txt.sig" "$fixture/assets/scribe-checksums.txt"
export BOOTSTRAP_MARKER="$fixture/bootstrap/ran"
export HOME="$fixture/home"
export PATH="$fixture/bin:$PATH"
export EXPECTED_TAG=vX.Y.Z EXPECTED_ASSET=install.sh FIXTURE_ASSETS="$fixture/assets"
(cd "$fixture/bootstrap" &&
  TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=download sh "$fixture/bootstrap.sh")
test -f "$BOOTSTRAP_MARKER"
mv "$fixture/assets/scribe-checksums.txt.sig" "$fixture/good.sig"
mv "$fixture/assets/scribe-checksums.txt" "$fixture/good.list"
sed 's/^# scribe-release .*/# scribe-release v0.0.1/' "$fixture/good.list" \
  >"$fixture/assets/scribe-checksums.txt"
openssl dgst -sha256 -sign "$fixture/signing-private.pem" \
  -out "$fixture/assets/scribe-checksums.txt.sig" "$fixture/assets/scribe-checksums.txt"
mv "$BOOTSTRAP_MARKER" "$fixture/first-run"
if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=download \
  sh "$fixture/bootstrap.sh") >"$fixture/tag-error" 2>&1; then
  exit 1
fi
grep -F 'Missing or mismatched signed release tag' "$fixture/tag-error"
test ! -e "$BOOTSTRAP_MARKER"
cat "$fixture/good.list" >"$fixture/assets/scribe-checksums.txt"
head -n 1 "$fixture/good.list" >>"$fixture/assets/scribe-checksums.txt"
openssl dgst -sha256 -sign "$fixture/signing-private.pem" \
  -out "$fixture/assets/scribe-checksums.txt.sig" "$fixture/assets/scribe-checksums.txt"
if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=download \
  sh "$fixture/bootstrap.sh") >"$fixture/row-error" 2>&1; then
  exit 1
fi
grep -F 'Invalid signed installer identity' "$fixture/row-error"
test ! -e "$BOOTSTRAP_MARKER"
mv "$fixture/first-run" "$BOOTSTRAP_MARKER"
mv "$fixture/good.list" "$fixture/assets/scribe-checksums.txt"
mv "$fixture/assets/scribe-checksums.txt.sig" "$fixture/old.sig"
for state in missing invalid; do
  if [ "$state" = invalid ]; then printf invalid >"$fixture/assets/scribe-checksums.txt.sig"; fi
  printf untouched >"$BOOTSTRAP_MARKER"
  if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" \
    sh "$fixture/bootstrap.sh") >"$fixture/auth-error" 2>&1; then
    echo "Expected refusal with $state signature" >&2
    exit 1
  fi
  test "$(cat "$BOOTSTRAP_MARKER")" = untouched
done
mv "$fixture/good.sig" "$fixture/assets/scribe-checksums.txt.sig"
printf ran >"$BOOTSTRAP_MARKER"
test -z "$(find "$fixture/bootstrap-tmp" -mindepth 1 -print -quit)"

check_caller_files() {
  test "$(cat "$fixture/bootstrap/install.sh")" = 'caller installer'
  test "$(cat "$fixture/bootstrap/install.sh.sha256")" = 'caller checksum'
  test "$(find "$fixture/bootstrap" -mindepth 1 | wc -l | tr -d ' ')" = 3
}
check_caller_files

# Interrupt the exact README entry point during its checksum download. The
# installer is already staged, but the signal trap must still clean it up.
printf 'not-run' >"$BOOTSTRAP_MARKER"
if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=interrupt sh \
  "$fixture/bootstrap.sh") >"$fixture/bootstrap-interrupted" 2>&1; then
  printf 'Bootstrap succeeded after SIGTERM during the checksum download\n' >&2
  exit 1
fi
test "$(cat "$BOOTSTRAP_MARKER")" = 'not-run'
test -z "$(find "$fixture/bootstrap-tmp" -mindepth 1 -print -quit)"
printf 'ran' >"$BOOTSTRAP_MARKER"

printf 'printf tampered > "$BOOTSTRAP_MARKER"\n' >>"$fixture/assets/install.sh"
if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=download sh \
  "$fixture/bootstrap.sh") >"$fixture/bootstrap-error" 2>&1; then
  printf 'Bootstrap accepted an invalid installer checksum\n' >&2
  exit 1
fi
grep -F 'Installer SHA-256 mismatch' "$fixture/bootstrap-error"
test "$(cat "$BOOTSTRAP_MARKER")" = ran
test -z "$(find "$fixture/bootstrap-tmp" -mindepth 1 -print -quit)"
check_caller_files
# A matching sidecar still needs an authenticated entry for these exact bytes.
openssl dgst -sha256 -r "$fixture/assets/install.sh" | cut -d ' ' -f 1 \
  >"$fixture/assets/install.sh.sha256"
if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=download sh \
  "$fixture/bootstrap.sh") >"$fixture/bootstrap-error" 2>&1; then
  echo 'Expected refusal for a digest outside the signed list' >&2
  exit 1
fi
grep -F 'Installer signed digest mismatch' "$fixture/bootstrap-error"
test "$(cat "$BOOTSTRAP_MARKER")" = ran
test -z "$(find "$fixture/bootstrap-tmp" -mindepth 1 -print -quit)"
check_caller_files
mv "$fixture/assets/install.sh.sha256" "$fixture/assets/saved-checksum"
if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=download sh \
  "$fixture/bootstrap.sh") >"$fixture/bootstrap-error" 2>&1; then
  printf 'Bootstrap accepted a failed checksum download\n' >&2
  exit 1
fi
test "$(cat "$BOOTSTRAP_MARKER")" = ran
test -z "$(find "$fixture/bootstrap-tmp" -mindepth 1 -print -quit)"
check_caller_files

export PATH="$fixture/bin:$PATH"
mv "$fixture/binary-list" "$fixture/assets/scribe-checksums.txt"
mv "$fixture/binary-sig" "$fixture/assets/scribe-checksums.txt.sig"
export EXPECTED_TAG="$version" EXPECTED_ASSET="$asset" FIXTURE_ASSETS="$fixture/assets"
export SCRIBE_INSTALL_DIR="$fixture/install"

sh install.sh "$version"
installed="$SCRIBE_INSTALL_DIR/scribe"
test "$("$installed" --version)" = "scribe ${version#v}"
cmp "$artifact" "$installed"
# The receipt beside the binary holds the digest of what the installer wrote,
# which is how `scribe update` knows it may replace it.
if command -v sha256sum >/dev/null 2>&1; then
  installed_digest=$(sha256sum <"$installed" | cut -d ' ' -f 1)
else
  installed_digest=$(shasum -a 256 <"$installed" | cut -d ' ' -f 1)
fi
test "$(cat "$SCRIBE_INSTALL_DIR/.scribe-installed.sha256")" = "$installed_digest"

# Invalid receipt destinations must be refused before replacing the binary.
receipt="$SCRIBE_INSTALL_DIR/.scribe-installed.sha256"
printf 'existing executable\n' >"$installed"
cp "$installed" "$fixture/prior-scribe"
printf 'receipt symlink target\n' >"$fixture/receipt-target"
rm "$receipt"
ln -s "$fixture/receipt-target" "$receipt"
if sh install.sh "$version" >"$fixture/receipt-symlink-error" 2>&1; then
  printf 'Installer accepted a symlink receipt destination\n' >&2
  exit 1
fi
grep -F "refusing to replace $receipt" "$fixture/receipt-symlink-error"
test -L "$receipt"
cmp "$fixture/prior-scribe" "$installed"
test "$(cat "$fixture/receipt-target")" = 'receipt symlink target'
rm "$receipt"

mkdir "$receipt"
if sh install.sh "$version" >"$fixture/receipt-directory-error" 2>&1; then
  printf 'Installer accepted a directory receipt destination\n' >&2
  exit 1
fi
grep -F "refusing to replace $receipt" "$fixture/receipt-directory-error"
test -d "$receipt"
cmp "$fixture/prior-scribe" "$installed"
rmdir "$receipt"

cp "$artifact" "$installed"
printf '%s\n' "$installed_digest" >"$receipt"

# A separately held update lock must prevent the installer from replacing
# either file. The parent holds it while the installer runs to completion.
perl -e '
    use strict; use warnings; use Fcntl qw(:DEFAULT :flock);
    my ($lock, $version) = @ARGV;
    sysopen(my $fh, $lock, O_RDWR) or die $!;
    flock($fh, LOCK_EX) or die $!;
    system("sh", "install.sh", $version) != 0 or die "installer ignored lock\n";
' "$SCRIBE_INSTALL_DIR/.scribe-install.lock" "$version"
cmp "$artifact" "$installed"
test "$(cat "$SCRIBE_INSTALL_DIR/.scribe-installed.sha256")" = "$installed_digest"

# A preceding-generation writer holds the parent lock through both writes.
perl -e '
    use strict; use warnings; use Fcntl qw(:DEFAULT :flock);
    my ($lock, $version) = @ARGV;
    sysopen(my $fh, $lock, O_RDWR | O_CREAT, 0600) or die $!;
    flock($fh, LOCK_EX) or die $!;
    system("sh", "install.sh", $version) != 0 or die "installer ignored preceding lock\n";
' "$(dirname "$SCRIBE_INSTALL_DIR")/.scribe-install.lock" "$version"
cmp "$artifact" "$installed"
test "$(cat "$receipt")" = "$installed_digest"

# The lock is in the install directory, so a parent the caller cannot write
# does not matter, and an aliased path to the directory holds the same lock.
mkdir -p "$fixture/locked-parent/bin"
chmod 0555 "$fixture/locked-parent"
ln -s "$fixture/locked-parent/bin" "$fixture/alias"
SCRIBE_INSTALL_DIR="$fixture/alias" sh install.sh "$version"
cmp "$artifact" "$fixture/locked-parent/bin/scribe"
test -f "$fixture/locked-parent/bin/.scribe-install.lock"
test ! -e "$fixture/locked-parent/.scribe-install.lock"
SCRIBE_INSTALL_DIR="$fixture/alias" perl -e '
    use strict; use warnings; use Fcntl qw(:DEFAULT :flock);
    my ($lock, $version) = @ARGV;
    sysopen(my $fh, $lock, O_RDWR) or die $!;
    flock($fh, LOCK_EX) or die $!;
    system("sh", "install.sh", $version) != 0 or die "installer ignored lock through an alias\n";
' "$fixture/locked-parent/bin/.scribe-install.lock" "$version"
chmod 0755 "$fixture/locked-parent"

# A read-only filesystem fails the creation of an absent legacy lock with
# EROFS, not EACCES. A real read-only mount needs privileges this harness does
# not have, so PERL5OPT loads a module that makes sysopen fail with the named
# errno for one path. The installer otherwise runs unchanged.
perl_fault="$fixture/perl-fault"
mkdir "$perl_fault"
cat >"$perl_fault/ScribeFault.pm" <<'PERL'
package ScribeFault;
use strict;
use warnings;
use Errno qw(EACCES EROFS);

BEGIN {
    *CORE::GLOBAL::sysopen = sub (*$$;$) {
        my $path = $ENV{SCRIBE_FAULT_PATH};
        if (defined $path && $_[1] eq $path) {
            $! = ($ENV{SCRIBE_FAULT_ERRNO} // '') eq 'EACCES' ? EACCES() : EROFS();
            return 0;
        }
        return @_ > 3
            ? CORE::sysopen($_[0], $_[1], $_[2], $_[3])
            : CORE::sysopen($_[0], $_[1], $_[2]);
    };
}

1;
PERL

fault_install() {
  SCRIBE_FAULT_ERRNO=$1 SCRIBE_FAULT_PATH=$2 SCRIBE_INSTALL_DIR=$3 \
    PERL5OPT="-I$perl_fault -MScribeFault" sh install.sh "$version"
}

# An absent legacy lock that cannot be created on a read-only filesystem is
# skipped, as a permission denial is: the installation lock alone serializes.
read_only="$fixture/read-only-parent"
mkdir -p "$read_only/bin"
fault_install EROFS "$read_only/.scribe-install.lock" "$read_only/bin"
cmp "$artifact" "$read_only/bin/scribe"
test "$(cat "$read_only/bin/.scribe-installed.sha256")" = "$installed_digest"
test ! -e "$read_only/.scribe-install.lock"

# An existing legacy lock is never skipped, whatever errno opening it fails
# with. The installer refuses before writing, so the prior binary stays.
for errno in EROFS EACCES; do
  refused="$fixture/refused-$errno"
  mkdir -p "$refused/bin"
  printf 'prior\n' >"$refused/bin/scribe"
  : >"$refused/.scribe-install.lock"
  if fault_install "$errno" "$refused/.scribe-install.lock" "$refused/bin" >"$refused.log" \
    2>&1; then
    printf 'Installer skipped an existing legacy lock that failed with %s\n' "$errno" >&2
    exit 1
  fi
  grep -F 'cannot open installation lock' "$refused.log"
  test "$(cat "$refused/bin/scribe")" = prior
  test ! -e "$refused/bin/.scribe-installed.sha256"
done

# A symlink at the legacy path is unsafe rather than absent, so it is refused.
symlinked="$fixture/symlinked-parent"
mkdir -p "$symlinked/bin"
printf 'prior\n' >"$symlinked/bin/scribe"
printf 'elsewhere\n' >"$fixture/symlink-target"
ln -s "$fixture/symlink-target" "$symlinked/.scribe-install.lock"
if SCRIBE_INSTALL_DIR="$symlinked/bin" sh install.sh "$version" >"$symlinked.log" 2>&1; then
  printf 'Installer accepted a symlinked legacy lock\n' >&2
  exit 1
fi
grep -F 'cannot open installation lock' "$symlinked.log"
test "$(cat "$symlinked/bin/scribe")" = prior
test "$(cat "$fixture/symlink-target")" = elsewhere

# Run with a PATH lacking checksum tools to cover the installer's prerequisite refusal.
system_grep=$(command -v grep)
system_uname=$(command -v uname)
export SYSTEM_GREP="$system_grep" SYSTEM_UNAME="$system_uname"
mkdir "$fixture/no-checksum-bin"
cp "$fixture/bin/curl" "$fixture/no-checksum-bin/curl"
cat >"$fixture/no-checksum-bin/grep" <<'WRAPPER'
#!/bin/sh
exec "$SYSTEM_GREP" "$@"
WRAPPER
cat >"$fixture/no-checksum-bin/uname" <<'WRAPPER'
#!/bin/sh
exec "$SYSTEM_UNAME" "$@"
WRAPPER
chmod +x "$fixture/no-checksum-bin/grep" "$fixture/no-checksum-bin/uname"
if PATH="$fixture/no-checksum-bin" /bin/sh install.sh "$version" \
  >"$fixture/missing-checksum-error" 2>&1; then
  printf 'Installer accepted a PATH without a checksum utility\n' >&2
  exit 1
fi
grep -F 'sha256sum or shasum is required' "$fixture/missing-checksum-error"
cmp "$artifact" "$installed"

# The same signed list cannot authorize a different requested version.
if EXPECTED_TAG=v999.998.997 sh install.sh v999.998.997 >"$fixture/tag-error" 2>&1; then
  echo "Expected refusal of a different signed release" >&2
  exit 1
fi
grep -F 'signed release tag mismatch' "$fixture/tag-error"
cmp "$artifact" "$installed"

# An entry must be a digest, two spaces and the bare file name.
cp "$fixture/assets/scribe-checksums.txt" "$fixture/valid-list"
cp "$fixture/assets/scribe-checksums.txt.sig" "$fixture/valid-sig"
for row in "  dist/$asset" " *$asset" "  $asset extra"; do
  {
    printf '%s%s\n' "$(cat "$artifact.sha256")" "$row"
    printf '# scribe-release %s\n' "$version"
  } >"$fixture/assets/scribe-checksums.txt"
  openssl dgst -sha256 -sign "$fixture/signing-private.pem" \
    -out "$fixture/assets/scribe-checksums.txt.sig" "$fixture/assets/scribe-checksums.txt"
  if sh install.sh "$version" >"$fixture/identity-error" 2>&1; then
    printf 'Installer accepted a malformed checksum row\n' >&2
    exit 1
  fi
  grep -F 'missing or ambiguous signed checksum' "$fixture/identity-error"
  cmp "$artifact" "$installed"
done
mv "$fixture/valid-list" "$fixture/assets/scribe-checksums.txt"
mv "$fixture/valid-sig" "$fixture/assets/scribe-checksums.txt.sig"

# A checksum list whose signature does not verify must be refused before
# replacing the previously installed binary.
cp "$fixture/assets/scribe-checksums.txt.sig" "$fixture/saved-signature"
printf 'X' | dd of="$fixture/assets/scribe-checksums.txt.sig" bs=1 seek=0 \
  count=1 conv=notrunc 2>/dev/null
if sh install.sh "$version" >"$fixture/signature-error" 2>&1; then
  printf 'Installer accepted an invalid checksum signature\n' >&2
  exit 1
fi
grep -F 'release checksum signature verification failed' "$fixture/signature-error"
cmp "$artifact" "$installed"
cp "$fixture/saved-signature" "$fixture/assets/scribe-checksums.txt.sig"

# A signed list with a second row for the asset is ambiguous and must be
# refused before replacing the installed binary, whether the rows agree or
# conflict and however the names are spelled. A unique row still installs.
cp "$fixture/assets/scribe-checksums.txt" "$fixture/saved-checksums"
cp "$fixture/assets/scribe-checksums.txt.sig" "$fixture/saved-signature"
real_digest=$(cat "$artifact.sha256")
for duplicate in \
  "$real_digest  $asset" \
  "$(printf '%064d' 0)  $asset" \
  "$real_digest *./dist/$asset"; do
  {
    cat "$fixture/saved-checksums"
    printf '%s\n' "$duplicate"
  } >"$fixture/assets/scribe-checksums.txt"
  openssl dgst -sha256 -sign "$fixture/signing-private.pem" \
    -out "$fixture/assets/scribe-checksums.txt.sig" \
    "$fixture/assets/scribe-checksums.txt"
  if sh install.sh "$version" >"$fixture/duplicate-error" 2>&1; then
    printf 'Installer accepted a duplicate checksum row\n' >&2
    exit 1
  fi
  grep -F 'more than one checksum' "$fixture/duplicate-error"
  cmp "$artifact" "$installed"
done

# The same duplicate as an unterminated last row must be refused too, and a
# signed list in CRLF form is refused whole, so install.sh and `scribe update`
# agree on it. An unterminated sole row still installs.
sign_checksums() {
  openssl dgst -sha256 -sign "$fixture/signing-private.pem" \
    -out "$fixture/assets/scribe-checksums.txt.sig" \
    "$fixture/assets/scribe-checksums.txt"
}
{
  cat "$fixture/saved-checksums"
  printf '%s  %s' "$(printf '%064d' 0)" "$asset"
} >"$fixture/assets/scribe-checksums.txt"
sign_checksums
if sh install.sh "$version" >"$fixture/duplicate-error" 2>&1; then
  printf 'Installer accepted an unterminated duplicate checksum row\n' >&2
  exit 1
fi
grep -F 'more than one checksum' "$fixture/duplicate-error"
cmp "$artifact" "$installed"
printf '# scribe-release %s\n%s  %s' "$version" "$real_digest" "$asset" \
  >"$fixture/assets/scribe-checksums.txt"
sign_checksums
sh install.sh "$version" >/dev/null
cmp "$artifact" "$installed"
for crlf_list in \
  "$(printf '%s  %s\r\n' "$real_digest" "$asset")" \
  "$(printf '%s  %s\r\n%s  %s\r\n' "$real_digest" "$asset" "$real_digest" "$asset")"; do
  printf '# scribe-release %s\n%s\n' "$version" "$crlf_list" \
    >"$fixture/assets/scribe-checksums.txt"
  sign_checksums
  if sh install.sh "$version" >"$fixture/crlf-error" 2>&1; then
    printf 'Installer accepted a CRLF checksum list\n' >&2
    exit 1
  fi
  grep -F 'carriage return' "$fixture/crlf-error"
  cmp "$artifact" "$installed"
done

cp "$fixture/saved-checksums" "$fixture/assets/scribe-checksums.txt"
cp "$fixture/saved-signature" "$fixture/assets/scribe-checksums.txt.sig"
sh install.sh "$version" >/dev/null
cmp "$artifact" "$installed"

# A bad download must fail before replacing the previously installed binary.
printf 'damaged\n' >>"$fixture/assets/$asset"
if sh install.sh "$version" >"$fixture/error" 2>&1; then
  printf 'Installer accepted an invalid checksum\n' >&2
  exit 1
fi
grep -F 'SHA-256 mismatch' "$fixture/error"
cmp "$artifact" "$installed"
