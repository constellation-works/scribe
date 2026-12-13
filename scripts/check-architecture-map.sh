#!/usr/bin/env bash
# scripts/check-architecture-map.sh — STD-02 R43 & STD-09 R21/R23:
# ARCHITECTURE.md and docs/architecture/<component>.md map every unit, and the
# map matches the tree.
#
# Fails, naming the file and the unit, when:
#   (a) a workspace crate has no component page in docs/architecture/<name>.md
#       (or, for a single-crate repo without docs/architecture/, no `##`
#       heading in ARCHITECTURE.md whose first code span is the crate's name),
#       or ARCHITECTURE.md / docs/architecture/README.md lacks a link to it;
#   (b) a multi-crate repository lacks docs/architecture/README.md, or a
#       component page lacks any of the four STD-09 R23 sections (What it owns,
#       Main modules, Dependencies, Entry points);
#   (c) a top-level module of a crate (`src/<name>.rs` or `src/<name>/`;
#       `tests`, `bin` and the crate roots excluded) is not named in its crate's
#       page/section: as a top-level entry of its file tree, or as a code span
#       `<name>.rs` or `<name>/`;
#   (d) a path any architecture doc writes in code formatting does not exist: a
#       code span that looks like a path (it has a `/` or a file extension), or
#       an entry of a crate page's fenced file tree, resolved through its
#       indentation against the crate's `src/`. Placeholders (`<..>`, `$`, `*`,
#       `…`) are skipped;
#   (e) a crate root (each lib or bin target) or a top-level module file
#       (`<name>.rs`, else `<name>/mod.rs`) does not begin with a `//!` line.
#
# The crate list comes from `cargo metadata`, so a new crate or module fails
# the gate until the doc names it, with no edit here. Needs cargo and python3.
if [ -z "${BASH_VERSION:-}" ]; then
  if ! command -v bash >/dev/null 2>&1; then
    echo "architecture-map: cannot run: bash not found" >&2
    exit 2
  fi
  exec bash "$0" "$@"
  echo "architecture-map: cannot run: bash re-exec failed" >&2
  exit 2
fi
set -euo pipefail

cd "$(dirname "$0")/.."

# A workspace with no crate yet has no unit to map.
if ! compgen -G 'crates/*/Cargo.toml' >/dev/null; then
  echo "architecture-map: no crates/*/Cargo.toml yet; nothing to check"
  exit 0
fi

for tool in cargo python3; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "architecture-map: cannot run: $tool not found" >&2
    exit 2
  }
done
if ! metadata=$(cargo metadata --format-version 1 --no-deps --offline 2>/dev/null); then
  echo "architecture-map: cannot run: cargo metadata failed" >&2
  exit 2
fi

exec python3 -I -c '
import json, os, re, sys

DOC = "ARCHITECTURE.md"
ARCH_DIR = "docs/architecture"
ARCH_README = os.path.join(ARCH_DIR, "README.md")
REQUIRED_SECTIONS = ("What it owns", "Main modules", "Dependencies", "Entry points")
root = os.getcwd()
meta = json.loads(sys.argv[1])
fails = []

def fail(msg):
    fails.append(msg)

def rel(path):
    return os.path.relpath(path, root)

# --- the crates, from cargo metadata --------------------------------------
members = set(meta.get("workspace_members") or [])
crates = []
for pkg in meta["packages"]:
    if members and pkg["id"] not in members:
        continue
    crate_dir = os.path.dirname(pkg["manifest_path"])
    roots = [target["src_path"] for target in pkg["targets"]
             if any(kind in ("lib", "rlib", "cdylib", "staticlib", "dylib", "proc-macro", "bin")
                    for kind in target["kind"])]
    src = os.path.join(crate_dir, "src")
    crates.append({"name": pkg["name"], "dir": crate_dir, "src": src,
                   "roots": sorted(set(os.path.realpath(src_root) for src_root in roots))})
by_name = {crate["name"]: crate for crate in crates}

if not os.path.isfile(DOC):
    print(f"architecture-map: {DOC} is missing; it maps every crate (STD-02 R43)", file=sys.stderr)
    sys.exit(1)
root_text = open(DOC, encoding="utf-8").read()

# --- path / code-span helpers ---------------------------------------------
SPAN = re.compile(r"`([^`\n]+)`")
PATHISH = re.compile(r"[A-Za-z0-9_.][A-Za-z0-9_./-]*")
EXT = re.compile(r"\.(rs|sh|py|md|toml|yml|yaml|txt|json|lock)$")
PLACEHOLDER = re.compile(r"[<>$*…]")

def looks_like_path(text):
    return (PATHISH.fullmatch(text) is not None and not text.startswith("-")
            and ("/" in text or EXT.search(text) is not None))

def walk_paths(base):
    """Every file and directory under base, relative to it."""
    out = set()
    for dirpath, dirnames, filenames in os.walk(base):
        dirnames[:] = [dirname for dirname in dirnames if dirname not in (".git", "target")]
        for name in dirnames + filenames:
            out.add(os.path.relpath(os.path.join(dirpath, name), base))
    return out

repo_paths = None
crate_paths = {}

def exists_span(text, crate):
    global repo_paths
    path = text.rstrip("/")
    if os.path.exists(os.path.join(root, path)):
        return True
    if crate is not None:
        if any(os.path.exists(os.path.join(base, path)) for base in (crate["src"], crate["dir"])):
            return True
        if crate["name"] not in crate_paths:
            crate_paths[crate["name"]] = walk_paths(crate["dir"])
        scope = crate_paths[crate["name"]]
    else:
        if repo_paths is None:
            repo_paths = walk_paths(root)
        scope = repo_paths
    return any(known == path or known.endswith("/" + path) for known in scope)

def scan_section(doc_label, lines, start, end, crate, documented):
    in_fence = False
    stack = []  # (indent, directory path relative to src)
    for index in range(start, end):
        line = lines[index]
        lineno = index + 1
        if line.lstrip().startswith("```"):
            in_fence = not in_fence
            stack = []
            continue
        if in_fence:
            if crate is None or not line.strip() or line.lstrip().startswith("<!--"):
                continue
            indent = len(line) - len(line.lstrip(" "))
            field = re.split(r"\s{2,}", line.strip())[0]
            while stack and stack[-1][0] >= indent:
                stack.pop()
            parent = stack[-1][1] if stack else ""
            for token in field.split(" "):
                if not looks_like_path(token) and not PLACEHOLDER.search(token):
                    continue
                full = parent + token
                if not stack:
                    documented.add(re.split(r"[/.]", token)[0])
                if token.endswith("/"):
                    stack.append((indent, full))
                if PLACEHOLDER.search(full):
                    continue
                if not os.path.exists(os.path.join(crate["src"], full)):
                    fail(f"{doc_label}:{lineno}: `{crate['"'"'name'"'"']}`: the tree names "
                         f"`{full}`, which does not exist under {rel(crate['"'"'src'"'"'])}/")
            continue
        for text in SPAN.findall(line):
            if crate is not None and (text.endswith(".rs") or text.endswith("/")) \
                    and PATHISH.fullmatch(text) and "/" not in text.rstrip("/"):
                documented.add(re.split(r"[/.]", text)[0])
            if PLACEHOLDER.search(text) or not looks_like_path(text):
                continue
            if not exists_span(text, crate):
                where = f"`{crate['"'"'name'"'"']}` section" if crate is not None else "the doc"
                fail(f"{doc_label}:{lineno}: {where} names `{text}`, which does not exist")

documented = {crate["name"]: set() for crate in crates}
seen_sections = set()
split_mode = os.path.isdir(ARCH_DIR) or len(crates) > 1

if split_mode:
    root_lines = root_text.split("\n")
    scan_section(DOC, root_lines, 0, len(root_lines), None, set())
    readme_text = ""
    if len(crates) > 1:
        if not os.path.isfile(ARCH_README):
            fail(
                f"{ARCH_README} is missing (required for multi-component repositories; STD-09 R23)"
            )
        else:
            readme_text = open(ARCH_README, encoding="utf-8").read()
            readme_lines = readme_text.split("\n")
            scan_section(ARCH_README, readme_lines, 0, len(readme_lines), None, set())
    for crate in crates:
        name = crate["name"]
        page = os.path.join(ARCH_DIR, f"{name}.md")
        if f"{ARCH_DIR}/{name}.md" not in root_text:
            fail(f"{DOC} does not link component page `{ARCH_DIR}/{name}.md` (STD-09 R21)")
        if len(crates) > 1 and os.path.isfile(ARCH_README) and f"{name}.md" not in readme_text:
            fail(f"{ARCH_README} does not link component page `{name}.md` (STD-09 R23)")
        if not os.path.isfile(page):
            fail(f"{page} is missing for crate `{name}` ({rel(crate['"'"'dir'"'"'])}) (STD-09 R23)")
            continue
        seen_sections.add(name)
        page_text = open(page, encoding="utf-8").read()
        page_lines = page_text.split("\n")
        headings = {line[3:].strip() for line in page_lines if line.startswith("## ")}
        for req in REQUIRED_SECTIONS:
            if req not in headings:
                fail(f"{page} is missing required section `## {req}` (STD-09 R23)")
        scan_section(page, page_lines, 0, len(page_lines), crate, documented[name])
else:
    lines = root_text.split("\n")
    sections = []
    current = (None, 0)
    for i, line in enumerate(lines):
        if line.startswith("## "):
            sections.append((current[0], current[1], i))
            spans = SPAN.findall(line)
            current = (spans[0] if spans and spans[0] in by_name else None, i)
    sections.append((current[0], current[1], len(lines)))
    for crate_name, start, end in sections:
        crate = by_name.get(crate_name)
        if crate is not None:
            seen_sections.add(crate_name)
        scan_section(DOC, lines, start, end, crate,
                     documented[crate_name] if crate_name in documented else set())

# --- crate roots, top-level modules, and //! docs -------------------------
def first_line(path):
    try:
        with open(path, encoding="utf-8") as handle:
            return handle.readline()
    except OSError:
        return ""

def needs_doc(path, unit):
    if not first_line(path).startswith("//!"):
        fail(f"{rel(path)}: `{unit}` does not begin with a `//!` doc line")

for crate in crates:
    name = crate["name"]
    if not split_mode and name not in seen_sections:
        fail(f"{DOC}: crate `{name}` ({rel(crate['"'"'dir'"'"'])}) has no section "
             f"(a `## ` heading whose first code span is `{name}`)")
    for path in crate["roots"]:
        needs_doc(path, f"{name}: crate root {os.path.basename(path)}")
    if not os.path.isdir(crate["src"]):
        continue
    roots = set(crate["roots"])
    modules = {}
    for entry in sorted(os.listdir(crate["src"])):
        path = os.path.join(crate["src"], entry)
        if entry.startswith(".") or entry in ("tests", "bin"):
            continue
        if os.path.isdir(path):
            modules.setdefault(entry, None)
            if os.path.isfile(os.path.join(path, "mod.rs")):
                modules[entry] = modules[entry] or os.path.join(path, "mod.rs")
        elif entry.endswith(".rs") and os.path.realpath(path) not in roots:
            modules[entry[:-3]] = path
    target_doc = os.path.join(ARCH_DIR, f"{name}.md") if split_mode else DOC
    for module, path in sorted(modules.items()):
        shown = rel(path) if path else rel(os.path.join(crate["src"], module)) + "/"
        if name in seen_sections and module not in documented[name]:
            fail(
                f"{target_doc}: the `{name}` section/page does not name module `{module}` ({shown})"
            )
        if path:
            needs_doc(path, f"{name}::{module}")

# Every shipped catalog app needs its own CLI mapping and import-order row.
if split_mode and "scribe-core" in by_name and "scribe" in by_name:
    for app in ("message", "context"):
        for component in ("scribe", "scribe-core"):
            page = os.path.join(ARCH_DIR, component + ".md")
            if os.path.isfile(page) and not any(
                line.startswith(f"| `{app}` |") for line in open(page, encoding="utf-8")
            ):
                fail(f"{page}: missing catalog app `{app}`")

for message in fails:
    print(f"architecture-map: {message}", file=sys.stderr)
if fails:
    print(
        f"architecture-map: {len(fails)} problem(s); map each unit in {DOC} / {ARCH_DIR}/ "
        "(STD-02 R43, STD-09 R21/R23)",
        file=sys.stderr,
    )
    sys.exit(1)
print(f"architecture-map: ok ({len(crates)} crate(s))")
' "$metadata"
