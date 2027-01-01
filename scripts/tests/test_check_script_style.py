#!/usr/bin/env python3
"""Integration tests for scripts/check-script-style.py (STD-12 R2, R4, and R5)."""

import importlib.util
from pathlib import Path
import sys
import unittest

SCRIPT_PATH = Path(__file__).resolve().parents[1] / "check-script-style.py"


def load_style_module():
    """Load scripts/check-script-style.py directly so python3 -I finds it."""
    spec = importlib.util.spec_from_file_location("check_script_style", SCRIPT_PATH)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


style = load_style_module()


def check_shell_text(text, relative="scripts/sample.sh"):
    """Run check_file on synthetic shell script `text`."""
    return style.check_file(relative, "shell", text)


class CheckFileStyleTests(unittest.TestCase):
    """Table-driven tests for check_file across R2, R4, and R5."""

    def test_check_file_python_and_shell_rules(self):
        long_word = "a" * 105
        cases = (
            ("python r5 long code", "python", f"value = {long_word}\n", "STD-12 R5"),
            ("python r5 string ok", "python", f'"{long_word}"\n', None),
            ("python r5 url comment ok", "python", f"# https://example.com/{long_word}\n", None),
            ("python r2 binding", "python", "x = 1\n", "STD-12 R2"),
            ("python r4 after import", "python", "import os\nvalue = os.name\n", "STD-12 R4"),
            (
                "python r4 between defs",
                "python",
                "def one():\n    pass\ndef two():\n    pass\n",
                "STD-12 R4",
            ),
            ("shell r5 quoted string ok", "shell", f"'{long_word}'\n", None),
            ("shell r2 quoted ignored", "shell", 'echo "x=1"\n', None),
            ("shell r2 clean", "shell", "value=1\necho ok\n", None),
        )
        for label, kind, text, expected in cases:
            with self.subTest(label=label):
                name = "scripts/sample.py" if kind == "python" else "scripts/sample.sh"
                findings = style.check_file(name, kind, text)
                if expected is None:
                    self.assertEqual(findings, [])
                else:
                    self.assertTrue(any(expected in finding for finding in findings), findings)

    def test_nested_heredocs_in_redirection_targets(self):
        flagged = (
            "cat <<'OUTER' >$(python3 <<'PY'\n"
            "x = 1\n"
            'print("/dev/null")\n'
            "PY\n"
            ")\n"
            "outer line\n"
            "OUTER\n"
            "y=1\n"
        )
        findings = check_shell_text(flagged)
        self.assertEqual(len(findings), 2, findings)
        self.assertTrue(any(":2:" in item and "`x`" in item for item in findings), findings)
        self.assertTrue(any(":8:" in item and "`y`" in item for item in findings), findings)

        clean = (
            "cat <<'OUTER' >$(python3 <<'PY'\n"
            "target = 1\n"
            'print("/dev/null")\n'
            "PY\n"
            ")\n"
            "outer line\n"
            "OUTER\n"
            "value=1\n"
        )
        self.assertEqual(check_shell_text(clean), [])

        cases = (
            (
                "spaced command sub target",
                "cat <<'OUTER' > $(python3 <<'PY'\nx = 1\nPY\n)\nbody\nOUTER\n",
                [":2:", "`x`"],
            ),
            (
                "reversed target order",
                "cat >$(python3 <<'PY'\nx = 1\nPY\n) <<'OUTER'\nbody\nOUTER\n",
                [":2:", "`x`"],
            ),
            (
                "process sub target",
                "cat <<'OUTER' > >(python3 <<'PY'\nx = 1\nPY\n)\nbody\nOUTER\n",
                [":2:", "`x`"],
            ),
        )
        for label, script, needles in cases:
            with self.subTest(label=label):
                found = check_shell_text(script)
                self.assertEqual(len(found), 1, found)
                for needle in needles:
                    self.assertIn(needle, found[0])

    def test_scan_shell_strips_tabs_and_embedded_python_heredoc(self):
        script = "python3 <<-'PY'\n\tdef demo():\n\t    return 1\n\tPY\ncat <<'EOF'\nx=1\nEOF\n"
        self.assertEqual(check_shell_text(script), [])


if __name__ == "__main__":
    unittest.main()
