---
title: "Background delegation without losing the request"
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-11
status: Draft
stage: designing
next: "Review capture, cancellation and authority boundaries for ORB-35569."
feature: background-delegation
doc_role: overview
type: design
summary: "Keep a conversation moving while a visible receipt tracks exactly what was requested, what ran and what still needs attention."
tags: [background-delegation]
related_features: [0-scribe]
---

# Background delegation without losing the request

During an architecture discussion a recording control failed. The operator
wanted the Scribe captain to hear about it and the discussion to continue.
Instead, the advisor looked up tasks, filed a bug, checked a roster, sent
mail and recorded a decision before returning to the design. The next
reply carried the cost of all those tools too.

There are two problems here. A recording switch should take **zero model
turns**. A side request may need judgment, but the operator should be able
to keep talking while it runs. Fixing the first problem does not solve
the second.

## What using it would feel like

The following examples are illustrative. The commands and receipts for
background work are proposals.

| Operator intent | Immediate experience | Later evidence |
| --- | --- | --- |
| Check whether this session is recording | A local status from the host, or an explicit inability to verify it | No job, skill expansion or conversational reply |
| Continue the design and file the export failure | The design answer and a short receipt with a cancellation deadline | The proposed task ID or a precise reason filing stopped |
| Tell the captain about that task | The task stays available while the route is checked | A mail receipt, or a visible unsent request if authority is missing |
| Remember a decision | The exact instruction and its source are bound to a receipt | An attributed entry, or a request for missing evidence |

Use `focus-on` to ask the assistant to keep optional follow-ups out of the
main discussion and `focus-off` to return to normal. Either can accompany
a question. Focus is a conversational preference. It never enables
recording or grants standing permission to send mail. A user can request
a specific background action in either mode.

The central promise is modest. **A receipt means Scribe has saved the
request.** It never means that someone was notified or the work got done.
One receipt can say a task exists and its notification failed. A later
retry touches only the missing effect.

## Scope

Keep ordinary questions, necessary lookups, urgent failures, edits and
decisions needed for the current answer inline. Eligible side work consists
of proposed Orbit tasks, Orbit friction reports, permitted Formation mail
and attributed Scribe bookkeeping. A worker cannot approve work, dispatch
it, change a grant, edit a checkout, publish, release or impersonate a seat.

Reuse existing action tags when they express the request. Add one bounded
background path for conversational requests that need context. Measure it
against doing the same work inline, including abandoned and duplicate work.

Read the [examples and protocol](2_design.md) and the
[proposed standing rules](4_decisions.md).

## Task References

- [ORB-35568] tracks the cross-workspace outcome.
- [ORB-35569] requests the design and its measurements.
- [ORB-35539] covers the separate Antigravity hook repair.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
