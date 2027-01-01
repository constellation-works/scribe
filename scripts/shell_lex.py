"""Shell lexer, binding scanner, and heredoc parser for scripts/check-script-style.py.

Splits the Bash grammar and STD-12 R2/R4 shell checks out of the CLI entrypoint
so shell scanning changes stay isolated from discovery, width, and Python AST
checks. Functions keep callers before callees (STD-12 R25).
"""

import re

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
    state = new_shell_state()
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
            reset_shell_line_mode(state)
            continue
        if state["cases"] and state["cases"][-1] == "pattern":
            index, _closed = step_shell_case_pattern(state, code, index, subcommands)
            continue
        arith_end = skip_shell_arithmetic(state, code, index)
        if arith_end is not None:
            index = arith_end
            continue
        if state["expect_redir_target"]:
            state["expect_redir_target"] = False
            index = consume_redirection_target(code, index, subcommands)
            continue
        redir = None
        if not code.startswith(("<(", ">("), index):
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
                state["expect_redir_target"] = True
            continue
        if char in ";&|()":
            index = step_shell_separator(state, code, index)
            continue
        start = index
        word, index = read_shell_word(
            code, index, subcommands, allow_leading_bang_extglob=(state["mode"] != "prefix")
        )
        if not word:
            index += 1
            continue
        if step_shell_word_state(state, word):
            continue
        mode = state["mode"]
        if mode == "prefix":
            if word == "for":
                state["mode"] = "for_var"
            elif word in SHELL_DECL_KEYWORDS:
                state["mode"] = "decl"
                decl_double_dash = False
            elif word == "read":
                state["mode"] = "read"
                read_double_dash = False
                read_expect_arg = None
            else:
                assign = SHELL_ASSIGNMENT.match(word)
                if assign:
                    record_if_one_letter(assign.group(1), found, start)
                else:
                    state["mode"] = "other"
        elif mode == "for_var":
            match = SHELL_FOR_VAR.match(word)
            if match and next_token_starts_for_body(code, index):
                record_if_one_letter(match.group(1), found, start)
            state["mode"] = "other"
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


def new_shell_state():
    """Return shared command-stream grammar state for shell scanning."""
    return {
        "mode": "prefix",
        "cases": [],
        "expect_redir_target": False,
        "after_time": False,
    }


def reset_shell_line_mode(state):
    """Reset `state` at a newline or flush outside multi-line headers."""
    state["after_time"] = False
    if state["mode"] not in ("case_word", "case_in", "test"):
        state["mode"] = "prefix"


def step_shell_case_pattern(state, code, index, subcommands):
    """Advance `state` through a `case` pattern list, returning `(index, closed)`."""
    char = code[index]
    if char == ")":
        state["cases"][-1] = "body"
        state["mode"] = "prefix"
        return index + 1, True
    if char in "(|":
        return index + 1, False
    word, end = read_shell_word(code, index, subcommands)
    if word == "esac":
        state["cases"].pop()
        state["mode"] = "other"
    return (end if end > index else index + 1), False


def skip_shell_arithmetic(state, code, index):
    """Skip a `((...))` arithmetic command outside `test` mode, or return None."""
    if state["mode"] != "test" and code.startswith("((", index):
        state["mode"] = "other"
        state["expect_redir_target"] = False
        return find_closing_delimiter(code, index + 2, "(", "))")
    return None


def step_shell_separator(state, code, index):
    """Advance past a `test`-mode operator or a command/case-arm separator."""
    length = separator_length(code, index)
    if state["mode"] == "test" and code[index] in "&|()":
        return index + length
    if (
        state["cases"]
        and state["cases"][-1] == "body"
        and code[index : index + length] in (";;", ";&", ";;&")
    ):
        state["cases"][-1] = "pattern"
    state["mode"] = "prefix"
    state["after_time"] = False
    state["expect_redir_target"] = False
    return index + length


def step_shell_word_state(state, word):
    """Apply shared grammar transitions for `word`; return False if caller handles it."""
    mode = state["mode"]
    if mode == "test":
        if word == "]]":
            state["mode"] = "other"
        return True
    if mode == "case_word":
        state["mode"] = "case_in"
        return True
    if mode == "case_in":
        if word == "in":
            state["cases"][-1] = "pattern"
            state["mode"] = "prefix"
        return True
    if mode == "func_name":
        state["mode"] = "prefix"
        return True
    if mode != "prefix":
        return False
    if state["after_time"] and word in SHELL_TIME_OPTIONS:
        state["after_time"] = word != "--"
        return True
    state["after_time"] = word == "time"
    if word == "[[":
        state["mode"] = "test"
    elif word == "case":
        state["cases"].append("header")
        state["mode"] = "case_word"
    elif word == "esac" and state["cases"]:
        state["cases"].pop()
        state["mode"] = "other"
    elif word == "function":
        state["mode"] = "func_name"
    elif word not in SHELL_PREFIX_KEYWORDS:
        return False
    return True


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
        **new_shell_state(),
        "heredocs": [],
        "pending": [],
        "command": None,
        "paren_depth": 0,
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
    reset_shell_line_mode(frame)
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
        if is_substitution_start(code, index):
            frames.append(new_heredoc_frame())
            return index + 2
        next_index, closed = step_shell_case_pattern(frame, code, index, None)
        if closed:
            frame["command"] = None
        return next_index
    arith_end = skip_shell_arithmetic(frame, code, index)
    if arith_end is not None:
        return arith_end
    if frame["expect_redir_target"]:
        frame["expect_redir_target"] = False
        if is_substitution_start(code, index):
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
        return step_shell_separator(frame, code, index)
    if char in ";&|":
        next_index = step_shell_separator(frame, code, index)
        flush_heredoc_pending(frame)
        return next_index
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
        return consume_heredoc_redirection(line, frame, index, redir)
    word, end = read_shell_word(
        code, index, None, allow_leading_bang_extglob=(frame["command"] is not None)
    )
    if end == index:
        return index + 1
    if not step_shell_word_state(frame, word):
        if frame["mode"] == "prefix" and not SHELL_ASSIGNMENT.match(word):
            frame["command"] = "$()" if is_substitution_start(code, end) else word
            frame["mode"] = "other"
    return end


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


def consume_heredoc_redirection(line, frame, index, redir):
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
