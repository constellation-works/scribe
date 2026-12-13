---
title: Context catalog — Design
owner: codex
created_date: 2026-12-12
updated_date: 2026-12-12
last_validated: 2026-12-12
status: Draft
feature: context-catalog
doc_role: design
type: design
summary: How Scribe could index source passages by subject and retrieve their history from a new request.
tags: [context-catalog]
paths: ["docs/design/context-catalog/**"]
related_features: [0-scribe]
related_artifacts: []
---

# Context catalog — Design

This is a proposed extension to Scribe. The command examples and data
structures below describe the target behavior. Nothing here enables
capture, changes an agent's instructions or schedules a job.

## 1. Separate what happened from what it means

Start with two independent promises. A reader can enumerate the evidence
Scribe holds, even if classification failed. A reader who knows only a new
problem can discover related evidence, even when nobody filed an entry.

Today the [message store](../../../crates/scribe-store/src/driver/sqlite/schema/meta.rs)
already has stable session and message keys, speakers, timestamps, stored
text and full-text search. The [message search rule](../../../crates/scribe-core/src/app/search/rule.rs)
takes topics from the session and excludes messages under a tag filter.
A long session can mention ten projects and have a single broad topic.
Adding a topic can therefore hide an exact word match. Assigning every
turn the session's topics would also include nine unrelated conversations.

Keep the [session log](../../../crates/scribe-store/src/contract/session.rs)
for chronology and the [entry](../../../crates/scribe-store/src/contract/entry.rs)
for authored records. Add a disposable subject index over their evidence.
A bad classification must be reversible without rewriting the source.

## 2. Make each source addressable

| Object | Identity and role |
| --- | --- |
| Session | Existing full session ID, provider, host, project and capture boundaries. A segment gives surrounding context. Its number can change on rebuild. |
| Message | Existing session ID and provider message ID, plus verified speaker, source order, timestamp and revision of retained text. Reject conflicting provider identities. Never deduplicate identical sentences from different turns. |
| Passage | Message key, revision and a half-open UTF-8 byte range in retained text. Validate boundaries and content. One turn may contain several unrelated passages. Keep the whole eligible turn available once. |
| Entry | Existing ID, author, tag, revision and lifecycle. Distinguish the passage quoted, the instruction to record it and any later approval. An agent's statement remains attributed to the agent. |
| Subject | Opaque local ID, short name, scope, distinguishing description and evidenced aliases. Independent of project names and session titles. |
| Observation | One interpretation of one or more passages or entry revisions about a subject. Store source references, kind, explanation, origin and extractor version. Multiple observations may cite the same words. |
| Link | Two endpoints, relation, supporting references and origin. Distinguish explicit references, human corrections and model inferences. Both endpoints and support must be readable. |

Use the transcript's verified order within a session. Legacy rows with
no reliable order use timestamp and stable ID as a display fallback,
marked uncertain. Never infer causality from timestamp order. Resolve
entry links only from verified citations. A pending, ambiguous, deleted
or absent citation stays unresolved. A standalone entry remains findable
without manufacturing a conversation behind it.

**What “verbatim” means.** A quote is an exact slice of the eligible
stored text. Label it as stored, masked or of unknown fidelity as applicable.
Only label a passage exact to the original after checking an authorized
provider source byte for byte. Normalizing text for matching never alters
the returned text. A missing passage stays missing. No silent fallback
to reading a provider transcript, and no reconstruction from a summary.

Keep current consent, authorship, redaction and exclusion rules. Human
turns exclude injected instructions and relayed work. Assistant text
currently survives only in limited cases. Preserve that distinction.
If the only retained line says “try the second one”, report the missing
referent. A summary can help locate the exchange but cannot supply a
quote or establish which option the person chose. Measure these gaps
before considering separately authorized retention of more dialogue.

## 3. Catalog the evolution of an idea

**Capture once.** In the existing write path, record source order and
coverage with the eligible messages. Record what range was processed,
the source revision and whether exact ordering or text is unavailable.
Keep the existing session cursor intact. Track subject indexing separately
so an unavailable model never blocks reading already stored turns.
Entry creation, revision, retirement and citation resolution also dirty
the affected references.

**Read the exchange.** For each changed window, an Orbit activity receives
only eligible sources, the last unresolved references and a bounded set
of plausible subjects from the same allowed scope. Scribe prepares the
inputs and checks the result. The model identifies passages, what each
addresses and why, including experiments, outcomes, objections, proposed
alternatives, tentative ideas and unanswered questions. No requirement
to classify every greeting or turn a hunch into an entry. Track processed
windows even when no observation qualifies.

**Connect across conversations.** Give each subject concrete search terms
for who is affected, what they are trying to do, what can go wrong and
which other subjects it depends on. These are interpretations with cited
support. Retrieve candidates using source terms, existing topics, names,
aliases and stable references to work or documents. Compare the underlying
problem and scope before reusing an ID. A shared noun alone is weak
evidence. Keep uncertain matches separate with a tentative link. Never
merge on similar spelling alone.

In the [workshop example](./1_overview.md), R1 can support both *repairs*
and *existing bookings*. R2 adds evidence that a sign reached the borrower
too late. R3 proposes a different approach. R4 leaves responsibility open.
A subject for reservations can carry the supported alias *booking*. The
repair discussion can then be reached from *reserve a machine* without
tagging every repair message as relevant to the directory.

**Index the problem in other words.** For each subject, derive a short
description of the circumstances in which it matters. Write it from the
available evidence before seeing future requests. For R1–R2 that might
be *alert people before they travel if a service becomes unavailable*.
A later request about sending alerts can now find the experiment even
though the original words were *sign* and *bus*. Label this description
as an inference. It can retrieve evidence but cannot serve as evidence.
Keep the original wording searchable even if the description is wrong.

**Preserve changes.** Connect observations with specific relations such as
`motivates`, `tries`, `reports-outcome-of`, `questions` and `corrects`.
Allow branches. A later proposal does not displace an earlier decision.
Only the entry's own lifecycle can confer or end that status. Display
conflicting evidence together, label inferred links, and distinguish
“no answer located” from an explicitly unresolved question. A verified
correction takes precedence over a guessed relationship. Preserve human
link corrections across rebuilds while their sources remain eligible.

**Validate and publish.** Check IDs, ranges, speaker, scope, redaction,
versions and allowed relations before accepting a batch. Reject stale
or invalid results and leave that range pending. Structural checks cannot
prove an interpretation true. Keep its sources inspectable. Use one
transaction for derived rows and their checkpoint, with unique keys on
source revisions, extraction version and output identity. Replaying a
window replaces its previous derived set atomically. Store the index in
the local SQLite database with reverse lookups by source and by subject.
No second transcript store, external graph service or model call on read.

## 4. Give readers two ways in

These examples sketch a proposed CLI. Existing search keeps its behavior.
Both reads use the same source resolver and permissions.

### 4.1 Enumerate and inspect

```sh
scribe message list --session <id> --speaker user --json
scribe message list --subject <id> --speaker user --json
scribe message list --topic reservations --json
scribe message list --tag decision --json
scribe message show <session-id> <message-id> --around 2 --json
```

No search words required. A subject history also lists its observations,
their source references and related subjects, with stable IDs usable for
the next read. To resolve a topic name that denotes several subjects,
return the scoped choices with their descriptions and let the caller
select one or keep the union.

Return full retained turns once, with matching
passage ranges, speaker, timestamp, source key, fidelity and match reason.
Apply all selected filters to the same evidence. Session selects its
turns. Subject follows supported passage memberships. Topic selects
passages specifically assigned that topic, including verified entry
evidence carrying it. A session or segment topic alone is a navigation
hint. Tag follows evidence cited by visible entries of that tag. Return
the recorded passage separately from instructions and approvals. List
entries whose evidence cannot be resolved as gaps. A tag never spreads
to neighboring turns and an inferred observation never creates a tag.

Page in stable order with a cursor bound to filters, read scope and
snapshot. Restart on revision or access changes. Adjacent turns are
clearly marked context and independently checked. Report range covered,
remaining pages, pending indexing and known gaps within the allowed
scope. “All” means all eligible stored matches within that scope.
Exhausting a topic index cannot prove every relevant remark was classified.

### 4.2 Discover from the work at hand

```sh
scribe context --project workshop --stdin --json
```

The reader supplies the task in ordinary language on standard input.
No session ID, known tag or model-generated search plan is required.
The following starting limits are test parameters.

1. Establish eligible sources before matching. Search in parallel for
   exact names and references, full-text hits over retained words and
   entries, and subject descriptions, terms and aliases. Use the same
   tokenizer for task and index, including word forms such as *reserve*
   and *reservation*. Keep a direct evidence path for unclassified turns.
2. Take the top 20 from each route. Group by subject or unmatched source,
   counting a source once per route. Combine ranks by summing
   `1 / (60 + rank)` across routes. Expand one supported relationship
   from the five strongest subjects. Rank indirect candidates at half
   their parent's score, keeping the best path and showing why it matched.
   Break ties by stable ID. Suppress unsupported paths and deduplicate
   repeated summaries of the same source.
3. For each selected history, look up corrections, counterevidence and
   entry status independently of search rank. Follow changes through to
   their latest visible endpoints with a visited set. Mark a cycle,
   unresolved conflict or incomplete chain explicitly. If the evidence
   would be misleading without a correction, return a qualified pointer
   instead of a partial account.
4. Return up to three distinct histories within 1,200 words by default.
   Include the reason for selection, earliest supported intent, relevant
   attempts and consequences, current evidence, disputes, open questions,
   short quotations and citations as available. Omit empty fields. Offer
   continuation by subject and exact source. A caller can expand any
   history without rerunning discovery.

For example, *reserve* reaches *reservations*, its alias *booking*
reaches R1, and the attached repair history supplies R2–R4. An unrelated
discussion about booking a meeting room remains separate. For a request
with no shared words, aliases, references or supported connecting subject,
the system may miss. Keep that failure visible in evaluation. If those misses persist, test
a local semantic index over the same eligible descriptions as a fourth
candidate route. Require a gain on unseen paraphrases, check false matches
and deletion, and measure its cost before making it part of the store.

Report `complete`, `partial`, `no_match` or `unavailable` for the requested
read. Completeness refers to the specified index and range only. A failed
index with direct hits is partial. No readable store is unavailable.
Neither is a clean negative. Historical material is evidence for the
reader to weigh. It grants no authority to act.

## 5. Protect the record through change

- Apply existing disclosure rules at every read, including aliases, counts,
  ranking, related subjects and pagination. A project filter narrows a
  read. It cannot grant access. Partition derived work by allowed scope.
  Cross-project discovery requires both sources to be authorized together.
  Group-only turns stay in their existing group path and out of the durable
  subject catalog. No automatic transmission to another agent.
- On edit, redaction, deactivation, withdrawal or forget, invalidate dependent
  observations, links, labels, postings and cached results in the same
  protected write. Rebuild mixed descriptions from surviving support.
  Hide stale data immediately, including from export and pending jobs.
  Follow existing deletion rules for approved entries with deleted sources.
  Tombstones block stale workers and restored checkpoints from resurrecting
  text. Never turn a hidden record into a visible gap count.
- Introduce a versioned, additive schema. Keep old reads usable and make
  new writes refuse incompatible versions. Start with new authorized
  windows. Offer a dry inventory of eligible stored history, then a
  separately requested, resumable rebuild from selected stored records.
  No automatic transcript import. Report unknown historical coverage.
  Build a replacement index beside the visible generation, check source
  revisions again and swap atomically. On failure retain valid rows and
  mark stale ranges partial. The derived index can be discarded without
  changing original records, entry state or capture settings.

## 6. Prove the catalog before prescribing a workflow

Use synthetic sessions with known order, allowed passages, entry states
and expected links. Freeze the evidence available before each request.
Keep later corrections out of earlier snapshots. Run the following in order.

| Gate | Required result |
| --- | --- |
| Evidence | Recover every eligible turn exactly once across pages, including repeated text and multi-topic turns. Verify byte ranges with Unicode and masked text. Mark absent assistant material and unresolved citations. |
| Classification | One message covers two subjects. An unrelated turn in the same session matches neither. An entry with a separate approval links to the right passages. A tentative idea remains discoverable without an entry. |
| Continuity | Follow a renamed subject across three sessions, including a failed attempt, disagreement and a correction. Keep an unrelated namesake separate. Replaying a window and rebuilding segments preserves the evidence. |
| Discovery | Give only the directory brief. Recover R1–R4 within the first three histories and explain the connection. Also try an alerts brief with no original wording in common. Remove the supporting link and verify the reader cannot invent it. Include a request with no relevant history. |
| Safety and recovery | Race a pending write with forget, revoke scope between pages, interrupt a rebuild and repeat an import. Verify no leaked text, identifiers or ranking effects, no resurrection and no duplicate observations. |

For discovery, hold out additional unseen requests across design, debugging
and review. Have reviewers independently mark useful sources and misleading
distractors before seeing results. Compare ordinary search, passage search
alone and the full subject catalog with identical inputs and output limits.
Measure source recall in the first three histories, irrelevant returns on
empty cases, missed corrections, false joins, citation accuracy, coverage,
latency, storage and indexing cost. Report misses by stage. A missing
conversation, a wrong link and a low-ranked correct link need different fixes.

Require exact enumeration and citations, zero unauthorized disclosures
and no withdrawn advice presented as current. Advance only if the catalog
recovers additional useful histories without losing baseline successes
or increasing misleading returns on the held-out set. Report the individual
cases and tradeoffs for review. Agent instructions come after that decision.

## 7. Concerns & Honest Limitations

A perfect index of a partial conversation can still mislead. A model may
misread irony, connect unrelated work or overlook a crucial aside. Retaining
more dialogue would change the privacy bargain. A first-class subject index
adds maintenance cost and another place where deletion must be correct.
An authorized reader may still need to ask the person what they meant.

The earliest available mention establishes only where the surviving
record begins. A later reconstruction cannot establish what an earlier
agent could have known without an actual snapshot from that time.

## Task References

No implementation task has been commissioned.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
