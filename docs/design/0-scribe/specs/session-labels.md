---
type: design
status: Draft
owner: codex
created_date: 2026-12-28
updated_date: 2026-12-28
summary: "Keep session labels and consent in Scribe. Give Formation sole ownership of its roster and handoff."
---

# Session labels and typed messages

This draft needs operator approval before implementation (ORB-42669).
[Section 17](../2_design.md#17-session-groups-and-seats) remains the current contract.
The original proposal (Constellation PROP-04, ORB-26936 through ORB-26938) predates
Formation's stored groups (ORB-39292). Having two rosters now makes the same
clear, replacement and close require two decisions about who held a seat.

## 1. What membership means

Keep a local group ID and one group label per member session. Joining an open
group permits Scribe to save eligible typed user messages for that membership.
Show that fact on open and join. Apply the existing provider origin, redaction,
transcript and cutoff checks. A label never switches on full recording,
assistant capture, summarization or sharing with a provider. Membership conveys
no Formation authority.

Keep lookup by stable ID, and by unique open project slug. Keep the existing
group filters. Frequency of use of `--group` in search and ask is unknown.
The current CLI directs former ask users to search. A count of saved rows
would tell us nothing about how often someone searched them.

**Cost.** A list of sessions cannot answer who was on duty. That answer needs
Formation's records, including when its roster disagrees with old Scribe data.

## 2. Commands and the one handoff

Keep `group open`, `join`, `leave`, `list`, `show` and `close`. Keep the ID,
title, kind, slug, project, opener, dates and related references. Return session
IDs, active or ended capture intervals and an optional Formation reference.
Stop creating seats, roles, replacement positions and separate closing prose.
Retire `group evidence`, summary instructions, `--summary`, `--no-summary`,
`--if-evidence`, `--as`, `--role` and `--replace` after the transition below.

For a linked group store a reference to the immutable Formation group identity
and its closing handoff record. Never infer it from a matching display name.
Show the identifier even when Formation is unavailable. Resolve it only on
explicit request in Formation. Never execute a reference, embed handoff text
or make a Scribe read call another program. If the handoff is missing, show
that the reference is pending. An authorized retry may fill an empty reference
for the same group, and must refuse a conflicting one.

**Cost.** A Scribe-only user loses seat replacement, role and roster reports,
the evidence command and new group summaries. An ordinary handoff entry
remains available. Consumers need a transition period to change scripts.

## 3. Continuation and consent boundaries

On a verified clear, transfer active capture to the single successor proved by
the provider's continuation evidence. Retain the predecessor's label for
search, freeze its cursor, and start the successor at the verified boundary.
Do this in one transaction with the audit record. Replaying that edge is a
no-op. A continuation in the same session keeps its cursor. Neither a similar
title, a reused seat nor copied history proves a continuation. An ambiguous
edge, a fork or a different existing label requires a fresh join. Do not
reactivate a displaced member when its successor leaves.

An explicit leave still erases that session's group-only messages and removes
its membership. Independent recording survives. Forget retains its existing
erasure and derived-data rules. Close ends capture for all members and keeps
the already stored history. Check the open state again when committing a
capture racing close. Only the opening session, its verified continuation or
the existing checked typed close instruction can close a group.

**Cost.** Ambiguous continuations can leave a gap. Surface it to the caller.
Never repair a gap by silently widening a capture interval.

## 4. Existing records

The task's December 28 snapshot counted 28 groups, 26 linked in purpose to
Formation. Of 6,742 saved user messages, 2,212 from 177 sessions depended on
membership alone. These figures describe that snapshot, not migration constants.
Use the [current schema](store.md) as the source of truth on each store.

1. On a write, in one versioned transaction, copy each membership with its
   original position, session, author, group ID, joined time, restart flag,
   cursor and provider checkpoints. Preserve message IDs, revisions, provenance
   and `group_only` exactly. Preserve group IDs and slug uniqueness. Preserve
   old seat chains and summaries as read-only history subject to leave and
   forget. Never fabricate a Formation link for an old group.
2. Derive current capture only for the active holder of each old seat in an
   open group. Earlier holders stay historical. Retain the original cutoff
   for restored holders. Refuse ambiguous or dangling relationships before
   committing. Do not import transcripts, replay old prompts or infer consent.
3. Compare membership keys, message IDs and provenance, cursor positions,
   checkpoint links and the complete group-filtered result sets before and
   after. Roll back on any difference. Test interruption, retry, closed and
   displaced seats, forgotten members and mixed group-only and recorded text.
   Old readers must refuse incompatible writes. Preserve existing JSON fields
   and types for compatibility, add the new view, and version changed exports.

**Cost.** History and compatibility projections occupy space and must obey
erasure rules until removed by a separately approved migration.

## 5. Work outside Formation

Keep typed `/scribe group <slug>` and the existing Codex spellings. A verified
user turn opens or joins a project group under the same slug rules. Keep
`/scribe group add <slug> <session-id>...` as the explicit way to include past
sessions. Preserve its provenance checks and all-or-nothing admission.
The typing session joins only if named. An agent prompt or a peer message
cannot supply that consent. A project group stays open until explicitly closed.

**Cost.** Users still have to close their own project groups. A forgotten open
label can continue to permit capture, so show membership and how to leave.

## 6. One lifecycle across two tools

The proposed interface extends Formation ORB-42668. That task covers join only.
Both tools must remain independently usable.

| Event | Caller and effect | Failure and retry |
| --- | --- | --- |
| Open | The colonel opens Scribe once on a verified typed instruction, then passes its returned ID to Formation via `--scribe-id`. Persist both IDs. | On retry reuse the recorded ID. If the first result was lost, reconcile by the unique opening reference before attempting another open. Without a verified link, leave capture off. |
| Join | Formation binds the caller first. Only for an explicitly linked group, invoke `scribe --provider <provider> group join <scribe-id> --author <model> --json` with the caller's provider identity. | No link means no Scribe invocation. Missing tool, uncertain identity, refusal or timeout yields a one-line result. Keep the seat. After a timeout, read membership first. Never retry an ambiguous write blindly. Retry only a confirmed missing join. The same session and group must leave cutoffs and cursors untouched. |
| Close | The colonel seals Scribe capture once as part of closing, then records the Formation handoff reference. Formation owns the handoff and final roster. | Track closure and reference delivery separately. Never report Scribe capture stopped until confirmed. If offline, warn that capture may continue, retain the pending close and retry with the original IDs. Never reopen either group. |

During transition Formation uses today's supported arguments, including the
explicit provider, seat, author and role. This is the join contract agreed
with the Formation maintainer for ORB-42668. Ship a Scribe capability for seatless
join before Formation switches to the shorter call. Until all callers switch,
accept the old invocation with a deprecation notice. Fail closed on unknown
interfaces. Remove the duplicate manual join only when Formation reports the
outcome. A Formation-only user keeps the roster, authority and handoff but gets
no Scribe message archive or search.

**Cost.** Two local stores cannot commit together. Formation needs durable
pending actions, explicit outcomes and idempotent retries. Test duplicate
calls, a crash between writes, an absent binary, an unlinked group, an old
client, a refused join and a close during an in-flight capture before rollout.
