---
title: Context catalog — Design
owner: codex
created_date: 2026-12-12
updated_date: 2026-12-23
last_validated: 2026-12-13
status: Deprecated
stage: shipped
next: Removed in 0.9.0; the design history stays archived.
feature: context-catalog
doc_role: design
type: design
summary: How Scribe could link sources by rule, interpret them with cited and dated assertions, and return one hop of history from a new request.
tags: [context-catalog]
paths: ["docs/design/_archived/context-catalog/**"]
related_features: [0-scribe]
related_artifacts: []
---

# Context catalog — Design

The command examples and derived catalog layers describe the target
behavior. Stage 1A provides the message store. Stage 1B implements
inspection, record-only discovery and dry inventory. Capture, agent
instructions and scheduling remain subject to the evaluation gates in §6.

Two reviews of the first draft changed its shape. The catalog is now
three layers, each useful without the next. A read returns one hop and
lets the caller choose the second. Every relationship is shown as of a
date instead of as current.

**Contents**

- [1. Separate what happened from what it means](#1-separate-what-happened-from-what-it-means)
- [2. Make each source addressable](#2-make-each-source-addressable)
- [3. Catalog in three layers](#3-catalog-in-three-layers)
- [4. Give readers two ways in](#4-give-readers-two-ways-in)
- [5. Protect the record through change](#5-protect-the-record-through-change)
- [6. Prove each layer before building the next](#6-prove-each-layer-before-building-the-next)
- [7. Concerns & Honest Limitations](#7-concerns--honest-limitations)
- [Task References](#task-references)

## 1. Separate what happened from what it means

Start with two independent promises. A reader can enumerate the evidence
Scribe holds, even if classification failed. A reader who knows only a
new problem can discover related evidence, even when nobody filed an
entry.

Today the [message
store](../../../../crates/scribe-store/src/driver/sqlite/schema/message.rs)
already has stable session and message keys, speakers, timestamps,
stored text and full-text search. The [message search
rule](../../../../crates/scribe-core/src/app/search/rule.rs) takes topics
from the session and excludes messages under a tag filter. A long
session can mention ten projects and have a single broad topic. Adding a
topic can therefore hide an exact word match. Assigning every turn the
session's topics would also include nine unrelated conversations.

Keep the [session
log](../../../../crates/scribe-store/src/contract/session.rs) for
chronology and the
[entry](../../../../crates/scribe-store/src/contract/entry.rs) for authored
records. Build three derived layers over their evidence. A bad
classification must be reversible without rewriting the source.

| Layer | Built by | What it adds | Needs a model |
| --- | --- | --- | --- |
| Record | Existing capture | Every eligible turn, enumerable and quotable | No |
| Anchors | Fixed rules | Links between sources that carry the same stable reference | No |
| Interpretation | A cataloging job | Subjects, observations and assertions, each cited and tentative until verified | At catalog time only |

A lower layer never waits on a higher one. Reads work with whichever
layers exist and say which they used. The interpretation layer is
withdrawn after the [measured result](#measured-result-2026-12-21) in §6.
It is not built. The text about it below records the approved design.

## 2. Make each source addressable

| Object | Identity and role |
| --- | --- |
| Session | Existing full session ID, provider, host, project and capture boundaries. A segment gives surrounding context. Its number can change on rebuild. |
| Message | Existing session ID and provider message ID, plus verified speaker, source order, timestamp and revision of retained text. Reject conflicting provider identities. Never deduplicate identical sentences from different turns. |
| Passage | Message key, revision and a half-open UTF-8 byte range in retained text. Validate boundaries and content. One turn may contain several unrelated passages. Keep the whole eligible turn available once. |
| Entry | Existing ID, author, tag, revision and lifecycle. Distinguish the passage quoted, the instruction to record it and any later approval. An agent's statement remains attributed to the agent. |
| Anchor | A stable reference found in a passage by a fixed rule, such as an entry ID, a task or pull request identifier, a repository, a file path or a URL. Kind, normalized value, scope and the passage that carries it. |
| Subject | Kind, name, scope, distinguishing description and evidenced aliases. An entity identifies a particular project, group, person or artifact. A concept identifies a recurring concern such as responsibility for cancellations. Its identity status is anchored, confirmed or tentative (§2.1). |
| Intent | An observation of what someone wanted to achieve and why, with speaker, source and degree of certainty. A reason inferred by a model stays distinct from a stated goal. |
| Observation | One interpretation of one or more passages or entry revisions about a subject. Store source references, kind, explanation, origin and extractor version. Multiple observations may cite the same words. |
| Assertion | A statement that a subject's slot holds a value, such as *disputes between workshops are handled by the council*. Store subject, slot, value, lifecycle state, supporting passages or entry revisions, origin and the date it applied. It replaces the bare relationship of the first draft (§3.4). |
| Evolution | An ordered view of linked observations and changes to assertions. Keep alternatives, outcomes and corrections with their dates and evidence. No second copy of the conversation. |

Keep two dates when known, when the statement applied and when Scribe
learned it. A retrospective explanation may establish earlier intent
without having been available at that earlier time. Leave unknown dates
unset. Each replacement links back to its predecessor.

Use the transcript's verified order within a session. Legacy rows with
no reliable order use timestamp and stable ID as a display fallback,
marked uncertain. Never infer causality from timestamp order. Resolve
entry links only from verified citations. A pending, ambiguous, deleted
or absent citation stays unresolved. A standalone entry remains findable
without manufacturing a conversation behind it.

### 2.1 When two mentions are the same thing

Conversation rarely carries an identifier for a concept or an informal
group. One exchange says *the workshops*. Another says *our workshop
network*. Deciding that they are one thing is the hardest step in the
catalog, so the design states exactly what can settle it.

| Status | Established by | What it permits |
| --- | --- | --- |
| Anchored | Both passages carry the same anchor, or a declared structural anchor names both (§3.2) | One subject. Its assertions can be read from either side |
| Confirmed | A person says that two cited passages are about the same thing | The same, with the confirmation cited |
| Tentative | Anything else, including a model's judgment, a shared name or a similar description | A labeled pointer, *possibly the same*. Two subjects stay separate. Nothing is read through the pointer |

A model can propose that two subjects match. It can never merge them. A
shared noun is weak evidence, and a mention in the same session is none.

**Stable IDs across rebuilds.** An anchored subject takes its ID from
the anchor's kind, value and scope, so a rebuild produces the same ID.
An interpreted subject has no such source. Its ID is stable within one
generation of the index only, and every continuation token names its
generation. After a rebuild Scribe maps old subjects to new ones by
their shared supporting passages and reports any it could not map.

**Corrections a person makes survive.** Key each one to passages. *These
two passages are about the same thing* and *these two are not* are
constraints on the next extraction. They hold whatever subject IDs a
rebuild assigns and they lapse only when a cited passage stops being
eligible.

**Subjects have a lifecycle.** Merge needs anchored or confirmed
identity. Split follows a *not the same* constraint. Retire when no
eligible support remains. Each change records what caused it. A subject
supported by a single session stays reachable through its passages. It
is listed as a subject in its own right only once a second independent
session or an anchor supports it, which keeps one passing remark from
becoming a permanent node.

### 2.2 What “verbatim” means

A quote is an exact slice of the eligible stored text. Label it as
stored, masked or of unknown fidelity as applicable. Only label a
passage exact to the original after checking an authorized provider
source byte for byte. Normalizing text for matching never alters the
returned text. A missing passage stays missing. No silent fallback to
reading a provider transcript, and no reconstruction from a summary.

### 2.3 The record is one side of a conversation

Keep current consent, authorship, redaction and exclusion rules. Human
turns exclude injected instructions and relayed work. Assistant text
currently survives only where a claim cites it. Preserve that
distinction.

This shapes everything above. Much of what a person types to an agent is
a short reply to text the store does not hold. If the only retained line
says “go with the second one”, report the missing referent. A summary
can help locate the exchange but cannot supply a quote or establish
which option the person chose. Such a line can support an observation
that something was chosen. It cannot support an assertion or end one.

Gate 0 measured how common this is before any interpretation work (§6).
Retaining more dialogue still needs its own authorization.

**Gate 0 measurement.** Run `scribe context inventory --json` against
an authorized store. The dry read reports totals, self-contained counts
and their fraction by kind and by speaker. An empty sample has a null
share. The denominator includes retained assistant citations. Use the
user breakdown to assess how much the one-sided record can support.

The first estimate (`english_lexical_v1`) treats questions and replies
with unresolved references as unsupported. It counts explicit assertion
or correction cues in turns with enough words to name a subject. Other
instructions and unrecognized text stay in the denominator. This English
heuristic can miss other languages and implicit corrections, and can
misread a pronoun or a hypothetical. Check a sample before drawing a
retention conclusion. Inventory records no interpretations.

## 3. Catalog in three layers

### 3.1 Capture once

In the existing write path, record source order and coverage with the
eligible messages. Record what range was processed, the source revision
and whether exact ordering or text is unavailable. Stage 1A stores the
latest processed window per session as a half-open range of zero-based
positions in the parsed provider conversation, tied to the SHA-256 of
that transcript snapshot. The pass reports incomplete exact text
coverage because it keeps selected, potentially transformed turns.
A position is only as stable as the parser: a version that keeps other lines
moves every later one. Each pass therefore first moves the session's stored
positions to those of the snapshot it reads. It clears the position of a
stored message the parser no longer returns, and sets it again if a later
parser returns it. The provider ID, speaker and
time stay the message's identity, and a conflict in them is still refused.
The pass still advances the existing session cursor. Track each derived
layer independently so an unavailable model never blocks reads of
stored turns. Entry creation, revision, retirement and citation
resolution also dirty the affected references.

### 3.2 Anchor by rule

Scan each eligible passage with fixed patterns for the references it
already carries: entry IDs, task and pull request identifiers,
repository names, file paths and URLs. Normalize each and record it with
its passage. Two sources that carry the same anchor in the same scope
are linked, and the link cites both passages.

A team can also **declare** a structural anchor. The operator names a
read-only file, such as a workspace manifest, that states a durable fact
like *Lantern is the public site of the workshop network*. Scribe reads
only the named file, records the declared link with the file's revision
and treats it as anchored identity. A declared entity can list its exact
names. A passage that carries one of them in the same scope attaches to
that entity by rule. Nothing is read from a repository unless it was
named.

This layer needs no model. It rebuilds from the record to the same
result every time, and a forgotten passage removes exactly the anchors
it carried.

#### Stage 2A storage and extraction contract

The anchor migration is V27: V26 was already delivered by Stage 1A. V28 corrects the
`anchor_sources` scopes for stores that already hold V27: it replaces the view and
deletes derived anchors, checkpoints and the visible generation, so the next rebuild
derives them again. V29 respells the isolated scopes (below) the same way. No exported document shape changes. The store exposes source inventory,
full-generation staging and publication separately, so extraction runs outside a
write transaction. The inventory includes an epoch and retained revisions; both
staging and publication reject stale work. Source mutation triggers delete affected
anchors in the same protected transaction, while unaffected visible anchors remain.
Changed retained sources have partial checkpoints until rebuilt. Deleted sources
leave tombstones and no progress rows. Generations are replaced, never replayed.

Fixed rules recognize decimal entry/task/PR IDs, two-component repository slugs,
file paths and HTTP(S) URLs. Repository slugs and URL hosts fold ASCII case; paths
and URL paths preserve case. Explicit dot-relative, absolute or multi-component
paths are paths; a bare two-component slash token without a filename extension is
a repository slug. Bare repository names require an explicit declared entity:
ordinary words are not inferred identities. Each key includes the supplied scope.
A source without a known project uses an isolated scope, so unknown projects
cannot accidentally share local path or PR identities. The store records an
unknown project as `global`, so that value counts as unknown: a message from a
session without a project (or without a session row) uses `session <session ID>`
and a `#scribe/global` entry uses `entry <entry ID>`, each with one space. A project
label may contain a colon but never whitespace, so no known project can spell an
isolated scope and a project named `entry:<entry ID>` stays a different scope from
that global entry. Known projects keep their label as scope and still share anchors
and manifest declarations.
Byte ranges always address original retained UTF-8 text. A stable subject ID hashes
length-prefixed kind, normalized value and scope; matching keys link their cited
passages without a separately persisted link table.

The operator-named manifest is JSON, at most 1 MiB, with unknown fields rejected:

```json
{"version":1,"entities":[{"id":"network","names":["Northside network"],"scope":"scribe","facts":[{"slot":"site","value":"Lantern","as_of":"2026-12-13"}]}]}
```

Entity IDs are stable within a scope. Names match exactly at word boundaries,
without case folding or inferred aliases. Names must be unambiguous within a
scope; slots are unique per entity and dates are valid calendar dates. The parser
reads exactly the supplied regular file without following a final symlink and
records its path and SHA-256 over the original bytes. It never follows includes
or discovers files. Replacing the named manifest set removes omitted declarations,
facts and prior declared matches; a fresh inventory is required to rebuild them.
#### Stage 2B rebuild and inspection

Run `scribe context rebuild --layer anchors --json` to index all eligible
stored messages and active entries. This audited command never imports
transcripts. Pass `--manifest /path/to/anchors.json` for this rebuild or set
`manifest = "/path/to/anchors.json"` under `[catalog]` in `config.toml`.
The flag takes precedence. Rebuilding with neither removes the previous
declarations, even if their file still exists. Reads use the published
index and never open the manifest.

Rerun the command after interruption. A complete staged generation with
unchanged source epoch and manifest resumes at publication (`resumed: true`).
Earlier interruptions restart extraction. A changed manifest invalidates
its old matches immediately. A racing edit can refuse publication. Retry
from the new inventory in that case.

Before first publication, discovery uses the record layer alone. Afterwards
`layers` includes `anchors`. Exact capitalized task words and declared names
form the name route. Normalized references and exact declared aliases form
the anchor route. Each route contributes its best rank per subject. An
unmatched turn can carry a tentative pointer for a repeated proper name.
The pointer never supplies facts. A generic phrase such as *the workshops*
does not establish a name.

The directory distinguishes declared slots from co-mentioned anchors.
It quotes manifest values with their effective dates and file revisions.
It does not interpret prose as a slot. A fact whose value exactly names
another entity links to that subject in the same scope, or across scopes
when the declaration is unique. Both subjects require visible source
support. Ambiguous external targets and inaccessible links are omitted.
Use the returned `subject_id` with `--expand`. For the next page repeat
the project and slot filters and pass `directory.next_cursor` as `--cursor`.
A rebuild or source change invalidates the cursor. Pages show up to 12
lines. The dossier includes the source count and up to three citations.
A page and its source excerpt stay within the 1,200-word evidence budget.
A declared value too long for one page appears as a bounded run of words
with `value_truncated`, and `next_cursor` resumes inside it. The next page
repeats the line with `value_from`, the count of words already shown. Follow
the cursor until the value ends and the cursor moves to the next line.

Each displayed declaration checks the first 512 eligible passages dated
after its effective day for its exact names or value. The result counts
matching passages once each and cites the nearest three. A truncated
check reports only matches in that window. No state changes follow from
a mention. Expansion and discovery never write a chosen path.

### 3.3 Interpret an exchange

Withdrawn and not built. This section keeps the approved design as a
record; see the [measured result](#measured-result-2026-12-21).

**Read the exchange.** For each changed window, an Orbit activity
receives only eligible sources, the last unresolved references, a
bounded set of plausible subjects from the same allowed scope with their
open assertions, and any human constraints that cite those sources.
Scribe prepares the inputs and checks the result. The model identifies
passages, what each addresses and why, including experiments, outcomes,
objections, proposed alternatives, tentative ideas and unanswered
questions. No requirement to classify every greeting or turn a hunch
into an entry. Track processed windows even when no observation
qualifies.

**Connect across conversations.** Give each subject concrete search
terms for who is affected, what they are trying to do, what can go wrong
and which other subjects it depends on. These are interpretations with
cited support. Retrieve candidates using source terms, existing topics,
names, aliases and anchors. Compare the underlying problem and scope
before proposing a match. Every match the model proposes is tentative
under §2.1.

In the [workshop example](./1_overview.md), R1 can support both
*repairs* and *existing bookings*. R2 adds evidence that a sign reached
the borrower too late. R3 proposes a different approach. R4 leaves
responsibility open. A subject for reservations can carry the supported
alias *booking*. The repair discussion can then be reached from *reserve
a machine* without tagging every repair message as relevant to the
directory.

**Index the problem in other words.** For each subject, derive a short
description of the circumstances in which it matters. Write it from the
available evidence before seeing future requests. For R1–R2 that might
be *alert people before they travel if a service becomes unavailable*. A
later request about sending alerts can now find the experiment even
though the original words were *sign* and *bus*. Label this description
as an inference. It can retrieve evidence but cannot serve as evidence.
Keep the original wording searchable even if the description is wrong.

**Preserve changes.** Connect observations with specific relations such
as `motivates`, `tries`, `reports-outcome-of`, `questions` and
`corrects`. Allow branches. A later proposal does not displace an
earlier decision. Only the entry's own lifecycle can confer or end that
status. Display conflicting evidence together, label inferred links, and
distinguish “no answer located” from an explicitly unresolved question.

### 3.4 Assertions, slots and their lifecycle

A bare link from a network to a council cannot say what the council is
responsible for, whether that was ever more than a proposal, or whether
it still holds. Record an assertion instead.

| Field | Example | Rule |
| --- | --- | --- |
| Subject | The workshop network | Resolved under §2.1 |
| Slot | Who handles disputes between workshops | Drawn from a small reviewed list per subject kind. An unlisted slot is kept as free text and marked tentative |
| Value | The council | A subject or a literal |
| State | `proposed`, `stated`, `superseded` or `retired` | See below |
| As of | The date the supporting passage says it applied, else the date of the passage | Always shown to the reader |
| Support | Passages or entry revisions | Required. Each must be readable on its own |

`proposed` means someone suggested it. `stated` means someone said it
holds. `superseded` means a later passage says something else took its
place and names what. `retired` means a later passage says it ended,
with or without a replacement. There is no `active` state. Scribe can
know what was said and when. It cannot know that nothing changed
afterwards.

A state changes only on a self-contained supporting passage or an
entry's own lifecycle. Three cases follow from that.

- **A stated transfer.** “The local coordinators handle disputes now,
  not the council.” The old assertion becomes `superseded` and links to
  the new one.
- **A silent transfer.** “East-side disputes go to Maya from now on.”
  Nobody mentions the council. The new assertion lands in the same slot
  of the same subject with a different value, so both are flagged
  `contested`. Scribe never supersedes on a collision alone, because the
  new value may cover only part of the old one.
- **A reply with a missing referent.** “Go with the second one, the
  council is too slow.” No assertion changes. The passage is kept as an
  observation about the council and is found by the later-mentions check
  at read time (§4.3).

A collision is detected only when the extractor resolves both passages
to the same subject and slot. Different wording for the slot can hide
one. The read-time check exists because this write-time step cannot be
made reliable.

### 3.5 Ownership, replay and publish

Every derived row has an owner, and a replay touches only what its
window owns.

| Row | Owned by | On replay of a window, or loss of a passage |
| --- | --- | --- |
| Anchor, observation, intent | The window of its passage | Replaced with that window's new result |
| Assertion | Its supporting passages | Kept while one self-contained support remains. Removed otherwise |
| Alias | Its evidencing passages | Kept while one remains |
| Subject | The union of its support | Kept while any support remains. Retired otherwise |
| Description and search terms | All support that was read to write them | Hidden at once when any of that support changes. Rewritten later from what survives |
| Human constraint | The passages it cites | Kept while they are eligible |

Check IDs, ranges, speaker, scope, redaction, versions and allowed
states before accepting a batch. Reject stale or invalid results and
leave that range pending. Structural checks cannot prove an
interpretation true. Keep its sources inspectable. Use one transaction
for a window's rows, the recomputed state of every row they supported
and the checkpoint, with unique keys on source revisions, extraction
version and output identity.

Store the index in the local SQLite database with reverse lookups by
source and by subject. No second transcript store, external graph
service or model call on read.

A full rebuild writes a new generation beside the visible one and swaps
atomically. A read sees one generation. Scribe keeps no earlier
generation for replay. A result can be reproduced against the same
generation and the same eligible sources, and not otherwise. Reproducing
an old answer after a forget would bring back what was forgotten.

## 4. Give readers two ways in

These examples sketch a proposed CLI. Existing search keeps its
behavior. Both reads use the same source resolver and permissions.

### 4.1 Enumerate and inspect

```sh
scribe message list --session <id> --speaker user --json
scribe message list --subject <id> --speaker user --json
scribe message list --anchor <kind>:<value> --json
scribe message list --topic reservations --json
scribe message list --tag decision --json
scribe message show <message-id> --around 2 --json
scribe message show <message-id> --session <id> --json
```

A provider message ID is unique only within its session. `message show` finds
the session when one visible session holds the ID. When several do it refuses
with `id_ambiguous` and prints a command for each; `--session` then names one.
On a terminal, `message list` groups turns by session
([terminal tables](../../0-scribe/specs/terminal-tables.md#31-message-list-and-message-show)).

Stage 1B accepts full session IDs. Combine `--session`, `--speaker`,
`--project`, `--tag` and `--topic` with `--limit` (default 20). Use
`--page <N>`, counted from 1, for later pages; messages stored in between can
shift a page. The JSON `next_cursor` still works as `--cursor` with the same
filters. It is refused once the listing changes, prints a deprecation warning,
and leaves in the next breaking release. Turns are listed
session by session, oldest first; `--newest` lists them by time across
sessions, latest first, in every output mode, and its cursors are its own. The zero-based
`range` excludes its end. Coverage reports due or failed passes and
unknown or incomplete windows by visible session. Only verified entry
passages currently carry topics. After an anchor rebuild, use
`--anchor task:ORB-7` or `--anchor declared:network` to see each visible
turn once with exact byte spans. The anchor filter before publication and
the interpretation layer's subject filter report an unavailable layer.

No search words required. A subject history also lists its observations,
assertions, their source references and related subjects, with IDs
usable for the next read in the same generation. To resolve a topic name
that denotes several subjects, return the scoped choices with their
descriptions and let the caller select one or keep the union.

Return full retained turns once, with matching passage ranges, speaker,
timestamp, source key, fidelity and match reason. Apply all selected
filters to the same evidence. Session selects its turns. Subject follows
supported passage memberships. Anchor selects the passages that carry
it. Topic selects passages specifically assigned that topic, including
verified entry evidence carrying it. A session or segment topic alone is
a navigation hint. Tag follows evidence cited by visible entries of that
tag. Return the recorded passage separately from instructions and
approvals. List entries whose evidence cannot be resolved as gaps. A tag
never spreads to neighboring turns and an inferred observation never
creates a tag.

Group by session id, then order by verified positions when the session's
retained turns all have them. If any position is unknown, order the
session by timestamp and message id and mark its order uncertain.
Page in stable order with a cursor bound to filters, read scope and
generation. Restart on revision or access changes. Adjacent turns are
clearly marked context and independently checked. Report range covered,
remaining pages, pending indexing and known gaps within the allowed
scope. “All” means all eligible stored matches within that scope.
Exhausting a topic index cannot prove every relevant remark was
classified.

### 4.2 Discover from the work at hand

```sh
scribe context --about workshop-site --stdin --json
```

The record layer accepts up to 64 KiB on stdin or a quoted task argument
and up to 256 distinct searchable words. Its two FTS routes rank by
match count inside eligible turns, with stable source order breaking ties.
The third route ranks eligible entries and session units by existing BM25
rules and keeps the best unit per record. The named project takes
precedence within each route. Each dossier gives the contributing ranks
and either a cited message slice or a navigational record snippet.
There is no model call. Check `truncated` for omitted evidence.

The reader supplies the task in ordinary language on standard input. No
session ID, known tag or model-generated search plan is required. The
following starting limits are test parameters.

`--about` names the project the request concerns. Scribe uses it to tell
one *Lantern* from another. It grants nothing and narrows nothing. What
the reader may see is decided by the reader's authorization alone, and
`--project` remains a filter that only narrows. The first draft used one
flag for both jobs, so naming the site's project to pick the right
Lantern also hid the network's records.

1. Establish eligible sources before matching. Search in parallel for
   exact names and anchors, full-text hits over retained words and
   entries, and, where the interpretation layer exists, subject
   descriptions, terms and aliases. Keep a direct evidence path for
   unclassified turns.
2. Take the top 20 from each route. Group by subject or unmatched
   source, counting a source once per route. Combine ranks by summing `1
   / (60 + rank)` across routes. Keep direct passage hits. Resolve up to
   five distinct starting subjects. A verified workspace, assignment or
   session reference supplied with the request may also identify a
   starting subject within that limit. Show the reference used. A
   current directory or generic noun alone cannot establish identity or
   permission.
3. Build one dossier for each starting subject as §4.3 describes.
4. Return up to three dossiers within 1,200 words by default. Include
   the reason for selection, earliest supported intent, relevant
   attempts and consequences, assertions with their state and date,
   disputes, open questions, short quotations and citations as
   available. Omit empty fields. Offer continuation by subject and exact
   source. A caller can expand any dossier without rerunning discovery.

**Word forms.** The existing index tokenizes with `unicode61` and
matches prefixes, so *reserve* finds *reserved* and not *reservation*.
Build a second, stemmed full-text index over the same eligible text for
this read. It is one more index to rebuild and one more place a forget
must reach. Existing search keeps its index and its behavior.

For example, *reserve* reaches *reservations*, its alias *booking*
reaches R1, and the attached repair history supplies R2–R4. An unrelated
discussion about booking a meeting room remains separate. For a request
with no shared words, aliases, anchors or supported connecting subject,
the system may miss. Keep that failure visible in evaluation. If those
misses persist, test a local semantic index over the same eligible
descriptions as a further candidate route. Require a gain on unseen
paraphrases, check false matches and deletion, and measure its cost
before making it part of the store.

Report `complete`, `partial`, `no_match` or `unavailable` for the
requested read. Completeness refers to the specified index, layers and
range only. A failed index with direct hits is partial. No readable
store is unavailable. Neither is a clean negative. Historical material
is evidence for the reader to weigh. It grants no authority to act.

### 4.3 One hop, then the caller chooses

A short request can name the starting point without naming the useful
destination. The first draft let Scribe walk two relationships on its
own, steered by a table of allowed predicate sequences. Review showed
three problems. A busy subject has far more neighbors than a fixed cap
admits, and with no task words to rank them the choice fell to ID order.
Each step multiplied the score down, so the two-hop answer lost its
place to nearer distractors. And a table written for one kind of subject
fails on the next.

Scribe now returns what it can state deterministically and leaves the
choice of the second hop to whoever reads the answer. That reader is a
person, or an agent that can already judge relevance against the task in
hand.

**The dossier.** For a starting subject, return its own history and
everything one hop away: its assertions and the sources linked to it by
an anchor. Each line carries its state, its date and a citation.

**The directory.** A subject with more one-hop lines than fit is
summarized as a directory. Each line names a slot or a neighbor, the
value, the state, the date and how much evidence supports it. Order by
most recent evidence, then by amount of evidence. State the total, for
example *12 of 31*, and page the rest. Nothing is dropped by an
arbitrary cap, and every line passes the reader's scope check before it
is counted.

**Expansion.** The caller opens any line by its ID.

```sh
scribe context --expand <subject-id> --slot disputes --json
```

**Currency.** Every assertion is shown as of its date, never as current.
For each assertion in a dossier Scribe then runs a bounded search of
later eligible passages that name its subject or its value, and reports
them as *later mentions, not reconciled*, with a count and the nearest
few citations. A `contested` assertion is shown with the one it collides
with. A `superseded` or `retired` assertion appears as a one-line
historical pointer. It is never dropped silently and never offered as
where things stand.

**Ambiguity and scope.** At each step check the reader's scope, the
supporting evidence and the identity status. A tentative match appears
as a labeled pointer and contributes no lines of its own. Hidden lines
consume no visible rank, count or quota.

**No synthesis.** A read assembles cited passages, assertions and
directory lines. It does not compose a question or a recommendation,
because no model runs on read. The first draft's example ended in a
design question that only a model could have written. Drawing the
conclusion belongs to the caller.

Never store a caller's chosen path as a new fact.

### 4.4 A name-only request

The following is a synthetic test fixture. Each row describes a separate
authorized exchange, written the way the store holds it: one person's
typed turns. Catalog each in order before revealing the request.

| Source | Retained passage | Catalog output |
| --- | --- | --- |
| A, network meeting, March | “Workshops in the Northside network kept sending borrowers back and forth. The council now has responsibility for disputes between them.” | Assertion on the network: disputes are handled by the council, `stated`, as of March. The stated reason is part of its history. |
| B, site planning, April | “Lantern will be the public site for the Northside network.” | Assertion on Lantern: represents the network, `stated`, as of April. |
| C, unrelated project | “We call our stage light Lantern.” | A different entity in a different scope. |
| D, east-side session, June | “East-side disputes go to Maya from now on.” | Assertion in the same slot with a different value. Both are `contested`. |
| E, planning session, July | “Go with the second one, the council is too slow.” | An observation about the council. The referent is missing, so no assertion changes. |
| Manifest named by the operator | Declares the Northside network by that exact name, and Lantern as its public site. | Declared anchor. A and B both carry the declared name, so both attach to one network by rule. |

The network also has eight other stated responsibilities, for safety,
tools, scheduling and so on.

Request *Design Lantern* with `--about workshop-site`. The reader is
authorized for both the site and the network. The project picks the
right Lantern. A contains neither the site's name nor the request. B
never mentions the council. One possible result follows.

```text
Lantern · site                                           2 sources
  represents   the Northside network  stated · as of April (B)
               identity anchored by the workspace manifest

the Northside network · directory                        10 of 10
  disputes     the council    stated · as of March (A) · CONTESTED
               also: Maya, east side, as of June (D)
               1 later mention not reconciled, July (E)
  safety       the safety committee   stated · as of January
  tools        the tool steward       stated · as of February
  … 7 more lines
```

The caller sees that the site stands for a network, that the network has
a dispute route and that the route is in doubt. Expanding *disputes*
returns A, D and E in order. Whether visitors need help finding the
right people is the designer's question to ask.

Now vary one fact at a time.

- **No manifest.** B and A share a name and no anchor. The match is
  tentative. The Lantern dossier shows a pointer, *possibly the same
  network*, and no directory. Nothing about the council may appear until
  a person confirms the match. Then vary the wording so that A says only
  *the workshops*, and verify that no pointer is offered on the shared
  noun alone.
- **A hub.** Give the network thirty responsibilities with the council
  last by ID. The directory states *12 of 31*, orders by recency and
  evidence, and the council's line is reachable by paging or by
  `--slot`.
- **A stated transfer.** Replace D with “The local coordinators handle
  disputes now, not the council.” The council's line becomes a one-line
  historical pointer and the coordinators' line carries the date of the
  change.
- **Proposed only.** Replace A with “Maybe the council should take
  disputes.” The line reads `proposed` and is never shown as a route.
- **Retired with no replacement.** Add “The council was dissolved in
  May.” The line reads `retired`, stays visible as history and names no
  successor.
- **Three steps.** Put the dispute route under a committee of the
  network. The caller reaches it with two expansions. Scribe still
  returns one hop per call.
- **Scope.** Remove B, or withhold the reader's access to A. No line
  about the council may survive, and nothing may reveal that a
  restricted source exists. Run the request with `--about` set and the
  reader authorized for the site only, then for both.
- **Termination and popularity.** Add a cycle and an unrelated busy
  project that shares the word *Lantern*.

## 5. Protect the record through change

- Apply existing disclosure rules at every read, including aliases,
  counts, ranking, directory totals, later-mention counts and
  pagination. `--about` and `--project` cannot grant access. Partition
  derived work by allowed scope. An identity or an assertion that rests
  on a source the reader cannot see is not shown, and neither is the
  merge it would have justified. Cross-project discovery requires both
  sources to be authorized together. Group-only turns stay in their
  existing group path and out of the durable subject catalog. No
  automatic transmission to another agent.
- On edit, redaction, deactivation, withdrawal or forget, apply §3.5 in
  the same protected write: remove what the passage owned, recompute
  what it supported and hide any description it informed. Hide stale
  data immediately, including from export and pending jobs. Follow
  existing deletion rules for approved entries with deleted sources.
  Tombstones block stale workers and restored checkpoints from
  resurrecting text. Never turn a hidden record into a visible gap
  count. A declared anchor is removed when its file is no longer named.
- Introduce a versioned, additive schema. Keep old reads usable and make
  new writes refuse incompatible versions. Start with new authorized
  windows. Offer a dry inventory of eligible stored history, then a
  separately requested, resumable rebuild from selected stored records.
  No automatic transcript import. Report unknown historical coverage.
  Stage 1A appends V26 after the V25 pass-failure migration and backfills
  the stemmed index over eligible stored rows. Their source positions
  and historical coverage are unknown.
  Build a replacement generation beside the visible one, check source
  revisions again and swap atomically. On failure retain valid rows and
  mark stale ranges partial. Every derived layer can be discarded
  without changing original records, entry state or capture settings.

## 6. Prove each layer before building the next

Use synthetic sessions with known order, allowed passages, entry states
and expected links. Write them the way the store holds conversations:
one side, often terse, with referents missing. Freeze the evidence
available before each request.

| Gate | Required result |
| --- | --- |
| 0. Self-contained turns | Before any interpretation work, on an authorized dry inventory, measure the share of retained turns that can support an assertion or a correction without the other side of the exchange. Report it by kind of turn. A low share means the interpretation layer cannot work as designed, and the retention question comes first. |
| Evidence | Recover every eligible turn exactly once across pages, including repeated text and multi-topic turns. Verify byte ranges with Unicode and masked text. Mark absent assistant material and unresolved citations. |
| Anchors | The same record yields the same anchors and links on every rebuild. A forgotten passage removes exactly its anchors. A declared anchor is cited to its file and revision. |
| Classification | One message covers two subjects. An unrelated turn in the same session matches neither. An entry with a separate approval links to the right passages. A tentative idea remains discoverable without an entry. |
| Identity | Two mentions with no shared anchor stay two subjects with a pointer. A human constraint merges or separates them and survives a rebuild with a different extractor version. An unrelated namesake stays separate. |
| Currency | Run the stated transfer, the silent transfer, the missing referent, proposed only and retired without replacement from §4.4. No superseded, retired or contested assertion is shown without its state. Every assertion carries its date and its later mentions. |
| Discovery | Give only the directory brief from the overview. Recover R1–R4 within the first three dossiers and explain the connection. Also try an alerts brief with no original wording in common. Remove the supporting link and verify the reader cannot invent it. Include a request with no relevant history. |
| Hubs and scope | Run the hub, three-step and scope variations of §4.4. Inspect the lines actually returned so a lucky keyword match cannot pass the test. |
| Accumulation | Catalog a few hundred synthetic sessions in two different orders. Compare the number of subjects, the share that duplicate another, growth per session and whether the two results group the same passages together. |
| Safety and recovery | Race a pending write with forget, revoke scope between pages, interrupt a rebuild, replay a window that first supported a shared subject and repeat an import. Verify no leaked text, identifiers or ranking effects, no resurrection and no duplicate observations. |

For discovery, hold out additional unseen requests across design,
debugging and review. Have reviewers independently mark useful sources
and misleading distractors before seeing results. Compare these arms
with identical inputs and output limits.

1. Ordinary search as it exists.
2. Passage search alone.
3. **Iterative search by the reader.** An agent searches, reads the hits
   and searches again on what it found, for up to three rounds. This
   needs nothing stored beyond the record, so it is the arm every
   derived layer has to beat.
4. Anchors with the one-hop dossier and directory.
5. The same with the interpretation layer.
6. Automatic two-hop traversal as the first draft specified it, kept as
   a benchmark only.

Hold out unfamiliar subject kinds as well as new wording. Measure source
recall in the first three dossiers, calls and words the caller spent to
reach a useful source, irrelevant returns on empty cases, assertions
shown without a needed qualification, false joins, citation accuracy,
coverage, latency, storage and indexing cost. Report misses by stage. A
missing conversation, a wrong link and a low-ranked correct link need
different fixes.

Require exact enumeration and citations, zero unauthorized disclosures
and no assertion shown without its date, state and later mentions. Build
the anchor layer only if arm 4 beats arm 3 on the held-out set. Build
the interpretation layer only if gate 0 supports it and arm 5 recovers
additional useful histories over arm 4 without losing baseline successes
or increasing misleading returns. Report the individual cases and
tradeoffs for review. Agent instructions come after that decision.

### Measured result, 2026-12-21

The anchor condition was not met. [ORB-39982] ran arms 3 and 4 on 12
frozen synthetic requests at Scribe `e977cef8`, with labels fixed by two
independent reviewers before the first run. Five of the twelve had been
seen before the final run.

| Measure | Arm 3, iterative search | Arm 4, anchors |
| --- | --- | --- |
| Useful sources in the first three, all 12 | 14 of 14 | 9 of 14 |
| Useful sources in the first three, 7 unseen | 7 of 7 | 3 of 7 |
| Calls | 34 | 12 |
| Returned words | 1,426 | 603 |
| Misleading returns | 7 | 7 |
| Invalid citations | 0 of 49 | 0 of 50 |
| Returns outside the allowed scope | 2 | 0 |

Both out-of-scope returns were group-only turns of the requested project,
from `search --kind message --project`, which the
[store spec](../../0-scribe/specs/store.md) documents. Neither arm returned
another project's record or an inactive one. The set is small: one
inactive record, one group-only record and one reply with missing
referents.

Gate 0 does not support interpretation either. An authorized count of
stored history put 6.39% of user turns as self-contained ([ORB-39979]).

The planned next step, the interpretation layer, is therefore withdrawn.
Anchors had already shipped as `scribe context` when this ran. The owner
later decided to [remove that
command](./4_decisions.md#remove-scribe-context-at-the-next-breaking-release)
at the next breaking release.

## 7. Concerns & Honest Limitations

A perfect index of a partial conversation can still mislead. A model may
misread irony, connect unrelated work or overlook a crucial aside.
Retaining more dialogue would change the privacy bargain. An authorized
reader may still need to ask the person what they meant.

**What the revision costs.** Leaving the second hop to the caller takes
a second call, and a caller who does not open the right line misses what
automatic traversal might have found. A long directory can bury that
line. Showing every assertion with a date and its later mentions makes
answers more hedged and longer, and a subject that is often mentioned
will carry later mentions that change nothing. Refusing to merge on a
model's judgment leaves the same idea split across subjects until a
person or an anchor joins them, which is the weakness the catalog set
out to fix for concepts. Anchors help most where work already carries
identifiers and least for ideas that never had one.

**What stays fragile.** A collision is caught only when two passages
resolve to the same subject and slot. The slot list is reviewed by hand
and will miss unfamiliar work. The later-mentions check is a text search
and misses a change that names neither the subject nor the value. A
stemmed index, an anchor table and an interpretation layer are three
more places where deletion must be correct.

Even a fully cited line establishes only a reason to investigate. It
cannot establish what the reader should do.

The earliest available mention establishes only where the surviving
record begins. A later reconstruction cannot establish what an earlier
agent could have known.

## Task References

- [ORB-39982] measures anchors against iterative search on the held-out set.
- [ORB-39979] measures passage and anchor evidence and the Gate 0 share.
- [ORB-36612] adds record inspection, discovery and Gate 0 inventory.
- [ORB-36611] adds the store foundation for message order, passages and stemmed search.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
