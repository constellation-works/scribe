---
title: Expectations — Vision
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-08
last_validated: 2026-12-08
status: Accepted
feature: expectation
doc_role: vision
type: design
summary: Where expectations are heading — agents that meet each person where that person wants to be met, not where the average user is — and the questions still open.
tags: [expectation]
paths: ["docs/design/expectation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-34327]
---

# Expectations — Vision

This page is the direction for expectations, accepted by the owner with the
design on 2026-12-08. The design in [2_design.md](./2_design.md) may change; it changes
toward this.

## 1. Outcome

A model arrives tuned for everyone. A person who works with agents every
day is not everyone: they have a pace, a tolerance for detail, a wish to be
spared or to be pushed. Today the person bends to the model, mostly without
noticing.

With expectations the bending goes the other way. An agent meets each
person where that person wants to be met, from the first message of a
session, on any provider. What the person wants is read from how they
already work, and where they have a view of their own, their word decides.

That includes wanting to be made better. A person who would rather be held
to a higher bar than be made comfortable can say so, and the agents hold
them to it.

## 2. Open Questions

1. **A line per model.** Each model's default is different, so one line may
   be right for one and too strong for another. Is the per-model standing
   enough, or does a quality need a line per model?
2. **A mirror for the user.** The same labels show where an agent misread
   the user. Would a periodic list of those messages, with what was
   missing, help a user who wants to be clearer, or would it go unread?
3. **Friction in the moment.** A declared `challenge` line asks an agent to
   say when a request is unclear. Is one line in the brief enough to make
   an agent do that, when every other line asks it to act without asking?
4. **Reading everything once.** Should setup be allowed one read of every
   local transcript, storing labels and no text, for a user whose switched-on
   sessions are few?
5. **The profile's "How they work".** Once expectations are in use, does
   that section still earn its place, or does it fold into this block?
6. **Qualities worth sharing.** A quality one user adds may be useful to
   others. Is there a path for it into the shipped set?

## 3. References

**Project-internal**

- [2_design.md](./2_design.md)
- [references/measurement.md](./references/measurement.md)
- [scribe — Vision](../0-scribe/3_vision.md)

## Task References

- [ORB-34327] — wrote this vision with the design.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
