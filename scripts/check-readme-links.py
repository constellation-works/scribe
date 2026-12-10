#!/usr/bin/env python3
"""scripts/check-readme-links.py [root] — STD-09 R12 & R17: every relative link,
heading anchor and image path in README.md and every root and docs/ Markdown
file that STD-09 R15 covers resolves on the checked-out tree.

Checked: Markdown links and images, reference definitions, and the href, src
and srcset attributes of HTML tags. A fragment is checked against the target
Markdown file's headings and anchors (or the document's own when path is empty).
Not checked: URLs with a scheme or host (http, https, mailto, ...), which need
the network.

Paths must match the case on disk. A name that resolves only on a
case-insensitive filesystem (macOS) fails here, as it would on the Linux runner.

`root` defaults to the repository; scripts/tests/check-gates.sh points it at
fixture trees.
"""

from html import unescape
import os
from pathlib import Path, PurePosixPath
import re
import sys
import unicodedata
from urllib.parse import unquote, urlsplit


CODE_SPAN = re.compile(r"(?<!`)(`+)(?!`)(.+?)(?<!`)\1(?!`)", re.DOTALL)
# A backtick fence line carries no backtick after it: "```x```" is a code span.
FENCE_OPEN = re.compile(r"^\s*(`{3,}(?=[^`]*$)|~{3,})")
YAML_FRONTMATTER = re.compile(r"\A---\n.*?\n---(?:\n|\Z)", re.DOTALL)
LINK = re.compile(
    r"!?\[(?:[^\[\]\\]|\\.|\[[^\[\]]*\])*\]"
    r"\(\s*(?:<(?P<angle>[^>\n]+)>|"
    r"(?P<plain>(?:[^\s()\\]|\\.|\([^()]*\))+))"
    r"(?:\s+(?:\"[^\"]*\"|'[^']*'|\([^()]*\)))?\s*\)"
)
REFERENCE = re.compile(r"^ {0,3}\[([^]\n]+)\]:\s*(?:<([^>\n]+)>|(\S+))", re.MULTILINE)
# A tag runs to its closing `>`, which a quoted attribute value may contain.
TAG = re.compile(r"""<[A-Za-z](?:"[^"]*"|'[^']*'|[^'">])*>""")
# Attributes are read in order, so a quoted value is never taken for an attribute name.
ATTRIBUTE = re.compile(
    r"""\s([A-Za-z_:][-A-Za-z0-9_:.]*)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?"""
)
LINKED_ATTRIBUTES = ("href", "src", "srcset")
NAMED_ANCHOR = re.compile(
    r"""<[A-Za-z][^>]*?\s(?:id|name)\s*=\s*["']([^"']+)["']""", re.IGNORECASE
)
ATX_HEADING = re.compile(r"^ {0,3}#{1,6}(?:[ \t]+(.*?))?(?:[ \t]+#+)?[ \t]*$")
SETEXT_UNDERLINE = re.compile(r" {0,3}(?:=+|-+)[ \t]*")

ROOT_AGENT_FILES = {"AGENTS.md", "CLAUDE.md", "GEMINI.md"}


def blank(match):
    """Replace a match with spaces, keeping its newlines so offsets and line numbers hold."""
    return re.sub(r"[^\n]", " ", match.group())


def mask(text):
    """Blank YAML frontmatter, HTML comments and fenced code blocks, which are not live links."""
    text = YAML_FRONTMATTER.sub(blank, text, count=1)
    text = re.sub(r"<!--.*?-->", blank, text, flags=re.DOTALL)
    lines = text.splitlines(keepends=True)
    fence = None
    for index, line in enumerate(lines):
        if fence:
            lines[index] = re.sub(r"[^\n]", " ", line)
            if re.match(r"^\s*" + re.escape(fence[0]) + "{" + str(fence[1]) + r",}\s*$", line):
                fence = None
        elif FENCE_OPEN.match(line):
            marker = FENCE_OPEN.match(line)[1]
            fence = (marker[0], len(marker))
            lines[index] = re.sub(r"[^\n]", " ", line)
    return "".join(lines)


def slug_of(heading):
    """The GitHub anchor for a heading: rendered text, lowercased, spaces to hyphens."""
    text = heading.replace("`", "")
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"<[^>]*>", "", text)
    text = re.sub(r"(?<!\w)(_+)(.+?)\1(?!\w)", r"\2", text)
    text = unescape(text.replace("*", "").replace("~", "")).strip().lower()
    kept = "".join(
        char for char in text if char in " -_" or unicodedata.category(char)[0] in "LNM"
    )
    return kept.replace(" ", "-")


def anchors(text):
    """Every anchor a fragment may name: heading slugs, deduplicated the way GitHub does,
    plus explicit id and name attributes."""
    masked = mask(text)
    lines = masked.splitlines()
    result = set()
    for index, line in enumerate(lines):
        heading = None
        atx = ATX_HEADING.match(line)
        if atx:
            heading = atx[1] or ""
        elif (
            index
            and SETEXT_UNDERLINE.fullmatch(line)
            and lines[index - 1].strip()
            and not ATX_HEADING.match(lines[index - 1])
        ):
            heading = lines[index - 1].strip()
        if heading is None:
            continue
        base = slug_of(heading)
        candidate, suffix = base, 0
        while candidate in result:
            suffix += 1
            candidate = f"{base}-{suffix}"
        result.add(candidate)
    result.update(NAMED_ANCHOR.findall(masked))
    return result


def exact_path(root, relative):
    """The path under root that `relative` names exactly, or None when a component is
    missing, differs in case, or leaves the root."""
    parts = PurePosixPath(os.path.normpath(relative)).parts
    if ".." in parts:
        return None
    current = root
    for part in parts:
        try:
            names = os.listdir(current)
        except OSError:
            return None
        if part not in names:
            return None
        current = current / part
    return current


def destinations(text):
    """(offset, destination) for every link, image, reference definition and HTML
    href, src or srcset in the masked text."""
    code_free = CODE_SPAN.sub(blank, text)
    code_free = re.sub(r"\\\[", "  ", code_free)
    found = []
    for match in LINK.finditer(code_free):
        found.append((match.start(), match["angle"] or match["plain"]))
    for match in REFERENCE.finditer(code_free):
        found.append((match.start(), match[2] or match[3]))
    for tag in TAG.finditer(code_free):
        for attribute in ATTRIBUTE.finditer(tag.group()):
            name = attribute[1].lower()
            value = next((group for group in attribute.groups()[1:] if group is not None), None)
            if name not in LINKED_ATTRIBUTES or value is None:
                continue
            if name == "srcset":
                # Candidates are comma-separated; each is a URL then an optional descriptor.
                for candidate in value.split(","):
                    tokens = candidate.split()
                    if tokens:
                        found.append((tag.start(), tokens[0]))
            else:
                found.append((tag.start(), value))
    return found


def check_destination(root, document, destination, anchor_cache):
    """Return (error, internal). `error` is a message when the destination does not resolve,
    else None; `internal` is False for an external URL, which is not checked."""
    destination = unescape(re.sub(r"\\(.)", r"\1", destination.strip()))
    url = urlsplit(destination)
    if url.scheme or url.netloc:
        return None, False
    path = unquote(url.path)
    if path:
        if path.startswith("/"):
            relative = path.lstrip("/")
        else:
            doc_dir = document.parent.relative_to(root).as_posix()
            relative = path if doc_dir == "." else f"{doc_dir}/{path}"
        target = exact_path(root, relative)
        if target is None:
            return f"missing link target: {destination}", True
    else:
        target = document
    if url.fragment and target.is_file() and target.suffix.lower() in (".md", ".markdown"):
        if target not in anchor_cache:
            anchor_cache[target] = anchors(target.read_text(encoding="utf-8"))
        if unquote(url.fragment) not in anchor_cache[target]:
            return f"missing heading anchor: {destination}", True
    return None, True


def collect_documents(root):
    """Return README.md followed by all root and docs/ Markdown files covered by STD-09 R15."""
    documents = [root / "README.md"]
    for path in sorted(root.glob("*.md")):
        if not path.is_file() or path.name == "README.md" or path.name in ROOT_AGENT_FILES:
            continue
        if path.name == "CHANGELOG.md":
            # CHANGELOG.md is compiled at release time and holds a narrowed §R15 debt.
            lines = path.read_text(encoding="utf-8").splitlines()
            if not lines or lines[0] != "---":
                continue
        documents.append(path)

    docs_dir = root / "docs"
    if docs_dir.is_dir():
        for path in sorted(docs_dir.rglob("*.md")):
            if not path.is_file():
                continue
            parts = path.relative_to(root).parts
            if len(parts) >= 2 and parts[1] == "standards":
                continue
            if len(parts) >= 3 and parts[1] == "design" and parts[2] == "_templates":
                continue
            documents.append(path)
    return documents


def check(root):
    readme = root / "README.md"
    if not readme.is_file():
        print("readme-links: README.md is missing", file=sys.stderr)
        return 1

    documents = collect_documents(root)
    anchor_cache = {}
    errors = []
    checked = 0
    for document in documents:
        rel_doc = document.relative_to(root).as_posix()
        text = document.read_text(encoding="utf-8")
        masked = mask(text)
        for offset, destination in destinations(masked):
            error, internal = check_destination(root, document, destination, anchor_cache)
            if internal:
                checked += 1
            if error:
                line = masked.count("\n", 0, offset) + 1
                errors.append(f"{rel_doc}:{line}: {error}")

    for error in errors:
        print(error, file=sys.stderr)
    if errors:
        print(
            f"readme-links: {len(errors)} broken references across root/docs "
            "(add or fix the path, anchor or case; STD-09 R12, R17)",
            file=sys.stderr,
        )
        return 1
    print(f"readme-links: ok ({checked} relative references across {len(documents)} files)")
    return 0


if __name__ == "__main__":
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent
    sys.exit(check(root.resolve()))
