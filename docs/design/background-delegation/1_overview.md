---
title: Background Delegation — Overview
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-11
last_validated: 2026-12-11
status: Draft
stage: designing
next: Owner chooses between this proposal and the background-agent proposal it was written against
feature: background-delegation
doc_role: overview
type: design
summary: A side item raised mid-conversation becomes one addressed Scribe entry, written in one call or one typed line, and the seat that owns the work picks it up and files it properly, with no background model and no process started from a hook.
tags: [background-delegation]
paths: ["docs/design/background-delegation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-25112, ORB-25977, ORB-35382, ORB-35539, ORB-35568, ORB-35569]
---

# Background Delegation — Overview

When the operator says "hand that to the scribe captain" in the middle of a design
discussion, the session he is talking to should spend one line on it and keep going.
This proposal makes that one line an **addressed entry**: a Scribe action entry under a
new `delegate` tag that names who should take the item. Formation delivers a pointer to
the owning seat while a shift is open. That seat already has Orbit loaded and knows its
backlog, so it files the task with real context and records the pickup. The original
session sees one receipt line.

This is an alternative to the background-agent proposal on the author's branch. That
proposal reads a marker from the assistant's reply at `Stop`, starts a detached Orbit
job from the hook, and gives a small model tools to file tasks, send mail and write
records. This one adds no model, starts no process from a hook, and keeps the rule that
an agent's reply text captures nothing.

## 1. Motivation

The incident is in the umbrella's friction record
(`docs/frictions/background-scribe-delegation-and-bookkeeping.md`). On 2026-12-10 an
advisor session was asked to delegate a Scribe bug to the Scribe captain. Before
replying it searched the target workspace for duplicates, loaded the task tool's
schema, wrote and filed a task, read the roster, sent mail and recorded a decision.
That is at least five calls and several payloads left in a design chat's context.

Three facts shape the answer:

- **Most of that work was the wrong seat doing the owner's job.** Checking a backlog
  for duplicates and writing acceptance criteria belong to the seat that owns the
  workspace. The delegating session only needed to say what the item is and who gets
  it.
- **The operator already ruled on relayed task entries.** On 2026-11-20 `task` and
  `friction` stopped shipping as action tags: no entry had ever been written under
  them, and a task filed directly in Orbit carries complexity, context files and
  criteria that a relayed entry cannot ([ORB-25977]). A background model that files
  tasks from a transcript reopens that ruling with a weaker author.
- **Scribe's transcript drops tool calls and results.** A background reader cannot see
  the error the interactive agent saw. The interactive agent has to state the
  substance in words either way, and once it has, what remains is routing.

So the design moves the item, not the filing.

## 2. Core Concepts

- **Addressed entry.** An action entry under the tag `delegate` with an addressee: a
  workspace (`scribe`) or a seat (`scribe-0-capt`). Its text is the item, stated so the
  receiver needs nothing else to start. It carries the usual cite and, when the
  operator asked for it, his verified words.
- **Two doors.** The operator types `#scribe delegate <addressee>: <words>`, which the
  hook records with no model. An agent in his session runs one
  `scribe entry add --tag delegate --to <addressee>` call and says so in one line.
- **Pull, not push.** Scribe records and stops. Formation reads addressed entries with
  a watch and mails the owning seat. Nothing in a hook starts a process or calls
  another tool.
- **Pickup.** The receiving seat does the work its role already covers and records
  `scribe entry pickup <id> --result task:<id>`. That closes the loop and produces the
  receipt.
- **Cancel window.** An agent-written entry is not delivered for five minutes, so
  `#scribe retire <id>` always wins before pickup. This is Scribe's existing rule.

## 3. Worked example: the incident, replayed

The operator, mid-discussion: *"Delegate that hook failure to the scribe captain, and
on the architecture point I'd rather keep one store."*

The advisor runs one call and answers the architecture point in the same turn:

```sh
scribe entry add --tag delegate --to scribe --author fable --project scribe \
  --related session:<this-session> --quote "Delegate that hook failure to the scribe captain" \
  "Antigravity: typing /scribe on loads the skill into the model turn instead of being \
answered by the PreInvocation hook. Installed plugin is 0.3.0 and lacks antigravity_home \
(0.4.1 has it). capture-controls.md also describes flags the CLI no longer has."
```

Scribe verifies the quote against the operator's typed turn, writes `delegate-14` and
prints one line: `delegate-14 recorded for scribe; retire within 5 min to cancel`. The
advisor repeats that line to the operator and continues. It does not search Orbit, read
the roster or send mail.

Five minutes later Formation's watch sees `delegate-14`, resolves `scribe` to
`scribe-0-capt` from the room's roster and mails that seat: the entry id, its first
line, and that the operator's words are verified. The captain reads the entry, finds
no duplicate in its own backlog, files the task with context files and criteria, and
runs `scribe entry pickup delegate-14 --author sol --result task:ORB-35539`.

On the advisor session's next turn the hook adds one line, once:
`scribe: delegate-14 → ORB-35539 (scribe-0-capt)`.

Calls in the design chat: one, with no tool schema loaded. Model runs added outside it:
none. The decision the operator also stated that day is a second single call,
`scribe entry add --tag decision --quote …`, which exists today.

More cases, including the operator's own typed line, no open shift, a cancel and each
failure, are in [2_design.md §5](./2_design.md#5-worked-cases).

## 4. At a Glance

| Concern | Where it is settled |
|---|---|
| The entry, the two doors and what the hook does | [2_design.md §1](./2_design.md#1-the-addressed-entry) and [§2](./2_design.md#2-capture) |
| Delivery, pickup, receipts and the no-shift case | [2_design.md §3](./2_design.md#3-delivery-and-pickup) |
| Zero-turn `/scribe on`, `off` and `status` per host | [2_design.md §4](./2_design.md#4-capture-controls-per-host) |
| Duplicates, retries, partial failure and cancellation | [2_design.md §6](./2_design.md#6-failure-handling) |
| Authority, consent and exclusions | [2_design.md §7](./2_design.md#7-authority-and-exclusions) |
| How it is measured | [2_design.md §8](./2_design.md#8-measurement) |
| Comparison with the background-agent proposal | [2_design.md §9](./2_design.md#9-tradeoffs-against-the-background-agent-proposal) |
| Decisions the operator still has to make | [2_design.md §10](./2_design.md#10-open-decisions) |
| Proposed standing rules | [4_decisions.md](./4_decisions.md) |

## Task References

- [ORB-25112] — defined action tags, the capture window, pickups, the cancel window and the stuck line this design reuses.
- [ORB-25977] — stopped shipping `task` and `friction` as action tags, the ruling this design keeps.
- [ORB-35382] — authored the background-agent proposal this one is written against.
- [ORB-35539] — repairs the Antigravity hook install that the incident exposed.
- [ORB-35568] — tracks the background delegation initiative across Scribe, Orbit and Formation.
- [ORB-35569] — asked for this design and lists the questions it answers.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
