#!/usr/bin/env python3
"""Unit tests for scripts/source_style.py and scripts/check-source-style.sh."""

import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
WRAPPER_PATH = SCRIPTS_DIR / "check-source-style.sh"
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
    """Regression and table-driven tests for STD-12 R22 impl_member_order."""

    def test_receiverless_with_constructor_rank_orb_32387(self):
        cases = (
            (
                "public with_ returning Self",
                "pub fn with_dir_prefix(prefix: &str) -> Self { Self }",
                ((1, 0, False), "constructor"),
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
                "with_ taking self by value",
                "pub fn with_limit(self, limit: usize) -> Self { self }",
                ((2, 0, False), "with_ method"),
            ),
            (
                "with_ taking &self",
                "pub fn with_ref(&self) -> &Self { self }",
                ((2, 0, False), "with_ method"),
            ),
            (
                "with_ taking explicit self: &Self",
                "pub fn with_explicit(self: &Self) -> Self { Record }",
                ((2, 0, False), "with_ method"),
            ),
        )
        for label, member, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(first_member_order(member), expected)

    def test_receiverless_with_constructor_layout_orb_32387(self):
        accepted = (
            "struct Record;\n\n"
            "impl Record {\n"
            "    pub fn new() -> Self { Self }\n\n"
            "    pub fn with_dir_prefix(prefix: &str) -> Self { Self }\n\n"
            "    pub fn helper() -> usize { 0 }\n"
            "}\n"
        )
        self.assertEqual(list(style.check_layout(accepted)), [])

        rejected = (
            "struct Record;\n\n"
            "impl Record {\n"
            "    pub fn helper() -> usize { 0 }\n\n"
            "    pub fn with_dir_prefix(prefix: &str) -> Self { Self }\n"
            "}\n"
        )
        findings = list(style.check_layout(rejected))
        self.assertEqual(len(findings), 1, findings)
        self.assertIn("R22", findings[0][1])
        self.assertIn("constructor follows associated function", findings[0][1])

    def test_explicit_mut_ref_lifetime_receiver_rank_orb_32388(self):
        cases = (
            (
                "explicit self: &'a mut Self",
                "pub fn push<'a>(self: &'a mut Self) {}",
                ((4, 0, False), "&mut self method"),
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
                "explicit self: &Self",
                "pub fn read(self: &Self) {}",
                ((3, 0, False), "&self method"),
            ),
            (
                "explicit self: Box<Self>",
                "pub fn close(self: Box<Self>) {}",
                ((5, 0, False), "self method"),
            ),
            (
                "shorthand &'a mut self",
                "pub fn edit<'a>(&'a mut self) {}",
                ((4, 0, False), "&mut self method"),
            ),
            (
                "shorthand &'a self",
                "pub fn view<'a>(&'a self) {}",
                ((3, 0, False), "&self method"),
            ),
            (
                "mut self by value",
                "pub fn finish(mut self) {}",
                ((5, 0, False), "self method"),
            ),
        )
        for label, member, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(first_member_order(member), expected)

    def test_explicit_mut_ref_lifetime_receiver_layout_orb_32388(self):
        accepted = (
            "struct Record;\n\n"
            "impl Record {\n"
            "    pub fn view(&self) {}\n\n"
            "    pub fn edit(&mut self) {}\n\n"
            "    pub fn push<'a>(self: &'a mut Self) {}\n\n"
            "    pub fn into_inner(self) {}\n"
            "}\n"
        )
        self.assertEqual(list(style.check_layout(accepted)), [])

        rejected_before_ref = (
            "struct Record;\n\n"
            "impl Record {\n"
            "    pub fn push<'a>(self: &'a mut Self) {}\n\n"
            "    pub fn view(&self) {}\n"
            "}\n"
        )
        findings = list(style.check_layout(rejected_before_ref))
        self.assertEqual(len(findings), 1, findings)
        self.assertIn("&self method follows &mut self method", findings[0][1])

        rejected_after_val = (
            "struct Record;\n\n"
            "impl Record {\n"
            "    pub fn into_inner(self) {}\n\n"
            "    pub fn push<'a>(self: &'a mut Self) {}\n"
            "}\n"
        )
        findings = list(style.check_layout(rejected_after_val))
        self.assertEqual(len(findings), 1, findings)
        self.assertIn("&mut self method follows self method", findings[0][1])

    def test_consts_types_and_macro_members(self):
        cases = (
            (
                "pub const",
                "pub const LIMIT: usize = 1;",
                ((0, 0, False), "associated const or type"),
            ),
            (
                "private const",
                "const LIMIT: usize = 1;",
                ((0, 0, True), "associated const or type"),
            ),
            ("type", "pub type Item = u8;", ((0, 0, False), "associated const or type")),
            ("macro invocation", "accessors! {}", None),
        )
        for label, member, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(first_member_order(member), expected)


class MaxWidthAndLineSplittingTests(unittest.TestCase):
    """Regression and table-driven tests for STD-12 R13 width checks."""

    def test_max_width_relative_root_orb_32475(self):
        cases = (
            ("custom max_width", 'edition = "2024"\nmax_width = 60\n', 60),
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
                    previous_cwd = Path.cwd()
                    os.chdir(tmp)
                    try:
                        self.assertEqual(style.max_width("fixture"), expected)
                    finally:
                        os.chdir(previous_cwd)

    def test_wrapper_relative_root_uses_rustfmt_max_width_orb_32475(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "rel-root"
            source_file = root / "crates" / "example" / "src" / "lib.rs"
            source_file.parent.mkdir(parents=True)
            (root / "rustfmt.toml").write_text(
                'edition = "2024"\nmax_width = 60\n', encoding="utf-8"
            )

            exact = f'fn ok() {{ let _ = "{"x" * 37}"; }}\n'
            self.assertEqual(len(exact.rstrip("\n")), 60)
            source_file.write_text(exact, encoding="utf-8")
            accepted = subprocess.run(
                [str(WRAPPER_PATH), "rel-root"],
                cwd=tmp,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(accepted.returncode, 0, accepted.stderr)
            self.assertIn("source-style: ok", accepted.stdout)

            too_wide = f'fn bad() {{ let _ = "{"x" * 37}"; }}\n'
            self.assertEqual(len(too_wide.rstrip("\n")), 61)
            source_file.write_text(too_wide, encoding="utf-8")
            rejected = subprocess.run(
                [str(WRAPPER_PATH), "rel-root"],
                cwd=tmp,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(rejected.returncode, 1, rejected.stderr)
            self.assertIn("STD-12 R13 limits a line to 60 characters, found 61", rejected.stderr)

    def test_unicode_line_separators_ignored_orb_32476(self):
        cases = (
            ("line separator U+2028", "\u2028"),
            ("paragraph separator U+2029", "\u2029"),
            ("next line U+0085", "\u0085"),
            ("vertical tab U+000B", "\u000b"),
            ("form feed U+000C", "\u000c"),
        )
        for label, separator in cases:
            with self.subTest(label=label):
                # Accepted: short line containing a Unicode separator stays within limit.
                short_source = f"// {'a' * 20}{separator}{'b' * 20}\nfn clean() {{}}\n"
                self.assertEqual(
                    list(style.check_width(short_source, style.tokenize(short_source), 100)),
                    [],
                )

                # Rejected: each side is under 100 chars, total line is 120 chars on line 1,
                # and the later wide token stays on physical LF line 3 (not shifted to line 4).
                wide_comment = f"// {'x' * 58}{separator}{'x' * 58}"
                wide_code = f'fn wide() {{ let _ = "{"x" * 76}"; }}'
                source = f"{wide_comment}\n\n{wide_code}\n\nfn following() {{}}\n"
                findings = list(style.check_width(source, style.tokenize(source), 100))
                self.assertEqual(
                    [line for line, _msg in findings],
                    [1, 3],
                    findings,
                )
                self.assertIn("found 120", findings[0][1])
                self.assertIn("found 101", findings[1][1])

    def test_width_exemptions_and_rejections(self):
        cases = (
            ("exact 100", f'fn exact() {{ let _ = "{"x" * 74}"; }}\n', []),
            ("101 chars", f'fn wide() {{ let _ = "{"x" * 76}"; }}\n', [1]),
            ("single string literal", f'const TEXT: &str =\n    "{"x" * 120}";\n', []),
            ("single url comment", f'/// https://example.com/{"x" * 120}\nfn doc() {{}}\n', []),
            ("ref link url comment", f'// [docs]: https://example.com/{"x" * 120}\n', []),
            ("prose before url", f'// see https://example.com/{"x" * 120}\n', [1]),
            ("bound string literal", f'fn bound() {{\n    let text = "{"x" * 120}";\n}}\n', [2]),
        )
        for label, source, expected_lines in cases:
            with self.subTest(label=label):
                findings = list(style.check_width(source, style.tokenize(source), 100))
                self.assertEqual([line for line, _msg in findings], expected_lines, findings)


class LayoutRulesTests(unittest.TestCase):
    """Compact table-driven tests for R12, R16, R19, R21, and R27 helpers."""

    def test_check_layout_rules(self):
        cases = (
            (
                "clean layout",
                "mod child;\n\nuse std::fmt;\n\nuse crate::Thing;\n\nstruct Foo;\n\nimpl Foo {}\n",
                [],
            ),
            (
                "R12 missing blank between items",
                "fn first() {}\nfn second() {}\n",
                ["R12"],
            ),
            (
                "R12 blank inside mod run",
                "pub mod profile;\n\nmod when;\n",
                ["R12"],
            ),
            (
                "R12 cfg(test) mod after blank",
                "mod profile;\n\n#[cfg(test)]\nmod tests;\n",
                [],
            ),
            (
                "R16 multi-module use group",
                "use crate::{alpha::One, beta::Two};\n",
                ["R16"],
            ),
            (
                "R16 single-module use group",
                "use crate::alpha::{One, Two};\n",
                [],
            ),
            (
                "R19 rustfmt skip with comment",
                "// alignment: table\n#[rustfmt::skip]\nfn table() {}\n",
                [],
            ),
            (
                "R19 rustfmt skip without comment",
                "#[rustfmt::skip]\nfn table() {}\n",
                ["R19"],
            ),
            (
                "R21 impl separated from type",
                "struct Foo;\n\nstruct Bar;\n\nimpl Foo {}\n",
                ["R21"],
            ),
            (
                "R21 braced const generic impl adjacent",
                "trait Trait<const N: usize> {}\n\nstruct Foo;\n\n"
                "impl Trait<{ 1 + 1 }> for Foo {}\n",
                [],
            ),
            (
                "R27 internal before external use",
                "use crate::Item;\n\nuse std::fmt;\n",
                ["R27"],
            ),
        )
        for label, source, expected_rules in cases:
            with self.subTest(label=label):
                findings = list(style.check_layout(source))
                if not expected_rules:
                    self.assertEqual(findings, [])
                else:
                    for rule in expected_rules:
                        self.assertTrue(
                            any(rule in message for _line, message in findings),
                            findings,
                        )

    def test_matching_delimiters_errors(self):
        with self.assertRaisesRegex(ValueError, "unmatched delimiter"):
            layout_tokens("fn bad() { ) }")
        with self.assertRaisesRegex(ValueError, "unclosed delimiter"):
            layout_tokens("fn bad() {")


if __name__ == "__main__":
    unittest.main()
