---
title: Background Delegation — Overview
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-11
last_validated: 2026-12-11
status: Draft
stage: designing
next: Owner review of v1 Focus Mode keyword and single-pass background delegation
feature: background-delegation
doc_role: overview
type: design
summary: A lightweight `focus-on` / `focus-off` chat keyword and `#scribe background:` marker that keep interactive design and command sessions single-threaded while dispatching a fast background agent at Stop to execute side tasks, shift delegations, and record writes.
tags: [background-delegation]
paths: ["docs/design/background-delegation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-25159, ORB-27655, ORB-27911, ORB-28770, ORB-35382]
---

# Background Delegation — Overview

During single-threaded design and command discussions—chiefly `advisor` and `chief`
sessions—side issues surface mid-conversation: a broken hook to hand to another seat,
a follow-up ticket or friction for another workspace, or lasting Scribe bookkeeping.
Running those detours inline stalls the conversation, burns frontier model tokens on
clerical tool schemas, and clutters the main context window.

**Background delegation** keeps the main thread uninterrupted with a simple v1
**Focus Mode** keyword and one direct background execution pass:

1. **Focus Mode (`focus-on` / `focus-off` keyword in v1).** Typing `focus-on` in chat
   tells the interactive agent (via the `scribe` skill) to stay on the main
   discussion and route off-thread tangents to the background until `focus-off`—with
   no `SessionControl` schema or prompt-hook plumbing needed in v1.
2. **In-chat marker (`#scribe background: …`).** Either the focused interactive agent
   (proactively) or the user writes a standalone
   `#scribe background: delegate the hook failure above to the scribe captain` line
   in their message. `scribe hook stop` records `background-<n>` (`state: pending`)
   with zero main-thread tool calls and no continuation turn, and submits a detached
   background run right away.
3. **Immediate single-pass execution (`haiku` or `luna`).** A fast, cheap background
   agent reads the recent transcript turns around the marker (pulling earlier turns
   on demand through `scribe.transcript` when needed) and resolves the clerical
   action directly using its authorized tools—sending a shift delegation, filing a
   `proposed` Orbit task or friction, or recording a quote-checked Scribe entry—then
   closes `background-<n>`.

## 1. Motivation and Why v1 Stays Minimal

- **A plain `focus-on` / `focus-off` keyword is enough for v1.** Design and planning
  chats want strict single-threaded focus, whereas debugging or coding chats want
  inline tool execution. Teaching the `scribe` skill one invocable keyword pair lets
  the user toggle that posture in-chat immediately without adding persisted session
  flags before real use proves they are needed.
- **Advisors and chiefs offload proactively without breaking flow.** An earlier
  intake ([ORB-25159]) required the human to type `#scribe task:` with a
  self-contained description and sliced a rigid mechanical turn window. Under
  `focus-on`, the assistant emits `#scribe background:` in plain prose in the same
  single model pass that answers the design question.
- **No redundant staging or complexity-routing pipeline.** Clerical actions
  (delegating to a workspace captain, filing a ticket or friction, writing a Scribe
  record) can be executed immediately by `haiku` or `luna` once given transcript
  context and authorized tools. When an issue outside a shift is vague or
  complicated, the background agent files the `proposed` Orbit task with the relevant
  transcript context, and Orbit's existing `task-pilot` and execution crews handle
  scoping, complexity sizing, and solution design.

## 2. Core Concepts

- **Focus Mode (`focus-on` / `focus-off`)** — v1 skill keyword invoked by the user in
  chat that instructs the interactive agent to stay on the main thread and route side
  items through `#scribe background:` until `focus-off`.
- **`#scribe background:` marker** — a standalone unfenced line written by an
  interactive session's assistant or user, caught at `Stop` with no `AGENT_HANDOFF`
  bounce back to the main thread.
- **Background record (`background-<n>`)** — a lightweight structured Scribe entry
  ([ORB-27655]) tracking `state` (`pending`, `done`, `failed`, `withdrawn`),
  `triggered_by` (`user` or `assistant`), the originating session and message ID, and
  the one-line outcome.
- **Detached immediate dispatch** — `Stop` submits the background job without
  `--wait` (`orbit run job`, returning as soon as durable in `<100 ms`), so execution
  starts right away without blocking the chat prompt.
- **`scribe.transcript` lookup** — read-only bounded turn-range reads around any
  message ID ([ORB-28770]), letting the background agent pull earlier conversation
  context whenever the initial turn window is not enough.

## 3. At a Glance

```text
user invokes `focus-on` in chat (`focus-off` ends it)
  ──▶ interactive agent keeps turns on the main discussion and emits:
  "…here is the design tradeoff.
   #scribe background: delegate the hook failure above to the scribe captain."
        │
        ▼  Stop hook (0 main-thread tool calls, 0 continuation turns)
  writes `background-<n>` (state: pending) + submits detached background run
        │
        ▼  Background agent (`haiku` or `luna`, authorized tools)
  reads recent turns (and `scribe.transcript` if earlier context is needed)
    ├─▶ shift active: delegates to owning seat / files `proposed` record
    ├─▶ standalone:   creates `proposed` Orbit task (Orbit pilots complex ones) or friction
    └─▶ bookkeeping:  writes quote-checked Scribe entry
        │
        ▼
  closes `background-<n>` (state: done, quiet 1-line receipt on next hook turn)
```

| Concern | Planned location |
|---------|------------------|
| `focus-on` / `focus-off` v1 keyword rule and routing guidance | `skills/scribe/SKILL.md` (synced across Claude Code, Codex, and Antigravity packages) |
| `#scribe background:` detection at `Stop` + detached job submit | `crates/scribe-core/src/app/hook/{stop,annotation}.rs`, `crates/scribe-tools/` |
| `background-<n>` structured entry state (`pending`/`done`/`failed`/`withdrawn`) | `crates/scribe-store/src/contract/entry/record.rs`, `crates/scribe-core/src/app/entry/` |
| Bounded turn-range reads (`transcript show --around` and `scribe.transcript-read`) | `crates/scribe-core/src/app/transcript/`, `crates/scribe/src/command/transcript.rs` |
| Background worker job | `plugin/.orbit-plugin/`, host consumer job |

Detail: [2_design.md](./2_design.md) · Standing rules: [4_decisions.md](./4_decisions.md).

## Task References

- [ORB-25159] — built the earlier fixed-window, user-only work intake that this direct background agent replaces for interactive sessions.
- [ORB-27655] — introduced structured Scribe entry records (`decision`, `open-item`), reused here for `background-<n>`.
- [ORB-27911] — moved model execution out of the `scribe` binary into Orbit `agent_loop` jobs.
- [ORB-28770] — separated read-only `transcript` inspection into `crates/scribe-core/src/app/transcript/`.
- [ORB-35382] — authored this background-delegation design.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
