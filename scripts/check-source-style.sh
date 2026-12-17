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
# (R12, R16, R19, R21, R22, R27) operate on module items using the same Rust
# lexer as the direction gate.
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
python3 -IB - "$script_dir" "$(pwd -P)" 3<<<"$scan_list" <<'PY'
from bisect import bisect_left
from pathlib import Path
import re
import sys
from typing import NamedTuple

sys.path.insert(0, sys.argv[1])
from direction_lex import (
    bound_use_name,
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
    visible: bool = False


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


def impl_body(tokens, matching, head, stop):
    """Return the index of an impl's body `{`, or None when the header has none.

    A brace group inside the header's angle brackets, such as the const argument
    of `impl Trait<{ 1 + 1 }> for Foo`, belongs to the header, not the body.
    """
    depth = 0
    index = head
    while index < stop:
        text = tokens[index].text
        if text == "{" and depth == 0:
            return index
        if index in matching:
            index = matching[index] + 1
            continue
        if text == "<":
            depth += 1
        elif text == ">" and tokens[index - 1].text != "-":
            depth = max(depth - 1, 0)
        index += 1
    return None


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
        vis_start = index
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
            impl_head = head + (keyword == "unsafe")
            body = (
                impl_body(tokens, matching, impl_head + 1, stop)
                if tokens[impl_head].text == "impl"
                else None
            )
            if body is not None:
                index = matching[body] + 1
            else:
                index = item_end(tokens, matching, head, stop, brace_ends_item=True)
            # `pub(self)` is private; every other `pub` form reaches outside the module.
            visible = vis is not None and [
                token.text for token in tokens[vis_start:head]
            ] != ["pub", "(", "self", ")"]
            yield Item("other", first, index, head, visible=visible)


def use_groups(tokens, item, children):
    if item.public:
        return {4 if item.test_support else 3}
    paths = flatten_use_tokens(tokens[item.head + 1:item.end - 1], keep_absolute=True)
    return {2 if path[0] in children else 1 for path, _ in paths} or {1}


def check_single_module(tokens):
    # STD-12 R16: a brace group holds items of one module, never a path.
    # Any `::` inside `{...}` of a use tree is a second module. The scan
    # covers every `use`, including one inside a function body, using the
    # filtered item tokens so comments and strings never count.
    index = 0
    while index < len(tokens):
        if tokens[index].kind == "IDENT" and tokens[index].text == "use":
            line = tokens[index].line
            depth = 0
            probe = index + 1
            while probe < len(tokens):
                token = tokens[probe]
                if token.kind == "PUNCT":
                    if token.text == "{":
                        depth += 1
                    elif token.text == "}":
                        depth -= 1
                    elif token.text == "::" and depth > 0:
                        yield line, "R16 requires one module per use"
                        break
                    elif token.text == ";" and depth == 0:
                        break
                probe += 1
            index = probe + 1
        else:
            index += 1


def check_rustfmt_skip(source, lexed):
    # STD-12 R19: `#[rustfmt::skip]` is only for hand-aligned or generated
    # code and carries a comment on the line before it saying which.
    code = [token for token in lexed if token.kind != "WS"]
    index = 0
    while index < len(code):
        if (
            code[index].kind == "PUNCT"
            and code[index].text == "#"
            and index + 1 < len(code)
            and code[index + 1].kind == "PUNCT"
            and code[index + 1].text == "["
        ):
            depth = 0
            close = None
            for probe in range(index + 1, len(code)):
                if code[probe].kind != "PUNCT":
                    continue
                if code[probe].text == "[":
                    depth += 1
                elif code[probe].text == "]":
                    depth -= 1
                    if depth == 0:
                        close = probe
                        break
            if close is None:
                index += 1
                continue
            inner = [
                token
                for token in code[index + 2:close]
                if token.kind != "COMMENT"
            ]
            found = any(
                inner[offset].kind == "IDENT"
                and inner[offset].text == "rustfmt"
                and inner[offset + 1].kind == "PUNCT"
                and inner[offset + 1].text == "::"
                and inner[offset + 2].kind in ("IDENT", "RAW_IDENT")
                and canonical_ident(inner[offset + 2].text) == "skip"
                for offset in range(len(inner) - 2)
                if inner[offset].kind == "IDENT"
            )
            if found:
                attr_line = code[index].line
                if attr_line > 1:
                    wanted = attr_line - 1
                    hits = [
                        token for token in lexed
                        if token.kind == "COMMENT"
                        and token.line <= wanted <= token.line + token.text.count("\n")
                    ]
                    if not any(
                        "align" in token.text.lower() or "generat" in token.text.lower()
                        for token in hits
                    ):
                        yield (
                            attr_line,
                            "R19 requires a comment naming alignment or generation "
                            "before #[rustfmt::skip]",
                        )
                else:
                    yield (
                        attr_line,
                        "R19 requires a comment naming alignment or generation "
                        "before #[rustfmt::skip]",
                    )
            index = close + 1
        else:
            index += 1


# Prelude traits plus standard traits commonly imported by their bare name.
STD_TRAITS = set(
    """AsRef AsMut Borrow BorrowMut Clone Copy Debug Default Display Drop
Eq PartialEq Ord PartialOrd Hash From Into TryFrom TryInto FromStr Iterator
IntoIterator ExactSizeIterator DoubleEndedIterator FusedIterator Error Deref DerefMut
Index IndexMut Add AddAssign Sub SubAssign Mul MulAssign Div DivAssign Not Neg
BitAnd BitOr BitXor Shl Shr Read Write Seek Send Sync Unpin Sized ToOwned
ToString AsRawFd FromRawFd IntoRawFd Serialize Deserialize""".split()
) - {"Serialize", "Deserialize"}


def scan_angles(words):
    """Yield (index, word, angle depth, nesting) before each word of an impl header.

    Angle brackets inside `[...]` or inside a `{...}` const block within
    generics are expression operators, such as the `<` of `[u8; (0 < 1) as usize]`,
    so they do not change the depth. A return arrow's `>` is not a closing
    delimiter either.
    """
    depth = 0
    nest = 0
    for index, word in enumerate(words):
        yield index, word, depth, nest
        if word == "[" or (word == "{" and (depth or nest)):
            nest += 1
        elif word in ("]", "}") and nest:
            nest -= 1
        elif nest:
            continue
        elif word == "<":
            depth += 1
        elif word == ">" and (index == 0 or words[index - 1] != "-"):
            depth -= 1


def impl_header(tokens, item):
    """Return (trait words, target words) of an impl item, or None for a non-impl."""
    head = item.head
    if tokens[head].text == "unsafe":
        head += 1
    if tokens[head].text != "impl":
        return None
    header = []
    words = [token.text for token in tokens[head + 1:item.end]]
    for _, word, depth, nest in scan_angles(words):
        if word == "{" and depth == 0 and nest == 0:
            break
        header.append(word)
    # Discard impl generic parameters; `for` inside them is not a trait impl.
    if header and header[0] == "<":
        for index, _, depth, nest in scan_angles(header):
            if index and depth == 0 and nest == 0:
                header = header[index:]
                break
    split = None
    for index, word, depth, nest in scan_angles(header):
        if word == "where" and depth == 0 and nest == 0:
            break
        if word == "for" and depth == 0 and nest == 0:
            split = index
            break
    trait = header[:split] if split is not None else []
    target = header[split + 1:] if split is not None else header
    return trait, target


def impl_target(tokens, item, std_names, types):
    parts = impl_header(tokens, item)
    if parts is None:
        return None
    trait, target = parts
    # The self type may be parameterized, but only its outer name identifies
    # the declaration. Foreign and compound types have no local declaration.
    if not target:
        return None
    names = []
    for word in target:
        if word in ("<", "where"):
            break
        if word != "::":
            names.append(word)
    if not names:
        return None
    name = canonical_ident(names[-1])
    if name not in types or (len(names) > 1 and names[0] != "self"):
        # A conversion into a foreign type belongs to its local source type.
        if trait[:2] != ["From", "<"] or len(trait) < 4 or trait[3] not in ("<", ">"):
            return None
        name = canonical_ident(trait[2])
    trait_names = [word for word in trait if word not in ("::", "!")]
    if not trait:
        category = 0
    elif trait_names and (
        trait_names[0] in ("std", "core", "alloc") or trait_names[0] in std_names
    ):
        category = 1
    else:
        category = 2
    return name, category


def check_type_impl_order(tokens, items):
    types = {}
    for index, item in enumerate(items):
        if tokens[item.head].text in ("struct", "enum", "union"):
            types[canonical_ident(tokens[item.head + 1].text)] = index
    std_names = set(STD_TRAITS)
    for item in items:
        if item.kind == "use":
            for path, alias in flatten_use_tokens(
                tokens[item.head + 1 : item.end - 1], keep_absolute=True
            ):
                name = bound_use_name(path, alias)
                if name is not None:
                    if path[0] in ("std", "core", "alloc"):
                        std_names.add(name)
                    else:
                        std_names.discard(name)
        elif tokens[item.head].text == "trait":
            std_names.discard(canonical_ident(tokens[item.head + 1].text))
    groups = {}
    for index, item in enumerate(items):
        target = impl_target(tokens, item, std_names, types)
        if target and target[0] in types:
            groups.setdefault(target[0], []).append((index, target[1]))
    for name, impls in groups.items():
        expected = types[name] + 1
        previous_category = -1
        for index, category in impls:
            if index != expected or category < previous_category:
                yield tokens[items[index].start].line, (
                    "R21 requires impls adjacent to their type, inherent before "
                    "standard traits before other traits"
                )
            expected = index + 1
            previous_category = category


R22_LABELS = (
    "associated const or type",
    "constructor",
    "associated function",
    "with_ method",
    "&self method",
    "&mut self method",
    "self method",
)


def impl_member_order(tokens, matching, member, owner):
    """Return (rank, label) of an inherent impl member, or None when unranked.

    The rank is (group, sub-group, private) per STD-12 R22: constants and
    types; receiverless functions, constructors first; `with_*` methods;
    `&self`; `&mut self`; `self` by value. Private members follow visible ones.
    The label indexes R22_LABELS.
    """
    probe = member.head
    while tokens[probe].text in ("const", "async", "unsafe", "extern", "default") or (
        tokens[probe].kind == "STRING"
    ):
        probe += 1
    private = not member.visible
    if tokens[probe].text != "fn":
        if tokens[member.head].text in ("const", "type"):
            return (0, 0, private), 0
        return None
    name = canonical_ident(tokens[probe + 1].text)
    index = probe + 2
    if tokens[index].text == "<":
        depth = 0
        while True:
            text = tokens[index].text
            if text == "<":
                depth += 1
            elif text == ">" and tokens[index - 1].text != "-":
                depth -= 1
            index += 1
            if depth == 0:
                break
    close = matching[index]
    cursor = index + 1
    while tokens[cursor].text == "#" and tokens[cursor + 1].text == "[":
        cursor = matching[cursor + 1] + 1
    reference = mutable = False
    if tokens[cursor].text == "&":
        reference = True
        cursor += 1
        if tokens[cursor].kind == "LIFETIME":
            cursor += 1
    if tokens[cursor].text == "mut":
        mutable = True
        cursor += 1
    receiver = cursor < close and tokens[cursor].text == "self"
    if receiver and not reference and tokens[cursor + 1].text == ":":
        # `self: &Self` and `self: &mut Self` borrow; any other type is by value.
        # A lifetime after the `&` is skipped, as in the shorthand above.
        reference = tokens[cursor + 2].text == "&"
        borrowed = cursor + 3
        if reference and tokens[borrowed].kind == "LIFETIME":
            borrowed += 1
        mutable = reference and tokens[borrowed].text == "mut"
    if receiver and name.startswith("with_"):
        return (2, 0, private), 3
    if not receiver:
        returns = []
        if tokens[close + 1].text == "-" and tokens[close + 2].text == ">":
            for token in tokens[close + 3:member.end]:
                if token.text in ("{", ";", "where"):
                    break
                returns.append(canonical_ident(token.text))
        constructor = "Self" in returns or owner in returns
        return (1, 0 if constructor else 1, private), 1 if constructor else 2
    if reference and mutable:
        return (4, 0, private), 5
    if reference:
        return (3, 0, private), 4
    return (5, 0, private), 6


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

    def blank_between(previous, item):
        boundary = bisect_left(blanks, tokens[previous.end - 1].end)
        return boundary < len(blanks) and blanks[boundary] < tokens[item.start].start

    def test_mod(item):
        # R20's test module: a `mod` declaration with a `#[cfg(test)]` attribute.
        index = item.start
        while index < item.head:
            if [token.text for token in tokens[index:index + 2]] == ["#", "["]:
                close = matching[index + 1]
                if is_test_cfg_attr(tokens[index + 2:close], test_support=False):
                    return True
                index = close + 1
            else:
                index += 1
        return False

    def check_impl_members(item):
        # STD-12 R12: a blank line separates the methods of an impl.
        head = item.head + (tokens[item.head].text == "unsafe")
        if tokens[head].text != "impl":
            return
        body = impl_body(tokens, matching, head + 1, item.end)
        if body is None:
            return
        members = list(module_items(tokens, matching, body + 1, matching[body]))
        for previous, member in zip(members, members[1:]):
            if not blank_between(previous, member):
                yield tokens[member.start].line, "R12 requires a blank line between methods"

    def check_impl_order(item):
        # STD-12 R22: members of an inherent impl keep one fixed order.
        parts = impl_header(tokens, item)
        if parts is None or parts[0] or not parts[1]:
            return
        names = [word for word in parts[1] if word != "::"]
        owner = canonical_ident(names[0] if names[0] not in ("<", "&") else "")
        head = item.head + (tokens[item.head].text == "unsafe")
        body = impl_body(tokens, matching, head + 1, item.end)
        if body is None:
            return
        previous = None
        for member in module_items(tokens, matching, body + 1, matching[body]):
            ranked = impl_member_order(tokens, matching, member, owner)
            if ranked is None:
                continue
            if previous is not None and ranked[0] < previous[0]:
                label = R22_LABELS[ranked[1]] + (" (private)" if ranked[0][2] else "")
                after = R22_LABELS[previous[1]] + (" (private)" if previous[0][2] else "")
                yield tokens[member.start].line, (
                    "R22 orders an inherent impl as associated consts and types, "
                    "constructors, other associated functions, with_ methods, &self, "
                    f"&mut self and self methods, visible before private: {label} "
                    f"follows {after}"
                )
            previous = ranked

    def check_module(start, stop):
        items = list(module_items(tokens, matching, start, stop))
        yield from check_type_impl_order(tokens, items)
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
                blank = blank_between(previous, item)
                if not blank and not (
                    previous.kind == item.kind and item.kind in ("header", "mod", "use")
                ):
                    yield line, "R12 requires a blank line between items"
                # STD-12@11 R12: a run of `mod x;` declarations has no blank line,
                # but R20's `#[cfg(test)]` module may follow the run after one.
                if blank and previous.kind == item.kind == "mod" and not test_mod(item):
                    yield line, "R12 forbids a blank line inside a run of mod declarations"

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
            elif item.kind == "other":
                yield from check_impl_members(item)
                yield from check_impl_order(item)
            previous = item

    yield from check_module(0, len(tokens))
    yield from check_single_module(tokens)
    yield from check_rustfmt_skip(source, lexed)


DEFAULT_MAX_WIDTH = 100
URL_BODY = re.compile(r"^(?:\[[^\]]*\]:\s*)?<?https?://\S+>?$")


def max_width(root):
    # STD-12 R13: the limit is the repository's rustfmt `max_width`.
    path = Path(root) / "rustfmt.toml"
    if not path.is_file():
        return DEFAULT_MAX_WIDTH
    for text in path.read_text(encoding="utf-8").splitlines():
        match = re.match(r"^\s*max_width\s*=\s*(\d+)\s*(?:#.*)?$", text)
        if match:
            return int(match.group(1))
    return DEFAULT_MAX_WIDTH


def unbreakable(covering):
    """True when the tokens covering a line are one string literal or one URL."""
    if not covering:
        return False
    first = covering[0]
    if first.kind == "STRING":
        return "\n" not in first.text and all(
            token.kind == "PUNCT" and token.text in (",", ";") for token in covering[1:]
        )
    if len(covering) == 1 and first.kind == "COMMENT" and first.text.startswith("//"):
        return bool(URL_BODY.match(first.text.lstrip("/!").strip()))
    return False


def check_width(source, lexed, limit):
    # STD-12 R13: R5 is enforced by a script because rustfmt's
    # `error_on_line_overflow` is unstable.
    # Match direction_lex.tokenize: only LF advances a Rust source line.
    # str.splitlines() also treats U+2028 and other Unicode separators as breaks.
    lines = source.split("\n")
    spans = {}
    for token in lexed:
        if token.kind == "WS":
            continue
        for line in range(token.line, token.line + token.text.count("\n") + 1):
            if len(lines[line - 1]) > limit:
                spans.setdefault(line, []).append(token)
    for number, text in enumerate(lines, 1):
        if len(text) > limit and not unbreakable(spans.get(number, [])):
            yield number, f"R13 limits a line to {limit} characters, found {len(text)}"


def main():
    failed = False
    limit = max_width(sys.argv[2])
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
                for line, message in check_width(source, tokenize(source), limit):
                    print(f"{file}:{line}: source-style: STD-12 {message}", file=sys.stderr)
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
