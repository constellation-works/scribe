---
type: reference
summary: Coupled file sets across scribe with their canonical side, derived companions, and regeneration commands checked by structure gates.
created_date: 2026-11-27
updated_date: 2026-12-20
reader: a contributor or agent about to edit a file in scribe
question: which other files must I declare and update when I edit a coupled file?
---

# Footprint companions

When you edit a file in a coupled set below, declare the whole set in your task footprint up front and update or regenerate its companions in the same commit.

A **coupled set** pairs a canonical source with derived or mirrored files that must stay in sync. Tasks keep declaring only one half and widening their footprint at commit time.

`scripts/check-footprint-companion.sh` (wired into `make structure`) verifies that every path in [Checked entries](#checked-entries) exists and every named target is a `Makefile` rule. To add a set here, cite its generator or sync rule; sets without one do not belong.

| Set | Canonical side | Derived / mirrored side | Regeneration command or sync rule | When the companion changes |
| --- | --- | --- | --- | --- |
| Architecture contract set | [the architecture spec](design/0-scribe/specs/architecture.md) | [ARCHITECTURE.md](../ARCHITECTURE.md), [docs/architecture/](architecture/README.md), [dependency-direction gate](../scripts/check-dependency-direction.sh), [gate cases](../scripts/tests/check-gate.sh), and [2_design.md](design/0-scribe/2_design.md) where it carries the claim | Same-commit rule in [ARCHITECTURE.md](../ARCHITECTURE.md); the direction gate cites the spec's Guards section as its source | A new crate, edge, app, guard, layer order, or root place; any claim both the spec and map state |
| Generated goldens | Surface sources: help text, output shaping (`crates/scribe/src/output/`), fixture store, and [goldens.rs](../crates/scribe/tests/goldens.rs) | Golden files under [crates/scribe/tests/goldens/](../crates/scribe/tests/goldens/) (`help/*.txt`, `output/*`) | `make goldens UPDATE=1` rewrites goldens ([Makefile](../Makefile) `goldens`, [AGENTS.md](../AGENTS.md) Gates); [goldens.rs](../crates/scribe/tests/goldens.rs) compares them | After any intended `--help` or output change; review the regenerated diff as a contract change before review |
| Shared test support | The integration test that needs a new fixture helper | [tests/support/mod.rs](../crates/scribe/tests/support/mod.rs), imported by integration tests with `mod support;` | Co-change rule in [AGENTS.md](../AGENTS.md) Tests: extend the helper and its calling test in the same commit | A test needs a fixture helper (`sql`, `snapshot`, `set_switch`, `exported`, or a new one) |
| Skills mirror set | [skills/scribe/](../skills/scribe/) (`SKILL.md`, `references/`, `evals/`) | Byte-identical copies in [Claude Code](../plugin/claude-code/skills/scribe/), [Codex](../plugin/codex/skills/scribe/), and [Antigravity](../plugin/antigravity/skills/scribe/) | `python3 scripts/sync-skill.py` mirrors all three; `--check` runs in `make structure` and fails on stale, missing, or extra files | Any edit under `skills/scribe/`; regenerate and commit all three mirrors with the canonical edit |
| Python gate scripts and fixtures | [direction_lex.py](../scripts/direction_lex.py), [check-script-style.py](../scripts/check-script-style.py), and direct callers [check-source-style.sh](../scripts/check-source-style.sh) and [check-terminal-reexport.py](../scripts/check-terminal-reexport.py) (also imported by [check-dependency-direction.sh](../scripts/check-dependency-direction.sh)) | [gate cases](../scripts/tests/check-gate.sh), [test_direction_lex.py](../scripts/tests/test_direction_lex.py), and [test_check_script_style.py](../scripts/tests/test_check_script_style.py) | Contributor sync rule: update the relevant fixture cases (`check-gate.sh`, `test_direction_lex.py`, `test_check_script_style.py`) alongside any intended behavior change in the same commit. `make structure` ([Makefile](../Makefile)) executes the existing cases and gate scripts; it does not inspect the commit diff or require fixture files to change. `scripts/check-footprint-companion.sh` separately verifies only that the paths and targets listed under Checked entries exist | Editing `direction_lex.py` or `check-script-style.py`, or a caller that imports them; declare `scripts/tests/check-gate.sh` up front |

## Set details

### Architecture contract set

A new crate, edge, app, or guard changes `ARCHITECTURE.md`, the affected `docs/architecture/` page, the architecture spec, and both gate scripts in the same commit.

Drift between the spec and map has regressed before: [ORB-28910] fixed the claim [ORB-28890] broke, [ORB-28884] fixed the claim [ORB-28860] broke, and [ORB-28827] fixed the claim [ORB-28614] broke.

### Shared test support

Repository fixtures live in `crates/scribe/tests/support/mod.rs`. Touching only the calling test leaves the next author to widen the footprint at commit time.

### Python gate scripts and fixtures

`scripts/direction_lex.py` is the shared Rust lexer imported by `scripts/check-dependency-direction.sh`, `scripts/check-source-style.sh`, and `scripts/check-terminal-reexport.py` (run by `scripts/check-terminal-guard.sh`). `scripts/check-script-style.py` is wired into the `Makefile` as `SCRIPT_SOURCES` (`--list`) and as a `structure` step. Contributor sync rule: when editing either script or a caller, declare `scripts/tests/check-gate.sh` up front and update the relevant fixture cases — in `scripts/tests/check-gate.sh`, `scripts/tests/test_direction_lex.py`, and `scripts/tests/test_check_script_style.py` as affected — alongside any intended behavior change in the same commit.

`make structure` executes the existing cases: the [Makefile](../Makefile) `structure` target runs `scripts/tests/test_direction_lex.py`, `scripts/tests/test_check_script_style.py`, and `scripts/tests/check-gate.sh` alongside the gates themselves. It does not inspect a commit diff or require fixture files to change when a gate script is edited. Separately, `scripts/check-footprint-companion.sh` (also in `make structure`) verifies only that every path and target listed under [Checked entries](#checked-entries) exists, including the `structure` target; it does not prove a given edit updated its fixtures. Declaring the set up front is what keeps the fixture runner in the footprint.

## Checked entries

The structure gate reads exactly these lines: one `- path:` line per checked path and one `- make-target:` line per regeneration command. Keep each entry on its own line in this form so the gate and table cannot drift apart.

- path: `ARCHITECTURE.md`
- path: `docs/architecture/README.md`
- path: `docs/design/0-scribe/specs/architecture.md`
- path: `docs/design/0-scribe/2_design.md`
- path: `scripts/check-dependency-direction.sh`
- path: `scripts/direction_lex.py`
- path: `scripts/check-script-style.py`
- path: `scripts/check-source-style.sh`
- path: `scripts/check-terminal-reexport.py`
- path: `scripts/tests/check-gate.sh`
- path: `scripts/tests/test_direction_lex.py`
- path: `scripts/tests/test_check_script_style.py`
- path: `crates/scribe/tests/goldens.rs`
- path: `crates/scribe/tests/goldens/`
- path: `crates/scribe/tests/support/mod.rs`
- path: `skills/scribe/`
- path: `plugin/claude-code/skills/scribe/`
- path: `plugin/codex/skills/scribe/`
- path: `plugin/antigravity/skills/scribe/`
- path: `scripts/sync-skill.py`
- make-target: `goldens`
- make-target: `structure`

## Task References

- [ORB-29107] filed this map and its structure check.
