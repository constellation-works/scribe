#!/usr/bin/env bash
# scripts/check-dependency-direction.sh [root] — STD-02 R1–R6, R16, R17, R39 for this workspace.
#
# `root` defaults to the repository; scripts/tests/check-gate.sh points it at
# fixture trees.
#
# Three layers of checks, from manifests and Rust source files alone (no build,
# no network, no jq, no perl), so the gate runs in `make ci-fast`. Needs cargo
# (for `cargo metadata --offline --no-deps --format-version 1`) and python3
# (with the shared Rust lexer in scripts/direction_lex.py):
#
#   1. Crate edges. Workspace members and their dependency package identities,
#      kinds and targets come from `cargo metadata --offline --no-deps
#      --format-version 1`. Every workspace crate needs a policy below. A crate
#      may depend only on the internal crates in its allowlist, and never on the
#      external crates in its banlist. Dev-dependencies (`kind == "dev"`) are
#      exempt; normal and build dependencies across all targets are checked. A
#      crate without a policy fails the check, so a new member forces a
#      decision.
#   2. Module edges inside a crate: source bans over non-test sources through
#      scripts/direction_lex.py for what a crate edge and clippy.toml cannot
#      express (one module's mechanism inside a crate, the app order, the
#      core's root places). `std::fs`, `std::env`, `std::net`, `std::process`,
#      `mpsc::channel` and `rusqlite::Connection::open*` are enforced by
#      clippy.toml (STD-02 R6). A `super::` path counts as the `crate::` path it
#      names, so a relative import meets the same rules.
#   3. Unit import cycles and declared in-layer orders (STD-02 R6, R39): the
#      import graph between workspace crates (from `cargo metadata`), between
#      the top-level modules of each crate, and between the modules of each
#      layer/directory (via scripts/direction_lex.py) must be acyclic, and every
#      layer with more than about ten units obeys its declared order in
#      ARCHITECTURE.md.
#
# The crates, the declared layer orders and these guards are written down in
# ARCHITECTURE.md, from the architecture spec's Guards section
# (docs/design/0-scribe/specs/architecture.md); change them and this script in
# the same commit (STD-02 R6).
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
cd "${1:-$SCRIPT_DIR/..}"

PREFIX="scribe"
fail=0

err() {
  echo "dependency-direction: $*" >&2
  fail=1
}

for tool in cargo python3; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "dependency-direction: cannot run: $tool not found" >&2
    exit 2
  fi
done

# stdout is the JSON the readers below parse. Cargo's warnings (a resolver
# advisory, say) stay on stderr, and a failure's Cargo diagnostic is printed
# there by cargo itself, so no warning can reach the parser (ORB-29295).
if ! metadata=$(cargo metadata --offline --no-deps --format-version 1); then
  echo "dependency-direction: cannot run: cargo metadata failed" >&2
  exit 2
fi

# --- 1. crate policies -------------------------------------------------------
# policy <crate>  -> sets ALLOWED (internal deps) and BANNED (external deps)
policy() {
  case "$1" in
    scribe-store)
      # The only crate that touches the data root and scribe.db; uses rusqlite
      # only through cw-sqlite's re-export.
      ALLOWED=""
      BANNED="clap tracing-subscriber anstream anstyle termcolor terminal_size crossterm owo-colors
        colored rusqlite"
      ;;
    scribe-tools)
      # Functions of host files, bytes and text. It depends on the store for
      # the capture position a window resumes from and the record shapes.
      ALLOWED="scribe-store"
      BANNED="clap tracing-subscriber anstream anstyle termcolor terminal_size crossterm owo-colors
        colored rusqlite cw-sqlite tempfile"
      ;;
    scribe-core)
      ALLOWED="scribe-store scribe-tools"
      # The use cases reach files and scribe.db only through the store. Its
      # tests may stage database states with rusqlite: dev-dependencies are
      # exempt (cargo metadata dependencies with kind == "dev" are skipped).
      BANNED="clap tracing-subscriber anstream anstyle termcolor terminal_size crossterm owo-colors
        colored rusqlite cw-sqlite rustix tempfile"
      ;;
    scribe)
      # The CLI reaches scribe.db through scribe_core::Store; its tests may
      # stage database states with rusqlite as a dev-dependency. Composition,
      # the tools and the audit guard live in the core (ORB-27921 step 3).
      ALLOWED="scribe-core"
      BANNED="rusqlite cw-sqlite"
      ;;
    *) return 1 ;;
  esac
}

contains() { # contains <word> <space-separated list>
  local word="$1" item
  for item in $2; do [[ "$item" == "$word" ]] && return 0; done
  return 1
}

# Workspace crates and their non-dev dependency package identities come from
# `cargo metadata --offline --no-deps --format-version 1`.
current_crate=""
current_manifest=""
current_has_policy=0
while IFS=$'\t' read -r record crate val; do
  if [[ "$record" == "CRATE" ]]; then
    current_crate="$crate"
    current_manifest="$val"
    if policy "$crate"; then
      current_has_policy=1
    else
      current_has_policy=0
      err "crate '$crate' ($val) has no policy; add one here and a row in ARCHITECTURE.md"
    fi
  elif [[ "$record" == "DEP" && "$current_has_policy" -eq 1 && "$crate" == "$current_crate" ]]; then
    if [[ "$val" == "$PREFIX" || "$val" == "$PREFIX"-* ]]; then
      contains "$val" "$ALLOWED" ||
        err "$crate must not depend on internal crate $val ($current_manifest)"
    elif contains "$val" "$BANNED"; then
      err "$crate must not depend on $val (banned for this crate) ($current_manifest)"
    fi
  fi
done < <(python3 -IB - <<'PY' 3<<<"$metadata"
import json, os

with os.fdopen(3, encoding="utf-8") as fh:
    meta = json.load(fh)

root = os.getcwd()
members = set(meta.get("workspace_members") or [])
packages = [
    pkg for pkg in meta["packages"]
    if not members or pkg["id"] in members
]
packages.sort(key=lambda package: os.path.relpath(package["manifest_path"], root))

for pkg in packages:
    rel_manifest = os.path.relpath(pkg["manifest_path"], root)
    print(f"CRATE\t{pkg['name']}\t{rel_manifest}")
    seen = set()
    for dep in pkg.get("dependencies", []):
        if dep.get("kind") == "dev":
            continue
        dep_pkg = dep["name"]
        if dep_pkg not in seen:
            seen.add(dep_pkg)
            print(f"DEP\t{pkg['name']}\t{dep_pkg}")
PY
)

# --- 2 & 3. filesystem guards, module bans, cycles and in-layer orders -------
STORE=crates/scribe-store/src
CORE=crates/scribe-core/src
CLI=crates/scribe/src
TOOLS=crates/scribe-tools/src

# scribe-core's apps (ORB-27921 step 2; ARCHITECTURE.md, the architecture
# spec §Apps): every directory under app/ is in the order below, and an app
# imports only apps earlier in it, and only through what that app's mod.rs
# exports (`crate::app::entry::Item`), never a flow file
# (`crate::app::entry::flow::…`). A new app fails until it is given a place.
APP_ORDER='tag mark memory entry proposal session transcript group search message context
  brief hook init update work store'
for shared in common shared util; do
  [[ -e "$CORE/app/$shared" ]] &&
    err "app/$shared: code two apps need goes to the lower one, to runtime or to the tools"
done

# The core's root modules are its places (ARCHITECTURE.md). lib.rs declares a
# file module (`mod x;`, any visibility, not test-only) only for one of them,
# so a new root module fails until it is given a place here and in the docs.
ROOT_PLACES="app composition config runtime"

# Retired paths stay retired (R17). List a path here when you delete a module.
for retired in \
  crates/scribe/src/command.rs \
  crates/scribe/src/tests/command.rs \
  crates/scribe-core/src/fsio.rs \
  crates/scribe-core/src/store.rs \
  crates/scribe-core/src/tests/fsio.rs \
  crates/scribe-core/src/tests/store.rs \
  crates/scribe-core/src/note.rs \
  crates/scribe-core/src/query.rs \
  crates/scribe-core/src/tests/note.rs \
  crates/scribe-core/src/tests/query.rs \
  crates/scribe/src/command/note.rs \
  crates/scribe/src/command/tests/note.rs \
  crates/scribe/src/models.rs \
  crates/scribe/src/models \
  crates/scribe/src/tests/models.rs \
  crates/scribe/src/tests/codex_models.rs \
  crates/scribe/src/app.rs \
  crates/scribe/src/tests/app.rs \
  crates/scribe/src/commands/ports.rs \
  crates/scribe/src/commands/hook/tests/payload.rs \
  crates/scribe/src/commands/hook/project.rs \
  crates/scribe/src/commands/hook/group_turns \
  crates/scribe/src/audit_middleware.rs \
  crates/scribe/src/tests/audit_middleware.rs \
  crates/scribe/src/commands/hook/session_start.rs \
  crates/scribe/src/commands/hook/stop.rs \
  crates/scribe/src/commands/hook/session_end.rs \
  crates/scribe/src/commands/hook/codex.rs \
  crates/scribe-store/src/init.rs \
  crates/scribe-store/src/db.rs \
  crates/scribe-store/src/db \
  crates/scribe-store/src/seed.rs \
  crates/scribe-store/src/fsio.rs \
  crates/scribe-store/src/tests/fsio.rs \
  crates/scribe-store/src/write.rs \
  crates/scribe-store/src/codec.rs \
  crates/scribe-store/src/archive.rs \
  crates/scribe-store/src/rebuild.rs \
  crates/scribe-store/src/repo.rs \
  crates/scribe-store/src/documents.rs \
  crates/scribe-store/src/ids.rs \
  crates/scribe-store/src/sessions.rs \
  crates/scribe-store/src/memory.rs \
  crates/scribe-store/src/tags.rs \
  crates/scribe-store/src/marks.rs \
  crates/scribe-store/src/pickups.rs \
  crates/scribe-store/src/candidates.rs \
  crates/scribe-store/src/audit.rs \
  crates/scribe-store/src/repository/sessions.rs \
  crates/scribe-store/src/repository/sessions/export.rs \
  crates/scribe-store/src/repository/memory.rs \
  crates/scribe-store/src/repository/groups.rs \
  crates/scribe/src/output/payload.rs \
  crates/scribe/src/output/payload \
  crates/scribe/src/output/render.rs \
  crates/scribe/src/output/render \
  crates/scribe/src/output/color.rs \
  crates/scribe/src/output/printable.rs \
  crates/scribe/src/output/usage.rs \
  crates/scribe-core/src/cases \
  crates/scribe-domain; do
  [[ -e "$retired" ]] && err "retired path exists again: $retired"
done
# ORB-27707 step 4 and ORB-27921: scribe-core's business modules left for
# the store's contracts, scribe-tools and the apps, and its store/ module
# became scribe-store. A module file under scribe-core with one of these
# names is a copy that should be in one of those.
for module in action activity annotation ask brief capture checks claim consistency \
  control entry error group handoff instruction memory message models origin pass proposal \
  provider record redact search session tag text transcript trigger verbatim voice \
  store testing; do
  for retired in "crates/scribe-core/src/$module.rs" "crates/scribe-core/src/$module"; do
    [[ -e "$retired" ]] &&
      err "retired path exists again: $retired (now in scribe-store, scribe-tools or an app)"
  done
done

# Declared in-layer orders (STD-02 R39: layers with > ~10 units; app/ is
# enforced with its mod.rs-only reach-in check in section 2). Each order, like
# APP_ORDER and BANNED, is a whitespace-separated list that may span lines.
STORE_ORDER='snapshot tx export seed sign_in worker'
CONTRACTS_ORDER='catalog provider record session entry handoff tag action group mark memory message
  proposal'
REPOSITORY_ORDER='sealed catalog id init_target tombstone stamp document message memory entry
  group mark pickup proposal session tag'
TOOLS_ORDER='activity_output fs anchor host origin text voice marker project payload transcript
  window memory_refresh session_distill'
COMMANDS_ORDER='instruction store brief entry export group hook init update mark memory
  proposal search message context session status summaries work tag transcript plugin'
OUTPUT_ORDER='common entry export group hook init update mark memory proposal search message
  context session catch_up status store tag transcript brief plugin'

if ! APP_ORDER="$APP_ORDER" \
  STORE_ORDER="$STORE_ORDER" \
  CONTRACTS_ORDER="$CONTRACTS_ORDER" \
  REPOSITORY_ORDER="$REPOSITORY_ORDER" \
  TOOLS_ORDER="$TOOLS_ORDER" \
  COMMANDS_ORDER="$COMMANDS_ORDER" \
  OUTPUT_ORDER="$OUTPUT_ORDER" \
  ROOT_PLACES="$ROOT_PLACES" \
  python3 -IB - "$SCRIPT_DIR" 3<<<"$metadata" <<'PY'
import collections
import json
import os
import re
import sys

sys.path.insert(0, sys.argv[1])
import direction_lex as lex

errors = []


def err(msg):
    errors.append(msg)


with os.fdopen(3, encoding="utf-8") as fh:
    meta = json.load(fh)

ROOT = os.getcwd()
STORE = "crates/scribe-store/src"
CORE = "crates/scribe-core/src"
CLI = "crates/scribe/src"
TOOLS = "crates/scribe-tools/src"

# Reading the clock: the contracts and the tools take a time as an argument.
CLOCK_RX = (
    r"(^|[^A-Za-z0-9_])(now_utc|now_local)\("
    r"|(OffsetDateTime|SystemTime|Instant|Utc|Local)::now([^A-Za-z0-9_]|$)"
)

_raw_cache = {}
_clean_cache = {}
_nocomment_cache = {}
_scan_cache = {}


def read_raw(path):
    if path not in _raw_cache:
        with open(path, encoding="utf-8") as fh:
            _raw_cache[path] = fh.read()
    return _raw_cache[path]


def read_clean(path):
    if path not in _clean_cache:
        _clean_cache[path] = lex.strip_comments_and_strings(read_raw(path))
    return _clean_cache[path]


def read_nocomment(path):
    if path not in _nocomment_cache:
        _nocomment_cache[path] = lex.strip_comments(read_raw(path))
    return _nocomment_cache[path]


def read_scanned(path, base_mod=(), test_support=True):
    key = (path, tuple(base_mod), test_support)
    if key not in _scan_cache:
        _scan_cache[key] = lex.scan_file(read_raw(path), base_mod, test_support)
    return _scan_cache[key]


def iter_rs_files(path, exclude_tests=True):
    if os.path.isfile(path):
        if path.endswith(".rs"):
            yield path
        return
    if not os.path.isdir(path):
        return
    for directory, dirs, files in os.walk(path):
        if exclude_tests:
            dirs[:] = sorted(subdir for subdir in dirs if subdir != "tests")
        else:
            dirs.sort()
        for filename in sorted(files):
            if filename.endswith(".rs"):
                yield os.path.join(directory, filename)


def file_mod_parts(src_dir, fp):
    rel = os.path.relpath(fp, src_dir)[:-3].split(os.sep)
    if rel[-1] == "mod":
        return rel[:-1]
    if len(rel) == 1 and rel[0] in ("lib", "main"):
        return []
    return rel


def ban(path, pattern, msg, keep_strings=False):
    rx = re.compile(pattern)
    hits = []
    for fp in iter_rs_files(path):
        text = read_nocomment(fp) if keep_strings else read_clean(fp)
        raw_lines = read_raw(fp).splitlines()
        for lineno, line in enumerate(text.splitlines(), 1):
            if rx.search(line):
                shown = raw_lines[lineno - 1] if lineno <= len(raw_lines) else line
                hits.append(f"{fp}:{lineno}:{shown}")
    if hits:
        print("\n".join(hits), file=sys.stderr)
        err(msg)


# SQL comments stay visible; quoted values and identifiers are not statements.
# Match complete double-quoted identifiers first as a unit, so an apostrophe
# inside one cannot start a single-quoted value. Doubled quotes escape delimiters.
SQL_QUOTED_RX = re.compile(
    r"--[^\n]*|/\*.*?\*/|('(?:[^']|'')*'|\"(?:[^\"]|\"\")*\")",
    re.DOTALL,
)


def mask_sql_values(sql):
    # Same length, so match offsets still locate the source line; NUL is neither
    # whitespace nor an identifier character, so masked text joins no keyword.
    return SQL_QUOTED_RX.sub(
        lambda matched: "\0" * len(matched.group(0)) if matched.group(1) else matched.group(0), sql
    )


def ban_sql(path, pattern, msg):
    # Match each literal's decoded SQL, not Rust escape spelling, comments or
    # single-quoted SQL values.
    rx = re.compile(pattern, re.IGNORECASE)
    hits = []
    for fp in iter_rs_files(path):
        source = read_raw(fp)
        raw_lines = source.splitlines()
        for tok in lex.tokenize(source):
            value = lex.unquote_rust_string(tok)
            if value is None:
                continue
            value = mask_sql_values(value)
            raw = lex.RAW_STR_PREFIX_RE.match(tok.text)
            suffix = '"' + raw.group(1) if raw else '"'
            for matched in rx.finditer(value):
                lineno = tok.line
                # Decode prefixes at source line boundaries to locate the SQL
                # keyword even when earlier escapes change the value's length.
                for boundary in (pos for pos, char in enumerate(tok.text) if char == "\n"):
                    prefix = tok.text[:boundary]
                    if not raw and prefix.endswith("\\"):
                        prefix = prefix[:-1]
                    decoded = lex.unquote_rust_string(tok._replace(text=prefix + suffix))
                    if decoded is not None and len(decoded) <= matched.start():
                        lineno += 1
                    else:
                        break
                shown = raw_lines[lineno - 1]
                hits.append(f"{fp}:{lineno}:{shown}")
    if hits:
        print("\n".join(hits), file=sys.stderr)
        err(msg)


def ban_crate(path, pattern, msg):
    rx = re.compile(pattern)
    hits = []
    for fp in iter_rs_files(path):
        mod_parts = file_mod_parts(CORE, fp)
        resolved = lex.resolve_super_text(read_raw(fp), mod_parts)
        for lineno, line in enumerate(resolved.splitlines(), 1):
            if rx.search(line):
                hits.append(f"{fp}:{lineno}:{line}")
    if hits:
        print("\n".join(hits), file=sys.stderr)
        err(msg)


# --- 2. module bans (through scripts/direction_lex.py) ----------------------

# The crate edges keep the use cases out of scribe-store, and rusqlite out
# of every crate but the store. std::fs, std::env, std::net and std::process
# are enforced by clippy.toml (STD-02 R6).

# scribe-core's app order: an app imports only lower apps, through their mod.rs.
app_order = os.environ["APP_ORDER"].split()
app_rank = {name: idx for idx, name in enumerate(app_order)}
app_hits = []
apps_dir = os.path.join(CORE, "app")
if os.path.isdir(apps_dir):
    for entry in sorted(os.listdir(apps_dir)):
        full = os.path.join(apps_dir, entry)
        if os.path.isdir(full) and entry not in app_rank:
            app_hits.append(f"{CORE}/app/{entry}: app {entry} has no place in the app order")


# Called after the shared resolver is defined in section 3b.
def check_app_imports(facades):
    for fp in iter_rs_files(apps_dir):
        rel = os.path.relpath(fp, apps_dir)
        parts = rel.split(os.sep)
        if len(parts) < 2 or parts[0] not in app_rank:
            continue
        src = parts[0]
        refs, _ = extract_resolved_refs(fp, CORE, facades.aliases, facades, keep_self=True)
        seen_app_refs = set()
        for _, res, line in refs:
            if len(res) < 2 or res[0] != "app":
                continue
            target = res[1]
            rest = res[2:]
            if target == src:
                continue
            if target not in app_rank:
                key = ("unknown", line, target)
                if key not in seen_app_refs:
                    seen_app_refs.add(key)
                    app_hits.append(f"{fp}:{line}: {src} imports unknown app {target}")
                continue
            if app_rank[target] >= app_rank[src]:
                key = ("order", line, target)
                if key not in seen_app_refs:
                    seen_app_refs.add(key)
                    app_hits.append(
                        f"{fp}:{line}: {src} imports {target}, which is not lower in the app order"
                    )
            if rest == ["rule"] or (len(rest) >= 2 and re.match(r"^[a-z_]", rest[0])):
                rest_s = "::" + "::".join(rest)
                key = ("reach", line, target, rest_s)
                if key not in seen_app_refs:
                    seen_app_refs.add(key)
                    app_hits.append(
                        f"{fp}:{line}: {src} reaches into {target}{rest_s}: import what its mod.rs exports"
                    )


# cases/ is retired.
ban_crate(
    CORE,
    r"crate::cases(::|[^A-Za-z0-9_]|$)",
    "cases/ is retired: a use case lives in its app under app/",
)
ban(
    CLI,
    r"scribe_core::cases(::|[^A-Za-z0-9_]|$)",
    "cases/ is retired: call the app's exec through scribe_core::app::<app>",
)

# scribe-tools: no scribe_core, no Store::write, no clock, no randomness; the
# socket ban is clippy.toml's.
ban(
    TOOLS,
    r"scribe_core(::|[^A-Za-z0-9_]|$)",
    "scribe-tools must not name scribe_core: the core calls the tools",
)
ban(TOOLS, r"Store::write|\.write\(\s*\|", "scribe-tools must not write the store")
ban(TOOLS, CLOCK_RX, "scribe-tools must not read the clock: take the time as an argument")
ban(
    TOOLS,
    r"(^|[^A-Za-z0-9_])(rand|fastrand|getrandom|uuid)::",
    "scribe-tools must not draw randomness",
)

# Inside scribe-store: codec/ converts bytes and does no I/O.
codec_dir = os.path.join(STORE, "codec")
if os.path.isdir(STORE) and not os.path.isfile(os.path.join(codec_dir, "mod.rs")):
    err(f"{codec_dir[len('crates/'):]}/mod.rs is missing: update this guard with the file")
codec_io_msg = "scribe-store/src/codec converts bytes; it must not do I/O"
ban(codec_dir, r"(^|[^A-Za-z0-9_])cw_fs([^A-Za-z0-9_]|$)", codec_io_msg)

# Composition builds the context the apps run against; it imports no app.
ban_crate(
    os.path.join(CORE, "composition.rs"),
    r"crate::app(::|[^A-Za-z0-9_]|$)",
    "composition.rs must not import the apps",
)

# The lower units cannot name Store, even without an import.
ban(os.path.join(STORE, "repository"), r"\bStore\b", "repository/ does not name Store")
ban(os.path.join(STORE, "legacy"), r"\bStore\b", "legacy/ does not name Store")

# Only the SQLite driver names the SQLite libraries.
for fp in iter_rs_files(STORE, exclude_tests=False):
    if os.path.relpath(fp, STORE).startswith(os.path.join("driver", "sqlite") + os.sep):
        continue
    ban(
        fp,
        r"\b(rusqlite|cw_sqlite)\b",
        "only scribe-store's driver/sqlite/ uses cw-sqlite and rusqlite",
    )

# A statement that changes the schema appears only in a migration step under
# driver/sqlite/schema/. Whitespace in the decoded SQL separates keywords;
# Rust line continuations themselves remove the newline and indentation.
SQL_GAP = r"\s+"
SQL_START = r"(?<![A-Za-z0-9_])"
SCHEMA_RX = (
    SQL_START + r"(?:CREATE|ALTER|DROP)" + SQL_GAP
    + r"(?:TEMP(?:ORARY)?" + SQL_GAP + r")?"
    + r"(?:TABLE|INDEX|UNIQUE" + SQL_GAP + r"INDEX|TRIGGER|VIEW|VIRTUAL" + SQL_GAP + r"TABLE)"
    + r"(?![A-Za-z0-9_])"
)
schema_dir = os.path.join(STORE, "driver", "sqlite", "schema")
for fp in iter_rs_files(STORE):
    if fp.startswith(schema_dir + os.sep):
        continue
    ban_sql(
        fp,
        SCHEMA_RX,
        f"{fp[len('crates/') :]}: a statement that changes the schema belongs in a step under scribe-store's driver/sqlite/schema/",
    )

ban(
    STORE,
    r"PRAGMA\s+(journal_mode|synchronous|busy_timeout|user_version|secure_delete|wal_checkpoint)|\.busy_timeout\(|PersistWal",
    "scribe-store must open, configure, checkpoint and migrate scribe.db only through cw-sqlite",
    keep_strings=True,
)

# driver/file.rs imports nothing of the store but its error.
files_rs = os.path.join(STORE, "driver", "file.rs")
if os.path.isfile(files_rs):
    scanned = read_scanned(files_rs, ["driver", "file"])
    raw_lines = read_raw(files_rs).splitlines()
    files_hits = []
    seen_lines = set()
    for stmt in scanned.use_stmts:
        if stmt.is_test_only:
            continue
        for segs, _alias in stmt.paths:
            if segs and segs[0] in ("crate", "super"):
                res = lex.resolve_path(segs, stmt.mod_path)
                if not (res and res[0] == "error"):
                    if stmt.line not in seen_lines:
                        seen_lines.add(stmt.line)
                        shown = raw_lines[stmt.line - 1] if stmt.line <= len(raw_lines) else ""
                        files_hits.append(f"{files_rs}:{stmt.line}:{shown}")
                    break
    for ip in scanned.inline_paths:
        if ip.is_test_only:
            continue
        if ip.segments and ip.segments[0] in ("crate", "super"):
            res = lex.resolve_path(ip.segments, ip.mod_path)
            if not (res and res[0] == "error"):
                if ip.line not in seen_lines:
                    seen_lines.add(ip.line)
                    shown = raw_lines[ip.line - 1] if ip.line <= len(raw_lines) else ""
                    files_hits.append(f"{files_rs}:{ip.line}:{shown}")
    if files_hits:
        print("\n".join(files_hits), file=sys.stderr)
        err(
            "scribe-store/src/driver/file.rs: the cw-fs adapter imports nothing of the store but its error"
        )

# Only the store, project scaffold and updater use cw-fs.
install_rs = os.path.join(CORE, "app", "init", "install.rs")
update_rs = os.path.join(CORE, "app", "update", "flow.rs")
for root_dir in (CORE, CLI, TOOLS):
    for fp in iter_rs_files(root_dir):
        if fp in (install_rs, update_rs):
            continue
        ban(
            fp,
            r"(^|[^A-Za-z0-9_])cw_fs([^A-Za-z0-9_]|$)",
            f"{fp[len('crates/'):]}: only the store, project scaffold and updater use cw-fs",
        )

for root_dir in (CORE, CLI, TOOLS):
    ban(
        root_dir,
        r"(^|[^A-Za-z0-9_])cw_sqlite([^A-Za-z0-9_]|$)",
        "only scribe-store's driver/sqlite/ uses cw-sqlite",
    )

# contract/ holds record shapes only: no check_* and no clock.
contracts_dir = os.path.join(STORE, "contract")
ban(
    contracts_dir,
    r"(^|[^A-Za-z0-9_])fn\s+check_",
    "scribe-store/src/contracts: a contract decides nothing (no check_* function)",
)
ban(contracts_dir, CLOCK_RX, "scribe-store/src/contracts: a contract reads no clock")

# Rendering never reaches back up; the binary reaches core only through public surface.
ban(
    os.path.join(CLI, "output"),
    r"crate::(app|cli|command)",
    "output must not import app, cli or command",
)
ban(
    CLI,
    r"(^|[^A-Za-z0-9_])scribe_(domain|store|tools)::",
    "the binary must not name scribe_domain, scribe_store or scribe_tools: it reaches them through scribe_core",
)
ban(
    CLI,
    r"scribe_core::runtime(::|[^A-Za-z0-9_]|$)",
    "the binary must not name scribe_core::runtime: the runtime is internal to the core",
)

# Persisted shapes never fabricate a timestamp on read (R16).
ban(
    "crates",
    r'serde\(default *= *"[A-Za-z_:]*(now|now_utc)"',
    "a persisted timestamp must not default to the current time",
    keep_strings=True,
)


# --- 3a. Workspace crate dependency graph (from cargo metadata) -------------
def workspace_dep_target(dep, member_by_instance):
    """Return the workspace member node a Cargo metadata dependency targets, or None."""
    if dep.get("source") is not None:
        return None
    dep_path = dep.get("path")
    if not dep_path:
        return None
    return member_by_instance.get(
        (dep["name"], os.path.normpath(os.path.join(ROOT, dep_path)))
    )


members = set(meta.get("workspace_members") or [])
workspace_packages = [
    pkg for pkg in meta["packages"] if not members or pkg["id"] in members
]
workspace_packages.sort(key=lambda package: os.path.relpath(package["manifest_path"], ROOT))

workspace_nodes = []
member_by_instance = {}
for pkg in workspace_packages:
    node = (pkg["name"], pkg["id"])
    workspace_nodes.append(node)
    pkg_dir = os.path.normpath(os.path.dirname(os.path.join(ROOT, pkg["manifest_path"])))
    member_by_instance[(pkg["name"], pkg_dir)] = node

crate_edges = collections.defaultdict(set)
crate_edge_loc = {}

for pkg in workspace_packages:
    src_node = (pkg["name"], pkg["id"])
    rel_manifest = os.path.relpath(pkg["manifest_path"], ROOT)
    for dep in pkg.get("dependencies", []):
        if dep.get("kind") == "dev":
            continue
        dst_node = workspace_dep_target(dep, member_by_instance)
        if dst_node is not None:
            crate_edges[src_node].add(dst_node)
            crate_edge_loc.setdefault((src_node, dst_node), rel_manifest)


def find_cycles(nodes, edges):
    """Return deterministic elementary cycle paths for every SCC with a cycle."""
    index = {}
    lowlink = {}
    stack = []
    on_stack = set()
    sccs = []
    counter = [0]

    def strongconnect(node):
        index[node] = lowlink[node] = counter[0]
        counter[0] += 1
        stack.append(node)
        on_stack.add(node)
        for successor in sorted(edges.get(node, ())):
            if successor not in index:
                strongconnect(successor)
                lowlink[node] = min(lowlink[node], lowlink[successor])
            elif successor in on_stack:
                lowlink[node] = min(lowlink[node], index[successor])
        if lowlink[node] == index[node]:
            scc = []
            while True:
                successor = stack.pop()
                on_stack.remove(successor)
                scc.append(successor)
                if successor == node:
                    break
            if len(scc) > 1 or (len(scc) == 1 and node in edges.get(node, ())):
                sccs.append(sorted(scc))

    for node in sorted(nodes):
        if node not in index:
            strongconnect(node)

    cycles = []
    for scc in sorted(sccs):
        scc_set = set(scc)
        start = scc[0]
        queue = collections.deque()
        parent = {}
        found = None
        for nxt in sorted(edges.get(start, ())):
            if nxt == start:
                found = [start, start]
                break
            if nxt in scc_set and nxt not in parent:
                parent[nxt] = start
                queue.append(nxt)
        while found is None and queue:
            cur = queue.popleft()
            for nxt in sorted(edges.get(cur, ())):
                if nxt == start:
                    path = [start]
                    node = cur
                    rev = []
                    while node != start:
                        rev.append(node)
                        node = parent[node]
                    path.extend(reversed(rev))
                    path.append(start)
                    found = path
                    break
                if nxt in scc_set and nxt not in parent:
                    parent[nxt] = cur
                    queue.append(nxt)
        if found:
            cycles.append(found)
    return cycles


for cyc in find_cycles(workspace_nodes, crate_edges):
    locs = ", ".join(
        crate_edge_loc.get((cyc[pos], cyc[pos + 1]), "")
        for pos in range(len(cyc) - 1)
    )
    names = " -> ".join(node[0] for node in cyc)
    err(f"crate import cycle: {names} ({locs})")


# --- 3b. Import resolution via scripts/direction_lex.py ---------------------
def expand_alias(path, aliases):
    if path and path[0] in aliases:
        return aliases[path[0]] + path[1:]
    return path


def resolve_to_crate(segs, mod_parts, aliases, facades=None):
    """Return every module path a crate-relative path can name (usually one)."""
    res = lex.resolve_path(segs, mod_parts)
    if res is None:
        return []
    res = expand_alias(res, aliases)
    if res and facades is not None and res[0] in facades.table:
        return facades.expand(res)
    return [res]


def collect_root_aliases(src_dir, top_units):
    """Collect unambiguous top-level re-exports in lib.rs / main.rs."""
    candidates = collections.defaultdict(set)
    for root_file in ("lib.rs", "main.rs"):
        fp = os.path.join(src_dir, root_file)
        if not os.path.isfile(fp):
            continue
        scanned = read_scanned(fp, ())
        for stmt in scanned.use_stmts:
            if stmt.is_test_only or stmt.brace_depth != 0:
                continue
            for segs, binding in lex.flatten_use_tokens(
                stmt.tree_toks, keep_absolute=True
            ):
                # Rust 2024 resolves a leading `::` from the extern prelude,
                # never from a same-named root module.
                if not segs or segs[0] == lex.ABSOLUTE_PATH_SEGMENT:
                    continue
                seg_list = list(segs)
                if seg_list[0] == "crate":
                    seg_list = seg_list[1:]
                if len(seg_list) >= 2 and seg_list[0] in top_units and seg_list[-1] != "*":
                    alias = lex.bound_use_name(seg_list, binding)
                    if alias is not None and alias not in top_units:
                        candidates[alias].add(tuple(seg_list))
    return {
        alias: list(next(iter(targets)))
        for alias, targets in candidates.items()
        if len(targets) == 1
    }


def has_non_test_rs(directory):
    for _r, dirs, files in os.walk(directory):
        dirs[:] = [subdir for subdir in dirs if subdir != "tests"]
        if any(filename.endswith(".rs") for filename in files):
            return True
    return False


def list_units(directory, is_crate_root):
    units = set()
    if not os.path.isdir(directory):
        return units
    skip_files = {"lib.rs", "main.rs"} if is_crate_root else {"mod.rs"}
    skip_dirs = {"tests", "bin"} if is_crate_root else {"tests"}
    for entry in os.listdir(directory):
        if entry.startswith("."):
            continue
        full = os.path.join(directory, entry)
        if os.path.isdir(full):
            if entry not in skip_dirs and has_non_test_rs(full):
                units.add(entry)
        elif entry.endswith(".rs") and entry not in skip_files:
            units.add(entry[:-3])
    return units


class RootFacades:
    """Inline root facades and the modules their re-exports are defined in."""

    DEPTH = 8

    def __init__(self, src_dir, aliases):
        self.src_dir = src_dir
        self.aliases = aliases
        self.table = {}
        self.scanned_modules = {}
        self.collect()

    def collect(self):
        for root_file in ("lib.rs", "main.rs"):
            fp = os.path.join(self.src_dir, root_file)
            if not os.path.isfile(fp):
                continue
            scanned = read_scanned(fp, ())
            for inline_mod in scanned.inline_mods:
                if inline_mod.is_test_only or len(inline_mod.path) != 1:
                    continue
                body_toks = scanned.code[inline_mod.body_tok_start : inline_mod.body_tok_end]
                if not lex.is_facade_body(body_toks):
                    continue
                self.table[inline_mod.path[0]] = self.reexports(scanned, inline_mod.path)

    def reexports(self, scanned, facade_path):
        named, globs = {}, []
        for stmt in scanned.use_stmts:
            if stmt.is_test_only or stmt.mod_path != facade_path:
                continue
            for segs, binding in stmt.paths:
                res = lex.resolve_path(segs, facade_path)
                if segs and segs[-1] == "*":
                    globs.append(res[:-1] if res else None)
                else:
                    name = lex.bound_use_name(segs, binding)
                    if name is not None:
                        named[name] = res
        return named, globs

    def module_scanned(self, parts):
        key = tuple(parts)
        if key not in self.scanned_modules:
            base = os.path.join(self.src_dir, *parts)
            found = None
            for fp in (base + ".rs", os.path.join(base, "mod.rs")):
                if parts and os.path.isfile(fp):
                    found = read_scanned(fp, parts)
                    break
            self.scanned_modules[key] = found
        return self.scanned_modules[key]

    def is_module(self, parts):
        base = os.path.join(self.src_dir, *parts)
        return bool(parts) and (os.path.isfile(base + ".rs") or os.path.isdir(base))

    def expand(self, res, depth=0):
        if depth > self.DEPTH:
            return []
        named, globs = self.table[res[0]]
        name, tail = res[1:2], res[2:]
        if not name:
            return []
        if name[0] in named:
            target = named[name[0]]
            return [] if target is None else self.locate(self.alias(target) + tail, depth)[1]
        found, external = [], False
        for glob in globs:
            if glob is None:
                external = True
                continue
            ok, paths = self.locate(self.alias(glob) + name + tail, depth)
            if ok:
                found.extend(paths)
        if found:
            return found
        if len(globs) == 1 and not external and globs[0] is not None:
            return [self.alias(globs[0]) + name + tail]
        return []

    def alias(self, path):
        return expand_alias(path, self.aliases)

    def locate(self, path, depth):
        for split in range(len(path) - 1, 0, -1):
            if self.is_module(path[:split]):
                module, name, tail = path[:split], path[split], path[split + 1 :]
                break
        else:
            return False, [path]
        scanned = self.module_scanned(module)
        if depth > self.DEPTH or scanned is None:
            return False, [path]
        if self.defines(module, name):
            return True, [path]
        globs = []
        for stmt in scanned.use_stmts:
            if stmt.is_test_only or stmt.brace_depth != 0:
                continue
            for segs, binding in stmt.paths:
                if segs and segs[-1] == "*":
                    globs.append(segs)
                elif lex.bound_use_name(segs, binding) == name:
                    return True, self.follow(segs, module, tail, depth)
        found = []
        for segs in globs:
            res = lex.resolve_path(segs, module)
            if res is None:
                continue
            ok, paths = self.locate(self.alias(res[:-1]) + [name] + tail, depth + 1)
            if ok:
                found.extend(paths)
        return (True, found) if found else (False, [path])

    def defines(self, module, name):
        scanned = self.module_scanned(module)
        return scanned is not None and (
            name in scanned.item_defs or self.is_module(module + [name])
        )

    def follow(self, segs, module, tail, depth):
        res = lex.resolve_path(segs, module)
        if res is None:
            return []
        if res and res[0] in self.aliases:
            return self.locate(self.aliases[res[0]] + res[1:] + tail, depth + 1)[1]
        if res and res[0] in self.table:
            return self.expand(res + tail, depth + 1)
        return self.locate(res + tail, depth + 1)[1]


def extract_resolved_refs(fp, src_dir, aliases, facades=None, *, keep_self=False):
    mod_parts = file_mod_parts(src_dir, fp)
    scanned = read_scanned(fp, mod_parts)
    refs = []
    for stmt in scanned.use_stmts:
        if stmt.is_test_only:
            continue
        paths = stmt.paths_keep_self if keep_self else stmt.paths
        for segs, _binding in paths:
            for res in resolve_to_crate(segs, stmt.mod_path, aliases, facades):
                refs.append((list(stmt.mod_path), res, stmt.line))
    for ip in scanned.inline_paths:
        if ip.is_test_only:
            continue
        for res in resolve_to_crate(ip.segments, ip.mod_path, aliases, facades):
            refs.append((list(ip.mod_path), res, ip.line))
    return refs, scanned


class AppFacades(RootFacades):
    """A whole compatibility module also exposes its app internals to the importer."""

    def expand(self, res, depth=0):
        if len(res) == 1 or res[1] in ("self", "*"):
            named, globs = self.table[res[0]]
            paths = [target for target in named.values() if target]
            paths.extend(glob + ["*"] for glob in globs if glob)
            return paths
        return super().expand(res, depth)


# Include aliases of facade items (e.g. pub use proposal::close_retired_tag_candidates).
app_facades = AppFacades(CORE, {})
app_facades.aliases = collect_root_aliases(
    CORE, list_units(CORE, is_crate_root=True) | set(app_facades.table)
)
check_app_imports(app_facades)
if app_hits:
    print("\n".join(app_hits), file=sys.stderr)
    err(
        "scribe-core's app order: an app imports only lower apps, through their mod.rs (ARCHITECTURE.md)"
    )


def resolve_impl_target(imp, scanned, file_mod, aliases, facades=None):
    """Resolve an inherent `impl`'s target path to crate-relative segments."""
    segs = imp.target_segments
    if not segs:
        return []
    if segs[0] in ("crate", "super", "self"):
        return resolve_to_crate(segs, imp.mod_path, aliases, facades)
    ident = segs[0]
    if len(segs) == 1 and ident in scanned.item_defs and imp.mod_path == file_mod:
        return [list(imp.mod_path) + [ident]]
    globs = []
    for stmt in scanned.use_stmts:
        if stmt.is_test_only:
            continue
        if stmt.mod_path != imp.mod_path and stmt.mod_path != imp.mod_path[: len(stmt.mod_path)]:
            continue
        for use_segs, binding in stmt.paths:
            if not use_segs:
                continue
            if use_segs[-1] == "*":
                globs.append((use_segs[:-1], stmt.mod_path))
            elif lex.bound_use_name(use_segs, binding) == ident:
                return [
                    res + list(segs[1:])
                    for res in resolve_to_crate(use_segs, stmt.mod_path, aliases, facades)
                ]
    if len(segs) == 1:
        out = []
        for glob_segs, mod_path in globs:
            for res in resolve_to_crate(glob_segs, mod_path, aliases, facades):
                out.append(res + [ident])
        return out
    return []


def receiver_may_be_handle(code, idx, handle_names):
    """False when the call at `code[idx]` is provably on a type other than the handle.

    Only a type-named receiver can be ruled out without type inference: a
    capitalised path segment before `.` or `::` (`Local.run()`, `Local::run()`).
    Variables, call results, `Self` and constant-like names stay possible.
    """
    recv = code[idx - 2] if idx >= 2 else None
    if recv is None or recv.kind not in ("IDENT", "RAW_IDENT"):
        return True
    name = lex.canonical_ident(recv.text)
    if name in handle_names or name == "Self":
        return True
    return not (name[:1].isupper() and not name.isupper())


def file_calls_any_method(scanned, methods, handle_names):
    """True when non-test tokens invoke `.m(` or `::m(` for any name in `methods`.

    A call whose receiver is a different named type does not reach the handle
    (`handle_names` are the spellings the file may use for it).
    """
    if not methods:
        return False
    code = scanned.code
    length = len(code)
    for idx in range(1, length - 1):
        if idx in scanned.test_only_code_indices:
            continue
        tok = code[idx]
        if tok.kind not in ("IDENT", "RAW_IDENT"):
            continue
        if lex.canonical_ident(tok.text) not in methods:
            continue
        prev = code[idx - 1]
        if prev.kind != "PUNCT" or prev.text not in (".", "::"):
            continue
        nxt = code[idx + 1]
        if nxt.kind == "PUNCT" and (
            nxt.text == "("
            or (
                nxt.text == "::"
                and idx + 2 < length
                and code[idx + 2].kind == "PUNCT"
                and code[idx + 2].text == "<"
            )
        ):
            if receiver_may_be_handle(code, idx, handle_names):
                return True
    return False


def _type_alias_target(code, eq_idx, names):
    """Alias target's last path segment when `code[eq_idx]` is `=` of `type X<...> = path;`."""
    length = len(code)
    probe = eq_idx + 1
    last = None
    while probe < length:
        tok = code[probe]
        if tok.kind == "PUNCT" and tok.text == "::":
            probe += 1
        elif tok.kind in ("IDENT", "RAW_IDENT"):
            last = lex.canonical_ident(tok.text)
            probe += 1
            if probe < length and code[probe].kind == "PUNCT" and code[probe].text == "::":
                continue
            break
        else:
            return None
    if last is None or last not in names or probe >= length:
        return None
    end = code[probe]
    return last if end.kind == "PUNCT" and end.text in (";", "<") else None


def _type_alias_eq(code, name_idx):
    """Index of the `=` in `type NAME<...> = ...;`, or None when there is none.

    Generic parameters may hold `=` (`A = super::ReadOnly`), `->`
    (`F: Fn() -> u8`) and, inside a `{ ... }` const block, `>=` comparisons.
    The scan tracks bracket depth, does not read the `>` of `->` as a closer,
    and ignores `<` and `>` inside braces, where they are operators or balanced
    turbofish. A `;` at depth 0, or a closer with nothing open, ends the scan
    first: a trait's `type Item<'a>;` has no alias `=`.
    """
    depth = 0
    braces = 0
    for probe in range(name_idx + 1, len(code)):
        tok = code[probe]
        if tok.kind != "PUNCT":
            continue
        text = tok.text
        if depth == 0 and text == "=":
            return probe
        if text == ">" and code[probe - 1].kind == "PUNCT" and code[probe - 1].text == "-":
            continue
        if braces and text in ("<", ">"):
            continue
        if text in ("<", "(", "[", "{"):
            depth += 1
            if text == "{":
                braces += 1
        elif text in (">", ")", "]", "}"):
            depth -= 1
            if text == "}":
                braces -= 1
            if depth < 0:
                return None
        elif text == ";" and depth == 0:
            return None
    return None


def handle_spellings(scanned, type_name):
    """Names a non-test file binds the parent-defined `type_name` to.

    Itself, `use ... as` aliases and `type X<...> = path;` aliases, followed
    through chains (`use super::T as A; use self::A as B;`, `type H = A;`) to a
    fixpoint. Test-only items bind nothing the production code sees.
    """
    names = {type_name}
    code = scanned.code
    aliases = []
    for stmt in scanned.use_stmts:
        if stmt.is_test_only:
            continue
        for use_segs, binding in stmt.paths:
            if use_segs and binding and binding != lex.ANONYMOUS_ALIAS:
                aliases.append((use_segs[-1], binding))
    type_alias_eqs = []
    for idx in range(len(code) - 3):
        if idx in scanned.test_only_code_indices:
            continue
        tok = code[idx]
        if tok.kind != "IDENT" or tok.text != "type":
            continue
        name_tok = code[idx + 1]
        if name_tok.kind not in ("IDENT", "RAW_IDENT"):
            continue
        eq_idx = _type_alias_eq(code, idx + 1)
        if eq_idx is not None:
            type_alias_eqs.append((lex.canonical_ident(name_tok.text), eq_idx))
    changed = True
    while changed:
        changed = False
        for source, binding in aliases:
            if source in names and binding not in names:
                names.add(binding)
                changed = True
        for binding, eq_idx in type_alias_eqs:
            if binding not in names and _type_alias_target(code, eq_idx, names):
                names.add(binding)
                changed = True
    return names


DECLARED_ORDERS = {
    ("scribe-store", ("store",)): os.environ["STORE_ORDER"].split(),
    ("scribe-store", ("contract",)): os.environ["CONTRACTS_ORDER"].split(),
    ("scribe-store", ("repository",)): os.environ["REPOSITORY_ORDER"].split(),
    ("scribe-tools", ()): os.environ["TOOLS_ORDER"].split(),
    ("scribe", ("command",)): os.environ["COMMANDS_ORDER"].split(),
    ("scribe", ("output",)): os.environ["OUTPUT_ORDER"].split(),
}

# Store layout spec (docs/design/0-scribe/specs/store-layout.md, Unit rules).
# The crate-root re-exports resolve to their defining layer. Digest and
# redaction share a level, so neither may depend on the other.
STORE_LEVELS = (
    "contract",
    "error",
    "digest redact",
    "driver",
    "codec",
    "repository",
    "legacy",
    "store",
)
STORE_RANK = {
    unit: rank for rank, level in enumerate(STORE_LEVELS) for unit in level.split()
}
STORE_UNIT_RULES = {
    "driver": " (driver/ sets a storage mechanism up)",
    "codec": " (codec/ converts bytes and does no I/O)",
}


def check_store_units(file_refs, src_dir):
    for fp, refs in sorted(file_refs.items()):
        mod_parts = file_mod_parts(src_dir, fp)
        if not mod_parts or mod_parts[0] not in STORE_RANK:
            continue
        unit = mod_parts[0]
        reported = set()
        for _mp, res, lineno in refs:
            if not res:
                continue
            # Store is also recognized in small fixtures without the root re-export.
            target = "store" if res[0] == "Store" else res[0]
            if target == unit or (lineno, target) in reported:
                continue
            above = target in STORE_RANK and STORE_RANK[target] >= STORE_RANK[unit]
            codec_io = unit == "codec" and target == "driver"
            if above or codec_io:
                reported.add((lineno, target))
                rule = STORE_UNIT_RULES.get(unit, "")
                err(
                    f"{fp}:{lineno}: {unit}/ cannot import {target}/ under the store unit rules{rule}"
                )


# --- 3c. Walk every crate and every module directory ------------------------
for pkg in workspace_packages:
    crate_name = pkg["name"]
    crate_dir = os.path.relpath(os.path.dirname(pkg["manifest_path"]), ROOT)
    src_dir = os.path.join(crate_dir, "src")
    if not os.path.isdir(src_dir):
        continue

    top_units = list_units(src_dir, is_crate_root=True)
    aliases = collect_root_aliases(src_dir, top_units)
    facades = RootFacades(src_dir, aliases)
    if crate_name == "scribe-store" and "contract" in top_units and "session" not in aliases:
        aliases["session"] = ["contract", "session"]

    file_refs = {}
    file_lines = {}
    file_scanned = {}
    inline_units = collections.defaultdict(set)
    for directory, dirs, files in os.walk(src_dir):
        dirs[:] = sorted(subdir for subdir in dirs if subdir not in ("tests", "bin"))
        for filename in sorted(files):
            if filename.endswith(".rs"):
                fp = os.path.join(directory, filename)
                file_refs[fp], scanned = extract_resolved_refs(fp, src_dir, aliases, facades)
                file_scanned[fp] = scanned
                file_lines[fp] = read_raw(fp).splitlines()
                for inline_mod in scanned.inline_mods:
                    if inline_mod.is_test_only:
                        continue
                    body_toks = scanned.code[inline_mod.body_tok_start : inline_mod.body_tok_end]
                    facade = len(inline_mod.path) == 1 and lex.is_facade_body(body_toks)
                    if not facade or (crate_name, ()) in DECLARED_ORDERS:
                        inline_units[inline_mod.path[:-1]].add(inline_mod.path[-1])

    if crate_name == "scribe-store":
        check_store_units(file_refs, src_dir)

    scopes = [()]
    for directory, dirs, _files in os.walk(src_dir):
        dirs[:] = sorted(subdir for subdir in dirs if subdir not in ("tests", "bin"))
        rel = os.path.relpath(directory, src_dir)
        if rel != ".":
            scopes.append(tuple(rel.split(os.sep)))

    scopes = sorted(set(scopes) | set(inline_units))
    for prefix in scopes:
        base_dir = os.path.join(src_dir, *prefix) if prefix else src_dir
        units = list_units(base_dir, is_crate_root=(len(prefix) == 0)) | inline_units[prefix]
        scope_label = crate_name + ("::" + "::".join(prefix) if prefix else "")
        order = DECLARED_ORDERS.get((crate_name, prefix))

        if order is not None:
            rank = {unit: pos for pos, unit in enumerate(order)}
            for unit in sorted(units):
                if unit not in rank:
                    err(
                        f"{scope_label}: module '{unit}' has no place in the declared order (ARCHITECTURE.md)"
                    )

        if len(units) < 2 and order is None:
            continue

        edges = collections.defaultdict(set)
        edge_loc = {}
        order_violations = []

        parent_impl_types = set()
        parent_reexports = collections.defaultdict(set)
        # A child declared only under a test-only cfg is absent from the normal
        # build, so an unqualified head of that name in the parent is not a
        # module-relative path (it names an extern crate or other binding).
        prod_children = set()
        test_children = set()
        sibling_impl_methods = collections.defaultdict(lambda: collections.defaultdict(set))
        if prefix:
            for fp, scanned in sorted(file_scanned.items()):
                mp = tuple(file_mod_parts(src_dir, fp))
                if mp == prefix:
                    for fm in scanned.file_mods:
                        if fm.brace_depth != 0:
                            continue
                        (test_children if fm.is_test_only else prod_children).add(fm.name)
                    for stmt in scanned.use_stmts:
                        if (
                            stmt.is_test_only
                            or stmt.mod_path != prefix
                            # The lexer records brace depth within the file, so
                            # a module-scope use is at depth zero regardless of
                            # the module's path in the crate.
                            or stmt.brace_depth != 0
                        ):
                            continue
                        for segs, binding in lex.flatten_use_tokens(
                            stmt.tree_toks, keep_absolute=True
                        ):
                            # Rust 2024 resolves a leading `::` from the extern
                            # prelude, never from a same-named child module.
                            # An anonymous import (`as _`) binds no parent name.
                            alias_name = lex.bound_use_name(segs, binding)
                            if (
                                not segs
                                or segs[0] == lex.ABSOLUTE_PATH_SEGMENT
                                or alias_name is None
                            ):
                                continue
                            # An unqualified head naming a child module is a
                            # module-relative path, as in `pub use entries::Record;`
                            # (Rust 2018 uniform paths): resolve it as `self::`.
                            if (
                                segs[0] in units
                                and segs[0] not in ("crate", "self", "super")
                                and not (
                                    segs[0] in test_children and segs[0] not in prod_children
                                )
                            ):
                                segs = ("self",) + tuple(segs)
                            for res in resolve_to_crate(segs, prefix, aliases, facades):
                                if (
                                    len(res) > len(prefix)
                                    and tuple(res[: len(prefix)]) == prefix
                                    and res[len(prefix)] in units
                                ):
                                    parent_reexports[alias_name].add(res[len(prefix)])
                for imp in scanned.inherent_impls:
                    if imp.is_test_only:
                        continue
                    targets = resolve_impl_target(imp, scanned, mp, aliases, facades)
                    if imp.mod_path == prefix:
                        for res in targets:
                            if len(res) == len(prefix) + 1 and tuple(res[: len(prefix)]) == prefix:
                                parent_impl_types.add(res[len(prefix)])
                    elif (
                        len(imp.mod_path) > len(prefix)
                        and tuple(imp.mod_path[: len(prefix)]) == prefix
                    ):
                        owner_u = imp.mod_path[len(prefix)]
                        if owner_u in units:
                            for res in targets:
                                if (
                                    len(res) == len(prefix) + 1
                                    and tuple(res[: len(prefix)]) == prefix
                                    and res[len(prefix)] not in units
                                ):
                                    sibling_impl_methods[res[len(prefix)]][owner_u].update(
                                        imp.methods
                                    )

        for fp, refs in sorted(file_refs.items()):
            for mp, res, lineno in refs:
                if len(mp) <= len(prefix) or tuple(mp[: len(prefix)]) != prefix:
                    continue
                src_u = mp[len(prefix)]
                if src_u not in units:
                    continue
                if len(res) <= len(prefix) or tuple(res[: len(prefix)]) != prefix:
                    continue
                dst_u = res[len(prefix)]
                if dst_u in units:
                    target_units = [dst_u]
                else:
                    target_units = sorted(parent_reexports.get(dst_u, ()))
                    if dst_u in sibling_impl_methods:
                        for owner_u, methods in sorted(sibling_impl_methods[dst_u].items()):
                            if dst_u not in parent_impl_types:
                                if owner_u not in target_units:
                                    target_units.append(owner_u)
                            elif (
                                (len(res) > len(prefix) + 1 and res[len(prefix) + 1] in methods)
                                or file_calls_any_method(
                                    file_scanned[fp],
                                    methods,
                                    handle_spellings(file_scanned[fp], dst_u),
                                )
                            ):
                                if owner_u not in target_units:
                                    target_units.append(owner_u)
                for target_u in target_units:
                    if target_u != src_u:
                        edges[src_u].add(target_u)
                        loc = f"{fp}:{lineno}"
                        edge_loc.setdefault((src_u, target_u), loc)
                        if order is not None and src_u in rank and target_u in rank:
                            if rank[target_u] >= rank[src_u]:
                                order_violations.append((fp, lineno, src_u, target_u))

        for cyc in find_cycles(units, edges):
            locs = ", ".join(
                edge_loc.get((cyc[pos], cyc[pos + 1]), "")
                for pos in range(len(cyc) - 1)
            )
            err(f"{scope_label} import cycle: {' -> '.join(cyc)} ({locs})")

        seen_ord = set()
        for fp, lineno, src_u, dst_u in order_violations:
            key = (fp, lineno, src_u, dst_u)
            if key in seen_ord:
                continue
            seen_ord.add(key)
            err(
                f"{fp}:{lineno}: {scope_label}: {src_u} imports {dst_u}, which is not lower in the declared order (ARCHITECTURE.md)"
            )

# --- 3d. scribe-core's root modules (ROOT_PLACES, ARCHITECTURE.md) ------------
lib_rs = "crates/scribe-core/src/lib.rs"
if os.path.isfile(lib_rs):
    scanned = read_scanned(lib_rs, ())
    places = set(os.environ["ROOT_PLACES"].split())
    undeclared = False
    for fm in scanned.file_mods:
        if fm.brace_depth != 0 or fm.is_test_only or fm.name in places:
            continue
        undeclared = True
        err(
            f"{lib_rs}:{fm.line}: lib.rs declares the root module {fm.name}, which is not one of the places"
        )
    if undeclared:
        err(
            "scribe-core's root modules: a new root module needs a place (ROOT_PLACES here, ARCHITECTURE.md)"
        )

if errors:
    for msg in errors:
        print(f"dependency-direction: {msg}", file=sys.stderr)
    sys.exit(1)
PY
then
  fail=1
fi

if [[ "$fail" -eq 0 ]]; then
  echo "dependency-direction: ok"
fi
exit "$fail"
