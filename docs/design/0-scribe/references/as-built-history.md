---
title: scribe — As-built history
owner: claude
created_date: 2026-12-19
updated_date: 2026-12-19
status: Draft
feature: 0-scribe
doc_role: design
type: design
summary: Sections of the scribe design that describe the S5 and S6 plugin tree, routine tools and session-pass wiring as first built, moved unchanged from 2_design.md because later work superseded them.
---

# scribe — As-built history

Sections of [2_design.md](../2_design.md) that describe how slices S5 and S6 were first
built and that later work superseded. They moved here unchanged (links aside, which now
point back into the design) so the design reads as the current state. Each section is
linked from the place it left.

## The plugin tree as built in S5

Left [§1](../2_design.md#1-boundary-and-surfaces). Superseded by the live plugin tree described there; ORB-27911 removed `ask`, its schemas and `task_workspaces`.

**Historical, as built in S5** (superseded by the live tree above; ORB-27911
removed `ask`, its schemas and `task_workspaces`): the plugin tree was
`plugin.yaml`, `bin/scribe-plugin` (a POSIX
sh launcher that execs the `scribe` on `PATH` as `scribe plugin call`, and
answers a `not_installed` envelope when there is none), `schemas/` (the
config, `ask`'s input and output, and placeholders for the routine tools),
`tests/conformance/scribe.yaml` (the `orbit plugin test` goldens) and
`tests/conformance.rs`, the manifest contract test, compiled into
`crates/scribe/tests/plugin.rs`. The three tools are declared as the table
says; `scribe.session-pass` and `scribe.consistency-scan` answer
`not_implemented` until S6 wires them with the routines, so there is no
`definitions/` yet. Three departures, each in
[4_decisions.md](../4_decisions.md#the-plugin-backend-serves-ask-alone-until-s6):
`timeout_ms` is 150000, since Orbit caps it at 300000 and only `ask` is live
(30 s of task reads, then 90 s of model); the store root is the plugin's
`[plugins.scribe] root` setting, an absolute path, granted `fs.read` only
(the write grant is `{{plugin_state}}`, unused), and `ask` answers
`not_configured` until it is set; and task evidence comes from the workspace
the call is bound to unless `task_workspaces` names others. `requires.programs`
is `[scribe, claude]`. `plugin call` reads the envelope, runs `scribe.ask`
through the same code as `question ask`, and always prints one envelope line
and exits 0: errors are `invalid_envelope`, `unknown_tool`, `invalid_input`,
`not_configured`, `not_implemented`, a model code (`model_timeout` and
`model_failed` retryable) or a store code. It is read-only and not audited.

## The routine tools as built in S6

Left [§1](../2_design.md#1-boundary-and-surfaces). Superseded for passes by [§19.3.2](../2_design.md#1932-session-pass-scribe-session-pass-job-and-routine).

Historical S6 implementation, superseded for passes by [§19.3.2](../2_design.md#1932-session-pass-scribe-session-pass-job-and-routine): the two routine tools were wired to the CLI's code, and
the tree gained `routines/session_pass.yaml` and `routines/consistency.yaml`
(seeded by `orbit plugin enable` as `scribe-session-pass`, `*/5 * * * *`,
and `scribe-consistency`, `0 6 * * 1`, both `enabled: false`) and
`jobs/session_pass.yaml` and `jobs/consistency.yaml` (`scribe-session-pass`
and `scribe-consistency`, one `plugin.tool_call` step each, 300 s), listed
under `spec.definitions` rather than in a `definitions/` directory.
`scribe.session-pass` runs `session pass` and `scribe.consistency-scan`
runs `consistency scan`, each answering the report its `--json` prints
(`schemas/routine.output.json`). Departures, each in
[4_decisions.md](../4_decisions.md#the-routine-tools-start-no-unit-after-a-deadline-and-audit-inside-the-call):
`timeout_ms` is 300000, Orbit's cap, not 720000, so a tool call starts no
session after 50 s and no batch after 170 s (the first always starts) and
leaves the rest for the next run; the store root is granted `fs.write` as
well as `fs.read`, and a new `transcripts` setting (Claude Code's projects
directory, absolute) is granted `fs.read` and must be set for
`scribe.session-pass`; the `root` default is `/var/tmp`, which means unset,
because Orbit grants writes only to a directory that exists outside the
install tree; and the routine tools are audited inside the call, in the
store their envelope names, under the CLI verbs' command names
(`plugin call` itself stays unaudited). The tools take only `{}`.

## The session-pass tool as built in S5

Left [§5.2](../2_design.md#52-cadence).

Historical S5 implementation: the plugin declared `scribe.session-pass`, but the routine,
its job and the tool's wiring ship with the consistency routine in S6
([§10](../2_design.md#10-slice-plan): "the two routines ship seeded disabled"), so the
tool answers `not_implemented` and `scribe session pass` still runs by hand
or from cron.

## The session-pass tool as built in S6, before §19.3.2

Left [§5.2](../2_design.md#52-cadence). Superseded by §19.3.2.

Historical S6 implementation before §19.3.2: the routine and its job shipped, seeded disabled, and the tool
runs the same code as `scribe session pass`; it reads the transcripts under
the plugin's `transcripts` setting and starts no later session or window
once 50 s have passed, so one call ends inside Orbit's 300 s backend
timeout; partly processed sessions keep their checkpoint and stay due,
counted in `remaining` alongside sessions waiting for backoff or the next run
([§1](../2_design.md#1-boundary-and-surfaces)).
