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


def frontmatter_parts(text):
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
    return fields, "".join(relevant + lines[end:]), end


def frontmatter(text):
    parsed = frontmatter_parts(text)
    return (parsed[0], parsed[1]) if parsed is not None else None


def covered(path):
    parts = Path(path).parts
    # Canon owns the dates of vendored standards.
    if parts[:2] == ("docs", "standards"):
        return False
    return path.endswith(".md") and (len(parts) == 1 or parts[0] == "docs")


def parse_date(value):
    return date.fromisoformat(value)


def blob_status(rev, path):
    blob = git("show", f"{rev}:{path}", check=False)
    if blob.returncode != 0:
        return "missing", None
    try:
        return "ok", blob.stdout.decode("utf-8")
    except UnicodeError:
        return "binary", None


def normalized_content(text):
    parsed = frontmatter(text)
    return parsed[1] if parsed is not None else text


def parse_author_date(author_iso):
    if len(author_iso) < 10:
        return None
    try:
        return parse_date(author_iso[:10])
    except ValueError:
        return None


def merge_changed_content(sha, parents, path, commit_text):
    diff = git("diff-tree", "--cc", "--no-commit-id", "-U0", sha, "--", path, check=False)
    if diff.returncode != 0:
        return True
    output = diff.stdout.decode("utf-8", errors="replace")
    if not output:
        return False
    parsed = frontmatter_parts(commit_text)
    fm_end = parsed[2] if parsed is not None else None
    width = len(parents)
    new_line = 0
    in_hunk = False
    for line in output.splitlines():
        if line.startswith("@@@"):
            parts = line.split()
            plus = next((part for part in parts if part.startswith("+")), None)
            if plus is None:
                return True
            new_line = int(plus[1:].split(",")[0])
            in_hunk = True
            continue
        if not in_hunk or line.startswith("\\"):
            continue
        markers = line[:width]
        if len(markers) != width or any(char not in "+- " for char in markers):
            return True
        if "+" not in markers and "-" not in markers:
            new_line += 1
            continue
        body = line[width:]
        match = KEY.match(body)
        is_ignored_key = bool(match and match[1] in IGNORED)
        if "+" in markers:
            if not is_ignored_key or fm_end is None or not (1 < new_line <= fm_end):
                return True
            new_line += 1
        elif not is_ignored_key or fm_end is None or not (1 < new_line <= fm_end + 1):
            return True
    return False


def content_edit_date(base, path, content, fallback):
    head_state, head_text = blob_status("HEAD", path)
    if head_state != "ok" or normalized_content(head_text) != content:
        return fallback
    log = git("log", "--format=%H%x00%aI%x00%P", f"{base}..HEAD", "--", path, check=False)
    if log.returncode != 0:
        return fallback
    edit_dates = []
    for entry in log.stdout.decode("utf-8", errors="replace").splitlines():
        fields = entry.split("\0")
        if len(fields) != 3:
            continue
        sha, author_iso, parent_field = fields
        author_date = parse_author_date(author_iso)
        if author_date is None:
            continue
        parents = parent_field.split() if parent_field else []
        commit_state, commit_text = blob_status(sha, path)
        if commit_state == "missing":
            continue
        if commit_state == "binary" or not parents:
            edit_dates.append(author_date)
            continue
        commit_content = normalized_content(commit_text)
        parent_contents = []
        uncertain_parent = False
        for parent in parents:
            if git("cat-file", "-e", f"{parent}^{{commit}}", check=False).returncode != 0:
                uncertain_parent = True
                break
            parent_state, parent_text = blob_status(parent, path)
            if parent_state == "binary":
                uncertain_parent = True
                break
            parent_contents.append(
                normalized_content(parent_text) if parent_state == "ok" else None
            )
        if uncertain_parent:
            edit_dates.append(author_date)
            continue
        if commit_content in parent_contents:
            continue
        if len(parents) == 1 or merge_changed_content(sha, parents, path, commit_text):
            edit_dates.append(author_date)
    return max(edit_dates) if edit_dates else fallback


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
            if after < before:
                errors.append(f"{path}: stale updated_date (base {old_date}, current {new_date})")
            elif content != old_content and before == after:
                edit_date = content_edit_date(base, path, content, args.today)
                if before < edit_date:
                    errors.append(
                        f"{path}: stale updated_date (base {old_date}, current {new_date})"
                    )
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
