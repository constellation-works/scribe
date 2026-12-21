---
title: Context catalog — Decisions
owner: codex
created_date: 2026-12-12
updated_date: 2026-12-21
last_validated: 2026-12-13
status: Accepted
stage: building
next: "Owner decides whether `scribe context` stays; anchors lost the held-out comparison (ORB-39982)"
feature: context-catalog
doc_role: decisions
type: design
summary: Operator-approved defaults for catalog evidence, discovery and search.
tags: [context-catalog]
paths: ["docs/design/context-catalog/**"]
related_features: [0-scribe]
related_artifacts: []
---

# Context catalog — Decisions

Daniel approved carrying out the design on 2026-12-13 at 21:22 UTC
in `g-19` with “can you merge scribe#1156, create tasks and carry out the
design”. PR #1156 landed as `0967bfbbc6b081cabdcd703073d5e61c7fe2fb11`.
The approval adopts the [overview defaults](./1_overview.md#5-approved-choices).

## Build the evidence layer first

**Recorded:** 2026-12 · [ORB-36611]
**Superseded by:** [Stop at anchors after the held-out comparison](#stop-at-anchors-after-the-held-out-comparison) (in part: the interpretation experiment)
**Principles:** CP-5 over CP-4: measure how much context survives before investing in derived indexing.

### Context

The first design started with model extraction and an automatic graph
walk. Its evaluation assumed an identifier real conversations lack.

### Decision

Build the inspectable record and passage search first. Add fixed-rule
anchors second. Experiment with model interpretation only after it
meets the [design gates](./2_design.md#6-prove-each-layer-before-building-the-next)
against a searching agent. Those gates also govern any expansion of
dialogue retention, live scheduling or changes to agent instructions.

### Consequences

**Cost:** Model interpretation arrives later and may never be needed.
A reader may still encounter a reply whose preceding dialogue was
excluded under current retention rules.

## Return one hop and keep assertions dated

**Recorded:** 2026-12 · [ORB-36611]
**Principles:** CP-1 over CP-4: keep later evidence and let the reader decide which surrounding history matters.

### Context

An automatic second hop can open an arbitrary part of a busy subject.
An answer that reports only the original assertion can hide a later
qualification.

### Decision

Return one hop and a directory, then let the caller choose what to
open. Carry the date, state and later mentions of each assertion.
`--about` disambiguates a name across the reader's authorized material.
A shared reference, an operator-declared link or a person's confirmation
can identify two mentions as one subject. Within-project matching on
exact proper names still needs evidence. The operator may name one file
as a source of durable links.

### Consequences

**Cost:** The caller may need another read or choose the wrong line.
The results carry more provenance. Some genuinely related subjects
remain separate, and a declared-link file requires maintenance.

## Keep a stemmed index for the current generation

**Recorded:** 2026-12 · [ORB-36611]
**Code anchors:** `crates/scribe-store/src/driver/sqlite/schema/message.rs::migrate_v26`
**Principles:** CP-1 over CP-4: preserve existing search behavior and erase obsolete index state.

### Context

Replacing the existing tokenizer would change legacy prefix search.
Replaying earlier generations would require retaining superseded
material.

### Decision

Build a second FTS5 index for word forms using Porter stemming. Current
catalog reads and continuations refer to the visible generation. Older
generations have no replay.

### Consequences

**Cost:** The stemmed index takes storage and adds work to edits and
erasure. Rebuilds invalidate earlier continuations.

## Stop at anchors after the held-out comparison

**Recorded:** 2026-12 · [ORB-39982]
**Principles:** CP-5 over CP-4: a layer that does not beat plain search does not justify the next one.

### Context

The design allowed the anchor layer only if it beat iterative search on
the held-out set. It found 9 of 14 useful sources against 14 of 14, in
fewer calls and words. [The measured
result](./2_design.md#measured-result-2026-12-21) has the figures.

### Decision

Withdraw the interpretation layer. Keep dialogue retention, live
scheduling and agent instructions as they are, and keep `scribe context`
out of skills and guides.

**Open:** the owner has not decided whether `scribe context` stays.
Keeping it preserves a cheap, fully cited lookup that misses some
sources. Removing it follows the design's own condition and is a
breaking change. The command does not change until then.

### Consequences

**Cost:** Scribe carries an anchor layer that did not meet its own
condition until the owner decides. Reopening interpretation needs new
evidence from a new held-out set.

## Task References

- [ORB-39982] measures anchors against iterative search on the held-out set.
- [ORB-36611] adds the store foundation for message order, passages and stemmed search.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
