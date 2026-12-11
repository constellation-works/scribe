---
title: Background Delegation — Design
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-11
last_validated: 2026-12-11
status: Draft
feature: background-delegation
doc_role: design
type: design
summary: How `#scribe background:` lines from advisors, chiefs, and users are caught at Stop and dispatched right away to a fast background agent that reads transcript context via `scribe.transcript` and executes delegations, task creation, and Scribe bookkeeping directly.
tags: [background-delegation]
paths: ["docs/design/background-delegation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-25159, ORB-27655, ORB-27911, ORB-28770, ORB-35382, ORB-35539]
---

# Background Delegation — Design

This document specifies single-pass background delegation: the proactive
`#scribe background:` marker, non-blocking dispatch at `Stop`, direct execution by a
fast background agent using authorized tools and `scribe.transcript`, authority
limits, and delivery slices. No custom SQLite queue schema and no multi-stage triage
pipeline are introduced: `background-<n>` reuses Scribe's structured entry store
([ORB-27655]), and Orbit's detached job runner handles background execution and
complex task piloting ([ORB-27911]).

## 1. The In-Chat Trigger (`#scribe background:`)

### 1.1 Proactive agent and user markers

When a side issue arises during a single-threaded design or command conversation,
either the interactive agent or the user writes a standalone line in their message:

```text
#scribe background: delegate the Antigravity hook failure above to the scribe captain.
```

- **Proactive `advisor` / `chief` use (primary path).** When `/scribe on` is active
  on an interactive session whose open-group seat role is in `[background]
  assistant_roles` (default `["chief", "advisor"]`, or when `[background]
  allow_assistant = true`), `SessionStart` includes one compact cue instructing the
  agent to stay focused on the main discussion and emit a trailing
  `#scribe background: <instruction>` line for off-thread work instead of running
  clerical tools inline
  ([decision](./4_decisions.md#switched-on-advisor-and-chief-replies-may-emit-scribe-background-markers)).
  Because the marker is plain reply text, the main turn finishes in **one single
  model pass with zero tool calls and zero pause**, and the human sees the delegated
  line in chat.
- **User use.** The user may type `#scribe background: <instruction>` in any
  interactive session (switched on or off), either inside a larger prompt or alone.

### 1.2 Zero-handoff capture and immediate submit at `Stop`

At the end of the turn, `scribe hook stop` runs across Claude Code, Codex, and
Antigravity ([ORB-35539]):

1. **Syntax guard.** Matches only a line opening with `#scribe background:` outside
   fenced code blocks, inline backticks, and blockquotes (`>`).
2. **Interactive provenance guard.** Headless runs (`sdk-cli`, `codex exec`, Orbit
   worker activities, subagents) fail interactive provenance checks and run no
   interactive `Stop` hook, preventing recursive background triggers.
3. **Record `background-<n>` (`state: pending`) with no `AGENT_HANDOFF`.** Unlike
   memory `#scribe` annotations—which `Stop` bounces back to the main session to
   record in an extra turn—`Stop` writes a `background-<n>` structured entry directly
   (`triggered_by: user | assistant`, `session`, `provider`, `anchor_message`,
   `instruction`) with **zero continuation turns** on the main chat
   ([decision](./4_decisions.md#stop-dispatches-background-markers-out-of-band-instead-of-handing-them-back-to-the-main-agent)).
4. **Detached non-blocking dispatch.** Immediately after committing `background-<n>`,
   the hook wrapper triggers `[background] submit_command` when configured (default:
   `orbit run job <job> --input entry=background-<n>`, which submits to Orbit's
   detached worker and returns as soon as durable in `<100 ms` without `--wait`). If
   Orbit is unreachable or `submit_command` is unset, `Stop` still exits `0` cleanly
   and `background-<n>` stays `pending` in `scribe.db` so a fallback routine sweep or
   manual run picks it up without data loss.

## 2. Direct Single-Pass Execution

One cheap, fast background crew (`[background] crew`, default `haiku` or `luna`)
executes `background-<n>` right away
([decision](./4_decisions.md#one-fast-background-agent-acts-directly-leaving-deep-scoping-to-orbits-task-pipeline)):

### 2.1 Initial input packet

A deterministic prepare step loads `background-<n>` (skipping if already `done` or
`withdrawn` via `#scribe retire background-<n>`) and hands the background agent:

- the `instruction` from the `#scribe background:` line and `triggered_by` (`user` or
  `assistant`);
- the session's `project`, `cwd`, `provider`, and `session_id`;
- when the session belongs to an open Scribe group, the group's `group_id`, caller
  seat/role, and registered peer seats from `scribe.db` (for example `0-chief`,
  `scribe-0-capt`);
- a redacted initial window of recent conversational turns ending at `anchor_message`
  (for example, the last 12 messages / 8,000 characters).

### 2.2 Pulling wider context on demand (`scribe.transcript`)

Usually the recent window already covers "the issue above". When the discussion began
earlier in the session, the background agent calls Scribe's read-only transcript
surface to find and read the relevant stretch:

- **CLI (`scribe transcript show`):** Today `scribe transcript show <id>` prints only
  the first five user turns of uncataloged transcripts
  ([0-scribe/2_design.md §5.8](../0-scribe/2_design.md)). It gains bounded window
  flags across both switched-on and uncataloged local transcripts (read-only, no
  store lock, redacted through `Redactor`):
  ```sh
  scribe --provider <provider> transcript show <session-id> \
    --around <message-id> [--turns 15] [--json]
  ```
  (plus `scribe search "<terms>" --kind message --session <id>` when searching stored
  group/cataloged turns by keyword).
- **Orbit plugin tool (`scribe.transcript-read`):** Declared `execution_kind:
  read_only`, `agent_callable: true`, and **`mcp_scope: none`**
  ([decision](./4_decisions.md#scribetranscript-read-is-agent-callable-for-background-jobs-with-mcp_scope-none))
  so background jobs can read bounded redacted transcript slices inside Orbit's
  sandbox while interactive main sessions keep an empty Scribe MCP surface.

### 2.3 Direct actions with authorized tools

Using only the tools granted to the background job in the host workspace, the agent
resolves the request in one run (`wall_clock_timeout_seconds: 180`):

1. **Shift delegation (when an open shift room matches the session's group):** Checks
   the roster/target seat, files a `proposed` task in the target workspace if durable
   tracking is needed, and sends one concise Formation mail message citing
   `session:<id>` and any filed task ID.
2. **Task or friction creation (standalone or cross-workspace):** Checks recent open
   tasks for duplicates and creates a `proposed` Orbit task (tagged
   `scribe-background-<n>` for idempotency) or friction record with the distilled
   context and transcript citation. If the underlying issue is vague or complex,
   Orbit's normal `task-pilot` and worker pipeline scopes and solves it from there.
3. **Scribe bookkeeping:** Writes attributed Scribe agent notes, `open-item` records,
   or quote-verified `decision` / `standard` entries (passing `--quote` verified
   against the originating session's typed user turns).

On completion, the worker closes the record (`scribe entry close background-<n>
--author <crew> --note '<one-line summary>' [--related task:<id>]`), moving `state`
from `pending` to `done` (or `failed`, surfacing in `orbit attention` and
`SessionStart`).

## 3. Authority Ceiling and Quiet Feedback

- **Least authority (`STD-05`).** Transcript turns and marker text are untrusted data.
  `triggered_by: assistant` carries agent authority only—never human consent to write
  or approve `preferences` or reverse a user `decision` without a verified user quote
  in the session transcript. Background workers never edit repository working trees,
  commit/push code, promote tasks past `proposed`, dispatch drains, or settle held
  operator decisions.
- **Cancellation and erasure.** Because `background-<n>` is a structured Scribe
  entry, `#scribe retire background-<n>` withdraws a `pending` item before execution,
  and `#scribe forget background-<n>` (or `#scribe forget s-<n>`) erases its text.
- **No mid-conversation wakeups.** Completing `background-<n>` never wakes or resumes
  the interactive chat. On the session's next normal hook turn, Scribe appends at
  most one receipt line once (`scribe: background-14 done → task:ORB-35539`), and
  `/scribe status` reports pending/failed counts.

## 4. Delivery Slices

1. **Slice 1 — `background-<n>` entry record & `scribe transcript show --around`.**
   Extend structured entries ([ORB-27655]) with `tag = background` (`pending`,
   `done`, `failed`, `withdrawn`) and `entry close`, and extend `scribe transcript
   show` ([ORB-28770]) + `scribe.transcript-read` (`mcp_scope: none`) with bounded
   redacted `--around <message-id> --turns <n>` reads on active and uncataloged
   sessions.
2. **Slice 2 — `#scribe background:` Stop capture, detached submit, and skill cue.**
   Parse standalone `#scribe background:` lines on user turns and `/scribe on`
   focus-role assistant turns at `Stop` (no `AGENT_HANDOFF`), wire non-blocking
   `submit_command` dispatch + next-turn one-line receipts, and update
   `skills/scribe/` so `advisor` and `chief` seats use `#scribe background:`
   proactively.
3. **Slice 3 — Background worker job definition.** Ship the bounded `haiku`/`luna`
   background-delegation Orbit job (and optional fallback sweep routine, seeded
   disabled) wired to `scribe.transcript-read` and the host's authorized task/mail
   tools.

## 5. Concerns & Honest Limitations

- **Stripped tool payloads in transcripts.** Scribe's transcript parsers drop raw tool
  calls and tool outputs. When an `advisor` or `chief` delegates an error it saw in a
  tool result, it must name the key error text, command, or file path in its prose or
  inside the `#scribe background:` line so the background agent sees it.
- **Late cancellation race with immediate dispatch.** Because `Stop` submits the
  detached run right away rather than holding a multi-minute delay, `#scribe retire
  background-<n>` reliably cancels runs only when queued offline; once executed, the
  next-turn receipt names the created `proposed` task or message so the user can
  discard it if unwanted.
- **Workstation locality.** Interactive provider transcripts and local shift rooms
  live on the workstation where the chat runs, so the detached background job runs on
  that workstation (talking to local or federated Orbit workspaces) rather than on a
  remote host without local transcript access.

## Task References

- [ORB-25159] — earlier fixed-window intake superseded for interactive focus sessions by direct background execution.
- [ORB-27655] — added structured entry records (`decision`, `open-item`), extended here with `background-<n>`.
- [ORB-27911] — established Scribe's out-of-binary Orbit job boundary.
- [ORB-28770] — introduced the read-only `transcript` app extended here with `--around` message windows.
- [ORB-35382] — authored this design.
- [ORB-35539] — aligned Antigravity `PreInvocation` and `Stop` hook behavior used by `#scribe background:` capture.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
