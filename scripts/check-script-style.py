#!/usr/bin/env python3
"""scripts/check-script-style.py [--list python|shell] [root] — STD-12 R2, R4
and R5 on the repository's Python and shell sources, the checks their
formatters (ruff format and shfmt, STD-12 R3) do not make. `--list` prints the
sources of one kind, NUL-separated, so `make fmt-check` formats the same set.

The sources are every `.py` and `.sh` file, and every file whose first line is
a `python` or `sh`/`bash` shebang, that git tracks or would track (gitignored
paths are skipped); outside a git work tree, every such file under `root`.
The vendored canon copies under `docs/standards/` are not project source and
are skipped.

- R5: a line longer than 100 characters fails, unless it is one string
  literal (with at most a trailing `,`, `;`, `)` or ` \\`) or a comment that
  holds one URL. In shell, a word made only of quoted parts (`'a'\\''b'`,
  `$'a\\nb'`) is one string literal; heredoc bodies are checked like any line.
- R2: a Python variable, parameter, loop or comprehension variable, `as`
  target or lambda parameter named with one letter fails; so does a shell
  variable assigned, read, declared (`local`, `declare`, `export`, `readonly`)
  or used as a `for` variable with a one-letter name. `_` is not a letter and
  stays allowed. Physical shell lines are masked first with quotes tracked
  (quoted text is blanked, comments are cut and heredoc bodies are separated),
  then the joined non-heredoc code is scanned across logical shell commands
  (continuations, `case` patterns, `[[ ... ]]` tests, `(( ... ))` arithmetic,
  redirections, arrays and unquoted substitutions), reporting each binding on
  its physical line. Quoted text, comments, heredoc bodies and quoted `$(...)`
  substitutions hold no shell bindings.
- R4: in Python, a blank line must follow the module docstring and the
  top-level import block, and separate each top-level function or class from
  its neighbours and the methods of a class. In shell, a blank line must come
  before each function definition, or before the comment block above it.

Python embedded in a shell script as a heredoc with a quoted delimiter that a
`python` command on the same line reads is checked as Python for R2, R4 and R5,
because neither formatter reads it.

`root` defaults to the repository; scripts/tests/check-gate.sh points it at
fixture trees.
"""

import argparse
import ast
import os
from pathlib import Path
import re
import subprocess
import sys

WIDTH = 100
SKIP_DIRS = {".git", "target", "node_modules", ".orbit"}
VENDORED = "docs/standards/"
SHELL_SHEBANG = re.compile(r"^#!.*\b(?:ba)?sh\b")
PYTHON_SHEBANG = re.compile(r"^#!.*\bpython")
STRING_LINE = re.compile(
    r"""^[rbfuRBFU]{0,2}(?:"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*')\s*(?:[,;)]|\\)?$"""
)
# A shell word made only of quoted parts (`'a'\''b'`, `$'a\nb'`, `"a"`) is one string.
SHELL_STRING_LINE = re.compile(
    r"""^(?:'[^']*'|\$'(?:[^'\\]|\\.)*'|"(?:[^"\\]|\\.)*"|\\.)+\s*(?:[,;)]|\\)?$"""
)
URL_COMMENT = re.compile(r"^#\s*(?:\S+\s+)?<?https?://\S+>?$")
HEREDOC = re.compile(r"(?<!<)<<(?!<)-?\s*(['\"]?)([A-Za-z_]\w*)\1")
PYTHON_COMMAND = re.compile(r"(?:.*/)?python3?\Z")
SHELL_REDIRECTION = re.compile(r"(?:\d+)?(?:<<<|<<-|<<|<&|<>|<|>>|>&|>\||>|&>>|&>)")
SHELL_ASSIGNMENT = re.compile(r"^([A-Za-z_]\w*)(?:\[[^\]]*\])?\+?=")
SHELL_DECL_IDENT = re.compile(r"^([A-Za-z_]\w*)(?:$|\+?=|\[)")
SHELL_READ_IDENT = re.compile(r"^([A-Za-z_]\w*)(?:$|\[)")
SHELL_FOR_VAR = re.compile(r"^([A-Za-z_]\w*)$")
SHELL_DECL_FLAG = re.compile(r"^[-+][A-Za-z]+$")
SHELL_PREFIX_KEYWORDS = {
    "then",
    "do",
    "else",
    "elif",
    "if",
    "while",
    "until",
    "!",
    "time",
    "coproc",
    "{",
}
SHELL_TIME_OPTIONS = {"-p", "--"}
SHELL_DECL_KEYWORDS = {"local", "declare", "export", "readonly"}
SHELL_FUNCTION = re.compile(
    r"^(?:function\s+[A-Za-z_][\w-]*(?:\s*\(\))?|[A-Za-z_][\w-]*\s*\(\))\s*(?:\{.*|\(.*)?$"
)


def main():
    parser = argparse.ArgumentParser(description="STD-12 R2, R4 and R5 on Python and shell.")
    parser.add_argument("--list", choices=("python", "shell"), help="print the sources of a kind")
    parser.add_argument("root", nargs="?", default=Path(__file__).resolve().parent.parent)
    arguments = parser.parse_args()
    root = Path(arguments.root)
    if not root.is_dir():
        print(
            f"script-style: cannot scan: root '{root}' is missing or not a directory",
            file=sys.stderr,
        )
        return 1
    try:
        sources = list_sources(root)
    except (OSError, subprocess.CalledProcessError) as error:
        print(f"script-style: cannot scan: {error}", file=sys.stderr)
        return 1
    if arguments.list:
        names = [relative for relative, kind in sources if kind == arguments.list]
        sys.stdout.write("".join(f"{name}\0" for name in names))
        return 0
    if not sources:
        print("script-style: cannot scan: no Python or shell sources found", file=sys.stderr)
        return 1
    findings = []
    for relative, kind in sources:
        text = (root / relative).read_text(encoding="utf-8")
        findings.extend(check_file(relative, kind, text))
    for finding in findings:
        print(finding, file=sys.stderr)
    if findings:
        return 1
    print(f"script-style: ok ({len(sources)} files)")
    return 0


def list_sources(root):
    inside = subprocess.run(
        ["git", "-C", str(root), "rev-parse", "--show-toplevel"],
        capture_output=True,
        text=True,
    )
    if inside.returncode == 0 and Path(inside.stdout.strip()).resolve() == root.resolve():
        listed = subprocess.run(
            [
                "git",
                "-C",
                str(root),
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ],
            capture_output=True,
            check=True,
        )
        paths = [Path(name) for name in listed.stdout.decode().split("\0") if name]
        paths = [path for path in paths if (root / path).is_file()]
    else:
        paths = []
        for directory, subdirectories, files in os.walk(root):
            subdirectories[:] = sorted(name for name in subdirectories if name not in SKIP_DIRS)
            for name in sorted(files):
                paths.append((Path(directory) / name).relative_to(root))
    sources = []
    for path in sorted(paths):
        if path.as_posix().startswith(VENDORED):
            continue
        kind = source_kind(root / path)
        if kind:
            sources.append((path.as_posix(), kind))
    return sources


def source_kind(path):
    if path.suffix == ".py":
        return "python"
    if path.suffix == ".sh":
        return "shell"
    try:
        with path.open("rb") as handle:
            first = handle.readline(200).decode("utf-8", "replace")
    except OSError:
        return None
    if PYTHON_SHEBANG.match(first):
        return "python"
    if SHELL_SHEBANG.match(first):
        return "shell"
    return None


def check_file(relative, kind, text):
    lines = text.split("\n")
    shell_code, embedded = ([], []) if kind == "python" else scan_shell(lines)
    python_lines = {
        offset + number for offset, body in embedded for number in range(1, body.count("\n") + 2)
    }
    findings = [
        f"{relative}:{number}: script-style: STD-12 R5 limits a line to {WIDTH} characters, "
        f"found {len(line)}"
        for number, line in enumerate(lines, 1)
        if len(line) > WIDTH and not unbreakable(line, "python" if number in python_lines else kind)
    ]
    if kind == "python":
        findings.extend(check_python(relative, text, 0))
    else:
        findings.extend(check_shell(relative, lines, shell_code))
        for offset, body in embedded:
            findings.extend(check_python(relative, body, offset))
    return findings


def unbreakable(line, kind):
    stripped = line.strip()
    string_line = STRING_LINE if kind == "python" else SHELL_STRING_LINE
    return bool(string_line.match(stripped) or URL_COMMENT.match(stripped))


def check_python(relative, text, offset):
    try:
        tree = ast.parse(text)
    except SyntaxError as error:
        return [
            f"{relative}:{(error.lineno or 0) + offset}: script-style: cannot parse Python: {error.msg}"
        ]
    findings = [
        f"{relative}:{line + offset}: script-style: STD-12 R2 names a binding for what it holds, "
        f"not one letter: `{name}`"
        for line, name in sorted(one_letter_bindings(tree))
    ]
    lines = text.split("\n")
    findings.extend(
        f"{relative}:{line + offset}: script-style: STD-12 R4 needs a blank line before this {what}"
        for line, what in missing_blank_lines(tree.body, lines, top=True)
    )
    return findings


def one_letter_bindings(tree):
    found = set()

    def add(name, node):
        if len(name) == 1 and name.isalpha():
            found.add((node.lineno, name))

    for node in ast.walk(tree):
        if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store):
            add(node.id, node)
        elif isinstance(node, ast.arg):
            add(node.arg, node)
        elif isinstance(node, ast.ExceptHandler) and node.name:
            add(node.name, node)
        elif isinstance(node, (ast.MatchAs, ast.MatchStar)) and node.name:
            add(node.name, node)
        elif isinstance(node, ast.alias) and node.asname:
            add(node.asname, node)
        elif isinstance(node, ast.MatchMapping) and node.rest:
            add(node.rest, node)
    return found


def missing_blank_lines(body, lines, top):
    found = []
    for previous, current in zip(body, body[1:]):
        if needs_blank(previous, current, top) and not blank_between(previous, current, lines):
            found.append((first_line(current), describe(current)))
    for node in body:
        if isinstance(node, ast.ClassDef):
            found.extend(missing_blank_lines(node.body, lines, top=False))
    return found


def needs_blank(previous, current, top):
    items = (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)
    if isinstance(previous, items) or isinstance(current, items):
        return True
    if not top:
        return False
    if is_docstring(previous):
        return True
    imports = (ast.Import, ast.ImportFrom)
    return isinstance(previous, imports) and not isinstance(current, imports)


def is_docstring(node):
    return (
        isinstance(node, ast.Expr)
        and isinstance(node.value, ast.Constant)
        and isinstance(node.value.value, str)
    )


def first_line(node):
    decorators = getattr(node, "decorator_list", [])
    return min([node.lineno] + [decorator.lineno for decorator in decorators])


def blank_between(previous, current, lines):
    between = lines[previous.end_lineno : first_line(current) - 1]
    return any(not line.strip() for line in between)


def describe(node):
    if isinstance(node, ast.ClassDef):
        return "class"
    if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
        return "function"
    return "statement"


def check_shell(relative, lines, shell_code):
    findings = []
    code_lines = {number: code for number, code, _ in shell_code}
    code = "\n".join(code_lines.get(number, "") for number in range(1, len(lines) + 1))
    for position, name in shell_bindings(code):
        number = code.count("\n", 0, position) + 1
        findings.append(
            f"{relative}:{number}: script-style: STD-12 R2 names a binding for what it "
            f"holds, not one letter: `{name}`"
        )
    continued = False
    continued_command_has_arguments = False
    for number, code, opens_in_quote in shell_code:
        was_continued = continued
        continued = continues_line(code)
        if (
            not opens_in_quote
            and not (was_continued and continued_command_has_arguments)
            and SHELL_FUNCTION.match(code)
        ):
            above = number - 2
            while above >= 0 and lines[above].lstrip().startswith("#"):
                above -= 1
            if above >= 0 and lines[above].strip():
                findings.append(
                    f"{relative}:{number}: script-style: STD-12 R4 needs a blank line before "
                    "this function"
                )
        if continued:
            continued_command_has_arguments = continued_line_has_arguments(
                code, continued_command_has_arguments
            )
        else:
            continued_command_has_arguments = False
    return findings


def continues_line(code):
    """Report whether blanked shell code ends in an unescaped line continuation."""
    return (len(code) - len(code.rstrip("\\"))) % 2 == 1


def continued_line_has_arguments(code, previous):
    """Report whether a continued shell line leaves its command taking arguments."""
    continued_code = code.rstrip()[:-1].rstrip()
    if not continued_code:
        return previous
    return not ends_with_command_separator(continued_code)


def is_separator_char_escaped(text, pos):
    """Report whether `text[pos]` is escaped by an odd run of backslashes."""
    count = 0
    index = pos - 1
    while index >= 0 and text[index] == "\\":
        count += 1
        index -= 1
    return count % 2 == 1


def ends_with_command_separator(text):
    """Report whether blanked shell text ends with an unescaped separator."""
    for separator in ("&&", "||", "|&", ";", "&", "|"):
        if not text.endswith(separator):
            continue
        start = len(text) - len(separator)
        if any(is_separator_char_escaped(text, start + offset) for offset in range(len(separator))):
            continue
        if (
            separator[0] in "&|"
            and start > 0
            and text[start - 1] in "<>"
            and not is_separator_char_escaped(text, start - 1)
        ):
            continue
        return True
    return False


def shell_bindings(code):
    """Return offsets and names of one-letter bindings in blanked shell code."""
    found = []
    subcommands = []
    index = 0
    mode = "prefix"
    cases = []
    after_time = False

    expect_redir_target = False
    decl_double_dash = False
    read_double_dash = False
    read_expect_arg = None

    while index < len(code):
        char = code[index]
        if code.startswith("\\\n", index):
            index += 2
            continue
        if char in " \t":
            index += 1
            continue
        if char == "\n":
            index += 1
            after_time = False
            if mode not in ("case_word", "case_in", "test"):
                mode = "prefix"
            continue
        if cases and cases[-1] == "pattern":
            if char == ")":
                cases[-1] = "body"
                mode = "prefix"
                index += 1
            elif char in "(|":
                index += 1
            else:
                word, end = read_shell_word(code, index, subcommands)
                index = end if end > index else index + 1
                if word == "esac":
                    cases.pop()
                    mode = "other"
            continue
        if mode != "test" and code.startswith("((", index):
            index = find_closing_delimiter(code, index + 2, "(", "))")
            mode = "other"
            expect_redir_target = False
            continue
        if expect_redir_target:
            expect_redir_target = False
            index = consume_redirection_target(code, index, subcommands)
            continue
        redir = None
        if not (code.startswith("<(", index) or code.startswith(">(", index)):
            redir = SHELL_REDIRECTION.match(code, index)
        if redir:
            index = redir.end()
            if (
                index < len(code)
                and code[index] not in " \t;&|()"
                and not code.startswith("\\\n", index)
            ):
                index = consume_redirection_target(code, index, subcommands)
            else:
                expect_redir_target = True
            continue
        if mode == "test" and char in "&|()":
            index += separator_length(code, index)
            continue
        if char in ";&|()":
            length = separator_length(code, index)
            if (
                cases
                and cases[-1] == "body"
                and code[index : index + length] in (";;", ";&", ";;&")
            ):
                cases[-1] = "pattern"
            index += length
            mode = "prefix"
            after_time = False
            expect_redir_target = False
            continue
        start = index
        word, index = read_shell_word(
            code, index, subcommands, allow_leading_bang_extglob=(mode != "prefix")
        )
        if not word:
            index += 1
            continue

        if mode == "test":
            if word == "]]":
                mode = "other"
            continue
        if mode == "case_word":
            mode = "case_in"
            continue
        if mode == "case_in":
            if word == "in":
                cases[-1] = "pattern"
                mode = "prefix"
            continue
        if mode == "prefix":
            if word == "[[":
                mode = "test"
                continue
            if word == "case":
                cases.append("header")
                mode = "case_word"
                continue
            if word == "esac" and cases:
                cases.pop()
                mode = "other"
                continue
            if after_time and word in SHELL_TIME_OPTIONS:
                after_time = word != "--"
                continue
            after_time = word == "time"
            if word in SHELL_PREFIX_KEYWORDS:
                continue
            if word == "function":
                mode = "func_name"
                continue
            if word == "for":
                mode = "for_var"
                continue
            if word in SHELL_DECL_KEYWORDS:
                mode = "decl"
                decl_double_dash = False
                continue
            if word == "read":
                mode = "read"
                read_double_dash = False
                read_expect_arg = None
                continue
            assign = SHELL_ASSIGNMENT.match(word)
            if assign:
                record_if_one_letter(assign.group(1), found, start)
                continue
            mode = "other"
        elif mode == "func_name":
            mode = "prefix"
        elif mode == "for_var":
            match = SHELL_FOR_VAR.match(word)
            if match and next_token_starts_for_body(code, index):
                record_if_one_letter(match.group(1), found, start)
            mode = "other"
        elif mode == "decl":
            if not decl_double_dash and word == "--":
                decl_double_dash = True
                continue
            if not decl_double_dash and SHELL_DECL_FLAG.match(word):
                continue
            match = SHELL_DECL_IDENT.match(word)
            if match:
                record_if_one_letter(match.group(1), found, start)
        elif mode == "read":
            if read_expect_arg is not None:
                if read_expect_arg == "binding":
                    match = SHELL_READ_IDENT.match(word)
                    if match:
                        record_if_one_letter(match.group(1), found, start)
                read_expect_arg = None
                continue
            if not read_double_dash and word == "--":
                read_double_dash = True
                continue
            if not read_double_dash and word.startswith("-") and len(word) > 1:
                read_expect_arg = parse_read_flags(word[1:], found, start)
                continue
            match = SHELL_READ_IDENT.match(word)
            if match:
                record_if_one_letter(match.group(1), found, start)

    for offset, subcommand in subcommands:
        found.extend((offset + position, name) for position, name in shell_bindings(subcommand))
    return found


def record_if_one_letter(name, found, position):
    if len(name) == 1 and ("a" <= name <= "z" or "A" <= name <= "Z"):
        found.append((position, name))


def separator_length(code, index):
    if code.startswith(";;&", index):
        return 3
    for two_char in (";;", ";&", "&&", "||", "|&"):
        if code.startswith(two_char, index):
            return 2
    return 1


def next_token_starts_for_body(code, index):
    position = index
    while position < len(code):
        if code.startswith("\\\n", position):
            position += 2
        elif code[position] in " \t\n":
            position += 1
        else:
            break
    if position >= len(code):
        return False
    if code[position] == ";":
        return True
    word, _ = read_shell_word(code, position, [])
    return word in ("in", "do")


def parse_read_flags(flags, found, position):
    for offset, flag in enumerate(flags):
        if flag in "dinNptu":
            if offset + 1 == len(flags):
                return "skip"
            return None
        if flag == "a":
            if offset + 1 < len(flags):
                match = SHELL_READ_IDENT.match(flags[offset + 1 :])
                if match:
                    record_if_one_letter(match.group(1), found, position)
                return None
            return "binding"
    return None


def queue_substitution(code, index, subcommands):
    """Queue the body of a `$(...)`, `<(...)`, or `>(...)` substitution."""
    end = find_closing_delimiter(code, index + 2, "(", ")")
    tail = end - 1 if end > index + 2 and code[end - 1] == ")" else end
    if subcommands is not None:
        subcommands.append((index + 2, code[index + 2 : tail]))
    return end


def is_substitution_start(code, index):
    """Report whether `code` starts `$(`, `<(`, or `>(` (not `$((`) at `index`."""
    return code.startswith(("<(", ">("), index) or (
        code.startswith("$(", index) and not code.startswith("$((", index)
    )


def consume_shell_expansion(code, index, subcommands):
    """Advance past a quote, escape, expansion, or substitution at `index`."""
    char = code[index]
    if char == "\\":
        return index + 2
    if code.startswith("$'", index):
        return find_closing_quote(code, index + 2, "'")
    if char in ("'", '"'):
        return find_closing_quote(code, index + 1, char)
    if code.startswith("$((", index):
        return find_closing_delimiter(code, index + 3, "(", "))")
    if code.startswith(("<(", ">(", "$("), index):
        return queue_substitution(code, index, subcommands)
    if code.startswith("${", index):
        return find_closing_delimiter(code, index + 2, "{", "}")
    return None


def scan_parenthesized(code, start, subcommands):
    """Scan past a `(...)` array or extglob body while queuing nested substitutions."""
    depth = 1
    index = start
    while index < len(code):
        next_index = consume_shell_expansion(code, index, subcommands)
        if next_index is not None:
            index = next_index
            continue
        if code[index] == "(":
            depth += 1
        elif code[index] == ")":
            depth -= 1
            if depth == 0:
                return index + 1
        index += 1
    return len(code)


def consume_redirection_target(code, index, subcommands):
    if code.startswith(("<(", ">("), index):
        return queue_substitution(code, index, subcommands)
    _, next_index = read_shell_word(code, index, subcommands)
    return next_index


def read_shell_word(code, start, subcommands, allow_leading_bang_extglob=True):
    index = start
    parts = []
    chunk_start = start
    while index < len(code):
        if code.startswith("\\\n", index):
            parts.append(code[chunk_start:index])
            index += 2
            chunk_start = index
            continue
        if subcommands is None and index + 1 == len(code) and code[index] == "\\":
            parts.append(code[chunk_start:index])
            index += 1
            chunk_start = index
            break
        if subcommands is None and is_substitution_start(code, index):
            break
        if code.startswith(("<(", ">("), index):
            index = queue_substitution(code, index, subcommands)
            continue
        char = code[index]
        if char in " \t\n;&|()<>":
            break
        next_index = consume_shell_expansion(code, index, subcommands)
        if next_index is not None:
            index = next_index
            continue
        if char == "=" and index + 1 < len(code) and code[index + 1] == "(":
            if subcommands is None:
                index += 1
                break
            index = scan_parenthesized(code, index + 2, subcommands)
            continue
        if (
            char in "?*+@!"
            and index + 1 < len(code)
            and code[index + 1] == "("
            and (char != "!" or index > start or allow_leading_bang_extglob)
        ):
            index = scan_parenthesized(code, index + 2, subcommands)
            continue
        index += 1
    parts.append(code[chunk_start:index])
    return "".join(parts), index


def find_closing_quote(code, start, quote_char):
    index = start
    while index < len(code):
        if code[index] == "\\" and quote_char != "'":
            index += 2
            continue
        if code[index] == quote_char:
            return index + 1
        index += 1
    return len(code)


def find_closing_delimiter(code, start, open_char, close_seq):
    close_char = ")" if open_char == "(" else "}"
    depth = 1
    index = start
    while index < len(code):
        if code[index] == "\\":
            index += 2
            continue
        if code.startswith("$'", index):
            index = find_closing_quote(code, index + 2, "'")
            continue
        if code[index] in ("'", '"'):
            index = find_closing_quote(code, index + 1, code[index])
            continue
        if len(close_seq) == 2 and depth == 1 and code.startswith(close_seq, index):
            return index + 2
        if code[index] == open_char:
            depth += 1
        elif code[index] == close_char:
            depth -= 1
            if depth == 0 and len(close_seq) == 1:
                return index + 1
        index += 1
    return len(code)


def scan_shell(lines):
    """Read a shell script by line.

    Return each line outside a heredoc body as (number, code, opens_in_quote),
    where code has its quoted text blanked and its comment cut, and the body of
    each heredoc with a quoted delimiter that a `python` command reads as
    (offset, text).
    """
    shell_code = []
    embedded = []
    quote = None
    heredocs = []
    frames = [new_heredoc_frame()]
    start = 0
    for index, line in enumerate(lines):
        if heredocs:
            delimiter, strip_tabs, is_python = heredocs[0]
            if (line.lstrip("\t") if strip_tabs else line) == delimiter:
                if is_python:
                    body = lines[start:index]
                    if strip_tabs:
                        body = [body_line.lstrip("\t") for body_line in body]
                    embedded.append((start, "\n".join(body)))
                heredocs.pop(0)
                start = index + 1
            continue
        opens_in_quote = quote is not None
        code, quote = blank_shell_line(line, quote)
        shell_code.append((index + 1, code, opens_in_quote))
        heredocs = shell_heredocs(
            line,
            code,
            opens_in_quote,
            frames=frames,
            flush=quote is None and not continues_line(code),
        )
        start = index + 1
    return shell_code, embedded


def new_heredoc_frame():
    """Return parser state for a top-level shell stream or nested substitution."""
    return {
        "heredocs": [],
        "pending": [],
        "command": None,
        "mode": "prefix",
        "cases": [],
        "paren_depth": 0,
        "expect_redir_target": False,
        "after_time": False,
    }


def flush_heredoc_pending(frame):
    """Bind pending heredocs in `frame` to its current simple command."""
    command = frame["command"]
    is_python_command = bool(command and PYTHON_COMMAND.fullmatch(command))
    for delimiter, strip_tabs, allow_python in frame["pending"]:
        frame["heredocs"].append((delimiter, strip_tabs, allow_python and is_python_command))
    frame["pending"] = []
    frame["command"] = None
    frame["after_time"] = False
    frame["expect_redir_target"] = False


def shell_heredocs(line, code, opens_in_quote=False, frames=None, flush=True):
    """Collect heredocs consumed at this line in Bash body order."""
    if opens_in_quote:
        closing = next((index for index, char in enumerate(code) if char in "'\""), len(code))
        mask = " " * min(closing + 1, len(code))
        code = mask + code[closing + 1 :]
        line = mask + line[closing + 1 :]
    if frames is None:
        frames = [new_heredoc_frame()]
    index = 0
    while index < len(code):
        index = step_heredoc_frame(line, code, frames, index)
    if not flush:
        return []
    frame = frames[-1]
    flush_heredoc_pending(frame)
    heredocs = frame["heredocs"]
    frame["heredocs"] = []
    if frame["mode"] not in ("case_word", "case_in", "test"):
        frame["mode"] = "prefix"
    return heredocs


def step_heredoc_frame(line, code, frames, index):
    """Advance `frames` across one token in blanked shell `code`."""
    frame = frames[-1]
    char = code[index]
    if char in " \t":
        return index + 1
    if index + 1 == len(code) and char == "\\":
        return index + 1
    if frame["cases"] and frame["cases"][-1] == "pattern":
        return step_heredoc_case_pattern(code, frames, index)
    if frame["mode"] != "test" and code.startswith("((", index):
        frame["mode"] = "other"
        frame["expect_redir_target"] = False
        return find_closing_delimiter(code, index + 2, "(", "))")
    if frame["expect_redir_target"]:
        frame["expect_redir_target"] = False
        if code.startswith(("<(", ">("), index):
            frames.append(new_heredoc_frame())
            return index + 2
        _, end = read_shell_word(code, index, None)
        return end if end > index else index + 1
    if is_substitution_start(code, index):
        if (
            frame["command"] is None
            and frame["mode"] == "prefix"
            and (index == 0 or code[index - 1] in " \t;&|()")
        ):
            frame["command"] = "$()"
            frame["mode"] = "other"
        frames.append(new_heredoc_frame())
        return index + 2
    if frame["mode"] == "test" and char in "&|()":
        return index + separator_length(code, index)
    if char in ";&|":
        length = separator_length(code, index)
        if (
            frame["cases"]
            and frame["cases"][-1] == "body"
            and code[index : index + length] in (";;", ";&", ";;&")
        ):
            frame["cases"][-1] = "pattern"
        flush_heredoc_pending(frame)
        frame["mode"] = "prefix"
        return index + length
    if char == "(":
        frame["paren_depth"] += 1
        flush_heredoc_pending(frame)
        frame["mode"] = "prefix"
        return index + 1
    if char == ")":
        close_heredoc_paren(frames)
        return index + 1
    redir = SHELL_REDIRECTION.match(code, index)
    if redir:
        return consume_heredoc_redirection(line, code, frame, index, redir)
    word, end = read_shell_word(
        code, index, None, allow_leading_bang_extglob=(frame["command"] is not None)
    )
    if end == index:
        return index + 1
    update_heredoc_word_state(frame, word, is_substitution_start(code, end))
    return end


def step_heredoc_case_pattern(code, frames, index):
    """Advance `frames[-1]` through a `case` pattern list."""
    frame = frames[-1]
    char = code[index]
    if char == ")":
        frame["cases"][-1] = "body"
        frame["mode"] = "prefix"
        frame["command"] = None
        return index + 1
    if char in "(|":
        return index + 1
    if is_substitution_start(code, index):
        frames.append(new_heredoc_frame())
        return index + 2
    word, end = read_shell_word(code, index, None)
    if word == "esac":
        frame["cases"].pop()
        frame["mode"] = "other"
    return end if end > index else index + 1


def close_heredoc_paren(frames):
    """Close an inner grouping paren or pop a finished substitution frame."""
    frame = frames[-1]
    if frame["paren_depth"] > 0:
        frame["paren_depth"] -= 1
        flush_heredoc_pending(frame)
        frame["mode"] = "prefix"
    elif len(frames) > 1:
        child = frames.pop()
        flush_heredoc_pending(child)
        frames[-1]["heredocs"].extend(child["heredocs"])
        frames[-1]["expect_redir_target"] = False
    else:
        flush_heredoc_pending(frame)
        frame["mode"] = "prefix"


def consume_heredoc_redirection(line, code, frame, index, redir):
    """Record a heredoc redirection or flag the next word as a redirection target."""
    operator = index + len(redir.group()) - len(redir.group().lstrip("0123456789"))
    match = HEREDOC.match(line, operator)
    if match:
        is_stdin = line[index:operator] in ("", "0")
        strip_tabs = line[match.start() :].startswith("<<-")
        quoted_delim = bool(match.group(1))
        frame["pending"].append((match.group(2), strip_tabs, is_stdin and quoted_delim))
        return match.end()
    frame["expect_redir_target"] = True
    return redir.end()


def update_heredoc_word_state(frame, word, continues_into_sub):
    """Update command/keyword state in `frame` after reading `word`."""
    mode = frame["mode"]
    if mode == "test":
        if word == "]]":
            frame["mode"] = "other"
        return
    if mode == "case_word":
        frame["mode"] = "case_in"
        return
    if mode == "case_in":
        if word == "in":
            frame["cases"][-1] = "pattern"
            frame["mode"] = "prefix"
        return
    if mode == "func_name":
        frame["mode"] = "prefix"
        return
    if mode != "prefix":
        return
    if frame["after_time"] and word in SHELL_TIME_OPTIONS:
        frame["after_time"] = word != "--"
        return
    frame["after_time"] = word == "time"
    if word == "[[":
        frame["mode"] = "test"
    elif word == "case":
        frame["cases"].append("header")
        frame["mode"] = "case_word"
    elif word == "esac" and frame["cases"]:
        frame["cases"].pop()
        frame["mode"] = "other"
    elif word == "function":
        frame["mode"] = "func_name"
    elif word not in SHELL_PREFIX_KEYWORDS and not SHELL_ASSIGNMENT.match(word):
        frame["command"] = "$()" if continues_into_sub else word
        frame["mode"] = "other"


def blank_shell_line(line, quote):
    """Blank the quoted text of a shell line and cut its comment.

    `quote` is the quote the line opens inside (`'`, `"`, `$'` or None); the
    quote still open at its end is returned with the code, which keeps the
    line's length up to any comment.
    """
    code = []
    index = 0
    while index < len(line):
        char = line[index]
        if quote:
            closes = char == "'" if quote != '"' else char == '"'
            if char == "\\" and quote != "'":
                code.append("  "[: len(line[index : index + 2])])
                index += 2
                continue
            code.append(char if closes else " ")
            quote = None if closes else quote
        elif char == "\\":
            code.append(line[index : index + 2])
            index += 2
            continue
        elif char == "#" and (index == 0 or line[index - 1] in " \t;"):
            break
        elif line.startswith("$'", index):
            code.append("$'")
            quote = "$'"
            index += 2
            continue
        elif char in "'\"":
            code.append(char)
            quote = char
        else:
            code.append(char)
        index += 1
    return "".join(code), quote


if __name__ == "__main__":
    sys.exit(main())
