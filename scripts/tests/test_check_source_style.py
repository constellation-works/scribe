#!/usr/bin/env python3
"""Unit-only tests for scripts/source_style.py parser and ranking edge cases.

Boundary behavior for scripts/check-source-style.sh (including ORB-32387,
ORB-32388, ORB-32475, ORB-32476, and R12/R13/R16/R19/R21/R22/R27 rules) is
covered once through the shell wrapper in scripts/tests/check-gate.sh.
Each table retained here guards a distinct pure-logic invariant admitted under
STD-04 R23 that scripts/tests/check-gate.sh does not exercise.
"""

import importlib.util
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
MODULE_PATH = SCRIPTS_DIR / "source_style.py"


def load_source_style():
    """Load scripts/source_style.py directly so python3 -I finds it."""
    spec = importlib.util.spec_from_file_location("source_style", MODULE_PATH)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


style = load_source_style()


def layout_tokens(source):
    """Return the filtered layout tokens and matching delimiter map for `source`."""
    lexed = style.tokenize(source)
    tokens = [
        token
        for token in lexed
        if token.kind != "WS" and (token.kind != "COMMENT" or style.doc_kind(token))
    ]
    return tokens, style.matching_delimiters(tokens)


def first_member_order(member_source, owner="Record"):
    """Rank a single inherent impl member snippet with impl_member_order."""
    source = f"struct {owner};\n\nimpl {owner} {{\n    {member_source}\n}}\n"
    tokens, matching = layout_tokens(source)
    items = list(style.module_items(tokens, matching, 0, len(tokens)))
    impl_item = items[-1]
    body = style.impl_body(tokens, matching, impl_item.head + 1, impl_item.end)
    members = list(style.module_items(tokens, matching, body + 1, matching[body]))
    if len(members) != 1:
        raise AssertionError(f"expected one member, got {len(members)} for {member_source!r}")
    result = style.impl_member_order(tokens, matching, members[0], owner)
    if result is None:
        return None
    rank, label_index = result
    return rank, style.R22_LABELS[label_index]


class ImplMemberOrderTests(unittest.TestCase):
    """Unit-only rank table for impl_member_order signature variants."""

    def test_impl_member_order_boundary_uncovered_variants(self):
        """Distinct invariant: impl_member_order visibility and receiver/return sub-ranks.

        STD-04 R23 admission: combinatorial pure-logic table covering signature
        combinations absent from scripts/tests/check-gate.sh (visible non-fn
        const/type items, with_* returning owner name / private Self / non-owner
        / explicit self: &Self, private and anonymous-lifetime explicit
        &mut Self, explicit &'a Self, and shorthand &'a mut self).
        """
        cases = (
            (
                "pub const",
                "pub const LIMIT: usize = 1;",
                ((0, 0, False), "associated const or type"),
            ),
            (
                "pub type",
                "pub type Item = u8;",
                ((0, 0, False), "associated const or type"),
            ),
            (
                "public with_ returning owner type",
                "pub fn with_dir_prefix(prefix: &str) -> Record { Record }",
                ((1, 0, False), "constructor"),
            ),
            (
                "private with_ returning Self",
                "fn with_private() -> Self { Self }",
                ((1, 0, True), "constructor"),
            ),
            (
                "receiverless with_ not returning owner",
                "pub fn with_count() -> usize { 0 }",
                ((1, 1, False), "associated function"),
            ),
            (
                "with_ taking explicit self: &Self",
                "pub fn with_explicit(self: &Self) -> Self { Record }",
                ((2, 0, False), "with_ method"),
            ),
            (
                "private explicit self: &'a mut Self",
                "fn push_priv<'a>(self: &'a mut Self) {}",
                ((4, 0, True), "&mut self method"),
            ),
            (
                "explicit self: &mut Self",
                "pub fn push_anon(self: &mut Self) {}",
                ((4, 0, False), "&mut self method"),
            ),
            (
                "explicit self: &'a Self",
                "pub fn peek<'a>(self: &'a Self) {}",
                ((3, 0, False), "&self method"),
            ),
            (
                "shorthand &'a mut self",
                "pub fn edit<'a>(&'a mut self) {}",
                ((4, 0, False), "&mut self method"),
            ),
        )
        for label, member, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(first_member_order(member), expected)


class MaxWidthConfigParsingTests(unittest.TestCase):
    """Unit-only parser table for rustfmt.toml max_width handling."""

    def test_max_width_comment_and_fallback_variants(self):
        """Distinct invariant: max_width strips inline comments and falls back when absent.

        STD-04 R23 admission: pure config-parser edge-case table; check-gate.sh
        only writes bare `max_width = 100` and `max_width = 60` without inline
        comments, missing keys, or missing rustfmt.toml. Passes the path
        directly instead of mutating cwd (STD-04 R6).
        """
        cases = (
            ("commented max_width", "max_width = 72 # narrower\n", 72),
            ("missing max_width key", 'edition = "2024"\n', style.DEFAULT_MAX_WIDTH),
            ("missing rustfmt.toml", None, style.DEFAULT_MAX_WIDTH),
        )
        for label, config, expected in cases:
            with self.subTest(label=label):
                with tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp) / "fixture"
                    root.mkdir()
                    if config is not None:
                        (root / "rustfmt.toml").write_text(config, encoding="utf-8")
                    self.assertEqual(style.max_width(root), expected)


class DelimiterErrorTests(unittest.TestCase):
    """Unit-only parser table for matching_delimiters error paths."""

    def test_matching_delimiters_error_variants(self):
        """Distinct invariant: matching_delimiters rejects unmatched and unclosed delimiters.

        STD-04 R23 admission: pure parser error edge-case table; check-gate.sh
        exercises empty/unreadable cannot-scan failures, not unbalanced Rust
        delimiters.
        """
        cases = (
            ("unmatched closing delimiter", "fn bad() { ) }", "unmatched delimiter"),
            ("unclosed opening delimiter", "fn bad() {", "unclosed delimiter"),
        )
        for label, source, expected_message in cases:
            with self.subTest(label=label):
                with self.assertRaisesRegex(ValueError, expected_message):
                    layout_tokens(source)


if __name__ == "__main__":
    unittest.main()
