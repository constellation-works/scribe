---
title: Expectations — Overview
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-09
last_validated: 2026-12-08
status: Accepted
stage: designing
next: Build stage 1, declared expectations and the brief block; its task depends on ORB-34327
feature: expectation
doc_role: overview
type: design
summary: A short record, per user, of how they want agents to behave where that differs from a model's default, derived from how they corrected agents and from what they declare, and read at session start.
tags: [expectation]
paths: ["docs/design/expectation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-34327, ORB-34273, ORB-34360]
---

# Expectations — Overview

A model's manner is tuned for the general population. Each person expects
something different: one wants the short answer, another the full reasoning;
one wants an agent that asks first, another one that acts; one wants to be
accommodated, another to be held to a standard. An **expectation** is one
line of prose saying where this user stands on one such quality, relative to
the model's default. Scribe derives the lines from how the user has corrected
agents, lets the user declare any line themselves, and puts the set in the
session-start brief. Nothing here is built; this is the design
[ORB-34327] asks for. The owner approved it as drafted on 2026-12-08.

## 1. Motivation

Agents start each session at the model's default manner. A user adapts to
that manner without noticing, and corrects it only when it costs enough to
type. Those corrections are scattered across hundreds of sessions, so no
agent reads them together, and an agent of another provider reads none.

A measurement on the owner's history
([references/measurement.md](./references/measurement.md)) set the shape:

- **The small frictions are not typed.** Of 1,200 randomly drawn user
  messages that follow an agent reply, 0.6% react to how the agent behaved.
  A record of manner cannot wait for the user to complain about manner.
- **Corrections of the work carry the signal.** 5.7% of the same messages
  correct the substance, and those corrections cluster: about a quarter of
  them say that the agent added something nobody needed. How a user
  corrects work says how they want it done.
- **Every direction found is one-sided.** Across 4,924 messages there is no
  case of the user wanting an agent to ask first, and none of wanting less
  checking. The one apparent pair, "too verbose" against "explain this
  term", is two qualities: length and level. A one-sided direction is a
  sentence, and a number adds nothing to it.
- **Some expectations are a choice, not an observation.** The owner prefers
  an agent that holds them to a bar even when that is unpleasant. Tuning
  only on reactions would remove exactly that friction, so a user must be
  able to state an expectation that observation cannot overturn.

Scribe's profile has a "How they work" section, written weekly from session
summaries. It describes the user's habits; it does not say how an agent
should behave, and its inputs do not include corrections read across
sessions.

## 2. Core Concepts

- **Quality.** One way an agent's behaviour can vary, with two poles
  described in words (length: says less, says more). Scribe ships seven;
  a user can add or switch off qualities in configuration.
- **Reaction.** A user message that follows an agent reply and pushes the
  agent toward one pole of one quality. The evidence unit.
- **Expectation.** One line of prose for one quality, relative to the
  model's default. Either **observed** (written by the derive job from
  reactions) or **declared** (the user's own text).
- **Standing.** Whether a line is working, read from the reactions that
  arrive after it was written: holding, not holding, or overshooting.

## 3. At a Glance

| Concern | Where | Task |
|---------|-------|------|
| The qualities and their poles | [2_design.md §1](./2_design.md#1-qualities) | [ORB-34327] |
| What counts as evidence | [2_design.md §2](./2_design.md#2-reactions) | [ORB-34327] |
| Deriving at setup and keeping current | [2_design.md §3](./2_design.md#3-deriving) | [ORB-34327] |
| When a line is written and when it changes | [2_design.md §4](./2_design.md#4-stating-and-standing) | [ORB-34327] |
| What the user declares | [2_design.md §5](./2_design.md#5-declared-expectations) | [ORB-34327] |
| What an agent reads | [2_design.md §6](./2_design.md#6-reading) | [ORB-34327] |
| Build order | [2_design.md §7](./2_design.md#7-stages) | [ORB-34327] |

## 4. Points the Owner Settled

The owner approved the design as drafted on 2026-12-08, and with it the
recommended answer to each point.

1. **Which sessions the derive job may read.** Only sessions scribe may
   already read for memory (switched on or named for catalog), as for every
   other memory. Group consent alone does not qualify: its stored turns are
   the human's words with no preceding reply, and they feed no memory pass
   ([decision](./4_decisions.md#only-sessions-scribe-may-already-read)).
   One read of every local transcript at setup stays an open question
   ([3_vision.md §2](./3_vision.md#2-open-questions)).
2. **No approval step.** An observed line goes to the brief without the
   user approving it, because it describes and does not bind
   ([decision](./4_decisions.md#expectations-are-not-preference-claims)).
3. **The shipped qualities.** The seven in
   [2_design.md §1](./2_design.md#1-qualities). Five come from the
   measurement; `level` and `challenge` come from what the owner said and
   have no measured evidence yet.
4. **The labelling crew.** The measurement used Sonnet. The job ships the
   default the other scribe jobs use, and stage 2 compares it with the
   measured labels before it is trusted.

## Task References

- [ORB-34327] — wrote this design.
- [ORB-34273] — the advisor record that holds the measurement note of 2026-12-09.
- [ORB-34360] — settled that group consent alone is not a derive source.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
