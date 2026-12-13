---
title: Design recall — Overview
owner: codex
created_date: 2026-12-12
updated_date: 2026-12-12
last_validated: 2026-12-12
status: Draft
stage: designing
next: Review the offline comparison and its stop conditions before authorizing any trial.
feature: design-recall
doc_role: overview
type: design
summary: How a fresh agent could find a useful earlier question before choosing a design.
tags: [design-recall]
paths: ["docs/design/design-recall/**"]
related_features: [0-scribe]
related_artifacts: []
---

# Design recall — Overview

When someone asks for a design, an agent should be able to find a relevant
conversation even if nobody names it in the assignment. Try this first where
the request is still intact, before a lead turns it into several shorter briefs.

**Recommendation for review.** Compare four ways of preparing a design
brief offline. Keep the original request, look for one earlier exchange that
could change the design, and bring back a question with a source. The best
answer is sometimes silence. No change to capture, startup, or dispatch is
part of this proposal.

## 1. What a useful result looks like

Consider a fictional workshop building a public directory of shared equipment.
The brief asks how people will find and reserve a machine. An earlier discussion
about repairs raised a problem. A volunteer can take a machine out of service
while someone else has it booked. Nobody wrote down who contacts the borrower.

A useful addition to the brief might read like this.

> **Question to explore** · If a repair cancels a booking, who tells the borrower?
>
> **Why it came up** · In the earlier repair discussion, a volunteer could
> withdraw equipment during a reservation. The notification question was open.
> See the repair conversation, segment 3, turns 8–10 (illustrative).

That changes the work. An advisor might design a cancellation path, challenge
the assumption about bookings, or establish that another system already
handles it. Supplying a previous design as the answer would defeat the point.

## 2. What went missing

A repository preserves what got built. A design often starts after the team
has narrowed the problem. In between are the original frustration, the
experiment that failed, the alternative someone set aside and the question
nobody answered. Those can matter even if they never became decisions.

The [startup brief](../../../crates/scribe-core/src/app/brief/rule.rs) helps
someone resume work. [Search](../../../crates/scribe-core/src/app/search/rule.rs)
can find words an agent knows to ask for. The missing step is deciding *where
else to look* when the work has a new name. A session about maintenance may
matter to a directory even when the two sessions are unrelated in time.

The hardest case is when the right words never appear in the assignment.
One arm of the trial starts from earlier conversations instead. It asks what
would make an old concern matter again, then tests that against the new work.

The human should only have to describe the work. No tagging exercise, new
inbox or request to remember a session ID.

## 3. What to decide

1. Should a lead check the original request once before delegation? For a
   solo designer, the same point is just before sketching alternatives.
2. Should the first result be one sourced question, with independent first
   drafts kept blind when independence matters?
3. Is an offline test using invented cases and then separately authorized
   history worth running? If ordinary search on the original words works
   just as well, stop there.

[Design and test plan](./2_design.md) · [Open questions](./3_vision.md) ·
[Decision record](./4_decisions.md)

## Task References

No implementation task has been commissioned.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
