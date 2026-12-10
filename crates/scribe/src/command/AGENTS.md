# Command guide

When changing a command or its app (`crates/scribe-core/src/app/<app>/`), update the shipped skill in the same change if the change alters what an agent may or must do (a refusal, fallback, flag, limit, or an id or transcript rule).

## Mirror and update procedure

Run these from the repository root, in order:

1. `rg -n '<old rule>' skills/scribe/` and find every statement of the old rule.
2. Edit the canonical skill under `skills/scribe/`, including its references.
3. Run `python3 scripts/sync-skill.py` to mirror it into every provider package (Claude Code, Codex and Antigravity): `plugin/claude-code/skills/scribe/`, `plugin/codex/skills/scribe/` and `plugin/antigravity/skills/scribe/`.

   `python3 scripts/sync-skill.py --check` fails when this file, `README.md`, `docs/README.md`, `docs/guide/README.md`, `docs/design/0-scribe/references/glossary.md` or `docs/design/0-scribe/2_design.md` omits a mirrored provider by name; it does not review the skill reference bodies.

   After a canonical removal or rename, the generator reports each obsolete mirror file as `extra skill file` and exits unsuccessfully. Remove only the files it names, from whichever of the three provider mirrors it names them in (one, two or all three may be reported).

   The generator copies current canonical files but leaves stale files in place. Do not edit or hand-copy current files.

   Rerun `python3 scripts/sync-skill.py` until it exits successfully, then run `python3 scripts/sync-skill.py --check` to verify byte parity for all three providers.

Run step 1 yourself: `make ci-fast` detects copy drift but cannot tell whether a prose rule is still accurate.
