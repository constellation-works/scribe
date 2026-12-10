#!/usr/bin/env python3
"""Generate docs/INDEX.md from STD-09 R15 frontmatter summaries.

Omit feature design folders under docs/design/<feature>/ and link
docs/design/FEATURES.md once instead (STD-09 R16). Verify required
R15/R29 frontmatter fields on every indexed document.
"""

import argparse
from datetime import date
from pathlib import Path
import re
import sys

ROOT_EXEMPT = {"README.md", "AGENTS.md", "CLAUDE.md", "GEMINI.md"}
DATE_RE = re.compile(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$")
LEGACY_KEYS = {"created", "updated", "last_updated"}
MULTI_SENTENCE_RE = re.compile(r"(?<!e\.g)(?<!i\.e)[a-z0-9)][.!?]\s+[A-Z]")

INDEX_TYPE = "reference"
INDEX_SUMMARY = (
    "Generated index of root and docs/ project documents covered by STD-09 R15,"
    " linking the feature board once in place of feature design folders."
)


def parse_frontmatter(path):
    """Return parsed frontmatter dict, raising ValueError when invalid or incomplete."""
    text = path.read_text(encoding="utf-8")
    lines = text.splitlines()
    if not lines or lines[0] != "---" or "---" not in lines[1:]:
        raise ValueError("missing YAML frontmatter")
    end_idx = lines.index("---", 1)
    fields = {}
    for line in lines[1:end_idx]:
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        match = re.match(r"^([A-Za-z0-9_-]+):\s*(.*)$", line)
        if not match:
            continue
        key, value = match.groups()
        value = value.strip()
        if len(value) >= 2 and value[0] in {"'", '"'} and value[0] == value[-1]:
            if value[0] == '"':
                value = value[1:-1].replace('\\"', '"')
            else:
                value = value[1:-1]
        fields[key] = value
    return fields


def validate_frontmatter(path, rel_path):
    """Validate STD-09 R15 and R29 frontmatter keys and return (doc_type, summary)."""
    fields = parse_frontmatter(path)
    for legacy in sorted(LEGACY_KEYS & fields.keys()):
        raise ValueError(f"{rel_path}: forbidden legacy frontmatter key '{legacy}' (STD-09 R29)")
    doc_type = fields.get("type", "").strip()
    summary = fields.get("summary", "").strip()
    created = fields.get("created_date", "").strip()
    updated = fields.get("updated_date", "").strip()
    if not doc_type:
        raise ValueError(f"{rel_path}: missing frontmatter 'type' (STD-09 R15)")
    if not summary:
        raise ValueError(f"{rel_path}: missing frontmatter 'summary' (STD-09 R15)")
    if MULTI_SENTENCE_RE.search(summary):
        raise ValueError(f"{rel_path}: 'summary' must be one sentence (STD-09 R15)")
    if not DATE_RE.fullmatch(created):
        raise ValueError(
            f"{rel_path}: missing or invalid 'created_date' YYYY-MM-DD (STD-09 R29)"
        )
    if not DATE_RE.fullmatch(updated):
        raise ValueError(
            f"{rel_path}: missing or invalid 'updated_date' YYYY-MM-DD (STD-09 R29)"
        )
    return doc_type, summary


def collect_documents(root):
    """Return sorted relative paths from root for every §R15 document included in docs/INDEX.md."""
    docs = []
    for path in sorted(root.glob("*.md")):
        if not path.is_file() or path.name in ROOT_EXEMPT:
            continue
        if path.name == "CHANGELOG.md":
            # CHANGELOG.md is compiled only during release prep (AGENTS.md) and carries a
            # narrowed §R15 debt until it gains frontmatter.
            lines = path.read_text(encoding="utf-8").splitlines()
            if not lines or lines[0] != "---":
                continue
        docs.append(path.relative_to(root))

    docs_dir = root / "docs"
    if docs_dir.is_dir():
        for path in sorted(docs_dir.rglob("*.md")):
            if not path.is_file():
                continue
            rel = path.relative_to(root)
            parts = rel.parts
            if rel.as_posix() == "docs/INDEX.md":
                continue
            if len(parts) >= 2 and parts[1] == "standards":
                continue
            # Omit feature design folders (docs/design/<feature>/...) and _templates;
            # top-level docs/design/*.md (FEATURES.md, CONVENTIONS.md) stay included.
            if len(parts) >= 4 and parts[1] == "design":
                continue
            docs.append(rel)
    return sorted(docs, key=lambda p: p.as_posix())


def render_index(root):
    """Build the Markdown body of docs/INDEX.md."""
    rows = []
    for rel in collect_documents(root):
        doc_type, summary = validate_frontmatter(root / rel, rel.as_posix())
        if rel.parts[0] == "docs":
            link_target = rel.relative_to("docs").as_posix()
        else:
            link_target = f"../{rel.as_posix()}"
        label = rel.as_posix().replace("|", r"\|")
        safe_type = doc_type.replace("|", r"\|")
        safe_summary = summary.replace("|", r"\|")
        rows.append(f"| [{label}]({link_target}) | {safe_type} | {safe_summary} |")

    lines = [
        "# Documentation index",
        "",
        "Generated by `make docs-index`.",
        "",
        "| Document | Type | Summary |",
        "| --- | --- | --- |",
        *rows,
        "",
    ]
    return "\n".join(lines)


def with_frontmatter(body, created, updated):
    """Prepend STD-09 R15/R29 YAML frontmatter to the generated body."""
    return "\n".join(
        [
            "---",
            f"type: {INDEX_TYPE}",
            f"summary: {INDEX_SUMMARY}",
            f"created_date: {created}",
            f"updated_date: {updated}",
            "---",
            "",
            body,
        ]
    )


def existing_index(index_path):
    """Return (body, created_date, updated_date) for an existing docs/INDEX.md, else None."""
    if not index_path.is_file():
        return None
    text = index_path.read_text(encoding="utf-8")
    match = re.match(
        r"---\n(?:.*\n)*?created_date: ([0-9]{4}-[0-9]{2}-[0-9]{2})\n"
        r"(?:.*\n)*?updated_date: ([0-9]{4}-[0-9]{2}-[0-9]{2})\n(?:.*\n)*?---\n\n",
        text,
    )
    if not match:
        return None
    return text[match.end():], match.group(1), match.group(2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="fail if docs/INDEX.md is stale")
    parser.add_argument(
        "root",
        nargs="?",
        default=None,
        help="repository root (defaults to parent of scripts/)",
    )
    args = parser.parse_args()
    root = Path(args.root).resolve() if args.root else Path(__file__).resolve().parent.parent

    try:
        expected = render_index(root)
    except ValueError as error:
        print(f"docs-index: {error}", file=sys.stderr)
        return 1

    index_path = root / "docs" / "INDEX.md"
    current = existing_index(index_path)
    if args.check:
        try:
            if index_path.is_file():
                validate_frontmatter(index_path, "docs/INDEX.md")
        except ValueError as error:
            print(f"docs-index: {error}", file=sys.stderr)
            return 1
        if current is None or current[0] != expected:
            print("docs-index: docs/INDEX.md is stale: run make docs-index", file=sys.stderr)
            return 1
        print(f"docs-index: ok ({len(collect_documents(root))} document(s))")
        return 0

    today = date.today().isoformat()
    if current is None:
        created, updated = today, today
    else:
        body, created, updated = current
        if body != expected:
            updated = today
    index_path.parent.mkdir(parents=True, exist_ok=True)
    index_path.write_text(with_frontmatter(expected, created, updated), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
