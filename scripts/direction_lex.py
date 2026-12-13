"""Shared Rust lexer and item scanner for scripts/check-dependency-direction.sh.

Every Rust-source guard in the direction gate uses this module so comments,
string/char literals, raw identifiers (`r#name`), `#[cfg(...)]` attributes,
`use` trees, `mod` declarations and `crate::`/`super::`/`self::` paths
are classified consistently by one rustc-faithful tokenizer.
"""

from __future__ import annotations

import re
from typing import List, NamedTuple, Optional, Sequence, Set, Tuple


class Token(NamedTuple):
    kind: str  # WS, COMMENT, STRING, CHAR, LIFETIME, RAW_IDENT, IDENT, NUMBER, PUNCT
    text: str
    start: int
    end: int
    line: int


class InlineMod(NamedTuple):
    name: str
    path: Tuple[str, ...]
    is_test_only: bool
    start_char: int
    end_char: int
    body_tok_start: int
    body_tok_end: int
    vis: Optional[str]
    line: int


class FileMod(NamedTuple):
    name: str
    path: Tuple[str, ...]
    is_test_only: bool
    brace_depth: int
    vis: Optional[str]
    line: int


class UseStmt(NamedTuple):
    mod_path: Tuple[str, ...]
    is_test_only: bool
    brace_depth: int
    vis: Optional[str]
    line: int
    start_char: int
    end_char: int
    tree_toks: Tuple[Token, ...]
    paths: Tuple[Tuple[Tuple[str, ...], Optional[str]], ...]
    paths_keep_self: Tuple[Tuple[Tuple[str, ...], Optional[str]], ...]


class InlinePath(NamedTuple):
    mod_path: Tuple[str, ...]
    is_test_only: bool
    segments: Tuple[str, ...]
    line: int
    start_char: int
    end_char: int


class InherentImpl(NamedTuple):
    mod_path: Tuple[str, ...]
    is_test_only: bool
    target_segments: Tuple[str, ...]
    methods: Tuple[str, ...]
    line: int


class ScannedFile(NamedTuple):
    tokens: Tuple[Token, ...]
    code: Tuple[Token, ...]
    inline_mods: Tuple[InlineMod, ...]
    file_mods: Tuple[FileMod, ...]
    use_stmts: Tuple[UseStmt, ...]
    inline_paths: Tuple[InlinePath, ...]
    item_defs: frozenset
    inherent_impls: Tuple[InherentImpl, ...] = ()
    test_only_code_indices: frozenset = frozenset()


RAW_STR_PREFIX_RE = re.compile(r'(?:br|cr|r)(#*)"')
CHAR_LIT_RE = re.compile(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^'\\\n\r])'")
BYTE_CHAR_LIT_RE = re.compile(r"b'(?:\\(?:x[0-9a-fA-F]{2}|.)|[^'\\\n\r])'")
NUMBER_RE = re.compile(r"[0-9](?:[0-9A-Za-z_]|(?:\.(?![A-Za-z_.]))|(?:[eE][+-]))*")
ITEM_DEF_KEYWORDS = frozenset(
    ("fn", "struct", "enum", "trait", "type", "const", "static", "union", "mod")
)
# Strict and reserved keywords can precede an absolute `::` path in an
# expression, type or trait position and cannot be a plain path segment.
# `crate`, `self`, `super` and `Self` are excluded because they are valid
# segments. Raw identifiers with the same spelling remain path segments, and
# so does a keyword spelled after `$`, which is a macro metavariable.
PATH_PREFIX_KEYWORDS = frozenset(
    (
        "as",
        "async",
        "await",
        "break",
        "const",
        "continue",
        "dyn",
        "else",
        "enum",
        "extern",
        "fn",
        "for",
        "if",
        "impl",
        "in",
        "let",
        "loop",
        "match",
        "mod",
        "move",
        "mut",
        "pub",
        "ref",
        "return",
        "static",
        "struct",
        "trait",
        "type",
        "unsafe",
        "use",
        "where",
        "while",
        "yield",
    )
)
# Leading segment kept for an absolute `::` path when `keep_absolute` is set.
# Rust 2024 resolves that path from the extern prelude, never from a
# same-named local module. Callers that leave the flag unset still see
# identifiers only, so `::std` stays `std`.
ABSOLUTE_PATH_SEGMENT = "::"
# Alias marker for `use ... as _`: unlike an unaliased import (`alias is None`),
# an anonymous import brings no identifier into scope.
ANONYMOUS_ALIAS = "_"
# Keywords that cannot appear at depth 0 inside `<...>` generic arguments or
# qualified paths (`as`, `for`, `fn`, `unsafe`, `extern`, `const`, `mut`,
# `dyn`, `impl`, `async`, `crate`, `self`, `super`, `Self` can).
_NON_GENERIC_KEYWORDS = frozenset(
    (
        "await",
        "break",
        "continue",
        "else",
        "enum",
        "if",
        "in",
        "let",
        "loop",
        "match",
        "mod",
        "move",
        "pub",
        "ref",
        "return",
        "static",
        "struct",
        "trait",
        "type",
        "use",
        "where",
        "while",
        "yield",
    )
)
_TYPE_DELIM_PREFIX_KEYWORDS = frozenset(
    ("as", "dyn", "enum", "fn", "impl", "struct", "type", "union")
)


def _is_ident_start(ch: str) -> bool:
    return ch == "_" or ch.isalpha()


def _is_ident_continue(ch: str) -> bool:
    return ch == "_" or ch.isalnum()


def canonical_ident(name: str) -> str:
    """Return the canonical name for a plain or raw Rust identifier."""
    return name[2:] if name.startswith("r#") else name


def _is_metavar(code: Sequence[Token], idx: int) -> bool:
    """Return True when `code[idx]` is a macro metavariable name written `$name`."""
    return idx >= 1 and code[idx - 1].kind == "PUNCT" and code[idx - 1].text == "$"


def _is_adjacent_punct(
    code: Sequence[Token], left_idx: int, right_idx: int, left_text: str, right_text: str
) -> bool:
    """Return True when two tokens are adjacent punctuation with matching texts."""
    return (
        code[left_idx].kind == "PUNCT"
        and code[right_idx].kind == "PUNCT"
        and code[left_idx].text == left_text
        and code[right_idx].text == right_text
        and code[left_idx].end == code[right_idx].start
    )


def _is_expr_operand_end(code: Sequence[Token], idx: int, include_brace: bool = True) -> bool:
    """Return True when `code[idx]` can end an expression operand."""
    tok = code[idx]
    if tok.kind in ("RAW_IDENT", "NUMBER", "STRING", "CHAR"):
        return True
    if tok.kind == "IDENT":
        return tok.text not in PATH_PREFIX_KEYWORDS or _is_metavar(code, idx)
    if tok.kind == "PUNCT":
        return tok.text in (")", "]", "}") if include_brace else tok.text in (")", "]")
    return False


def _is_type_alias_rhs(code: Sequence[Token], eq_idx: int) -> bool:
    """Return True when `=` at `eq_idx` introduces a `type` alias right-hand side."""
    probe = eq_idx - 1
    while probe >= 0:
        tok = code[probe]
        if tok.kind == "PUNCT" and tok.text in (";", "{", "}"):
            break
        if tok.kind == "IDENT" and tok.text == "type" and not _is_metavar(code, probe):
            return True
        if tok.kind == "IDENT" and tok.text == "let" and not _is_metavar(code, probe):
            return False
        probe -= 1
    return False


def _before_attributes(code: Sequence[Token], idx: int) -> int:
    """Return the index of the token before any outer attributes ending at `idx`."""
    while idx >= 0 and code[idx].kind == "PUNCT" and code[idx].text == "]":
        depth = 0
        open_idx = idx
        while open_idx >= 0:
            tok = code[open_idx]
            if tok.kind == "PUNCT":
                if tok.text == "]":
                    depth += 1
                elif tok.text == "[":
                    depth -= 1
                    if depth == 0:
                        break
            open_idx -= 1
        if open_idx < 1 or code[open_idx - 1].kind != "PUNCT" or code[open_idx - 1].text != "#":
            return idx
        idx = open_idx - 2
    return idx


def _is_item_keyword(code: Sequence[Token], idx: int, keywords: Sequence[str]) -> bool:
    """Return True when `code[idx]` is an item keyword, not a bare `fn(...)` pointer type."""
    tok = code[idx]
    if tok.kind != "IDENT" or tok.text not in keywords:
        return False
    if tok.text != "fn":
        return True
    # A function item names itself (`fn name` or `fn $name`); a bare function
    # pointer type opens its parameter list straight after `fn`.
    nxt = code[idx + 1] if idx + 1 < len(code) else None
    return not (nxt is not None and nxt.kind == "PUNCT" and nxt.text == "(")


def _inside_unclosed_angle(code: Sequence[Token], start: int, end: int) -> bool:
    """Return True when `code[start..=end]` leaves a `<` unclosed.

    A braced block after such a `<` is a braced const generic argument or
    default (`struct S<const N: usize = { 1 }>`), part of the item header
    rather than a finished item body.
    """
    depth = 0
    for probe in range(start + 1, end + 1):
        tok = code[probe]
        if tok.kind != "PUNCT":
            continue
        if tok.text == "<":
            depth += 1
        elif tok.text == ">" and not _is_adjacent_punct(code, probe - 1, probe, "-", ">"):
            depth -= 1
    return depth > 0


def _is_plain_eq(code: Sequence[Token], idx: int) -> bool:
    """Return True when `code[idx]` is a standalone `=`, not `==`, `!=`, `<=`, `>=`, or `=>`."""
    tok = code[idx]
    if tok.kind != "PUNCT" or tok.text != "=":
        return False
    if idx >= 1 and any(
        _is_adjacent_punct(code, idx - 1, idx, ch, "=") for ch in ("=", "!", "<", ">")
    ):
        return False
    if idx + 1 < len(code) and any(
        _is_adjacent_punct(code, idx, idx + 1, "=", ch) for ch in ("=", ">")
    ):
        return False
    return True


def _field_value_colon(code: Sequence[Token], colon_idx: int) -> bool:
    """Recognize a struct literal field colon without treating declarations as values."""
    if colon_idx < 2:
        return False
    label = code[colon_idx - 1]
    # A field label is an identifier or a tuple-struct index such as `0`.
    if label.kind not in ("IDENT", "RAW_IDENT") and not (
        label.kind == "NUMBER" and label.text.isdigit()
    ):
        return False
    sep_idx = _before_attributes(code, colon_idx - 2)
    if sep_idx < 0 or code[sep_idx].text not in ("{", ","):
        return False

    # Find the enclosing brace, skipping complete earlier field expressions.
    pairs = {")": "(", "]": "[", "}": "{"}
    stack: List[str] = []
    probe = sep_idx
    while probe >= 0:
        tok = code[probe]
        if tok.kind == "PUNCT":
            if tok.text in pairs:
                stack.append(pairs[tok.text])
            elif tok.text in ("(", "[", "{"):
                if stack:
                    if stack.pop() != tok.text:
                        return False
                elif tok.text == "{":
                    break
                else:
                    return False
        probe -= 1
    if probe < 0:
        return False

    # A declaration (including an enum's struct variant) contains types.
    # A brace following an expression path is a struct literal instead.
    item_body_keywords = ("fn", "struct", "enum", "union", "trait", "impl", "mod")
    while probe >= 0:
        paren_depth = 0
        bracket_depth = 0
        saw_comma = False
        saw_eq = False
        probe -= 1
        while probe >= 0:
            tok = code[probe]
            if tok.kind == "PUNCT" and tok.text == "}":
                # Earlier enum variants can have their own braced fields.
                # Skip a sibling body, but do not cross a previous item body.
                depth = 1
                probe -= 1
                while probe >= 0 and depth:
                    tok = code[probe]
                    if tok.kind == "PUNCT":
                        if tok.text == "}":
                            depth += 1
                        elif tok.text == "{":
                            depth -= 1
                    probe -= 1
                if depth:
                    break
                header_idx = probe
                while header_idx >= 0 and code[header_idx].text not in ("{", "}", ";"):
                    if _is_item_keyword(code, header_idx, item_body_keywords):
                        break
                    header_idx -= 1
                if header_idx >= 0:
                    if _is_item_keyword(
                        code, header_idx, item_body_keywords
                    ) and not _inside_unclosed_angle(code, header_idx, probe):
                        break
                continue
            if tok.kind == "PUNCT":
                if tok.text == ")":
                    paren_depth += 1
                    probe -= 1
                    continue
                if tok.text == "(":
                    if paren_depth == 0:
                        return True
                    paren_depth -= 1
                    probe -= 1
                    continue
                if tok.text == "]":
                    bracket_depth += 1
                    probe -= 1
                    continue
                if tok.text == "[":
                    if bracket_depth == 0:
                        return True
                    bracket_depth -= 1
                    probe -= 1
                    continue
                if paren_depth == 0 and bracket_depth == 0:
                    if tok.text == ">":
                        # A turbofish's commas separate its generic arguments, not
                        # variants, so skip the whole `::<...>` before reading `,`/`=`.
                        turbofish_open = _turbofish_open_idx(code, probe)
                        if turbofish_open is not None:
                            probe = turbofish_open - 1
                            continue
                    if tok.text == ",":
                        saw_comma = True
                    elif not saw_comma and _is_plain_eq(code, probe):
                        saw_eq = True
            if tok.kind == "IDENT" and tok.text in ("struct", "enum", "union"):
                return False
            if _is_item_keyword(code, probe, ("fn",)):
                return True
            if tok.kind == "PUNCT" and tok.text in ("{", ";"):
                # A standalone `=` directly introducing a braced block inside an
                # enclosing `{...}` (e.g. an enum discriminant) is expression context.
                if tok.text == "{" and saw_eq:
                    return True
                break
            probe -= 1
        if probe < 0 or code[probe].text != "{":
            break
    return True


def _delim_opens_type(code: Sequence[Token], delim_idx: int) -> Optional[bool]:
    """Return True/False if `(` or `[` at `delim_idx` is a type delimiter, or None after `,`."""
    if delim_idx == 0:
        return False
    before = code[delim_idx - 1]
    if before.kind == "PUNCT":
        if before.text == ":":
            return not _field_value_colon(code, delim_idx - 1)
        if before.text == "<":
            return True
        if (
            before.text == ">"
            and delim_idx >= 2
            and _is_adjacent_punct(code, delim_idx - 2, delim_idx - 1, "-", ">")
        ):
            return True
        if before.text == "=":
            return _is_type_alias_rhs(code, delim_idx - 1)
        if before.text == ",":
            return None
        return False
    if before.kind == "IDENT" and not _is_metavar(code, delim_idx - 1):
        if before.text in _TYPE_DELIM_PREFIX_KEYWORDS or (
            code[delim_idx].text == "(" and before.text in ("Fn", "FnMut", "FnOnce")
        ):
            return True
        if code[delim_idx].text == "(":
            return (
                delim_idx >= 2
                and code[delim_idx - 2].kind == "IDENT"
                and code[delim_idx - 2].text in ("struct", "enum", "fn", "trait")
            )
    return False


def _in_type_delim(code: Sequence[Token], idx: int) -> bool:
    """Return True when a `,`/`(`/ `[` at `idx` sits in a type context, not a call/tuple expr."""
    paren_depth = 0
    bracket_depth = 0
    brace_depth = 0
    probe = idx
    while probe >= 0:
        tok = code[probe]
        if tok.kind == "PUNCT":
            if tok.text == ")":
                paren_depth += 1
            elif tok.text == "(":
                if paren_depth == 0:
                    res = _delim_opens_type(code, probe)
                    if res is not None:
                        return res
                    probe -= 1
                    continue
                paren_depth -= 1
            elif tok.text == "]":
                bracket_depth += 1
            elif tok.text == "[":
                if bracket_depth == 0:
                    res = _delim_opens_type(code, probe)
                    if res is not None:
                        return res
                    probe -= 1
                    continue
                bracket_depth -= 1
            elif tok.text == "}":
                brace_depth += 1
            elif tok.text == "{":
                if brace_depth == 0:
                    return True
                brace_depth -= 1
            elif tok.text == ";" and paren_depth == 0 and bracket_depth == 0 and brace_depth == 0:
                return True
        probe -= 1
    return True


def _is_punct(code: Sequence[Token], idx: int, text: str) -> bool:
    """True when `code[idx]` exists and is the punctuation `text`."""
    return 0 <= idx < len(code) and code[idx].kind == "PUNCT" and code[idx].text == text


class _GenericOpen(NamedTuple):
    """The `<` matching a closing `>`, with what the backward scan saw between them."""

    open_idx: int
    saw_comma: bool
    saw_non_trailing_gt: bool


def _rules_out_generic_args(code: Sequence[Token], probe: int) -> bool:
    """True when depth-0 punctuation at `probe` (other than `<`/`>`) cannot sit inside `<...>`."""
    tok = code[probe]
    if tok.text in (";", "|", "^", "%", "/", "."):
        return True
    if tok.text == "=" and (
        (
            probe >= 1
            and code[probe - 1].kind == "PUNCT"
            and code[probe - 1].text in ("=", "!", "<", ">")
            and code[probe - 1].end == tok.start
        )
        or (probe + 1 < len(code) and _is_adjacent_punct(code, probe, probe + 1, "=", "="))
    ):
        return True
    return (
        tok.text == "&"
        and probe >= 1
        and _is_adjacent_punct(code, probe - 1, probe, "&", "&")
        and probe >= 2
        and _is_expr_operand_end(code, probe - 2)
    )


def _scan_generic_open(code: Sequence[Token], gt_idx: int) -> Optional[_GenericOpen]:
    """Scan back from the `>` at `gt_idx` to its matching `<`.

    None when the tokens rule out generics.
    """
    # `->` and `=>` end with `>` but open a type or expression, so `::` after them is leading.
    if gt_idx >= 1 and (
        _is_adjacent_punct(code, gt_idx - 1, gt_idx, "-", ">")
        or _is_adjacent_punct(code, gt_idx - 1, gt_idx, "=", ">")
    ):
        return None

    angle_depth = 1
    paren_depth = 0
    bracket_depth = 0
    brace_depth = 0
    saw_comma = False
    trailing_gt = True
    saw_non_trailing_gt = False

    probe = gt_idx - 1
    while probe >= 0:
        tok = code[probe]
        if tok.kind == "PUNCT":
            if tok.text == ")":
                paren_depth += 1
                trailing_gt = False
                probe -= 1
                continue
            if tok.text == "(":
                if paren_depth == 0:
                    return None
                paren_depth -= 1
                probe -= 1
                continue
            if tok.text == "]":
                bracket_depth += 1
                trailing_gt = False
                probe -= 1
                continue
            if tok.text == "[":
                if bracket_depth == 0:
                    return None
                bracket_depth -= 1
                probe -= 1
                continue
            if tok.text == "}":
                if paren_depth == 0 and bracket_depth == 0 and brace_depth == 0:
                    # Inside `<...>`, a `{ ... }` const-generic block can only be
                    # followed at depth 0 by `,` or `>`, never a statement like `c >`.
                    nxt = code[probe + 1]
                    if not (nxt.kind == "PUNCT" and nxt.text in (",", ">")):
                        return None
                brace_depth += 1
                trailing_gt = False
                probe -= 1
                continue
            if tok.text == "{":
                if brace_depth == 0:
                    return None
                brace_depth -= 1
                if paren_depth == 0 and bracket_depth == 0 and brace_depth == 0:
                    if probe == 0:
                        return None
                    prev = code[probe - 1]
                    if not (
                        (prev.kind == "PUNCT" and prev.text in ("<", ",", "="))
                        or (prev.kind == "IDENT" and prev.text == "const")
                    ):
                        return None
                probe -= 1
                continue

        if paren_depth > 0 or bracket_depth > 0 or brace_depth > 0:
            probe -= 1
            continue

        if tok.kind == "PUNCT":
            if tok.text == ">":
                if probe >= 1 and _is_adjacent_punct(code, probe - 1, probe, "-", ">"):
                    trailing_gt = False
                    probe -= 2
                    continue
                if probe >= 1 and _is_adjacent_punct(code, probe - 1, probe, "=", ">"):
                    return None
                if not trailing_gt:
                    saw_non_trailing_gt = True
                angle_depth += 1
                probe -= 1
                continue

            trailing_gt = False
            if _rules_out_generic_args(code, probe):
                return None
            if tok.text == ",":
                saw_comma = True
            if tok.text == "<":
                angle_depth -= 1
                if angle_depth == 0:
                    return _GenericOpen(probe, saw_comma, saw_non_trailing_gt)
        else:
            trailing_gt = False
            if (
                tok.kind == "IDENT"
                and tok.text in _NON_GENERIC_KEYWORDS
                and not _is_metavar(code, probe)
            ):
                return None

        probe -= 1
    return None


def _generic_open_context_ok(code: Sequence[Token], gt_idx: int, scan: _GenericOpen) -> bool:
    """True when the tokens before the matched `<` let `<...>` be generic arguments."""
    open_idx = scan.open_idx
    # Second `<` of `<<` cannot match an outer `>` whose inner `<` was unclosed.
    if open_idx >= 1 and _is_adjacent_punct(code, open_idx - 1, open_idx, "<", "<"):
        return False

    # `a << 1 >> ::std`: `<<` before an operand with no inner `>` before the tail `>>`.
    if (
        open_idx + 1 < gt_idx
        and _is_adjacent_punct(code, open_idx, open_idx + 1, "<", "<")
        and not scan.saw_non_trailing_gt
        and open_idx >= 1
        and _is_expr_operand_end(code, open_idx - 1)
    ):
        return False

    if open_idx == 0 or _is_punct(code, open_idx - 1, "::"):
        return True

    prev = code[open_idx - 1]
    is_path_ident = prev.kind == "RAW_IDENT" or (
        prev.kind == "IDENT"
        and (prev.text not in PATH_PREFIX_KEYWORDS or _is_metavar(code, open_idx - 1))
    )
    if not is_path_ident:
        # Qualified path `<T as Trait>::...` cannot immediately follow an expression value.
        return not _is_expr_operand_end(code, open_idx - 1, include_brace=False)

    if not scan.saw_comma:
        return True

    path_start = open_idx - 1
    while (
        path_start >= 2
        and code[path_start - 1].kind == "PUNCT"
        and code[path_start - 1].text == "::"
        and code[path_start - 2].kind in ("IDENT", "RAW_IDENT")
    ):
        path_start -= 2
    if (
        path_start >= 1
        and code[path_start - 1].kind == "PUNCT"
        and code[path_start - 1].text == "::"
    ):
        path_start -= 1
    if path_start == 0 or not (
        code[path_start - 1].kind == "PUNCT" and code[path_start - 1].text in ("(", "[", ",")
    ):
        return True

    return _in_type_delim(code, path_start - 1)


def _generic_open_idx(code: Sequence[Token], gt_idx: int) -> Optional[int]:
    """Return the `<` that the `>` at `gt_idx` closes as generics, else None."""
    scan = _scan_generic_open(code, gt_idx)
    if scan is None or not _generic_open_context_ok(code, gt_idx, scan):
        return None
    return scan.open_idx


def _is_generic_close(code: Sequence[Token], gt_idx: int) -> bool:
    """Return True when `>` at `gt_idx` closes `<...>`.

    False for `->`, `=>`, or a comparison/shift.
    """
    return _generic_open_idx(code, gt_idx) is not None


def _turbofish_open_idx(code: Sequence[Token], gt_idx: int) -> Optional[int]:
    """Return the `<` of the turbofish `::<...>` that the `>` at `gt_idx` closes, else None."""
    open_idx = _generic_open_idx(code, gt_idx)
    if open_idx is None or not _is_punct(code, open_idx - 1, "::"):
        return None
    return open_idx


def _scan_ident_end(src: str, pos: int) -> int:
    length = len(src)
    while pos < length and _is_ident_continue(src[pos]):
        pos += 1
    return pos


def tokenize(src: str) -> List[Token]:
    """Tokenize Rust source preserving exact character offsets and line numbers."""
    tokens: List[Token] = []
    index = 0
    length = len(src)
    line = 1

    while index < length:
        ch = src[index]
        start = index
        start_line = line

        # Whitespace
        if ch.isspace():
            while index < length and src[index].isspace():
                if src[index] == "\n":
                    line += 1
                index += 1
            tokens.append(Token("WS", src[start:index], start, index, start_line))
            continue

        # Line comment: // ...
        if ch == "/" and index + 1 < length and src[index + 1] == "/":
            nl = src.find("\n", index + 2)
            index = length if nl < 0 else nl
            tokens.append(Token("COMMENT", src[start:index], start, index, start_line))
            continue

        # Nested block comment: /* ... */
        if ch == "/" and index + 1 < length and src[index + 1] == "*":
            depth = 1
            index += 2
            while index < length and depth > 0:
                if src[index] == "/" and index + 1 < length and src[index + 1] == "*":
                    depth += 1
                    index += 2
                elif src[index] == "*" and index + 1 < length and src[index + 1] == "/":
                    depth -= 1
                    index += 2
                else:
                    if src[index] == "\n":
                        line += 1
                    index += 1
            tokens.append(Token("COMMENT", src[start:index], start, index, start_line))
            continue

        # Raw strings: r#*"..."#*, br#*"..."#*, cr#*"..."#*
        if ch in ("r", "b", "c"):
            found = RAW_STR_PREFIX_RE.match(src, index)
            if found:
                hashes = found.group(1)
                end_pat = '"' + hashes
                end_pos = src.find(end_pat, found.end())
                index = length if end_pos < 0 else end_pos + len(end_pat)
                text = src[start:index]
                line += text.count("\n")
                tokens.append(Token("STRING", text, start, index, start_line))
                continue

        # Normal, byte, or C string: "...", b"...", c"..."
        if ch == '"' or (ch in ("b", "c") and index + 1 < length and src[index + 1] == '"'):
            index += 1 if ch == '"' else 2
            while index < length:
                char = src[index]
                if char == "\\" and index + 1 < length:
                    if src[index + 1] == "\n":
                        line += 1
                    index += 2
                elif char == '"':
                    index += 1
                    break
                else:
                    if char == "\n":
                        line += 1
                    index += 1
            tokens.append(Token("STRING", src[start:index], start, index, start_line))
            continue

        # Byte char literal: b'...'
        if ch == "b" and index + 1 < length and src[index + 1] == "'":
            found = BYTE_CHAR_LIT_RE.match(src, index)
            if found:
                index = found.end()
                tokens.append(Token("CHAR", src[start:index], start, index, start_line))
                continue

        # Char literal or lifetime: '...' vs 'a / '_ / 'r#ident
        if ch == "'":
            found = CHAR_LIT_RE.match(src, index)
            if found:
                index = found.end()
                tokens.append(Token("CHAR", src[start:index], start, index, start_line))
                continue
            if (
                index + 3 < length
                and src[index + 1] == "r"
                and src[index + 2] == "#"
                and _is_ident_start(src[index + 3])
            ):
                index = _scan_ident_end(src, index + 4)
                tokens.append(Token("LIFETIME", src[start:index], start, index, start_line))
                continue
            if index + 1 < length and _is_ident_start(src[index + 1]):
                index = _scan_ident_end(src, index + 2)
                tokens.append(Token("LIFETIME", src[start:index], start, index, start_line))
                continue
            index += 1
            tokens.append(Token("PUNCT", ch, start, index, start_line))
            continue

        # Raw identifier: r#<ident>
        if (
            ch == "r"
            and index + 2 < length
            and src[index + 1] == "#"
            and _is_ident_start(src[index + 2])
        ):
            index = _scan_ident_end(src, index + 3)
            tokens.append(Token("RAW_IDENT", src[start:index], start, index, start_line))
            continue

        # Identifier
        if _is_ident_start(ch):
            index = _scan_ident_end(src, index + 1)
            tokens.append(Token("IDENT", src[start:index], start, index, start_line))
            continue

        # Numeric literal
        if ch.isdigit():
            found = NUMBER_RE.match(src, index)
            index = found.end() if found else index + 1
            tokens.append(Token("NUMBER", src[start:index], start, index, start_line))
            continue

        # Path separator ::
        if ch == ":" and index + 1 < length and src[index + 1] == ":":
            index += 2
            tokens.append(Token("PUNCT", "::", start, index, start_line))
            continue

        # Single punctuation character
        index += 1
        tokens.append(Token("PUNCT", ch, start, index, start_line))

    return tokens


def _blank_preserving_newlines(text: str) -> str:
    return "".join("\n" if ch == "\n" else " " for ch in text)


def strip_comments_and_strings(src: str) -> str:
    """Replace Rust comments and string/char literals with spaces, preserving newlines."""
    out: List[str] = []
    for tok in tokenize(src):
        if tok.kind in ("COMMENT", "STRING", "CHAR"):
            out.append(_blank_preserving_newlines(tok.text))
        else:
            out.append(tok.text)
    return "".join(out)


def strip_comments(src: str) -> str:
    """Replace Rust comments with spaces while keeping string literals and newlines intact."""
    out: List[str] = []
    for tok in tokenize(src):
        if tok.kind == "COMMENT":
            out.append(_blank_preserving_newlines(tok.text))
        else:
            out.append(tok.text)
    return "".join(out)


def unquote_rust_string(tok: Token) -> Optional[str]:
    """Decode a Rust string or raw-string token to its string value."""
    if tok.kind != "STRING":
        return None
    text = tok.text
    found = RAW_STR_PREFIX_RE.match(text)
    if found:
        hashes = found.group(1)
        body_start = found.end()
        body_end = len(text) - 1 - len(hashes)
        return text[body_start:body_end] if body_end >= body_start else ""
    start = 1 if text.startswith('"') else 2
    if not text.endswith('"') or len(text) <= start:
        return None
    body = text[start:-1]
    out: List[str] = []
    index = 0
    length = len(body)
    simple = {"n": "\n", "r": "\r", "t": "\t", "\\": "\\", '"': '"', "'": "'", "0": "\0"}
    while index < length:
        char = body[index]
        if char == "\\" and index + 1 < length:
            nxt = body[index + 1]
            if nxt in simple:
                out.append(simple[nxt])
                index += 2
            elif nxt == "\n":
                index += 2
                while index < length and body[index] in (" ", "\t", "\r"):
                    index += 1
            elif nxt == "x" and index + 3 < length:
                try:
                    out.append(chr(int(body[index + 2 : index + 4], 16)))
                    index += 4
                except ValueError:
                    out.append(body[index : index + 2])
                    index += 2
            elif nxt == "u" and index + 2 < length and body[index + 2] == "{":
                close = body.find("}", index + 3)
                if close > index + 3:
                    hex_val = body[index + 3 : close].replace("_", "")
                    try:
                        out.append(chr(int(hex_val, 16)))
                        index = close + 1
                        continue
                    except ValueError:
                        pass
                out.append(char)
                index += 1
            else:
                out.append(nxt)
                index += 2
        else:
            out.append(char)
            index += 1
    return "".join(out)


def _find_matching_delim(toks: Sequence[Token], open_idx: int, open_ch: str, close_ch: str) -> int:
    """Return index of matching close_ch for open_ch at open_idx, or len(toks) - 1."""
    depth = 0
    for idx in range(open_idx, len(toks)):
        tok = toks[idx]
        if tok.kind == "PUNCT":
            if tok.text == open_ch:
                depth += 1
            elif tok.text == close_ch:
                depth -= 1
                if depth == 0:
                    return idx
    return len(toks) - 1


def _split_top_level_commas(toks: Sequence[Token]) -> List[List[Token]]:
    """Split tokens on top-level commas outside (), [], {}."""
    groups: List[List[Token]] = []
    cur: List[Token] = []
    depth = 0
    for tok in toks:
        if tok.kind == "PUNCT":
            if tok.text in ("(", "[", "{"):
                depth += 1
            elif tok.text in (")", "]", "}"):
                depth = max(0, depth - 1)
            elif tok.text == "," and depth == 0:
                if cur:
                    groups.append(cur)
                    cur = []
                continue
        cur.append(tok)
    if cur:
        groups.append(cur)
    return groups


def is_test_only_cfg_pred(toks: Sequence[Token], test_support: bool = True) -> bool:
    """True when a cfg(...) predicate can hold only under test or test-support."""
    if not toks:
        return False
    # Single identifier: `test` (plain or raw)
    if len(toks) == 1:
        return toks[0].kind in ("IDENT", "RAW_IDENT") and canonical_ident(toks[0].text) == "test"
    # Key-value predicate: `feature = "test-support"`
    if (
        len(toks) == 3
        and toks[0].kind == "IDENT"
        and toks[0].text == "feature"
        and toks[1].kind == "PUNCT"
        and toks[1].text == "="
        and toks[2].kind == "STRING"
    ):
        return test_support and unquote_rust_string(toks[2]) == "test-support"
    # Compound predicate: `any(...)`, `all(...)`, `not(...)` (plain or raw)
    if (
        len(toks) >= 3
        and toks[0].kind in ("IDENT", "RAW_IDENT")
        and toks[1].kind == "PUNCT"
        and toks[1].text == "("
        and _find_matching_delim(toks, 1, "(", ")") == len(toks) - 1
    ):
        op = canonical_ident(toks[0].text)
        inner = toks[2:-1]
        if op == "any":
            preds = _split_top_level_commas(inner)
            return bool(preds) and all(is_test_only_cfg_pred(pred, test_support) for pred in preds)
        if op == "all":
            preds = _split_top_level_commas(inner)
            return any(is_test_only_cfg_pred(pred, test_support) for pred in preds)
        if op == "not":
            return False
    return False


def is_test_cfg_attr(attr_body: Sequence[Token], test_support: bool = True) -> bool:
    """True when the tokens inside `#[ ... ]` form a test-only `cfg(...)` attribute."""
    if (
        len(attr_body) >= 3
        and attr_body[0].kind in ("IDENT", "RAW_IDENT")
        and canonical_ident(attr_body[0].text) == "cfg"
        and attr_body[1].kind == "PUNCT"
        and attr_body[1].text == "("
        and _find_matching_delim(attr_body, 1, "(", ")") == len(attr_body) - 1
    ):
        return is_test_only_cfg_pred(attr_body[2:-1], test_support)
    return False


def has_test_cfg(attrs: Sequence[Sequence[Token]], test_support: bool = True) -> bool:
    """True when any attribute body in `attrs` is a test-only `cfg(...)`."""
    return any(is_test_cfg_attr(body, test_support) for body in attrs)


def parse_visibility(toks: Sequence[Token], idx: int) -> Tuple[Optional[str], int]:
    """Parse optional Rust visibility (`pub` or `pub(...)`) at `idx`."""
    length = len(toks)
    if idx < length and toks[idx].kind == "IDENT" and toks[idx].text == "pub":
        if idx + 1 < length and toks[idx + 1].kind == "PUNCT" and toks[idx + 1].text == "(":
            close = _find_matching_delim(toks, idx + 1, "(", ")")
            return "pub_restricted", close + 1
        return "pub", idx + 1
    return None, idx


def _parse_outer_attrs(toks: Sequence[Token], idx: int) -> Tuple[List[Tuple[Token, ...]], int]:
    """Consume consecutive outer attributes `#[...]` starting at `idx`."""
    attrs: List[Tuple[Token, ...]] = []
    length = len(toks)
    while (
        idx + 1 < length
        and toks[idx].kind == "PUNCT"
        and toks[idx].text == "#"
        and toks[idx + 1].kind == "PUNCT"
        and toks[idx + 1].text == "["
    ):
        close = _find_matching_delim(toks, idx + 1, "[", "]")
        attrs.append(tuple(toks[idx + 2 : close]))
        idx = close + 1
    return attrs, idx


def flatten_use_tokens(
    toks: Sequence[Token],
    prefix: Tuple[str, ...] = (),
    keep_self: bool = False,
    keep_absolute: bool = False,
) -> List[Tuple[Tuple[str, ...], Optional[str]]]:
    """Flatten a Rust `use` tree token sequence into `(canonical_segments, alias)` pairs.

    `keep_absolute` retains a leading `::` as `ABSOLUTE_PATH_SEGMENT`. The
    default drops it: crate-relative gates still see `::std::io` as `std::io`.
    The terminal guard sets the flag, because a dropped `::` makes an
    extern-prelude path look like a same-named local module.

    An unaliased import (`use a::B`) yields `alias = None`; an anonymous import
    (`use a::B as _`) yields `alias = ANONYMOUS_ALIAS` (`"_"`) so callers can
    distinguish an unaliased import from one that binds no name (use
    `bound_use_name`).
    """
    out: List[Tuple[Tuple[str, ...], Optional[str]]] = []
    for item in _split_top_level_commas(toks):
        if not item:
            continue
        # Check for grouped subtree: `<prefix> { ... }`
        if item[-1].kind == "PUNCT" and item[-1].text == "}":
            # Locate matching `{` for the trailing `}`
            brace_open = None
            depth = 0
            for probe in range(len(item) - 1, -1, -1):
                if item[probe].kind == "PUNCT":
                    if item[probe].text == "}":
                        depth += 1
                    elif item[probe].text == "{":
                        depth -= 1
                        if depth == 0:
                            brace_open = probe
                            break
            if brace_open is not None:
                head_segs = _extract_path_segments(item[:brace_open], keep_absolute=keep_absolute)
                out.extend(
                    flatten_use_tokens(
                        item[brace_open + 1 : -1],
                        prefix + head_segs,
                        keep_self=keep_self,
                        keep_absolute=keep_absolute,
                    )
                )
                continue

        # Leaf item: optional `as <alias>` at end
        alias: Optional[str] = None
        path_part = item
        if (
            len(item) >= 2
            and item[-2].kind == "IDENT"
            and item[-2].text == "as"
            and item[-1].kind in ("IDENT", "RAW_IDENT")
        ):
            alias = canonical_ident(item[-1].text)
            path_part = item[:-2]

        segs = _extract_path_segments(path_part, keep_absolute=keep_absolute)
        if not segs:
            continue
        if segs == ("self",) and prefix and not keep_self:
            out.append((prefix, alias))
        else:
            out.append((prefix + segs, alias))
    return out


def bound_use_name(segs: Sequence[str], alias: Optional[str]) -> Optional[str]:
    """Return the local identifier bound by a flattened `(segs, alias)` pair, or None.

    Glob imports (`*`) and anonymous imports (`as _`, where `alias ==
    ANONYMOUS_ALIAS`) bind no identifier in the importing scope.
    """
    if not segs or segs[-1] == "*" or alias == ANONYMOUS_ALIAS:
        return None
    return alias or segs[-1]


def _extract_path_segments(toks: Sequence[Token], keep_absolute: bool = False) -> Tuple[str, ...]:
    """Extract canonical path segments (and `*`) from a `::`-separated token slice.

    With `keep_absolute`, a leading `::` (after trivia) is kept as
    `ABSOLUTE_PATH_SEGMENT` even when the slice has no identifier, as in
    `::{elsewhere::item}`. Otherwise only identifiers and `*` are returned.
    """
    segs: List[str] = []
    absolute = False
    if keep_absolute:
        for tok in toks:
            if tok.kind in ("WS", "COMMENT"):
                continue
            absolute = tok.kind == "PUNCT" and tok.text == "::"
            break
    for tok in toks:
        if tok.kind in ("IDENT", "RAW_IDENT"):
            segs.append(canonical_ident(tok.text))
        elif tok.kind == "PUNCT" and tok.text == "*":
            segs.append("*")
    if absolute:
        return (ABSOLUTE_PATH_SEGMENT,) + tuple(segs)
    return tuple(segs)


def resolve_path(segs: Sequence[str], mod_parts: Sequence[str]) -> Optional[List[str]]:
    """Resolve a crate-relative path (`crate`/`super`/`self`) to module segments, or None."""
    if not segs:
        return None
    head = segs[0]
    if head == "crate":
        return list(segs[1:])
    if head == "super":
        up = 0
        while up < len(segs) and segs[up] == "super":
            up += 1
        if up > len(mod_parts):
            return None
        return list(mod_parts[: len(mod_parts) - up]) + list(segs[up:])
    if head == "self":
        return list(mod_parts) + list(segs[1:])
    return None


def resolve_super_text(src: str, mod_parts: Sequence[str]) -> str:
    """Strip comments/strings and rewrite standalone `super::` prefixes to `crate::...`.

    Line numbers are preserved so regex bans over the returned text report the
    original file lines.
    """
    toks = tokenize(src)
    out: List[str] = []
    index = 0
    length = len(toks)
    prev_code: Optional[Token] = None

    while index < length:
        tok = toks[index]
        if tok.kind in ("COMMENT", "STRING", "CHAR"):
            out.append(_blank_preserving_newlines(tok.text))
            index += 1
            continue
        if tok.kind == "WS":
            out.append(tok.text)
            index += 1
            continue

        # Check for start of a `super::` chain not preceded by `::` or `.`
        if (
            tok.kind == "IDENT"
            and tok.text == "super"
            and (
                prev_code is None
                or not (prev_code.kind == "PUNCT" and prev_code.text in ("::", "."))
            )
        ):
            # Look ahead for one or more `super ::` pairs (allowing WS/COMMENT between)
            probe = index
            up = 0
            ws_between: List[str] = []
            while True:
                if probe >= length or not (
                    toks[probe].kind == "IDENT" and toks[probe].text == "super"
                ):
                    break
                cursor = probe + 1
                mid: List[str] = []
                while cursor < length and toks[cursor].kind in ("WS", "COMMENT"):
                    mid.append(
                        _blank_preserving_newlines(toks[cursor].text)
                        if toks[cursor].kind == "COMMENT"
                        else toks[cursor].text
                    )
                    cursor += 1
                if cursor < length and toks[cursor].kind == "PUNCT" and toks[cursor].text == "::":
                    up += 1
                    ws_between.extend(mid)
                    probe = cursor + 1
                    # Consume trailing WS/COMMENT before checking another `super`
                    k2 = probe
                    mid2: List[str] = []
                    while k2 < length and toks[k2].kind in ("WS", "COMMENT"):
                        mid2.append(
                            _blank_preserving_newlines(toks[k2].text)
                            if toks[k2].kind == "COMMENT"
                            else toks[k2].text
                        )
                        k2 += 1
                    if k2 < length and toks[k2].kind == "IDENT" and toks[k2].text == "super":
                        ws_between.extend(mid2)
                        probe = k2
                        continue
                    break
                break
            if up > 0:
                keep = max(0, len(mod_parts) - up)
                base = "::".join(mod_parts[:keep])
                rewritten = "crate::" if not base else f"crate::{base}::"
                # Preserve any newlines that occurred inside the replaced super:: chain
                newlines = "".join("\n" for span in ws_between for ch in span if ch == "\n")
                out.append(newlines + rewritten)
                prev_code = toks[probe - 1]
                index = probe
                continue

        out.append(tok.text)
        prev_code = tok
        index += 1

    return "".join(out)


def is_facade_body(body_code_toks: Sequence[Token]) -> bool:
    """True when an inline module body holds only bare `pub use` statements."""
    length = len(body_code_toks)
    if length == 0:
        return False
    idx = 0
    count = 0
    while idx < length:
        _attrs, idx = _parse_outer_attrs(body_code_toks, idx)
        vis, idx = parse_visibility(body_code_toks, idx)
        if vis != "pub":
            return False
        if idx >= length or not (
            body_code_toks[idx].kind == "IDENT" and body_code_toks[idx].text == "use"
        ):
            return False
        idx += 1
        semi = None
        brace_depth = 0
        while idx < length:
            token = body_code_toks[idx]
            if token.kind == "PUNCT":
                if token.text == "{":
                    brace_depth += 1
                elif token.text == "}":
                    brace_depth = max(0, brace_depth - 1)
                elif token.text == ";" and brace_depth == 0:
                    semi = idx
                    idx += 1
                    break
            idx += 1
        if semi is None:
            return False
        count += 1
    return count > 0


class _Frame(NamedTuple):
    is_mod: bool
    mod_path: Tuple[str, ...]
    is_test_only: bool
    mod_name: Optional[str]
    start_char: int
    body_tok_start: int
    vis: Optional[str]
    line: int


def _skip_impl_generics(code: Sequence[Token], probe: int) -> int:
    """Return the index after an `impl<...>` parameter list at `probe`.

    `probe` itself when there is none.
    """
    if not _is_punct(code, probe, "<"):
        return probe
    length = len(code)
    angle = 1
    paren_d = 0
    bracket_d = 0
    brace_d = 0
    probe += 1
    while probe < length and angle > 0:
        token = code[probe]
        if token.kind == "PUNCT":
            if token.text == "(":
                paren_d += 1
            elif token.text == ")":
                paren_d = max(0, paren_d - 1)
            elif token.text == "[":
                bracket_d += 1
            elif token.text == "]":
                bracket_d = max(0, bracket_d - 1)
            elif token.text == "{":
                brace_d += 1
            elif token.text == "}":
                brace_d = max(0, brace_d - 1)
            elif paren_d == 0 and bracket_d == 0 and brace_d == 0:
                if token.text == "<":
                    angle += 1
                elif token.text == ">" and not _is_adjacent_punct(code, probe - 1, probe, "-", ">"):
                    angle -= 1
        probe += 1
    return probe


def _inherent_impl_body_open(code: Sequence[Token], probe: int) -> Optional[int]:
    """Return the body `{` of the impl header from `probe`.

    None for a trait `impl ... for ...` or no body.
    """
    length = len(code)
    angle = 0
    paren_d = 0
    bracket_d = 0
    while probe < length:
        token = code[probe]
        if token.kind == "PUNCT":
            if token.text == "(":
                paren_d += 1
            elif token.text == ")":
                paren_d = max(0, paren_d - 1)
            elif token.text == "[":
                bracket_d += 1
            elif token.text == "]":
                bracket_d = max(0, bracket_d - 1)
            elif paren_d == 0 and bracket_d == 0:
                if token.text == "<":
                    angle += 1
                elif token.text == ">" and not _is_adjacent_punct(code, probe - 1, probe, "-", ">"):
                    angle = max(0, angle - 1)
                elif angle == 0 and token.text == "{":
                    return probe
                elif angle == 0 and token.text == ";":
                    return None
        elif (
            angle == 0
            and paren_d == 0
            and bracket_d == 0
            and token.kind == "IDENT"
            and token.text == "for"
            and not _is_punct(code, probe + 1, "<")
        ):
            return None
        probe += 1
    return None


def _scan_impl_target(code: Sequence[Token], probe: int) -> Optional[Tuple[Tuple[str, ...], int]]:
    """Return an inherent impl's target path segments and body `{` index, starting at `probe`."""
    length = len(code)
    if (
        probe >= length
        or code[probe].kind not in ("IDENT", "RAW_IDENT")
        or (code[probe].kind == "IDENT" and code[probe].text in PATH_PREFIX_KEYWORDS)
    ):
        return None

    target_segs = [canonical_ident(code[probe].text)]
    probe += 1
    while (
        probe + 1 < length
        and _is_punct(code, probe, "::")
        and code[probe + 1].kind in ("IDENT", "RAW_IDENT")
    ):
        target_segs.append(canonical_ident(code[probe + 1].text))
        probe += 2

    body_open = _inherent_impl_body_open(code, probe)
    if body_open is None:
        return None
    return tuple(target_segs), body_open


def _skip_fn_qualifiers(code: Sequence[Token], cursor: int) -> int:
    """Skip `const`, `async`, `unsafe` and `extern ["abi"]` qualifiers before `fn`."""
    length = len(code)
    while cursor < length:
        if code[cursor].kind == "IDENT" and code[cursor].text in ("const", "async", "unsafe"):
            cursor += 1
        elif code[cursor].kind == "IDENT" and code[cursor].text == "extern":
            cursor += 1
            if cursor < length and code[cursor].kind == "STRING":
                cursor += 1
        else:
            break
    return cursor


def _impl_method_names(
    code: Sequence[Token], body_open: int, test_support: bool
) -> Tuple[str, ...]:
    """Collect the non-test `fn` names declared directly in the impl body opened at `body_open`."""
    length = len(code)
    methods: List[str] = []
    found = body_open + 1
    b_depth = 0
    p_depth = 0
    br_depth = 0
    m_item_start = True
    m_test_cfg = False
    while found < length:
        mt = code[found]
        if m_item_start and b_depth == 0 and p_depth == 0 and br_depth == 0:
            if mt.kind == "PUNCT" and mt.text == "#" and _is_punct(code, found + 1, "["):
                attrs, next_m = _parse_outer_attrs(code, found)
                if has_test_cfg(attrs, test_support):
                    m_test_cfg = True
                found = next_m
                continue
            cursor = _skip_fn_qualifiers(code, parse_visibility(code, found)[1])
            if (
                _is_item_keyword(code, cursor, ("fn",))
                and cursor + 1 < length
                and code[cursor + 1].kind in ("IDENT", "RAW_IDENT")
                and not m_test_cfg
            ):
                methods.append(canonical_ident(code[cursor + 1].text))
        if mt.kind == "PUNCT":
            if mt.text == "{":
                b_depth += 1
                m_test_cfg = False
                m_item_start = True
            elif mt.text == "}":
                if b_depth == 0:
                    break
                b_depth -= 1
                m_test_cfg = False
                m_item_start = p_depth == 0 and br_depth == 0
            elif mt.text == "(":
                p_depth += 1
                m_item_start = False
            elif mt.text == ")":
                p_depth = max(0, p_depth - 1)
                m_item_start = False
            elif mt.text == "[":
                br_depth += 1
                m_item_start = False
            elif mt.text == "]":
                br_depth = max(0, br_depth - 1)
                m_item_start = False
            elif mt.text == ";" and b_depth == 0 and p_depth == 0 and br_depth == 0:
                m_test_cfg = False
                m_item_start = True
            else:
                m_item_start = False
        else:
            m_item_start = False
        found += 1
    return tuple(methods)


def _scan_inherent_impl(
    code: Sequence[Token],
    impl_idx: int,
    mod_path: Tuple[str, ...],
    is_test_only: bool,
    test_support: bool,
) -> Optional[InherentImpl]:
    """Parse an inherent `impl` header and its method names without advancing `scan_file`."""
    target = _scan_impl_target(code, _skip_impl_generics(code, impl_idx + 1))
    if target is None:
        return None
    target_segs, body_open = target
    return InherentImpl(
        mod_path=mod_path,
        is_test_only=is_test_only,
        target_segments=target_segs,
        methods=_impl_method_names(code, body_open, test_support),
        line=code[impl_idx].line,
    )


def _continues_path(code: Sequence[Token], index: int) -> bool:
    """True when the token at `index` is a mid-path segment such as `self` in `foo::self::bar`."""
    if not (index >= 2 and _is_punct(code, index - 1, "::")):
        return False
    prev = code[index - 2]
    return (
        prev.kind == "RAW_IDENT"
        or (
            prev.kind == "IDENT"
            and (
                prev.text not in PATH_PREFIX_KEYWORDS
                # `$for::...` qualifies a path with a metavariable
                or _is_metavar(code, index - 2)
            )
        )
        or (prev.kind == "PUNCT" and prev.text == ">" and _is_generic_close(code, index - 2))
    )


class _FileScanner:
    """One `scan_file` pass: the delimiter stack, item-start state and collected records."""

    def __init__(self, code: Sequence[Token], base_mod: Sequence[str], test_support: bool) -> None:
        self.code = code
        self.n = len(code)
        self.base_tuple = tuple(base_mod)
        self.test_support = test_support
        self.inline_mods: List[InlineMod] = []
        self.file_mods: List[FileMod] = []
        self.use_stmts: List[UseStmt] = []
        self.inline_paths: List[InlinePath] = []
        self.item_defs: Set[str] = set()
        self.inherent_impls: List[InherentImpl] = []
        self.test_only_code_indices: Set[int] = set()
        self.stack: List[_Frame] = []
        self.paren_depth = 0
        self.bracket_depth = 0
        self.at_item_start = True
        self.pending_test_cfg = False

    def current_mod_path(self) -> Tuple[str, ...]:
        return self.stack[-1].mod_path if self.stack else self.base_tuple

    def current_test_only(self) -> bool:
        return (bool(self.stack) and self.stack[-1].is_test_only) or self.pending_test_cfg

    def at_module_scope(self) -> bool:
        return all(frame.is_mod for frame in self.stack)

    def _end_item(self) -> None:
        self.pending_test_cfg = False
        self.at_item_start = True

    def run(self) -> None:
        index = 0
        while index < self.n:
            index = self._step(index)

    def _step(self, index: int) -> int:
        """Consume the construct starting at token `index` and return the next index."""
        code = self.code
        tok = code[index]
        if self.current_test_only():
            self.test_only_code_indices.add(index)
        flat = self.paren_depth == 0 and self.bracket_depth == 0

        # Inner attribute `#![...]` (does not attach to the following item)
        if (
            flat
            and _is_punct(code, index, "#")
            and _is_punct(code, index + 1, "!")
            and _is_punct(code, index + 2, "[")
        ):
            return _find_matching_delim(code, index + 2, "[", "]") + 1

        if flat and self.at_item_start:
            # Outer attributes `#[...]` at item/statement start
            if _is_punct(code, index, "#") and _is_punct(code, index + 1, "["):
                attrs, next_i = _parse_outer_attrs(code, index)
                if has_test_cfg(attrs, self.test_support):
                    self.pending_test_cfg = True
                return next_i
            next_i = self._scan_item_start(index)
            if next_i is not None:
                return next_i

        if tok.kind == "PUNCT":
            self._track_punct(index)
            return index + 1

        next_i = self._scan_inline_path(index)
        if next_i is not None:
            self.at_item_start = False
            return next_i

        # Also catch `unsafe fn`, `async fn`, `const fn`, `extern "C" fn` top-level defs
        self._record_item_def(index, allow_macro_rules=False)
        self.at_item_start = False
        return index + 1

    def _scan_item_start(self, index: int) -> Optional[int]:
        """Handle `[vis] use`, `[vis] mod`, item defs and inherent impls at item start."""
        code = self.code
        vis, after_vis = parse_visibility(code, index)
        if after_vis >= self.n or code[after_vis].kind != "IDENT":
            return None
        kw = code[after_vis].text
        self._record_item_def(after_vis, allow_macro_rules=True)
        if kw == "use":
            return self._scan_use(index, vis, after_vis)
        if kw == "mod":
            next_i = self._scan_mod(vis, after_vis)
            if next_i is not None:
                return next_i
        if vis is None and self.at_module_scope():
            self._scan_impl(after_vis)
        return None

    def _record_item_def(self, kw_idx: int, allow_macro_rules: bool) -> None:
        """Record the top-level item named after the keyword at `kw_idx` (for facade resolution)."""
        if self.stack or self.current_test_only():
            return
        code = self.code
        kw = code[kw_idx]
        if kw.kind != "IDENT":
            return
        if kw.text in ITEM_DEF_KEYWORDS:
            name_idx = kw_idx + 1
        elif allow_macro_rules and kw.text == "macro_rules" and _is_punct(code, kw_idx + 1, "!"):
            name_idx = kw_idx + 2
        else:
            return
        if name_idx < self.n and code[name_idx].kind in ("IDENT", "RAW_IDENT"):
            self.item_defs.add(canonical_ident(code[name_idx].text))

    def _scan_use(self, index: int, vis: Optional[str], after_vis: int) -> Optional[int]:
        """Record `[vis] use <tree>;` starting at `index`; None when it has no closing `;`."""
        code = self.code
        tree_start = after_vis + 1
        probe = tree_start
        use_brace = 0
        while probe < self.n:
            token = code[probe]
            if token.kind == "PUNCT":
                if token.text == "{":
                    use_brace += 1
                elif token.text == "}":
                    use_brace = max(0, use_brace - 1)
                elif token.text == ";" and use_brace == 0:
                    break
            probe += 1
        if probe >= self.n:
            return None
        tree_toks = code[tree_start:probe]
        self.use_stmts.append(
            UseStmt(
                mod_path=self.current_mod_path(),
                is_test_only=self.current_test_only(),
                brace_depth=len(self.stack),
                vis=vis,
                line=code[after_vis].line,
                start_char=code[index].start,
                end_char=code[probe].end,
                tree_toks=tree_toks,
                paths=tuple(flatten_use_tokens(tree_toks, keep_self=False)),
                paths_keep_self=tuple(flatten_use_tokens(tree_toks, keep_self=True)),
            )
        )
        self._end_item()
        return probe + 1

    def _scan_mod(self, vis: Optional[str], after_vis: int) -> Optional[int]:
        """Record `mod <name>;` or open `mod <name> {`.

        None when `mod` is not followed by either.
        """
        code = self.code
        if not (
            after_vis + 2 < self.n
            and code[after_vis + 1].kind in ("IDENT", "RAW_IDENT")
            and code[after_vis + 2].kind == "PUNCT"
            and code[after_vis + 2].text in ("{", ";")
        ):
            return None
        name_tok = code[after_vis + 1]
        mod_name = canonical_ident(name_tok.text)
        delim = code[after_vis + 2]
        mod_test_only = self.current_test_only()
        parent_path = self.current_mod_path()
        if delim.text == ";":
            if self.at_module_scope():
                self.file_mods.append(
                    FileMod(
                        name=mod_name,
                        path=parent_path + (mod_name,),
                        is_test_only=mod_test_only,
                        brace_depth=len(self.stack),
                        vis=vis,
                        line=name_tok.line,
                    )
                )
        else:
            # Inline module `mod <name> {`
            is_mod_unit = self.at_module_scope()
            self.stack.append(
                _Frame(
                    is_mod=is_mod_unit,
                    mod_path=parent_path + (mod_name,) if is_mod_unit else parent_path,
                    is_test_only=mod_test_only,
                    mod_name=mod_name if is_mod_unit else None,
                    start_char=delim.start,
                    body_tok_start=after_vis + 3,
                    vis=vis,
                    line=name_tok.line,
                )
            )
        self._end_item()
        return after_vis + 3

    def _scan_impl(self, kw_idx: int) -> None:
        """Record an inherent `impl` or `unsafe impl` whose keyword starts at `kw_idx`."""
        code = self.code
        impl_idx: Optional[int] = None
        if code[kw_idx].text == "impl":
            impl_idx = kw_idx
        elif (
            code[kw_idx].text == "unsafe"
            and kw_idx + 1 < self.n
            and code[kw_idx + 1].kind == "IDENT"
            and code[kw_idx + 1].text == "impl"
        ):
            impl_idx = kw_idx + 1
        if impl_idx is None:
            return
        imp = _scan_inherent_impl(
            code,
            impl_idx,
            self.current_mod_path(),
            self.current_test_only(),
            self.test_support,
        )
        if imp is not None:
            self.inherent_impls.append(imp)

    def _track_punct(self, index: int) -> None:
        """Track parens/brackets/braces and statement boundaries at punctuation `index`."""
        tok = self.code[index]
        if tok.text == "(":
            self.paren_depth += 1
            self.at_item_start = False
        elif tok.text == ")":
            self.paren_depth = max(0, self.paren_depth - 1)
            self.at_item_start = False
        elif tok.text == "[":
            self.bracket_depth += 1
            self.at_item_start = False
        elif tok.text == "]":
            self.bracket_depth = max(0, self.bracket_depth - 1)
            self.at_item_start = False
        elif tok.text == "{":
            self.stack.append(
                _Frame(
                    is_mod=False,
                    mod_path=self.current_mod_path(),
                    is_test_only=self.current_test_only(),
                    mod_name=None,
                    start_char=tok.start,
                    body_tok_start=index + 1,
                    vis=None,
                    line=tok.line,
                )
            )
            self._end_item()
        elif tok.text == "}":
            if self.stack:
                frame = self.stack.pop()
                if frame.is_mod and frame.mod_name is not None:
                    self.inline_mods.append(
                        InlineMod(
                            name=frame.mod_name,
                            path=frame.mod_path,
                            is_test_only=frame.is_test_only,
                            start_char=frame.start_char,
                            end_char=tok.start,
                            body_tok_start=frame.body_tok_start,
                            body_tok_end=index,
                            vis=frame.vis,
                            line=frame.line,
                        )
                    )
            self.pending_test_cfg = False
            self.at_item_start = self.paren_depth == 0 and self.bracket_depth == 0
        elif tok.text == ";" and self.paren_depth == 0 and self.bracket_depth == 0:
            self._end_item()
        else:
            self.at_item_start = False

    def _scan_inline_path(self, index: int) -> Optional[int]:
        """Record a `crate::`/`super::`/`self::` path outside `use` at `index`.

        Return the index after it.
        """
        code = self.code
        tok = code[index]
        # `$super::...` and `$self::...` name metavariables, so only `$crate` can root a path.
        if not (
            tok.kind == "IDENT"
            and tok.text in ("crate", "super", "self")
            and (tok.text == "crate" or not _is_metavar(code, index))
            and index + 2 < self.n
            and _is_punct(code, index + 1, "::")
            and code[index + 2].kind in ("IDENT", "RAW_IDENT")
        ) or _continues_path(code, index):
            return None
        segs: List[str] = [tok.text]
        probe = index + 1
        while (
            probe + 1 < self.n
            and _is_punct(code, probe, "::")
            and code[probe + 1].kind in ("IDENT", "RAW_IDENT")
        ):
            segs.append(canonical_ident(code[probe + 1].text))
            probe += 2
        self.inline_paths.append(
            InlinePath(
                mod_path=self.current_mod_path(),
                is_test_only=self.current_test_only(),
                segments=tuple(segs),
                line=tok.line,
                start_char=tok.start,
                end_char=code[probe - 1].end,
            )
        )
        return probe


def scan_file(
    src: str,
    base_mod: Sequence[str] = (),
    test_support: bool = True,
) -> ScannedFile:
    """Parse modules, `use` statements, inline paths, and item defs in one pass."""
    tokens = tuple(tokenize(src))
    code = tuple(token for token in tokens if token.kind not in ("WS", "COMMENT"))
    scanner = _FileScanner(code, base_mod, test_support)
    scanner.run()
    return ScannedFile(
        tokens=tokens,
        code=code,
        inline_mods=tuple(scanner.inline_mods),
        file_mods=tuple(scanner.file_mods),
        use_stmts=tuple(scanner.use_stmts),
        inline_paths=tuple(scanner.inline_paths),
        item_defs=frozenset(scanner.item_defs),
        inherent_impls=tuple(scanner.inherent_impls),
        test_only_code_indices=frozenset(scanner.test_only_code_indices),
    )
