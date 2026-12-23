#!/usr/bin/env bash
# Smoke the Scribe npm package: the unpublished candidate or a published version.
#
#   scripts/smoke-npm-install.sh --local-package-check
#       Pack npm/, inspect the tarball and install it into a temporary prefix.
#       Its postinstall downloads a fixture binary from an offline stand-in for
#       the GitHub Release, and the `scribe` command is driven against it. A
#       damaged download must fail the install. No network and no native binary.
#   scripts/smoke-npm-install.sh --local-binary-check PATH
#       Install the packed candidate the same way, serving a built native binary
#       (for example target/release/scribe) as the release asset, and compare the
#       `scribe` command with that binary, version included. No network.
#   scripts/smoke-npm-install.sh VERSION
#       Install the published package at exactly VERSION from the npm registry,
#       let its postinstall download from the GitHub Release, and check the
#       binary's version and its SHA-256 against the release's sidecar. VERSION
#       is a plain MAJOR.MINOR.PATCH, with or without a leading v.
#
# Pass: exit 0 and a final PASS line. Fail: non-zero with the failing check.
# Usage errors and missing tools exit 2. Supported: macOS and glibc-based Linux
# on arm64 or x86_64. HOME, the npm cache and configuration, the install prefix
# and Scribe's data directory are all temporary.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PKG_JSON="$ROOT/npm/package.json"
REPOSITORY_URL="https://github.com/constellation-works/scribe"

usage() {
  echo "usage: $0 --local-package-check | --local-binary-check PATH | VERSION" >&2
  exit 2
}

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

require_bin() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "smoke-npm-install: required binary '$1' not on PATH" >&2
    exit 2
  }
}

assert_equal() {
  local label="$1" expected="$2" actual="$3"
  if [[ "$actual" != "$expected" ]]; then
    fail "$label: expected '$expected', got '$actual'"
  fi
  echo "ok: $label => $(printf '%s' "$actual" | tr '\n' ' ')"
}

workspace_version() {
  awk '
    /^\[/ { in_package = ($0 == "[workspace.package]") }
    in_package && /^version[ ]*=/ { split($0, parts, "\""); print parts[2]; exit }
  ' "$ROOT/Cargo.toml"
}

digest_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum <"$1" | cut -d ' ' -f 1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 <"$1" | cut -d ' ' -f 1
  else
    fail "sha256sum or shasum is required"
  fi
}

host_target() {
  local arch
  case "$(uname -m)" in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "unsupported CPU architecture: $(uname -m)" ;;
  esac
  case "$(uname -s)" in
    Darwin) echo "$arch-apple-darwin" ;;
    Linux) echo "$arch-unknown-linux-gnu" ;;
    *) fail "unsupported OS: $(uname -s)" ;;
  esac
}

# A tarball must hold no ELF or Mach-O file, and at least one file.
assert_no_native_binary() {
  local tarball="$1" unpacked file magic count=0
  unpacked="$(mktemp -d "$SCRATCH/unpacked.XXXXXX")"
  tar -xzf "$tarball" -C "$unpacked"
  while IFS= read -r -d '' file; do
    magic="$(od -An -N4 -tx1 "$file" | tr -d ' \n')"
    case "$magic" in
      7f454c46 | cffaedfe | cefaedfe | feedfacf | feedface | cafebabe)
        fail "the package holds a native binary: ${file#"$unpacked"/}"
        ;;
    esac
    count=$((count + 1))
  done < <(find "$unpacked" -type f -print0)
  [[ "$count" -gt 0 ]] || fail "the package archive holds no file: $tarball"
  echo "ok: no native binary among $count packed files"
}

pack_candidate() {
  assert_equal "package version equals workspace version" "$(workspace_version)" "$PKG_VERSION"
  mkdir -p "$SCRATCH/pack"
  cp -R "$ROOT/npm" "$SCRATCH/npm"
  openssl genrsa -out "$SCRATCH/test.pem" 2048 2>/dev/null
  openssl rsa -in "$SCRATCH/test.pem" -pubout \
    -out "$SCRATCH/npm/scripts/release-signing.pub" 2>/dev/null
  (cd "$SCRATCH" && npm pack ./npm --ignore-scripts --offline --loglevel=error \
    --pack-destination "$SCRATCH/pack" >/dev/null)
  TARBALL="$SCRATCH/pack/$(echo "$NPM_PKG" | sed -e 's/^@//' -e 's#/#-#')-$PKG_VERSION.tgz"
  [[ -f "$TARBALL" ]] || fail "npm pack did not produce $TARBALL"
  local listing
  listing="$(tar -tzf "$TARBALL" | LC_ALL=C sort | tr '\n' ' ')"
  assert_equal "packed files" \
    "package/LICENSE package/README.md package/bin/scribe.js package/package.json package/scripts/install-binary.js package/scripts/release-signing.pub " \
    "$listing"
  assert_no_native_binary "$TARBALL"
}

# An offline stand-in for the GitHub Release of this package version: serve $1
# as this host's asset with its sidecar. The preload replaces only Node's HTTPS
# transport; the installer's URL, digest check and install run unchanged.
make_offline_release() {
  local binary="$1"
  ASSET="scribe-$(host_target)"
  RELEASE_URL="$REPOSITORY_URL/releases/download/v$PKG_VERSION"
  ASSETS="$SCRATCH/assets"
  REQUEST_LOG="$SCRATCH/requests"
  mkdir -p "$ASSETS"
  cp "$binary" "$ASSETS/$ASSET"
  digest_of "$ASSETS/$ASSET" >"$ASSETS/$ASSET.sha256"
  printf '%s  %s\n' "$(digest_of "$binary")" "$ASSET" >"$ASSETS/scribe-checksums.txt"
  printf '# scribe-release v%s\n' "$PKG_VERSION" >>"$ASSETS/scribe-checksums.txt"
  openssl dgst -sha256 -sign "$SCRATCH/test.pem" \
    -out "$ASSETS/scribe-checksums.txt.sig" "$ASSETS/scribe-checksums.txt"
  cat >"$SCRATCH/offline-release.cjs" <<'PRELOAD'
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const https = require('node:https');
const { EventEmitter } = require('node:events');
const { Readable } = require('node:stream');

https.get = (url, options, callback) => {
  const href = String(url);
  fs.appendFileSync(process.env.SMOKE_REQUEST_LOG, `${href}\n`);
  const prefix = `${process.env.SMOKE_RELEASE_URL}/`;
  const name = href.startsWith(prefix) ? href.slice(prefix.length) : '';
  const file = path.join(process.env.SMOKE_ASSETS, name);
  const found = /^[A-Za-z0-9_.-]+$/.test(name) && fs.existsSync(file);
  const response = Readable.from([found ? fs.readFileSync(file) : Buffer.from('missing')]);
  response.statusCode = found ? 200 : 404;
  response.headers = {};
  const request = new EventEmitter();
  request.setTimeout = () => request;
  process.nextTick(() => callback(response));
  return request;
};
PRELOAD
}

# Run a command with the offline release in place of the network.
offline() {
  NODE_OPTIONS="--require \"$SCRATCH/offline-release.cjs\"" \
    SMOKE_ASSETS="$ASSETS" SMOKE_RELEASE_URL="$RELEASE_URL" SMOKE_REQUEST_LOG="$REQUEST_LOG" \
    "$@"
}

# Exercise the recovery command with the verified archive's absolute path.
install_candidate() {
  cp "$TARBALL" "$SCRATCH/scribe-npm-$PKG_VERSION.tgz"
  (
    cd "$SCRATCH"
    export npm_config_prefix="$1"
    offline npm install -g --offline --allow-scripts="$PWD/scribe-npm-$PKG_VERSION.tgz" \
      "./scribe-npm-$PKG_VERSION.tgz"
  )
}

# The installed command and binary of prefix $1.
locate_install() {
  CLI="$1/bin/scribe"
  INSTALLED="$1/lib/node_modules/$NPM_PKG/binaries/scribe"
  [[ -x "$CLI" ]] || fail "the installed package did not expose a scribe command"
}

check_postinstall() {
  local prefix="$1"
  : >"$REQUEST_LOG"
  install_candidate "$prefix"
  locate_install "$prefix"
  [[ -x "$INSTALLED" ]] || fail "postinstall did not install an executable binary"
  assert_equal "postinstall requests the v$PKG_VERSION release assets" \
    "$(printf '%s\n' "$RELEASE_URL/$ASSET.sha256" \
      "$RELEASE_URL/scribe-checksums.txt" "$RELEASE_URL/scribe-checksums.txt.sig" \
      "$RELEASE_URL/$ASSET")" \
    "$(cat "$REQUEST_LOG")"
  assert_equal "installed binary SHA-256 equals the sidecar" \
    "$(cat "$ASSETS/$ASSET.sha256")" "$(digest_of "$INSTALLED")"
}

local_package_check() {
  pack_candidate

  local fixture="$SCRATCH/fixture-scribe"
  cat >"$fixture" <<FIXTURE
#!/bin/sh
case "\${1:-}" in
  --version) echo "scribe $PKG_VERSION" ;;
  exit-status) exit "\$2" ;;
  copy-stdin) cat ;;
  *) for arg in "\$@"; do printf '[%s]\n' "\$arg"; done ;;
esac
FIXTURE
  chmod +x "$fixture"
  make_offline_release "$fixture"

  check_postinstall "$SCRATCH/prefix"
  assert_equal "scribe --version" "scribe $PKG_VERSION" "$("$CLI" --version)"
  assert_equal "argument forwarding" "$(printf '[a b]\n[--c]\n[]')" "$("$CLI" 'a b' --c '')"
  assert_equal "standard input" "from stdin" "$(echo 'from stdin' | "$CLI" copy-stdin)"
  local status=0
  "$CLI" exit-status 7 || status=$?
  assert_equal "exit status" "7" "$status"

  # Without postinstall (--ignore-scripts, or npm 12's default) the first run
  # downloads and verifies the same assets.
  offline npm install --global --prefix "$SCRATCH/prefix-lazy" --offline --no-audit --no-fund \
    --ignore-scripts --loglevel=error "$TARBALL"
  locate_install "$SCRATCH/prefix-lazy"
  [[ ! -e "$INSTALLED" ]] || fail "--ignore-scripts still installed a binary"
  assert_equal "first run without postinstall" "scribe $PKG_VERSION" \
    "$(offline "$CLI" --version)"
  assert_equal "first run installed the verified binary" \
    "$(cat "$ASSETS/$ASSET.sha256")" "$(digest_of "$INSTALLED")"

  # A damaged binary fails the install and leaves nothing to run.
  echo damaged >>"$ASSETS/$ASSET"
  status=0
  install_candidate "$SCRATCH/prefix-damaged" >"$SCRATCH/damaged.log" 2>&1 || status=$?
  [[ "$status" -ne 0 ]] || fail "the install accepted a damaged binary"
  grep -F "SHA-256 mismatch for $ASSET" "$SCRATCH/damaged.log" >/dev/null ||
    fail "the damaged install did not report the mismatch: $(cat "$SCRATCH/damaged.log")"
  assert_equal "binaries left by a damaged download" "" \
    "$(find "$SCRATCH/prefix-damaged" -path '*/binaries/*' 2>/dev/null)"

  echo "PASS: local package check ($NPM_PKG@$PKG_VERSION)"
}

# The command and the binary given the same arguments must produce the same
# standard output, standard error and exit status.
assert_same_as_binary() {
  local label="$1" binary="$2" binary_status=0 command_status=0
  shift 2
  "$binary" "$@" >"$SCRATCH/binary.out" 2>"$SCRATCH/binary.err" || binary_status=$?
  "$CLI" "$@" >"$SCRATCH/command.out" 2>"$SCRATCH/command.err" || command_status=$?
  assert_equal "$label: exit status" "$binary_status" "$command_status"
  cmp "$SCRATCH/binary.out" "$SCRATCH/command.out" || fail "$label: standard output differs"
  cmp "$SCRATCH/binary.err" "$SCRATCH/command.err" || fail "$label: standard error differs"
  echo \
    "ok: $label: streams match the binary ($(wc -c <"$SCRATCH/command.out" | tr -d ' ') bytes out)"
}

local_binary_check() {
  local binary="$1"
  assert_equal "binary version equals package version" "scribe $PKG_VERSION" \
    "$("$binary" --version)"
  pack_candidate
  make_offline_release "$binary"
  check_postinstall "$SCRATCH/prefix"
  assert_equal "scribe --version through the command" "scribe $PKG_VERSION" "$("$CLI" --version)"
  assert_same_as_binary "scribe --help" "$binary" --help
  assert_same_as_binary "scribe entry tag list --json" "$binary" entry tag list --json
  assert_same_as_binary "usage error" "$binary" --no-such-flag
  echo "PASS: local binary check ($binary through $NPM_PKG@$PKG_VERSION)"
}

published_check() {
  local version="$1" target registry_version sidecar tarball prefix="$SCRATCH/prefix"
  require_bin curl
  target="$(host_target)"

  echo "--- step 1: the registry has $NPM_PKG@$version, without a native binary ---"
  registry_version="$(npm view "$NPM_PKG@$version" version)"
  assert_equal "registry version" "$version" "$registry_version"
  mkdir -p "$SCRATCH/pack"
  npm pack "$NPM_PKG@$version" --ignore-scripts --loglevel=error \
    --pack-destination "$SCRATCH/pack" >/dev/null
  tarball="$(find "$SCRATCH/pack" -name '*.tgz')"
  [[ -f "$tarball" ]] || fail "npm pack did not download $NPM_PKG@$version"
  assert_no_native_binary "$tarball"

  echo "--- step 2: install it; postinstall downloads the release binary ---"
  npm install --global --prefix "$prefix" --no-audit --no-fund --foreground-scripts \
    --allow-scripts="$NPM_PKG" --loglevel=error "$NPM_PKG@$version"
  locate_install "$prefix"
  assert_equal "installed package version" "$version" \
    "$(node -p 'require(process.argv[1]).version' "$prefix/lib/node_modules/$NPM_PKG/package.json")"
  [[ -x "$INSTALLED" ]] || fail "postinstall did not install an executable binary"

  echo "--- step 3: the binary is the v$version release's, for this platform ---"
  sidecar="$SCRATCH/sidecar"
  curl --disable --fail --silent --show-error --location --retry 3 \
    --proto '=https' --proto-redir '=https' --output "$sidecar" \
    "$REPOSITORY_URL/releases/download/v$version/scribe-$target.sha256"
  assert_equal "installed binary SHA-256 equals the release sidecar" \
    "$(cat "$sidecar")" "$(digest_of "$INSTALLED")"
  assert_equal "scribe --version" "scribe $version" "$("$CLI" --version)"

  echo "--- step 4: the command reads an empty data directory ---"
  "$CLI" entry tag list --json >"$SCRATCH/tags.json"
  node -e 'JSON.parse(require("node:fs").readFileSync(process.argv[1], "utf8"))' \
    "$SCRATCH/tags.json" || fail "scribe entry tag list --json did not print JSON"
  echo "ok: scribe entry tag list --json"

  echo "PASS: published smoke ($NPM_PKG@$version on $target)"
}

MODE=""
LOCAL_BINARY=""
VERSION=""
case "${1:-}" in
  --local-package-check)
    [[ "$#" -eq 1 ]] || usage
    MODE=package
    ;;
  --local-binary-check)
    [[ "$#" -eq 2 ]] || usage
    [[ -f "$2" && -x "$2" ]] || {
      echo "FAIL: local candidate is not an executable file: $2" >&2
      exit 2
    }
    MODE=binary
    LOCAL_BINARY="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
    ;;
  -* | "") usage ;;
  *)
    [[ "$#" -eq 1 ]] || usage
    MODE=published
    VERSION="${1#v}"
    [[ "$VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || {
      echo "smoke-npm-install: not a MAJOR.MINOR.PATCH version: $1" >&2
      exit 2
    }
    ;;
esac

case "$(uname -s)" in
  Darwin | Linux) ;;
  *)
    echo "smoke-npm-install: unsupported OS '$(uname -s)'; supported: Darwin, Linux" >&2
    exit 2
    ;;
esac
require_bin node
require_bin npm
require_bin tar

NPM_PKG="$(node -p 'require(process.argv[1]).name' "$PKG_JSON")"
PKG_VERSION="$(node -p 'require(process.argv[1]).version' "$PKG_JSON")"

SCRATCH="$(mktemp -d "${TMPDIR:-/tmp}/scribe-npm-smoke.XXXXXX")"
trap 'rm -rf "$SCRATCH"' EXIT
trap 'exit 1' HUP INT TERM
# npm 12 matches an allowed tarball by its physical path (macOS /var is a link).
SCRATCH="$(cd "$SCRATCH" && pwd -P)"

# A disposable HOME, npm cache and configuration; the public registry is explicit
# so a developer's npm settings cannot redirect an install. Scribe's variables
# are cleared and its data directory is temporary.
for name in ${!npm_config_@} ${!NPM_CONFIG_@} ${!SCRIBE_@}; do
  unset "$name"
done
unset NODE_OPTIONS
export HOME="$SCRATCH/home"
export SCRIBE_ROOT="$SCRATCH/scribe-root"
mkdir -p "$HOME"
: >"$SCRATCH/user-npmrc"
: >"$SCRATCH/global-npmrc"
export npm_config_cache="$SCRATCH/npm-cache"
export npm_config_userconfig="$SCRATCH/user-npmrc"
export npm_config_globalconfig="$SCRATCH/global-npmrc"
export npm_config_registry="https://registry.npmjs.org/"
export npm_config_update_notifier=false
# Commands that read the working directory (npm, scribe) start in the scratch.
cd "$SCRATCH"

case "$MODE" in
  package) local_package_check ;;
  binary) local_binary_check "$LOCAL_BINARY" ;;
  published) published_check "$VERSION" ;;
esac
