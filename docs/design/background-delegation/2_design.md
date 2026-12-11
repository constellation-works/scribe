---
title: Background Delegation — Design
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: background-delegation
doc_role: design
type: design
summary: How `#scribe background:` markers from advisors, chiefs, and users are captured at Stop, triaged by a cheap model into pending issue profiles, and executed by an Orbit routine/job that routes crew complexity and reads wider context through `scribe.transcript`.
tags: [background-delegation]
paths: ["docs/design/background-delegation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-25159, ORB-27655, ORB-27911, ORB-28770, ORB-35382, ORB-35539]
---

# Background Delegation — Design

This document covers the end-to-end mechanics of background delegation: the in-chat
`#scribe background:` marker, Stage 1 triage into a `pending` issue profile, Stage 2
complexity-routed Orbit execution, bounded `scribe.transcript` context lookup, and
known limitations. No custom queue daemon or lease table is added to `scribe.db`:
issue profiles reuse Scribe's structured entry store ([ORB-27655]), and Orbit owns
job scheduling, concurrency, and retries ([ORB-27911]).

## 1. The In-Chat Trigger (`#scribe background:`)

### 1.1 Proactive agent and user use

During a single-threaded conversation, neither the human nor the frontier model
should pause to run administrative tool chains. Instead, either side writes a
standalone line in their message:

```text
#scribe background: take care of the Antigravity hook issue above and notify the scribe captain.
```

- **Proactive `advisor` / `chief` use (primary path).** When `/scribe on` is active
  on an interactive session whose open-group seat role is in `[background]
  assistant_roles` (default `["chief", "advisor"]`, or when `[background]
  allow_assistant = true`), `SessionStart` includes one short cue telling the agent to
  stay on the main thread and hand off side issues with a trailing
  `#scribe background: <instruction>` line instead of running clerical tools inline
  ([decision](./4_decisions.md#switched-on-advisor-and-chief-replies-may-emit-scribe-background-markers)).
  Because the marker is plain reply text, the main turn completes in a **single model
  pass with zero tool calls and zero pause**, and the human sees the exact line in
  chat.
- **User use.** The user may type `#scribe background: <instruction>` in any
  interactive session (switched on or off), either inside a message or on its own.

### 1.2 Zero-handoff capture at `Stop`

`scribe hook stop` already scans verified transcript messages at the end of each turn:

1. **Syntax guard.** Only a line opening with `#scribe background:` outside fenced
   code blocks, inline backticks, and blockquotes (`>`) matches. Discussion of the
   syntax inside code spans or quoted blocks never triggers.
2. **Loop and provenance guard.** `Stop` checks interactive transcript provenance
   first. Headless runs (`sdk-cli`, `codex exec`, Orbit job activities, subagents)
   have no interactive `Stop` hook and fail interactive provenance checks, so
   background workers cannot recursively trigger `#scribe background:`.
3. **No `AGENT_HANDOFF` continuation.** Unlike memory `#scribe` annotations, which
   `Stop` hands back to the interactive agent to record in an extra turn, `Stop`
   records `#scribe background:` in `marks` as `pending_triage` (`session`,
   `provider`, `message_id`, `speaker: user | assistant`) with **no continuation
   turn** ([decision](./4_decisions.md#stop-queues-background-markers-for-triage-instead-of-handing-them-back-to-the-main-agent)).

If the user decides immediately against a marker the assistant just emitted, typing
`#scribe retire background-<n>` (once triaged) or `#scribe cancel last` cancels it
before execution.

## 2. Stage 1: Cheap Triage into an Issue Profile (`haiku` / `luna`)

`scribe-background-triage` is a lightweight Orbit job (and periodic/due routine,
`max_active_runs: 1`) running on `background_triage_crew` (default `haiku` or `luna`):

1. **`scribe.background-triage-prepare` (deterministic, zero model when idle).**
   Finds unsettled `pending_triage` marks. If none exist, returns `done: true` in a
   few milliseconds with no model call. Otherwise, reads a bounded slice of the
   originating transcript ending at `message_id` (for example, the preceding 25 turns,
   redacted through `Redactor`) plus the session's project, working directory, and any
   open Scribe group seat roster (`group_id`, caller seat/role, peer seats).
2. **`scribe_background_triage` (`agent_loop` on `haiku` or `luna`, `tools: []`).**
   Reads the dialogue around the marker ("the issue above") and produces a compact
   structured **Issue Profile**:
   - **`title`**: one-line summary of the tangent issue;
   - **`summary`**: 2–5 sentences stating what happened, any error/path/target seat
     named in the conversation, and the concrete outcome needed;
   - **`flagged_messages`**: the exact `message_id` span (and any verbatim user quote
     if the user stated a decision or rule) that encompasses the issue;
   - **`complexity`**: `low`, `medium`, or `high`, with a one-sentence `complexity_why`
     ([decision](./4_decisions.md#a-cheap-triage-model-builds-the-issue-profile-and-assigns-execution-complexity)):
     - `low` — straightforward ticket/friction filing, simple seat relay, or single
       Scribe entry write;
     - `medium` — backlog deduplication across workspaces, log/code verification, or
       multi-part task specification;
     - `high` — subtle root-cause investigation, architectural conflict check, or
       delicate cross-repository coordination.
3. **`scribe.background-triage-apply` (deterministic).**
   Verifies that every ID in `flagged_messages` exists in the session transcript,
   verifies any user quote character-for-character against typed user turns, applies
   `Redactor`, writes the entry `background-<n>` with `state: pending`, and settles
   the `mark` row so it is never triaged twice.

### Issue Profile shape (reusing `entries`)

Rather than introducing a separate queue schema, an issue profile is stored as a
structured `background` entry record alongside `open-item` and `decision` in
`crates/scribe-store/src/contract/entry/record.rs`:

```yaml
id: background-14
tag: background
state: pending            # pending | done | failed | withdrawn
triggered_by: assistant   # user | assistant (never conflates assistant markers with user consent)
session: s-2268
provider: antigravity
project: constellation
group: g-16               # optional: open Scribe group when present
complexity: low           # low | medium | high
flagged_messages: [m-41, m-42, m-44]
resolution: null          # filled at Stage 2 close (e.g. "Filed ORB-35539 and mailed scribe-0-capt")
related: [session:f0d7aba4-...]
```

Because `background-<n>` is an ordinary structured Scribe entry:

- `scribe entry list --tag background --state pending` and `scribe entry show
  background-14` inspect the queue with existing CLI verbs;
- `#scribe retire background-14` withdraws a pending item and `#scribe forget
  background-14` (or `#scribe forget s-<n>`) erases its text with existing settlement
  code;
- `background` is marked as an action/operational tag so `scribe search` and `scribe
  brief` keep routine profiles out of memory reads unless `--tag background` is asked
  for, while `SessionStart` counts any `failed` or stale `pending` profiles.

## 3. Stage 2: Complexity-Routed Execution and `scribe.transcript`

### 3.1 Executing routine/job and crew routing

An Orbit routine/job (`background-delegation-exec`, `max_active_runs: 1`) polls for
`scribe entry list --tag background --state pending --json` (a fast deterministic
step that exits immediately at zero model cost when empty). For each `pending`
profile, the workflow routes execution to the configured crew matching
`profile.complexity`:

| `profile.complexity` | Default crew | Typical work |
|---|---|---|
| `low` | `haiku` or `luna` | File a clear `proposed` task or friction, write a quote-checked Scribe record, or send a shift pointer message. |
| `medium` | `sonnet` | Search target backlogs for duplicates, inspect referenced files/commits, author a scoped task, and notify the owning seat. |
| `high` | `opus` or `carbon` | Diagnose a non-obvious failure across components or draft a nuanced follow-up specification as a `proposed` task / draft artifact. |

### 3.2 On-demand context via `scribe.transcript`

The Stage 2 agent starts with only the concise `background-<n>` profile and the text
of `flagged_messages`, keeping its starting prompt small (`STD-08 §R1`). When the
flagged turns refer to something earlier in the session (for example, an architectural
constraint agreed twenty turns back), the executing agent pulls wider context on
demand instead of failing or guessing:

- **CLI extension (`scribe transcript show`):** Today `scribe transcript show <id>`
  prints only the first five user turns of uncataloged transcripts
  ([0-scribe/2_design.md §5.8](../0-scribe/2_design.md)). It gains bounded window
  flags that work on **both** switched-on and uncataloged local transcripts (read-only,
  no store lock, redacted through `Redactor`):
  ```sh
  scribe --provider <provider> transcript show <session-id> \
    --around <message-id> [--turns 10] [--json]
  ```
  (`--from <message-id> --to <message-id>` is also accepted, capped at 40 turns and
  24,000 characters per call).
- **Orbit plugin read tool (`scribe.transcript-read`):** Exposed in
  `plugin/.orbit-plugin/plugin.yaml` with `execution_kind: read_only`,
  `agent_callable: true`, and **`mcp_scope: none`**
  ([decision](./4_decisions.md#scribetranscript-read-is-agent-callable-for-background-jobs-with-mcp_scope-none)).
  Setting `mcp_scope: none` keeps every interactive main session's MCP tool list
  empty, while granting `required_tools: [scribe.transcript-read]` to the Stage 2
  Orbit job lets sandboxed workers read bounded, redacted transcript windows without
  raw filesystem access to provider home directories.

### 3.3 Settlement, authority ceiling, and quiet feedback

- **Authority ceiling (`STD-05`).** `triggered_by: assistant` carries agent authority,
  never human approval. Stage 2 workers may file `proposed` tasks (carrying
  `scribe-background-<n>` for idempotent retry dedup), file frictions, write
  attributed Scribe notes (or user-quoted `decision`/`standard` entries only when a
  verified user quote exists in the transcript), and send shift pointer mail. They
  never edit repository checkouts directly, promote or dispatch tasks, approve
  `preferences`, or settle held operator decisions.
- **Closing the profile.** On completion, the job settles the entry (`scribe entry
  close background-<n> --author <crew> --note '<one-line outcome>' --related
  task:<id>`), moving `state` from `pending` to `done` (or `failed` on unrecoverable
  error, which surfaces in `orbit attention` and `SessionStart`).
- **No mid-chat wakeup.** Settling `background-<n>` never wakes the active interactive
  session. On the session's next normal hook turn, Scribe can append a single one-line
  receipt (`scribe: background-14 done → task:ORB-35539`), and `/scribe status` shows
  pending/done counts.

## 4. Delivery Slices

1. **Slice 1 — `background` entry profile & `scribe transcript show --around`.** Add
   the `IssueProfile` structured record under `tag = background` (`pending`, `done`,
   `failed`, `withdrawn`), `entry close` support for `background-<n>`, and bounded
   redacted turn-range reads in `scribe transcript show --around <message-id>
   --turns <n>` + `scribe.transcript-read` (`mcp_scope: none`).
2. **Slice 2 — `#scribe background:` Stop capture & Stage 1 triage job.** Parse
   standalone `#scribe background:` lines on user turns and `/scribe on` focus-role
   assistant turns at `Stop` (no `AGENT_HANDOFF`), ship `scribe-background-triage` on
   `haiku`/`luna`, and add the proactive one-line cue to `skills/scribe/`.
3. **Slice 3 — Stage 2 complexity-routed Orbit execution job/routine.** Wire the
   Orbit consumer workflow routing `low` / `medium` / `high` profiles to their
   configured crews with `scribe.transcript-read` and idempotent `proposed` task /
   shift-delegation settlement.

## 5. Concerns & Honest Limitations

- **Stripped tool outputs in raw transcripts.** Provider transcript parsers keep user
  and assistant prose messages and drop raw tool-result payloads. When an `advisor`
  or `chief` emits `#scribe background:` for an error it saw inside a tool result, it
  should name the error or path in the sentence above (or inside the `#scribe
  background:` line itself) so Stage 1 triage sees it in prose.
- **Triage mis-sizing complexity.** A cheap triage model (`haiku` or `luna`) can
  occasionally underestimate a subtle issue as `low`. Allowing a `low` Stage 2 worker
  to escalate a profile once (`complexity: low -> medium`, returning `state: pending`
  with a note, capped at one escalation) recovers cleanly without over-provisioning
  every run.
- **Routine latency vs. live shifts.** Because Stage 1 and Stage 2 run out of band via
  Orbit jobs/routines rather than blocking the prompt, pickup takes one routine tick
  (typically 30–60 seconds when due) rather than completing synchronously inside the
  turn.
- **Workstation vs. remote host locality.** Live provider transcripts and local shift
  mail rooms live on the workstation where the interactive chat runs; Stage 1 triage
  (and any Stage 2 delegation touching local shift mail or unrelayed transcripts)
  must run on that host or read relayed transcript windows.

## Task References

- [ORB-25159] — earlier fixed-window work-intake tool that lacked a triage pass and proactive assistant triggers.
- [ORB-27655] — added structured entry records (`decision`, `open-item`), reused here for `background-<n>` issue profiles.
- [ORB-27911] — established Scribe's prepare/apply Orbit job boundary with no in-binary model calls.
- [ORB-28770] — created the read-only `transcript` app extended here with `--around` message windows.
- [ORB-35382] — authored this design.
- [ORB-35539] — aligned Antigravity `PreInvocation` and `Stop` hook behavior used by `#scribe background:` capture.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
