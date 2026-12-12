---
title: "Proposed rules for background delegation"
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-11
status: Draft
feature: background-delegation
doc_role: decisions
type: design
summary: "Proposed boundaries for focus, source authority, cancellation, evidence access and independent delivery."
tags: [background-delegation]
related_features: [0-scribe]
---

# Proposed rules for background delegation

These proposals revise the unapproved draft in ORB-35382 for the review
requested in ORB-35569. Their consequences are illustrated in the
[worked requests](2_design.md#three-worked-requests).

## Focus changes the conversation only

**Principles:** CP-1 over CP-4 because a conversational hint can disappear or be repeated by another speaker.

### Context

A persistent focus switch would survive compaction. Allowing the presence
of an assistant marker to prove focus would also make copied examples
capable of causing side effects.

### Decision

Keep `focus-on` and `focus-off` as skill conventions. An assistant may
surface a candidate in the same reply. Only a verified instruction can
authorize an effect. Preserve the separate local recording controls.

### Consequences

A lost keyword cannot change recording or authorize a write.

Cost: an ambiguous conversational request can need confirmation.

## Save first and preserve the cancellation window

**Principles:** CP-1 and CP-3 over CP-4 because the same agent-originated action should carry the same chance to cancel across paths.

### Context

Submitting a detached job directly at Stop can still block on startup
or fail after capture. A fast worker can outrun the first visible receipt.

### Decision

Treat the local entry as durable pending work. Keep the existing five-minute
agent window and expose cancellation before pickup. Allow prompt pickup
of explicit typed instructions. Let Orbit consume the entry outside the
foreground through a wake or sweep.

### Consequences

Losing a wake leaves discoverable work. No continuation asks the original
model to perform the handoff.

Cost: background action can start later and needs an enabled consumer.

## Give the writer a bounded packet

**Principles:** CP-1 and CP-7 over CP-2 because broader transcript access expands disclosure beyond the requested work.

### Context

A general transcript tool would help resolve distant references. Hiding
it from interactive MCP discovery would still leave a worker able to ask
for unrelated turns.

### Decision

Use deterministic preparation or one bounded drafting pass. Supply only
the consented source range. Keep quotation checks local and delivery
credentials outside the model. Leave deeper investigation to the owning
workspace after approval.

### Consequences

A worker cannot expand its own evidence scope.

Cost: missing context can leave an incomplete draft awaiting clarification.

## Reconcile each destination separately

**Principles:** CP-5 and CP-1 over CP-4 because retrying a whole request can duplicate an already successful write.

### Context

A single done flag loses the distinction between a filed task and an
undelivered notification. A Scribe roster also says nothing about a
worker's right to send Formation mail.

### Decision

Require a stable key, independent admission and owner readback for each
effect. Preserve partial results. Stop on unresolved write outcomes.
Never substitute a different recipient or promote a proposal to make
delivery appear complete.

### Consequences

The operator can see exactly what remains and why.

Cost: destinations without reliable recovery or delegation support require manual reconciliation.

## Task References

- [ORB-35382] supplied the original focus and single-pass draft.
- [ORB-35569] called for an independent review of the offloading design.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
