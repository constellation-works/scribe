"""Select the inexpensive documentation gate only for proven prose changes."""

import os
import re
import subprocess
from pathlib import Path

# Documents that a gate outside the documentation targets reads as input: the
# store and architecture specs, the provider-enumerating documents
# (sync-skill.py --check) and the entry template (a fixture in check-gate.sh).
TESTED = frozenset(
    {
        "docs/README.md",
        "docs/design/0-scribe/2_design.md",
        "docs/design/0-scribe/references/glossary.md",
        "docs/design/0-scribe/specs/catchers.md",
        "docs/design/0-scribe/specs/architecture.md",
        "docs/design/0-scribe/specs/store.md",
        "docs/design/_templates/1_overview.md",
    }
)


def git(*args):
    return subprocess.check_output(["git", *args], timeout=30)


def prose(header, filename):
    old_mode, new_mode, old, new, status = header[1:].split()
    if status not in (b"A", b"M", b"D") or {old_mode, new_mode} - {b"100644", b"000000"}:
        return False
    path = filename.decode()
    if not re.fullmatch(
        r"(?:docs/(?:design/[\w./-]+|INDEX|README|development)|wiki/[\w.-]+)\.md", path
    ):
        return False
    if path in TESTED:
        return False
    for oid in (old, new):
        if oid.strip(b"0"):
            content = git("cat-file", "blob", oid).decode()
            if "\0" in content:
                return False
    return True


def docs_only(event, base, covered):
    if event != "pull_request" and not (event == "push" and covered == "true"):
        return False
    if not re.fullmatch("[0-9a-f]{40}", base) or base == "0" * 40:
        return False
    # A force push or unexpected checkout cannot inherit coverage.
    git("merge-base", "--is-ancestor", base, "HEAD")
    raw = git("diff", "--raw", "-z", "--no-abbrev", "--no-renames", base, "HEAD", "--")
    if not raw.endswith(b"\0"):
        return False
    items = raw[:-1].split(b"\0")
    return len(items) % 2 == 0 and all(
        prose(header, path) for header, path in zip(items[::2], items[1::2])
    )


if __name__ == "__main__":
    try:
        skip = docs_only(
            os.getenv("GITHUB_EVENT_NAME"), os.getenv("BASE", ""), os.getenv("COVERED")
        )
    except (ValueError, OSError, subprocess.SubprocessError):
        print("Could not classify the complete diff. Running full CI.")
        skip = False
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as output:
        print(f"docs={str(skip).lower()}", file=output)
    print("Prose only. Skip builds and run documentation checks." if skip else "Keep build checks.")
