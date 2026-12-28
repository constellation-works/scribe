---
title: <Feature> — Overview
id: <DS-nn: the next free design number, DS-01 onward>
owner: <agent family: codex | claude | grok | gemini>
created_date: YYYY-MM-DD
updated_date: YYYY-MM-DD
last_validated: YYYY-MM-DD
status: Draft
stage: <idea | designing | building | shipped | parked>
next: <one line naming the next step and its task; — if shipped; why, if parked>
feature: <feature-slug>
doc_role: overview
type: design
summary: <one-line hook for agent retrieval — non-empty, single line>
tags: [<feature-slug>]
paths: ["crates/<crate>/**"]
related_features: [<feature-slug>]
related_artifacts: [ORB-NNNNN]
---

# <Feature> — Overview

<!-- Elevator paragraph: one paragraph stating what this feature is and why it
     exists. A reader should grasp the point without scrolling. -->

## 1. Motivation

<!-- The problem this solves and why it forced new work. -->

## 2. Core Concepts

<!-- The handful of nouns a reader must hold in their head to follow the rest of
     the feature's docs. One short definition each; full definitions go in
     references/glossary.md. -->

## 3. At a Glance

<!-- Map each concern to the file that owns it and the task that introduced it. -->

| Concern | File | Task |
|---------|------|------|
| <concern> | [crates/...](../../../crates/...) | [ORB-NNNNN] |

## Task References

- [ORB-NNNNN] — <verb phrase: what the task did>

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
