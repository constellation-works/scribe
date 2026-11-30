#!/usr/bin/env bash
# scripts/tests/check-release-versions.sh — cases for the release version gate
# (scripts/check-release-versions.py, RELEASING.md step 3; STD-04 R2, R10).
# Each case builds a fixture tree in a temporary directory and runs the gate on
# it. The pinned matching tree must pass, and every broken twin must fail and
# name the file or package it broke, so a gate that refuses everything or
# names nothing cannot pass.
#
# GATE (default: scripts/check-release-versions.py) names the gate under test,
# so the cases can be run against the documented check to show they fail.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
GATE="${GATE:-$here/check-release-versions.py}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

if [[ ! -x "$GATE" ]]; then
  echo "check-release-versions: gate is missing or not executable: $GATE" >&2
  exit 1
fi

fail=0
n=0
# expect <pass|fail> <tree> <what> [naming]: the gate's exit status must match.
# A pass must print its ok line; a fail must name the file or package given.
expect() {
  n=$((n + 1))
  local got=pass
  "$GATE" "$2" >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$1" ]]; then
    echo "check-release-versions: FAIL: $3: expected $1, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
    return
  fi
  if [[ "$got" == pass ]] && ! grep -Fq "release-versions: ok" "$work/out"; then
    echo "check-release-versions: FAIL: $3: passed without its ok line" >&2
    fail=1
  fi
  if [[ "$got" == fail && -n "${4:-}" ]] && ! grep -Fq -- "$4" "$work/out"; then
    echo "check-release-versions: FAIL: $3: diagnostic does not name '$4'" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
  fi
}

# block <name> <version> [registry]: one Cargo.lock package entry. A registry
# entry carries a source; a workspace entry does not.
block() {
  printf '[[package]]\nname = "%s"\nversion = "%s"\n' "$1" "$2"
  if [[ -n "${3:-}" ]]; then
    printf 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
  fi
  printf '\n'
}

# lock <file> <scribe> <scribe-core> <scribe-store> <scribe-tools>: the pinned
# package set, with two unrelated 0.3.0 registry crates that match the version
# as the real lock does. A "-" omits that Scribe package.
lock() {
  local file=$1 names=(scribe scribe-core scribe-store scribe-tools)
  local vers=("${@:2}") i
  mkdir -p "$(dirname "$file")"
  {
    printf 'version = 4\n\n'
    block fallible-iterator 0.3.0 registry
    block libyaml-rs 0.3.0 registry
    for i in "${!names[@]}"; do
      if [[ "${vers[$i]}" != - ]]; then
        block "${names[$i]}" "${vers[$i]}"
      fi
    done
  } >"$file"
}

# json_manifest <file> <version|->: a plugin manifest. "-" omits the version key.
json_manifest() {
  mkdir -p "$(dirname "$1")"
  if [[ "$2" == - ]]; then
    printf '{\n  "name": "scribe",\n  "license": "MIT"\n}\n' >"$1"
  else
    printf '{\n  "name": "scribe",\n  "version": "%s",\n  "license": "MIT"\n}\n' "$2" >"$1"
  fi
}

# marketplace <file> <version>: the scribe plugin entry carries the version.
marketplace() {
  mkdir -p "$(dirname "$1")"
  printf '{\n  "name": "scribe-local",\n  "plugins": [\n    {\n      "name": "scribe",\n      "version": "%s"\n    }\n  ]\n}\n' "$2" >"$1"
}

# yaml_manifest <file> <version|->: a Plugin manifest. "-" omits metadata.version.
yaml_manifest() {
  mkdir -p "$(dirname "$1")"
  {
    printf 'schemaVersion: 2\nkind: Plugin\nmetadata:\n  name: scribe\n'
    if [[ "$2" != - ]]; then
      printf '  version: %s\n' "$2"
    fi
    printf 'spec:\n  requires:\n    orbit: ">=0.40.0 <1.0.0"\n'
  } >"$1"
}

# tree <dir>: the pinned matching tree at 0.3.0, with the six lock matches and
# the seven shipped manifest fields. Each case rebuilds it and breaks one field.
tree() {
  mkdir -p "$1"
  printf '[workspace]\nresolver = "3"\nmembers = ["crates/scribe"]\n\n[workspace.package]\nversion = "0.3.0"\nedition = "2024"\n' >"$1/Cargo.toml"
  lock "$1/Cargo.lock" 0.3.0 0.3.0 0.3.0 0.3.0
  json_manifest "$1/npm/package.json" 0.3.0
  json_manifest "$1/plugin/antigravity/plugin.json" 0.3.0
  json_manifest "$1/plugin/claude-code/.claude-plugin/plugin.json" 0.3.0
  json_manifest "$1/plugin/codex/plugin.json" 0.3.0
  marketplace "$1/plugin/.claude-plugin/marketplace.json" 0.3.0
  yaml_manifest "$1/plugin/.orbit-plugin/plugin.yaml" 0.3.0
  yaml_manifest "$1/plugin/orbit-codex/.orbit-plugin/plugin.yaml" 0.3.0
}

# The pinned matching set passes.
t="$work/pinned"
tree "$t"
expect pass "$t" "the pinned matching set"

# Shipped manifest fields: a prefix match, a different value, a missing key, a
# missing file or malformed JSON each fail and name the file.
t="$work/json-prefix"
tree "$t"
json_manifest "$t/plugin/antigravity/plugin.json" 0.3.01
expect fail "$t" "antigravity manifest 0.3.01" plugin/antigravity/plugin.json

t="$work/json-major"
tree "$t"
json_manifest "$t/plugin/antigravity/plugin.json" 1.0.0
expect fail "$t" "antigravity manifest 1.0.0" plugin/antigravity/plugin.json

t="$work/json-missing-key"
tree "$t"
json_manifest "$t/plugin/antigravity/plugin.json" -
expect fail "$t" "antigravity manifest without a version key" plugin/antigravity/plugin.json

t="$work/claude-code-rc"
tree "$t"
json_manifest "$t/plugin/claude-code/.claude-plugin/plugin.json" 0.3.0-rc1
expect fail "$t" "claude-code manifest 0.3.0-rc1" plugin/claude-code/.claude-plugin/plugin.json

t="$work/codex-missing-file"
tree "$t"
rm -f "$t/plugin/codex/plugin.json"
expect fail "$t" "codex manifest file missing" plugin/codex/plugin.json

t="$work/codex-malformed"
tree "$t"
printf '{"name": "scribe", "version": "0.3.0"' >"$t/plugin/codex/plugin.json"
expect fail "$t" "codex manifest is not valid JSON" plugin/codex/plugin.json

t="$work/marketplace-prefix"
tree "$t"
marketplace "$t/plugin/.claude-plugin/marketplace.json" 0.3.01
expect fail "$t" "marketplace scribe entry 0.3.01" plugin/.claude-plugin/marketplace.json

t="$work/marketplace-no-entry"
tree "$t"
printf '{\n  "name": "scribe-local",\n  "plugins": []\n}\n' >"$t/plugin/.claude-plugin/marketplace.json"
expect fail "$t" "marketplace without a scribe entry" plugin/.claude-plugin/marketplace.json

t="$work/orbit-yaml-prefix"
tree "$t"
yaml_manifest "$t/plugin/.orbit-plugin/plugin.yaml" 0.3.01
expect fail "$t" "orbit plugin.yaml 0.3.01" plugin/.orbit-plugin/plugin.yaml

t="$work/orbit-codex-missing-key"
tree "$t"
yaml_manifest "$t/plugin/orbit-codex/.orbit-plugin/plugin.yaml" -
expect fail "$t" "orbit-codex plugin.yaml without metadata.version" plugin/orbit-codex/.orbit-plugin/plugin.yaml

# The npm package version names the release tag it downloads from.
t="$work/npm-prefix"
tree "$t"
json_manifest "$t/npm/package.json" 0.3.01
expect fail "$t" "npm package.json 0.3.01" npm/package.json

t="$work/npm-old"
tree "$t"
json_manifest "$t/npm/package.json" 0.2.9
expect fail "$t" "npm package.json 0.2.9" npm/package.json

t="$work/npm-missing-key"
tree "$t"
json_manifest "$t/npm/package.json" -
expect fail "$t" "npm package.json without a version key" npm/package.json

t="$work/npm-missing-file"
tree "$t"
rm -f "$t/npm/package.json"
expect fail "$t" "npm package.json file missing" npm/package.json

# Cargo.lock: each Scribe package must carry the exact version in its own
# entry. The unrelated 0.3.0 registry crates never stand in for one.
t="$work/lock-store-prefix"
tree "$t"
lock "$t/Cargo.lock" 0.3.0 0.3.0 0.3.01 0.3.0
expect fail "$t" "scribe-store 0.3.01 beside unrelated 0.3.0 crates" "Cargo.lock package scribe-store"

t="$work/lock-tools-missing"
tree "$t"
lock "$t/Cargo.lock" 0.3.0 0.3.0 0.3.0 -
expect fail "$t" "scribe-tools missing from the lock" "Cargo.lock package scribe-tools"

t="$work/lock-core-old"
tree "$t"
lock "$t/Cargo.lock" 0.3.0 0.2.9 0.3.0 0.3.0
expect fail "$t" "scribe-core at 0.2.9 beside unrelated 0.3.0 crates" "Cargo.lock package scribe-core"

# The workspace version comes only from the [workspace.package] table.
t="$work/workspace-missing"
tree "$t"
printf '[package]\nname = "scribe"\nversion = "0.3.0"\n\n[workspace.package]\nedition = "2024"\n' >"$t/Cargo.toml"
expect fail "$t" "[workspace.package] without a version" Cargo.toml

# An empty tree has nothing to compare and must not pass.
t="$work/empty"
mkdir -p "$t"
expect fail "$t" "an empty tree" Cargo.toml

if [[ $fail -ne 0 ]]; then
  exit 1
fi
echo "check-release-versions: ok ($n cases)"
