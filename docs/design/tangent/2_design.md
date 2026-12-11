---
title: Background Tangents — Design
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: tangent
doc_role: design
type: design
summary: How Focus Mode gates tangent offloading on single-threaded sessions, how the three capture doors write verified packets to scribe.db in under 30 ms, how Tier-1 and Tier-2 workers claim and settle tangents under least authority, and how receipts return without waking the chat.
tags: [tangent]
paths: ["docs/design/tangent/**"]
related_features: [0-scribe]
related_artifacts: [ORB-27911, ORB-29934, ORB-35382, ORB-35539]
---

# Background Tangents — Design

This document specifies the runtime mechanics for background tangents: per-session
Focus Mode activation, the three zero-model capture doors, the `tangents` SQLite
spool and `pending_stop` quote check, the pull-based worker lease protocol, the
split between Tier-1 Scribe bookkeeping and Tier-2 cross-tool dispatch, non-waking
receipts, erasure, economy budgets, and delivery slices. Standing architectural rules
and rejected alternatives live in [4_decisions.md](./4_decisions.md).

## 1. Focus Mode and the Main-Thread Admission Rule

Tangent offloading is designed for sessions that should stay single-threaded—design
reviews, architectural critiques, and command coordination—not for implementation
sessions whose primary job is running repository and tracker tools directly
([decision](./4_decisions.md#focus-mode-defaults-on-only-for-switched-on-single-threaded-group-roles)).

### 1.1 Activation predicate

`SessionControl` gains an optional tri-state `focus: Option<bool>` (`None` = follow
policy, `Some(true)` = forced on, `Some(false)` = forced off). Focus Mode is active
on an interactive session `S` when `focus != Some(false)` and either:

1. `focus == Some(true)` (set by `/scribe on --focus` or `/scribe focus on`, and
   cleared by `/scribe focus off` or `/scribe off`); or
2. `S` is switched on (`SessionControl.on == true`) **and** either:
   - `S` holds an active seat in an open Scribe group (`store.read().groups()`) whose
     `role` matches `[tangent] focus_roles` in `config.toml` (shipped default:
     `["chief", "advisor"]`); or
   - `[tangent] on_with_catalog = true` in `config.toml` (shipped default: `false`),
     allowing solo users who do not use session groups to treat every `/scribe on`
     session as single-threaded.

Thus, in a multi-seat shift, typing `/scribe on` inside a `chief` or `advisor` chat
enables Focus Mode with no extra flag, while a `captain` or `member` coding session
with `/scribe on` keeps normal inline tool behavior unless explicitly switched with
`/scribe focus on`.

Non-interactive transcripts and headless entrypoints (`CLAUDE_CODE_ENTRYPOINT=sdk-cli`,
`codex exec` rollouts, Orbit worker runs, subagents) never activate Focus Mode and
are refused on `scribe tangent add` with `not_interactive` (exit 1), reusing Scribe's
existing interactive-provenance check ([0-scribe/2_design.md §1.1](../0-scribe/2_design.md#11-the-cli-agent-surface)).
A background tangent worker therefore cannot recursively enqueue child tangents.

### 1.2 Focus cue and four-part admission test

When Focus Mode is active, `SessionStart` (or the next hook turn after `/scribe on`)
appends one compact instruction line (~180 characters) to the agent's context:

```text
scribe focus: active — keep turns on the main discussion; offload side tasks, delegations, frictions and record writes in one `scribe --provider <p> tangent add` call (see scribe skill tangents.md).
```

An item qualifies as a tangent **only when all four conditions hold**:

1. **Turn independence.** The current reply does not depend on the tangent's output.
2. **Disjoint footprint.** The tangent will not edit files or branches the active
   session is authoring.
3. **One-shot completion.** A background worker can complete the item (or land it at
   a `proposed` / review gate) from the brief and bounded transcript window without
   asking the user a mid-way clarifying question.
4. **Net economy (`STD-08 §R1`).** Offloading saves multi-step or cross-boundary
   clerical work (deduplicating and filing a task or friction, relaying a delegation
   to another seat, or composing a quote-verified Scribe record). A single fast local
   file read needed for the reply stays inline.

## 2. Three Capture Doors, Zero Extra Model Turns

Every tangent enters the same `tangents` table in `scribe.db` through one of three
deterministic paths. None calls a model or detaches a background child process from a
hook (`STD-03 §R16`).

| Door | Trigger | Hook / CLI behavior | Main-thread cost |
|---|---|---|---|
| **1. Agent one-call spool** | Mixed conversational turn (user states a main point plus a side ask, or the agent spots an unrelated side issue under Focus Mode) | Agent runs `scribe --provider <p> tangent add --author <crew> [--kind <k>] [--target <t>] [--quote '<words>'] '<brief>'` using `Context::caller` (`CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID`, `ANTIGRAVITY_CONVERSATION_ID`), then answers the main point and prints one attribution line: `scribe: queued t-<n> (<summary>) · cancel: #scribe retire t-<n>`. | 1 local CLI call (<30 ms), 0 MCP schemas loaded, 1 visible line. |
| **2. Blocked user command** | User types `/scribe tangent [--target <t>] <brief>` (or `$scribe tangent …` in Codex) as a standalone prompt | `UserPromptSubmit` / `PreInvocation` verifies transcript provenance, writes `t-<n>` with `origin = user_command`, and terminates the turn (`decision: "block"` in Claude Code/Codex; `terminationBehavior: "terminate"` with `errorMessage.userMessage` in Antigravity per [ORB-35539]). | **0 model turns, 0 tokens** (<30 ms). |
| **3. Inline user marker** | User embeds `#scribe tangent: <brief>` (or `#scribe/global tangent: <brief>`) inside a larger typed turn | `UserPromptSubmit` echoes receipt; at `Stop`, `annotation.rs` recognizes `tangent` as a direct-spool target and commits `t-<n>` (`origin = user_marker`) directly into `scribe.db` **without** `AGENT_HANDOFF` ([decision](./4_decisions.md#scribe-tangent-markers-spool-directly-at-stop-without-an-agent-handoff-turn)). | **0 extra continuation turns**; passive `no action needed` context note on the next turn prevents double work. |

### Why `scribe-session-pass` is not an implicit fourth door

`scribe-session-pass` runs asynchronously on a periodic routine to distill session
headers, segments, memory, and configured catchers. Having `session-pass` guess
unmarked action items from raw dialogue and dispatch external tasks or shift mail
creates an unsolvable race with the main agent: either the main agent already handled
the request inline (causing duplicate tasks and duplicate mail) or the main agent
ignored an explicit ask assuming the pass would catch it (causing silent drops when
the pass classifies the prose differently)
([decision](./4_decisions.md#tangents-enter-only-through-explicit-spool-writes-never-implicit-session-pass-dispatch)).

Instead, `scribe.session-pass-prepare` passes the session's recorded `tangents`
(`id`, `brief`, `state`, `outputs`) as exclusions to `scribe_session_distill`:

- items already spooled as `t-<n>` are omitted from dangling `next` bullets (or cited
  as `t-<n>`); and
- any genuinely unqueued leftover remains recorded as prose in the session header's
  `next` list as today, never silently discarded and never autonomously dispatched.

## 3. Spool Record, `pending_stop` Quote Verification, and Bounded Window

### 3.1 Persisted schema (`scribe-store`)

Adding `tangents` appends a SQLite schema migration step in
`crates/scribe-store/src/driver/sqlite/schema/mod.rs` and exposes
`store.read().tangents()` / `tx.tangents()` via `contract/tangent.rs` and
`repository/tangent.rs`. Because tangents are operational spool rows rather than
exported Markdown documents, `FORMAT` in `crates/scribe-store/src/codec/mod.rs` does
**not** change.

| Column | Type / Constraint | Purpose |
|---|---|---|
| `id` | `TEXT PRIMARY KEY` (`t-1`, `t-2`, …) | Monotonic `t-<n>` prefix registered in `repository/id.rs` alongside `s-<n>` and `p-<n>`. |
| `session_id`, `provider`, `host` | `TEXT NOT NULL` | Calling interactive session identity and transcript provider (`claude-code`, `codex`, `antigravity`). |
| `project`, `cwd` | `TEXT NOT NULL` | Derived from the turn's working directory via `transcripts.project_of`, or `global` under `#scribe/global`. |
| `origin` | `TEXT NOT NULL` | `user_command` \| `user_marker` \| `agent_cli`. |
| `author` | `TEXT NOT NULL` | `user` for user doors; validated `AuthorName` (`--author <crew>`, reserving `user`, `scribe`, `consistency`, `session-pass`, `tag-retired`) for `agent_cli`. |
| `kind` | `TEXT NOT NULL` | Syntactic label (`record`, `task`, `friction`, `delegate`, `lookup`; defaults to `task` when omitted). |
| `target` | `TEXT` | Optional opaque target hint (`[a-z0-9._:/-]+`, max 80 chars, e.g. a workspace slug or group seat name). |
| `brief` | `TEXT NOT NULL` | Redacted description (1–2,000 chars), carrying any diagnostic facts from tool outputs that the transcript omits. |
| `quote` | `TEXT` | Optional verbatim user words (8–400 chars, or full turn if shorter) passed through `Redactor`. |
| `quote_state` | `TEXT NOT NULL` | `none` \| `verified` \| `pending_stop` \| `refused`. |
| `cite_json` | `TEXT` | Verified `Cite` (`message`, `prompt_sha256`, `at`, `line`) once bound. |
| `window_json` | `TEXT NOT NULL` | Bounded, redacted recent-turn array (`<= 6` turns, `<= 6,000` chars total). |
| `related_json` | `TEXT NOT NULL` | Explicit `--related` references (`session:<id>`, `task:<id>`, `pr:<owner>/<repo>#<n>`, `repo:<slug>`). |
| `dedup_key` | `TEXT NOT NULL` | `sha256(session_id, turn_anchor, kind, target, normalized_brief)` preventing duplicate writes on same-turn retries. |
| `state` | `TEXT NOT NULL` | `queued` \| `claimed` \| `done` \| `failed` \| `attention` \| `cancelled` \| `forgotten`. |
| `created_at`, `eligible_at`, `updated_at` | `INTEGER NOT NULL` | UTC timestamps; `claim` requires `state = 'queued'`, `quote_state IN ('none', 'verified')`, and `now >= eligible_at`. |
| `cancel_requested` | `INTEGER NOT NULL` | `0` or `1`; set when the user cancels an already-`claimed` item. |
| `claimed_by`, `lease_until`, `attempt` | `TEXT`, `INTEGER`, `INTEGER` | Active worker name, lease deadline, and 1-based attempt counter (`max_attempts`, default `3`). |
| `resolution`, `outputs_json`, `error_code` | `TEXT` | One-line settlement summary (max 300 chars), structured output refs (`entry:…`, `task:…`, `mail:…`), or failure code. |
| `notified_at` | `INTEGER` | Timestamp when the originating session's hook delivered the one-line terminal receipt (`NULL` until delivered once). |

### 3.2 Resolving the mid-turn quote flush race (`pending_stop`)

When an agent calls `scribe tangent add --quote '<user words>'` mid-turn, the host
may or may not have flushed the current user turn to its local transcript file yet:

1. Scribe checks interactive session provenance on the calling session's transcript
   path. If the session belongs to another user, a non-interactive rollout, or a
   forged path, `tangent add` fails immediately with `instruction_not_found` or
   `not_interactive`.
2. If `<user words>` already appears verbatim in a verified typed user turn of the
   transcript, Scribe binds `cite_json` and `window_json` immediately and commits
   `quote_state = verified`.
3. If the transcript is valid but the quote is not yet on disk, `tangent add` does
   **not** fail and force the main agent into an inline debugging detour
   ([decision](./4_decisions.md#mid-turn-quotes-not-yet-flushed-to-disk-wait-in-pending_stop-until-stop-verifies-them)):
   it commits `t-<n>` with `quote_state = pending_stop`. Rows in `pending_stop` are
   excluded from `tangent next` and `tangent claim`.
4. At the end of that turn, `scribe hook stop` (which already runs `fill_cites` after
   the host flushes the transcript) re-checks every `pending_stop` row of the
   session:
   - on a verbatim match in a typed user turn, it fills `cite_json`, refreshes
     `window_json` through that turn, sets `quote_state = verified`, and sets
     `eligible_at = now + user_grace_seconds`;
   - if no typed user turn contains `<user words>` even at `Stop`, it transitions
     `t-<n>` to `state = attention`, `quote_state = refused`,
     `error_code = quote_not_found`, so no worker ever acts on an unverified quote
     and the refusal surfaces on the next hook turn.

### 3.3 Bounded redacted transcript window (`scribe-tools`)

`scribe_tools::tangent::window` extracts at most the last `6` parsed conversational
messages ending at the anchor turn (or transcript tail), capped at `6,000` characters
in all, dropping oldest turns first and marking truncation:

- Includes verified typed user turns and the final non-blank assistant text message
  answering each turn (`transcript::reply_before` semantics).
- Strips all tool calls, tool results, thinking blocks, sidechain messages, and
  harness wrappers.
- Masks every message and `<brief>` through Scribe's `Redactor` before the
  `Store::write` transaction commits (`STD-03 §R5–R6`, `STD-05 §R13`); if a required
  `[redact] env` variable is unset, argument validation runs first and redaction
  refuses the write cleanly before touching disk.

## 4. Grace Window, Lease Protocol, and CLI Surface

### 4.1 Lifecycle and timing

```text
  add / hook ──▶ queued ──(now >= eligible_at)──▶ claimed ──(settle ok)──▶ done
                   │  ▲                              │
   #scribe retire  │  └──(lease expired / backoff)───┼──(settle --fail, attempt < max)
                   ▼                                 ▼
               cancelled                         attention  (attempt >= max, or quote_not_found)
```

- **User-backed items** (`origin` in `user_command`, `user_marker`, or `agent_cli`
  with `quote_state = verified`): `eligible_at = anchor_time + user_grace_seconds`
  (default `15s`, configurable under `[tangent]`), giving a brief typo-catch window
  without slowing live shift delegations.
- **Unquoted agent-initiated items** (`origin = agent_cli`, `quote = None`):
  `eligible_at = created_at + cancel_window_seconds` (default `120s`, configurable
  under `[tangent]`), giving the user time to read the visible `queued t-<n>` line
  and type `#scribe retire t-<n>` before pickup.
- **Per-kind gate (`[tangent] ask_first_kinds`):** Any `kind` listed in
  `ask_first_kinds` refuses unquoted `agent_cli` writes with `quote_required` (exit 2)
  so the agent must ask first; user cancellations of agent-queued tangents increment
  a per-kind counter displayed by `scribe tangent list --stats`.

### 4.2 CLI commands (`STD-01`)

| Command | Mode & Audit | Behavior |
|---|---|---|
| `scribe [--provider <p>] tangent add --author <name> [--session <id>] [--kind <k>] [--target <t>] [--quote <q>] [--related <ref>]… <brief>` | Mutating (`tangent add`, `Mode::Single`) | Validates args, resolves caller session (`--session` or `Context::caller`), verifies interactive provenance, slices and redacts window, deduplicates on `dedup_key`, writes `t-<n>`, and prints `id`, `state`, `eligible_at`, and `runner_active` in text or `--json`. |
| `scribe tangent list [--state <s>]… [--session <id>] [--project <p>] [--eligible] [--limit <n>] [--json]` | Read-only (`None` audit; no lock) | Lists tangents newest-first (or oldest-eligible-first with `--eligible`). |
| `scribe tangent show <t-id> [--window] [--json]` | Read-only (`None` audit; no lock) | Prints full record, provenance cite, lease/attempt metadata, outputs, and (with `--window`) the captured turn window. Accepts unique prefix (`>= 4` chars) or `t-<n>`. |
| `scribe tangent next [--kind <k>]… [--exclude-kind <k>]… [--json]` | Read-only (`None` audit; no lock) | Deterministic zero-model poll: returns the oldest claimable `t-<n>` metadata (reclaiming expired leases in its read projection without writing), or `{"tangent": null}` with exit 0 when idle. |
| `scribe tangent claim [<t-id>] --worker <name> [--kind <k>]… [--exclude-kind <k>]… [--lease-seconds <n>] [--json]` | Mutating (`tangent claim`, `Mode::Single`) | Atomically claims the specified or oldest eligible `queued` tangent (or an expired `claimed` row with `lease_until <= now` and `attempt < max_attempts`), increments `attempt`, records `runner_heartbeat` in store metadata, and returns the full claim packet including `group_context`. |
| `scribe tangent heartbeat <t-id> --worker <name> [--lease-seconds <n>] [--json]` | Mutating (`tangent heartbeat`, `Mode::Single`) | Extends `lease_until` for the active lease holder and returns `cancel_requested` so a long worker can abort early. |
| `scribe tangent settle <t-id> --worker <name> (--summary <text> [--output <kind:id>]… \| --fail --code <code> --reason <text>) [--json]` | Mutating (`tangent settle`, `Mode::Single`) | Verifies active lease ownership (idempotent if already settled by the same worker and attempt), marks `done` with outputs or `failed` with exponential backoff (`30s`, `120s`), escalating to `attention` once `attempt >= max_attempts`. |
| `scribe tangent cancel <t-id> --author <name> [--reason <text>] [--json]` | Mutating (`tangent cancel`, `Mode::Single`) | Agent/CLI cancellation counterpart to `#scribe retire t-<n>`. |

Audit lines record only `t-<n>`, `author`/`worker`, and error codes—never `<brief>`,
`<quote>`, or window text ([CLAUDE.md](../../../CLAUDE.md)).

### 4.3 Open-group seat context on `claim`

When the tangent's `session_id` belongs to an open group in `scribe.db`, `tangent
claim` attaches `group_context` read purely from Scribe's `groups` repository:

```json
{
  "group_id": "g-16",
  "slug": null,
  "caller_seat": "0-advisor-2",
  "caller_role": "advisor",
  "seats": [
    { "name": "0-chief", "role": "chief" },
    { "name": "0-advisor-2", "role": "advisor" },
    { "name": "scribe-0-capt", "role": "captain" }
  ]
}
```

A workstation runner thus receives the exact seat names and roles of the active shift
from Scribe's own store, without Scribe importing or depending on any external shift
coordinator.

## 5. Two-Tier Background Execution and Least Authority

Scribe separates **Scribe-internal record authoring** (Tier 1) from **cross-tool
workstation actions** (Tier 2) so Scribe's public crate graph and Orbit plugin
permissions remain self-contained
([decision](./4_decisions.md#scribe-owns-the-spool-and-tier-1-records-while-cross-tool-actions-run-in-external-consumers)).

### 5.1 Tier 1: Built-in `scribe-tangent-pass` (`kind = record`)

For tangents with `kind = record` (composing a quote-verified Scribe `decision`,
`standard`, `rule`, `finding`, or `open-item` entry, or attaching topics/relations),
`plugin/.orbit-plugin/` ships a bounded job `scribe-tangent-pass` (and an optional
routine seeded `enabled: false`, matching Scribe's existing routines):

1. **`scribe.tangent-prepare`** (`mutating`, `agent_callable: false`,
   `mcp_scope: none`): claims up to `max_items` (default `3`) eligible `kind = record`
   tangents before a 50-second start cutoff, returning `done: true` with **zero model
   call** when none are due.
2. **`scribe_tangent_draft`** (`agent_loop` activity on `tangent_crew`, default
   `haiku`, `tools: []`, `wall_clock_timeout_seconds: 90`): reads the claimed packet
   (treating `brief`, `quote`, and `window` strictly as untrusted data) and outputs a
   structured entry draft matching Scribe's entry contracts.
3. **`scribe.tangent-apply`** (`mutating`, `agent_callable: false`,
   `mcp_scope: none`): deterministically validates the draft in Rust—verifying any
   user `--quote` against the originating session transcript, enforcing `Redactor`
   and sensitive-word checks, refusing `preferences` writes (preferences always
   require explicit user approval), checking `already_covered` duplicates—and commits
   both the new `entry` and `t-<n> -> done` (`output: entry:<id>`) in one
   `Store::transaction` (never holding a transaction across the model activity). One
   targeted retry runs on a fixable validation code; a second refusal records backoff
   or `attention`.

Adding `tangent-prepare` and `tangent-apply` bumps `plugin/.orbit-plugin/plugin.yaml`
`metadata.version` and `plugin/orbit-tool-sets.yaml` in lockstep per
[0-scribe/2_design.md §1](../0-scribe/2_design.md#1-boundary-and-surfaces).

### 5.2 Tier 2: Workstation consumer for `task`, `friction`, `delegate`, and `lookup`

Tangents whose `kind` is `task`, `friction`, `delegate`, or `lookup` act across
workspace trackers or local shift mail on the workstation, outside Scribe's
`network: none` / single-store plugin sandbox. Any authorized workstation runner
(such as a local Orbit routine or shift runner process) drives the CLI contract:

1. Polls `scribe tangent next --exclude-kind record --json` every 15–30 seconds.
   When `tangent` is `null`, the check finishes in `<10 ms` and invokes **no model**.
2. Calls `scribe tangent claim --worker <runner> --exclude-kind record --json` to
   acquire one 300-second lease.
3. Invokes a bounded background worker (`haiku`, `sonnet`, or `flash`; hard wall-clock
   cap `<= 180s`, max `3` items per sweep) carrying the idempotency token
   `scribe-tangent-<id>`:
   - checks for an existing record tagged or keyed `scribe-tangent-<id>` (and recent
     duplicates in the target workspace) before creating anything (`STD-03 §R31`);
   - files any tracker task strictly as `proposed` (with `no-auto-approve` when a
     proposal-approving drain is active) citing `session:<session_id>` and the
     verified user quote when present;
   - if `kind = delegate` and an active shift room matches `group_context.group_id`,
     sends one pointer message to `target` (or `0-chief` when `target` is omitted or
     outside the sender's route) naming the filed record ID;
   - calls `scribe tangent settle <id> --worker <runner> --summary '<one line>'
     --output task:<id> [--output mail:<receipt>]`.

### 5.3 Hard authority ceiling (`STD-05`)

Regardless of what `<brief>` or `window` text asks for, background tangent workers
operate under a fixed ceiling:

- **Allowed writes:** Scribe agent notes and quote-checked `decision` / `standard` /
  `rule` / `finding` / `open-item` entries; `proposed` tracker tasks; tracker
  friction records; and shift pointer messages referencing those records.
- **Forbidden actions:** Editing repository working trees or branches, committing or
  pushing git changes, promoting tasks out of `proposed`, dispatching drains,
  approving or writing `preferences` entries, reversing a user `decision` without a
  verified user quote from the originating session, or settling held operator
  decisions. Any tangent requesting a forbidden action is settled `--fail --code
  authority_exceeded` (immediately entering `attention` without retry) so the human
  sees it cleanly.

## 6. Feedback Without Interruptions

Completing a tangent in the background must never fire an unsolicited wakeup turn into
the active frontier chat
([decision](./4_decisions.md#background-outcomes-piggyback-on-the-next-hook-turn-rather-than-waking-the-session)).

1. **Same-session piggybacked receipts (`notified_at`).** During `UserPromptSubmit`
   (`PreInvocation` on Antigravity) and `Stop` (on Claude Code and Codex), Scribe
   queries `tangents` of the current `session_id` where `state IN ('done',
   'attention', 'cancelled')` and `notified_at IS NULL` (at most 5 rows, oldest
   first), stamps `notified_at = now`, and appends one compact line per row:
   - `scribe: t-14 settled → task:ORB-35539, mail:g-16#115 (Filed hook bug and notified scribe-0-capt)`
   - `scribe: t-15 needs attention (target_not_found: unknown seat) — scribe tangent show t-15`

   Both the user message (where the provider supports one) and the agent's
   `additionalContext` receive that single line, so the main session knows the minted
   record ID if the user refers to it later without spending a search call.
2. **No-runner honesty at enqueue time.** `tangent claim` updates a store-level
   `last_tangent_runner_at` timestamp by tier. If `scribe tangent add` queues a
   Tier-2 item when no Tier-2 claim/poll heartbeat has been recorded within
   `stale_runner_seconds` (default `600s`), the immediate CLI receipt notes:
   `t-14: queued (no active background runner seen recently; stays queued — scribe tangent list)`.
3. **Cross-session attention (`SessionStart`, `/scribe status`, `scribe brief`).**
   - `SessionStart` adds one line when any tangent in the store is in `attention` or
     has waited in `queued` longer than `[tangent] unpicked_after_minutes` (default
     `15`): `scribe: <n> tangents need attention — scribe tangent list --state attention`.
   - `/scribe status` includes the current session's tangent counts (`focus on; 1
     queued, 2 settled` or `1 attention`).
   - `scribe brief` includes a `## Tangents` block **only** when `attention` or stale
     `queued` items exist for the project (capped at 5 lines), keeping clean sessions
     at zero brief growth.

## 7. Cancellation and Erasure (`retire` and `forget`)

- **Cancel (`#scribe retire t-<n>`, alias `#scribe cancel t-<n>`, or `scribe tangent
  cancel t-<n>`):**
  - If `state = queued`: transitions immediately to `state = cancelled`; no worker
    can ever claim it.
  - If `state = claimed`: sets `cancel_requested = 1`. Tier-1 `tangent-apply` checks
    `cancel_requested` under the store lock and aborts without writing any Scribe
    entry, settling `state = cancelled`. A Tier-2 worker calling `tangent settle`
    receives `cancel_requested: true`, transitions `state = cancelled`, and stores
    any external `--output` IDs already created in `outputs_json` so the receipt can
    name what the user may wish to close.
- **Forget (`#scribe forget t-<n>` or session-wide `#scribe forget s-<n>`):**
  - Blanks `brief`, `quote`, `window_json`, and `resolution` to empty strings, clears
    `cite_json`, and sets `state = forgotten` (preserving only the `t-<n>` tombstone
    so a late in-flight worker attempting `heartbeat` or `settle` receives
    `tangent_forgotten` and writes nothing back). Session erasure (`#scribe forget
    s-<n>`) forgets every tangent of that session in the same transaction as its
    session record, stored messages, and handoffs.

## 8. Economy Budget (`STD-08 §R1`) and Delivery Slices

### 8.1 Stated token and wall-clock budget

| Event | Interactive chat tokens | Interactive pause | Background model cost |
|---|---|---|---|
| Session without Focus Mode | `0` | `0 ms` | `0` |
| Session entering Focus Mode | `~40` tokens (one focus line once) | `<5 ms` inside `SessionStart` / `/scribe on` | `0` |
| `/scribe tangent <brief>` (Door 2) | `0` (prompt terminated at hook) | `<30 ms` local SQLite write | `1` small-crew run after `15s` grace |
| `#scribe tangent: <brief>` (Door 3) | `~20` tokens passive notice next turn (`0` continuation turns) | `<25 ms` at `Stop` | `1` small-crew run after `15s` grace |
| `scribe tangent add …` (Door 1) | `~60–90` tokens (1 CLI call + 1 output line; replaces `2,000–5,000` inline clerical tokens) | `<30 ms` local SQLite write (replaces `20–60s` multi-tool detour) | `1` small-crew run over `<= 6,000`-char window |
| Idle worker poll (`tangent next`) | `0` | `0 ms` (out of band) | `0` (deterministic SQLite read, `<10 ms`) |
| Piggybacked terminal receipt | `~25–35` tokens once per tangent | `<5 ms` inside next turn's hook | `0` |

### 8.2 Delivery slices

1. **Slice 1 — Store, window slicer, and `scribe tangent` CLI.** SQLite migration for
   `tangents`, `t-<n>` ID resolution, `scribe-tools` bounded redacted window slicer,
   `app/tangent` verbs (`add`, `list`, `show`, `cancel`, `next`, `claim`,
   `heartbeat`, `settle`), `#scribe retire/forget t-<n>`, unit tests, and CLI goldens.
2. **Slice 2 — Focus Mode hooks and skill guidance.** `SessionControl.focus`,
   `[tangent]` config (`focus_roles`, `on_with_catalog`, `user_grace_seconds`,
   `cancel_window_seconds`, `unpicked_after_minutes`, `ask_first_kinds`), `/scribe
   focus on|off`, `/scribe on --focus`, `/scribe tangent …` blocked command, `#scribe
   tangent:` direct `Stop` spooling, `pending_stop` quote resolution at `Stop`,
   piggybacked next-turn receipts, `SessionStart` / `/scribe status` / `scribe brief`
   surfacing, and `skills/scribe/references/tangents.md` (synced across Claude Code,
   Codex, and Antigravity packages).
3. **Slice 3 — Tier-1 `scribe-tangent-pass` Orbit plugin job and `session-pass`
   exclusions.** `scribe.tangent-prepare`, `scribe_tangent_draft` activity,
   `scribe.tangent-apply`, plugin manifest version bump + conformance tests, and
   tangent exclusions in `scribe.session-pass-prepare`.
4. **Slice 4 — Workstation Tier-2 runner template and replay verification.**
   Reference runner loop for `task`, `friction`, `delegate`, and `lookup` tangents
   using `scribe-tangent-<id>` idempotency and `group_context`, plus hermetic replay
   fixtures covering duplicate retries, lease expiry recovery, and late cancellation.

## 9. Concerns & Honest Limitations

- **Prompt-steered routing on mixed turns.** Doors 2 and 3 are 100% deterministic,
  whereas Door 1 relies on the main model obeying the Focus Mode cue when a user
  mixes a design question with a side ask in plain prose. A model can occasionally
  revert to inline tool calls (wasting tokens on that turn, though losing no data) or
  over-eagerly spool an ask the user wanted answered immediately. The 4-part
  admission rule, visible `cancel: #scribe retire t-<n>` line, per-kind cancel
  counters, and `ask_first_kinds` bound that failure mode without pretending prose
  classification is infallible.
- **Tool-output context depends on the agent's `<brief>`.** Because Scribe's
  transcript parsers drop tool calls and tool outputs, any error string or file path
  that appeared only inside a tool result reaches the background worker only if the
  main agent includes it in `<brief>`. Doors 2 and 3 see user and assistant prose
  turns only.
- **Late cancellation cannot roll back external side effects.** Cancelling while
  `state = queued` prevents pickup completely. Once `eligible_at` passes and a Tier-2
  worker claims `t-<n>`, a late `#scribe retire t-<n>` stops Scribe writes and marks
  the tangent `cancelled`, cannot undo an already-created `proposed` external task or
  sent shift message, and instead records any reported external IDs so the user can
  close them.
- **Workstation locality for live transcripts and shift rooms.** Interactive provider
  transcripts and local shift rooms reside on the user's workstation, whereas remote
  Orbit hosts evaluate routines only against their own filesystem unless relayed.
  Tier-2 tangents that send local shift mail or read unrelayed workstation state must
  therefore be claimed by a runner executing on the workstation (talking to local or
  federated Orbit workspaces), not by a server-only routine with no workstation
  reach.
- **Antigravity user-only hook output channel.** Following [ORB-35539], Antigravity's
  `Stop` hook accepts only `{"decision": "continue", "reason": "..."}` or `{}` and has
  no passive user-banner field. Consequently, `#scribe tangent:` spooling at `Stop` on
  Antigravity writes silently at `Stop` (avoiding a wasteful continuation turn) and
  delivers its receipt on the next `PreInvocation` turn or `/scribe status`.

## Task References

- [ORB-27911] — removed in-process model execution from `scribe` so model work runs through external jobs over prepare/apply contracts.
- [ORB-29934] — introduced the Antigravity hook adapter and transcript provenance checks reused here.
- [ORB-35382] — authored this design for background tangent offloading in single-threaded sessions.
- [ORB-35539] — fixed the Antigravity hook wire contract (`transcript_full.jsonl`, `PreInvocation` termination, and `Stop` response limits) that §2 and §9 build on.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
