#!/usr/bin/env python3
"""Unit tests for scripts/check-script-style.py (STD-12 R2, R4, and R5)."""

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


def binding_names(code):
    """Return one-letter binding names reported by shell_bindings(code)."""
    return [name for _pos, name in style.shell_bindings(code)]


def check_shell_text(text, relative="scripts/sample.sh"):
    """Run check_file on synthetic shell script `text`."""
    return style.check_file(relative, "shell", text)


class ContinuationAndSeparatorTests(unittest.TestCase):
    """Table-driven tests for line continuations, escaped delimiters, and redirections."""

    def test_continues_line_backslash_parity(self):
        cases = (
            ("single backslash", "echo hi \\", True),
            ("double backslash", "echo hi \\\\", False),
            ("triple backslash", "echo hi \\\\\\", True),
            ("no backslash", "echo hi", False),
            ("empty", "", False),
        )
        for label, code, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(style.continues_line(code), expected)

    def test_is_separator_char_escaped(self):
        cases = (
            ("none", ";", 0, False),
            ("one", "\\;", 1, True),
            ("two", "\\\\;", 2, False),
            ("three", "\\\\\\;", 3, True),
        )
        for label, text, pos, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(style.is_separator_char_escaped(text, pos), expected)

    def test_ends_with_command_separator(self):
        cases = (
            ("and", "cmd &&", True),
            ("or", "cmd ||", True),
            ("pipe and", "cmd |&", True),
            ("semi", "cmd ;", True),
            ("background", "cmd &", True),
            ("pipe", "cmd |", True),
            ("escaped and first", "cmd \\&&", True),
            ("escaped and second", "cmd &\\&", False),
            ("escaped or first", "cmd \\||", True),
            ("escaped or second", "cmd |\\|", False),
            ("escaped pipe and", "cmd \\|&", True),
            ("escaped semi", "cmd \\;", False),
            ("escaped amp", "cmd \\&", False),
            ("escaped pipe", "cmd \\|", False),
            ("even backslashes before and", "cmd \\\\&&", True),
            ("even backslashes before semi", "cmd \\\\;", True),
            ("even backslashes before pipe", "cmd \\\\|", True),
            ("redir stdout to fd", "cmd >&", False),
            ("redir fd 2", "cmd 2>&", False),
            ("redir both", "cmd &>", False),
            ("redir clobber", "cmd >|", False),
            ("redir stdin dup", "cmd <&", False),
            ("redir read write", "cmd <>", False),
            ("escaped redir arrow amp", "cmd \\>&", True),
            ("escaped redir arrow pipe", "cmd \\>|", True),
        )
        for label, text, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(style.ends_with_command_separator(text), expected)

    def test_continued_line_has_arguments(self):
        cases = (
            ("blank keeps true", "   \\", True, True),
            ("blank keeps false", "   \\", False, False),
            ("command word", "echo foo \\", False, True),
            ("separator and", "echo foo && \\", True, False),
            ("separator or", "echo foo || \\", True, False),
            ("separator pipe and", "echo foo |& \\", True, False),
            ("separator semi", "echo foo ; \\", True, False),
            ("separator pipe", "echo foo | \\", True, False),
            ("separator amp", "echo foo & \\", True, False),
            ("escaped semi", "echo \\; \\", False, True),
            ("escaped both and", "echo \\&\\& \\", False, True),
            ("escaped second and", "echo &\\& \\", False, True),
            ("escaped first and backgrounds", "echo \\&& \\", True, False),
            ("redirection dup", "echo >& \\", False, True),
            ("redirection clobber", "echo >| \\", False, True),
            ("double backslash semi", "echo \\\\; \\", True, False),
        )
        for label, code, previous, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(style.continued_line_has_arguments(code, previous), expected)

    def test_check_shell_function_spacing_after_continuations(self):
        cases = (
            ("after arg continuation", "echo foo \\\nbar() { :; }\n", False),
            ("after escaped semi continuation", "echo \\; \\\nbar() { :; }\n", False),
            ("after escaped second and continuation", "echo &\\& \\\nbar() { :; }\n", False),
            ("after escaped first and background", "echo \\&& \\\nbar() { :; }\n", True),
            ("after redir continuation", "echo >& \\\nbar() { :; }\n", False),
            ("after blank continuation of arg", "echo foo \\\n  \\\nbar() { :; }\n", False),
            ("after and separator continuation", "echo foo && \\\nbar() { :; }\n", True),
            ("after pipe and separator continuation", "echo foo |& \\\nbar() { :; }\n", True),
            ("after semi separator continuation", "echo foo ; \\\nbar() { :; }\n", True),
            ("after double backslash semi", "echo \\\\; \\\nbar() { :; }\n", True),
            ("after plain line", "echo foo\nbar() { :; }\n", True),
            ("after blank line", "echo foo\n\nbar() { :; }\n", False),
            ("after comment preceded by blank", "echo foo\n\n# note\nbar() { :; }\n", False),
        )
        for label, script, expects_r4 in cases:
            with self.subTest(label=label):
                findings = check_shell_text(script)
                has_r4 = any("STD-12 R4" in finding for finding in findings)
                self.assertEqual(has_r4, expects_r4, findings)


class ShellBindingsTests(unittest.TestCase):
    """Table-driven tests for shell_bindings across modes, extglobs, and time options."""

    def test_basic_and_decl_bindings(self):
        cases = (
            ("assignment", "x=1", ["x"]),
            ("indented assignment", "  y+=2", ["y"]),
            ("array assignment", "a[0]=1", ["a"]),
            ("descriptive name", "value=1", []),
            ("underscore", "_=1", []),
            ("local decl", "local -r p=1 q", ["p", "q"]),
            ("declare after double dash", "declare -- -flag r=1", ["r"]),
            ("export and readonly", "export e=1; readonly f=2", ["e", "f"]),
            ("for with in", "for i in one two; do echo ok; done", ["i"]),
            ("for with do", "for j; do echo ok; done", ["j"]),
            ("read flags", "read -r -p prompt -a a b", ["a", "b"]),
            ("read compact array flag", "read -ra c -- d", ["c", "d"]),
            ("arithmetic ignored", "((a = 1)); echo $((b = 2))", []),
            ("substitution scanned", 'res=$(k=1; echo ok); diff <(m=2) >(n=3)', ["k", "m", "n"]),
            ("array element substitution", "items=( $(u=1) )", ["u"]),
        )
        for label, code, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(binding_names(code), expected)

    def test_mode_persists_across_physical_lines(self):
        cases = (
            (
                "case header across newline",
                "case $word\nin\n  pat) a=1 ;;\nesac\n",
                ["a"],
            ),
            (
                "test block across newline",
                "[[ $first == $second\n   && c=1 ]]\nd=2\n",
                ["d"],
            ),
            (
                "case fallthrough arms",
                "case $word in\n  one) a=1 ;;\n  two) b=2 ;&\n  three) c=3 ;;&\nesac\n",
                ["a", "b", "c"],
            ),
            (
                "line continuation inside assignment",
                "x\\\n=1\n",
                ["x"],
            ),
        )
        for label, code, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(binding_names(code), expected)

    def test_extglob_case_patterns(self):
        cases = (
            (
                "all extglob prefixes in case patterns",
                (
                    "case $val in\n"
                    "  ?(a=1|b=2)) x=1 ;;\n"
                    "  *(c=1|d=2)) y=2 ;;\n"
                    "  +(e=1|f=2)) z=3 ;;\n"
                    "  @(g=1|h=2)) w=4 ;;\n"
                    "  !(i=1|j=2)) v=5 ;;\n"
                    "esac\n"
                ),
                ["x", "y", "z", "w", "v"],
            ),
            (
                "extglob after alternative pipe",
                "case $val in\n  plain|!(foo=1|bar=2)) k=1 ;;\nesac\n",
                ["k"],
            ),
            (
                "extglob in command argument",
                "echo !(p=1)\n",
                [],
            ),
            (
                "negated subshell in prefix position",
                "!(q=1)\n",
                ["q"],
            ),
        )
        for label, code, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(binding_names(code), expected)

    def test_negated_subshells_after_time_options(self):
        cases = (
            ("plain time", "time !(x=1)", ["x"]),
            ("time -p", "time -p !(x=1)", ["x"]),
            ("time --", "time -- !(x=1)", ["x"]),
            ("time -p --", "time -p -- !(x=1)", ["x"]),
            ("time -p -p", "time -p -p !(x=1)", ["x"]),
            ("time -- -p treats -p as command", "time -- -p !(x=1)", []),
            ("command after time", "time echo !(x=1)", []),
            ("time followed by pipe resets", "time -p echo ok | !(y=1)", ["y"]),
        )
        for label, code, expected in cases:
            with self.subTest(label=label):
                self.assertEqual(binding_names(code), expected)


class HeredocFrameTests(unittest.TestCase):
    """Table-driven tests for shell_heredocs, step_heredoc_frame, and scan_shell."""

    def test_shell_heredocs_delimiters_and_commands(self):
        cases = (
            ("single quoted python", "python3 <<'PY'", [("PY", False, True)]),
            ("double quoted python", 'python <<"PY"', [("PY", False, True)]),
            ("unquoted python", "python3 <<PY", [("PY", False, False)]),
            ("strip tabs python", "python3 <<- 'PY'", [("PY", True, True)]),
            ("path python binary", "/usr/bin/python3 <<'PY'", [("PY", False, True)]),
            ("non python command", "cat <<'EOF'", [("EOF", False, False)]),
            ("explicit stdin fd without cmd", "0<<'PY'", [("PY", False, False)]),
            ("explicit stdin fd python", "python3 0<<'PY'", [("PY", False, True)]),
            ("non stdin fd python", "python3 3<<'PY'", [("PY", False, False)]),
            ("here string ignored", "python3 <<<'x=1'", []),
        )
        for case in cases:
            label, line, expected = case[0], case[1], case[2]
            with self.subTest(label=label):
                code, _quote = style.blank_shell_line(line, None)
                self.assertEqual(style.shell_heredocs(line, code), expected)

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

        order_line = "cat <<'OUTER' >$(cat <<'INNER')"
        order_code, _quote = style.blank_shell_line(order_line, None)
        self.assertEqual(
            style.shell_heredocs(order_line, order_code),
            [("INNER", False, False), ("OUTER", False, False)],
        )

    def test_heredoc_after_time_options_and_negated_subshell(self):
        cases = (
            ("plain time", "time !(python3 <<'PY')", [("PY", False, True)]),
            ("time -p", "time -p !(python3 <<'PY')", [("PY", False, True)]),
            ("time --", "time -- !(python3 <<'PY')", [("PY", False, True)]),
            ("time -p --", "time -p -- !(python3 <<'PY')", [("PY", False, True)]),
            ("time -- -p", "time -- -p !(python3 <<'PY')", []),
        )
        for label, line, expected in cases:
            with self.subTest(label=label):
                code, _quote = style.blank_shell_line(line, None)
                self.assertEqual(style.shell_heredocs(line, code), expected)

    def test_arithmetic_redirection_target_does_not_push_frame(self):
        line = "cat <<'OUTER' >$((1 + 2))"
        code, _quote = style.blank_shell_line(line, None)
        frames = [style.new_heredoc_frame()]
        index = 0
        while index < len(code):
            index = style.step_heredoc_frame(line, code, frames, index)
        self.assertEqual(len(frames), 1)
        self.assertEqual(frames[0]["pending"], [("OUTER", False, True)])

    def test_step_heredoc_frame_state_transitions(self):
        frames = [style.new_heredoc_frame()]
        line = "case $val in pat) echo ok ;; esac"
        code, _quote = style.blank_shell_line(line, None)
        index = 0
        while index < len(code):
            index = style.step_heredoc_frame(line, code, frames, index)
        self.assertEqual(frames[0]["cases"], [])
        self.assertEqual(frames[0]["mode"], "other")

        redir_frames = [style.new_heredoc_frame()]
        redir_frames[0]["expect_redir_target"] = True
        self.assertEqual(style.step_heredoc_frame("$(", "$(", redir_frames, 0), 2)
        self.assertEqual(len(redir_frames), 2)
        self.assertFalse(redir_frames[0]["expect_redir_target"])

        word_frames = [style.new_heredoc_frame()]
        word_frames[0]["expect_redir_target"] = True
        self.assertEqual(style.step_heredoc_frame("out.txt", "out.txt", word_frames, 0), 7)
        self.assertEqual(len(word_frames), 1)
        self.assertFalse(word_frames[0]["expect_redir_target"])

    def test_scan_shell_strips_tabs_and_skips_unquoted_heredoc_for_bindings(self):
        script = "python3 <<-'PY'\n\tdef demo():\n\t    return 1\n\tPY\ncat <<'EOF'\nx=1\nEOF\n"
        shell_code, embedded = style.scan_shell(script.split("\n"))
        self.assertEqual(embedded, [(1, "def demo():\n    return 1")])
        self.assertEqual(check_shell_text(script), [])
        self.assertTrue(any("python3" in code for _num, code, _quoted in shell_code))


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


if __name__ == "__main__":
    unittest.main()
