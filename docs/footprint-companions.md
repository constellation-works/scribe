---
type: reference
summary: Coupled file sets across scribe with their canonical side, derived companions, and regeneration commands checked by structure gates.
created_date: 2026-11-27
updated_date: 2027-01-01
reader: a contributor or agent about to edit a file in scribe
question: which other files must I declare and update when I edit a coupled file?
---

# Footprint companions

When you edit a file in a coupled set below, declare the whole set in your task footprint up front and update or regenerate its companions in the same commit.

A **coupled set** pairs a canonical source with derived or mirrored files that must stay in sync. Tasks keep declaring only one half and widening their footprint at commit time.

`scripts/check-footprint-companion.sh` (wired into `make structure`) verifies that every path in [Checked entries](#checked-entries) exists and every named target is a `Makefile` rule. To add a set here, cite its generator or sync rule; sets without one do not belong.

| Set | Canonical side | Derived / mirrored side | Regeneration command or sync rule | When the companion changes |
| --- | --- | --- | --- | --- |
| Architecture contract set | [the architecture spec](design/0-scribe/specs/architecture.md) | [ARCHITECTURE.md](../ARCHITECTURE.md), [docs/architecture/](architecture/README.md), [dependency-direction gate](../scripts/check-dependency-direction.sh) with its [analyzer](../scripts/dependency_direction.py), [gate cases](../scripts/tests/check-gate.sh), and [2_design.md](design/0-scribe/2_design.md) where it carries the claim | Same-commit rule in [ARCHITECTURE.md](../ARCHITECTURE.md); the direction gate cites the spec's Guards section as its source | A new crate, edge, app, guard, layer order, or root place; any claim both the spec and map state |
| Generated goldens | Surface sources: help text, output shaping (`crates/scribe/src/output/`), fixture store, and [goldens.rs](../crates/scribe/tests/goldens.rs) | Golden files under [crates/scribe/tests/goldens/](../crates/scribe/tests/goldens/) (`help/*.txt`, `output/*`) | `make goldens UPDATE=1` rewrites goldens ([Makefile](../Makefile) `goldens`, [AGENTS.md](../AGENTS.md) Gates); [goldens.rs](../crates/scribe/tests/goldens.rs) compares them | After any intended `--help` or output change; review the regenerated diff as a contract change before review |
| Shared test support | The integration test that needs a new fixture helper | [tests/support/mod.rs](../crates/scribe/tests/support/mod.rs), imported by integration tests with `mod support;` | Co-change rule in [AGENTS.md](../AGENTS.md) Tests: extend the helper and its calling test in the same commit | A test needs a fixture helper (`sql`, `snapshot`, `set_switch`, `exported`, or a new one) |
| Skills mirror set | [skills/scribe/](../skills/scribe/) (`SKILL.md`, `references/`, `evals/`) | Byte-identical copies in [Claude Code](../plugin/claude-code/skills/scribe/), [Codex](../plugin/codex/skills/scribe/), and [Antigravity](../plugin/antigravity/skills/scribe/) | `python3 scripts/sync-skill.py` mirrors all three; `--check` runs in `make structure` and fails on stale, missing, or extra files | Any edit under `skills/scribe/`; regenerate and commit all three mirrors with the canonical edit |
| Python gate scripts and fixtures | [direction_lex.py](../scripts/direction_lex.py), [shell_lex.py](../scripts/shell_lex.py), [check-script-style.py](../scripts/check-script-style.py), [source_style.py](../scripts/source_style.py), [dependency_direction.py](../scripts/dependency_direction.py) (run by [check-dependency-direction.sh](../scripts/check-dependency-direction.sh)), and direct callers [check-source-style.sh](../scripts/check-source-style.sh) and [check-terminal-reexport.py](../scripts/check-terminal-reexport.py) | [gate cases](../scripts/tests/check-gate.sh), [test_direction_lex.py](../scripts/tests/test_direction_lex.py), [test_shell_lex.py](../scripts/tests/test_shell_lex.py), [test_check_script_style.py](../scripts/tests/test_check_script_style.py), and [test_check_source_style.py](../scripts/tests/test_check_source_style.py) | Contributor sync rule: update the relevant fixture cases (`check-gate.sh`, `test_direction_lex.py`, `test_shell_lex.py`, `test_check_script_style.py`, `test_check_source_style.py`) alongside any intended behavior change in the same commit. `make structure` ([Makefile](../Makefile)) executes the existing cases and gate scripts; it does not inspect the commit diff or require fixture files to change. `scripts/check-footprint-companion.sh` separately verifies only that the paths and targets listed under Checked entries exist | Editing `direction_lex.py`, `shell_lex.py`, `check-script-style.py`, `source_style.py`, or `dependency_direction.py`, or a caller that imports them; declare `scripts/tests/check-gate.sh` up front |
| Plugin tool-contract (version) set | Tool declarations, schemas, and job/activity tool calls under [plugin/.orbit-plugin/](../plugin/.orbit-plugin/) (its `plugin.yaml`, [schemas/](../plugin/.orbit-plugin/schemas/), [jobs/](../plugin/.orbit-plugin/jobs/), and [activities/](../plugin/.orbit-plugin/activities/)), plus [Cargo.toml](../Cargo.toml) `[workspace.package].version` | Every file in the [RELEASING.md](../RELEASING.md) step 3 table: [Cargo.toml](../Cargo.toml), [Cargo.lock](../Cargo.lock), [npm/package.json](../npm/package.json), [plugin/antigravity/plugin.json](../plugin/antigravity/plugin.json), [plugin/claude-code/.claude-plugin/plugin.json](../plugin/claude-code/.claude-plugin/plugin.json), [plugin/codex/plugin.json](../plugin/codex/plugin.json), [plugin/.claude-plugin/marketplace.json](../plugin/.claude-plugin/marketplace.json), [plugin/.orbit-plugin/plugin.yaml](../plugin/.orbit-plugin/plugin.yaml), and [plugin/orbit-codex/.orbit-plugin/plugin.yaml](../plugin/orbit-codex/.orbit-plugin/plugin.yaml); plus [plugin/orbit-tool-sets.yaml](../plugin/orbit-tool-sets.yaml), [conformance.rs](../plugin/.orbit-plugin/tests/conformance.rs), and [plugin/.orbit-plugin/README.md](../plugin/.orbit-plugin/README.md) | Bump the version in every step 3 file in the same commit ([RELEASING.md](../RELEASING.md) step 3; [check-release-version.py](../scripts/check-release-version.py) compares them with `[workspace.package].version`); add the new version's entry to `plugin/orbit-tool-sets.yaml` and never edit a released version's entry; regenerate the Codex package with `python3 scripts/sync-orbit-package.py` (see the Generated Codex Orbit package set) | Any change to the tool contract — a tool declaration (every field but `name` and `description`), a schema document a declaration references, or a tool name a job or activity calls — including adding or removing a tool; declare the whole set before implementing. The version must move in the same commit whenever the contract changes under the current version, because the current version is already released: an installed plugin of that version would otherwise look current while its routines call tools the updated binary no longer serves, or serves with another schema |
| Generated Codex Orbit package set | [plugin/.orbit-plugin/](../plugin/.orbit-plugin/) | [plugin/orbit-codex/.orbit-plugin/](../plugin/orbit-codex/.orbit-plugin/), generated from the canonical package (its manifest and config schema carry the Codex variant transforms in the generator) | `python3 scripts/sync-orbit-package.py` regenerates the derived package from the canonical one; `python3 scripts/sync-orbit-package.py --check` runs in `make structure` ([Makefile](../Makefile)) and fails on stale, missing, or extra generated files | Any edit under `plugin/.orbit-plugin/`; regenerate and commit the derived package with the canonical edit, and declare both package directories up front before implementing. `README.md` and `tests/conformance.rs` are not mirrored: the Codex package keeps its own [README.md](../plugin/orbit-codex/README.md), and the canonical conformance test compiles once |
| Persisted-shape set | [schema/](../crates/scribe-store/src/driver/sqlite/schema/) and [codec/](../crates/scribe-store/src/codec/) | [store spec](design/0-scribe/specs/store.md) and [scribe-store map](architecture/scribe-store.md) | Same-commit rule in [AGENTS.md](../AGENTS.md) (stale docs are updated in the same PR); `python3 scripts/check-store-format-claim.py` checks the format claim in the store spec against `FORMAT` in `codec/mod.rs` | A schema step under `schema/` or a record-format change under `codec/`; declare the whole set before implementing |
| Error-code contract set | [store errors](../crates/scribe-store/src/error.rs) (`Error::code`, `WriteRefusal::code`), [session links](../crates/scribe-store/src/contract/session.rs) (`LinkError::code`), [command errors](../crates/scribe-core/src/runtime/error.rs) (`CommandError::code`), and [CLI errors](../crates/scribe/src/error.rs) (`CliError::code`) | [output contract](design/0-scribe/specs/output-contract.md) (`## Errors and exit codes`), [check-error-codes-doc.py](../scripts/check-error-codes-doc.py), and [test_check_error_codes_doc.py](../scripts/tests/test_check_error_codes_doc.py) | `python3 scripts/check-error-codes-doc.py` fails when a literal `snake_case` code from those `fn code(` blocks is not a backticked token in `## Errors and exit codes`, or an arm cannot be read ([what is not checked](#error-code-contract-set)); `make structure` ([Makefile](../Makefile)) runs it and `python3 -I scripts/tests/test_check_error_codes_doc.py` | Adding or renaming a stable code in those `fn code(` blocks or in a variant that stores one; declare the whole set before implementing |

**Contents**

- [Set details](#set-details)
- [Checked entries](#checked-entries)
- [Task References](#task-references)

## Set details

### Architecture contract set

A new crate, edge, app, or guard changes `ARCHITECTURE.md`, the affected `docs/architecture/` page, the architecture spec, and both gate scripts in the same commit.

Drift between the spec and map has regressed before: [ORB-28910] fixed the claim [ORB-28890] broke, [ORB-28884] fixed the claim [ORB-28860] broke, and [ORB-28827] fixed the claim [ORB-28614] broke.

### Shared test support

Repository fixtures live in `crates/scribe/tests/support/mod.rs`. Touching only the calling test leaves the next author to widen the footprint at commit time.

### Python gate scripts and fixtures

`scripts/direction_lex.py` is the shared Rust lexer imported by `scripts/dependency_direction.py` (run by `scripts/check-dependency-direction.sh`), `scripts/source_style.py` (run by `scripts/check-source-style.sh`), and `scripts/check-terminal-reexport.py` (run by `scripts/check-terminal-guard.sh`). `scripts/shell_lex.py` is the shell lexer, binding scanner, and heredoc parser imported by `scripts/check-script-style.py`, which is wired into the `Makefile` as `SCRIPT_SOURCES` (`--list`) and as a `structure` step. Contributor sync rule: when editing these scripts or a caller, declare `scripts/tests/check-gate.sh` up front and update the relevant fixture cases — in `scripts/tests/check-gate.sh`, `scripts/tests/test_direction_lex.py`, `scripts/tests/test_shell_lex.py`, `scripts/tests/test_check_script_style.py`, and `scripts/tests/test_check_source_style.py` as affected — alongside any intended behavior change in the same commit.

`make structure` executes the existing cases: the [Makefile](../Makefile) `structure` target runs `scripts/tests/test_direction_lex.py`, `scripts/tests/test_shell_lex.py`, `scripts/tests/test_check_script_style.py`, `scripts/tests/test_check_source_style.py`, and `scripts/tests/check-gate.sh` alongside the gates themselves. It does not inspect a commit diff or require fixture files to change when a gate script is edited. Separately, `scripts/check-footprint-companion.sh` (also in `make structure`) verifies only that every path and target listed under [Checked entries](#checked-entries) exists, including the `structure` target; it does not prove a given edit updated its fixtures. Declaring the set up front is what keeps the fixture runner in the footprint.

### Plugin tool-contract (version) set

Declare the whole set before implementing a tool-contract change; declaring only the canonical declaration and widening at commit is how the version files get missed. The canonical side is the tool declarations, schemas, and job/activity tool calls under `plugin/.orbit-plugin/`, plus `Cargo.toml` `[workspace.package].version` as the version source. The derived side is every file in the [RELEASING.md](../RELEASING.md) step 3 table — `Cargo.toml`, `Cargo.lock`, `npm/package.json`, `plugin/antigravity/plugin.json`, `plugin/claude-code/.claude-plugin/plugin.json`, `plugin/codex/plugin.json`, `plugin/.claude-plugin/marketplace.json`, `plugin/.orbit-plugin/plugin.yaml`, and `plugin/orbit-codex/.orbit-plugin/plugin.yaml` — plus `plugin/orbit-tool-sets.yaml`, `plugin/.orbit-plugin/tests/conformance.rs`, and `plugin/.orbit-plugin/README.md`. No step 3 file is omitted: bump the version in each of them in the same commit (`cargo update --workspace` moves the `Cargo.lock` entries; [check-release-version.py](../scripts/check-release-version.py) compares every shipped field with `[workspace.package].version`), add the new version's entry to `plugin/orbit-tool-sets.yaml`, and never edit the entry of a released version. The version must move whenever the contract changes under the current version, because the current version is already released; without the bump an installed plugin of that version looks current while its routines call tools the updated binary no longer serves, or serves with another schema. Adding or removing a tool also edits `plugin/.orbit-plugin/tests/conformance.rs`, which holds hand lists of tool names.

### Generated Codex Orbit package set

Declare both `plugin/.orbit-plugin/` and `plugin/orbit-codex/.orbit-plugin/` before implementing an edit under the canonical package. `python3 scripts/sync-orbit-package.py` generates the derived package from the canonical one, with Codex variant transforms for the manifest and the config schema; `make structure` runs the generator with `--check`, so a stale generated file fails the gate instead of shipping silently. `README.md` and `tests/conformance.rs` are not mirrored: the Codex package keeps its own [README.md](../plugin/orbit-codex/README.md), and the canonical conformance test compiles once against the canonical package.

### Persisted-shape set

Declare the whole set before changing a schema step or a record format: the canonical side is `crates/scribe-store/src/driver/sqlite/schema/` (the append-only `MIGRATIONS` list in `schema/mod.rs`) and `crates/scribe-store/src/codec/`, and the companions are [the store spec](design/0-scribe/specs/store.md) and [the scribe-store map](architecture/scribe-store.md). Update the companions in the same PR ([AGENTS.md](../AGENTS.md): stale docs are updated in the same PR); `python3 scripts/check-store-format-claim.py` fails when a marked current-format claim in the store spec differs from `FORMAT` in `codec/mod.rs`.

### Error-code contract set

`Error::code` and `WriteRefusal::code` in `crates/scribe-store/src/error.rs`, `LinkError::code` in `crates/scribe-store/src/contract/session.rs`, `CommandError::code` in `crates/scribe-core/src/runtime/error.rs`, and `CliError::code` in `crates/scribe/src/error.rs` return the stable codes a command can report. Each code is a backticked token in `## Errors and exit codes` of [the output contract](design/0-scribe/specs/output-contract.md). `python3 scripts/check-error-codes-doc.py` reads only those `fn code(` match blocks, not `as_str` or `Display`. It checks the codes that an arm returns as a string literal, and fails when one is not in that section, when an expected block is missing or is more than one `match`, or on an arm that is not a literal, a `.code()` delegation or a listed pass-through of a stored code (`PASS_THROUGH` in the script).

It does not check the codes stored in `CommandError::SessionPassStep`, `Update` and `SignIn` or in `CliError::TimerFailed` and `SignInLeft`: add each to the section by hand. Nor does it follow a delegation, so a callee outside the five functions, such as the kit's `cw_base::Error`, is not checked. `make structure` runs the checker and `python3 -I scripts/tests/test_check_error_codes_doc.py`.

## Checked entries

The structure gate reads exactly these lines: one `- path:` line per checked path and one `- make-target:` line per regeneration command. Keep each entry on its own line in this form so the gate and table cannot drift apart.

- path: `ARCHITECTURE.md`
- path: `docs/architecture/README.md`
- path: `docs/design/0-scribe/specs/architecture.md`
- path: `docs/design/0-scribe/2_design.md`
- path: `scripts/check-dependency-direction.sh`
- path: `scripts/direction_lex.py`
- path: `scripts/shell_lex.py`
- path: `scripts/check-script-style.py`
- path: `scripts/check-source-style.sh`
- path: `scripts/source_style.py`
- path: `scripts/check-terminal-reexport.py`
- path: `scripts/dependency_direction.py`
- path: `scripts/tests/check-gate.sh`
- path: `scripts/tests/test_direction_lex.py`
- path: `scripts/tests/test_shell_lex.py`
- path: `scripts/tests/test_check_script_style.py`
- path: `scripts/tests/test_check_source_style.py`
- path: `crates/scribe/tests/goldens.rs`
- path: `crates/scribe/tests/goldens/`
- path: `crates/scribe/tests/support/mod.rs`
- path: `skills/scribe/`
- path: `plugin/claude-code/skills/scribe/`
- path: `plugin/codex/skills/scribe/`
- path: `plugin/antigravity/skills/scribe/`
- path: `scripts/sync-skill.py`
- path: `RELEASING.md`
- path: `Makefile`
- path: `Cargo.toml`
- path: `Cargo.lock`
- path: `npm/package.json`
- path: `plugin/antigravity/plugin.json`
- path: `plugin/claude-code/.claude-plugin/plugin.json`
- path: `plugin/codex/plugin.json`
- path: `plugin/.claude-plugin/marketplace.json`
- path: `plugin/.orbit-plugin/plugin.yaml`
- path: `plugin/orbit-codex/.orbit-plugin/plugin.yaml`
- path: `plugin/orbit-tool-sets.yaml`
- path: `plugin/.orbit-plugin/tests/conformance.rs`
- path: `plugin/.orbit-plugin/README.md`
- path: `plugin/.orbit-plugin/`
- path: `plugin/.orbit-plugin/schemas/`
- path: `plugin/.orbit-plugin/jobs/`
- path: `plugin/.orbit-plugin/activities/`
- path: `plugin/orbit-codex/.orbit-plugin/`
- path: `plugin/orbit-codex/README.md`
- path: `scripts/sync-orbit-package.py`
- path: `scripts/check-release-version.py`
- path: `crates/scribe-store/src/driver/sqlite/schema/`
- path: `crates/scribe-store/src/codec/`
- path: `docs/design/0-scribe/specs/store.md`
- path: `docs/architecture/scribe-store.md`
- path: `scripts/check-store-format-claim.py`
- path: `crates/scribe-store/src/error.rs`
- path: `crates/scribe-store/src/contract/session.rs`
- path: `crates/scribe-core/src/runtime/error.rs`
- path: `crates/scribe/src/error.rs`
- path: `docs/design/0-scribe/specs/output-contract.md`
- path: `scripts/check-error-codes-doc.py`
- path: `scripts/tests/test_check_error_codes_doc.py`
- make-target: `goldens`
- make-target: `structure`

## Task References

- [ORB-29107] filed this map and its structure check.
