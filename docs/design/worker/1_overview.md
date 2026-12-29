---
title: Worker — Overview
id: DS-01
owner: claude
created_date: 2026-12-22
updated_date: 2026-12-28
last_validated: 2026-12-22
status: Accepted
stage: building
next: "Finish step 1: catch up chats that have ended (ORB-40710)"
feature: worker
doc_role: overview
type: design
summary: Scribe saves typed messages itself and runs its own summaries, without Orbit.
tags: [worker]
paths: ["crates/scribe-core/src/app/session/**", "crates/scribe-core/src/app/memory/**", "crates/scribe-core/src/app/hook/**"]
related_features: [0-scribe]
related_artifacts: [ORB-40393, ORB-40381]
---

# Worker — Overview

Scribe should do all of its own work. Today it needs Orbit, a separate
program, to summarise chats and refresh its memory. This design gives Scribe a
small worker of its own, and saves what the user types without any model.

## 1. Motivation

Someone who installs only Scribe gets hooks and search, but no summaries and
no profile. Those need Orbit, its plugin, a workspace and an enabled routine.

The split also fails quietly. On 2026-12-20 Scribe was upgraded and its Orbit
plugin was not. Every session pass then failed for a day and a half, and
nothing told the user. No typed message was lost, but only because the
provider still had the transcripts.

The owner decided on 2026-12-22 that Scribe should run its own agent work, and
that those runs are confined with `cw-sandbox`. This replaces the November
direction to run them as Orbit jobs.

## 2. Core concepts

- **Recorded chat:** a chat the user switched on with `/scribe on`. Nothing
  here reads any other chat.
- **Typed message:** the user's own words, with pasted blocks and code left
  out, as today. A message with a finance or sensitive word is left out whole.
- **Worker:** `scribe summary run`, a short command that does whatever is due and exits.
- **Timer:** the operating system's own scheduler (launchd or systemd), which
  starts the worker.
- **Scribe's sign-in:** a separate one the user creates for Scribe, so runs never
  touch the sign-in of their own chats.
- **Run:** one confined call to `claude` or `codex`, with no tools.

## 3. What the user gets

| Moment | What happens |
|---|---|
| `scribe init` | Hooks are installed. Scribe says what summaries send and to whom, and asks once. After a yes, the user creates a sign-in for Scribe |
| The user types in a recorded chat | The hook saves the message at once. No model, no background job |
| Up to five minutes later | The worker summarises what is due |
| Once a week | The worker refreshes the profile |
| Something keeps failing | The next chat's brief says so, with the next step |
| Any time | `scribe status` shows the state; `scribe summary off` stops all runs for one provider's chats, Orbit's too; other providers go on as their own switches say |

## 4. At a glance

| Concern | Where it goes |
|---|---|
| Saving typed messages, and catching up | `app/hook`, sharing the group capture code |
| Choosing work, checking answers | `prepare` and `apply`, which also learn the switch and leave out another provider's linked text |
| Starting and confining a run | One new adapter beside `app/update/child.rs` |
| Installing the timer | `app/init` |
| Health | One function that the brief and `scribe status` share |

The mechanisms are in [2_design.md](./2_design.md) and the choices, with what
was rejected, in [4_decisions.md](./4_decisions.md).

## 5. Order of work

1. **Hooks save typed messages, with a saved place and catch-up.** Ships in
   0.9.0 with the tag and `scribe context` changes, as one store change.
   Comes after ORB-40379, which catch-up relies on.
2. **`scribe status` and the brief's warning,** for users whose passes worked
   before. Settles ORB-40380, so December's silence cannot repeat. Nothing in it
   is breaking or changes the store, so it can ship in a patch release. 0.8.1
   does not wait for it; 0.8.2 can carry it. It ships no later than step 1,
   because that upgrade is when a mismatch can happen.
3. **The worker, by hand,** for Claude Code, with its own sign-in. Its first run
   on each platform must answer before the worker ships there
   ([what is proven](./2_design.md#4-confinement-and-sign-in)).
4. **The timer and the question at `scribe init`.** Steps 3 and 4 add the switch,
   its counter and the daily count to the store, so they need a second breaking
   release after 0.9.0. Their tables do not go into 0.9.0, because `cw-sandbox`
   has no date and unused tables would be guesses.
5. **Codex,** held on each platform until its own sign-in and that sign-in's
   renewal are proven there.
6. **Orbit's plugin leaves** in a breaking release, only when Scribe's own runs
   have shipped for both providers on both platforms, or when the owner decides
   to drop one.

Steps 3 to 5 also wait for the first public release of `cw-sandbox`.

## Task References

- [ORB-40381] is the epic: decouple Scribe from Orbit.
- [ORB-40393] writes this design.
- [ORB-40708] saves typed messages from the hooks; [ORB-40710] finishes catch-up.
- [ORB-40709] makes one confined run; [ORB-40711] adds `scribe summary run` by hand.
- [ORB-40379] lets a pass resume after a parser change, which catch-up relies on.
- [ORB-40380] reports the version mismatch of 2026-12-20.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
