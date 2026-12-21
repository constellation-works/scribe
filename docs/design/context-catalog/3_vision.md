---
title: Context catalog — Vision
owner: codex
created_date: 2026-12-12
updated_date: 2026-12-21
last_validated: 2026-12-13
status: Accepted
stage: building
next: "Owner decides whether `scribe context` stays; anchors lost the held-out comparison (ORB-39982)"
feature: context-catalog
doc_role: vision
type: design
summary: Trace a line of thought back to its origins even when its name and direction change.
tags: [context-catalog]
paths: ["docs/design/context-catalog/**"]
related_features: [0-scribe]
related_artifacts: []
---

# Context catalog — Vision

## 1. Outcome

A person can return to a line of thought years later, recover the words
that started it and see where their mind changed. A collaborator who
knows only today's problem can find earlier work under a different name,
understand why a promising attempt failed and see what remains
uncertain.

The record can preserve a disagreement without settling it. When an
interpretation turns out to be wrong, the underlying conversation is
still there to read.

## 2. Open questions

1. How often is a retained human reply unintelligible because the
   agent's proposal is missing? The first count found few turns that
   stand on their own, and interpretation is withdrawn. Would
   separately authorized retention of specific exchanges be worth the
   privacy cost?
2. Which useful connections escape subject links and local text search?
   Does semantic matching help enough to justify another local index?
3. Should an exact proper name within one project count as the same
   thing without a shared reference or a person's confirmation?
   Requiring one keeps namesakes apart and leaves more ideas split.
4. When does a caller fail to open the directory line that mattered?
   Could task words order the lines without bringing back an arbitrary
   choice?
5. How long should a later mention keep qualifying an assertion it did
   not change? Can a person dismiss it once, and does that dismissal
   survive a rebuild?
6. Can one reviewed list of slots serve unfamiliar kinds of work, or
   does every new kind of subject need its own?

## 3. References

- [Scribe vision](../0-scribe/3_vision.md)
- [Context catalog overview](./1_overview.md)

## Task References

- [ORB-39982] measures anchors against iterative search on the held-out set.
- [ORB-36611] adds the store foundation for message order, passages and stemmed search.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
