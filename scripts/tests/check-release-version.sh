#!/usr/bin/env bash
# scripts/tests/check-release-version.sh — cases for the release version gate
# (scripts/check-release-version.py, RELEASING.md step 3; STD-04 R2, R10).
# Each case builds a fixture tree in a temporary directory and runs the gate on
# it. The pinned matching tree must pass, and every broken twin must fail and
# name the file or package it broke, so a gate that refuses everything or
# names nothing cannot pass.
#
# GATE (default: scripts/check-release-version.py) names the gate under test,
# so the cases can be run against the documented check to show they fail.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
GATE="${GATE:-$here/check-release-version.py}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

if [[ ! -x "$GATE" ]]; then
  echo "check-release-version: gate is missing or not executable: $GATE" >&2
  exit 1
fi

fail=0
case_count=0

# expect <pass|fail> <tree> <what> [naming]: the gate's exit status must match.
# A pass must print its ok line; a fail must name the file or package given.
expect() {
  case_count=$((case_count + 1))
  local got=pass
  "$GATE" "$2" >"$work/out" 2>&1 || got=fail
  if [[ "$got" != "$1" ]]; then
    echo "check-release-version: FAIL: $3: expected $1, got $got" >&2
    sed 's/^/  | /' "$work/out" >&2
    fail=1
    return
  fi
  if [[ "$got" == pass ]] && ! grep -Fq "release-versions: ok" "$work/out"; then
    echo "check-release-version: FAIL: $3: passed without its ok line" >&2
    fail=1
  fi
  if [[ "$got" == fail && -n "${4:-}" ]] && ! grep -Fq -- "$4" "$work/out"; then
    echo "check-release-version: FAIL: $3: diagnostic does not name '$4'" >&2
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
  local vers=("${@:2}") crate_index
  mkdir -p "$(dirname "$file")"
  {
    printf 'version = 4\n\n'
    block fallible-iterator 0.3.0 registry
    block libyaml-rs 0.3.0 registry
    for crate_index in "${!names[@]}"; do
      if [[ "${vers[$crate_index]}" != - ]]; then
        block "${names[$crate_index]}" "${vers[$crate_index]}"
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
  printf \
    '{\n  "name": "scribe-local",\n  "plugins": [\n    {\n      "name": "scribe",\n      "version": "%s"\n    }\n  ]\n}\n' \
    "$2" >"$1"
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
  printf \
    '[workspace]\nresolver = "3"\nmembers = ["crates/scribe"]\n\n[workspace.package]\nversion = "0.3.0"\nedition = "2024"\n' \
    >"$1/Cargo.toml"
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
fixture="$work/pinned"
tree "$fixture"
expect pass "$fixture" "the pinned matching set"

# Shipped manifest fields: a prefix match, a different value, a missing key, a
# missing file or malformed JSON each fail and name the file.
fixture="$work/json-prefix"
tree "$fixture"
json_manifest "$fixture/plugin/antigravity/plugin.json" 0.3.01
expect fail "$fixture" "antigravity manifest 0.3.01" plugin/antigravity/plugin.json

fixture="$work/json-major"
tree "$fixture"
json_manifest "$fixture/plugin/antigravity/plugin.json" 1.0.0
expect fail "$fixture" "antigravity manifest 1.0.0" plugin/antigravity/plugin.json

fixture="$work/json-missing-key"
tree "$fixture"
json_manifest "$fixture/plugin/antigravity/plugin.json" -
expect fail "$fixture" "antigravity manifest without a version key" plugin/antigravity/plugin.json

fixture="$work/claude-code-rc"
tree "$fixture"
json_manifest "$fixture/plugin/claude-code/.claude-plugin/plugin.json" 0.3.0-rc1
expect fail "$fixture" "claude-code manifest 0.3.0-rc1" \
  plugin/claude-code/.claude-plugin/plugin.json

fixture="$work/codex-missing-file"
tree "$fixture"
rm -f "$fixture/plugin/codex/plugin.json"
expect fail "$fixture" "codex manifest file missing" plugin/codex/plugin.json

fixture="$work/codex-malformed"
tree "$fixture"
printf '{"name": "scribe", "version": "0.3.0"' >"$fixture/plugin/codex/plugin.json"
expect fail "$fixture" "codex manifest is not valid JSON" plugin/codex/plugin.json

fixture="$work/marketplace-prefix"
tree "$fixture"
marketplace "$fixture/plugin/.claude-plugin/marketplace.json" 0.3.01
expect fail "$fixture" "marketplace scribe entry 0.3.01" plugin/.claude-plugin/marketplace.json

fixture="$work/marketplace-no-entry"
tree "$fixture"
printf '{\n  "name": "scribe-local",\n  "plugins": []\n}\n' \
  >"$fixture/plugin/.claude-plugin/marketplace.json"
expect fail "$fixture" "marketplace without a scribe entry" plugin/.claude-plugin/marketplace.json

fixture="$work/orbit-yaml-prefix"
tree "$fixture"
yaml_manifest "$fixture/plugin/.orbit-plugin/plugin.yaml" 0.3.01
expect fail "$fixture" "orbit plugin.yaml 0.3.01" plugin/.orbit-plugin/plugin.yaml

fixture="$work/orbit-codex-missing-key"
tree "$fixture"
yaml_manifest "$fixture/plugin/orbit-codex/.orbit-plugin/plugin.yaml" -
expect fail "$fixture" "orbit-codex plugin.yaml without metadata.version" \
  plugin/orbit-codex/.orbit-plugin/plugin.yaml

# The npm package version names the release tag it downloads from.
fixture="$work/npm-prefix"
tree "$fixture"
json_manifest "$fixture/npm/package.json" 0.3.01
expect fail "$fixture" "npm package.json 0.3.01" npm/package.json

fixture="$work/npm-old"
tree "$fixture"
json_manifest "$fixture/npm/package.json" 0.2.9
expect fail "$fixture" "npm package.json 0.2.9" npm/package.json

fixture="$work/npm-missing-key"
tree "$fixture"
json_manifest "$fixture/npm/package.json" -
expect fail "$fixture" "npm package.json without a version key" npm/package.json

fixture="$work/npm-missing-file"
tree "$fixture"
rm -f "$fixture/npm/package.json"
expect fail "$fixture" "npm package.json file missing" npm/package.json

# Cargo.lock: each Scribe package must carry the exact version in its own
# entry. The unrelated 0.3.0 registry crates never stand in for one.
fixture="$work/lock-store-prefix"
tree "$fixture"
lock "$fixture/Cargo.lock" 0.3.0 0.3.0 0.3.01 0.3.0
expect fail "$fixture" "scribe-store 0.3.01 beside unrelated 0.3.0 crates" \
  "Cargo.lock package scribe-store"

fixture="$work/lock-tools-missing"
tree "$fixture"
lock "$fixture/Cargo.lock" 0.3.0 0.3.0 0.3.0 -
expect fail "$fixture" "scribe-tools missing from the lock" "Cargo.lock package scribe-tools"

fixture="$work/lock-core-old"
tree "$fixture"
lock "$fixture/Cargo.lock" 0.3.0 0.2.9 0.3.0 0.3.0
expect fail "$fixture" "scribe-core at 0.2.9 beside unrelated 0.3.0 crates" \
  "Cargo.lock package scribe-core"

# The workspace version comes only from the [workspace.package] table.
fixture="$work/workspace-missing"
tree "$fixture"
printf '[package]\nname = "scribe"\nversion = "0.3.0"\n\n[workspace.package]\nedition = "2024"\n' \
  >"$fixture/Cargo.toml"
expect fail "$fixture" "[workspace.package] without a version" Cargo.toml

# An empty tree has nothing to compare and must not pass.
fixture="$work/empty"
mkdir -p "$fixture"
expect fail "$fixture" "an empty tree" Cargo.toml

if [[ $fail -ne 0 ]]; then
  exit 1
fi
echo "check-release-version: ok ($case_count cases)"
