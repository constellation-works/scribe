---
title: Background Delegation — Decisions
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-11
last_validated: 2026-12-11
status: Draft
feature: background-delegation
doc_role: decisions
type: design
summary: Proposed standing rules for background delegation — the item moves and the owner files it, a hook records and starts nothing, an agent's reply text captures nothing, the operator's ask is marked only when his words verify, and a delegation with no shift open waits for a seat.
tags: [background-delegation]
paths: ["docs/design/background-delegation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-25112, ORB-25977, ORB-35382, ORB-35569]
---

# Background Delegation — Decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

Every entry below is proposed under [ORB-35569] and awaits the owner. None is in force. They replace the five proposed entries of the background-agent draft ([ORB-35382]), which were never accepted and remain on that draft's branch.

## The item moves and the owning seat files it

**Recorded:** 2026-12 · [ORB-35569]
**Principles:** CP-7, CP-4: each seat does the job it already holds, and no model is added to do one badly

### Context

A side item raised in a design chat needs a task in another workspace. Three parties could write that task: the chat's own agent, which is what the incident showed and costs five calls in a frontier context; a small background model reading the transcript, which cannot see tool output; or the seat that owns the workspace. An earlier ruling removed relayed `task` entries because a task filed directly carries context a relay cannot ([ORB-25977]).

### Decision

A delegation carries the item and its addressee, never a drafted task. The seat that owns the work files it in its own tools and records the pickup. Scribe, and any worker reading Scribe, files no Orbit task on a delegator's behalf. The alternatives were a background model that files the task and the delegating session filing it inline.

### Consequences

- Duplicate checks and acceptance criteria are written by the seat that knows the backlog.
- No job holds authority to write in Orbit, Formation and Scribe at once.
- Cost: the item is acted on only when its owner is present. With no seat for that workspace it waits.

## A hook records and starts nothing

**Recorded:** 2026-12 · [ORB-35569]
**Principles:** CP-3, CP-1: one capture shape for every marker, and a turn that never waits on another tool

### Context

Starting a background job from the `Stop` hook gets work moving within seconds. It also makes the hook depend on another tool being reachable inside the host's time limit, leaves a detached process to account for, and has Scribe call a consumer, which the capture pattern forbids so that every consumer pulls.

### Decision

A Scribe hook writes its record and returns. It never starts a process, submits a job or calls another tool, for delegation or for any later marker. Consumers read Scribe on their own timer. The alternative was a detached job submission at `Stop`.

### Consequences

- A hook's worst case is one store write, whatever is installed beside Scribe.
- A new consumer is added without touching the hook.
- Cost: delivery waits for a consumer's next read. Nothing in Scribe can make it sooner.

## An agent's reply text captures nothing

**Recorded:** 2026-12 · [ORB-35569]
**Principles:** CP-1 over CP-4: one call per delegation is the price of keeping reply text from becoming a command

### Context

Reading a marker out of the assistant's reply would let an agent delegate with no tool call. Reply text also holds quoted documents, examples and anything a tool result led the agent to repeat. A line the agent meant as an illustration, or was led to write, would be acted on.

### Decision

Only two things create a delegate entry: a line the operator typed, and an agent's audited `scribe entry add` call. Text in an agent's reply is never parsed for markers. The alternative was accepting a standalone marker line from assistant turns.

### Consequences

- An agent's delegation is always a deliberate, audited act with an author.
- The rule for every other `#scribe` marker stays uniform.
- Cost: one tool call, and the model round trip that follows it, each time an agent delegates.

## The operator's ask is marked only when his words verify

**Recorded:** 2026-12 · [ORB-35569]
**Principles:** CP-1, CP-5: a receiver can check a claim of the operator's intent instead of trusting the sender

### Context

A receiving seat treats "the operator asked for this" differently from "another agent suggests this". Mail between seats is a request and never proof. Without a check, any agent could attach the operator's weight to its own idea.

### Decision

An entry is marked as asked by the operator only when he typed the line himself or the agent's quote is found verbatim in his typed turns of the cited session. Every other delegate entry is marked as the agent's own. The delivery says which. The alternative was trusting the delegating agent's statement.

### Consequences

- A receiver reads the entry, not the mail, to learn whose ask it is.
- An agent whose quote does not verify can still delegate, as itself.
- Cost: the agent must quote him exactly. A paraphrase fails the check and the entry goes out with less weight than it deserves.

## A delegation with no shift open waits for a seat

**Recorded:** 2026-12 · [ORB-35569]
**Principles:** CP-2, CP-1: prove the shift path first, and do not lose an item or weaken it to move it sooner

### Context

With no Formation room there is no seat to hand an item to. A deterministic intake could file a thin `proposed` task at once. That is the relayed task the earlier ruling removed, and it would be written without the owner's knowledge of its backlog.

### Decision

A delegate entry with no seat to receive it stays active and is delivered when a seat for its workspace next joins a room. The stuck line reports it meanwhile. The alternative was filing a thin `proposed` task whenever no room is open.

### Consequences

- An item written at night is seen at the next shift start, with its age.
- Cost: a delegation made outside a shift does nothing until a shift opens. An operator who works mostly outside shifts gets little from this design until that changes.

## Task References

- [ORB-25112] — defined action tags, pickups, the cancel window and the stuck line these rules rely on.
- [ORB-25977] — removed `task` and `friction` from the shipped action tags.
- [ORB-35382] — proposed the background-agent entries these replace.
- [ORB-35569] — asked for this design.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
