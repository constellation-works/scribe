#!/usr/bin/env bash
# scripts/check-source-style.sh [root] — STD-12 R12 blank lines between header
# docs, the mod block, the use block, top-level items and impl methods, and none
# inside a run of `mod x;` declarations (a trailing `#[cfg(test)]` mod may follow
# the run after one), R16 one module per use, R19 rustfmt::skip comment, R21
# type/impl order, R22 member order inside an inherent impl, R26 one-level super
# paths, R27 four-group use layout, and R13 line width.
#
# R13 fails any line longer than `max_width` in `rustfmt.toml` (rustfmt's default of
# 100 when the file or key is absent), apart from a line that is one string literal
# (with at most a trailing `,` or `;`) or one URL in a line comment.
#
# R26 is a text match, including comments and rustdoc links. The layout rules
# (R12, R16, R19, R21, R22, R27) operate on module items in scripts/source_style.py
# using the same Rust lexer as the direction gate.
# `root` defaults to the repository; scripts/tests/check-gate.sh points it at
# fixture trees.
set -euo pipefail
script_dir="$(cd "$(dirname "$0")" && pwd)"
root="${1:-$script_dir/..}"
if ! cd "$root"; then
  echo "source-style: cannot scan: root '$root' is missing or not a directory" >&2
  exit 1
fi

if [[ ! -d crates ]]; then
  echo "source-style: cannot scan crates/ (directory is missing)" >&2
  exit 1
fi

# Fail closed when enumeration itself fails (STD-04 R10): with `pipefail`
# the pipeline status carries a `find` (or `sort`) failure out of the
# command substitution instead of masking it behind `sort`'s exit 0.
if ! file_list=$(find crates -type f -name '*.rs' | sort); then
  echo "source-style: cannot scan: failed to enumerate Rust sources under crates/" >&2
  exit 1
fi

if [[ -z "$file_list" ]]; then
  echo "source-style: cannot scan: no Rust sources under crates/" >&2
  exit 1
fi

# The plugin conformance test compiles into `crates/scribe/tests/plugin.rs`
# via `#[path = ...]`, so it is a compiled Rust source outside `crates/`
# and is scanned with the same rule when present.
scan_list="$file_list"
if [[ -f plugin/.orbit-plugin/tests/conformance.rs ]]; then
  scan_list+=$'\nplugin/.orbit-plugin/tests/conformance.rs'
fi

# The R13 limit is read from the root's rustfmt.toml. Pass the resolved root: the
# shell is already inside it, so a relative `root` would resolve again from there.
python3 -IB "$script_dir/source_style.py" "$(pwd -P)" 3<<<"$scan_list"
