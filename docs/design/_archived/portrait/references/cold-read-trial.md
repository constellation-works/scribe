---
type: design
summary: "The trial behind the portrait: one model read 1,200 of one user's typed messages cold and wrote a profile with citations, compared against a hand reading of the same history."
created_date: 2026-12-08
updated_date: 2026-12-08
last_validated: 2026-12-08
---

# Trial: one cold read of one user's messages

The evidence the [design](../2_design.md) starts from. It was run once, on the owner's
history, on 2026-12-09 (UTC). The portrait itself is not reproduced here.

## Method

- **Population.** The same as the
  [reaction measurement](reaction-measurement.md): typed user messages of at most 500
  characters that directly follow an agent reply, in the transcripts of one provider
  on one host from 2026-07-09 to 2026-12-09. 4,924 messages in 340 sessions.
- **Sample.** The 1,200 drawn at random for that measurement, in date order.
- **Input.** Each message in full, with its date and the last 170 characters of the
  agent's reply before it. About 369,000 characters.
- **Reader.** One Sonnet model. It was told to read all of it, to use nothing but the
  messages, to cite message numbers for every claim, to give rough frequencies, to be
  blunt, to note change over time, and to end with at most seven lines on what an
  agent should do differently and with what the sample cannot show. It was not given
  the hand reading, a list of qualities, or any profile.
- **Run.** 58 seconds, about 206,000 tokens, reading the input in parts with a file
  tool.

## Results

The comparison is with seven lines derived by hand from the corrections in the same
history (the withdrawn expectations design).

| Subject | Hand reading | Cold read |
|---|---|---|
| Length | Found | Found |
| Autonomy | Found | Found |
| Grounding | Found | Found |
| Candor and challenge | Found, as two lines | Found, as one |
| Restraint | Found; the largest group of corrections | Partly: redundant text only, not unrequested additions to the work |
| Level of explanation | Found | Not found |
| Corrections turned into standing rules | No quality for it | Found |
| Exact consistency of names and layout | No quality for it | Found |
| Attention to cost | No quality for it | Found |
| Reversing decisions | No quality for it | Found |

The portrait also described how the user decides and delegates, and how the messages
changed over five months. None of that fits a list of qualities.

**Check.** 20 of its cited messages were looked up. All 20 existed and said what the
portrait claimed. The owner read the portrait and judged it accurate.

## What was not checked

- **One run.** No second run, so stability is unknown.
- **One user and one model.** The cheapest crew was not tried.
- **How cold the reader was.** It ran as a helper inside a session that carried notes
  about the owner. It was told to ignore them and to cite messages for everything, but
  the themes it noticed could have been primed.
- **Its interpretations.** The check covered whether cited messages exist and are
  quoted fairly, not whether each reading of them is right.
- **Effect.** Nothing here shows that a session given such lines behaves differently.
