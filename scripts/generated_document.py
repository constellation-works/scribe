"""Shared metadata handling for generated documents."""

from datetime import date
import re


def existing(path, date_pattern):
    """Return the body and dates when the existing frontmatter is recognized."""
    if not path.is_file():
        return None
    text = path.read_text(encoding="utf-8")
    match = re.match(
        r"---\n(?:.*\n)*?created_date: (" + date_pattern + r")\n"
        r"(?:.*\n)*?updated_date: (" + date_pattern + r")\n(?:.*\n)*?---\n\n",
        text,
    )
    if not match:
        return None
    return text[match.end() :], match.group(1), match.group(2)


def render(body, current, doc_type, summary):
    """Render frontmatter, preserving dates until the body changes."""
    today = date.today().isoformat()
    if current is None:
        created, updated = today, today
    else:
        old_body, created, updated = current
        if old_body != body:
            updated = today
    return "\n".join(
        [
            "---",
            f"type: {doc_type}",
            f"summary: {summary}",
            f"created_date: {created}",
            f"updated_date: {updated}",
            "---",
            "",
            body,
        ]
    )


def is_current(path, body, current, doc_type, summary):
    """True when the file is exactly the document a run would render, frontmatter included.

    Comparing only the body let a stale summary or type pass the check; the whole file must match.
    """
    if current is None:
        return False
    return path.read_text(encoding="utf-8") == render(body, current, doc_type, summary)
