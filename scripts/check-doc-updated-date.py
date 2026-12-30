#!/usr/bin/env python3
"""Check date metadata on changed root and docs Markdown documents."""

import argparse
from datetime import date, datetime, timezone
import os
from pathlib import Path
import re
import subprocess
import sys


KEY = re.compile(r"^([A-Za-z_][A-Za-z_0-9-]*):\s*(.*?)\s*$")
LEGACY = {"created", "updated", "last_updated"}
IGNORED = {"updated_date", "last_validated"}


def git(*args, check=True):
    return subprocess.run(
        ["git", *args], check=check, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    )


def frontmatter(text):
    lines = text.splitlines(keepends=True)
    if not lines or lines[0].strip() != "---":
        return None
    end = next((index for index in range(1, len(lines)) if lines[index].strip() == "---"), None)
    if end is None:
        return None
    fields = {}
    relevant = [lines[0]]
    for line in lines[1:end]:
        match = KEY.match(line.rstrip("\r\n"))
        if match:
            fields[match[1]] = match[2].strip("'\"")
        if not match or match[1] not in IGNORED:
            relevant.append(line)
    return fields, "".join(relevant + lines[end:])


def covered(path):
    parts = Path(path).parts
    # Canon owns the dates of vendored standards.
    if parts[:2] == ("docs", "standards"):
        return False
    return path.endswith(".md") and (len(parts) == 1 or parts[0] == "docs")


def parse_date(value):
    return date.fromisoformat(value)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", help="compare the working tree with this Git revision")
    parser.add_argument("--today", type=parse_date, default=datetime.now(timezone.utc).date())
    args = parser.parse_args()
    try:
        root = Path(os.fsdecode(git("rev-parse", "--show-toplevel").stdout.strip()))
        os.chdir(root)
        dirty = bool(git("status", "--porcelain", "--untracked-files=normal").stdout)
        base = args.base
        # Both CI paths need the event base because origin/agent-main can
        # already point to HEAD. Only these two events lack a prior tip.
        if base is None and "DOC_UPDATED_DATE_BASE" in os.environ:
            base = os.environ["DOC_UPDATED_DATE_BASE"]
            event = os.environ.get("GITHUB_EVENT_NAME")
            if (event == "workflow_dispatch" and base == "") or (
                event == "push" and base == "0" * 40
            ):
                base = None
            elif not re.fullmatch(r"[0-9a-f]{40}", base) or base == "0" * 40:
                parser.error("DOC_UPDATED_DATE_BASE must name a nonzero commit SHA")
        if base is None:
            base = "HEAD"
            if not dirty and os.environ.get("CI"):
                target = os.environ.get("GITHUB_BASE_REF") or "agent-main"
                for ref in (f"origin/{target}", "origin/agent-main", "agent-main"):
                    if git("rev-parse", "--verify", ref, check=False).returncode == 0:
                        break
                base = os.fsdecode(git("merge-base", "HEAD", ref).stdout.strip())
        names = git("diff", "--name-only", "--no-renames", "-z", base, "--").stdout
        names += git("ls-files", "--others", "--exclude-standard", "-z").stdout
        errors = []
        for raw in sorted(set(names.split(b"\0")) - {b""}):
            path = os.fsdecode(raw)
            if not covered(path) or not Path(path).is_file():
                continue
            current = frontmatter(Path(path).read_text(encoding="utf-8"))
            fields, content = current if current is not None else ({}, "")
            for key in sorted(LEGACY & fields.keys()):
                errors.append(f"{path}: legacy frontmatter key {key}")
            old_blob = git("show", f"{base}:{path}", check=False)
            if old_blob.returncode:
                continue
            previous = frontmatter(old_blob.stdout.decode("utf-8"))
            if previous is None or not {"created_date", "updated_date"} <= previous[0].keys():
                continue
            old_fields, old_content = previous
            missing = {"created_date", "updated_date"} - fields.keys()
            if missing:
                for key in sorted(missing):
                    errors.append(f"{path}: missing frontmatter key {key}")
                continue
            if fields["created_date"] != old_fields["created_date"]:
                errors.append(f"{path}: created_date changed")
            old_date = old_fields["updated_date"]
            new_date = fields["updated_date"]
            try:
                before = parse_date(old_date)
                after = parse_date(new_date)
            except ValueError:
                errors.append(
                    f"{path}: invalid updated_date (base {old_date!r}, current {new_date!r})"
                )
                continue
            if after < before or (content != old_content and before == after < args.today):
                errors.append(f"{path}: stale updated_date (base {old_date}, current {new_date})")
        if errors:
            print("\n".join(errors), file=sys.stderr)
            return 1
        print("doc-updated-date: ok")
        return 0
    except (subprocess.CalledProcessError, OSError, UnicodeError) as error:
        print(f"doc-updated-date: cannot check: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
