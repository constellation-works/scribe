#!/usr/bin/env python3
"""Unit tests for scripts/check-error-codes-doc.py.

Each case builds a temporary tree with the same relative paths the gate
reads. The trees are synthetic: they are not the scribe sources.
"""

import importlib.util
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT_PATH = Path(__file__).resolve().parents[1] / "check-error-codes-doc.py"

STORE_ERROR = "crates/scribe-store/src/error.rs"
SESSION = "crates/scribe-store/src/contract/session.rs"
RUNTIME = "crates/scribe-core/src/runtime/error.rs"
CLI = "crates/scribe/src/error.rs"
SPEC = "docs/design/0-scribe/specs/output-contract.md"


def load_checker():
    """Load scripts/check-error-codes-doc.py so python3 -I finds it."""
    spec = importlib.util.spec_from_file_location("check_error_codes_doc", SCRIPT_PATH)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


checker = load_checker()


def code_fn(type_name, code):
    """An inherent impl whose `fn code(` match returns `code`."""
    return (
        f"impl {type_name} {{\n"
        "    pub fn code(&self) -> &'static str {\n"
        "        match self {\n"
        f'            Self::One => "{code}",\n'
        "        }\n"
        "    }\n"
        "}\n"
    )


def with_arm(type_name, arm):
    """`code_fn` with `arm` added on line 5, after a literal arm."""
    return code_fn(type_name, "alpha_code").replace(
        '"alpha_code",\n', f'"alpha_code",\n            {arm}\n'
    )


def sources(code, store_extra=""):
    """The five expected blocks, all returning `code`, plus optional store text."""
    return {
        STORE_ERROR: code_fn("Error", code) + "\n" + code_fn("WriteRefusal", code) + store_extra,
        SESSION: code_fn("LinkError", code),
        RUNTIME: code_fn("CommandError", code),
        CLI: code_fn("CliError", code),
    }


def contract(inside, outside=""):
    """A spec whose errors section lists `inside` and whose other text is `outside`."""
    listed = ", ".join(f"`{code}`" for code in inside)
    return (
        "# Spec\n\n"
        f"{outside}\n\n"
        "## Errors and exit codes\n\n"
        f"Stable codes: {listed}.\n\n"
        "## Hook replies\n\n"
        "Done.\n"
    )


def write_tree(root, files):
    """Write `files` (relative path to text) under `root`."""
    for relative, text in files.items():
        path = root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")


class ErrorCodeDocTests(unittest.TestCase):
    """The gate's pass, drift, ignored-match, unread-arm and missing-block cases."""

    def check_files(self, files):
        """Run the gate on a temporary tree and return its problem list."""
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            write_tree(root, files)
            return checker.check(root)

    def test_pass_when_every_code_is_backticked_in_the_section(self):
        files = sources("alpha_code")
        files[SPEC] = contract(["alpha_code"])
        self.assertEqual(self.check_files(files), [])

    def test_fails_when_code_is_only_outside_the_section(self):
        files = sources("alpha_code")
        files[STORE_ERROR] = (
            code_fn("Error", "missing_code") + "\n" + code_fn("WriteRefusal", "alpha_code")
        )
        outside = "See `missing_code` in the overview.\n"
        files[SPEC] = contract(["alpha_code"], outside) + "\nLater: `missing_code`.\n"
        errors = self.check_files(files)
        self.assertTrue(any("`missing_code`" in error for error in errors), errors)
        self.assertTrue(any("## Errors and exit codes" in error for error in errors), errors)

    def test_ignores_codes_from_as_str_and_display(self):
        extra = (
            "\n"
            "impl fmt::Display for Error {\n"
            "    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {\n"
            "        match self {\n"
            '            Self::One => formatter.write_str("display_only"),\n'
            "        }\n"
            "    }\n"
            "}\n"
            "\n"
            "impl Error {\n"
            "    pub fn as_str(&self) -> &'static str {\n"
            "        match self {\n"
            '            Self::One => "ignored_code",\n'
            "        }\n"
            "    }\n"
            "}\n"
        )
        # `code_fn` already opened `impl Error`. Append the unrelated arms
        # as their own impls so a whole-file scan would still see them.
        files = sources("alpha_code", extra)
        files[SPEC] = contract(["alpha_code"])
        self.assertEqual(self.check_files(files), [])

    def test_fails_when_the_section_heading_is_missing(self):
        files = sources("alpha_code")
        files[SPEC] = "# Spec\n\n`alpha_code` is documented, but not under the heading.\n"
        errors = self.check_files(files)
        self.assertTrue(any("no `## Errors and exit codes` section" in error for error in errors))
        self.assertFalse(any("`alpha_code`" in error for error in errors), errors)

    def test_fails_when_a_source_file_is_missing(self):
        files = sources("alpha_code")
        files[SPEC] = contract(["alpha_code"])
        del files[SESSION]
        errors = self.check_files(files)
        self.assertTrue(any(SESSION in error and "cannot read" in error for error in errors))

    def test_fails_when_fn_code_block_is_missing(self):
        files = sources("alpha_code")
        files[SPEC] = contract(["alpha_code"])
        files[SESSION] = (
            "impl LinkError {\n"
            "    pub fn label(&self) -> &'static str {\n"
            '        "nope"\n'
            "    }\n"
            "}\n"
        )
        errors = self.check_files(files)
        self.assertTrue(
            any("LinkError" in error and "fn code(" in error for error in errors),
            errors,
        )

    def arm_errors(self, relative, type_name, arm):
        """The gate's problems when `type_name`'s match gains `arm`."""
        files = sources("alpha_code")
        files[SPEC] = contract(["alpha_code"])
        files[relative] = files[relative].replace(
            code_fn(type_name, "alpha_code"), with_arm(type_name, arm)
        )
        return self.check_files(files)

    def test_accepts_delegations_and_listed_pass_throughs(self):
        cases = (
            (RUNTIME, "CommandError", "Self::Core(error) => error.code(),"),
            (RUNTIME, "CommandError", "Self::Link { inner, .. } => inner.kind().code(),"),
            (RUNTIME, "CommandError", "Self::Update { code, .. } => code,"),
            (CLI, "CliError", "Self::TimerFailed(code, _) | Self::SignInLeft(code, _) => code,"),
        )
        for relative, type_name, arm in cases:
            with self.subTest(arm=arm):
                self.assertEqual(self.arm_errors(relative, type_name, arm), [])

    def test_fails_on_an_arm_it_cannot_read(self):
        cases = (
            'Self::Block { .. } => {\n                "block_code"\n            }',
            'Self::If(x) => if *x { "if_code" } else { "else_code" },',
            "Self::Constant => Self::CODE,",
            'Self::Call => "call_code".trim(),',
            "Self::Variable { code } => code,",
            "Self::Update { code, .. } | Self::Variable { code } => code,",
        )
        for arm in cases:
            with self.subTest(arm=arm):
                errors = self.arm_errors(RUNTIME, "CommandError", arm)
                self.assertEqual(len(errors), 1, errors)
                self.assertTrue(errors[0].startswith(f"{RUNTIME}:5: "), errors)
                self.assertIn("cannot read", errors[0])

    def test_fails_when_the_body_is_more_than_one_match(self):
        files = sources("alpha_code")
        files[SPEC] = contract(["alpha_code"])
        files[SESSION] = files[SESSION].replace(
            "        match self {",
            '        if self.early() { return "early_code"; }\n        match self {',
        )
        errors = self.check_files(files)
        self.assertTrue(
            any(f"{SESSION}:2: " in error and "single `match`" in error for error in errors),
            errors,
        )

    def test_cli_accepts_a_root_argument(self):
        files = sources("alpha_code")
        files[SPEC] = contract(["alpha_code"])
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            write_tree(root, files)
            result = subprocess.run(
                [sys.executable, "-I", str(SCRIPT_PATH), str(root)],
                check=False,
                capture_output=True,
                text=True,
            )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("error-codes-doc: ok", result.stdout)


if __name__ == "__main__":
    unittest.main()
