---
title: Background Delegation — Decisions
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: background-delegation
doc_role: decisions
type: design
summary: Standing rules for background delegation — proactive assistant `#scribe background:` markers in switched-on focus sessions, zero-handoff Stop capture, a cheap triage pass that writes structured `background-<n>` entry profiles with complexity tiers, and `scribe.transcript-read` exposed to background jobs with `mcp_scope` set to `none`.
tags: [background-delegation]
paths: ["docs/design/background-delegation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-27655, ORB-27911, ORB-28770, ORB-35382]
---

# Background Delegation — Decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

All entries below are proposed under [ORB-35382], awaiting owner review.

## Switched-on advisor and chief replies may emit `#scribe background:` markers

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-4 over CP-3: eliminating mid-discussion tool calls and letting command/advisory agents offload side work proactively justifies a scoped exception to user-only `#scribe` markers

### Context

Ordinary `#scribe` markers are read only from user-typed turns so an assistant cannot
fabricate human preferences or consent. However, during single-threaded design and
command sessions, the `advisor` or `chief` agent is the one expected to notice and
offload side issues proactively without making the human remember marker syntax—and
even a single shell tool call mid-turn forces an extra full-context frontier model
round-trip.

### Decision

When `/scribe on` is active on an interactive session whose open-group seat role is in
`[background] assistant_roles` (default `["chief", "advisor"]`, or when `[background]
allow_assistant = true`), `Stop` accepts standalone unfenced `#scribe background:`
lines from assistant turns as well as user turns. Profiles created from an assistant
marker record `triggered_by: assistant`, which grants agent authority only (never
human approval for preferences or user decisions). Headless sessions remain excluded.
The alternatives were user-only markers and requiring the main agent to invoke a CLI
command mid-turn.

### Consequences

- An `advisor` or `chief` hands off a tangent in the same single model pass that
  answers the main design question, with zero tool calls and full chat visibility.
- Cost: assistant replies in opted-in focus sessions must not place a literal
  unfenced line beginning with `#scribe background:` unless delegating work.

## Stop queues background markers for triage instead of handing them back to the main agent

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-4 over CP-3: avoiding an extra frontier continuation turn outweighs uniform `AGENT_HANDOFF` processing across all `#scribe` markers

### Context

Since [ORB-27911], `Stop` resolves `#scribe` annotations by returning `AGENT_HANDOFF`
context that asks the interactive session's own model to run `scribe entry add`. Doing
that for `#scribe background:` would immediately pull the frontier session into the
very clerical turn background delegation exists to avoid.

### Decision

`Stop` records `#scribe background:` markers directly as `pending_triage` in `marks`
with no `AGENT_HANDOFF` continuation turn. Out-of-band Stage 1 triage consumes them.
The alternative was reusing `AGENT_HANDOFF` to have the main session write the issue
profile.

### Consequences

- `#scribe background:` costs zero extra turns on the interactive session.
- Cost: issue-profile creation waits for the next Stage 1 triage run rather than
  existing synchronously at the end of the turn.

## A cheap triage model builds the issue profile and assigns execution complexity

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-4, CP-7: a cheap reader finds the exact transcript span and right-sizes the executor so neither a dumb fixed window nor an always-expensive worker is used

### Context

Slicing a fixed mechanical window before a marker either misses earlier turns where an
issue was diagnosed or dumps unrelated design discussion into the worker, while
running every background task on a frontier model wastes budget on simple ticket
filing and running every task on a small model fails on subtle investigations. It is
also tempting to build a dedicated SQLite job-lease and retry table inside Scribe,
duplicating Orbit's job runner.

### Decision

Background delegation splits into two Orbit-managed stages over Scribe's existing
structured `entries` store ([ORB-27655]): Stage 1 (`scribe-background-triage`, running
on `haiku` or `luna`) locates the relevant transcript turns, distills the problem,
assigns `complexity` (`low`, `medium`, or `high`), and writes a `background-<n>`
entry with `state: pending`; Stage 2 dispatches `pending` profiles on the crew mapped
to that complexity (`haiku`/`luna`, `sonnet`, or `opus`/`carbon`). No separate SQLite
lease/queue table is added to Scribe. The alternatives were single-stage fixed-window
intake and a custom SQLite lease queue inside `scribe-store`.

### Consequences

- Scribe's store schema stays minimal (`background-<n>` reuses `entry list/show/close`,
  `retire`, and `forget`), and frontier models run in Stage 2 only when Stage 1
  judges `complexity: high`.
- Cost: every delegated item pays one small `haiku`/`luna` triage call before Stage 2
  execution starts.

## `scribe.transcript-read` is agent-callable for background jobs with `mcp_scope: none`

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-4, CP-5: background executors need bounded primary-source transcript lookup without exposing MCP tools to interactive sessions or wide filesystem grants to workers

### Context

Stage 1 flags the message IDs it believes encompass the issue, yet a Stage 2 executor
handling a `medium` or `high` profile may discover it needs earlier turns from the
same conversation. Giving every background worker raw filesystem read grants to
`~/.claude`, `~/.codex`, and Antigravity app-data directories widens exposure, while
advertising an MCP tool globally violates Scribe's zero-MCP rule for main sessions.

### Decision

Extend `scribe transcript show` ([ORB-28770]) with `--around <message-id> [--turns
<n>]` across both cataloged and uncataloged local sessions (redacted, read-only), and
expose it in Scribe's Orbit plugin as `scribe.transcript-read` with `execution_kind:
read_only`, `agent_callable: true`, and `mcp_scope: none`. Stage 2 Orbit jobs declare
it in `required_tools`; interactive sessions never see it in MCP. The alternatives
were passing the entire session transcript into every Stage 2 prompt or granting raw
transcript-directory filesystem paths to external workers.

### Consequences

- Stage 2 prompts stay small by default and expand deterministically through Scribe's
  provenance and redaction boundary only when needed.
- Cost: adds one `agent_callable: true` (`mcp_scope: none`) read tool to
  `plugin/.orbit-plugin/plugin.yaml` and `plugin/orbit-tool-sets.yaml`.

## Task References

- [ORB-27655] — established structured entry records in Scribe, reused for `background-<n>` issue profiles.
- [ORB-27911] — established Scribe's Orbit prepare/apply job architecture and `Stop` marker handoff.
- [ORB-28770] — separated read-only `transcript` commands into `app/transcript`.
- [ORB-35382] — proposed these standing decisions for background delegation.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
