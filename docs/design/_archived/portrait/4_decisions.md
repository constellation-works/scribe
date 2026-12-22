---
title: Portrait — Decisions
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-19
last_validated: 2026-12-10
status: Deprecated
feature: portrait
doc_role: decisions
type: design
summary: The portrait's standing rules: a cold read, checked citations, manual-only Stage 1, and the model-free guarantee limited to the redactor and word lists.
tags: [portrait]
paths: ["docs/design/_archived/portrait/**"]
related_features: [0-scribe]
related_artifacts: [ORB-34427, ORB-34327, ORB-34455, ORB-34456, ORB-34628, ORB-35959]
---

# Portrait — Decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The first entry is the owner's decision of 2026-12-08. The owner approved the next
four with the design the same day, and set the fifth after it. The sixth, on where a
turn's reply comes from, was settled by [ORB-34455] on 2026-12-09 and is for the owner
to confirm before the build. A later entry narrows the memory-rule entry on sensitive
content; the owner answered decision request dr-9ecb50bc1b443916 ([ORB-34628]) on 2026-12-10.
Daniel retired the remaining planned profile and monthly stages on 2026-12-12
([ORB-35959]).

## A cold read replaces labelled reactions

**Recorded:** 2026-12 · [ORB-34427]
**Principles:** CP-5 over CP-2: a trial on real history beat the shape that had been designed first, though one run is thin evidence

### Context

The expectations design, approved the same day, kept a list of qualities, labelled
every user turn, counted evidence against thresholds and tracked whether each line was
holding. Before any of it was built, one model was given 1,200 of the owner's messages
and asked for a portrait ([the trial](references/cold-read-trial.md)). The owner judged
the portrait better than what the design would have produced.

### Decision

The expectations design is withdrawn and its build is not carried out. Scribe gets the
portrait in its place. The expectations folder is removed; its measurement is kept as
[a reference](references/reaction-measurement.md).

### Consequences

- One job and one prompt, where the withdrawn design had a quality list, a label per
  turn, thresholds, a standing per line and four commands.
- A portrait says things a list of qualities has no place for: how a person decides,
  what they turn into rules, how they delegate.
- Cost: nothing counts evidence beyond three citations a line, and nothing tracks
  whether a line is holding. The trial read missed the largest group of corrections
  the hand reading had found.

## The reader is given nothing but the sample

**Recorded:** 2026-12 · [ORB-34427]
**Principles:** CP-1 over CP-3: a read that cannot inherit an earlier mistake matters more than lines that stay the same from month to month

### Context

The profile job is given the current profile and rewrites it, so a wrong statement can
survive every rebuild until someone corrects it. A reader shown an earlier portrait, or
a list of what to look for, tends to return it confirmed.

### Decision

Each run gives the model the sample and nothing else: no profile, no preference
entries, no earlier portrait, no qualities.

### Consequences

- A wrong claim lasts one run at most, unless the messages keep supporting it.
- The user's lasting word is the profile's Pinned section, not an edit to the portrait.
- Cost: two runs can word the same habit differently, or disagree at the margin, and
  how much is not measured.

## Every claim cites messages and the job checks the citations

**Recorded:** 2026-12 · [ORB-34427]
**Principles:** CP-1, CP-5: a statement about a person must be traceable to what they wrote

### Context

Scribe's records cite their sources. A portrait is a model's judgement of a person,
which is the kind of text most likely to be believed without checking. In the trial
every claim carried message numbers, and the 20 looked up were real and said what was
claimed.

### Decision

The model cites sample numbers for every claim. The job refuses a citation that is not
in the sample, and refuses a line that cites fewer than three messages. Stored
citations point at the session and message.

### Consequences

- A reader can open the messages behind any claim.
- A line cannot rest on a single remark.
- Cost: the check proves a cited message exists, not that it supports the claim.

## A session is shown the lines, not the portrait

**Recorded:** 2026-12 · [ORB-34427]
**Principles:** CP-4: a session reads seven lines it can act on, not several thousand characters about a person
**Superseded by:** [The portrait remains manual-only Stage 1](#the-portrait-remains-manual-only-stage-1).

### Context

The brief carries the profile in full to every session. A portrait runs to several
thousand characters, most of which describes the user without changing what an agent
does. It can also say things about a person that have no place in every session's
opening page.

### Decision

Only the lines enter the profile, and so the brief. The portrait stays in
`memory/portrait.md` and is printed on request.

### Consequences

- The brief grows by at most seven lines.
- The lines are descriptions to adapt to. An instruction or a preference entry wins,
  and Pinned wins over a line.
- Cost: the portrait is not private from agents. Any agent that can run `scribe` can
  print it.

## The portrait remains manual-only Stage 1

**Recorded:** 2026-12-12 · [ORB-35959]
**Principles:** CP-4: a manually run portrait avoids recurring model runs and keeps portrait text out of every session's context; the cost in convenience is accepted

### Context

Stage 1 shipped the `scribe-portrait` job, which writes `memory/portrait.md`, and
`scribe memory show portrait`, which reads it. The approved design also planned a
stage that copied portrait lines into `profile.md` and a monthly routine. Daniel
retired both planned stages on 2026-12-12, before they were built. Ordinary
`scribe-memory-refresh` continues to maintain `profile.md`, and explicit preferences
remain separate from the portrait.

### Decision

Keep the portrait as manual-only Stage 1: run `scribe-portrait` by hand, save its
portrait and lines in `memory/portrait.md`, and read them with
`scribe memory show portrait`. Do not add an automatic monthly routine or write
portrait lines into `profile.md` or session briefs. Keep ordinary profile refresh and
explicit preferences unchanged and separate.

### Consequences

- The portrait stays available for explicit reading without changing the profile or
  the content loaded into every session brief.
- The profile refresh and explicit preference records retain their existing roles.
- Cost: no routine refreshes the portrait and no session receives its lines
  automatically; someone must run the job and request the file when it is useful.

## The memory rule on sensitive content applies unchanged

**Recorded:** 2026-12 · [ORB-34427]
**Principles:** CP-3: one rule for what memory never keeps
**Superseded by:** [The model-free guarantee covers only the redactor and the word lists](#the-model-free-guarantee-covers-only-the-redactor-and-the-word-lists), on decision request dr-9ecb50bc1b443916 ([ORB-34628]).

### Context

Memory never keeps credentials, money, health details or other people's identifying
details. A cold read of someone's messages will meet all four.

### Decision

The portrait is checked against the same rule, by the same model-free redactor and
word lists. It may describe a pattern of behaviour, including an unflattering one,
when it cites the messages.

### Consequences

- A portrait can be blunt about how a person works and silent about their finances.
- Cost: a claim that needs a refused detail to make sense is dropped whole.

## The sample leaves out messages under 20 characters

**Recorded:** 2026-12 · [ORB-34427]
**Principles:** CP-4, CP-5: a place in the sample should go to a message that says something, and the cut was set by counting what it drops

### Context

The sample is capped at 1,000 messages. A bare approval of a few characters takes one
of those places and says little, even with the agent's words before it. The owner
asked for a minimum length after the design was approved. Counted on the trial's
sample, messages under 20 characters were 15% of the messages and 2% of the text:
half of all approvals, and 2 of 68 corrections. Under 30 characters the cut would
take 9 of the 68 corrections, and under 40, 14
([measurement](references/reaction-measurement.md#message-length)).

### Decision

A message under 20 characters is not drawn. The sample opens with one line giving the
share of otherwise qualifying messages that were left out as too short.

### Consequences

- About one place in seven goes to a message with more in it.
- The reader still learns how much of the user's typing is bare approval, from the
  one line.
- Cost: short praise and a few short corrections are lost; in the trial's sample 4 of
  10 positive reactions were under 20 characters. The trial read had no minimum, so
  the cut itself is untried.

## A turn's reply comes from its transcript, not the store

**Recorded:** 2026-12-09 · [ORB-34455] · not yet confirmed by Daniel
**Principles:** CP-1, CP-3: a statement about what a person said must trace to the reply it answers, and a missing reply stays missing; one rule for what the store keeps, not widened to serve the portrait

### Context

The sample pairs each typed turn with the assistant message just before it. The design
said the `messages` table supplied that message. It does not: its rows are not kept in
turn order, and it holds an assistant message only when a claim cites it. This was found while
settling the source, before the build.

### Decision

`prepare` reads a turn's reply from its session's transcript, through the transcript
reader and the provider check the session pass uses. The reply is the message just
before the turn in that reader's order, when that message is the assistant's. A turn
with no such reply is left out and counted, and is never given an earlier reply. Only
the last 150 characters of a reply leave `prepare`, after the store's redactor and
sensitive-event check. The store keeps nothing it did not keep before.

### Alternatives

- **Store the tail when the pass writes the turn.** Reads would be simple. It stores
  assistant words no claim cites, which the store decision rules out, and it needs its
  own forget path. That reverses a decision Daniel made, so it is not taken here.
- **Use the nearest assistant message the store holds.** Quietly attributes a reply the
  turn does not answer, when the real one was a tool call or was never written.
- **Drop the reply.** The reader then sees a correction without what it corrects, which
  the portrait exists to find.

### Consequences

- No table, column, migration or format change. The store is as it was.
- The portrait reads transcripts of switched-on sessions in `prepare`. Assistant words
  reach the job's prepared sample, for as long as Orbit keeps that record. The build
  checks how long that is.
- A session whose transcript has gone drops out of the sample, and the header counts it.
- Cost: the rule is tested on fixture transcripts, not yet on the owner's. Each run
  parses every sampled session's transcript once, which the store read did not need.

## The model-free guarantee covers only the redactor and the word lists

**Recorded:** 2026-12 · [ORB-34456]
**Principles:** CP-1 over CP-2: a promise the model-free checks cannot keep is withdrawn rather than left standing, and a detector is shaped by real use, not guessed now

### Context

The memory-rule entry above promised that the model-free redactor and word lists keep
money, health and other people's identifying details out of a portrait. They keep out
only what they match. The redactor masks configured secret values and credential shapes.
The word lists match the listed finance words and the listed sensitive-event words.
Neither reads for a named third party, and neither knows a health or money detail that
is not on a list. Decision request dr-9ecb50bc1b443916 ([ORB-34628]) asked whether to add
a detector or narrow the promise. The owner chose to narrow it.

### Decision

The model-free guarantee covers only what the redactor masks and what the word lists
match. Nothing else in a portrait is guaranteed. A third party's identifying details, and
a health or financial detail outside the lists, are left to the model's judgment under the
memory rule and are not guaranteed by any model-free check. No detector is added for them.
A later detector is a deliberate change: the regression tests in
`crates/scribe-core/src/app/memory/tests/rule.rs` pin the current limit so that the
change shows.

### Alternatives

- **Add a detector for third-party names and health or money details.** It would be a
  model-free guess at what is sensitive, tuned on no real history. CP-2 says to shape it
  after the build has run on real sessions. Not taken.

### Consequences

- A refusal from the portrait's model-free checks means a configured secret, a credential
  shape, or a listed word. A pass means only that none of those is present.
- The portrait's silence on money or health is not a fact a reader can rely on.
- Cost: a portrait can name a stranger, or describe an unlisted diagnosis or debt, and
  no check refuses it; the only guard is the model's judgment. The word lists are a
  finite guess and will miss some words.

## Task References

- [ORB-34427] — wrote the design these decisions belong to.
- [ORB-34327] — wrote the expectations design the first entry withdraws.
- [ORB-34455] — settled where a turn's reply comes from, for the owner to confirm.
- [ORB-34456] — narrowed the model-free guarantee, with the superseding decision above and the design edits.
- [ORB-34628] — carries decision request dr-9ecb50bc1b443916, which chose the narrowing.
- [ORB-35959] — retired profile injection and the monthly routine, keeping manual-only Stage 1.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
