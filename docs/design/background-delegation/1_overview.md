---
title: Background Delegation — Overview
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
stage: designing
next: Owner review of the two-stage background-delegation design
feature: background-delegation
doc_role: overview
type: design
summary: A two-stage Scribe and Orbit pipeline where an in-chat `#scribe background:` marker from an advisor, chief, or user triggers a cheap triage model to locate the relevant transcript turns and write a pending issue profile, which an Orbit job executes with a complexity-matched crew and on-demand `scribe.transcript` reads.
tags: [background-delegation]
paths: ["docs/design/background-delegation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-25159, ORB-27655, ORB-27911, ORB-28770, ORB-35382]
---

# Background Delegation — Overview

During single-threaded design and command discussions—chiefly `advisor` and `chief`
sessions running with `/scribe on`—side issues surface mid-conversation: a broken
hook, a follow-up ticket for another workspace, a cross-seat delegation, or lasting
record bookkeeping. Handling those items inline stalls the conversation, burns
frontier tokens on clerical tool calls, and clutters the main context window.

**Background delegation** keeps the main thread uninterrupted through a two-stage
handoff:

1. **In-chat marker (`#scribe background: …`).** Either the interactive agent
   (`advisor` or `chief`, proactively) or the user writes a standalone
   `#scribe background: take care of the issue above` line in their message. The
   `Stop` hook records the trigger with zero main-thread tool calls and no
   continuation turn.
2. **Two-stage background pipeline (cheap triage → complexity-routed execution).**
   A cheap triage model (`haiku` or `luna`) reads the surrounding transcript, finds
   the turns that encompass the issue, assesses complexity, and writes a structured
   **issue profile** (`background-<n>`, `state: pending`). An Orbit routine/job then
   picks up pending profiles using a crew matched to that complexity (`haiku`/`luna`,
   `sonnet`, or `opus`/`carbon`), pulling wider conversation context on demand via
   `scribe.transcript` whenever the flagged turns are not enough.

## 1. Motivation and Lesson from Earlier Intake

An earlier background-agent intake ([ORB-25159]) relied on the user typing
`#scribe task:` or `#scribe friction:` with a self-contained body and sliced a fixed
mechanical turn window straight into a task with no triage pass. In practice:

- **Advisors and chiefs notice off-thread work more often than the user wants to type
  markers.** During an architectural discussion, the assistant is in the natural
  position to drop one `#scribe background:` marker and stay on the design topic.
- **A fixed mechanical slice misses where an issue actually started or includes
  unrelated turns.** Finding which earlier messages explain "the issue above" is
  cheap reading work well suited to a small model (`haiku` or `luna`).
- **One fixed worker tier wastes tokens or underpowers hard tasks.** Routine filing
  needs only `haiku` or `luna`, whereas diagnosing a subtle regression or composing a
  cross-repository task specification warrants `sonnet`, `opus`, or `carbon`.

## 2. Core Concepts

- **`#scribe background:` marker** — a standalone unfenced line written by the
  session's assistant (in an active `/scribe on` focus session) or by the user,
  captured by `scribe hook stop` without bouncing work back to the main chat.
- **Triage pass (Stage 1)** — a fast, cheap model pass (`haiku` or `luna`) that
  locates the transcript messages encompassing the issue and writes a `pending` issue
  profile.
- **Issue profile (`background-<n>`)** — a structured Scribe entry ([ORB-27655]
  entry-record family) holding `state` (`pending`, `done`, `failed`), `triggered_by`
  (`user` or `assistant`), `complexity` (`low`, `medium`, `high`), `flagged_messages`,
  and a concise problem summary.
- **Complexity-routed execution (Stage 2)** — an Orbit job/routine that dispatches
  each `pending` issue profile to the crew configured for its `complexity` tier.
- **`scribe.transcript` expansion** — read-only bounded transcript lookup around any
  message ID ([ORB-28770]), letting the Stage 2 agent inspect earlier or later turns
  when the flagged span is insufficient.

## 3. At a Glance

```text
main chat (/scribe on, advisor / chief / user)
  "…here is the design tradeoff.
   #scribe background: delegate the hook failure above to the scribe captain."
        │
        ▼  Stop hook (0 tool calls, 0 extra main-thread turns)
  marks trigger due
        │
        ▼  Stage 1: `scribe-background-triage` (haiku / luna)
  reads transcript around marker ─▶ writes Issue Profile `background-<n>`
                                    (state: pending, flagged_messages, complexity)
        │
        ▼  Stage 2: Orbit execution routine/job (crew chosen by `complexity`)
  low -> haiku/luna  |  medium -> sonnet  |  high -> opus/carbon
  (calls `scribe.transcript` if wider transcript context is needed)
        │
        ▼
  files task / delegates / writes record ─▶ closes `background-<n>` (state: done)
```

| Concern | Planned location |
|---------|------------------|
| `#scribe background:` detection on user and `/scribe on` assistant turns | `crates/scribe-core/src/app/hook/{stop,annotation}.rs`, `crates/scribe-tools/` |
| `background` entry record shape (`IssueProfile`, `pending`/`done`/`failed`) | `crates/scribe-store/src/contract/entry/record.rs`, `crates/scribe-core/src/app/entry/` |
| Bounded turn-range reads (`transcript show --around` and `scribe.transcript-read`) | `crates/scribe-core/src/app/transcript/`, `crates/scribe/src/command/transcript.rs` |
| Stage 1 triage job and Stage 2 complexity-routed execution job/routine | `plugin/.orbit-plugin/`, host Orbit consumer job |
| Proactive `#scribe background:` guidance for `advisor` and `chief` seats | `skills/scribe/` |

Detail: [2_design.md](./2_design.md) · Standing rules: [4_decisions.md](./4_decisions.md).

## Task References

- [ORB-25159] — built the first deterministic work-intake pass, whose fixed-window and user-only limits motivate Stage 1 triage.
- [ORB-27655] — introduced structured Scribe entry records (`decision`, `open-item`), which `background-<n>` issue profiles extend.
- [ORB-27911] — moved Scribe model execution out of the CLI binary into Orbit `agent_loop` jobs over deterministic prepare/apply tools.
- [ORB-28770] — separated read-only `transcript` inspection into its own Scribe app (`crates/scribe-core/src/app/transcript/`).
- [ORB-35382] — authored this background-delegation design.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
