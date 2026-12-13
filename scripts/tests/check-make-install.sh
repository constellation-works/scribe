#!/usr/bin/env bash
# scripts/tests/check-make-install.sh — cases for the install target (Makefile
# `install`, README "Install without npm"; ORB-30922). Each case builds a
# one-file fixture crate named scribe in a temporary directory and runs the
# target against it, so the cases need no network and compile in seconds. The
# relocated cases move Cargo's target directory with CARGO_TARGET_DIR, with the
# env form of build.target-dir (CARGO_BUILD_TARGET_DIR), or with a fixture
# .cargo/config.toml; the install must still find the built binary there.
#
# MAKEFILE (default: the repository Makefile) names the Makefile under test, so
# the cases can be run against an older one to show that the relocated cases
# fail there.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
MAKEFILE="${MAKEFILE:-$root/Makefile}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The fixture build must not inherit the caller's Cargo environment (a target
# directory set there would move every case) or read the caller's Cargo home.
for name in ${!CARGO_@}; do
  unset "$name"
done
export CARGO_HOME="$work/cargo-home"

if [[ ! -f "$MAKEFILE" ]]; then
  echo "make-install: Makefile is missing: $MAKEFILE" >&2
  exit 1
fi

fail=0
case_count=0

# fixture <dir>: a Cargo package named scribe whose binary prints its version.
fixture() {
  mkdir -p "$1/src"
  cp "$MAKEFILE" "$1/Makefile"
  printf '%s\n' '[package]' 'name = "scribe"' 'version = "0.1.0"' 'edition = "2021"' \
    '' '[workspace]' >"$1/Cargo.toml"
  printf '%s\n' 'fn main() {' '    println!("scribe {}", env!("CARGO_PKG_VERSION"));' '}' \
    >"$1/src/main.rs"
  (cd "$1" && cargo generate-lockfile >/dev/null)
}

# install_case <pass|fail> <name> <naming> [VAR=value ...]: runs the install
# target in fixture $work/fx-<name> with the given environment, installing into
# $work/bin-<name>. A pass must install a binary that prints the fixture's
# version. A fail must exit non-zero and name <naming> in its diagnostic.
install_case() {
  local want=$1 name=$2 naming=$3 got=pass version
  shift 3
  case_count=$((case_count + 1))
  env "$@" make -C "$work/fx-$name" install INSTALL_BIN_DIR="$work/bin-$name" \
    >"$work/out" 2>&1 || got=fail
  if [[ "$got" == pass ]]; then
    version=$("$work/bin-$name/scribe" 2>/dev/null || true)
    [[ "$version" == "scribe 0.1.0" ]] || got=fail
  fi
  if [[ "$got" != "$want" ]]; then
    echo "make-install: FAIL: $name: expected $want, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
    return
  fi
  if [[ "$want" == fail ]] && ! grep -Fq -- "$naming" "$work/out"; then
    echo "make-install: FAIL: $name: diagnostic does not name '$naming'" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

fixture "$work/fx-default"
install_case pass default ""

fixture "$work/fx-target-dir-env"
install_case pass target-dir-env "" CARGO_TARGET_DIR="$work/relocated-env"

fixture "$work/fx-build-target-dir-env"
install_case pass build-target-dir-env "" CARGO_BUILD_TARGET_DIR="$work/relocated-build-env"

fixture "$work/fx-target-dir-config"
mkdir -p "$work/fx-target-dir-config/.cargo"
printf '[build]\ntarget-dir = "%s"\n' "$work/relocated-config" \
  >"$work/fx-target-dir-config/.cargo/config.toml"
install_case pass target-dir-config ""

# build.target (or CARGO_BUILD_TARGET) nests the output under the target triple,
# which install does not resolve (see the install comment in the Makefile). With
# nothing at the path it reads, install must fail and name that path.
host=$(rustc -vV | sed -n 's/^host: //p')
fixture "$work/fx-build-target"
install_case fail build-target "$work/relocated-triple/release/scribe" \
  CARGO_TARGET_DIR="$work/relocated-triple" CARGO_BUILD_TARGET="$host"

if ((fail != 0)); then
  exit 1
fi
echo "make-install: ok ($case_count cases)"
