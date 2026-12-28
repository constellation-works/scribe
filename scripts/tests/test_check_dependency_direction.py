#!/usr/bin/env python3
"""Unit tests for scripts/dependency_direction.py, the module analyzer of
scripts/check-dependency-direction.sh (receiver, handle alias and re-export
resolution). scripts/tests/check-gate.sh runs the gate itself."""

import contextlib
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import dependency_direction as direction
import direction_lex as lex

STORE_SRC = "crates/scribe-store/src"
UPWARD_EDGE = (
    "scribe-store::repository: message imports entries,"
    " which is not lower in the declared order (ARCHITECTURE.md)"
)


def scan(source):
    """Scan `source` as the analyzer scans repository/message.rs."""
    return lex.scan_file(source, ("repository", "message"), True)


def call_index(code, method):
    """Index of the one `.method` or `::method` token in `code`."""
    matches = [
        idx
        for idx, tok in enumerate(code)
        if tok.text == method and idx and code[idx - 1].text in (".", "::")
    ]
    if len(matches) != 1:
        raise AssertionError(f"expected one call of {method}, found {matches}")
    return matches[0]


def analyze_store(files):
    """Run `analyze` on a scribe-store crate where message is below entries.

    `files` maps paths under src/ to sources and overrides the defaults.
    """
    sources = {
        "lib.rs": "mod codec;\nmod repository;\n",
        "codec/mod.rs": "",
        "repository/mod.rs": "mod entries;\nmod message;\n",
        "repository/entries.rs": "pub struct Record;\n",
        "repository/message.rs": "",
        **files,
    }
    previous = os.getcwd()
    with tempfile.TemporaryDirectory() as scratch:
        # cargo metadata and os.getcwd() report resolved paths (macOS /var).
        root = Path(scratch).resolve()
        for name, source in sources.items():
            path = root / STORE_SRC / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(source, encoding="utf-8")
        package = {
            "id": "scribe-store",
            "name": "scribe-store",
            "manifest_path": str(root / "crates/scribe-store/Cargo.toml"),
            "dependencies": [],
        }
        orders = {("scribe-store", ("repository",)): ["message", "entries"]}
        os.chdir(root)
        try:
            with contextlib.redirect_stderr(io.StringIO()):
                return direction.analyze({"packages": [package]}, [], orders, [])
        finally:
            os.chdir(previous)


class HandleSpellingTests(unittest.TestCase):
    """The names a file may call a parent-defined handle by."""

    def test_handle_spellings_follow_production_aliases_only(self):
        cases = (
            ("plain import", "Dual", "use super::Dual;", {"Dual"}),
            ("use alias", "Dual", "use super::Dual as Local;", {"Dual", "Local"}),
            (
                "chained use aliases out of order",
                "Dual",
                "use self::First as Second; use super::Dual as First;",
                {"Dual", "First", "Second"},
            ),
            ("type alias", "Dual", "type Handle = super::Dual;", {"Dual", "Handle"}),
            (
                "generic type alias",
                "Dual",
                "type Handle<'db> = super::Dual<'db>;",
                {"Dual", "Handle"},
            ),
            (
                "type alias chain over a use alias",
                "Dual",
                "type Third = Second; type Second = First; use super::Dual as First;",
                {"Dual", "First", "Second", "Third"},
            ),
            ("anonymous import", "Dual", "use super::Dual as _;", {"Dual"}),
            ("anonymous module import", "entries", "use super::entries as _;", {"entries"}),
            ("alias of another type", "Dual", "type Other = super::Local;", {"Dual"}),
            ("test-only use alias", "Dual", "#[cfg(test)] use super::Dual as Local;", {"Dual"}),
            ("test-only type alias", "Dual", "#[cfg(test)] type Local = super::Dual;", {"Dual"}),
        )
        for label, type_name, source, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(
                    direction.handle_spellings(scan(source), type_name),
                    expected,
                    "handle spellings are the production aliases of the parent type",
                )


class ReceiverTests(unittest.TestCase):
    """Which method calls can reach a sibling's `impl` of the parent handle."""

    def test_receiver_may_be_handle_rules_out_only_other_named_types(self):
        cases = (
            ("variable", "dual.run()", True),
            ("handle type", "Dual::run(&dual)", True),
            ("handle alias", "Alias::run(&dual)", True),
            ("Self", "Self::run()", True),
            ("call result", "open().run()", True),
            ("constant", "SHARED.run()", True),
            ("other type method", "Local.run()", False),
            ("other type path", "Local::run()", False),
            ("other qualified type", "crate::other::Local::run()", False),
            ("other raw type", "r#Local::run()", False),
        )
        for label, call, expected in cases:
            with self.subTest(label=label):
                code = scan(f"fn go() {{ {call}; }}").code
                self.assertEqual(
                    direction.receiver_may_be_handle(
                        code, call_index(code, "run"), {"Dual", "Alias"}
                    ),
                    expected,
                    "only a differently named type rules a receiver out",
                )

    def test_file_calls_any_method_counts_production_calls_on_the_handle(self):
        cases = (
            ("method call", "fn go() { dual.run(); }", True),
            ("path call", "fn go() { Dual::run(&dual); }", True),
            ("turbofish call", "fn go() { dual.run::<u8>(); }", True),
            ("use alias", "use super::Dual as Local; fn go() { Local.run(); }", True),
            ("type alias", "type Local = super::Dual; fn go() { Local::run(); }", True),
            ("unrelated method receiver", "fn go() { Local.run(); }", False),
            ("unrelated path receiver", "fn go() { Local::run(); }", False),
            (
                "test-only alias of the handle",
                "#[cfg(test)] use super::Dual as Local; fn go() { Local.run(); }",
                False,
            ),
            ("test-only call", "#[cfg(test)] fn check() { dual.run(); }", False),
            ("free function", "fn go() { run(); }", False),
            ("field read", "fn go() { dual.run; }", False),
            ("other method", "fn go() { dual.other(); }", False),
            ("string and comment", 'const TEXT: &str = "dual.run()"; // dual.run()', False),
        )
        for label, source, expected in cases:
            with self.subTest(label=label):
                scanned = scan(source)
                self.assertEqual(
                    direction.file_calls_any_method(
                        scanned, {"run"}, direction.handle_spellings(scanned, "Dual")
                    ),
                    expected,
                    "a sibling method edge needs a production call that can reach the handle",
                )


class ReexportResolutionTests(unittest.TestCase):
    """`analyze` on repository/, where message may not import entries."""

    def assert_findings(self, files, line, rejected):
        expected = [f"{STORE_SRC}/repository/message.rs:{line}: {UPWARD_EDGE}"] if rejected else []
        self.assertEqual(
            analyze_store(files),
            expected,
            "only a name that reaches the sibling entries is an upward edge",
        )

    def test_parent_reexports_bind_only_local_named_imports(self):
        prod = "mod entries;\nmod message;\n"
        test_only = "#[cfg(test)]\nmod entries;\nmod message;\n"
        both = "#[cfg(test)]\nmod entries;\n#[cfg(not(test))]\nmod entries;\nmod message;\n"
        cases = (
            ("unqualified child", prod, "pub use entries::Record;", "Record", True),
            ("self child", prod, "pub use self::entries::Record;", "Record", True),
            ("renamed", prod, "pub use entries::Record as Alias;", "Alias", True),
            ("absolute extern crate", prod, "pub use ::ext::Record;", "Record", False),
            ("absolute same name", prod, "pub use ::entries::Record;", "Record", False),
            ("absolute group", prod, "pub use ::{entries::Record};", "Record", False),
            ("anonymous", prod, "use entries::Record as _;", "Record", False),
            ("anonymous self", prod, "use self::entries::Record as _;", "Record", False),
            ("anonymous super", prod, "use super::entries as _;", "entries_item", False),
            ("test-only child", test_only, "pub use entries::Record;", "Record", False),
            ("child in either cfg", both, "pub use entries::Record;", "Record", True),
        )
        for label, modules, reexport, name, rejected in cases:
            with self.subTest(label=label):
                files = {
                    "repository/mod.rs": f"{modules}{reexport}\n",
                    "repository/message.rs": f"use super::{name};\n",
                }
                self.assert_findings(files, 1, rejected)

    def test_crate_root_reexports_bind_only_local_named_imports(self):
        cases = (
            ("local", "pub use repository::entries::Record;", True),
            ("absolute extern", "pub use ::repository::entries::Record;", False),
            ("anonymous", "pub use repository::entries::Record as _;", False),
        )
        for label, reexport, rejected in cases:
            with self.subTest(label=label):
                files = {
                    "lib.rs": f"mod codec;\nmod repository;\n{reexport}\n",
                    "repository/message.rs": "use crate::Record;\n",
                }
                self.assert_findings(files, 1, rejected)

    def test_sibling_imports_are_edges_unless_extern_or_test_only(self):
        cases = (
            ("named", "use super::entries::Record;", 1, True),
            ("anonymous item", "use super::entries::Record as _;", 1, True),
            ("anonymous module", "use super::entries as _;", 1, True),
            ("absolute extern", "use ::ext::Record;", 1, False),
            ("absolute same name", "use ::entries::Record;", 1, False),
            ("test-only", "#[cfg(test)]\nuse super::entries::Record;", 2, False),
        )
        for label, source, line, rejected in cases:
            with self.subTest(label=label):
                self.assert_findings({"repository/message.rs": f"{source}\n"}, line, rejected)


if __name__ == "__main__":
    unittest.main()
