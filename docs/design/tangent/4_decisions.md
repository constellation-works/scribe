---
title: Background Tangents — Decisions
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: tangent
doc_role: decisions
type: design
summary: Standing decisions governing background tangents — explicit spool writes over implicit session-pass action mining, role-gated Focus Mode defaults, direct Stop spooling for tangent markers, Scribe-owned spool leases paired with external cross-tool runners, pending_stop quote verification, and non-waking piggybacked receipts.
tags: [tangent]
paths: ["docs/design/tangent/**"]
related_features: [0-scribe]
related_artifacts: [ORB-27911, ORB-35382, ORB-35539]
---

# Background Tangents — Decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

All six entries below are proposed standing rules under [ORB-35382], awaiting owner
review before implementation begins.

## Tangents enter only through explicit spool writes, never implicit session-pass dispatch

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-1 over CP-4: preventing duplicate external side effects and silent drops matters more than saving one 30 ms CLI call on mixed turns

### Context

A periodic transcript reader (`scribe-session-pass`) already scans switched-on
sessions for summaries, memory, and configured catchers. It is tempting to let that
background pass infer unmarked side tasks or delegations directly from raw dialogue
so neither the user nor the main agent has to invoke a command. However, when the
user mixes a main design question with a side instruction in one turn, an implicit
background scanner has no coordination lock with the live turn: if the main agent acts
inline, the background pass files duplicate tasks and sends duplicate messages; if the
main agent ignores side asks assuming the pass will catch them, any miss or routine
delay silently drops an explicit user instruction, and tool-output details stripped
from transcripts never reach the worker.

### Decision

Executable background tangents enter `scribe.db` exclusively through explicit,
deterministic spool writes: `scribe tangent add` from the session's agent, `/scribe
tangent` as a blocked user command, or `#scribe tangent:` as an inline user marker.
`scribe-session-pass` never infers or dispatches executable tangents; it reads the
session's recorded `tangents` only as exclusions so already-queued items are not
re-listed as unowned `next` bullets. The rejected alternative was implicit
transcript-mined task and delegation dispatch in `scribe-session-pass`.

### Consequences

- Every tangent has an atomic `t-<n>` receipt, deterministic dedup key, and explicit
  ownership boundary between the main thread and the background worker.
- Diagnostic facts from tool results that transcripts omit can be passed in `<brief>`.
- Cost: on mixed natural-language turns with no `#scribe` marker, offloading depends
  on the main agent making one `scribe tangent add` CLI call rather than happening
  with zero agent involvement.

## Focus mode defaults on only for switched-on single-threaded group roles

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-7 over CP-3: execution seats whose job is editing code and managing tasks must keep inline tools, while advisory and command seats need single-threaded protection

### Context

`/scribe on` catalogs any opted-in interactive session, including hands-on
implementation or repository-captain sessions where filing tasks, running builds, and
updating records inline is the main thread rather than a distraction. Enabling Focus
Mode unconditionally on every `/scribe on` session would steer coding sessions into
deferring their own primary work, while requiring a new flag on every `chief` or
`advisor` session would add ceremony the user must remember each shift.

### Decision

Focus Mode activates automatically when `/scribe on` is active on a session whose
open-group seat role matches `[tangent] focus_roles` (shipped default: `["chief",
"advisor"]`) or when `[tangent] on_with_catalog = true` is configured for solo use.
Any interactive session can override the default explicitly with `/scribe on --focus`
or `/scribe focus on|off`. Non-interactive sessions are always refused
(`not_interactive`). The alternatives were unconditional activation on `/scribe on`
and manual-only activation via a new slash command.

### Consequences

- Command and design sessions get zero-ceremony tangent offloading as soon as `/scribe
  on` is switched on, while implementation seats keep direct tool execution intact.
- Cost: Focus Mode behavior on `/scribe on` varies by the session's group role (or
  `on_with_catalog` config), so `/scribe status` must always display whether `focus`
  is currently on or off.

## `#scribe tangent:` markers spool directly at Stop without an agent-handoff turn

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-4 over CP-3: departing from the memory-marker Stop handoff saves a full frontier continuation turn on every inline user tangent

### Context

Since [ORB-27911], ordinary `#scribe` annotations inside a user's sentence are
collected at `Stop` (`annotation.rs`) and handed back to the interactive agent via
`AGENT_HANDOFF` (`additionalContext` / `decision: "continue"`), asking the main model
to run `scribe entry add` in an extra turn. Applying that mechanism to `#scribe
tangent:` would force the expensive frontier model to run a continuation turn just to
copy the user's tangent into `scribe tangent add`, defeating the goal of keeping the
main session focused and frugal.

### Decision

`Stop` treats `tangent` as a reserved direct-spool marker target: it verifies typed
user provenance, slices and redacts the bounded turn window, and commits `t-<n>`
(`origin = user_marker`) directly to `scribe.db` with no `AGENT_HANDOFF` continuation
turn. On the next normal turn, Scribe injects only a one-line passive notice (`t-<n>
queued for background pickup; no action needed`) so the main agent does not repeat the
work. The alternative was routing `#scribe tangent:` through the existing
`AGENT_HANDOFF` continuation flow.

### Consequences

- Inline `#scribe tangent:` markers cost zero extra main-model turns across Claude
  Code, Codex, and Antigravity ([ORB-35539]).
- Cost: `annotation.rs` carries one special-cased marker target alongside the generic
  `AGENT_HANDOFF` path, and inline user markers rely solely on the captured turn
  window rather than an agent-summarized `<brief>`.

## Scribe owns the spool and Tier-1 records while cross-tool actions run in external consumers

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-6, CP-7: Scribe owns session provenance and records, while task tracking and shift messaging remain in their owning tools

### Context

Tangents arising in a design session span two different authority domains: Scribe's
own store (`decision`, `standard`, `rule`, `finding`, `open-item`) and external
workstation tools (filing `proposed` tasks or frictions across multiple Orbit
workspaces, or sending shift mail to another seat). Teaching Scribe's Rust crates or
`plugin/.orbit-plugin/` to invoke external tracker CLIs or shift mailers directly
would break Scribe's standalone public boundary, require widening its `network: none`
/ single-store plugin sandbox, and couple Scribe releases to sibling tools.

### Decision

Scribe owns the single durable `tangents` spool, transcript/quote verification,
redacted turn-window slicing, open-group seat context projection (`group_context`),
and the pull-based `next` / `claim` / `heartbeat` / `settle` lease CLI, plus the
Tier-1 `scribe-tangent-pass` Orbit plugin job for `kind = record` items that write
only to Scribe. Cross-tool tangents (`task`, `friction`, `delegate`, `lookup`) are
claimed and settled over `scribe tangent` by an external workstation consumer running
under its own tool grants and enforcing the `proposed`-only authority ceiling. The
alternatives were embedding Orbit and Formation calls inside Scribe, or putting the
spool itself outside Scribe (which would duplicate transcript parsing, quote
verification, redaction, and hook registration).

### Consequences

- Scribe stays standalone, public-repo-clean, and `network: none`, while remaining the
  single hook and provenance owner on user prompts.
- External consumers get verified quotes, redacted windows, and active group seat
  rosters (`group_context`) from one JSON claim packet.
- Cost: Tier-2 tangents require a workstation runner to be enabled; when none is
  active, Scribe can only warn at enqueue time and surface unpicked items at
  `SessionStart` and `/scribe status`.

## Mid-turn quotes not yet flushed to disk wait in `pending_stop` until Stop verifies them

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-1, CP-4: preserving deterministic transcript quote verification without stalling the live turn on host log buffering

### Context

When the main agent runs `scribe tangent add --quote '<user words>'` during a turn,
some provider harnesses buffer or asynchronously flush the current user message to the
local transcript file until the turn ends. Failing `tangent add` immediately with
`quote_not_found` would push the frontier model into retrying or debugging transcript
paths mid-conversation, whereas trusting `--quote` without checking the transcript
would let a confused or prompt-injected session fabricate user consent (`STD-05 §R1`).

### Decision

When the calling session passes interactive provenance checks and `--quote` is not yet
present in the on-disk transcript, `scribe tangent add` commits the row in
`quote_state = pending_stop`, which no worker can claim. At the end of the turn,
`scribe hook stop` re-verifies every `pending_stop` row against the flushed typed
user turns, promoting matches to `verified` and refusing mismatches as `attention`
(`quote_not_found`). The alternatives were failing mid-turn on un-flushed transcripts
or accepting agent-supplied quotes without transcript verification.

### Consequences

- The main turn always finishes its spool call in `<30 ms` without mid-turn retry
  detours, and no background worker ever sees an unverified user quote.
- Cost: if an agent passes an inaccurate quote (paraphrased rather than verbatim), the
  refusal is discovered at `Stop` and reported on the next turn rather than returned
  synchronously to `tangent add`.

## Background outcomes piggyback on the next hook turn rather than waking the session

**Recorded:** 2026-12 · [ORB-35382]
**Principles:** CP-4 over CP-2: protecting human concentration and avoiding unsolicited frontier model turns outweigh immediate push delivery

### Context

Harnesses with asynchronous subagents or background tasks wake the parent conversation
as soon as a background child finishes. During a deep architectural discussion, an
unsolicited wakeup interrupts the user while reading or typing, forces a full frontier
prompt-cache invocation just to acknowledge a filed ticket ID, and re-couples the
main thread to background timing. Yet completely hiding outcomes leaves the user and
main agent blind when a tangent fails or when a later turn refers to the filed task.

### Decision

Settling or failing a tangent never wakes or resumes the originating session. Instead,
each terminal tangent carries `notified_at = NULL`, and the session's next
`UserPromptSubmit` (`PreInvocation`) or `Stop` hook piggybacks one summary line (`<=
120` characters) and stamps `notified_at` once. If the session ends before the next
turn, `attention` and stale `queued` counts surface at the next `SessionStart` and in
`scribe brief`. The alternatives were reactive session wakeups on completion and
zero in-session feedback (polling `scribe tangent list` manually).

### Consequences

- Background execution adds zero unsolicited turns and at most ~35 tokens of receipt
  context per tangent on a turn that is already running.
- Cost: if a tangent fails permanently while the user sits idle without sending
  another turn, the failure waits until their next prompt, `/scribe status`, or the
  next `SessionStart`.

## Task References

- [ORB-27911] — established Scribe's prepare/apply split and Stop-hook `#scribe` marker handoff.
- [ORB-35382] — proposed these standing decisions for background tangents and Focus Mode.
- [ORB-35539] — established the Antigravity `PreInvocation` and `Stop` hook output constraints referenced by the direct-spool and receipt decisions.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
