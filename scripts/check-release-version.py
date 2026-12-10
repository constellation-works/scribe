#!/usr/bin/env python3
"""scripts/check-release-version.py [root] — the release version gate (RELEASING.md step 3).

Every shipped version must equal `[workspace.package].version` in Cargo.toml
exactly. The gate checks the four Scribe packages in Cargo.lock, matched by
name among the entries with no `source` (so a registry crate that shares the
version never stands in for one), and the manifest fields in SHIPPED. A
missing, unequal or prefix-matching value fails, and its diagnostic names the
file or package. A file that cannot be read or parsed fails too, so the gate
prints `ok` only when every field matches (STD-04 R10). `root` defaults to the
repository; the cases in scripts/tests/check-release-version.sh point it at
fixture trees.
"""

import json
import pathlib
import re
import sys

SCRIBE_PACKAGES = ("scribe", "scribe-core", "scribe-store", "scribe-tools")
MARKETPLACE_PLUGIN = "scribe"

# (path, parser) for each shipped manifest version field. This mirrors the
# RELEASING.md step 3 table; change both together.
SHIPPED = (
    ("npm/package.json", "json"),
    ("plugin/antigravity/plugin.json", "json"),
    ("plugin/claude-code/.claude-plugin/plugin.json", "json"),
    ("plugin/codex/plugin.json", "json"),
    ("plugin/.claude-plugin/marketplace.json", "marketplace"),
    ("plugin/.orbit-plugin/plugin.yaml", "yaml"),
    ("plugin/orbit-codex/.orbit-plugin/plugin.yaml", "yaml"),
)


def read(root, rel):
    return (root / rel).read_text(encoding="utf-8")


def workspace_versions(text):
    """The `version` values in the [workspace.package] table of Cargo.toml."""
    values, in_table = [], False
    for line in text.splitlines():
        if line.startswith("["):
            in_table = line.strip() == "[workspace.package]"
            continue
        match = re.fullmatch(r'version\s*=\s*"([^"]*)"\s*(#.*)?', line)
        if in_table and match:
            values.append(match.group(1))
    return values


def workspace_version(text):
    values = workspace_versions(text)
    if len(values) != 1:
        raise ValueError(f"[workspace.package] must hold one version, found {len(values)}")
    return values[0]


def lock_entries(text):
    """Each `[[package]]` entry as {key: [values]} for its name, version and source keys."""
    entries, current = [], None
    for line in text.splitlines():
        if line == "[[package]]":
            current = {}
            entries.append(current)
            continue
        if line.startswith("["):
            current = None
            continue
        match = re.fullmatch(r'(name|version|source) = "([^"]*)"', line)
        if current is not None and match:
            current.setdefault(match.group(1), []).append(match.group(2))
    return entries


def json_version(text):
    data = json.loads(text)
    return [data["version"]] if "version" in data else []


def marketplace_version(text):
    data = json.loads(text)
    entries = [
        plugin for plugin in data.get("plugins", []) if plugin.get("name") == MARKETPLACE_PLUGIN
    ]
    if len(entries) != 1:
        raise ValueError(
            f"expected one plugins entry named {MARKETPLACE_PLUGIN!r}, found {len(entries)}"
        )
    return [entries[0]["version"]] if "version" in entries[0] else []


def yaml_version(text):
    """The `version:` keys directly under the top-level `metadata:` mapping."""
    values, in_metadata = [], False
    for line in text.splitlines():
        if line and not line[0].isspace() and not line.startswith("#"):
            in_metadata = line.rstrip() == "metadata:"
            continue
        match = re.fullmatch(r'  version:\s*("[^"]*"|\'[^\']*\'|[^\s#]+)\s*(#.*)?', line)
        if in_metadata and match:
            values.append(match.group(1).strip("\"'"))
    return values


PARSERS = {"json": json_version, "marketplace": marketplace_version, "yaml": yaml_version}


def check_field(label, values, expected):
    if not values:
        return [f"{label}: version is missing"]
    if len(values) > 1:
        return [f"{label}: version appears {len(values)} times"]
    if values[0] != expected:
        return [f"{label}: version is {values[0]!r}, expected {expected!r}"]
    return []


def lock_problems(text, expected):
    entries = lock_entries(text)
    problems = []
    for name in SCRIBE_PACKAGES:
        label = f"Cargo.lock package {name}"
        found = [
            entry for entry in entries if entry.get("name") == [name] and "source" not in entry
        ]
        if len(found) != 1:
            problems.append(f"{label}: expected one workspace entry, found {len(found)}")
            continue
        problems += check_field(label, found[0].get("version", []), expected)
    return problems


def report(problems, ok_message):
    if problems:
        for problem in problems:
            print(f"release-versions: {problem}", file=sys.stderr)
        return 1
    print(f"release-versions: ok: {ok_message}")
    return 0


def main(argv):
    root = (
        pathlib.Path(argv[1]) if len(argv) > 1 else pathlib.Path(__file__).resolve().parent.parent
    )
    if not root.is_dir():
        print(
            f"release-versions: cannot check: root {str(root)!r} is not a directory",
            file=sys.stderr,
        )
        return 1
    try:
        expected = workspace_version(read(root, "Cargo.toml"))
    except (OSError, ValueError) as err:
        return report([f"Cargo.toml: cannot read the workspace version: {err}"], "")
    problems = []
    try:
        problems += lock_problems(read(root, "Cargo.lock"), expected)
    except (OSError, ValueError) as err:
        problems.append(f"Cargo.lock: cannot read: {err}")
    for rel, parser in SHIPPED:
        try:
            values = PARSERS[parser](read(root, rel))
        except (OSError, ValueError, TypeError, AttributeError, KeyError) as err:
            problems.append(f"{rel}: cannot read the version: {err}")
            continue
        problems += check_field(rel, values, expected)
    return report(
        problems,
        f"{expected} in Cargo.toml matches {len(SCRIBE_PACKAGES)} Scribe lockfile packages "
        f"and {len(SHIPPED)} shipped manifest fields",
    )


if __name__ == "__main__":
    sys.exit(main(sys.argv))
