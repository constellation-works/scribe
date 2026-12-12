---
title: Background Delegation — Design
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-11
last_validated: 2026-12-11
status: Draft
feature: background-delegation
doc_role: design
type: design
summary: How an addressed `delegate` entry is captured in one call or one typed line, delivered to the owning seat by a Formation watch, picked up and receipted, with per-host capture controls, failure handling, authority limits, measurement, the tradeoffs against a background agent and the decisions left to the operator.
tags: [background-delegation]
paths: ["docs/design/background-delegation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-25112, ORB-25977, ORB-35382, ORB-35539, ORB-35568, ORB-35569]
---

# Background Delegation — Design

This page specifies the proposal. Nothing here is built. It reuses what Scribe has
today: action tags declared in config, the five-minute cancel window, pickups, the
stuck line, the quote check and the hook that answers `/scribe` commands
([0-scribe/2_design.md](../0-scribe/2_design.md)). What it adds is small: an addressee
on an action entry, a typed form the hook records directly, a bounded transcript read,
and a receipt. The delivery side belongs to Formation and is stated here as the
contract Formation would meet.

The words quoted as the operator's in examples are illustrations, not records.

## 1. The addressed entry

`delegate` is an action tag, declared in config like any other. An entry under it has:

| Field | Meaning |
|---|---|
| `text` | The item, stated so the receiver can start without the chat. It names the error text, command or path, because the transcript does not keep tool output |
| `to` | A workspace (`scribe`) or a seat (`scribe-0-capt`). Required |
| `author` | The operator, or the crew of the agent that wrote it |
| `cite` | Session, message and line, as every entry has |
| `quote` | The operator's words that asked for it, verified against his typed turns. Optional for an agent's entry |
| `asked_by` | `operator` when he typed the line or a quote verified; otherwise `agent` |

`to` is the one new stored field. It is added as a field, not encoded in the text,
because consumers filter on it.

A delegation is one item for one owner. An item for two owners is two entries.

## 2. Capture

### 2.1 The operator's door

The operator types a standalone line:

```text
#scribe delegate scribe: Antigravity /scribe on is not intercepted by the hook.
```

The hook records it as written. This differs from other `#scribe` lines, which the
hook hands to the session's agent to phrase and record in a follow-up turn. A delegate
line already has its tag, its addressee and its words, so there is nothing to phrase:
the hook writes the entry, echoes one line and spends no model turn. The existing
guards apply unchanged: typed turns only, never inside a code fence, a quotation or a
pasted block, and at most three markers in one turn.

A line with an unknown addressee form or no words is refused in the same echo and
nothing is written.

### 2.2 The agent's door

An agent in an interactive session the operator is in runs one call:

```sh
scribe entry add --tag delegate --to <addressee> --author <crew> \
  --related session:<id> [--quote "<his words>"] "<the item>"
```

It then says one line in its reply naming the entry id and how to cancel it. It makes
no other call for the delegation: no backlog search, no roster read, no mail.

The Scribe skill carries the rule, and it is always on: when the operator asks for
something to be handed off, and the reply does not need the result, write the entry
and continue. There is no focus mode to switch. A session that needs the result in
this turn does the work inline or uses a subagent, as today.

A `#scribe` line in an agent's reply still captures nothing.

### 2.3 What the hook does not do

The hook writes the entry under the store lock and returns. It starts no process,
submits no job and calls no other tool. Claude Code gives the `Stop` hook ten seconds,
and Scribe has no hook that spawns a child today. Both stay true.

## 3. Delivery and pickup

### 3.1 During a shift

Formation runs watches: a small read on a timer whose new lines are mailed to a seat.
The delivery contract is one such watch over Scribe's read surface:

1. The probe lists active `delegate` entries that are past their cancel window and
   have no pickup.
2. For each, it resolves `to`. A seat name is used as is when that seat has joined the
   room. A workspace name resolves to the seat that owns that workspace in the applied
   roster.
3. It mails that seat once, with the entry id as the mail id, so a re-read sends
   nothing twice. The body is the entry id, its first line, the delegating seat and
   whether the operator's words are verified.
4. The seat reads the entry (`scribe entry show <id>`) and, when it needs the
   discussion, a bounded stretch of the transcript
   (`scribe transcript show <session> --around <message> --turns <n>`, a new read-only
   flag).
5. The seat acts within its own role: files the task in its workspace, answers, or
   declines. It records the outcome with `scribe entry pickup <id> --author <crew>
   --result task:<id>` or `--rejected` with a reason.

The mail is a pointer and a request. It approves nothing. The receiving seat checks
the entry itself, where the verified quote is.

### 3.2 With no shift open

No room means no seat to mail. Two behaviours are possible and the choice is the
operator's ([§10](#10-open-decisions)). The recommendation: the entry waits. It is
delivered when a seat for that workspace next joins a room, and the session-start
stuck line counts it after an hour, as it does every unpicked action entry. The
alternative is a deterministic intake that files a thin `proposed` task from the
entry's words.

### 3.3 Receipt

When a pickup exists for an entry a session wrote, that session's next hook turn adds
one line, once: `scribe: delegate-14 → ORB-35539 (scribe-0-capt)`, or
`scribe: delegate-14 declined by scribe-0-capt: <reason>`. `/scribe status` lists the
session's delegations that are waiting, delivered or stuck. Nothing wakes a chat.

## 4. Capture controls per host

`/scribe on`, `off` and `status` are meant to cost no model turn. What is true today:

| Host | Today | Under this design |
|---|---|---|
| Claude Code | The prompt hook answers with a block. No model turn | Unchanged |
| Antigravity | The pre-invocation hook answers and terminates the turn. No model turn when the installed plugin is current | Unchanged. The incident was a stale install (0.3.0 where 0.4.1 has the Antigravity support), repaired separately under [ORB-35539] |
| Codex | The hook flips the switch and adds a message, but the Codex adapter never blocks, so a model turn appears to follow. This was read in the adapter and not observed | The switch is already model-free. The turn that follows is a host limit: the skill tells the agent to reply with the hook's one line and stop |

The design adds one guard so a broken install cannot repeat the incident. When a
`/scribe on`, `off` or `status` line reaches a model at all, the hook did not handle
it. The skill's instruction for that case is fixed: say in one line that the hook did
not answer and that the install needs checking, and stop. It does not diagnose inline,
run a job or read plugin directories. Scribe has no install check command today; one
that prints the installed plugin version per host would make that line actionable.

The delegate line follows the same split: zero model turns on Claude Code and
Antigravity, and on Codex the write is model-free while the turn still runs.

## 5. Worked cases

**The operator's own line.** He types `#scribe delegate formation: the watch reader
dies when the Mac sleeps` at the end of a prompt about something else. The hook writes
`delegate-15` and echoes `delegate-15 recorded for formation`. There is no cancel
window on his own entry, so the next watch read mails the Formation captain. Model
cost: none.

**An agent's initiative.** An advisor notices a broken link in another repository
while reading. It writes the entry with no `--quote`. The entry records
`asked_by: agent`, and the mail says so. The receiving captain weighs it as a peer's
note, not as the operator's ask.

**A cancel.** The advisor's entry named the wrong workspace. The operator types
`#scribe retire delegate-14` within five minutes. The watch never saw it and nothing
was sent.

**A late cancel.** He retires it after delivery. The entry is retired, the pickup and
any task remain, and the receipt names the task so he can discard it. Scribe undoes
nothing in another tool.

**No shift.** The entry is written at night with no room open. Nothing is delivered.
At the next shift start the Scribe captain joins, the watch delivers it with its age,
and the session-start line had already counted it as waiting.

**The receiver declines.** The captain finds the bug already fixed and records
`--rejected "fixed by the 0.4.1 install"`. The delegating session gets that line.

## 6. Failure handling

| Case | What happens |
|---|---|
| The capture fails (store locked, redaction error) | The hook echoes `could not record` in the same turn and exits 0, so the prompt still goes through. The agent's call fails with one line and it tells the operator |
| The agent's call is retried | The write is keyed on session, tag, addressee and text hash. A retry returns the same entry id |
| The quote is not in his typed turns | The call fails `quote_not_found`. The agent writes the entry without a quote, which records `asked_by: agent`, or asks him |
| The addressee names no workspace or joined seat | The watch reports the entry in its read as undeliverable, to the chief. The entry stays active and shows in `/scribe status` |
| The watch reader is stopped or its probe fails | Formation's existing notice goes to the reporting seat. Entries wait; nothing is lost |
| The mail is sent twice | It cannot be: the mail id is the entry id |
| The seat reads the mail and never records a pickup | The stuck line counts the entry after an hour, and the watch lists it again in its next digest for the chief |
| Two seats pick up one entry | The second `pickup` is refused, naming the first |
| The receiver files a duplicate task | The receiver owns its backlog and is the seat best placed to see the duplicate. Scribe does not check |
| The Mac is off | Scribe's store and Formation's rooms are both on the Mac, so nothing moves and nothing is lost |
| The entry holds a pasted secret | The entry passes the redactor before it is written, as every entry does |

## 7. Authority and exclusions

- **An entry is a request.** It grants the receiver nothing it did not have and
  approves nothing. The receiving seat acts under its own role and grants.
- **Consent is checkable.** `asked_by: operator` appears only when he typed the line
  or his quoted words were found in his typed turns. An agent cannot mark its own
  initiative as his.
- **Scribe writes only Scribe records.** It files no task, sends no mail and edits no
  repository. The receiver does those, in the tools it already uses.
- **Who may write.** An agent in an interactive session the operator is in. Headless
  runs, drains, subagents and side sessions write no delegate entries. They file in
  Orbit directly, as today.

Not for this pattern:

- Anything whose result the reply needs.
- A decision, an approval, a promotion past `proposed` or anything else that is the
  operator's to settle.
- An item that needs a conversation to pin down. That is a session, not an entry.
- An item whose substance is only in tool output the agent has not restated.
- A plain decision or preference record, which is already one `scribe entry add` call.

## 8. Measurement

Each claim has a check that can fail.

| Claim | Check |
|---|---|
| A delegation costs the chat one call | In a session transcript, the turn that delegates contains exactly one tool call for it and no Orbit or Formation call. Replaying the incident prompt is the first test: five or more calls before, one after |
| Capture adds no visible delay | Hook durations are already in Scribe's audit table. The p95 of a `Stop` or prompt hook that records a delegate line stays within 50 ms of the p95 without one. The number is a starting value |
| Nothing is missed | The count of delegate entries older than an hour with no pickup, per week. The target with a shift open is zero |
| Nothing is duplicated | Mails per entry id is at most one by construction. Tasks whose pickup names the same entry is at most one, read from pickups |
| It is used | Entries written per week under `delegate`. If the count is zero after a month of shifts, the tag is withdrawn, as `task` and `friction` were |
| Time to delivery | Pickup time minus entry time, per entry. Expected: the cancel window plus one watch interval plus the receiver's turn |

## 9. Tradeoffs against the background-agent proposal

| Concern | Background agent | This proposal |
|---|---|---|
| Cost in the chat | Zero calls: a marker line in the reply | One call for an agent, zero for a typed line |
| Model runs outside the chat | One small-model run per item, with tools | None |
| Who writes the task | A small model reading a transcript that has no tool output | The seat that owns the workspace |
| New authority | A background job that may send mail, file tasks and write records | None. An entry and a pointer |
| Marker in an agent's reply | Captured, a new exception | Captures nothing, as now |
| Hook behaviour | Starts a detached Orbit job from `Stop` | Writes one record |
| Scribe calling another tool | Scribe submits to Orbit | Scribe is read by Formation |
| Cancel | No window when the runner is live | Five minutes for an agent's entry |
| Speed | Starts within seconds | The cancel window plus a watch interval |
| Works with no shift open | Yes, files a `proposed` task | Waits for a seat, by recommendation |
| Agent tool surface | Adds an agent-callable transcript tool | None. The CLI gains one read flag |

The background agent is faster and costs the chat nothing. It pays for that with a
model run per item, a new job with write authority in three tools, a hook that starts
processes, and tasks written by the weakest author in the chain. Where the operator
mostly delegates during shifts, this proposal does the same job with parts that
already exist. If he delegates mostly outside shifts, the background agent's no-shift
path matters more, and the recommendation in §10 item 2 changes.

One part of that proposal is kept: the bounded `--around` transcript read. It is
useful to a receiving seat whatever delivers the item.

## 10. Open decisions

Each is the operator's and carries one recommendation.

1. **One call, or a marker in the agent's reply?** A marker saves the call and makes
   reply text an input. Recommendation: one call. Measure it, and revisit only if the
   call shows up as real delay.
2. **What happens with no shift open?** Wait for a seat, or have a deterministic
   intake file a thin `proposed` task. Recommendation: wait. A thin relayed task is
   what the 2026-11-20 ruling removed.
3. **Is there a focus mode?** Recommendation: no. The rule "hand off when asked and
   the result is not needed" does not depend on a mode.
4. **How long is the cancel window for a delegation?** Five minutes is Scribe's value
   for every agent-written action entry. Recommendation: keep it, and learn from the
   delivery times whether a live shift needs it shorter.
5. **Does a background model ever draft?** Recommendation: not now. Add one only if
   receivers report that entries arrive too thin to act on, counted from `--rejected`
   reasons.
6. **Where does the design live?** The request named the umbrella's background-agents
   folder. This proposal sits in Scribe because Scribe owns the capture. The watch is
   Formation's to design. Recommendation: keep it here and add a pointer from the
   umbrella's scope page.
7. **Is one turn on Codex acceptable for `/scribe on`?** The adapter cannot block.
   Recommendation: accept it and confirm the behaviour by observation first.

## 11. Concerns & Honest Limitations

- **It is slower than a background job.** A delegation written by an agent reaches its
  owner minutes later, not seconds.
- **It leans on Formation.** Without an open room nothing is delivered, and the watch
  that delivers is not designed yet. Formation's reader mails the seat a watch reports
  to; whether one watch can address a different seat per line was not checked.
- **The receiver can drop it.** A mail read and forgotten is caught only by the stuck
  line and the chief's digest, an hour later.
- **One call is not zero.** On a large context the extra round trip is real. The
  design bets that it is small beside the five it replaces and proposes to measure it.
- **Typed lines must be self-contained.** With no model in the path, a line that says
  "the thing above" is delivered as written. The receiver can read the transcript
  around it, but tool output is not there.
- **The Codex turn was inferred from code, not observed.**
- **Both doors are accident guards, not security boundaries.** A forged typed turn or
  a misled agent can write an entry. The harm is bounded because an entry only asks.

## Task References

- [ORB-25112] — defined action tags, pickups, the cancel window and the stuck line reused here.
- [ORB-25977] — stopped shipping `task` and `friction` as action tags.
- [ORB-35382] — authored the background-agent proposal compared in §9.
- [ORB-35539] — repairs the Antigravity hook install.
- [ORB-35568] — tracks the initiative across Scribe, Orbit and Formation.
- [ORB-35569] — listed the design questions answered here.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
