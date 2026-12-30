"""Exercise CI selection with real Git modes, renames and event boundaries."""

import ast
import os
import subprocess
import sys
import tempfile
from pathlib import Path

SELECTOR = Path(__file__).with_name("ci_docs.py").resolve()
WORKFLOW = SELECTOR.parent / "workflows/ci.yml"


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


def boolean(node):
    """Evaluate only literals and Boolean operators, never execute workflow text."""
    if isinstance(node, ast.Constant) and isinstance(node.value, bool):
        return node.value
    if isinstance(node, ast.BoolOp):
        combine = all if isinstance(node.op, ast.And) else any
        return combine(boolean(child) for child in node.values)
    raise AssertionError(ast.dump(node))


def check_workflow():
    workflow = WORKFLOW.read_text()
    linux, macos = workflow.split("  macos:\n")
    condition = macos.split("    if: >-\n")[1].split("    runs-on:")[0]
    condition = " ".join(condition.split()).replace("&&", "and").replace("||", "or")

    def native(event, scope="", result="success", *, labeled=False, closed=False, cancelled=False):
        values = {
            "!cancelled()": not cancelled,
            "github.event.action != 'closed'": not closed,
            "github.event_name == 'workflow_dispatch'": event == "workflow_dispatch",
            "github.event_name != 'push'": event not in ("main", "agent-main"),
            "github.ref == 'refs/heads/agent-main'": event == "agent-main",
            "needs.changes.result != 'success'": result != "success",
            "needs.changes.outputs.scope != 'prose'": scope != "prose",
            "needs.changes.outputs.scope != 'functional'": scope != "functional",
            "contains(github.event.pull_request.labels.*.name, 'mac-ci')": labeled,
        }
        expression = condition
        for atom, value in values.items():
            expression = expression.replace(atom, str(value))
        return boolean(ast.parse(expression, mode="eval").body)

    cases = {
        "failed despite output": (True, native("pull_request", "prose", "failure")),
        "missing output": (True, native("pull_request")),
        "unknown diff": (True, native("pull_request", "unknown")),
        "prose": (False, native("pull_request", "prose")),
        "labeled prose": (False, native("pull_request", "prose", labeled=True)),
        "ordinary PR": (False, native("pull_request", "functional")),
        "mac-ci": (True, native("pull_request", "functional", labeled=True)),
        "closed": (False, native("pull_request", "unknown", closed=True)),
        "cancelled": (False, native("pull_request", "unknown", cancelled=True)),
        "failed push scope": (True, native("agent-main", "functional", "failure")),
        "missing push output": (True, native("agent-main")),
        "uncovered push": (True, native("agent-main", "unknown")),
        "covered prose push": (False, native("agent-main", "prose")),
        "covered code push": (False, native("agent-main", "functional")),
        "promotion": (False, native("main", result="skipped")),
        "manual release": (True, native("workflow_dispatch", result="skipped")),
    }
    failures = [case for case, (expected, actual) in cases.items() if actual != expected]
    if failures:
        raise AssertionError(f"wrong macOS selection for {failures}")
    for line in (
        "    needs: changes",
        "    name: ci (macos-latest)",
        "    runs-on: macos-latest",
        "    steps: *checks",
    ):
        if line not in macos.splitlines():
            raise AssertionError(line)
    for line in (
        "  workflow_dispatch:",
        "      scope: ${{ steps.scope.outputs.scope }}",
        "          COVERED: ${{ steps.previous.outputs.covered }}",
        "      DOCS_ONLY: ${{ needs.changes.result == 'success' && needs.changes.outputs.scope == 'prose' }}",
        "    steps: &checks",
    ):
        if line not in linux.splitlines():
            raise AssertionError(line)


def check(expected, base, event="pull_request", covered=""):
    output = Path("../output")
    output.write_text("")
    os.environ.update(
        BASE=base, GITHUB_EVENT_NAME=event, COVERED=covered, GITHUB_OUTPUT=str(output)
    )
    run(sys.executable, "-I", str(SELECTOR))
    if output.read_text().strip() != f"scope={expected}":
        raise AssertionError((event, base, covered, expected))


def exercise():
    run("git", "init", "-q")
    doc = Path("docs/design/guide.md")
    doc.parent.mkdir(parents=True)
    doc.write_text("original")
    base = commit()
    check("unknown", base)
    doc.write_text("revision")
    commit()
    check("prose", base)
    check("prose", base, "push", "true")
    check("unknown", base, "push")
    check("unknown", base, "workflow_dispatch", "true")
    check("unknown", "0" * 40)
    check("unknown", "invalid")
    wiki = Path("wiki/Home.md")
    wiki.parent.mkdir()
    wiki.write_text("guide")
    before = commit()
    wiki.write_text("updated guide")
    commit()
    check("prose", before)
    check("prose", before, "push", "true")
    check("unknown", before, "push")
    code = Path("build.rs")
    code.write_text("fn main() {}")
    commit()
    check("functional", base)
    check("functional", before)
    check("functional", before, "push", "true")
    check("unknown", before, "push")
    code.rename(doc.with_name("moved.md"))
    commit()
    check("functional", run("git", "rev-parse", "HEAD^"))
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
        check("functional", before)
    before = run("git", "rev-parse", "HEAD")
    doc.chmod(0o755)
    commit()
    check("functional", before)
    readme = Path("README.md")
    before = run("git", "rev-parse", "HEAD")
    readme.write_text("portable readme")
    commit()
    check("functional", before)
    guide = Path("docs/design/portable-guide.md")
    before = run("git", "rev-parse", "HEAD")
    guide.write_text("revised guide")
    commit()
    check("prose", before)
    before = run("git", "rev-parse", "HEAD")
    guide.write_bytes(b"binary\0data")
    commit()
    check("functional", before)
    before = run("git", "rev-parse", "HEAD")
    guide.write_text("clean guide")
    commit()
    check("functional", before)
    before = run("git", "rev-parse", "HEAD")
    guide.write_bytes(b"\xff")
    commit()
    check("unknown", before)


if __name__ == "__main__":
    check_workflow()
    with tempfile.TemporaryDirectory() as tmp:
        for key in list(os.environ):
            if key.startswith("GIT_"):
                del os.environ[key]
        os.environ.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        repo = Path(tmp) / "repo"
        repo.mkdir()
        os.chdir(repo)
        exercise()
