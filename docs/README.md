---
type: guide
summary: The start page for scribe's documentation, mapping each subject to the pages about it.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone new to scribe who wants to do one thing with it
question: which page do I read for what I want to do?
---

# Scribe documentation

Pick the subject you want to work with and open its page; the [project's website](https://scribe.constellation-works.com) shows the same pages. The [README](../README.md) is the front page and has the quick start.

## Install Scribe

- [Claude Code](guide/claude-code.md): install the package, and what its four hooks do.
- [Codex](guide/codex.md): install the plugin, and how scribe verifies Codex transcripts.
- [Antigravity](guide/antigravity.md): install the native package, and how scribe reads Antigravity transcripts.
- [A project](guide/project-init.md): write the skill and hooks into a project with `scribe init`.
- [Orbit plugin](../plugin/.orbit-plugin/README.md): the routines that run for all three.

## Marks

- [Marks](guide/marks.md): mark a sentence with `#scribe`, settle proposals, retire or forget a record, and set catchers and action tags.

## Sessions

- [Sessions](guide/sessions.md): catalog a session, run a pass, deactivate or activate it, and use handoff and link controls.

## Groups

- [Session groups](guide/groups.md): put sessions in a group, and which session counts as the caller.

## Commands

- [Commands](guide/commands.md): every command line, how ids and prefixes work, and what an unmatched id does.

## Your data

- [Data directory](guide/data.md): where the files are, how to export them, and the audit log.

## Settings

- [Settings](guide/settings.md): environment variables, instructions and prompts, output format, color and exit status.

## Update Scribe

- [Update](guide/update.md): bring the binary and your projects to the newest release.

## Contribute to Scribe

- [Contributing](../CONTRIBUTING.md): setup, the gates a change passes, and the rules for agents.
- [Development](development.md): the repository layout and each gate target.
- [Security](../SECURITY.md): how to report a security issue.

## For maintainers and agents

These are records, not guides.

- [Design](design/0-scribe/2_design.md), [overview](design/0-scribe/1_overview.md) and [features](design/FEATURES.md): how scribe works and what is planned.
- [Store spec](design/0-scribe/specs/store.md) and [output contract](design/0-scribe/specs/output-contract.md): every config key and every JSON shape.
- [Architecture](../ARCHITECTURE.md): crate layers and dependency rules.
- [Agent skill](../skills/scribe/SKILL.md): how an agent reads and writes the records.
- [Standards](standards/README.md): the rules these docs follow.
- [Releasing](../RELEASING.md): how a release is prepared and promoted.
- [Documentation index](INDEX.md): every repository document and its summary.
