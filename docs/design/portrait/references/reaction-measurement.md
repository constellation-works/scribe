---
type: design
summary: "How often one user's typed messages react to or correct an agent, and what the corrections cluster into; measured for the withdrawn expectations design and kept as background to the portrait."
created_date: 2026-12-08
updated_date: 2026-12-09
last_validated: 2026-12-08
---

# Measurement: reactions in one user's history

Measured for the expectations design, which the portrait replaced (see
[the decision](../4_decisions.md#a-cold-read-replaces-labelled-reactions)). It is
kept because it sizes what a portrait's sample holds: about one typed message in
twenty corrects the agent. It was run once, by hand, on the owner's history on
2026-12-09 (UTC); the working files were not kept. The note of record is on
[ORB-34273].

## Method

- **Population.** Typed user messages of at most 500 characters that
  directly follow an agent reply, in Claude Code transcripts on one host
  from 2026-07-09 to 2026-12-09: 4,924 messages in 340 sessions, after
  removing briefs, relayed messages and duplicates.
- **Sample.** 1,200 drawn at random, plus 180 picked by correction keywords
  to enrich the corrections. Rates below use the random sample only.
- **Labelling.** A Sonnet model saw the head and tail of each reply and the
  user's message, and labelled it as not a reaction, acceptance, correction
  of the substance, or a reaction to manner. It was told to prefer "not a
  reaction" when unsure. One labeller per message.
- **Clustering.** The corrections and manner reactions were grouped by
  hand, by the author of this design, who knew the hypothesis.

## Results

| Kind (random 1,200) | Count | Share |
|---|---|---|
| New instruction, question or idea | 852 | 71% |
| Acceptance | 263 | 22% |
| Correction of the substance | 68 | 5.7% |
| Negative reaction to manner | 7 | 0.6% |
| Positive reaction to manner | 10 | 0.8% |

Clusters, over 130 corrections and 15 negative manner reactions from both
samples:

| Cluster | Evidence | Direction | Opposite direction |
|---|---|---|---|
| Length | 4 of 15 manner reactions, plus corrections of interface text | shorter | none seen; requests to explain are counted under level |
| Level | 24 requests to explain a term the agent used, by keyword over all 4,924 | define terms | none seen |
| Restraint | about 35 of 130 corrections reject something added | less | 3, about product ambition |
| Autonomy | 4 of 15 manner reactions | act | 0 in 4,924, by keyword |
| Grounding | about 20 of 130 correct a stated fact; 12 ask the agent to check | check more | 0 in 4,924, by keyword |
| Candor | 1 praise, 1 counter-case | blunter | thin |

About 50 of the 130 corrections fit no cluster: a misread request, a
placement, a point of taste in one design, or a fact only the user held.

## Message length

Counted afterwards on the random 1,200, with the same labels, to set the portrait's
minimum length. Each row is messages shorter than the cut.

| Shorter than | Messages | Share of all text | Acceptances | Corrections | Positive manner |
|---|---|---|---|---|---|
| 20 characters | 190 (15%) | 2.3% | 134 of 263 | 2 of 68 | 4 of 10 |
| 30 characters | 299 (24%) | 4.8% | 163 of 263 | 9 of 68 | 4 of 10 |
| 40 characters | 403 (33%) | 8.1% | 183 of 263 | 14 of 68 | 7 of 10 |

No negative manner reaction was shorter than 40 characters. The median message was 60
characters long.

## What was not checked

- No second labeller and no agreement rate.
- The keyword counts are searches, not labels, and include some noise.
- Transcripts of other providers and messages over 500 characters were
  left out.
- `challenge` was not measured; it comes from what the owner said.

## Task References

- [ORB-34273] — the advisor record holding the measurement note.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
