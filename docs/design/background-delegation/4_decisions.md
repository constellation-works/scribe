---
title: Background Delegation — Decisions
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-11
last_validated: 2026-12-11
status: Draft
feature: background-delegation
doc_role: decisions
type: design
summary: Standing rules for background delegation — proactive `#scribe background:` markers in switched-on advisor and chief replies, out-of-band Stop dispatch without main-agent handoff, direct single-pass execution leaving deep task scoping to Orbit, and `scribe.transcript-read` exposed to background jobs with `mcp_scope` set to `none`.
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
command sessions, the `advisor` or `chief` agent is expected to notice and hand off
side issues proactively without making the human remember marker syntax—and even a
single shell tool call mid-turn forces an extra full-context frontier model
round-trip.

### Decision

When `/scribe on` is active on an interactive session whose open-group seat role is in
`[background] assistant_roles` (default `["chief", "advisor"]`, or when `[background]
allow_assistant = true`), `Stop` accepts standalone unfenced `#scribe background:`
lines from assistant turns as well as user turns. Records created from an assistant
marker carry `triggered_by: assistant`, granting agent authority only (never human
approval for preferences or user decisions). Headless sessions remain excluded. The
alternatives were user-only markers and requiring the main agent to invoke a CLI
command mid-turn.

### Consequences

- An `advisor` or `chief` hands off a tangent in the same single model pass that
  answers the main design question, with zero tool calls and full chat visibility.
- Cost: assistant replies in opted-in focus sessions must not place a literal
  unfenced line beginning with `#scribe background:` unless delegating work.

## Stop dispatches background markers out of band instead of handing them back to the main agent

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-4 over CP-3: avoiding an extra frontier continuation turn outweighs uniform `AGENT_HANDOFF` processing across all `#scribe` markers

### Context

Since [ORB-27911], `Stop` resolves `#scribe` annotations by returning `AGENT_HANDOFF`
context that asks the interactive session's own model to run `scribe entry add`. Doing
that for `#scribe background:` would immediately pull the frontier session into the
very clerical turn background delegation exists to avoid.

### Decision

`Stop` writes `background-<n>` (`state: pending`) directly under Scribe's structured
`entries` store ([ORB-27655]) with no `AGENT_HANDOFF` continuation turn, and triggers
a non-blocking detached job submission (`orbit run job` without `--wait`) so execution
starts right away outside the chat turn. The alternative was reusing `AGENT_HANDOFF`
on the main session.

### Consequences

- `#scribe background:` costs zero extra turns on the interactive session and begins
  executing within seconds of `Stop`.
- Cost: immediate dispatch leaves no pre-pickup cancel delay when the runner is live,
  so undoing a mistaken handoff means discarding the resulting `proposed` task or note
  named in the receipt.

## One fast background agent acts directly, leaving deep scoping to Orbit's task pipeline

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-4, CP-7: Scribe hands off conversational tangents once on a cheap crew instead of duplicating Orbit's task-piloting and complexity-routing pipeline

### Context

A two-stage background design was considered in which a cheap triage pass first wrote
a pending issue profile with a `complexity` rating (`low`, `medium`, `high`), and a
second Orbit routine later hired a stronger model (`sonnet`, `opus`, `carbon`) to
design a task and solution. In practice, clerical actions (delegating to a shift
captain, filing a task or friction, writing a Scribe record) need no second stage—and
when an issue outside a shift is genuinely complex or vague, filing it as a `proposed`
Orbit task already routes it into Orbit's own `task-pilot` and planning crews.

### Decision

A single fast background agent (`haiku` or `luna`) resolves `#scribe background:`
items directly in one pass using its authorized tools (shift mail, `proposed` Orbit
task/friction creation, Scribe entry writes) and closes `background-<n>`. No separate
issue-profile triage queue or Scribe-side complexity router is built. The
alternatives were a two-stage triage-then-complexity-routed pipeline and a custom
SQLite lease queue in `scribe-store`.

### Consequences

- Half the moving parts, half the latency, and one model call (`haiku`/`luna`) per
  tangent instead of two.
- Complex issues still get strong models, through Orbit's normal task pipeline rather
  than a parallel router inside Scribe.
- Cost: the filing agent itself is a small model, so a vague issue's initial
  `proposed` task carries transcript context and citations for Orbit's pilot to refine
  rather than a frontier-authored specification up front.

## `scribe.transcript-read` is agent-callable for background jobs with `mcp_scope: none`

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-4, CP-5: background workers need bounded primary-source transcript lookup without exposing MCP tools to interactive sessions or wide filesystem grants to workers

### Context

An initial window of recent turns covers most `#scribe background:` references, yet
some issues refer to context twenty or more turns earlier. Passing the full session
transcript on every run wastes tokens, granting raw filesystem access to `~/.claude`,
`~/.codex`, and Antigravity directories widens sandbox scope, and advertising an MCP
tool globally violates Scribe's zero-MCP rule for main sessions.

### Decision

Extend `scribe transcript show` ([ORB-28770]) with `--around <message-id> [--turns
<n>]` across both cataloged and uncataloged local sessions (redacted, read-only), and
expose it in Scribe's Orbit plugin as `scribe.transcript-read` with `execution_kind:
read_only`, `agent_callable: true`, and `mcp_scope: none`. Background Orbit jobs
declare it in `required_tools`; interactive sessions never see it in MCP. The
alternatives were sending full transcripts on every run or granting raw provider home
directories to external jobs.

### Consequences

- Background runs stay small by default and expand deterministically through Scribe's
  provenance and redaction boundary only when needed.
- Cost: adds one `agent_callable: true` (`mcp_scope: none`) read tool to
  `plugin/.orbit-plugin/plugin.yaml` and `plugin/orbit-tool-sets.yaml`.

## Task References

- [ORB-27655] — established structured entry records in Scribe, reused for `background-<n>`.
- [ORB-27911] — established Scribe's Orbit job architecture and `Stop` marker handling.
- [ORB-28770] — separated read-only `transcript` commands into `app/transcript`.
- [ORB-35382] — proposed these standing decisions for background delegation.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
