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

cat > "$fixture/bin/curl" <<'FETCH'
#!/bin/sh
set -eu
while [ "$1" != "--output" ]; do shift; done
output=$2
url=$3
case "$url" in
    https://github.com/constellation-works/scribe/releases/download/"$EXPECTED_TAG"/"$EXPECTED_ASSET")
        cp "$FIXTURE_ASSETS/${url##*/}" "$output"
        ;;
    https://github.com/constellation-works/scribe/releases/download/"$EXPECTED_TAG"/"$EXPECTED_ASSET".sha256)
        if [ "${CURL_MODE:-download}" = interrupt ]; then
            kill -TERM "$PPID"
            exit 0
        fi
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
printf 'caller installer\n' > "$fixture/bootstrap/install.sh"
printf 'caller checksum\n' > "$fixture/bootstrap/install.sh.sha256"
printf '#!/bin/sh\nprintf ran > "$BOOTSTRAP_MARKER"\n' > "$fixture/assets/install.sh"
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum < "$fixture/assets/install.sh" | cut -d ' ' -f 1 > "$fixture/assets/install.sh.sha256"
else
    shasum -a 256 < "$fixture/assets/install.sh" | cut -d ' ' -f 1 > "$fixture/assets/install.sh.sha256"
fi
awk '/^<summary>Install without npm<\/summary>$/ { quick=1; next } quick && /^```sh$/ { block=1; next } block && /^```$/ { exit } block { print }' README.md > "$fixture/bootstrap.sh"
printf '#!/bin/sh\nexit 0\n' > "$fixture/bin/scribe"
chmod +x "$fixture/bin/scribe"
export BOOTSTRAP_MARKER="$fixture/bootstrap/ran"
export HOME="$fixture/home"
export PATH="$fixture/bin:$PATH"
export EXPECTED_TAG=vX.Y.Z EXPECTED_ASSET=install.sh FIXTURE_ASSETS="$fixture/assets"
(cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=download sh "$fixture/bootstrap.sh")
test -f "$BOOTSTRAP_MARKER"
test -z "$(find "$fixture/bootstrap-tmp" -mindepth 1 -print -quit)"
check_caller_files() {
    test "$(cat "$fixture/bootstrap/install.sh")" = 'caller installer'
    test "$(cat "$fixture/bootstrap/install.sh.sha256")" = 'caller checksum'
    test "$(find "$fixture/bootstrap" -mindepth 1 | wc -l | tr -d ' ')" = 3
}
check_caller_files

# Interrupt the exact README entry point during its checksum download. The
# installer is already staged, but the signal trap must still clean it up.
printf 'not-run' > "$BOOTSTRAP_MARKER"
if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=interrupt sh "$fixture/bootstrap.sh") > "$fixture/bootstrap-interrupted" 2>&1; then
    printf 'Bootstrap succeeded after SIGTERM during the checksum download\n' >&2
    exit 1
fi
test "$(cat "$BOOTSTRAP_MARKER")" = 'not-run'
test -z "$(find "$fixture/bootstrap-tmp" -mindepth 1 -print -quit)"
printf 'ran' > "$BOOTSTRAP_MARKER"

printf 'printf tampered > "$BOOTSTRAP_MARKER"\n' >> "$fixture/assets/install.sh"
if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=download sh "$fixture/bootstrap.sh") > "$fixture/bootstrap-error" 2>&1; then
    printf 'Bootstrap accepted an invalid installer checksum\n' >&2
    exit 1
fi
grep -F 'Installer SHA-256 mismatch' "$fixture/bootstrap-error"
test "$(cat "$BOOTSTRAP_MARKER")" = ran
test -z "$(find "$fixture/bootstrap-tmp" -mindepth 1 -print -quit)"
check_caller_files
mv "$fixture/assets/install.sh.sha256" "$fixture/assets/saved-checksum"
if (cd "$fixture/bootstrap" && TMPDIR="$fixture/bootstrap-tmp" CURL_MODE=download sh "$fixture/bootstrap.sh") > "$fixture/bootstrap-error" 2>&1; then
    printf 'Bootstrap accepted a failed checksum download\n' >&2
    exit 1
fi
test "$(cat "$BOOTSTRAP_MARKER")" = ran
test -z "$(find "$fixture/bootstrap-tmp" -mindepth 1 -print -quit)"
check_caller_files

export PATH="$fixture/bin:$PATH"
export EXPECTED_TAG="$version" EXPECTED_ASSET="$asset" FIXTURE_ASSETS="$fixture/assets"
export SCRIBE_INSTALL_DIR="$fixture/install"

sh install.sh "$version"
installed="$SCRIBE_INSTALL_DIR/scribe"
test "$("$installed" --version)" = "scribe ${version#v}"
cmp "$artifact" "$installed"
# The receipt beside the binary holds the digest of what the installer wrote,
# which is how `scribe update` knows it may replace it.
if command -v sha256sum >/dev/null 2>&1; then
    installed_digest=$(sha256sum < "$installed" | cut -d ' ' -f 1)
else
    installed_digest=$(shasum -a 256 < "$installed" | cut -d ' ' -f 1)
fi
test "$(cat "$SCRIBE_INSTALL_DIR/.scribe-installed.sha256")" = "$installed_digest"

# Invalid receipt destinations must be refused before replacing the binary.
receipt="$SCRIBE_INSTALL_DIR/.scribe-installed.sha256"
printf 'existing executable\n' > "$installed"
cp "$installed" "$fixture/prior-scribe"
printf 'receipt symlink target\n' > "$fixture/receipt-target"
rm "$receipt"
ln -s "$fixture/receipt-target" "$receipt"
if sh install.sh "$version" > "$fixture/receipt-symlink-error" 2>&1; then
    printf 'Installer accepted a symlink receipt destination\n' >&2
    exit 1
fi
grep -F "refusing to replace $receipt" "$fixture/receipt-symlink-error"
test -L "$receipt"
cmp "$fixture/prior-scribe" "$installed"
test "$(cat "$fixture/receipt-target")" = 'receipt symlink target'
rm "$receipt"

mkdir "$receipt"
if sh install.sh "$version" > "$fixture/receipt-directory-error" 2>&1; then
    printf 'Installer accepted a directory receipt destination\n' >&2
    exit 1
fi
grep -F "refusing to replace $receipt" "$fixture/receipt-directory-error"
test -d "$receipt"
cmp "$fixture/prior-scribe" "$installed"
rmdir "$receipt"

cp "$artifact" "$installed"
printf '%s\n' "$installed_digest" > "$receipt"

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

# Run with a PATH lacking checksum tools to cover the installer's prerequisite refusal.
system_grep=$(command -v grep)
system_uname=$(command -v uname)
export SYSTEM_GREP="$system_grep" SYSTEM_UNAME="$system_uname"
mkdir "$fixture/no-checksum-bin"
cp "$fixture/bin/curl" "$fixture/no-checksum-bin/curl"
cat > "$fixture/no-checksum-bin/grep" <<'WRAPPER'
#!/bin/sh
exec "$SYSTEM_GREP" "$@"
WRAPPER
cat > "$fixture/no-checksum-bin/uname" <<'WRAPPER'
#!/bin/sh
exec "$SYSTEM_UNAME" "$@"
WRAPPER
chmod +x "$fixture/no-checksum-bin/grep" "$fixture/no-checksum-bin/uname"
if PATH="$fixture/no-checksum-bin" /bin/sh install.sh "$version" > "$fixture/missing-checksum-error" 2>&1; then
    printf 'Installer accepted a PATH without a checksum utility\n' >&2
    exit 1
fi
grep -F 'sha256sum or shasum is required' "$fixture/missing-checksum-error"
cmp "$artifact" "$installed"

# A bad download must fail before replacing the previously installed binary.
printf 'damaged\n' >> "$fixture/assets/$asset"
if sh install.sh "$version" > "$fixture/error" 2>&1; then
    printf 'Installer accepted an invalid checksum\n' >&2
    exit 1
fi
grep -F 'SHA-256 mismatch' "$fixture/error"
cmp "$artifact" "$installed"
