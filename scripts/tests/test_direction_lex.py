#!/usr/bin/env python3
"""Unit tests for scripts/direction_lex.py (Rust lexer, use flattener, and scanner)."""

from pathlib import Path
import sys
import unittest

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import direction_lex as lex


def code_tokens(src):
    """Return non-trivia tokens for Rust snippet `src`."""
    return tuple(tok for tok in lex.tokenize(src) if tok.kind not in ("WS", "COMMENT"))


def token_index(tokens, predicate):
    """Return the index of the single token matching `predicate`."""
    matches = [idx for idx, tok in enumerate(tokens) if predicate(tok)]
    if len(matches) != 1:
        raise AssertionError(f"expected one matching token, found {matches} in {tokens!r}")
    return matches[0]


class TokenizeTests(unittest.TestCase):
    """Table-driven tests for tokenize, stripping, unquoting, and path helpers."""

    def test_tokenize_kinds_lines_and_offsets(self):
        cases = (
            (
                "idents and raw idents",
                "foo r#store r#match",
                [("IDENT", "foo", 1), ("RAW_IDENT", "r#store", 1), ("RAW_IDENT", "r#match", 1)],
            ),
            (
                "line and nested block comments",
                "a // skip\n/* outer /* inner\n*/ still */ b",
                [("IDENT", "a", 1), ("IDENT", "b", 3)],
            ),
            (
                "normal byte and c strings",
                '"a\\"b\nc" b"xy" c"z"',
                [("STRING", '"a\\"b\nc"', 1), ("STRING", 'b"xy"', 2), ("STRING", 'c"z"', 2)],
            ),
            (
                "raw strings with hashes",
                'r#"a"b\nc"# br##"x"#y"## cr#"z"#',
                [
                    ("STRING", 'r#"a"b\nc"#', 1),
                    ("STRING", 'br##"x"#y"##', 2),
                    ("STRING", 'cr#"z"#', 2),
                ],
            ),
            (
                "chars byte chars lifetimes and lone quote",
                "'a' '\\n' '\\x41' '\\u{1F600}' b'x' 'life '_ 'r#static '",
                [
                    ("CHAR", "'a'", 1),
                    ("CHAR", "'\\n'", 1),
                    ("CHAR", "'\\x41'", 1),
                    ("CHAR", "'\\u{1F600}'", 1),
                    ("CHAR", "b'x'", 1),
                    ("LIFETIME", "'life", 1),
                    ("LIFETIME", "'_", 1),
                    ("LIFETIME", "'r#static", 1),
                    ("PUNCT", "'", 1),
                ],
            ),
            (
                "numbers and dots",
                "42 1_000u64 3.14f64 1e-5 1..2 1.foo",
                [
                    ("NUMBER", "42", 1),
                    ("NUMBER", "1_000u64", 1),
                    ("NUMBER", "3.14f64", 1),
                    # Current NUMBER_RE consumes `e` via [0-9A-Za-z_] before [eE][+-].
                    ("NUMBER", "1e", 1),
                    ("PUNCT", "-", 1),
                    ("NUMBER", "5", 1),
                    ("NUMBER", "1", 1),
                    ("PUNCT", ".", 1),
                    ("PUNCT", ".", 1),
                    ("NUMBER", "2", 1),
                    ("NUMBER", "1", 1),
                    ("PUNCT", ".", 1),
                    ("IDENT", "foo", 1),
                ],
            ),
            (
                "path separator vs single colon",
                "a::b: c",
                [
                    ("IDENT", "a", 1),
                    ("PUNCT", "::", 1),
                    ("IDENT", "b", 1),
                    ("PUNCT", ":", 1),
                    ("IDENT", "c", 1),
                ],
            ),
        )
        for label, src, expected in cases:
            with self.subTest(label=label):
                tokens = lex.tokenize(src)
                self.assertEqual("".join(tok.text for tok in tokens), src)
                for tok in tokens:
                    self.assertEqual(src[tok.start : tok.end], tok.text)
                actual = [
                    (tok.kind, tok.text, tok.line)
                    for tok in tokens
                    if tok.kind not in ("WS", "COMMENT")
                ]
                self.assertEqual(actual, expected)

    def test_canonical_ident(self):
        cases = (
            ("plain", "store", "store"),
            ("raw", "r#store", "store"),
            ("underscore", "_", "_"),
        )
        for label, name, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(lex.canonical_ident(name), expected)

    def test_strip_helpers_preserve_newlines(self):
        src = 'let text = "a\nb"; // note\n/* c1\nc2 */ let ch = \'x\';\n'
        stripped_all = lex.strip_comments_and_strings(src)
        stripped_comments = lex.strip_comments(src)
        self.assertEqual(stripped_all.count("\n"), src.count("\n"))
        self.assertEqual(stripped_comments.count("\n"), src.count("\n"))
        self.assertNotIn("note", stripped_all)
        self.assertNotIn("c1", stripped_all)
        self.assertNotIn('"a', stripped_all)
        self.assertNotIn("'x'", stripped_all)
        self.assertNotIn("note", stripped_comments)
        self.assertNotIn("c1", stripped_comments)
        self.assertIn('"a\nb"', stripped_comments)
        self.assertIn("'x'", stripped_comments)

    def test_unquote_rust_string(self):
        cases = (
            ("plain", '"hello"', "hello"),
            ("simple escapes", r'"\n\r\t\\\"\' \0"', "\n\r\t\\\"' \0"),
            ("line continuation", '"foo\\\n   bar"', "foobar"),
            ("hex and unicode", r'"\x41 \u{0042} \u{1F_600}"', "A B \U0001f600"),
            ("raw string", 'r#"a"b\\nc"#', 'a"b\\nc'),
            ("byte string", 'b"abc"', "abc"),
            ("c string", 'c"abc"', "abc"),
            ("non string token", "ident", None),
        )
        for label, src, expected in cases:
            with self.subTest(label=label):
                tok = code_tokens(src)[0]
                self.assertEqual(lex.unquote_rust_string(tok), expected)

    def test_resolve_path_and_super_text(self):
        path_cases = (
            ("crate", ("crate", "a", "b"), ("m",), ["a", "b"]),
            ("super one", ("super", "x"), ("m", "n"), ["m", "x"]),
            ("super root", ("super", "x"), ("m",), ["x"]),
            ("super past root", ("super", "super", "x"), ("m",), None),
            ("self", ("self", "y"), ("m", "n"), ["m", "n", "y"]),
            ("external", ("std", "io"), ("m",), None),
            ("empty", (), ("m",), None),
        )
        for label, segs, mod_parts, expected in path_cases:
            with self.subTest(label=label):
                self.assertEqual(lex.resolve_path(segs, mod_parts), expected)

        src = (
            "use super::a;\n"
            "use super /* c\n */ ::super::b;\n"
            "let text = \"super::ignored\";\n"
            "foo::super::kept;\n"
            "item.super::kept;\n"
        )
        rewritten = lex.resolve_super_text(src, ("one", "two"))
        self.assertEqual(rewritten.count("\n"), src.count("\n"))
        self.assertIn("use crate::one::a;", rewritten)
        self.assertIn("use \ncrate::b;", rewritten)
        self.assertNotIn("ignored", rewritten)
        self.assertIn("foo::super::kept;", rewritten)
        self.assertIn("item.super::kept;", rewritten)


class GenericAndFieldColonTests(unittest.TestCase):
    """Table-driven tests for generic angle-bracket disambiguation and field colons."""

    def test_is_generic_close_and_turbofish(self):
        cases = (
            ("simple generic", "Vec<T>", 0, True, False),
            ("nested generic", "Result<Vec<u8>, Error>", -1, True, False),
            ("turbofish", "foo::<Bar>", -1, True, True),
            ("nested turbofish", "foo::<Vec<u8>>", -1, True, True),
            ("multi arg turbofish", "foo::<i32, i64>", -1, True, True),
            ("const generic block", "S<{ 1 }>", -1, True, False),
            ("const generic block with comma", "S<{ 1 }, u8>", -1, True, False),
            ("qualified path", "<T as Trait>::Item", 0, True, False),
            ("raw ident generic", "r#type<u8>", -1, True, False),
            ("type param list", "fn demo(arg: outer::Vec<A, B>)", 0, True, False),
            ("return arrow", "fn demo() -> u8", 0, False, False),
            ("match arm", "match val { pat => 1 }", 0, False, False),
            ("comparison", "lhs < rhs && left > right", 0, False, False),
            ("shift right", "val << 1 >> 2", -1, False, False),
            ("semicolon inside", "first < second; third > fourth", 0, False, False),
            ("equality inside", "first < second == third > fourth", 0, False, False),
            ("non generic keyword inside", "first < let second > third", 0, False, False),
            ("expr delim comma", "call(first < second, third > fourth)", 0, False, False),
            ("dot inside", "first < second.field > third", 0, False, False),
            ("operand before qualified", "1 <T as Trait>", 0, False, False),
            ("brace not const generic", "if cond < limit { body } last > 0", 0, False, False),
        )
        for label, src, gt_selector, expected_generic, expected_turbofish in cases:
            with self.subTest(label=label):
                tokens = code_tokens(src)
                gt_indices = [
                    idx for idx, tok in enumerate(tokens) if tok.kind == "PUNCT" and tok.text == ">"
                ]
                gt_idx = gt_indices[gt_selector]
                self.assertEqual(lex._is_generic_close(tokens, gt_idx), expected_generic)
                self.assertEqual(
                    lex._turbofish_open_idx(tokens, gt_idx) is not None,
                    expected_turbofish,
                )

    def test_field_value_colon(self):
        cases = (
            ("struct literal single", "fn f() { let val = S { field: 1 }; }", True),
            ("struct literal raw label", "fn f() { S { r#type: 1 }; }", True),
            ("struct literal tuple index", "fn f() { S { 0: 1 }; }", True),
            ("struct literal with attr", "fn f() { S { #[cfg(test)] field: 1 }; }", True),
            ("struct literal second field", "fn f() { S { first: 1, field: 2 }; }", True),
            ("struct decl", "struct S { field: u8 }", False),
            ("union decl", "union U { field: u8 }", False),
            ("enum struct variant", "enum E { V { field: u8 } }", False),
            ("enum variant after sibling", "enum E { A = 1, B { field: u8 } }", False),
            (
                "enum variant after turbofish",
                "enum E { A = f::<u8, u16>(), B { field: u8 } }",
                False,
            ),
            (
                "struct with const generic default",
                "struct S<const N: usize = { 1 }> { field: u8 }",
                False,
            ),
            ("enum discriminant struct literal", "enum E { A = S { field: 1 }.val }", True),
            ("literal after struct decl", "struct S { } fn f() { S { field: 1 }; }", True),
            ("non field colon", "let field: u8 = 1;", False),
        )
        for label, src, expected in cases:
            with self.subTest(label=label):
                tokens = code_tokens(src)
                colon_idx = token_index(
                    tokens,
                    lambda tok: (
                        tok.kind == "PUNCT"
                        and tok.text == ":"
                        and tokens[tokens.index(tok) - 1].text in ("field", "r#type", "0")
                    ),
                )
                self.assertEqual(lex._field_value_colon(tokens, colon_idx), expected)


class TestCfgPredicateTests(unittest.TestCase):
    """Table-driven tests for #[cfg(...)] test-only predicate helpers."""

    def test_is_test_only_cfg_pred(self):
        cases = (
            ("empty", "", True, False),
            ("plain test", "test", True, True),
            ("raw test", "r#test", True, True),
            ("non test ident", "unix", True, False),
            ("test support enabled", 'feature = "test-support"', True, True),
            ("test support disabled", 'feature = "test-support"', False, False),
            ("raw test support", 'feature = r#"test-support"#', True, True),
            ("other feature", 'feature = "other"', True, False),
            ("any all test", "any(test, r#test)", True, True),
            ("any with test support on", 'r#any(test, feature = "test-support")', True, True),
            ("any with test support off", 'r#any(test, feature = "test-support")', False, False),
            ("any mixed with unix", "any(test, unix)", True, False),
            ("empty any", "any()", True, False),
            ("all with test", "all(unix, r#test)", True, True),
            ("all with test support on", 'r#all(feature = "test-support", unix)', True, True),
            ("all with test support off", 'r#all(feature = "test-support", unix)', False, False),
            ("all without test", "all(unix, windows)", True, False),
            ("empty all", "all()", True, False),
            ("not test", "not(test)", True, False),
            ("raw not empty any", "r#not(r#any())", True, False),
            ("nested all any on", 'all(unix, any(test, feature = "test-support"))', True, True),
            ("nested all any off", 'all(unix, any(test, feature = "test-support"))', False, False),
            ("nested any all", "any(all(test, unix), r#all(r#test, windows))", True, True),
            ("trailing tokens", "test, unix", True, False),
        )
        for label, pred_src, test_support, expected in cases:
            with self.subTest(label=label, test_support=test_support):
                tokens = code_tokens(pred_src)
                self.assertEqual(lex.is_test_only_cfg_pred(tokens, test_support), expected)

    def test_is_test_cfg_attr_and_has_test_cfg(self):
        cases = (
            ("cfg test", "cfg(test)", True, True),
            ("raw cfg raw test", "r#cfg(r#test)", True, True),
            ("cfg feature on", 'cfg(feature = "test-support")', True, True),
            ("cfg feature off", 'cfg(feature = "test-support")', False, False),
            ("cfg combinator", "cfg(all(unix, r#test))", True, True),
            ("cfg_attr ignored", "cfg_attr(test, allow(dead_code))", True, False),
            ("allow ignored", "allow(dead_code)", True, False),
            ("trailing after cfg", "cfg(test), allow(dead_code)", True, False),
        )
        for label, body_src, test_support, expected in cases:
            with self.subTest(label=label, test_support=test_support):
                body = code_tokens(body_src)
                self.assertEqual(lex.is_test_cfg_attr(body, test_support), expected)
                self.assertEqual(
                    lex.has_test_cfg([code_tokens("allow(unused)"), body], test_support),
                    expected,
                )


class FlattenUseTokensTests(unittest.TestCase):
    """Table-driven tests for flatten_use_tokens and bound_use_name."""

    def test_flatten_use_tokens(self):
        cases = (
            (
                "simple path",
                "crate::foo::bar",
                False,
                False,
                [(("crate", "foo", "bar"), None)],
            ),
            (
                "absolute dropped",
                "::std::io::Write",
                False,
                False,
                [(("std", "io", "Write"), None)],
            ),
            (
                "absolute kept",
                "::std::io::Write",
                False,
                True,
                [(("::", "std", "io", "Write"), None)],
            ),
            (
                "absolute group kept",
                "::{elsewhere::item, other::*}",
                False,
                True,
                [(("::", "elsewhere", "item"), None), (("::", "other", "*"), None)],
            ),
            (
                "group self collapsed",
                "std::io::{self, Read}",
                False,
                False,
                [(("std", "io"), None), (("std", "io", "Read"), None)],
            ),
            (
                "group self kept",
                "std::io::{self, Read}",
                True,
                False,
                [(("std", "io", "self"), None), (("std", "io", "Read"), None)],
            ),
            (
                "nested self group",
                "crate::outer::{inner::{self, Leaf}, sibling}",
                False,
                False,
                [
                    (("crate", "outer", "inner"), None),
                    (("crate", "outer", "inner", "Leaf"), None),
                    (("crate", "outer", "sibling"), None),
                ],
            ),
            (
                "nested self kept",
                "crate::outer::{inner::{self as inner_mod, Leaf}, sibling}",
                True,
                False,
                [
                    (("crate", "outer", "inner", "self"), "inner_mod"),
                    (("crate", "outer", "inner", "Leaf"), None),
                    (("crate", "outer", "sibling"), None),
                ],
            ),
            (
                "aliases and anonymous",
                "crate::a::{Item as Renamed, Hidden as _, self as _}",
                False,
                False,
                [
                    (("crate", "a", "Item"), "Renamed"),
                    (("crate", "a", "Hidden"), lex.ANONYMOUS_ALIAS),
                    (("crate", "a"), lex.ANONYMOUS_ALIAS),
                ],
            ),
            (
                "raw identifiers",
                "crate::r#mod::r#type as r#alias",
                False,
                False,
                [(("crate", "mod", "type"), "alias")],
            ),
            (
                "leading self without prefix",
                "self::helper",
                False,
                False,
                [(("self", "helper"), None)],
            ),
            (
                "glob import",
                "crate::prelude::*",
                False,
                False,
                [(("crate", "prelude", "*"), None)],
            ),
        )
        for label, src, keep_self, keep_absolute, expected in cases:
            with self.subTest(label=label):
                tokens = code_tokens(src)
                actual = lex.flatten_use_tokens(
                    tokens, keep_self=keep_self, keep_absolute=keep_absolute
                )
                self.assertEqual(actual, expected)

    def test_bound_use_name(self):
        cases = (
            ("unaliased", ("crate", "a", "Item"), None, "Item"),
            ("aliased", ("crate", "a", "Item"), "Local", "Local"),
            ("anonymous", ("crate", "a", "Item"), lex.ANONYMOUS_ALIAS, None),
            ("glob", ("crate", "a", "*"), None, None),
            ("empty", (), None, None),
        )
        for label, segs, alias, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(lex.bound_use_name(segs, alias), expected)


class FileScannerTests(unittest.TestCase):
    """Table-driven tests for scan_file / _FileScanner scoping and item collection."""

    def test_mods_and_visibility(self):
        src = "mod plain;\npub mod r#store;\npub(crate) mod inner {\n    mod leaf;\n}\n"
        scanned = lex.scan_file(src, base_mod=("root",))
        self.assertEqual(
            [(item.name, item.path, item.vis, item.brace_depth) for item in scanned.file_mods],
            [
                ("plain", ("root", "plain"), None, 0),
                ("store", ("root", "store"), "pub", 0),
                ("leaf", ("root", "inner", "leaf"), None, 1),
            ],
        )
        self.assertEqual(
            [(item.name, item.path, item.vis) for item in scanned.inline_mods],
            [("inner", ("root", "inner"), "pub_restricted")],
        )

    def test_cfg_test_scoping_does_not_leak(self):
        src = (
            "#![cfg(test)]\n"
            "use crate::prod_after_inner_attr;\n"
            "#[cfg(test)]\n"
            "use crate::test_only;\n"
            "use crate::still_prod;\n"
            "#[r#cfg(r#test)]\n"
            "mod tests {\n"
            "    use crate::outer::{inner::{self}, child};\n"
            "    mod nested {\n"
            "        use crate::deep;\n"
            "        fn run() { crate::helper::call(); }\n"
            "    }\n"
            "}\n"
            "mod prod_sibling {\n"
            "    use crate::prod_child;\n"
            "    fn run() { crate::prod_helper::call(); }\n"
            "}\n"
        )
        scanned = lex.scan_file(src)
        use_flags = [
            (stmt.mod_path, stmt.is_test_only, stmt.paths, stmt.paths_keep_self)
            for stmt in scanned.use_stmts
        ]
        self.assertEqual(
            use_flags,
            [
                (
                    (),
                    False,
                    ((("crate", "prod_after_inner_attr"), None),),
                    ((("crate", "prod_after_inner_attr"), None),),
                ),
                (
                    (),
                    True,
                    ((("crate", "test_only"), None),),
                    ((("crate", "test_only"), None),),
                ),
                (
                    (),
                    False,
                    ((("crate", "still_prod"), None),),
                    ((("crate", "still_prod"), None),),
                ),
                (
                    ("tests",),
                    True,
                    (
                        (("crate", "outer", "inner"), None),
                        (("crate", "outer", "child"), None),
                    ),
                    (
                        (("crate", "outer", "inner", "self"), None),
                        (("crate", "outer", "child"), None),
                    ),
                ),
                (
                    ("tests", "nested"),
                    True,
                    ((("crate", "deep"), None),),
                    ((("crate", "deep"), None),),
                ),
                (
                    ("prod_sibling",),
                    False,
                    ((("crate", "prod_child"), None),),
                    ((("crate", "prod_child"), None),),
                ),
            ],
        )
        self.assertEqual(
            [(path.mod_path, path.is_test_only, path.segments) for path in scanned.inline_paths],
            [
                (("tests", "nested"), True, ("crate", "helper", "call")),
                (("prod_sibling",), False, ("crate", "prod_helper", "call")),
            ],
        )
        test_lines = {
            (scanned.code[idx].text, scanned.code[idx].line)
            for idx in scanned.test_only_code_indices
        }
        # _step records the starting token index of each skipped use/path construct.
        self.assertIn(("use", 4), test_lines)
        self.assertIn(("mod", 7), test_lines)
        self.assertIn(("use", 10), test_lines)
        self.assertIn(("run", 11), test_lines)
        self.assertNotIn(("use", 2), test_lines)
        self.assertNotIn(("use", 5), test_lines)
        self.assertNotIn(("mod", 14), test_lines)
        self.assertNotIn(("use", 15), test_lines)
        self.assertNotIn(("run", 16), test_lines)

    def test_test_support_flag_controls_feature_cfg(self):
        src = '#[cfg(feature = "test-support")]\nuse crate::support;\n'
        with_support = lex.scan_file(src, test_support=True)
        without_support = lex.scan_file(src, test_support=False)
        self.assertTrue(with_support.use_stmts[0].is_test_only)
        self.assertFalse(without_support.use_stmts[0].is_test_only)

    def test_inline_paths_skip_metavars_and_mid_paths(self):
        src = (
            "fn demo() {\n"
            "    crate::top::item();\n"
            "    super::sibling::item();\n"
            "    self::local::item();\n"
            "    $crate::macro_path();\n"
            "    $super::not_root();\n"
            "    $self::not_root();\n"
            "    foo::self::mid();\n"
            "    foo::super::mid();\n"
            "    Vec<u8>::self::mid();\n"
            "}\n"
        )
        scanned = lex.scan_file(src)
        self.assertEqual(
            [path.segments for path in scanned.inline_paths],
            [
                ("crate", "top", "item"),
                ("super", "sibling", "item"),
                ("self", "local", "item"),
                ("crate", "macro_path"),
            ],
        )

    def test_item_defs_exclude_nested_and_test_only_items(self):
        src = (
            "pub fn top() {}\n"
            "struct Data;\n"
            "enum Kind { A }\n"
            "trait Spec {}\n"
            "type Alias = u8;\n"
            "const LIMIT: usize = 1;\n"
            "static GLOBAL: u8 = 0;\n"
            "union Raw { val: u8 }\n"
            "macro_rules! helper { () => {} }\n"
            'unsafe extern "C" fn bridge() {}\n'
            "async fn task() {}\n"
            "#[cfg(test)]\n"
            "fn test_fn() {}\n"
            "mod inner { fn nested() {} }\n"
        )
        scanned = lex.scan_file(src)
        self.assertEqual(
            scanned.item_defs,
            frozenset(
                {
                    "top",
                    "Data",
                    "Kind",
                    "Spec",
                    "Alias",
                    "LIMIT",
                    "GLOBAL",
                    "Raw",
                    "helper",
                    "bridge",
                    "task",
                    "inner",
                }
            ),
        )

    def test_inherent_impls(self):
        src = (
            "impl Widget {\n"
            "    fn plain(&self) {}\n"
            "    pub async fn async_call(&self) {}\n"
            "    #[cfg(test)]\n"
            "    fn test_only(&self) {}\n"
            "}\n"
            "impl Display for Widget {\n"
            "    fn fmt(&self) {}\n"
            "}\n"
            "impl<T> crate::Boxed<T> {\n"
            '    unsafe extern "C" fn ffi(&self) {}\n'
            "}\n"
            "unsafe impl Marker {\n"
            "    fn build() {}\n"
            "}\n"
            "fn outer() {\n"
            "    impl Local { fn ignored() {} }\n"
            "}\n"
        )
        scanned = lex.scan_file(src, base_mod=("pkg",))
        self.assertEqual(
            [
                (imp.mod_path, imp.is_test_only, imp.target_segments, imp.methods)
                for imp in scanned.inherent_impls
            ],
            [
                (("pkg",), False, ("Widget",), ("plain", "async_call")),
                (("pkg",), False, ("crate", "Boxed"), ("ffi",)),
                (("pkg",), False, ("Marker",), ("build",)),
            ],
        )

    def test_is_facade_body(self):
        cases = (
            ("pub use only", "pub use crate::a; pub use crate::b::*;", True),
            ("restricted vis", "pub(crate) use crate::a;", False),
            ("contains fn", "pub use crate::a; pub fn f() {}", False),
            ("empty", "", False),
            ("missing semi", "pub use crate::a", False),
        )
        for label, src, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(lex.is_facade_body(code_tokens(src)), expected)


if __name__ == "__main__":
    unittest.main()
