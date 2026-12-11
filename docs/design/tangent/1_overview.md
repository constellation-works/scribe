---
title: Background Tangents — Overview
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
stage: designing
next: Owner review of the tangent spool and focus-mode design
feature: tangent
doc_role: overview
type: design
summary: A zero-model Scribe spool and leased worker contract that offloads side tasks, cross-seat delegations, frictions, and record bookkeeping from single-threaded design and command sessions without pausing the main conversation.
tags: [tangent]
paths: ["docs/design/tangent/**"]
related_features: [0-scribe]
related_artifacts: [ORB-27911, ORB-29934, ORB-35382, ORB-35539]
---

# Background Tangents — Overview

During a single-threaded design or command conversation—typically a `chief` or
`advisor` seat running with `/scribe on`—tangent items arise constantly mid-thought:
delegating a bug to another seat, filing a follow-up task or friction, or writing a
quote-checked Scribe `decision` or `standard` entry. Running those clerical detours
inline pauses the human, spends frontier model tokens on tool schemas and lookups,
and leaves administrative payloads in the main context window for the rest of the
session. **Background tangents** keep the main thread focused by capturing side work
in one fast local Scribe spool write (`scribe tangent`) and handing execution to an
out-of-band background worker with zero mid-turn model call and zero unsolicited
wakeup turns.

## 1. Motivation

An interactive frontier session pays three compounding taxes whenever it handles a
side item inline:

1. **Wall-clock conversational stalls.** Checking a target backlog for duplicates,
   reading tool schemas, filing a `proposed` ticket, looking up an active shift
   roster, sending a pointer message, and running a quote-verified Scribe entry write
   takes five to ten sequential tool calls before the human receives an answer to the
   actual design question.
2. **Frontier token spend on clerical work.** Formatting CLI flags, deduplicating
   tickets, and routing shift notices do not need frontier reasoning, yet executing
   them inside a large-context design chat pays frontier prompt-cache and output
   rates on every step.
3. **Permanent context pollution.** Tool schemas, task-list JSON, and roster payloads
   remain in the interactive transcript and tax every subsequent design turn until
   compaction.

Offloading tangents looks simple on the surface, yet four seams make naive designs
fail:

- **Double-execution vs. silent drops.** When the user mixes a design question and a
  side delegation in the same natural-language turn, an uncoordinated background
  transcript scanner either races the main agent and files duplicates or relies on the
  main agent silently ignoring asks that the background pass may miss.
- **Stripped tool context.** Scribe's transcript parsers deliberately drop tool calls
  and tool outputs ([0-scribe/2_design.md](../0-scribe/2_design.md)). When the user
  says to delegate "that error" to another seat, a pure transcript reader cannot see
  the tool failure unless the handoff captures a brief from the session.
- **Asynchronous transcript flushes.** Providers do not always flush the current user
  turn to the local transcript file before a mid-turn shell command runs ([ORB-29934],
  [ORB-35539]); a naive quote check mid-turn either fails and stalls the main agent or
  weakens provenance verification.
- **Boundary and wakeup discipline.** Scribe is a standalone public CLI and Orbit
  plugin that never calls external task trackers or shift mailers directly
  ([0-scribe/3_vision.md §1](../0-scribe/3_vision.md#1-outcome)) and runs no
  in-process models ([ORB-27911]), while an asynchronous subagent inside the chat
  harness wakes the frontier session mid-discussion when it returns.

## 2. Core Concepts

- **Focus mode** — per-session single-threaded posture instructing the interactive
  agent to keep turns on the primary discussion and offload side items through
  `scribe tangent add`; activates automatically when `/scribe on` is active on an
  open-group seat whose role is in `[tangent] focus_roles` (default `chief`,
  `advisor`), when `[tangent] on_with_catalog = true`, or via `/scribe on --focus`
  (`/scribe focus on|off`).
- **Tangent (`t-<n>`)** — one durable, redacted operational spool row in `scribe.db`
  holding session provenance, a short brief, an optional verified user quote, a
  bounded recent-turn transcript window, opaque routing hints (`kind`, `target`), and
  a leased lifecycle (`queued`, `claimed`, `done`, `failed`, `attention`,
  `cancelled`).
- **Admission test** — the four rules an item must pass before leaving the main
  thread: the current reply does not need its result, its footprint does not touch
  files the active session is editing, a worker can finish it without mid-way user
  questions, and offloading saves more than one cheap local read.
- **Grace and cancel window** — minimum age before a queued tangent becomes
  claimable (`15s` grace when backed by user-typed words or a verified user quote;
  `120s` cancel window when queued on an agent's own initiative), letting `#scribe
  retire t-<n>` abort unwanted pickups.
- **Piggybacked receipt** — a single one-line settlement or failure summary delivered
  at most once on the originating session's next `UserPromptSubmit` or `Stop` hook
  turn (`notified_at`), keeping background completion silent until a turn is already
  in flight.

## 3. At a Glance

```text
interactive session (/scribe on, focus mode)
  ├── mixed turn ──▶ 1 CLI call: `scribe tangent add` (<30 ms, 0 model) ──┐
  ├── pure aside ──▶ `/scribe tangent …` (hook blocks prompt, 0 turns)  ──┼─▶ scribe.db `tangents` (t-<n>)
  └── inline mark ─▶ `#scribe tangent: …` (Stop spools, no handoff turn) ─┘         │
                                                                                    │ grace / cancel window
                    ┌───────────────────────────────────────────────────────────────┴──────────────────────┐
                    ▼                                                                                      ▼
   Tier 1: `scribe-tangent-pass` (Orbit plugin)                                    Tier 2: workstation runner (`tangent claim`)
   Scribe-owned `record` items (`decision`,                                        External `task`, `friction`, `delegate`, `lookup`
   `standard`, `rule`, `finding`, `open-item`)                                     items using Scribe packet + group seat roster
                    │                                                                                      │
                    └──────────────────────────────▶ `scribe tangent settle` ◀─────────────────────────────┘
                                                               │
                                      next hook turn piggybacks 1-line receipt (`notified_at`)
                                      unpicked / `attention` items surface at `SessionStart`
```

| Concern | Planned location | Slice |
|---------|------------------|-------|
| `tangents` table, leases, `forget` blanking | `crates/scribe-store/src/{contract,repository}/tangent.rs`, `driver/sqlite/schema/` | S1 |
| Bounded redacted turn-window slicer and `#scribe tangent:` parser | `crates/scribe-tools/src/` | S1 |
| `tangent` subject app (`add`, `list`, `show`, `cancel`, `next`, `claim`, `heartbeat`, `settle`) | `crates/scribe-core/src/app/tangent/`, `crates/scribe/src/command/tangent/` | S1 |
| Focus mode, `/scribe tangent`, `#scribe tangent:` Stop spool, `pending_stop` quote verify, piggybacked receipts | `crates/scribe-core/src/app/hook/`, `skills/scribe/` | S2 |
| Tier-1 `scribe-tangent-pass` job and `session-pass` tangent exclusions | `plugin/.orbit-plugin/`, `crates/scribe-core/src/app/session/pass/` | S3 |
| Workstation Tier-2 runner contract and end-to-end replay fixtures | `crates/scribe/tests/` | S4 |

Detail: [2_design.md](./2_design.md) · Standing rules: [4_decisions.md](./4_decisions.md).

## Task References

- [ORB-27911] — removed in-process model calls from the `scribe` binary in favour of deterministic prepare/apply surfaces and out-of-process jobs.
- [ORB-29934] — added the Antigravity hook lifecycle adapter and transcript provenance checks.
- [ORB-35382] — authored this background-tangent design for single-threaded design and command sessions.
- [ORB-35539] — aligned the Antigravity hook wire contract (`transcript_full.jsonl`, `PreInvocation` termination, and `Stop` output shape).

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
