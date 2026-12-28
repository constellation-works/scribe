#!/usr/bin/env bash
# scripts/check-dependency-direction.sh [root] — STD-02 R1–R6, R16, R17, R39 for this workspace.
# The companion check-architecture-map.sh checks app inventory and current spec paths.
#
# `root` defaults to the repository; scripts/tests/check-gate.sh points it at
# fixture trees.
#
# Three layers of checks, from manifests and Rust source files alone (no build,
# no network, no jq, no perl), so the gate runs in `make ci-fast`. Needs cargo
# (for `cargo metadata --offline --no-deps --format-version 1`) and python3
# (sections 2 and 3 are scripts/dependency_direction.py, with the shared Rust
# lexer in scripts/direction_lex.py):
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
# (docs/design/0-scribe/specs/architecture.md); change them and this script or
# its analyzer in the same commit (STD-02 R6).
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
APP_ORDER='tag mark memory entry proposal session transcript group search message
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
CONTRACTS_ORDER='provider record session entry handoff tag action group mark memory message
  proposal'
REPOSITORY_ORDER='sealed id init_target tombstone stamp document message memory entry
  group mark pickup proposal session tag'
TOOLS_ORDER='activity_output fs host origin text voice marker project payload transcript
  window memory_refresh session_distill'
COMMANDS_ORDER='instruction store brief mark entry export group hook init update memory
  proposal search message session status summaries work transcript plugin'
OUTPUT_ORDER='common entry export group hook init update mark memory proposal search message
  session catch_up status store tag transcript brief plugin'

if ! APP_ORDER="$APP_ORDER" \
  STORE_ORDER="$STORE_ORDER" \
  CONTRACTS_ORDER="$CONTRACTS_ORDER" \
  REPOSITORY_ORDER="$REPOSITORY_ORDER" \
  TOOLS_ORDER="$TOOLS_ORDER" \
  COMMANDS_ORDER="$COMMANDS_ORDER" \
  OUTPUT_ORDER="$OUTPUT_ORDER" \
  ROOT_PLACES="$ROOT_PLACES" \
  python3 -IB "$SCRIPT_DIR/dependency_direction.py" 3<<<"$metadata"
then
  fail=1
fi

if [[ "$fail" -eq 0 ]]; then
  echo "dependency-direction: ok"
fi
exit "$fail"
