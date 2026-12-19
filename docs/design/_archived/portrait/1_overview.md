---
title: Portrait — Overview
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-19
last_validated: 2026-12-10
status: Deprecated
stage: shipped
next: Withdrawn in maintenance mode on 2026-12-19; the design history stays archived.
feature: portrait
doc_role: overview
type: design
summary: A manually run cold read of the user's typed messages, saved with citations and actionable lines in memory/portrait.md for explicit reading.
tags: [portrait]
paths: ["docs/design/_archived/portrait/**"]
related_features: [0-scribe]
related_artifacts: [ORB-34427, ORB-34327, ORB-34440]
---

# Portrait — Overview

Trimmed in maintenance mode, 2026-12-19. No replacement.

## 1. What it is

A portrait is what a model writes about a user after reading a sample of the messages
the user typed to agents, and nothing else. It is a few hundred words on how the user
decides, what they want from the work and how they deal with agents. Every claim cites
the messages it rests on. It ends with a few lines on what an agent should do
differently for this user.

The user runs `scribe-portrait` by hand. It writes the portrait and its closing lines
to `memory/portrait.md`, which can be read with `scribe memory show portrait`. The
monthly routine and the stage that would copy lines into `profile.md` and session
briefs were retired before they were built.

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
| **Lines** | Up to seven sentences on what an agent should do differently, kept with the portrait in `memory/portrait.md`. |
| **Profile** | Ordinary `profile.md` refresh and explicit preferences remain separate from the portrait. |

## 4. What the owner settled

The owner withdrew the expectations design on 2026-12-08 in favour of this approach,
and approved this design the same day. Stage 1 shipped as a manual-only job and file.
Daniel retired stages 2 and 3 on 2026-12-12; no portrait lines are injected into the
profile or session briefs and no monthly routine runs
([decision](4_decisions.md#the-portrait-remains-manual-only-stage-1)).

Four points were settled as recommended. The reasons are in
[4_decisions.md](4_decisions.md).

1. **How often.** Stage 1 runs when invoked by hand. The proposed monthly routine was
   retired and not built.
2. **Which model.** A Sonnet-class crew by default, in its own config key. The trial
   used one. The cheapest crew was not tried.
3. **What is available to read.** The portrait and its lines stay in
   `memory/portrait.md`, printed by `scribe memory show portrait`; they are not
   automatically included in a session brief.
4. **Sensitive content.** The rule memory already has, unchanged, checked by the same
   model-free redactor and word lists. Those refuse a configured secret, a credential
   shape, and a listed finance or sensitive-event word. They do not refuse a third party's
   identifying details, or a health or money detail outside the lists: those are left to
   the model's judgment and are not guaranteed
   ([the decision](4_decisions.md#the-model-free-guarantee-covers-only-the-redactor-and-the-word-lists)).
   It may describe a pattern of behaviour that is unflattering, with its messages cited.

## 5. At a glance

```text
messages scribe holds          run by hand              read on request
┌───────────────────────┐     ┌──────────────────┐     ┌──────────────────────────┐
│ what the user typed,  │ ──▶ │ scribe-portrait  │ ──▶ │ memory/portrait.md       │
│ in sessions switched on│    │ cold read,       │     │ portrait and lines       │
└───────────────────────┘     │ citations checked│     └────────────┬─────────────┘
                              └──────────────────┘                  │
                                      no routine                     ▼
                                                     scribe memory show portrait
```

## Task References

- [ORB-34427] — wrote this design.
- [ORB-34440] — built stage 1: the job, the file and `scribe memory show portrait`.
- [ORB-35959] — recorded Stage 1 as shipped and Stages 2–3 as retired.
- [ORB-34327] — wrote the expectations design this one replaces.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
