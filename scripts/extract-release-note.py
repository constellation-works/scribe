#!/usr/bin/env python3
"""Extract the compiled CHANGELOG.md section for a release version or tag."""

import argparse
from pathlib import Path
import re
import sys

TAG_PATTERN = re.compile(r"^v?([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)$")
HEADING_PATTERN = re.compile(r"^##\s+([^\s]+)(?:\s+-\s+.*)?$")


def parse_version(raw_version):
    """Validate a tag or semantic version and return the bare version string."""
    matched = TAG_PATTERN.match(raw_version.strip())
    if not matched:
        raise ValueError(f"invalid release version or tag: {raw_version!r}")
    return matched.group(1)


def extract_section(changelog_text, version):
    """Return the trimmed body of the exact `## <version>` section."""
    lines = changelog_text.splitlines()
    matches = []
    for index, line in enumerate(lines):
        heading = HEADING_PATTERN.match(line)
        if heading and heading.group(1) == version:
            matches.append(index)
    if not matches:
        raise ValueError(f"no CHANGELOG.md section found for version {version}")
    if len(matches) > 1:
        raise ValueError(f"duplicate CHANGELOG.md sections found for version {version}")
    start = matches[0] + 1
    end = len(lines)
    for index in range(start, len(lines)):
        if lines[index].startswith("## "):
            end = index
            break
    body = "\n".join(lines[start:end]).strip()
    if not body:
        raise ValueError(f"CHANGELOG.md section for version {version} is empty")
    return body + "\n"


def main():
    parser = argparse.ArgumentParser(
        description="Extract compiled release notes for a tag or version from CHANGELOG.md."
    )
    parser.add_argument("version", help="Release tag (vX.Y.Z) or version (X.Y.Z)")
    parser.add_argument(
        "--changelog",
        default="CHANGELOG.md",
        help="Path to the changelog file (default: CHANGELOG.md)",
    )
    parser.add_argument(
        "--output",
        help="Write extracted notes to this file instead of stdout",
    )
    arguments = parser.parse_args()
    try:
        version = parse_version(arguments.version)
        text = Path(arguments.changelog).read_text(encoding="utf-8")
        notes = extract_section(text, version)
    except (OSError, ValueError) as error:
        print(f"extract-release-note: {error}", file=sys.stderr)
        return 1
    if arguments.output:
        Path(arguments.output).write_text(notes, encoding="utf-8")
    else:
        sys.stdout.write(notes)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
