---
title: "A receipt for each side request"
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-11
status: Draft
feature: background-delegation
doc_role: design
type: design
summary: "Proposed host controls, source verification, delayed pickup, single-pass drafting and recovery from partial delivery."
tags: [background-delegation]
related_features: [0-scribe]
---

# A receipt for each side request

Keep one optional model pass for writing. Make source verification, routing,
cancellation and recovery mechanical. The foreground waits only for local
capture. No new service needs to own the whole workflow.

## Contents

- [Three worked requests](#three-worked-requests)
- [Recording controls](#recording-controls)
- [Recognizing a request](#recognizing-a-request)
- [The local receipt](#the-local-receipt)
- [One bounded pass](#one-bounded-pass)
- [Delivering each effect](#delivering-each-effect)
- [Cancellation and recovery](#cancellation-and-recovery)
- [Trial and acceptance](#trial-and-acceptance)
- [Concerns and honest limitations](#concerns-and-honest-limitations)
- [Task References](#task-references)

## Three worked requests

All IDs and times here are illustrative.

### File a bug and tell a captain

At 10:00 the operator asks an advisor to continue reviewing the design,
file the failed recording control in the Scribe workspace and tell the
Scribe captain. The reply addresses the design. The assistant adds one
visible line describing the **two** requested effects.

```text
#scribe background: propose a Scribe bug for the recording control failure and notify the Scribe captain with its ID
```

The host verifies the source turn and saves the assistant's suggestion.
The operator sees `background-14 saved · earliest pickup 10:05 UTC · cancel with #scribe retire background-14`.
The assistant cannot claim filing succeeded. At 10:05 a local Orbit job
checks the captured permission, finds no existing bug, drafts the record
and receives task T17 in proposed state. The advisor's route allows mail
to the chief only. The worker has no right to send as the advisor. Result
on the next ordinary interaction:

```text
background-14 partial · T17 proposed · captain unsent (route denied) · review via chief
```

No message goes to the chief automatically. A newly authorized route needs
its own source. If the original instruction had asked only for notification,
there would be no T17. The worker cannot add a task for convenience.

### Report a friction during an outage

The operator explicitly marks a self-contained report.

```text
#scribe background: file a friction in Scribe about repeated prompt delays after the status switch
```

Receipt 15 is eligible immediately. The machine goes offline after Orbit
accepts the write and before the acknowledgement arrives. Scribe shows
`outcome unknown`. On recovery the consumer looks up the stable origin key
in the owning workspace. One match supplies the friction ID. Without a
reliable lookup the item waits for reconciliation. Filing again on a timer
would risk two reports. No task or mail was requested.

### Record a decision without manufacturing agreement

A reviewer suggests keeping exported files for seven days. The operator
asks to record that it was discussed. The only permissible result is an
attributed discussion note. A later explicit instruction adopting seven
days and asking to record the decision can support a separate decision
entry. Verify the exact words, speaker, source message and scope again
at write time. An unavailable transcript, ambiguous assent or a conflicting
prior decision leaves the item for review. Never supersede the prior entry
by inference. A request to draft a design change follows the existing
`design-decision` action tag and its approval path.

## Recording controls

The [prompt handler](../../../crates/scribe-core/src/app/hook/user_prompt_submit.rs)
already distinguishes a first-line control from ordinary annotations.
Preserve its precedence. On, off and status use local session control and
return the actual result. Status reads without mutation. Off stops future
capture according to existing semantics. It neither erases history nor
withdraws an explicitly requested job. None launches a pass, loads a skill
into the model or depends on a reachable Orbit host.

| Host | Verify and intercept | Evidence required before claiming zero turns |
| --- | --- | --- |
| Claude Code | UserPromptSubmit handles a typed `/scribe on`, `off` or `status` control and blocks the control prompt | Host displays the result and the next real prompt is the first model input |
| Codex | UserPromptSubmit verifies per-content user origin and exact supported `$scribe` or skill-mention control syntax, including supported slash forms | Test each spelling separately. A skill-expanded model turn fails that spelling. |
| Antigravity | PreInvocation checks the last typed USER_REQUEST against the session log and handles the control before skill expansion | Test both transcript filenames and the accepted host response. Stop alone is too late to suppress a turn. |

If the transcript has not caught up, report pending verification and apply
only after an authentic match, once. If a host cannot consume that prompt
before inference, label that path unsupported for zero-turn control.
Provide a local host command bound to the current verified session or
disable the fast path. Never simulate a typed prompt. A missing hook,
stale plugin or missing metadata is a diagnostic, never an inferred on.

The Antigravity repair in ORB-35539 covers transcript filenames and hook
response compatibility. Its completion cannot prove interception on an
installed host. Test the installed plugin and binary as a pair. The
[existing control contract](../../../skills/scribe/references/capture-controls.md)
also separates marking a pass due from running it.

## Recognizing a request

1. A typed standalone `#scribe background:` line requests the effects it
   names. Treat a conversational instruction as the source for an
   assistant's visible candidate only when a verified human turn requests
   that action. Bind the candidate to that turn. A model's restatement
   cannot widen the target, verbs, quoted text or recipients.
2. An unambiguous typed structured request can proceed within the caller's
   rights. For conversational requests, resolve explicit verbs and targets
   against a finite allowlist. When the source cannot establish the exact
   scope mechanically, retain a proposal for confirmation. No free-text
   classifier confers authority. An unsolicited tangent under `focus-on`
   stays a suggestion in the reply. Silence never authorizes it.
3. Parse only complete, standalone lines in original interactive content.
   Exclude fenced examples, quoted or pasted material, tool results,
   automation, replay, agent messages, queued Formation prompts, subagents
   and headless jobs. If the host cannot distinguish origin, decline
   automatic action. A typed marker and its assistant echo share one source.
4. Reserve the background line before ordinary annotation handoff. Leave
   unrelated markers on their current path. A background-only item causes
   no `AGENT_HANDOFF`, extra model turn or foreground tool call. A lost
   focus keyword after compaction changes conversational behavior only.

When recording is off, the proposed default accepts only an explicit
self-contained typed marker, saving that line and minimal provenance.
Never attach surrounding turns or turn recording on. If local policy
forbids even that record, refuse visibly. A session with erasure protection
cannot be revived through this feature.

## The local receipt

At the first verified prompt or Stop event, Scribe writes one structured
`background-<n>` entry in a short transaction. A user marker belongs to the
prompt path when available. Stop reconciles missed events and assistant
suggestions. A unique key covers store identity, provider, session,
human message ID and instruction ordinal. Store a content digest too.
A repeated event with identical bytes returns the same receipt. Different
bytes under that key require review. No stable anchor means no dispatch.

Keep the verified requester, emitting actor, source offsets, timestamp,
project, intended destination, requested effects and dependencies, allowed
evidence range, expiry, cancellation deadline, revision and per-effect
attempt history. Keep a distinct worker identity. Record only IDs and
error codes in audit and telemetry. Preserve existing entry migrations,
export versioning and erasure rules.

Scribe returns a visible ID and cancel instruction after commit. For an
assistant candidate, the existing five-minute agent window starts when the
receipt can be shown. If the host cannot show it, park the item until
visible. A typed instruction can be eligible immediately. A local write
failure says `not saved`. If commit acknowledgement is uncertain, check
the key before suggesting resubmission. A missing Stop cannot capture
assistant text by magic. Reconcile verified unprocessed turns at the next
hook within consent, otherwise show a gap and request a fresh instruction.

The pending entry is the durable source. A configured local Orbit consumer
may receive a best-effort wake after commit. A bounded sweep finds eligible
entries independently. No remote submit, subprocess wait or network call
sits on the prompt path. With no enabled consumer, show `saved · intake disabled`
and the oldest pending age. Never turn on a routine on the operator's behalf.

## One bounded pass

Reuse the structured entry pattern from ORB-27655 and the Orbit job
boundary from ORB-27911. Claim eligible effects by revision with an expiring
attempt ID. Never hold a Scribe transaction across model or network work.
Use a deterministic formatter for complete inputs. Otherwise permit one
small configured crew to draft a typed payload within 180 seconds. Preserve
the draft on retry. No second model assigns complexity or executes a plan.

The worker receives the instruction and, only with permission, up to six
preceding messages and 4,000 redacted characters from the same session
ending at the source. No later turn, other session, provider directory,
private tool output or arbitrary transcript query is available. If a
needed error appeared only in a tool result, request the missing excerpt.
Use local verification for exact quotations. Keep transcript paths, raw
quotes and private links out of external payloads unless expressly allowed.
If a model endpoint is outside the permitted data boundary, use the
deterministic path or stop. Validate the returned fields against the
captured intent. The model has no delivery credentials.

## Delivering each effect

Scribe owns the source and receipt. Orbit runs the job and owns task and
friction records. Formation owns room membership, permitted routes and
mail. Recheck source revision, cancellation, expiry and actual rights
immediately before each effect. Use the intersection of captured scope,
current caller permissions and the consumer's own rights. No credential
can be minted by the receipt.

| Effect | Admission | Completion evidence |
| --- | --- | --- |
| Task | Resolve configured project to exactly one registered owner host and workspace. Check for an existing record and preserve proposed status and required holds. Ambiguous near matches need review. | Read back the task ID, owner, origin key, status and holds. A pilot or approval is separate. |
| Friction | Same owner lookup, separate friction interface and origin key. No implicit fix task. | Read back the friction ID and origin. |
| Mail | Recheck the original group, room generation, sending identity, intended recipient and current route. Require a Formation-supported delegated sender or an explicitly authorized worker seat. | Store the envelope receipt. Track delivered and acknowledged separately. Never infer wake. |
| Scribe entry | Use the existing tag and authorship checks. Preserve agent attribution and verify any claimed human quote locally. | Read back entry ID, author, source and relationship to the request. |

Scribe group membership is a routing hint. A closed room, replaced seat,
wrong group or missing delegated sender leaves mail unsent. Never bind
the worker to somebody else's session, create a new seat, silently forward
or reroute to another room. If a task pointer is requested, mail depends
on the verified task ID. A separate authorized note can succeed while
mail is blocked.

The umbrella's `standards.work-intake` already routes `question`, `direction`,
`remind` and `design-decision` with project mapping and per-tag cursors.
Keep exactly one consumer per source. Reuse those routes for matching
intent and link their outcomes. Never also file a background task for
the same action. A new conversational task or friction needs an explicit
owner adapter. Reuse the direction consumer's complete lookup across
terminal and active states. A recent-open search alone misses completed
writes. A stale relay must block pickup and cancellation-sensitive writes
until the authoritative local entry can be checked.

## Cancellation and recovery

Each effect has a stable key derived from the source key, effect ordinal
and destination. Freeze its payload digest before delivery. Distinguish
the following states on the receipt.

| State | Next safe step |
| --- | --- |
| saved or waiting | Respect the deadline, dependencies and current revision. Retire prevents pickup. |
| claimed | A bounded worker can prepare. A cancellation increments the revision and invalidates the claim. |
| sending | A conditional transition won the race against cancellation. Stop later effects and reconcile this one. |
| unknown | Read from the owner by key. Never assume failure from a timeout or expired lease. |
| verified | Retain the destination ID. Skip on every retry. |
| withdrawn, failed or needs review | Show the reason and any existing effects. No automatic delivery. |

A short transaction moves a current claim to sending. Cancellation before
that commit wins. After it, report cancellation requested until the target
is reconciled. A crash there is indistinguishable from a lost response.
Prefer atomic idempotency at the destination. For Formation retry the same
sender, room, recipient, message ID and body only while still authorized.
For an owner without conditional creation or a reliable way to exclude an
in-flight write, hold an unknown result for human reconciliation even
when a lookup returns zero. Multiple matches, truncated results or a
different payload always stop. No claim of exactly-once network delivery.

Retry known temporary failures at most three times with backoff and jitter
within the request lifetime. An expired room or revoked right stops retries.
Reclaim expired preparation only, fencing stale attempts by revision.
A confirmed task plus failed mail stays partial. After an effect succeeds,
retirement cannot recall it. Show the owner's correction or withdrawal
route. Forget removes Scribe's text and derived packets under its erasure
policy. Cancel outstanding work first, suppress replay through the existing
erasure boundary and disclose independent remote copies. No new remote
deletion is implied.

Roll up to done only when every requested effect is verified. Surface
partial, failed, overdue and uncertain items in local status and the next
brief, with one concise line and a route to detail. Mirror recoverable
consumer failures to Orbit attention when configured. Show local failure
even if Orbit is down. Deduplicate notices by receipt revision. Ordinary
completion never resumes a chat.

## Trial and acceptance

Start disabled. Replay synthetic provider fixtures into isolated stores
and fake destinations. Compare a capture-only trial with manually labeled
intent before allowing a single write. Then enable one destination at a
time with an owner-approved policy. Stop new admissions and consumers on
rollback, retain receipts and reconcile sending effects before resuming.
Leave existing annotations, action consumers and session controls usable.

- **Host proof.** For each supported host and spelling, exercise on, status
  and off in a disposable interactive session. Verify session identity,
  stored state, genuine lifecycle events and model invocation counts.
  Include delayed transcripts, stale plugins, transcript variants, repeated
  Stop and queued non-human prompts. Require zero control inference and
  zero false success. Fixture success alone cannot certify a live host.
- **Integrity.** Replay prompt plus Stop, race two consumers, crash before
  and after each write, lose acknowledgements, close the room, change the
  route, revoke access, retire during preparation and erase during outage.
  Include fabricated quotes, pasted markers and a recording-off session.
  Require zero unauthorized effects, duplicated results, leaked context
  or silent losses. Every accepted effect must reconcile to one destination
  ID or a visible non-success state.
- **Interactive cost.** Pair at least 30 matched prompts per host and mode
  with inline bookkeeping and a main-question-only baseline. Randomize
  order and record cold starts separately. Measure submit to first useful
  answer, submit to next usable prompt, local hook duration, foreground
  calls and tokens, background spend including retries, queue delay and
  time from eligibility to verified outcome. Report median and p95 per
  host, including failures. Compare with the same model and context size.
- **Proposed gate.** No extra foreground tool call or model turn for a
  side request. Target p95 added hook time below 100 ms and lower median
  time to useful answer than inline work. Report missed captures over all
  labeled requests, false captures over negative examples, duplicate
  effects over requested effects, cancellations honored, unknown outcomes
  and oldest unresolved age. Count unobserved outcomes separately. Freeze
  a destination on the first safety violation. These are targets, with
  no performance claim from the design.

## Concerns and honest limitations

The five-minute wait makes agent-originated routing unsuitable for urgent
incidents. Keep those inline. A narrow evidence window can produce weaker
tickets. A sleeping workstation can delay every local action. No local
journal can force another system to support idempotency or delegated mail.

**Choices for the owner**

1. Permit self-contained typed requests while recording is off? Recommend
   explicit markers only, with no surrounding conversation.
2. Accept a new delegated Formation sender? Recommend starting with
   visible unsent drafts wherever the current route cannot authenticate.
3. Allow a wider evidence window or autonomous agent suggestions? Recommend
   neither until missed requests and unusable drafts have been measured.
4. Which expiry and retention limits should apply? Start with room close
   for shift work and a proposed 24-hour delivery limit elsewhere. Keep
   receipt retention under the existing erasure policy pending review.

## Task References

- [ORB-27655] introduced structured entries.
- [ORB-27911] moved model work into Orbit jobs.
- [ORB-35539] repaired the Antigravity hook wire contract.
- [ORB-35569] requests this design under the cross-workspace initiative.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
