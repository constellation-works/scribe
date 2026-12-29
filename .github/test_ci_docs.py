"""Exercise both CI selectors with real Git modes, renames and event boundaries."""

import os
import subprocess
import sys
import tempfile
from pathlib import Path

SELECTOR = Path(__file__).with_name("ci_docs.py").resolve()
PORTABLE = Path(__file__).with_name("ci_portable.py").resolve()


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
    if output.read_text().strip() != f"docs={str(expected).lower()}":
        raise AssertionError((event, base, covered, expected))


def check_portable(expected, base, event="pull_request"):
    output = Path("../output")
    output.write_text("")
    os.environ.update(BASE=base, GITHUB_EVENT_NAME=event, GITHUB_OUTPUT=str(output))
    run(sys.executable, "-I", str(PORTABLE))
    if output.read_text().strip() != f"portable={str(expected).lower()}":
        raise AssertionError(("portable", event, base, expected))


def exercise():
    run("git", "init", "-q")
    doc = Path("docs/design/guide.md")
    doc.parent.mkdir(parents=True)
    doc.write_text("original")
    base = commit()
    check(False, base)
    doc.write_text("revision")
    commit()
    check(True, base)
    check(True, base, "push", "true")
    check(False, base, "push")
    check(False, base, "workflow_dispatch", "true")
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
    check(False, base)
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
    # The portability decision gates the macOS job on pull requests,
    # including agent-main ones (STD-04 R32/R33). Exercise it beside the
    # prose decision on both sides of each change: an ordinary Markdown
    # file qualifies, while binary or undecodable content on either side
    # keeps native CI.
    readme = Path("README.md")
    before = run("git", "rev-parse", "HEAD")
    readme.write_text("portable readme")
    commit()
    check_portable(True, before)
    check(False, before)
    check_portable(False, before, "workflow_dispatch")
    check_portable(False, before, "push")
    for data in (b"binary\0data", b"clean readme", b"\xff\xfe undecodable", b"clean again"):
        before = run("git", "rev-parse", "HEAD")
        readme.write_bytes(data)
        commit()
        check_portable(False, before)
    before = run("git", "rev-parse", "HEAD")
    readme.write_text("cleaner readme")
    commit()
    check_portable(True, before)
    guide = Path("docs/design/portable-guide.md")
    before = run("git", "rev-parse", "HEAD")
    guide.write_text("revised guide")
    commit()
    check(True, before)
    check_portable(True, before)
    before = run("git", "rev-parse", "HEAD")
    guide.write_bytes(b"binary\0data")
    commit()
    check(False, before)
    check_portable(False, before)
    before = run("git", "rev-parse", "HEAD")
    guide.write_text("clean guide")
    commit()
    check(False, before)
    check_portable(False, before)
    sample = Path("crates/scribe-core/src/format/sample.rs")
    sample.parent.mkdir(parents=True)
    before = run("git", "rev-parse", "HEAD")
    sample.write_text("pub fn revised() {}\n")
    commit()
    check_portable(True, before)
    before = run("git", "rev-parse", "HEAD")
    sample.write_text("pub fn revised() { std::process::exit(0); }\n")
    commit()
    check_portable(False, before)
    before = run("git", "rev-parse", "HEAD")
    sample.write_bytes(b"\xff\xfe")
    commit()
    check_portable(False, before)
    check_portable(False, "0" * 40)
    check_portable(False, "invalid")
    check_portable(False, "f" * 40)
    check_portable(False, run("git", "rev-parse", "HEAD"))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        for key in list(os.environ):
            if key.startswith("GIT_"):
                del os.environ[key]
        os.environ.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        repo = Path(tmp) / "repo"
        repo.mkdir()
        os.chdir(repo)
        exercise()
