---
title: Portrait — Design
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-08
last_validated: 2026-12-08
status: Accepted
feature: portrait
doc_role: design
type: design
summary: How scribe draws a sample of the user's typed messages, has one model read it cold, checks the citations, keeps the portrait and passes its closing lines into the profile.
tags: [portrait]
paths: ["docs/design/portrait/**"]
related_features: [0-scribe]
related_artifacts: [ORB-34427]
---

# Portrait — Design

## 1. The sample

The sample is drawn from the `messages` table, which holds the user's and the
assistant's text for sessions the user switched on or named for catalog. Nothing else
is read.

| Rule | Value |
|---|---|
| Which messages | A user message of 20 to 500 characters that directly follows an assistant message. |
| Left out as too short | Messages under 20 characters. The sample opens with one line giving their share of the messages that otherwise qualify. |
| Window | The last 180 days. |
| Draw | Uniformly at random, a fresh draw each run. |
| Size | At most 1,000 messages and 300,000 characters in all. |
| Context | Each message comes with its date and the last 150 characters of the assistant message before it. |
| Order | By date, so the reader can see change over time. |
| Too little | Fewer than 200 messages of 20 to 500 characters: the job writes nothing and says so. |

The 500-character cut keeps typed replies and drops pasted material. The assistant's
tail is there because a reply like a bare "yes" means nothing without the question.
It is the one place memory reads an assistant's words, and they are context only: a
citation always names a user message.

The 20-character floor drops bare approvals, which say little alone and would
otherwise take about one place in seven. In the trial's sample, messages under 20
characters were 15% of the messages and 2% of the text: half of all approvals and 2
of 68 corrections ([measurement](references/reaction-measurement.md#message-length)).
The share left out is given to the reader because how much of a user's typing is bare
approval is itself a finding.

The trial read 1,200 messages over five months, with no minimum length. The floor of
200 messages is a guess.

## 2. The read

One model reads the sample in one prompt, with no tools. It is given no profile, no
preference entries, no earlier portrait and no list of qualities to look for.

It is asked for:

- **A portrait** of at most 6,000 characters, in a few sections it chooses: how the
  user decides, what they want from the work, how they delegate, how they treat
  agents, and what changed over the window.
- **Evidence for every claim**, as sample numbers, with a rough frequency. What is
  common is told apart from what is vivid but rare.
- **Plain statement.** An unflattering true claim is wanted; flattery and hedging are
  not.
- **Corrections and reversals in particular.** About one message in twenty corrects
  the agent ([measurement](references/reaction-measurement.md)), and the trial read
  passed over the largest group of them.
- **Lines**: at most seven, each one sentence of at most 200 characters, on what an
  agent should do differently for this user, each with its citations.
- **What the sample cannot show.**

## 3. The checks

The job checks the answer before anything is written. A refusal goes back to the model
once with the reason, as the weekly profile job does; a second refusal fails the run
and nothing changes.

| Code | Refuses |
|---|---|
| `portrait_unknown_cite` | A citation that is not a sample number. |
| `portrait_thin_line` | A line citing fewer than three messages. |
| `portrait_shape` | More than seven lines, a line over 200 characters, or a portrait over 6,000. |
| `portrait_sensitive` | Text the memory rule never keeps: credentials, money, health, other people's details. |

Three messages is the whole evidence rule. It is there because one message is weak
evidence of a standing habit, a warning the trial's own reader gave.

## 4. What is kept

`memory/portrait.md`: the portrait, then the lines, with a header giving the date, the
window, the number of messages read and the model. Each sample number is replaced by a
reference to the session and message, in the form scribe already prints for a message
hit, so a reader can open what a claim rests on.

Each run replaces the file. The user does not edit it: what they want kept goes in the
profile's Pinned section, which no job changes.

`scribe memory show portrait` prints it.

Not built: earlier portraits kept as revisions, until someone wants to compare two.

## 5. Into the profile

The weekly profile job gains one input, the current lines, and writes them under the
profile's "How they work" section, beside the habits it already links to preference
entries. `profile.md` keeps one writer.

The section opens the lines with one sentence: they describe how this user differs
from a model's defaults, to adapt to; an instruction or a preference entry wins. The
profile job leaves out a line that contradicts Pinned.

The brief already carries the profile in full, so the lines reach every session with
no new page and no new command. At most seven lines of 200 characters fit inside the
profile's existing 6,000-character cap.

## 6. The job

`scribe-portrait` is an Orbit job shaped like the weekly profile job:

1. **`prepare`** draws the sample and returns it with the numbering, or reports that
   there is too little to read.
2. **`read`** runs the model on the crew named by the plugin config key
   `portrait_crew`, default `sonnet`.
3. **`apply`** runs the checks and writes the file, or returns the reason for one
   retry.

A seeded routine runs it monthly, disabled until the user enables it, as scribe's
other routines are. `orbit job run scribe-portrait` runs it by hand, which is how the
first portrait is made.

## 7. Stages

1. **The job and the file.** `scribe-portrait` run by hand, `memory/portrait.md`,
   `scribe memory show portrait`.
2. **The lines in the profile.** The weekly profile job reads them.
3. **The monthly routine.**

## 8. Limits and what was not checked

- **One trial, one user, one model, one run.** No second run was made, so how much a
  portrait changes between runs is not known.
- **The trial reader may not have been fully cold.** It ran inside a session that
  carried notes on the owner. It was told to use the messages only, and 20 of its
  citations were checked, but which themes it noticed could have been primed. The job
  here runs with its own prompt and no such notes.
- **The trial read transcripts scribe does not hold.** It used every transcript of one
  provider on one host. The job reads only sessions switched on, which is fewer.
- **A portrait that reads true is not shown to change how agents behave.** A hand
  trial of lines in the brief is being measured separately.
- **The cheapest crew was not tried.**
- **The 20-character minimum was not tried.** The trial read had none; the minimum
  comes from counting what it would have dropped.
- **The `messages` table was read as a schema, not as a store.** That it holds both
  roles for every session switched on is taken from its definition.
- **Cost.** The trial run used about 206,000 tokens, reading the file in parts with a
  tool. One prompt over a 300,000-character sample should be under half of that; this
  is an estimate.
- **There is no loop.** Nothing counts whether a line is holding. A habit that
  persists shows up in the next read, and one that stops falls out of it.

## Task References

- [ORB-34427] — wrote this design.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
