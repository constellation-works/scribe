#!/usr/bin/env bash
# scripts/check-source-style.sh [root] — STD-12 R12 mod-block boundaries,
# R26 one-level super paths, and R27 four-group use layout.
#
# R26 is a text match, including comments and rustdoc links. The layout rules
# operate on module items using the same Rust lexer as the direction gate.
# `root` defaults to the repository; scripts/tests/check-gates.sh points it at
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

python3 -IB - "$script_dir" 3<<<"$scan_list" <<'PY'
from bisect import bisect_left
from pathlib import Path
import re
import sys
from typing import NamedTuple

sys.path.insert(0, sys.argv[1])
from direction_lex import (
    canonical_ident,
    flatten_use_tokens,
    is_test_cfg_attr,
    parse_visibility,
    tokenize,
    unquote_rust_string,
)


class Item(NamedTuple):
    kind: str
    start: int
    end: int
    head: int
    public: bool = False
    test_support: bool = False


def doc_kind(token):
    if token.kind == "COMMENT":
        if token.text.startswith(("//!", "/*!")):
            return "inner"
        if token.text.startswith(("///", "/**")) and not (
            token.text.startswith(("////", "/***")) or token.text == "/**/"
        ):
            return "outer"
    return ""


def matching_delimiters(tokens):
    closes = {"(": ")", "[": "]", "{": "}"}
    stack = []
    matching = {}
    for index, token in enumerate(tokens):
        if token.kind != "PUNCT":
            continue
        if token.text in closes:
            stack.append(index)
        elif token.text in closes.values():
            if not stack or closes[tokens[stack[-1]].text] != token.text:
                raise ValueError(f"unmatched delimiter on line {token.line}")
            matching[stack.pop()] = index
    if stack:
        raise ValueError(f"unclosed delimiter on line {tokens[stack[-1]].line}")
    return matching


def item_end(tokens, matching, start, stop, brace_ends_item):
    index = start
    while index < stop:
        text = tokens[index].text
        if text == ";":
            return index + 1
        if index in matching:
            index = matching[index] + 1
            if text == "{" and brace_ends_item:
                if index < stop and tokens[index].text == ";":
                    index += 1
                return index
        else:
            index += 1
    return stop


def test_support_cfg(tokens, matching, start, end):
    attr = tokens[start:end]
    if not is_test_cfg_attr(attr):
        return False
    # Include cfg(any(test, feature = "test-support")). Ignore a feature
    # mentioned in a negated predicate or a plain cfg(test).
    index = start
    while index + 2 < end:
        token = tokens[index]
        if token.text == "not" and tokens[index + 1].text == "(":
            index = matching[index + 1] + 1
            continue
        if (
            token.text == "feature"
            and tokens[index + 1].text == "="
            and unquote_rust_string(tokens[index + 2]) == "test-support"
        ):
            return True
        index += 1
    return False


def module_items(tokens, matching, start, stop):
    index = start
    while index < stop:
        first = index
        attr = tokens[index:index + 3]
        if doc_kind(tokens[index]) == "inner":
            index += 1
            yield Item("header", first, index, first)
            continue
        if [token.text for token in attr] == ["#", "!", "["]:
            index = matching[index + 2] + 1
            yield Item("header", first, index, first)
            continue

        test_support = False
        while index < stop:
            if doc_kind(tokens[index]) == "outer":
                index += 1
            elif [token.text for token in tokens[index:index + 2]] == ["#", "["]:
                close = matching[index + 1]
                test_support |= test_support_cfg(tokens, matching, index + 2, close)
                index = close + 1
            else:
                break
        vis, head = parse_visibility(tokens, index)
        if head >= stop:
            break
        if [token.text for token in tokens[head:head + 2]] == ["unsafe", "mod"]:
            head += 1

        keyword = tokens[head].text
        if keyword == "mod" and head + 2 < stop:
            if tokens[head + 2].text == ";":
                index = head + 3
                yield Item("mod", first, index, head)
                continue
            if tokens[head + 2].text == "{":
                index = matching[head + 2] + 1
                yield Item("module", first, index, head)
                continue
        if keyword == "use":
            index = item_end(tokens, matching, head + 1, stop, brace_ends_item=False)
            yield Item("use", first, index, head, vis is not None, test_support)
        else:
            index = item_end(tokens, matching, head, stop, brace_ends_item=True)
            yield Item("other", first, index, head)


def use_groups(tokens, item, children):
    if item.public:
        return {4 if item.test_support else 3}
    paths = flatten_use_tokens(tokens[item.head + 1:item.end - 1], keep_absolute=True)
    return {2 if path[0] in children else 1 for path, _ in paths} or {1}


def check_layout(source):
    lexed = tokenize(source)
    tokens = [
        token for token in lexed
        if token.kind != "WS" and (token.kind != "COMMENT" or doc_kind(token))
    ]
    blanks = [
        token.start for token in lexed
        if token.kind == "WS" and re.search(r"\n[^\S\n]*\n", token.text)
    ]
    matching = matching_delimiters(tokens)

    def check_module(start, stop):
        items = list(module_items(tokens, matching, start, stop))
        children = {"crate", "super", "self"}
        children.update(
            canonical_ident(tokens[item.head + 1].text)
            for item in items if item.kind in ("mod", "module")
        )

        previous = None
        last_group = None
        for item in items:
            line = tokens[item.start].line
            blank = False
            if previous is not None:
                boundary = bisect_left(blanks, tokens[previous.end - 1].end)
                blank = boundary < len(blanks) and blanks[boundary] < tokens[item.start].start
                if (previous.kind == "mod") != (item.kind == "mod") and not blank:
                    yield line, "R12 requires a blank line at a mod block boundary"

            if item.kind == "use":
                groups = use_groups(tokens, item, children)
                group = min(groups)
                if len(groups) > 1:
                    yield line, "R27 separates external and internal imports into distinct items"
                if last_group is not None:
                    if previous.kind != "use":
                        yield line, "R27 requires one use block per module"
                    elif group < last_group:
                        yield line, "R27 use groups are out of order"
                    elif group == last_group and blank:
                        yield line, "R27 requires each use group to be one run without blank lines"
                    elif group > last_group and not blank:
                        yield line, "R27 requires a blank line between use groups"
                last_group = group
            elif item.kind == "module":
                yield from check_module(item.head + 3, item.end - 1)
            previous = item

    yield from check_module(0, len(tokens))


def main():
    failed = False
    with open(3, encoding="utf-8") as scan_list:
        for file in scan_list.read().splitlines():
            try:
                source = Path(file).read_text(encoding="utf-8")
                for line, text in enumerate(source.splitlines(), 1):
                    if "super::super" in text:
                        print(f"{file}:{line}:{text}")
                        print(
                            "source-style: STD-12 R26 forbids multi-level super paths in Rust files",
                            file=sys.stderr,
                        )
                        failed = True
                for line, message in check_layout(source):
                    print(f"{file}:{line}: source-style: STD-12 {message}", file=sys.stderr)
                    failed = True
            except (OSError, ValueError) as error:
                print(f"source-style: cannot scan {file} ({error})", file=sys.stderr)
                return 1
    if not failed:
        print("source-style: ok")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
PY
