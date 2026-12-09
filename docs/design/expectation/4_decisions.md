---
title: Expectations — Decisions
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-09
last_validated: 2026-12-08
status: Accepted
feature: expectation
doc_role: decisions
type: design
summary: The standing rules of the expectations design — prose not numbers, declared over observed, silence keeps a line, corrections as evidence, no approval step, and which sessions are read.
tags: [expectation]
paths: ["docs/design/expectation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-34327, ORB-34360]
---

# Expectations — Decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The owner approved all six with the design on 2026-12-08. The sessions entry is qualified by [ORB-34360], which keeps group consent out of the derive sources.

## An expectation is prose against the default

**Recorded:** 2026-12 · [ORB-34327]
**Principles:** CP-4 over CP-5: the line is what the agent reads, and a number would need a second text to give it meaning

### Context

The first shape considered was a score per quality, from 0 to 10, tuned by
each reaction. The owner dropped it: an agent does not behave differently
at 6 than at 7, and the measurement found most qualities pushed one way
only, where a score has nothing to tune.

### Decision

An expectation is one line of prose, at most 200 characters, phrased
against the model's default. It carries no number and no scale. Whether a
line exists and whether it is one-sided or two-sided is decided from counts
in code; a model writes only the words.

### Consequences

- A two-sided preference is written as its two edges ("shorter, but define
  a new term"), which a score cannot say.
- Cost: lines cannot be compared across users or averaged, and a rewrite
  may change wording when the evidence did not change much.

## A declared expectation wins

**Recorded:** 2026-12 · [ORB-34327]
**Principles:** CP-9: what a user chooses for themselves is theirs to change

### Context

Some expectations are chosen against the user's own comfort, such as being
held to a clear request. Reactions measure comfort. A record tuned only by
reactions would remove the friction the user asked for.

### Decision

A line the user declares is never rewritten or dropped by the derive job.
Reactions on its quality are counted and shown beside it and change nothing.
Only the user's `set` or `unset` changes a declared line.

### Consequences

- An agent keeps holding the user to the declared line while the user's own
  reactions say it is unpleasant.
- Cost: a declared line goes stale silently. A user whose view changed keeps
  the old behaviour until they remember to change the line.

## Silence keeps a line

**Recorded:** 2026-12 · [ORB-34327]
**Principles:** CP-5: no reactions while a line is in the brief is evidence that the line works

### Context

Scribe's earlier `working` memory dropped an item after 90 days without a
new occurrence. For an expectation that rule oscillates: the line works, the
reactions stop, the line ages out, the agent returns to its default, and
the reactions start again.

### Decision

An observed line has no age limit. It changes only on evidence that arrives
after it was written: enough reactions toward the other pole rewrite it as
two-sided, and enough toward the same pole mark it as not holding.

### Consequences

- The number of lines is bounded by the number of qualities, not by time.
- Cost: a user who changes and does not react keeps the old line. Nothing
  detects a preference that faded quietly.

## Corrections of the work are evidence

**Recorded:** 2026-12 · [ORB-34327]
**Principles:** CP-5: the measurement found 5.7% corrections against 0.6% manner reactions

### Context

Users rarely type a reaction to how an agent behaved. They do correct the
work, and the corrections cluster by kind: an agent that keeps adding
unneeded protection is told "no need" each time, about a different thing.

### Decision

A correction of the work is labelled with the quality and pole it implies
and counts as a reaction, the same as a reaction to manner.

### Consequences

- An observed line can rest on evidence the user never meant as feedback.
- Cost: a correction that is a view of one feature, not of the agent, can
  be counted toward a quality. The labeller cannot always tell them apart.

## Expectations are not preference claims

**Recorded:** 2026-12 · [ORB-34327]
**Principles:** CP-9 over CP-1: manner is the agent's to adapt, while a rule that binds stays the user's to write

### Context

Scribe proposes preferences as claims the user approves one by one. The
owner's queue held open claims for days. Routing each observed line through
it would add to the queue the feature is meant to relieve.

### Decision

An observed line is written to the brief without approval. It is labelled
as not a rule, and any instruction or approved preference wins over it.
Scribe never opens a preference claim from an expectation.

### Consequences

- The user reviews one short block with `scribe expectation show`, not a
  list of claims.
- Cost: text nobody approved shapes how agents behave, and a mislabelled
  batch can put a wrong line in the brief until the user sees it.

## Only sessions scribe may already read

**Recorded:** 2026-12 · [ORB-34327]
**Principles:** CP-1 over CP-5: the consent line holds even where crossing it would give more evidence

### Context

Reactions are rare, so more history gives better lines. The measurement
read every local transcript. Scribe's rule is that memory is written only
from sessions the user switched on, named for catalog, or put under group
consent. Group consent is narrower than the other two: the group stores the
human's typed words alone, as group-only turns, and no memory pass reads
them. A reaction needs the reply before the user's turn
([2_design.md §2](./2_design.md#2-reactions)), which a group-only session
never stores.

### Decision

The derive job reads candidates only from sessions switched on for memory
or named for catalog, each from its own transcript as the session pass
reads it. Group consent alone is not a source: a group-only turn is never a
candidate and its reply is never fetched. A session that holds both a group
seat and a switch or catalog name is read on that switch, not on the seat.
A user who wants more history in the first sample names those sessions for
catalog first, with the command that exists.

*Qualified 2026-12-09 ([ORB-34360]).* The sentence "or put under group
consent" in the context, and the overview's earlier reading of "sessions
scribe may already read", took group consent as a source. It was never one
for memory, and derive adds no consent surface, so the design keeps each
source's scope instead of widening group consent to cover a reply nobody
agreed to store. Letting group-only sessions count would need a new consent
the owner has not given.

### Consequences

- No new consent surface, and no stored trace of a session the user left
  off, whether or not it is in a group.
- Stage 2 checks it with the examples in
  [2_design.md §7](./2_design.md#7-stages).
- Cost: a user who switches few sessions on gets few lines, and those
  late; a correction typed in an off, group-only session is lost to the
  derive job.

## Task References

- [ORB-34327] — wrote the design these decisions belong to.
- [ORB-34360] — settled that group consent alone is not a derive source.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
