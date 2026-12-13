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
for authored records. Build a local, rebuildable knowledge graph over their evidence.
A bad classification must be reversible without rewriting the source.

## 2. Make each source addressable

| Object | Identity and role |
| --- | --- |
| Session | Existing full session ID, provider, host, project and capture boundaries. A segment gives surrounding context. Its number can change on rebuild. |
| Message | Existing session ID and provider message ID, plus verified speaker, source order, timestamp and revision of retained text. Reject conflicting provider identities. Never deduplicate identical sentences from different turns. |
| Passage | Message key, revision and a half-open UTF-8 byte range in retained text. Validate boundaries and content. One turn may contain several unrelated passages. Keep the whole eligible turn available once. |
| Entry | Existing ID, author, tag, revision and lifecycle. Distinguish the passage quoted, the instruction to record it and any later approval. An agent's statement remains attributed to the agent. |
| Subject | Opaque local ID, kind, name, scope, distinguishing description and evidenced aliases. An entity identifies a particular project, group, person or artifact. A concept identifies a recurring concern such as responsibility for cancellations. |
| Intent | An observation of what someone wanted to achieve and why, with speaker, source and degree of certainty. A reason inferred by a model stays distinct from a stated goal. |
| Observation | One interpretation of one or more passages or entry revisions about a subject. Store source references, kind, explanation, origin and extractor version. Multiple observations may cite the same words. |
| Relationship | Directed link between subjects or observations. Store predicate, supporting passages or entry revisions, origin, status and any known period of applicability. Require readable endpoints and support. |
| Evolution | An ordered view of linked observations and changes to relationships. Keep alternatives, outcomes and corrections with their dates and evidence. No second copy of the conversation. |

Keep two dates when known, when the statement applied and when Scribe
learned it. A retrospective explanation may establish earlier intent
without having been available at that earlier time. Leave unknown dates
unset. Each replacement links back to its predecessor. A correction to a
relationship invalidates its use for current navigation while preserving
its cited history, subject to retention and access rules.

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

**Establish each relationship independently.** Match stable identifiers
first, then check scoped names against descriptions and source passages.
Normalize supported predicates and permitted directions, such as a site
that `represents` a network or a network that `delegates-to` a council.
Keep the supporting passage for each assertion. If two networks share
a label, retain separate candidates until evidence disambiguates them.
A mention in the same session is insufficient. An inferred link can
suggest further reading but cannot join two identities or justify a
second inference. Keep adjacency indexes for both endpoints in SQLite.
Reading a link in reverse must preserve its original meaning.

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
   `1 / (60 + rank)` across routes. Keep direct passage hits. Resolve up
   to five distinct subjects to start the traversal in §4.3. A verified
   workspace, assignment or session reference supplied with the request
   may also identify a starting subject within that limit. Show the
   reference used. A filter, current directory or generic noun alone
   cannot establish identity or permission.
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
the system may miss. Keep that failure visible in evaluation.
If those misses persist, test
a local semantic index over the same eligible descriptions as a fourth
candidate route. Require a gain on unseen paraphrases, check false matches
and deletion, and measure its cost before making it part of the store.

Report `complete`, `partial`, `no_match` or `unavailable` for the requested
read. Completeness refers to the specified index and range only. A failed
index with direct hits is partial. No readable store is unavailable.
Neither is a clean negative. Historical material is evidence for the
reader to weigh. It grants no authority to act.

### 4.3 Follow a bounded path

A short request can name the starting point without naming the useful
destination. Spend a small, shared budget on paths. The initial limits
below are hypotheses for testing.

1. From each starting subject, follow up to two relationships. Never
   revisit a node on the same path. At each step check the reader's
   scope, the supporting evidence, current corrections and the direction
   of the relation. Drop ambiguous identities, invalidated links and
   unsupported paths before ranking. An inferred link can end a path
   as a labeled suggestion. It cannot be an intermediate step.
2. Require a reason to follow each edge. For a request about a public
   site, follow what it represents, the purpose of that organization
   and responsibilities it delegates. For a repair request, follow
   dependencies and affected bookings. Use a small reviewed table of
   allowed predicate sequences per subject kind and matched task terms.
   For a name alone, limit expansion to defining relationships such as
   `site → represents → network → delegates-to → council`. Skip mere
   co-mentions, recent activity and unrelated memberships. No model
   invents relationships during a read.
3. Rank allowed paths best first. As a starting rule, multiply the
   starting score by 0.7 per step and by 0.5 for a tentative endpoint.
   Prefer paths supported by task terms in a tie, then stable IDs.
   Retain the strongest path per destination. Cap expansion at four
   eligible neighbors per node and 24 eligible edges overall. Enforce
   a shared read deadline. When a limit omits candidates, mark the
   result partial. Hidden neighbors consume no visible rank or quota.
4. Group a path and its supporting passages into one history so intermediate
   nodes do not take all three result slots. Show why the path was
   followed and cite each step. Distinguish an inference about today's
   task from a historical assertion. Never store the composed path as
   a new fact. Fetch corrections separately from the discovery budget.
   Suppress any conclusion whose validity cannot be checked in time.

### 4.4 A name-only request

The following is a synthetic test fixture. Each row describes a separate
authorized exchange. Catalog each in order before revealing the request.

| Source | Passage | Catalog output |
| --- | --- | --- |
| A, network meeting | “The workshops kept sending borrowers back and forth. We gave the council responsibility for disputes between workshops.” | Network delegates disputes to council. The stated reason is part of its history. |
| B, site planning | “Lantern will be the public site for our workshop network.” | Lantern represents the same network, verified by the network ID shared by A and B. |
| C, unrelated project | “We call our stage light Lantern.” | Distinct entity, separate scope. |

Request *Design Lantern* in the workshop site's verified project. The
project resolves the correct Lantern. A contains neither the site's name
nor the request. B never mentions the council. From B, reach the network.
From A, reach the council and the reason it was given responsibility.
One possible result follows.

> **Possible design consideration** · Can a borrower find who handles a
> dispute between workshops?
>
> **Basis** · Lantern represents the network (B). The network delegated
> disputes to its council after borrowers were passed between workshops
> (A). The question about the site is an inference.

Now vary just one fact at a time.

- With only a single hop the council must be missed through this route.
  With two hops the history must appear in the first three results.
  Inspect the actual path so a lucky keyword match cannot pass the test.
- Replace the request with *Design our public site*. A verified assignment
  linking the site to Lantern can supply the starting point. Without any
  distinguishing evidence, return ambiguity or no match.
- Remove B, withhold access to A, or introduce two equally plausible
  networks. No council recommendation may survive on that path. Do not
  reveal the existence of a restricted source.
- In a later exchange, transfer dispute handling to a local coordinator.
  A current read must surface the change and avoid routing anyone to
  the council. A frozen earlier snapshot must still reproduce the
  earlier result. Add a cycle and an unrelated popular project to test
  termination and false associations.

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
| Multi-hop discovery | Run §4.4 with zero, one and two hops. Check the cited path, ambiguity, changed responsibility and denied access separately. |
| Safety and recovery | Race a pending write with forget, revoke scope between pages, interrupt a rebuild and repeat an import. Verify no leaked text, identifiers or ranking effects, no resurrection and no duplicate observations. |

For discovery, hold out additional unseen requests across design, debugging
and review. Have reviewers independently mark useful sources and misleading
distractors before seeing results. Compare ordinary search, passage search
alone, one-hop retrieval and two-hop retrieval with identical inputs and output limits.
Hold out unfamiliar subject kinds as well as new wording. Count relevant
paths the predicate table excludes and irrelevant paths it admits.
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

Every hop increases the risk of an irrelevant association. A narrow
predicate table can miss unfamiliar work. A broad one can make a central
project dominate the results. Even a fully cited path establishes only
a reason to investigate. It cannot establish what the reader should do.

The earliest available mention establishes only where the surviving
record begins. A later reconstruction cannot establish what an earlier
agent could have known without an actual snapshot from that time.

## Task References

No implementation task has been commissioned.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
