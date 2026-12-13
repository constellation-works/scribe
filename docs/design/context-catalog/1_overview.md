---
title: Context catalog — Overview
owner: codex
created_date: 2026-12-12
updated_date: 2026-12-12
last_validated: 2026-12-12
status: Draft
stage: designing
next: Review how the graph connects unfamiliar requests to evidence and where traversal stops.
feature: context-catalog
doc_role: overview
type: design
summary: Follow an idea across sessions, recover its original wording and see what changed.
tags: [context-catalog]
paths: ["docs/design/context-catalog/**"]
related_features: [0-scribe]
related_artifacts: []
---

# Context catalog — Overview

Someone asks for a public directory of equipment at a shared workshop.
The sketches all show how to find a machine. None explains what happens
to a reservation when a volunteer takes the machine out for repair.

The team discussed that months ago under *repairs*. A volunteer tried
posting a sign. Someone pointed out that the borrower was already on
the way. Nobody chose a solution. There is no decision to retrieve.

**Scribe should be able to recover that discussion from the new work
alone.** The connection is the reservation. The directory creates one,
and taking a machine out of service can break one. Both conversations
belong in the history of the same problem.

This example is fictional. The catalog below is a proposal.

## 1. Make the subject a way into the record

A session tells us where a conversation happened. A message tells us
what someone said. An entry tells us what someone chose to record and
under whose authority. A **subject** lets us follow the same concern
through all three. It can be as specific as *keeping a reservation
when equipment becomes unavailable*. It can start with one remark.

At catalog time, connect the relevant part of a message to the subject.
Keep track of the problem, the experiment, the outcome and the open
question wherever the evidence supports them. Follow corrections and
changes of name across sessions. Let an idea stay tentative indefinitely.
Nobody needs to tag each message or file a decision to make it findable.

At read time, a person can ask for their exact words. An agent can describe
the work in front of it and discover related subjects. Both can follow the
same citations back to authorized source text. Each can tell which parts
are someone's words, which are interpretation and where the record ends.

## 2. What a reader could get

For the workshop, an agent supplies the brief *Design a public directory
where members can reserve shared machines.* A possible result follows.
The short references stand for openable citations in this invented example.

| What the catalog found | Evidence |
| --- | --- |
| **Why this matters** · A reservation can outlive the machine's availability. | Inferred link via reservations, R1 and R3 |
| **Original concern** · “What if someone has already booked it?” | Volunteer, repair session R1 |
| **Attempt and outcome** · “We put a sign on the door. Sam was already on the bus.” | Volunteer, follow-up R2 |
| **Change** · “Keep the booking until we’ve spoken to the borrower.” | Proposal, review R3 |
| **Still unclear** · Who contacts the borrower? | Question, review R4. No answer found in the covered record. |

The designer can examine the exchange, find a contradictory account or
move on. The same history can inform a maintenance procedure, a support
reply or a review of failed experiments. A directory design is one use.

## 3. When the brief contains only a name

Suppose a designer knows only the name of a new site, *Lantern*. A
conversation about the site says it represents the workshop network.
A separate, earlier exchange explains why the network set up a council
to settle disputes between workshops. Neither exchange alone explains
why the designer might want to know about that council.

Scribe could follow two documented relationships from Lantern to the
network to the council. The designer can then read the original dispute
and decide whether visitors need help finding the right people. There
is no evidence yet that the council belongs on the home page.

This is a small **knowledge graph**. The names and concepts are its
nodes. Each relationship has a direction, a meaning and a source. A
reader can inspect every step. The graph can be rebuilt from the records.
If the site has no known connection to the network, Scribe must leave
that gap visible.

[Follow the fictional example from cataloging to retrieval](./2_design.md#44-a-name-only-request).

## 4. What to build first

1. **Make the record inspectable.** List all eligible stored turns in
   order, identify speakers, resolve an entry to its sources and report
   gaps. A keyword should be optional.
2. **Make ideas traceable.** Index passages about a subject, connect them
   across sessions and preserve how the thinking changed.
3. **Make context retrievable.** From an unfamiliar request, return a
   small set of relevant histories, the reasons for the matches and a
   path to the complete available evidence.

Test all three before asking an agent to consult Scribe routinely.
The earlier proposal put the burden of discovery on whoever wrote the
brief. That left every other reader with the same catalog gaps. This
revision replaces that experiment. It changes no workflow or live store.

[Data model, reads and acceptance cases](./2_design.md) ·
[Open questions](./3_vision.md) · [Decisions](./4_decisions.md)

## Task References

No implementation task has been commissioned.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
