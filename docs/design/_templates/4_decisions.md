---
title: <Feature> — Decisions
owner: <agent family: codex | claude | grok | gemini>
created_date: YYYY-MM-DD
updated_date: YYYY-MM-DD
last_validated: YYYY-MM-DD
status: Draft
feature: <feature-slug>
doc_role: decisions
type: design
summary: <one-line hook for agent retrieval — non-empty, single line>
tags: [<feature-slug>]
paths: ["crates/<crate>/**"]
related_features: [<feature-slug>]
related_artifacts: [ORB-NNNNN]
---

# <Feature> — Decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

<!-- Copy ONE of the two blocks below for each new decision. Delete this comment in real docs.
     Door 1 (the block with a code line) explains surprising code: **Code anchors:** names it as
     `path::symbol` where one exists, and **Paths:** lists the paths when no single symbol fits.
     Door 2 (the block without one) governs future decisions and has neither line.
     Both blocks carry **Principles:** (STD-06 §R16): the CP-n ids from
     docs/standards/principles/principles.md that decided the entry, written `CP-a over CP-b`
     when a principle was traded off (drop `over CP-b` when none was), then one clause of reason. -->

## <short title, noun phrase>

**Recorded:** YYYY-MM · [ORB-NNNNN]
**Code anchors:** `crates/<crate>/src/<file>.rs::<symbol>`
**Principles:** CP-a over CP-b: <why CP-a decided it, in one clause>

### Context

<What forced a decision. The constraint, not the narrative.>

### Decision

<What was chosen, stated so a reader can act on it.>

### Consequences

- <What is now true.>
- Cost: <what this gives up — something a reader could not infer from the decision itself.>

## <short title, noun phrase>

**Recorded:** YYYY-MM · [ORB-NNNNN]
**Principles:** CP-a over CP-b: <why CP-a decided it, in one clause>

### Context

<The recurring tradeoff this settles.>

### Decision

<The standing rule, phrased so it applies to a case nobody has seen yet.>

### Consequences

- <What this rules out.>
- Cost: <what the rule costs when it binds.>

## Task References

- [ORB-NNNNN] — <verb phrase: what the task did>

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
