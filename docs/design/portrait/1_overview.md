---
title: Portrait — Overview
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Accepted
stage: building
next: Stage 2, the weekly profile job reads the portrait's lines (no task yet)
feature: portrait
doc_role: overview
type: design
summary: A portrait is a model's cold read of a sample of the user's own typed messages, each claim citing messages, ending in a few lines on what an agent should do differently; it replaces the expectations design.
tags: [portrait]
paths: ["docs/design/portrait/**"]
related_features: [0-scribe]
related_artifacts: [ORB-34427, ORB-34327, ORB-34440]
---

# Portrait — Overview

## 1. What it is

A portrait is what a model writes about a user after reading a sample of the messages
the user typed to agents, and nothing else. It is a few hundred words on how the user
decides, what they want from the work and how they deal with agents. Every claim cites
the messages it rests on. It ends with a few lines on what an agent should do
differently for this user.

A job writes it about once a month. The closing lines go into the profile that every
session's brief already carries. The full text is for the user to read.

## 2. Why

Scribe had an approved design, expectations, for telling agents how a user wants them
to behave. It kept a list of qualities, labelled every user turn as a reaction or not,
counted evidence against thresholds and tracked whether each line was holding.

Before that design was built, one cold read was tried on the owner's history
([the trial](references/cold-read-trial.md)):

- **It took one model run.** A Sonnet model read 1,200 messages and wrote the profile
  in about a minute.
- **It reached most of what the designed feature aimed at.** It agreed with the
  hand-derived lines on length, autonomy, grounding and candor.
- **It saw what a quality list could not hold.** Four working habits had no quality to
  sit under, and a portrait also says how a person decides and delegates.
- **It missed two things.** It did not find the largest group of corrections in the
  hand reading, and it did not find the line on the level of explanation.

The owner read the result, judged it better than the designed feature, and withdrew the
expectations design on 2026-12-08.

The profile scribe writes today is thin on this subject for a plain reason: its weekly
job reads the user's own words from three sessions only, on the cheapest crew.

## 3. Core concepts

| Term | Meaning |
|---|---|
| **Sample** | Short messages the user typed after an agent's reply, drawn at random from the sessions scribe may already read. |
| **Cold read** | The reader gets the sample and nothing else: no profile, no preferences, no earlier portrait. |
| **Portrait** | The reader's text, kept in `memory/portrait.md`. |
| **Citation** | The messages a claim rests on. The job refuses a citation that is not in the sample. |
| **Lines** | Up to seven sentences on what an agent should do differently. They are what a session is shown. |
| **Pinned** | The user's own text in the profile. It wins over a line. |

## 4. What the owner settled

The owner withdrew the expectations design on 2026-12-08 in favour of this approach,
and approved this design the same day. Its build is in three stages
([2_design.md §7](2_design.md#7-stages)); the expectations build is not carried out.

Four points were settled as recommended. The reasons are in
[4_decisions.md](4_decisions.md).

1. **How often.** Monthly. How a person works moves slowly, and each run reads about a
   thousand messages.
2. **Which model.** A Sonnet-class crew by default, in its own config key. The trial
   used one. The cheapest crew was not tried.
3. **What a session sees.** The lines only, through the profile. The full portrait is
   printed by `scribe memory show portrait` to whoever runs it.
4. **Sensitive content.** The rule memory already has, unchanged, checked by the same
   model-free redactor and word lists. Those refuse a configured secret, a credential
   shape, and a listed finance or sensitive-event word. They do not refuse a third party's
   identifying details, or a health or money detail outside the lists: those are left to
   the model's judgment and are not guaranteed
   ([the decision](4_decisions.md#the-model-free-guarantee-covers-only-the-redactor-and-the-word-lists)).
   It may describe a pattern of behaviour that is unflattering, with its messages cited.

## 5. At a glance

```text
messages scribe holds                 scribe-portrait job              every session
┌────────────────────────┐   sample   ┌──────────────────────┐        ┌─────────────┐
│ what the user typed,   │ ─────────▶ │ one cold read        │        │ brief       │
│ in sessions switched on│            │ citations checked    │        │  profile    │
└────────────────────────┘            └──────┬───────────────┘        │   lines     │
                                             │                        └──────▲──────┘
                                             ▼                               │
                                    memory/portrait.md ── lines ── weekly profile job
```

## Task References

- [ORB-34427] — wrote this design.
- [ORB-34440] — built stage 1: the job, the file and `scribe memory show portrait`.
- [ORB-34327] — wrote the expectations design this one replaces.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
