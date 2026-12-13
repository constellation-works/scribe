#!/usr/bin/env python3
"""Mirror the canonical skill directory in every provider package.

With --check it also fails when a document that enumerates providers does not
name a mirrored provider by its display name (the directory name, title-cased
with hyphens as spaces: claude-code is Claude Code). The check reads PROVIDERS,
so a new provider is demanded of those documents the moment it is mirrored. It
detects omission by name in ENUMERATING_DOCS only; it does not review the skill
reference bodies, which stay a review matter.
"""

import argparse
import pathlib
import sys

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--check", action="store_true")
args = parser.parse_args()
root = pathlib.Path(__file__).resolve().parent.parent
PROVIDERS = ("claude-code", "codex", "antigravity")
ENUMERATING_DOCS = (
    "README.md",
    "docs/README.md",
    "docs/guide/README.md",
    "crates/scribe/src/command/AGENTS.md",
    "docs/design/0-scribe/references/glossary.md",
    "docs/design/0-scribe/2_design.md",
)


def files(directory):
    return {
        path.relative_to(directory)
        for path in directory.rglob("*")
        if path.is_file() or path.is_symlink()
    }


canonical = root / "skills/scribe"
if not (canonical / "SKILL.md").is_file():
    sys.exit("canonical skill is missing: skills/scribe/SKILL.md")
source = {path: (canonical / path).read_bytes() for path in sorted(files(canonical))}
failed = False
for provider in PROVIDERS:
    mirror = root / "plugin" / provider / "skills/scribe"
    present = files(mirror)
    for relative in sorted(present - source.keys()):
        name = (mirror / relative).relative_to(root)
        print(f"extra skill file: {name}; remove the stale mirror file", file=sys.stderr)
        failed = True
    for relative, contents in source.items():
        target = mirror / relative
        name = target.relative_to(root)
        if any((root / parent).is_symlink() for parent in (name, *name.parents)):
            print(f"skill copy contains a symlink: {name}", file=sys.stderr)
            failed = True
        elif args.check:
            if relative not in present or target.read_bytes() != contents:
                print(
                    f"skill copy differs: {name}; run python3 scripts/sync-skill.py",
                    file=sys.stderr,
                )
                failed = True
        else:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(contents)
if args.check:
    for document in ENUMERATING_DOCS:
        path = root / document
        try:
            text = path.read_text(encoding="utf-8")
        except OSError as error:
            print(f"provider document unreadable: {document}: {error}", file=sys.stderr)
            failed = True
            continue
        for provider in PROVIDERS:
            display = provider.replace("-", " ").title()
            if display not in text:
                print(
                    f"provider missing from {document}: {display}; name it where the document lists providers",
                    file=sys.stderr,
                )
                failed = True
sys.exit(1 if failed else 0)
