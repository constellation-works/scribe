"""Exercise the prose selector and workflow selection under STD-04 v8 scarce-runner policy."""

import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

SELECTOR = Path(__file__).with_name("ci_docs.py").resolve()
WORKFLOW = Path(__file__).with_name("workflows").joinpath("ci.yml").resolve()
STATUS_FUNCTIONS = frozenset({"always", "success", "failure", "cancelled"})
TOKEN_RE = re.compile(
    r"""
    \s*(?:
        (?P<op>&&|\|\||==|!=|[!(),])
        | '(?P<str>(?:[^']|'')*)'
        | (?P<ident>[A-Za-z_*][A-Za-z0-9_.*-]*)
    )
    """,
    re.VERBOSE,
)


def run(*args):
    return subprocess.check_output(args, timeout=15, text=True).strip()


def commit():
    run("git", "add", "-A")
    run(
        "git",
        "-c",
        "user.name=ci",
        "-c",
        "user.email=ci@example.invalid",
        "commit",
        "-qm",
        "fixture",
    )
    return run("git", "rev-parse", "HEAD")


def check(expected, base, event="pull_request", covered=""):
    output = Path("../output")
    output.write_text("")
    os.environ.update(
        BASE=base, GITHUB_EVENT_NAME=event, COVERED=covered, GITHUB_OUTPUT=str(output)
    )
    run(sys.executable, "-I", str(SELECTOR))
    line = output.read_text().strip()
    if line not in ("docs=true", "docs=false"):
        raise AssertionError(("non-boolean docs output", event, base, covered, line))
    if line != f"docs={str(expected).lower()}":
        raise AssertionError((event, base, covered, expected, line))
    return line.removeprefix("docs=")


def strip_yaml_comment(value):
    quote = None
    index = 0
    while index < len(value):
        char = value[index]
        if quote is not None:
            if char == quote:
                if quote == "'" and index + 1 < len(value) and value[index + 1] == "'":
                    index += 2
                    continue
                quote = None
        elif char in ("'", '"'):
            quote = char
        elif char == "#" and (index == 0 or value[index - 1].isspace()):
            return value[:index].rstrip()
        index += 1
    return value.rstrip()


def unquote_yaml(value):
    value = value.strip()
    if len(value) >= 2 and value[0] == "'" and value[-1] == "'":
        return value[1:-1].replace("''", "'")
    if len(value) >= 2 and value[0] == '"' and value[-1] == '"':
        return value[1:-1]
    return value


def fold_block(block_lines, style):
    if not block_lines:
        return ""
    min_indent = min(len(line) - len(line.lstrip(" ")) for line in block_lines if line.strip())
    stripped = [line[min_indent:] if len(line) >= min_indent else "" for line in block_lines]
    if style.startswith(">"):
        return " ".join(part.strip() for part in stripped if part.strip())
    return "\n".join(stripped)


def parse_mapping(lines, indent):
    mapping = {}
    anchors = {}
    index = 0
    while index < len(lines):
        line = lines[index]
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            index += 1
            continue
        cur_indent = len(line) - len(line.lstrip(" "))
        if cur_indent < indent:
            break
        if cur_indent > indent:
            raise AssertionError(f"unexpected indent {cur_indent} (expected {indent}): {line!r}")
        match = re.match(r"^([A-Za-z0-9_-]+):(?:\s*(.*))?$", stripped)
        if not match:
            raise AssertionError(f"unreadable mapping line: {line!r}")
        key = match.group(1)
        rest = strip_yaml_comment(match.group(2) or "")
        if key in mapping:
            raise AssertionError(f"duplicate YAML key {key!r}")
        anchor_match = re.fullmatch(r"&([A-Za-z0-9_-]+)", rest)
        anchor_name = None
        if anchor_match:
            anchor_name = anchor_match.group(1)
            rest = ""
        index += 1
        child_lines = []
        while index < len(lines):
            next_line = lines[index]
            next_stripped = next_line.strip()
            if not next_stripped:
                child_lines.append("")
                index += 1
                continue
            next_indent = len(next_line) - len(next_line.lstrip(" "))
            if next_indent <= indent:
                break
            child_lines.append(next_line)
            index += 1
        while child_lines and not child_lines[-1].strip():
            child_lines.pop()
        if rest in (">", ">-", "|", "|-"):
            mapping[key] = fold_block(child_lines, rest)
        elif rest:
            mapping[key] = unquote_yaml(rest)
        elif not child_lines:
            mapping[key] = {}
        else:
            first = next(item for item in child_lines if item.strip())
            first_indent = len(first) - len(first.lstrip(" "))
            if first.lstrip().startswith("- "):
                mapping[key] = child_lines
            else:
                mapping[key] = parse_mapping(child_lines, first_indent)
        if anchor_name is not None:
            anchors[key] = anchor_name
    if anchors:
        mapping["_anchors"] = anchors
    return mapping


def parse_steps(step_lines):
    steps = []
    if not step_lines:
        return steps
    base_indent = len(step_lines[0]) - len(step_lines[0].lstrip(" "))
    prefix = " " * base_indent + "- "
    chunks = []
    for line in step_lines:
        if line.startswith(prefix):
            chunks.append([" " * (base_indent + 2) + line[len(prefix) :]])
        elif chunks:
            chunks[-1].append(line)
        elif line.strip() and not line.strip().startswith("#"):
            raise AssertionError(f"unreadable step line: {line!r}")
    for chunk in chunks:
        steps.append(parse_mapping(chunk, base_indent + 2))
    return steps


def parse_workflow(text):
    raw = parse_mapping(text.splitlines(), 0)
    step_anchors = {}
    for job in raw["jobs"].values():
        raw_steps = job.get("steps")
        anchor = job.pop("_anchors", {}).get("steps")
        if isinstance(raw_steps, list):
            parsed = parse_steps(raw_steps)
            job["steps"] = parsed
            job["steps_anchor"] = anchor
            if anchor:
                step_anchors[anchor] = parsed
    for job in raw["jobs"].values():
        raw_steps = job.get("steps")
        if isinstance(raw_steps, str) and raw_steps.startswith("*"):
            alias = raw_steps[1:]
            if alias not in step_anchors:
                raise AssertionError(f"unknown YAML alias {raw_steps!r}")
            job["steps"] = step_anchors[alias]
            job["steps_alias"] = alias
        elif isinstance(raw_steps, str):
            raise AssertionError(f"unexpected steps value {raw_steps!r}")
    return raw


def tokenize_expr(expr):
    expr = expr.strip()
    if expr.startswith("${{") and expr.endswith("}}"):
        expr = expr[3:-2].strip()
    tokens = []
    pos = 0
    while pos < len(expr):
        if expr[pos:].isspace():
            break
        match = TOKEN_RE.match(expr, pos)
        if not match:
            raise AssertionError(f"unsupported expression syntax at {expr[pos:]!r} in {expr!r}")
        if match.group("op"):
            tokens.append(("OP", match.group("op")))
        elif match.group("str") is not None:
            tokens.append(("STR", match.group("str").replace("''", "'")))
        else:
            tokens.append(("IDENT", match.group("ident")))
        pos = match.end()
    return tokens


def lookup_path(path, context):
    parts = path.split(".")
    root = parts[0]
    if root not in context:
        raise AssertionError(f"unknown expression root {root!r} in {path!r}")
    values = [context[root]]
    for part in parts[1:]:
        next_values = []
        if part == "*":
            for value in values:
                if isinstance(value, list):
                    next_values.extend(value)
        else:
            for value in values:
                if isinstance(value, dict) and part in value:
                    next_values.append(value[part])
        values = next_values
    if "*" in parts:
        return values
    if not values:
        return ""
    return values[0]


def gha_truthy(value):
    if isinstance(value, bool):
        return value
    if value is None:
        return False
    return value != ""


def gha_equal(left, right):
    if left is None:
        left = ""
    if right is None:
        right = ""
    if isinstance(left, str) and isinstance(right, str):
        return left.lower() == right.lower()
    return left == right


def eval_expr(expr, context):
    tokens = tokenize_expr(expr)
    pos = [0]
    saw_status_fn = [False]

    def peek():
        return tokens[pos[0]] if pos[0] < len(tokens) else None

    def consume(expected=None):
        token = peek()
        if token is None:
            raise AssertionError(f"unexpected end of expression {expr!r}")
        if expected is not None and token != expected:
            raise AssertionError(f"expected {expected!r}, got {token!r} in {expr!r}")
        pos[0] += 1
        return token

    def parse_or():
        value = parse_and()
        while peek() == ("OP", "||"):
            consume()
            right = parse_and()
            value = value if gha_truthy(value) else right
        return value

    def parse_and():
        value = parse_cmp()
        while peek() == ("OP", "&&"):
            consume()
            right = parse_cmp()
            value = right if gha_truthy(value) else value
        return value

    def parse_cmp():
        value = parse_unary()
        token = peek()
        if token in (("OP", "=="), ("OP", "!=")):
            consume()
            right = parse_unary()
            equal = gha_equal(value, right)
            return equal if token[1] == "==" else not equal
        return value

    def parse_unary():
        if peek() == ("OP", "!"):
            consume()
            return not gha_truthy(parse_unary())
        return parse_primary()

    def parse_primary():
        token = peek()
        if token is None:
            raise AssertionError(f"unexpected end of expression {expr!r}")
        if token == ("OP", "("):
            consume()
            value = parse_or()
            consume(("OP", ")"))
            return value
        if token[0] == "STR":
            consume()
            return token[1]
        if token[0] == "IDENT":
            name = consume()[1]
            if peek() == ("OP", "("):
                consume()
                args = []
                if peek() != ("OP", ")"):
                    args.append(parse_or())
                    while peek() == ("OP", ","):
                        consume()
                        args.append(parse_or())
                consume(("OP", ")"))
                return call_fn(name, args)
            if name == "true":
                return True
            if name == "false":
                return False
            return lookup_path(name, context)
        raise AssertionError(f"unexpected token {token!r} in {expr!r}")

    def call_fn(name, args):
        if name in STATUS_FUNCTIONS:
            saw_status_fn[0] = True
            if args:
                raise AssertionError(f"{name}() takes no arguments")
            if name == "always":
                return True
            if name == "cancelled":
                return bool(context["status"]["cancelled"])
            if name == "success":
                return bool(context["status"]["success"])
            return not bool(context["status"]["success"])
        if name == "contains":
            if len(args) != 2:
                raise AssertionError("contains() requires two arguments")
            haystack, needle = args
            needle_str = str(needle).lower()
            if isinstance(haystack, list):
                return any(str(item).lower() == needle_str for item in haystack)
            return needle_str in str(haystack).lower()
        raise AssertionError(f"unsupported function {name!r} in {expr!r}")

    result = parse_or()
    if pos[0] != len(tokens):
        raise AssertionError(f"trailing tokens {tokens[pos[0] :]!r} in {expr!r}")
    return gha_truthy(result), saw_status_fn[0]


def eval_job_if(expr, context, needs_results):
    result, has_status_fn = eval_expr(expr, context)
    if has_status_fn:
        return result
    if not context["status"]["success"]:
        return False
    if any(value != "success" for value in needs_results.values()):
        return False
    return result


def parse_inline_list(value):
    match = re.fullmatch(r"\[(.*)\]", value.strip())
    if not match:
        raise AssertionError(f"expected inline YAML list, got {value!r}")
    return [unquote_yaml(part) for part in match.group(1).split(",") if part.strip()]


def parse_inline_mapping(value):
    if isinstance(value, dict):
        return value
    if not isinstance(value, str) or not re.fullmatch(r"\{(.*)\}", value.strip()):
        raise AssertionError(f"expected YAML mapping, got {value!r}")
    match = re.fullmatch(r"\{(.*)\}", value.strip())
    inner = match.group(1).strip()
    key_match = re.fullmatch(r"([A-Za-z0-9_-]+):\s*(.*)", inner)
    if not key_match:
        raise AssertionError(f"unsupported inline YAML mapping: {value!r}")
    return {key_match.group(1): key_match.group(2).strip()}


def exercise_workflow(real_outputs):
    workflow = parse_workflow(WORKFLOW.read_text(encoding="utf-8"))
    triggers = workflow["on"]
    push_cfg = parse_inline_mapping(triggers["push"])
    push_branches = set(parse_inline_list(push_cfg["branches"]))
    pr_types = set(parse_inline_list(triggers["pull_request"]["types"]))
    assert {"main", "agent-main"} <= push_branches, push_branches
    assert {"opened", "synchronize", "reopened", "closed"} <= pr_types, pr_types
    assert "workflow_dispatch" in triggers, triggers

    jobs = workflow["jobs"]
    changes = jobs["changes"]
    linux = jobs["linux"]
    macos = jobs["macos"]

    assert linux["name"] == "ci (ubuntu-latest)", linux["name"]
    assert macos["name"] == "ci (macos-latest)", macos["name"]
    assert "${{" not in linux["name"] and "${{" not in macos["name"]
    assert linux.get("needs") == "changes", linux.get("needs")
    assert "needs" not in macos, macos.get("needs")
    assert changes["outputs"] == {"docs": "${{ steps.scope.outputs.docs }}"}, changes["outputs"]
    assert "DOCS_ONLY" in linux["env"], linux["env"]
    assert "DOCS_ONLY" not in macos["env"], macos["env"]
    assert linux["steps_anchor"] == "checks", linux.get("steps_anchor")
    assert macos.get("steps_alias") == "checks", macos.get("steps_alias")

    previous_step = next(step for step in changes["steps"] if step.get("id") == "previous")
    scope_step = next(step for step in changes["steps"] if step.get("id") == "scope")
    assert previous_step["if"] == "github.event_name == 'push'", previous_step["if"]
    assert (
        "actions/workflows/ci.yml/runs?event=push&branch=agent-main&head_sha=$BASE"
        in (previous_step["run"])
    )
    assert "covered=true" in previous_step["run"]
    assert "$BASE\"$'\\t'success" in previous_step["run"], previous_step["run"]
    assert scope_step["env"]["COVERED"] == "${{ steps.previous.outputs.covered }}"
    assert scope_step["run"] == "python3 -I .github/ci_docs.py"

    shared_steps = linux["steps"]
    doc_step = next(
        step for step in shared_steps if step.get("name", "").startswith("Check documentation")
    )
    test_cost_step = next(
        step for step in shared_steps if step.get("run") == "bash .github/test-cost.sh"
    )
    plugin_tag_step = next(
        step
        for step in shared_steps
        if "released_tool_sets_match_tagged_packages" in step.get("run", "")
    )
    full_steps = [step for step in shared_steps if step is not doc_step and "if" in step]
    assert test_cost_step in full_steps and plugin_tag_step in full_steps

    def steps_selected(docs_only_value):
        step_ctx = {"env": {"DOCS_ONLY": docs_only_value}, "status": {"success": True}}
        doc_runs, _ = eval_expr(doc_step["if"], step_ctx)
        full_runs = [eval_expr(step["if"], step_ctx)[0] for step in full_steps]
        assert all(flag == full_runs[0] for flag in full_runs), full_runs
        return doc_runs, full_runs[0]

    assert steps_selected("true") == (True, False)
    assert steps_selected("false") == (False, True)
    assert steps_selected("") == (False, True)

    prose_pr = real_outputs["prose_pr"]
    covered_push = real_outputs["covered_push"]
    uncovered_push = real_outputs["uncovered_push"]
    functional = real_outputs["functional"]
    dispatch = real_outputs["dispatch"]

    cases = [
        # (name, event, action, ref, labels, changes_result, docs, cancelled,
        #  expect_changes, expect_linux, expect_linux_docs, expect_macos)
        (
            "unlabeled open PR prose",
            "pull_request",
            "opened",
            "",
            (),
            "success",
            prose_pr,
            False,
            True,
            True,
            True,
            False,
        ),
        (
            "substring-only label PR prose",
            "pull_request",
            "opened",
            "",
            ("mac-ci-other",),
            "success",
            prose_pr,
            False,
            True,
            True,
            True,
            False,
        ),
        (
            "mac-ci open PR prose",
            "pull_request",
            "opened",
            "",
            ("mac-ci",),
            "success",
            prose_pr,
            False,
            True,
            True,
            True,
            True,
        ),
        (
            "mac-ci sync PR functional",
            "pull_request",
            "synchronize",
            "",
            ("mac-ci",),
            "success",
            functional,
            False,
            True,
            True,
            False,
            True,
        ),
        (
            "mac-ci reopened PR prose",
            "pull_request",
            "reopened",
            "",
            ("docs", "mac-ci"),
            "success",
            prose_pr,
            False,
            True,
            True,
            True,
            True,
        ),
        (
            "unlabeled sync PR functional",
            "pull_request",
            "synchronize",
            "",
            (),
            "success",
            functional,
            False,
            True,
            True,
            False,
            False,
        ),
        (
            "unlabeled PR failed changes stale true",
            "pull_request",
            "opened",
            "",
            (),
            "failure",
            "true",
            False,
            True,
            True,
            False,
            False,
        ),
        (
            "unlabeled PR missing docs output",
            "pull_request",
            "opened",
            "",
            (),
            "success",
            "",
            False,
            True,
            True,
            False,
            False,
        ),
        (
            "mac-ci PR failed changes",
            "pull_request",
            "opened",
            "",
            ("mac-ci",),
            "failure",
            "",
            False,
            True,
            True,
            False,
            True,
        ),
        (
            "mac-ci PR missing docs output",
            "pull_request",
            "opened",
            "",
            ("mac-ci",),
            "success",
            "",
            False,
            True,
            True,
            False,
            True,
        ),
        (
            "mac-ci PR cancelled",
            "pull_request",
            "opened",
            "",
            ("mac-ci",),
            "cancelled",
            "",
            True,
            False,
            False,
            False,
            False,
        ),
        (
            "closed unlabeled PR",
            "pull_request",
            "closed",
            "",
            (),
            None,
            "",
            False,
            False,
            False,
            False,
            False,
        ),
        (
            "closed mac-ci PR",
            "pull_request",
            "closed",
            "",
            ("mac-ci",),
            None,
            "",
            False,
            False,
            False,
            False,
            False,
        ),
        (
            "covered agent-main push prose",
            "push",
            "",
            "refs/heads/agent-main",
            (),
            "success",
            covered_push,
            False,
            True,
            True,
            True,
            False,
        ),
        (
            "uncovered agent-main push",
            "push",
            "",
            "refs/heads/agent-main",
            (),
            "success",
            uncovered_push,
            False,
            True,
            True,
            False,
            False,
        ),
        (
            "agent-main push failed changes stale true",
            "push",
            "",
            "refs/heads/agent-main",
            (),
            "failure",
            "true",
            False,
            True,
            True,
            False,
            False,
        ),
        (
            "agent-main push missing docs output",
            "push",
            "",
            "refs/heads/agent-main",
            (),
            "success",
            "",
            False,
            True,
            True,
            False,
            False,
        ),
        (
            "main push full linux only",
            "push",
            "",
            "refs/heads/main",
            (),
            None,
            "",
            False,
            False,
            True,
            False,
            False,
        ),
        (
            "workflow_dispatch exact release tag",
            "workflow_dispatch",
            "",
            "refs/tags/ci-exact-deadbeef",
            (),
            None,
            dispatch,
            False,
            False,
            True,
            False,
            True,
        ),
        (
            "workflow_dispatch branch",
            "workflow_dispatch",
            "",
            "refs/heads/agent-main",
            (),
            None,
            dispatch,
            False,
            False,
            True,
            False,
            True,
        ),
    ]

    for (
        case_name,
        event_name,
        action,
        ref,
        labels,
        changes_result,
        docs_output,
        cancelled,
        expect_changes,
        expect_linux,
        expect_linux_docs,
        expect_macos,
    ) in cases:
        event = {}
        if action:
            event["action"] = action
        if event_name == "pull_request":
            event["pull_request"] = {"labels": [{"name": label} for label in labels]}
        base_ctx = {
            "github": {"event_name": event_name, "event": event, "ref": ref},
            "status": {"cancelled": cancelled, "success": not cancelled},
        }
        got_changes = eval_job_if(changes["if"], base_ctx, {})
        if got_changes != expect_changes:
            raise AssertionError((case_name, "changes", got_changes, expect_changes))
        effective_result = changes_result if got_changes else "skipped"
        effective_docs = docs_output if got_changes else ""
        linux_ctx = {
            **base_ctx,
            "needs": {
                "changes": {
                    "result": effective_result,
                    "outputs": {"docs": effective_docs},
                }
            },
        }
        got_linux = eval_job_if(linux["if"], linux_ctx, {"changes": effective_result})
        if got_linux != expect_linux:
            raise AssertionError((case_name, "linux", got_linux, expect_linux))
        if got_linux:
            linux_docs_val, _ = eval_expr(linux["env"]["DOCS_ONLY"], linux_ctx)
            linux_docs_str = "true" if linux_docs_val else "false"
            got_doc_step, got_full_step = steps_selected(linux_docs_str)
            if (got_doc_step, got_full_step) != (expect_linux_docs, not expect_linux_docs):
                raise AssertionError(
                    (case_name, "linux steps", (got_doc_step, got_full_step), expect_linux_docs)
                )
        got_macos = eval_job_if(macos["if"], base_ctx, {})
        if got_macos != expect_macos:
            raise AssertionError((case_name, "macos", got_macos, expect_macos))
        if got_macos:
            got_doc_step, got_full_step = steps_selected("")
            if (got_doc_step, got_full_step) != (False, True):
                raise AssertionError((case_name, "macos steps", (got_doc_step, got_full_step)))


def exercise():
    run("git", "init", "-q")
    doc = Path("docs/design/guide.md")
    doc.parent.mkdir(parents=True)
    doc.write_text("original")
    base = commit()
    check(False, base)
    doc.write_text("revision")
    commit()
    prose_pr = check(True, base)
    covered_push = check(True, base, "push", "true")
    uncovered_push = check(False, base, "push")
    dispatch = check(False, base, "workflow_dispatch", "true")
    check(False, "0" * 40)
    check(False, "invalid")
    wiki = Path("wiki/Home.md")
    wiki.parent.mkdir()
    wiki.write_text("guide")
    before = commit()
    wiki.write_text("updated guide")
    commit()
    check(True, before)
    check(True, before, "push", "true")
    check(False, before, "push")
    code = Path("build.rs")
    code.write_text("fn main() {}")
    commit()
    functional = check(False, base)
    check(False, before)
    code.rename(doc.with_name("moved.md"))
    commit()
    check(False, run("git", "rev-parse", "HEAD^"))
    for path, data in [
        ("docs/design/0-scribe/2_design.md", b"contract"),
        ("docs/README.md", b"provider names"),
        ("docs/design/0-scribe/references/glossary.md", b"provider names"),
        ("docs/design/0-scribe/specs/architecture.md", b"architecture map inputs"),
        ("docs/design/0-scribe/specs/store.md", b"current format"),
        ("docs/design/_templates/1_overview.md", b"fixture"),
        ("docs/guide.md", b"test input"),
        ("README.md", b"CLI examples"),
        ("docs/standards/policy.md", b"policy"),
        ("wiki/nested/guide.md", b"nested"),
        ("wiki/image.md", b"binary\0"),
        ("wiki/script.sh", b"script"),
        ("docs/design/script.sh", b"script"),
        ("docs/design/image.md", b"binary\0"),
        ("docs/design/line\nbreak.md", b"ambiguous"),
        ("templates/README.md", b"template"),
        (".github/workflows/ci.yml", b"workflow"),
    ]:
        before = run("git", "rev-parse", "HEAD")
        file = Path(path)
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(data)
        commit()
        check(False, before)
    before = run("git", "rev-parse", "HEAD")
    doc.chmod(0o755)
    commit()
    check(False, before)
    readme = Path("README.md")
    before = run("git", "rev-parse", "HEAD")
    readme.write_text("portable readme")
    commit()
    check(False, before)
    guide = Path("docs/design/portable-guide.md")
    before = run("git", "rev-parse", "HEAD")
    guide.write_text("revised guide")
    commit()
    check(True, before)
    before = run("git", "rev-parse", "HEAD")
    guide.write_bytes(b"binary\0data")
    commit()
    check(False, before)
    before = run("git", "rev-parse", "HEAD")
    guide.write_text("clean guide")
    commit()
    check(False, before)
    return {
        "prose_pr": prose_pr,
        "covered_push": covered_push,
        "uncovered_push": uncovered_push,
        "functional": functional,
        "dispatch": dispatch,
    }


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        for key in list(os.environ):
            if key.startswith("GIT_"):
                del os.environ[key]
        os.environ.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        repo = Path(tmp) / "repo"
        repo.mkdir()
        os.chdir(repo)
        real_outputs = exercise()
        exercise_workflow(real_outputs)
