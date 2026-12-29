---
type: design
status: Draft
owner: codex
created_date: 2026-12-28
updated_date: 2026-12-29
summary: "Keep session labels and consent in Scribe while Formation owns its roster and handoff."
---

# Session labels and typed messages

The operator approved building this design on 2026-12-28 (ORB-42669). It lands in
parts, and [section 17](../2_design.md#17-session-groups-and-seats) describes what
has shipped.
The original proposal (Constellation PROP-04, ORB-26936 through ORB-26938) predates
Formation's stored groups (ORB-39292). Having two rosters now makes the same
clear, replacement and close require two decisions about who held a seat.

**Contents**

- [1. What membership means](#1-what-membership-means)
- [2. Commands and the one handoff](#2-commands-and-the-one-handoff)
- [3. Continuation and consent boundaries](#3-continuation-and-consent-boundaries)
- [4. Existing records](#4-existing-records)
- [5. Work outside Formation](#5-work-outside-formation)
- [6. One lifecycle across two tools](#6-one-lifecycle-across-two-tools)

## 1. What membership means

Keep a local group ID and one group label per member session. Joining an open
group permits Scribe to save eligible typed user messages for that membership.
Show that fact on open and join. Apply the existing provider origin, redaction,
transcript and cutoff checks. A label never switches on full recording,
assistant capture, summarization or sharing with a provider. Membership conveys
no Formation authority.

Keep lookup by stable ID, and by unique open project slug. Keep the existing
group filters. Formation's records guide directs seats to `scribe search --group`
and `scribe ask --group`. How often people use those filters is unknown.
Running the removed `scribe ask` command returns clap's generic
`unrecognized subcommand 'ask'` error and exits 2; it has no redirect. Only
the hidden `scribe context` command directs callers to `scribe search`. A
count of saved rows would tell us nothing about how often someone searched
them.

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
or make a Scribe read call another program. For an already closed group with no
reference, only the opening session, its verified continuation or a caller with
a verified typed close instruction naming the group may supply the missing
reference. Check the same immutable IDs. Reject a conflicting reference. A
Formation rank grants no permission in Scribe.

Scribe stores no link before the close. Formation keeps one frozen handoff per
closed group, so the pair is that group's ID and its final revision, written
`<group>@<revision>`. The linked close, or the later supply, stores both parts
together:

```sh
scribe group close g-12 --formation-handoff g-12@7
```

Scribe checks two things and calls nothing: the reference is well formed, and
its group is this one, since a linked Formation group is opened under the
Scribe group's own ID. Neither check shows that Formation closed anything: the
stored pair is the closer's statement. Take the revision from the result of a
successful `formation group close`, never the suspended or draft revision passed
to it. The linked close takes no summary option and writes no summary. A group that was
never given a reference shows none, and nothing marks it as pending. The
standalone close keeps its summary options until they are retired.

**Cost.** A Scribe-only user loses seat replacement, role and roster reports,
the evidence command and new group summaries. An ordinary handoff entry
remains available. List and show lose the per-seat `newest_handoff`. The
SessionStart note that named the held seat and suggested `scribe group join`
also goes away. Formation's unnamed `mail join` reads `items[].seats[].name`
and `.transcripts` from `group list --json`. Return `"seats": []` for new
seatless groups. Omitting the key would signal that Scribe is unavailable.
This preserves the response shape but cannot infer a new seat from a label.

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

**Changes that need approval.** Today only the current holder of a seat gets
group capture. Under labels, handing a seat to a different chat would leave
the former holder eligible for typed-message capture until it leaves or the
group closes. Disclose this wider scope before joining and require approval
before adopting it. Never expand past memberships during migration. A new
colonel chat taking the opener's seat would also lose the right to close by
succession alone. Without a verified continuation it needs the operator's typed
close instruction naming the group. Scribe records a verified clear with the
membership it creates. Older builds recorded a clear and a replacement alike,
so a chain they made proves no continuation, and its newest session needs the
typed instruction too. Report gaps from ambiguous continuations
and never silently widen capture to fill one.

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
Keep typed `/scribe group move` with its atomic transfer of history and cursor,
`/scribe group remove` with leave's erasure rules, and `/scribe session update`
for project and title changes. For group add, the typing session joins only
if named. An agent prompt or a peer message
cannot supply that consent. A project group stays open until explicitly closed.

**Cost.** Users still have to close their own project groups. A forgotten open
label can continue to permit capture, so show membership and how to leave.

## 6. One lifecycle across two tools

The proposed interface extends Formation ORB-42668. That task covers join only.
Both tools must remain independently usable.

| Event | Who invokes Scribe | Outcome |
| --- | --- | --- |
| Open | The colonel manually runs `scribe group open` once on a verified typed instruction, then passes the returned ID to Formation with `--scribe-id`. | If the result is lost, the colonel checks the existing group before another open. Without a verified link, Formation makes no Scribe call. |
| Join | After a successful binding and only with an explicit link, Formation invokes `scribe --provider <provider> group join <scribe-id> --author <model> --json` as the caller, once. | Report one line and keep the seat even on refusal, a missing tool, uncertain identity or timeout. No automatic retry. A later explicit join of the same session and group leaves cutoffs and cursors intact. |
| Close | The colonel closes Formation first and takes the final revision a successful close returns. The colonel then manually runs one `scribe group close <id> --formation-handoff <id>@<revision>`, which ends capture and stores that reference in one transaction. A colonel in a new chat that no verified clear connects to the opener adds `--quote` with the operator's typed line naming the group. | If unconfirmed, warn that capture may continue. The colonel checks Scribe before repeating the same close with the same IDs and Scribe authorization. Never reopen either group. |

During transition Formation uses today's supported arguments, including the
explicit provider, seat, author and role. This is the join contract agreed
with the Formation maintainer for ORB-42668. Ship a Scribe capability for seatless
join before Formation switches to the shorter call. Until all callers switch,
accept the old invocation with a deprecation notice. Fail closed on unknown
interfaces. Remove the duplicate manual join only when Formation reports the
outcome. A Formation-only user keeps the roster, authority and handoff but gets
no Scribe message archive or search.

**Cost.** Two local stores cannot commit together. The colonel must verify
both outcomes by hand. Formation has no pending Scribe action queue. Test
duplicate calls, a crash between writes, an absent binary, an unlinked group,
an old client, a refused join and a close during an in-flight capture before
rollout.
