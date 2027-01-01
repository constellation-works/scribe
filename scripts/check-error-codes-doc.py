#!/usr/bin/env python3
"""scripts/check-error-codes-doc.py [root] — every stable error code has a
backticked token in the output contract.

The gate reads the `fn code(` match in these inherent impls:

- crates/scribe-store/src/error.rs: `Error::code`, `WriteRefusal::code`
- crates/scribe-store/src/contract/session.rs: `LinkError::code`
- crates/scribe-core/src/runtime/error.rs: `CommandError::code`
- crates/scribe/src/error.rs: `CliError::code`

Each body must be one `match`, and each of its arms one of:

- a snake_case string literal. The gate checks it: it must appear as its
  own backticked token inside `## Errors and exit codes` of
  docs/design/0-scribe/specs/output-contract.md.
- a `.code()` delegation. The gate does not follow it. A callee in the list
  above has its own literals checked; the codes of any other callee, such
  as the kit's `cw_base::Error`, are not checked.
- `code`, the stored code of a variant listed in `PASS_THROUGH`. The gate
  does not check these: the literal is set where the error is built, so
  whoever adds one adds it to the section by hand.

Any other arm fails the guard with its file and line, as does a missing
source, inherent impl, `fn code(` match, or that heading, so deleting the
block cannot turn it into a no-op. Codes that no listed `fn code(` returns,
and `as_str` and `Display` matches, are not checked.

`root` defaults to the repository. Tests point it at a temporary tree.
"""

from pathlib import Path
import re
import sys

SPEC = "docs/design/0-scribe/specs/output-contract.md"
SECTION_TITLE = "Errors and exit codes"
SOURCES = (
    ("crates/scribe-store/src/error.rs", ("Error", "WriteRefusal")),
    ("crates/scribe-store/src/contract/session.rs", ("LinkError",)),
    ("crates/scribe-core/src/runtime/error.rs", ("CommandError",)),
    ("crates/scribe/src/error.rs", ("CliError",)),
)
# The variants whose `fn code(` arm may return the code stored in them.
PASS_THROUGH = {
    "CommandError": ("SessionPassStep", "Update", "SignIn"),
    "CliError": ("TimerFailed", "SignInLeft"),
}
SNAKE = re.compile(r"[a-z][a-z0-9]*(_[a-z0-9]+)*")
NAME = r"[A-Za-z_][A-Za-z0-9_]*"
CALL = r"(?:\s*\(\s*\))?"
DELEGATION = re.compile(
    rf"{NAME}(?:\s*::\s*{NAME})*{CALL}(?:\s*\.\s*(?:{NAME}|[0-9]+){CALL})*\s*\.\s*code\s*\(\s*\)"
)
HEADING = re.compile(r"^(#{1,6})[ \t]+(.*?)[ \t]*#*[ \t]*$")
ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "\\": "\\", '"': '"', "0": "\0", "'": "'"}


def skip_trivia(text, index):
    """Return the index after comments and whitespace starting at `index`."""
    limit = len(text)
    while index < limit:
        if text.startswith("//", index):
            newline = text.find("\n", index)
            index = limit if newline < 0 else newline + 1
            continue
        if text.startswith("/*", index):
            end = text.find("*/", index + 2)
            index = limit if end < 0 else end + 2
            continue
        if text[index] in " \t\r\n":
            index += 1
            continue
        break
    return index


def skip_char_or_lifetime(text, index):
    """Consume a char literal or the quote of a lifetime starting at `index`."""
    limit = len(text)
    probe = index + 1
    if probe >= limit:
        return limit
    if text[probe] == "\\":
        probe += 2
        while probe < limit and text[probe] != "'":
            probe += 2 if text[probe] == "\\" else 1
        return min(limit, probe + 1)
    if probe + 1 < limit and text[probe + 1] == "'" and text[probe] != "\\":
        return probe + 2
    return index + 1


def skip_quoted(text, index):
    """Consume a normal `"` string starting at `index`."""
    cursor = index + 1
    limit = len(text)
    while cursor < limit:
        if text[cursor] == "\\":
            cursor += 2
            continue
        if text[cursor] == '"':
            return cursor + 1
        cursor += 1
    return limit


def skip_raw_string(text, index):
    """Consume a raw string whose `r` is at `index`, or return `index`."""
    hashes = 0
    probe = index + 1
    limit = len(text)
    while probe < limit and text[probe] == "#":
        hashes += 1
        probe += 1
    if probe >= limit or text[probe] != '"':
        return index
    closer = '"' + ("#" * hashes)
    end = text.find(closer, probe + 1)
    if end < 0:
        return limit
    return end + len(closer)


def skip_literal(text, index):
    """Consume one string, byte string, or char starting at `index`."""
    if index >= len(text):
        return index
    cursor = index
    if text[cursor] in "bc" and cursor + 1 < len(text) and text[cursor + 1] in "'\"r":
        cursor += 1
    if text.startswith("r", cursor):
        raw_end = skip_raw_string(text, cursor)
        if raw_end != cursor:
            return raw_end
    if cursor < len(text) and text[cursor] == '"':
        return skip_quoted(text, cursor)
    if cursor < len(text) and text[cursor] == "'":
        return skip_char_or_lifetime(text, cursor)
    return index


def read_ident(text, index):
    """Return `(name, end)` when an identifier starts at `index`."""
    if index >= len(text) or not (text[index].isalpha() or text[index] == "_"):
        return None
    end = index + 1
    while end < len(text) and (text[end].isalnum() or text[end] == "_"):
        end += 1
    return text[index:end], end


def matching_delimiter(text, open_index, open_char, close_char):
    """Return the index of the delimiter matching `text[open_index]`."""
    depth = 0
    index = open_index
    limit = len(text)
    while index < limit:
        if text.startswith("//", index) or text.startswith("/*", index):
            index = skip_trivia(text, index)
            continue
        literal_end = skip_literal(text, index)
        if literal_end != index:
            index = literal_end
            continue
        char = text[index]
        if char == open_char:
            depth += 1
        elif char == close_char:
            depth -= 1
            if depth == 0:
                return index
        index += 1
    return None


def find_inherent_impl(text, type_name, start):
    """Return the `{` index of the next inherent `impl TypeName` at or after `start`."""
    index = start
    limit = len(text)
    while index < limit:
        index = skip_trivia(text, index)
        if index >= limit:
            return None
        literal_end = skip_literal(text, index)
        if literal_end != index:
            index = literal_end
            continue
        ident = read_ident(text, index)
        if ident is None or ident[0] != "impl":
            index += 1
            continue
        after_impl = skip_trivia(text, ident[1])
        name = read_ident(text, after_impl)
        if name is not None and name[0] == type_name:
            brace = skip_trivia(text, name[1])
            if brace < limit and text[brace] == "{":
                return brace
        index = ident[1]
    return None


def find_fn_code(text, start, end):
    """Return `(open_brace, close_brace)` of `fn code(` inside `[start, end)`."""
    index = start
    while index < end:
        index = skip_trivia(text, index)
        if index >= end:
            return None
        literal_end = skip_literal(text, index)
        if literal_end != index:
            index = literal_end
            continue
        ident = read_ident(text, index)
        if ident is None or ident[0] != "fn" or ident[1] > end:
            index = ident[1] if ident is not None else index + 1
            continue
        after_fn = skip_trivia(text, ident[1])
        name = read_ident(text, after_fn)
        if name is None or name[0] != "code" or name[1] > end:
            index = ident[1]
            continue
        paren = skip_trivia(text, name[1])
        if paren >= end or text[paren] != "(":
            index = ident[1]
            continue
        close_paren = matching_delimiter(text, paren, "(", ")")
        if close_paren is None or close_paren >= end:
            return None
        brace = function_body_brace(text, close_paren + 1, end)
        if brace is None:
            return None
        close_brace = matching_delimiter(text, brace, "{", "}")
        if close_brace is None or close_brace > end:
            return None
        return brace, close_brace
    return None


def function_body_brace(text, index, end):
    """Return the `{` that opens a function body after its parameter list.

    The return type (`-> &'static str`) sits between the parameter list and
    the body. A `;` before any brace is a declaration without a body.
    """
    paren_depth = 0
    brace_depth = 0
    while index < end:
        index = skip_trivia(text, index)
        if index >= end:
            return None
        literal_end = skip_literal(text, index)
        if literal_end != index:
            index = literal_end
            continue
        char = text[index]
        if char == "(":
            paren_depth += 1
        elif char == ")":
            paren_depth = max(0, paren_depth - 1)
        elif char == "{":
            if paren_depth == 0 and brace_depth == 0:
                return index
            brace_depth += 1
        elif char == "}":
            if brace_depth == 0:
                return None
            brace_depth -= 1
        elif char == ";" and paren_depth == 0 and brace_depth == 0:
            return None
        index += 1
    return None


def decode_string(text, index):
    """Return `(value, end)` for a normal string at `index`, or `(None, end)`."""
    cursor = index + 1
    chars = []
    limit = len(text)
    while cursor < limit:
        char = text[cursor]
        if char == "\\":
            if cursor + 1 >= limit:
                return None, limit
            chars.append(ESCAPES.get(text[cursor + 1], "\\" + text[cursor + 1]))
            cursor += 2
            continue
        if char == '"':
            return "".join(chars), cursor + 1
        if char == "\n":
            return None, cursor
        chars.append(char)
        cursor += 1
    return None, limit


def find_at_depth_zero(text, index, end, token):
    """Return where `token` starts outside brackets in `[index, end)`, or `end`."""
    depth = 0
    while index < end:
        if text.startswith("//", index) or text.startswith("/*", index):
            index = skip_trivia(text, index)
            continue
        literal_end = skip_literal(text, index)
        if literal_end != index:
            index = literal_end
            continue
        ident = read_ident(text, index)
        if ident is not None:
            index = ident[1]
            continue
        if depth == 0 and text.startswith(token, index):
            return index
        if text[index] in "([{":
            depth += 1
        elif text[index] in ")]}":
            depth -= 1
        index += 1
    return end


def without_comments(text):
    """Return `text` with each comment replaced by a space."""
    kept = []
    index = 0
    while index < len(text):
        if text.startswith("//", index) or text.startswith("/*", index):
            index = skip_trivia(text, index)
            kept.append(" ")
            continue
        end = skip_literal(text, index)
        if end == index:
            ident = read_ident(text, index)
            end = ident[1] if ident is not None else index + 1
        kept.append(text[index:end])
        index = end
    return "".join(kept).strip()


def match_arms(text, open_brace, close_brace):
    """Yield `(pattern, expression, offset)` for each arm of a match block.

    `offset` is where the expression starts. Text with no `=>` is yielded
    with a `None` pattern, so that it is reported rather than skipped.
    """
    index = skip_trivia(text, open_brace + 1)
    while index < close_brace:
        arrow = find_at_depth_zero(text, index, close_brace, "=>")
        if arrow >= close_brace:
            yield None, without_comments(text[index:close_brace]), index
            return
        start = skip_trivia(text, arrow + 2)
        closed = None
        if text.startswith("{", start):
            closed = matching_delimiter(text, start, "{", "}")
        if closed is None:
            end = find_at_depth_zero(text, start, close_brace, ",")
        else:
            end = closed + 1
        yield without_comments(text[index:arrow]), without_comments(text[start:end]), start
        index = skip_trivia(text, end)
        if text.startswith(",", index):
            index = skip_trivia(text, index + 1)


def passes_stored_code(type_name, pattern):
    """Whether every alternative of `pattern` is a listed pass-through variant."""
    listed = PASS_THROUGH.get(type_name, ())
    for alternative in pattern.split("|"):
        variant = re.match(rf"\s*(?:Self|{type_name})\s*::\s*({NAME})", alternative)
        if variant is None or variant.group(1) not in listed:
            return False
    return True


def read_arm(type_name, pattern, expression):
    """Return `(code, problem)` for one arm. Both are None for an accepted arm
    that holds no literal."""
    if pattern is not None:
        if expression.startswith('"'):
            value, end = decode_string(expression, 0)
            if value is None:
                return None, "has a malformed string"
            if end == len(expression):
                if SNAKE.fullmatch(value):
                    return value, None
                return None, f"returned string {value!r} is not snake_case"
        elif DELEGATION.fullmatch(expression):
            return None, None
        elif expression == "code" and passes_stored_code(type_name, pattern):
            return None, None
    shown = " ".join(expression.split())
    if len(shown) > 60:
        shown = shown[:57] + "..."
    return None, (
        f"has an arm the gate cannot read: `{shown}` is not a string literal, "
        "a `.code()` delegation or a listed pass-through"
    )


def codes_in_function(text, type_name, open_brace, close_brace):
    """Return `(codes, saw_match, problems)` from one `fn code(` body.

    `codes` is a list of `(literal, line)` for the arms that return one.
    `saw_match` is False unless the body is exactly one `match` block.
    """
    codes = []
    problems = []
    keyword = read_ident(text, skip_trivia(text, open_brace + 1))
    if keyword is None or keyword[0] != "match":
        return codes, False, problems
    match_open = find_at_depth_zero(text, keyword[1], close_brace, "{")
    if match_open >= close_brace:
        return codes, False, problems
    match_close = matching_delimiter(text, match_open, "{", "}")
    if match_close is None or skip_trivia(text, match_close + 1) != close_brace:
        return codes, False, problems
    for pattern, expression, offset in match_arms(text, match_open, match_close):
        line = text.count("\n", 0, offset) + 1
        code, problem = read_arm(type_name, pattern, expression)
        if problem is not None:
            problems.append((line, problem))
        elif code is not None:
            codes.append((code, line))
    return codes, True, problems


def locate_fn_code(text, type_name):
    """Return the brace pair of `TypeName`'s inherent `fn code(`, or None."""
    search = 0
    while search < len(text):
        open_impl = find_inherent_impl(text, type_name, search)
        if open_impl is None:
            return None
        close_impl = matching_delimiter(text, open_impl, "{", "}")
        if close_impl is None:
            return None
        body = find_fn_code(text, open_impl + 1, close_impl)
        if body is not None:
            return body
        search = close_impl + 1
    return None


def section_body(text):
    """Return the body under `## Errors and exit codes`, or None when absent."""
    lines = text.splitlines(keepends=True)
    start = None
    for number, line in enumerate(lines):
        match = HEADING.match(line.rstrip("\r\n"))
        if match is None:
            continue
        level = len(match.group(1))
        title = match.group(2).strip()
        if start is None:
            if level == 2 and title == SECTION_TITLE:
                start = number + 1
            continue
        if level <= 2:
            return "".join(lines[start:number])
    if start is None:
        return None
    return "".join(lines[start:])


def backticked_tokens(section):
    """Return snake_case tokens that are an entire inline code span."""
    kept = []
    fenced = False
    for line in section.splitlines():
        if line.lstrip().startswith("```"):
            fenced = not fenced
            continue
        if not fenced:
            kept.append(line)
    tokens = set()
    for match in re.finditer(r"`([^`\n]*)`", "\n".join(kept)):
        token = match.group(1).strip()
        if SNAKE.fullmatch(token):
            tokens.add(token)
    return tokens


def extract_file(text, relative, type_names):
    """Return `(found, errors)` for every expected type in one source file."""
    found = []
    errors = []
    for type_name in type_names:
        located = locate_fn_code(text, type_name)
        if located is None:
            errors.append(f"{relative}: no inherent `impl {type_name}` with a `fn code(` block")
            continue
        codes, saw_match, problems = codes_in_function(text, type_name, *located)
        if not saw_match:
            line = text.count("\n", 0, located[0]) + 1
            errors.append(
                f"{relative}:{line}: `{type_name}::code` body is not a single `match` block"
            )
        for line, problem in problems:
            errors.append(f"{relative}:{line}: `{type_name}::code` {problem}")
        for code, line in codes:
            found.append((code, relative, line))
    return found, errors


def check(root):
    """Return the problems under `root`. An empty list means the contract holds."""
    errors = []
    found = []
    for relative, type_names in SOURCES:
        path = root / relative
        try:
            text = path.read_text(encoding="utf-8")
        except OSError as err:
            errors.append(f"error-codes-doc: cannot read {relative}: {err}")
            continue
        file_codes, file_errors = extract_file(text, relative, type_names)
        found.extend(file_codes)
        errors.extend(file_errors)
    if not found and not errors:
        errors.append("error-codes-doc: extracted no stable codes; the guard would check nothing")
    try:
        spec = (root / SPEC).read_text(encoding="utf-8")
    except OSError as err:
        errors.append(f"error-codes-doc: cannot read {SPEC}: {err}")
        return errors
    section = section_body(spec)
    if section is None:
        errors.append(f"{SPEC}: no `## {SECTION_TITLE}` section; the guard would check nothing")
        return errors
    if not found:
        return errors
    tokens = backticked_tokens(section)
    seen = set()
    for code, relative, line in found:
        if code in seen:
            continue
        seen.add(code)
        if code not in tokens:
            errors.append(
                f"{SPEC}: `{code}` from {relative}:{line} is missing from `## {SECTION_TITLE}`"
            )
    return errors


def main():
    """Check the repository, or the tree passed as the only argument."""
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent
    errors = check(root)
    if errors:
        print("\n".join(errors), file=sys.stderr)
        print(f"error-codes-doc: {len(errors)} problem(s)", file=sys.stderr)
        return 1
    # Re-read is unnecessary: `check` already proved every code is present.
    # Count the distinct codes by running the same extraction for the summary.
    found = []
    for relative, type_names in SOURCES:
        text = (root / relative).read_text(encoding="utf-8")
        file_codes, _file_errors = extract_file(text, relative, type_names)
        found.extend(code for code, _relative, _line in file_codes)
    print(f"error-codes-doc: ok ({len(set(found))} codes)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
