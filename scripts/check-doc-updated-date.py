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
        if base is None:
            base = "HEAD"
            if not dirty and os.environ.get("CI"):
                ref = "agent-main"
                if git("rev-parse", "--verify", ref, check=False).returncode:
                    ref = "origin/agent-main"
                base = os.fsdecode(git("merge-base", "HEAD", ref).stdout.strip())
        names = git("diff", "--name-only", "--no-renames", "-z", base, "--").stdout
        names += git("ls-files", "--others", "--exclude-standard", "-z").stdout
        errors = []
        for raw in sorted(set(names.split(b"\0")) - {b""}):
            path = os.fsdecode(raw)
            if not covered(path) or not Path(path).is_file():
                continue
            current = frontmatter(Path(path).read_text(encoding="utf-8"))
            if current is None or not {"created_date", "updated_date"} <= current[0].keys():
                continue
            fields, content = current
            for key in sorted(LEGACY & fields.keys()):
                errors.append(f"{path}: legacy frontmatter key {key}")
            old_blob = git("show", f"{base}:{path}", check=False)
            if old_blob.returncode:
                continue
            previous = frontmatter(old_blob.stdout.decode("utf-8"))
            if previous is None or not {"created_date", "updated_date"} <= previous[0].keys():
                continue
            old_fields, old_content = previous
            if fields["created_date"] != old_fields["created_date"]:
                errors.append(f"{path}: created_date changed")
            old_date = old_fields["updated_date"]
            new_date = fields["updated_date"]
            try:
                stale = parse_date(new_date) < args.today
            except ValueError:
                errors.append(f"{path}: invalid updated_date {new_date!r}")
                continue
            if content != old_content and old_date == new_date and stale:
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
