---
title: Context catalog — Vision
owner: codex
created_date: 2026-12-12
updated_date: 2026-12-12
last_validated: 2026-12-12
status: Draft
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
understand why a promising attempt failed and see what remains uncertain.

The record can preserve a disagreement without settling it. When an
interpretation turns out to be wrong, the underlying conversation is
still there to read.

## 2. Open questions

1. How often is a retained human reply unintelligible because the agent's
   proposal is missing? Would separately authorized retention of specific
   exchanges be worth the privacy cost?
2. Which useful connections escape subject links and local text search?
   Does semantic matching help enough to justify another local index?
3. How can someone correct a mistaken connection once and keep that
   correction useful when the catalog is rebuilt or a subject splits?
4. When does following a second relationship recover an important idea,
   and when does it pull the reader into a superficially related project?
   Can the same rules work across unfamiliar kinds of work?

## 3. References

- [Scribe vision](../0-scribe/3_vision.md)
- [Context catalog overview](./1_overview.md)

## Task References

No implementation task has been commissioned.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
