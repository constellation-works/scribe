"""Select the macOS skip only for a pull-request diff proven portable."""

import os
import re
import subprocess
from pathlib import Path

# Only ordinary text, pure core modules and tests qualify. In particular,
# inspect removed lines and both sides of moves, without interpreting filenames.
RISK = re.compile(
    r"macos|darwin|apple|unix|windows|linux|cfg(?:!|\s*\((?!test\)))"
    r"|target_|unsafe|libc|nix::|osstr|objc|mach_|spawn|exec|temp|daemon"
    r"|pty|tty|waitpid|unicode_normalization|extern|process|command|shell"
    r"|signal|socket|thread|timeout|path|file|dir|lock|permission|symlink"
    r"|sqlite|sandbox|std::os|\b(?:fs|env|io)\b|include_|#\[link",
    re.I,
)
MARKDOWN = r"(?:docs/|npm/)?[^/\n]+\.md|docs/.+\.md"
PURE_RUST = (
    r"crates/(?:[\w-]+-core/src/(?:app|format)/|cw-base/src/"
    r"|[\w-]+/(?:src/)?tests/)[\w./-]+\.rs"
)


def git(*args):
    return subprocess.check_output(["git", *args], timeout=30)


def text_blob(oid):
    """Decoded blob text, or None for binary or undecodable content.

    The all-zero id of an absent side (an add or a delete) has no blob and
    yields empty text, so only a side that carries content can refuse.
    """
    if not oid.strip(b"0"):
        return ""
    try:
        content = git("cat-file", "blob", oid).decode()
    except UnicodeDecodeError:
        return None
    return None if "\0" in content else content


def portable(header, filename):
    old_mode, new_mode, old, new, status = header[1:].split()
    if status not in (b"A", b"M", b"D") or {old_mode, new_mode} - {b"100644", b"000000"}:
        return False
    path = filename.decode()
    if re.fullmatch(MARKDOWN, path):
        return all(text_blob(oid) is not None for oid in (old, new))
    if not re.fullmatch(PURE_RUST, path):
        return False
    if RISK.search(path):
        return False
    for oid in (old, new):
        source = text_blob(oid)
        if source is None or RISK.search(source):
            return False
    return True


def portable_only(event, base):
    # The workflow runs this step for pull requests alone; requiring the
    # event here keeps a manual run or a branch push from narrowing either.
    if event != "pull_request":
        return False
    if not re.fullmatch("[0-9a-f]{40}", base) or base == "0" * 40:
        return False
    git("merge-base", "--is-ancestor", base, "HEAD")
    raw = git("diff", "--raw", "-z", "--no-abbrev", "--no-renames", base, "HEAD", "--")
    if not raw.endswith(b"\0"):
        return False
    items = raw[:-1].split(b"\0")
    return (
        bool(items)
        and len(items) % 2 == 0
        and all(portable(header, path) for header, path in zip(items[::2], items[1::2]))
    )


if __name__ == "__main__":
    try:
        skip = portable_only(os.getenv("GITHUB_EVENT_NAME"), os.getenv("BASE", ""))
    except (ValueError, OSError, subprocess.SubprocessError):
        print("Could not classify the complete diff. Running full CI.")
        skip = False
    with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8") as output:
        print(f"portable={str(skip).lower()}", file=output)
    print("Portable. Skip native CI." if skip else "Keep native CI.")
