---
title: Context catalog — Overview
owner: codex
created_date: 2026-12-12
updated_date: 2026-12-23
last_validated: 2026-12-13
status: Deprecated
stage: shipped
next: Removed in 0.9.0; the design history stays archived.
feature: context-catalog
doc_role: overview
type: design
summary: Follow an idea across sessions, recover its original wording and see what changed.
tags: [context-catalog]
paths: ["docs/design/_archived/context-catalog/**"]
related_features: [0-scribe]
related_artifacts: []
---

# Context catalog — Overview

`scribe context` and its anchor index are gone since 0.9.0: plain search found more in both
[comparisons](./4_decisions.md#stop-at-anchors-after-the-held-out-comparison). Use `scribe search`,
with `--kind message` for messages. `scribe message list` and `show`, built here first, stay and are
described in the [Scribe design](../../0-scribe/2_design.md#retained-evidence).

Someone asks for a public directory of equipment at a shared workshop.
The sketches all show how to find a machine. None explains what happens
to a reservation when a volunteer takes the machine out for repair.

The team discussed that months ago under *repairs*. A volunteer tried
posting a sign. Someone pointed out that the borrower was already on the
way. Nobody chose a solution. There is no decision to retrieve.

**Scribe should be able to recover that discussion from the new work
alone.** The connection is the reservation. The directory creates one,
and taking a machine out of service can break one. Both conversations
belong in the history of the same problem.

This example is fictional. The catalog design follows two reviews of its first draft.

**Contents**

- [1. Make the subject a way into the record](#1-make-the-subject-a-way-into-the-record)
- [2. What a reader could get](#2-what-a-reader-could-get)
- [3. When the brief contains only a name](#3-when-the-brief-contains-only-a-name)
- [4. What to build first](#4-what-to-build-first)
- [5. Approved choices](#5-approved-choices)
- [Task References](#task-references)

## 1. Make the subject a way into the record

A session tells us where a conversation happened. A message tells us
what someone said. An entry tells us what someone chose to record and
under whose authority. A **subject** lets us follow the same concern
through all three. It can be as specific as *keeping a reservation when
equipment becomes unavailable*. It can start with one remark.

At catalog time, connect the relevant part of a message to the subject.
Keep track of the problem, the experiment, the outcome and the open
question wherever the evidence supports them. Follow corrections and
changes of name across sessions. Let an idea stay tentative
indefinitely. Nobody needs to tag each message or file a decision to
make it findable.

At read time, a person can ask for their exact words. An agent can
describe the work in front of it and discover related subjects. Both can
follow the same citations back to authorized source text. Each can tell
which parts are someone's words, which are interpretation and where the
record ends.

Two limits keep this honest. Scribe says when two mentions are only
*possibly* the same thing, and never merges them on its own judgment.
And it reports what was said and when, never what is true now.

## 2. What a reader could get

For the workshop, an agent supplies the brief *Design a public directory
where members can reserve shared machines.* A possible result follows.
The short references stand for openable citations in this invented
example.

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
conversation about the site says it represents the workshop network. A
separate, earlier exchange explains why the network set up a council to
settle disputes between workshops. Neither exchange alone explains why
the designer might want to know about that council.

Scribe goes one step and shows the doors. It returns what is recorded
about Lantern, including that it represents the network. Then it lists
what is recorded about the network, one line for each responsibility,
with the date of each statement and a mark on any that later
conversations put in doubt. The designer, or the agent working for them,
opens the line about disputes and reads the original exchange.

Scribe takes that first step only when something firmer than a shared
name ties the two conversations together: a reference both carry, a link
the team declared, or a person's confirmation. Without one it says the
two networks are possibly the same and stops. If the site has no known
connection to the network, that gap stays visible.

[Follow the fictional example from cataloging to
retrieval](./2_design.md#44-a-name-only-request).

## 4. What to build first

Steps 1, 2 and 4 are built. Step 3, interpretation, is [withdrawn](./4_decisions.md#stop-at-anchors-after-the-held-out-comparison):
anchors did not beat a searching agent on the held-out set, so the next
layer was not justified. The steps below are the order as approved.

1. **Make the record inspectable.** List all eligible stored turns in
   order, identify speakers, resolve an entry to its sources and report
   gaps. Search passages directly. A keyword should be optional.
2. **Link what already carries a reference.** Connect sources that name
   the same task, file, entry or declared thing, by fixed rules and with
   no model.
3. **Interpret, as an experiment (withdrawn).** Have a model propose subjects,
   observations and dated assertions. Keep every proposal cited and
   tentative.
4. **Make context retrievable.** From an unfamiliar request, return a
   small set of relevant histories, the reasons for the matches and a
   path to the complete available evidence.

Test each step before building the next. The bar for every derived layer
is an agent that simply searches, reads and searches again. The earlier
proposal put the burden of discovery on whoever wrote the brief. That
left every other reader with the same catalog gaps. This revision
replaces that experiment. Stage 1A adds the store foundation, and Stage 1B
delivers the first CLI reads.

## 5. Approved choices

The first draft built a model-extracted graph and walked it two steps
automatically. Two reviews found that its proof depended on an
identifier real conversations lack, that a changed responsibility could
come back as current, and that a busy subject made the automatic walk
arbitrary. The revision answers each, and these choices follow from it.
They are recorded as approved. The interpretation part of the build
order has since been [withdrawn](./4_decisions.md#stop-at-anchors-after-the-held-out-comparison).

| Choice | Approved default | Cost |
| --- | --- | --- |
| Build order | The record and passage search first, anchors second, model interpretation only after its gates | The graph arrives later, or never if a searching agent does as well |
| The second step | Scribe returns one hop and a directory. The caller chooses what to open | A second call, and a miss when the caller opens the wrong line |
| Currency | Every assertion carries its date, its state and any later mentions | Shorter, more confident answers |
| Identity | Only a shared reference, a declared link or a person makes two mentions one subject | The same idea stays split until someone joins it. Whether an exact proper name within one project should count is left open |
| Project context | `--about` picks the right namesake without narrowing what an authorized reader sees | One read can now span projects the reader is already allowed to see |
| Declared links | Scribe may read one file the operator names for durable facts | A new input, and a file to keep true |
| Word forms | A second, stemmed index beside the existing one | More storage and one more place a forget must reach |
| Old answers | No replay of an earlier index generation | An earlier result cannot be reproduced after a rebuild |
| Retaining more dialogue | Decide after measuring how many retained turns stand on their own | Readers may lack the preceding dialogue |

Daniel approved carrying out the design on 2026-12-13 at 21:22 UTC.
The [decision record](./4_decisions.md) records the defaults and the
evaluation gates that still govern retention, scheduling and instructions.

[Data model, reads and acceptance cases](./2_design.md) · [Open
questions](./3_vision.md) · [Decisions](./4_decisions.md)

## Task References

- [ORB-39982] measures anchors against iterative search on the held-out set.
- [ORB-36611] adds the store foundation for message order, passages and stemmed search.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
