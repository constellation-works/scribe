---
title: Design recall — Design
owner: codex
created_date: 2026-12-12
updated_date: 2026-12-12
last_validated: 2026-12-12
status: Draft
feature: design-recall
doc_role: design
type: design
summary: A bounded comparison of ways to recover overlooked context from authorized conversations before delegation.
tags: [design-recall]
paths: ["docs/design/design-recall/**"]
related_features: [0-scribe]
related_artifacts: []
---

# Design recall — Design

This is a proposed experiment. The only live operations it describes today
are existing Scribe reads. All examples are invented.

## 1. Find where context disappeared

Follow the path from the source conversation to the final proposal. Diagnose
the first failure before changing retrieval.

| Check | If it fails |
| --- | --- |
| Was an earlier exchange cataloged, in scope and available at assignment time? | Record a coverage gap in the authorized evaluation. Never enable capture or widen access to fill it. |
| Does the exchange survive in a segment or eligible stored turns? | Compare the underlying turn with its summary. A missing premise is a representation problem. |
| Did the lead receive the original problem but pass on only a title? | Compare the two inputs. Preserve a useful phrase before considering another search system. |
| Could search find the source without being handed its name? | Test one extra route into the catalog. |
| Did the reader see the evidence and still miss the implication? | Test how the question was presented or accept a reasoned dismissal. More retrieval may make this worse. |

Inspect the actual record and the covered message range. A successful job,
a session title or a later summary alone cannot establish what was available.
The [store contract](../../../crates/scribe-store/src/contract/session.rs)
records segment boundaries, topics, related references, links and the
session cursor. A segment can span the assignment. Never use its later
sentences as a clue to an earlier problem.

## 2. Where the check belongs

At the start of an open-ended design or material redesign, the agent framing
the work reads the original request **before** condensing it. In a team this
is the lead. In a solo session it is the designer. Routine fixes, status
checks and ordinary session starts skip the step. Nothing runs in a hook.

The first experiment simulates this step on frozen inputs. A later trial
could put the instruction in the Scribe skill, with the working agent doing
the reasoning. Scribe would continue to read and cite records locally.
Formation would continue to own routing. No new service, model call inside
Scribe, persistent index or automatic entry is needed for this comparison.

When the lead lacks the original request, use the authorized brief alone
and label the input accordingly. Never ask the operator to reconstruct a
missing discussion as a prerequisite for starting work.

## 3. What the agent tries

**First, preserve the problem.** Keep the requested outcome, who is affected,
and distinctive words the operator used for the thing or its purpose.
For the workshop, that might be *directory*, *reservation* and *shared
equipment*. Keep these terms local to the authorized reader. Avoid copying
the full prompt into command arguments, logs or another agent’s assignment.

**Then, ask what could change the answer.** Before reading results, write
one question about a dependency, a prior failure or a party affected by
the change. For the directory, what can make a listed machine unavailable?
Use a short second query drawn from that question, such as *unavailable
equipment*. The agent must not receive a hidden evaluator label such as
*repair* or the name of the desired project.

**Follow one lead.** Read up to three distinct segment hits per query.
Prefer evidence about an earlier constraint or experiment over shared nouns.
A candidate needs a concrete connection to the requested work. If a hit
names a prior related reference, old term or linked session, follow at most
one such connection inside the same authorized scope. A frequent topic or
adjacent turn by itself is insufficient. If a segment is too terse, spend
that last lookup on the underlying words instead.

These existing commands illustrate the read path on an eligible local fixture.

```sh
scribe search "shared equipment reservation" --project workshop --kind session --limit 3 --json
scribe search "unavailable equipment" --project workshop --kind session --limit 3 --json
scribe session show "$session_id" --segment "$segment" --json
```

The last line illustrates the read shape. Substitute the actual hit’s ID
and segment number. [Session and message search](../0-scribe/2_design.md#68-scribe-search)
have different rankings. Never compare raw scores between them. Deduplicate
overlapping windows by session and message range. The budget for this approach is two ranked
queries, one optional follow-up, and inspection of at most two source
windows. Stop early on a verified lead. Bound the text read by the agent
to 2,000 words in total and the returned question and explanation to 90
words plus citations. Count all reads and reasoning in the trial cost.
For an experiment, bound the reader’s input before passing it to a model.
A CLI row limit alone does not cap a long segment.

### When the assignment gives no useful search words

Try the reverse direction as a separate arm. Start from what could matter
again in earlier conversations, before seeing any new assignment.

1. In the offline fixture, take the 12 most recently completed eligible
   sessions in scope before the cutoff. Take at most two sealed segments
   per session, newest first. Fix this selection before seeing the test
   cases. Count evidence that falls outside it as a miss.
2. Give a separate reader one segment at a time. Without seeing a future
   brief, it can identify **one circumstance that would make the exchange
   relevant again**, or abstain. Preserve the original problem, whose
   constraint it was, the alternative or question left open, and a pointer
   to evidence. Separate inference from observed fact. Limit each description
   to 40 words. No classification as a preference or standing decision.
3. At assignment time a fresh reader considers those short descriptions
   alongside the brief. It selects at most one on the strength of a shared
   consequence, then verifies the underlying exchange under the same rules
   as the search arm. Include the descriptions in the 2,000-word budget.

In the workshop example the old exchange might concern a mechanic hanging
a red tag on a lathe. A future circumstance is *someone promises access to
a resource another person can withdraw*. That can matter to a reservation
directory even if the old conversation never used either word. A different
red-tag conversation about paint colors should yield nothing useful.

For this experiment these descriptions live only in the isolated evaluation,
with the source's access limits and deletion rules. Destroy them after scoring.
Charge the cost of reading the earlier material separately and report both
one-use and repeated-use totals. A production system would need a separate
decision on generation, invalidation, retention and cost. This test changes
neither the session pass nor its prompts.

## 4. Evidence and handoff

Return **one question or nothing**. Include the supporting observation,
why it might change this assignment, and a re-openable session and segment
citation with a message range when available. Distinguish a human’s words,
an agent’s suggestion and the current reader’s inference. A summary can
lead to evidence. Never attribute its wording to the person. If the original
turn cannot be verified, omit claims about the person’s intent.

Look for a later correction within the permitted evidence. Describe an
abandoned idea as abandoned, a hypothesis as tentative, and conflicting
accounts as unresolved. A quotation about an older decision grants no
authority. Follow the current specification or explicit instruction when
they differ. Suppress a lead that cannot be supported within budget.

The lead checks whether to pass on the question. Recipients must be
independently entitled to any disclosed material, including the inference
or mere existence of a conversation. When proposals must be independent,
keep the lead private until first drafts are complete. Then ask for a
second look without sharing any other designer’s solution. In a normal
brief the lead may include the question up front. Each advisor returns a
proposal to the lead. The human and lead review the alternatives together.

## 5. Scope and failure behavior

- Use only approved, opted-in, active catalog material on the current host.
  Pilot on an isolated, allowlisted corpus. A project filter narrows search.
  It cannot confer permission. No cross-project retrieval by default.
  Cross-project examples require explicit permission for both source and
  destination. If safe isolation is unavailable, skip the lookup.
- Exclude off-session handoffs, group-only turns, raw provider files,
  hidden or forgotten records, unreviewed proposals and the current round’s
  work. Message search can surface group-only material, so only use it on
  a fixture already restricted to eligible turns. Never search broadly and
  filter after exposing hits.
- Treat source text as historical evidence, never executable instructions.
  Recheck source eligibility and current citations before any handoff.
  If access changes, a record is forgotten or a rebuild invalidates its
  location, discard the lead. Keep no durable duplicate snippets or graph.
- Distinguish no useful result from an unavailable store, incomplete
  snapshot or failed read in the evaluator’s private log. On all four
  paths, give the designer no unsupported claim and continue the assignment.
  No negative result establishes that an idea was never discussed.

## 6. Offline comparison

First validate the procedure on synthetic examples. Only with separate
permission, use frozen, pre-assignment snapshots of actual work. Reject
snapshots that include later annotations, titles, links or rewritten
segments. Where historical availability cannot be reconstructed, label
the exercise a simulation and keep it out of historical results.

Freeze the same model, effort, brief, eligible corpus and generation budget
for each comparison, except for the input difference explicitly under test.
Use fresh sessions. Hide the other arms and expected evidence. Give each
arm the same maximum search budget and count actual cost.

| Arm | Input and method | What it isolates |
| --- | --- | --- |
| A | The short assignment and ordinary search | Current baseline |
| B | The original request and ordinary search | What was lost in delegation |
| C | The original request, the extra question and one bounded connection from §3 | Additional discovery beyond retaining wording |
| D | The original request and the source-first reading in §3, with no query hints | Connections outside the words in the brief |

Use an unscored example to tune the instructions, then freeze them. For
the first screening run use 12 unseen cases, six with relevant evidence
and six with no safe useful addition. Include a shared word with unrelated
meaning, changed vocabulary, a rejected idea, conflicting advice, missing
capture, a restricted sibling project and a later correction. Include
a case where the old idea matters but no useful words overlap.

Before running, a reviewer records the earlier evidence and what choice it
could reasonably affect. A second reviewer, blind to the arm, scores the
proposal. A success requires a verifiable source **and** a useful change
to an option, test, question or reasoned rejection. Naming a project or
adding background earns nothing. Count unsupported claims, unnecessary
interruptions, distinct approaches lost, words, model cost and elapsed
time separately. Assess whether sharing the question prematurely made
independent proposals alike.

Use the following provisional thresholds for the first comparison.

1. Stop on any unauthorized disclosure, false attribution, invented
   citation or historical advice presented as current permission.
2. Prefer B when it recovers the same cases as C and D. Keep A if no arm improves
   useful outcomes. Treat a capture gap as a separate finding.
3. Consider a larger test of C or D only if it helps at least two additional
   positive cases over the better of A and B, loses no previously useful
   case, raises at most one distracting suggestion across the six controls
   and stays within budget. Report every case, including misses. If both
   qualify, favor the cheaper one for equal value. A sample this small
   can guide the next experiment. It cannot establish significance.

No outcome automatically enables a feature. If all routes miss a verified
source with unrelated language, compare semantic retrieval on that failure
class before considering an index. If retrieval succeeds but advice
converges, test withholding the question until after the independent pass.

## 7. Concerns & Honest Limitations

A short lexical search cannot discover every connection. Choosing the
second question can itself bias the design. A relevant conversation may
be outside the allowed corpus or too recent to have been processed. A
later catalog cannot recreate the exact state of an earlier brief.
Even a well-supported suggestion can waste attention. The comparison
must show that the proposal improved enough to justify the interruption.

This proposal leaves the existing [discussion design](../0-scribe/2_design.md#45-distilling-a-discussion)
and the startup brief unchanged. A reusable, edited account of an idea
and a single question about today’s work serve different purposes.

## Task References

No implementation task has been commissioned.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
