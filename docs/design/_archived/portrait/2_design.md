---
title: Portrait — Design
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-19
last_validated: 2026-12-10
status: Deprecated
feature: portrait
doc_role: design
type: design
summary: How the manually run scribe-portrait job draws a sample, checks a cold read's citations, and writes the portrait and lines to memory/portrait.md.
tags: [portrait]
paths: ["docs/design/_archived/portrait/**"]
related_features: [0-scribe]
related_artifacts: [ORB-34427, ORB-34455, ORB-34440]
---

# Portrait — Design

## 1. The sample

The sample is drawn from the `messages` table, which holds the user's typed turns of
sessions the user switched on or named for catalog. It holds an assistant message only
when a claim cites it
([decision](../../0-scribe/4_decisions.md#the-store-keeps-only-the-assistant-turns-a-claim-cites-proposed)).
The table does not keep the order of turns, so it cannot say what a turn answers. Each
turn's reply is read
from its session's transcript instead, in `prepare`, as
[the next section](#where-the-reply-comes-from) sets out. Nothing else is read.

| Rule | Value |
|---|---|
| Which messages | A user message of 20 to 500 characters in the table that has a reply. |
| Reply | The message just before the turn in its parsed transcript, when it is an assistant message with non-whitespace text. Tool calls, tool results and sidechain replies are never the reply. Claude Code and Codex keep empty or whitespace-only assistant text blocks in order, so they are no reply; Antigravity drops empty or whitespace-only planner responses before lookup, so the previous retained message can be the reply. |
| Left out as too short | Messages under 20 characters. The sample opens with one line giving their share of the messages that otherwise qualify. |
| Left out for no reply | A message with no reply by the rule above: its transcript is gone or unreadable, it is the first in the parsed transcript, or the immediately preceding parsed message is not an assistant message with non-whitespace text. A reply that fails the gate in [the privacy notes](#the-reply-and-the-privacy-boundary) is left out with its message. Blank assistant handling follows each provider's parser, as described below; lookup does not search further back in the parsed messages. |
| Window | The last 180 days. |
| Draw | Uniformly at random, a fresh draw each run. |
| Size | At most 1,000 messages and 300,000 characters in all, counting each reply's tail. |
| Context | Each message comes with its date and the last 150 characters of its reply. |
| Order | By date, so the reader can see change over time. |
| Too little | Fewer than 200 messages of 20 to 500 characters with a reply: the job writes nothing and says so. |

The 500-character cut keeps typed replies and drops pasted material. The reply's tail
is there because a reply like a bare "yes" means nothing without the question. It is
the one place memory reads an assistant's words. They are context only, scribe does not
store them, and a citation always names a user message.

The 20-character floor drops bare approvals, which say little alone and would
otherwise take about one place in seven. In the trial's sample, messages under 20
characters were 15% of the messages and 2% of the text: half of all approvals and 2
of 68 corrections ([measurement](references/reaction-measurement.md#message-length)).
The share left out is given to the reader because how much of a user's typing is bare
approval is itself a finding.

The trial read 1,200 messages over five months, with no minimum length. The floor of
200 messages is a guess.

### Where the reply comes from

The store cannot give a turn's reply. Its row ids follow insertion, and a window writes its
cited assistant turns after its user turns (`message::window` appends them), so the ids
are not the turn order. The store also leaves out every assistant message no claim cites.
The transcript holds the order and every message in it. So `prepare` reads the reply
there, through the transcript reader and the provider check the session pass uses:

1. Read the transcript into the reader's messages, in file order. Claude Code and Codex
   keep user and assistant lines with a text block that are neither sidechain nor meta,
   including empty or whitespace-only assistant text blocks. Antigravity keeps explicit
   user inputs and nonblank planner responses, and drops empty or whitespace-only
   planner responses. All three drop tool calls, tool results and meta lines. A reply
   made of several text lines leaves its last text as the one before the next turn.
2. Find the turn by its message id, the transcript line's `uuid`.
3. Take the message just before it. It is the turn's reply only if it is an assistant
   message with non-whitespace text; its last 150 characters, after the checks in [the
   privacy notes](#the-reply-and-the-privacy-boundary), are the reply. If that parsed
   message is not an assistant message, has empty or whitespace-only text, or there is
   none, the turn is left out. Thus a turn after a blank Claude Code or Codex assistant
   message has no reply. Antigravity has already dropped a blank planner response, so a
   prior nonblank planner response can become the immediately preceding parsed message
   and answer the turn. Lookup does not search further back than that one parsed message.

The rule is `transcript::reply_before` in `crates/scribe-tools/src/transcript/parse.rs`.
It looks only at the message before the turn, so a turn with no reply is never given an
earlier one. Two regression checks pin it. `transcript::tests::reply` covers a transcript
with tool lines, a sidechain reply, a turn after a turn and a turn missing from the
transcript. The existing `a_window_keeps_typed_user_turns_and_only_the_assistant_turns_a_claim_cites`
test in `app/session/tests/message.rs` holds that an uncited assistant message stays
out of the store.

Why not the alternatives:

- **Store the tail when the pass writes the turn.** The pass has the reply in hand. But
  that stores assistant words no claim cites, which the store decision rules out.
  Widening it is Daniel's decision, and this design does not make it.
- **Use the nearest assistant message the store holds.** That silently gives a turn an
  earlier reply, when its real reply was a tool call or was never written. Avoiding
  exactly that is the point of this section.
- **Drop the reply.** The reader would see a correction without what it corrects, and
  §2 asks it to find corrections.

### The reply and the privacy boundary

- **Nothing new is stored.** No table, column or file gets assistant text. The store is
  as it was.
- **The transcript is read in `prepare` only.** It is deterministic code, reading the
  sessions the user switched on or named for catalog, which are the sessions the table
  holds. The model reads no transcript and has no tools, as the Orbit job rule requires
  ([0-scribe §19.2](../../0-scribe/2_design.md#192-core-split-deterministic-scribe-boundary-vs-orbit-agent_loop-jobs)).
- **Only the tail leaves `prepare`.** The reader parses the whole transcript, but the job
  keeps each sampled turn's reply tail and drops the rest in memory.
- **A tail passes the store's checks first.** It is redacted with the store's redactor
  and must pass the finance and sensitive-event check that a stored message must pass. A
  reply that fails is left out with its message, and counted.
- **Tails reach the job's record.** They are in the prepared sample, the same job record
  that holds the sampled user messages. That is a new place for assistant words, and it
  lasts as long as that record does. Orbit 0.60.0 keeps a terminal run's pipeline state
  until `orbit gc runs --confirm` drops it, which selects runs older than
  `retention.runs_days` (default 60 days, [as set in the Orbit config](https://github.com/constellation-works/orbit/blob/v0.60.0/crates/orbit-config/src/registry/settings/resolve.rs#L62-L63));
  the GC option documents a 30-day minimum ([Orbit CLI source](https://github.com/constellation-works/orbit/blob/v0.60.0/crates/orbit-cli/src/command/gc/runs.rs#L28-L30)).
  Nothing drops it on a schedule.
  That pass keeps the run and step rows, and whether a step row still holds the step's
  output after it was not checked, so the sample may outlast it.
- **Forgetting.** A tail is not stored, so `scribe forget` has none to erase. Forgetting
  does not reach the portrait's references (§8). `prepare` draws nothing from a
  forgotten session.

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
| `portrait_sensitive` | Text the model-free checks catch: a value the redactor masks (a configured secret or a credential shape), or a listed finance or sensitive-event word. Third parties' details and health or money details outside those lists are not caught; see [the decision](4_decisions.md#the-model-free-guarantee-covers-only-the-redactor-and-the-word-lists). |

Three messages is the whole evidence rule. It is there because one message is weak
evidence of a standing habit, a warning the trial's own reader gave.

## 4. What is kept

`memory/portrait.md`: the portrait, then the lines, with a header giving the date, the
window, the number of messages read, the number left out for no reply and the model.
Each sample number is replaced by a reference to the session and message, in the form
scribe already prints for a message hit, so a reader can open what a claim rests on.

Each run replaces the file. The user does not edit it: what they want kept goes in the
profile's Pinned section, which no job changes.

`scribe memory show portrait` prints it.

Not built: earlier portraits kept as revisions, until someone wants to compare two.

## 5. Into the profile (retired / not built)

Daniel retired this stage on 2026-12-12. Portrait lines are not written into
`profile.md` and are not included in session briefs. The weekly profile job and
explicit preferences remain separate and unchanged. The paragraphs below describe
the retired proposal, not shipped behavior.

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

1. **`prepare`** draws the sample, reads each turn's reply from its transcript, and
   returns the sample with the numbering, or reports that there is too little to read.
2. **`read`** runs the model on the crew named by the plugin config key
   `portrait_crew`, default `sonnet`.
3. **`apply`** runs the checks and writes the file, or returns the reason for one
   retry.

The monthly routine was Stage 3 and was retired on 2026-12-12 before it was built.
No routine is seeded. Stage 1 is run by hand with `orbit run job scribe-portrait`.

### As shipped (stage 1, manual-only)

- **Tools.** `scribe.portrait-prepare` (`read_only`) and `scribe.portrait-apply`
  (`mutating`), served by `scribe plugin call`; the read is the `scribe_portrait_read`
  activity, with `tools: []`. The job's steps are `prepare`, then, unless
  `too_little`, `read`, `apply` and, when apply returns `retry`, `read_retry` and
  `apply_retry` with retry off, as in the weekly profile job. The output schemas are in
  [the output contract](../../0-scribe/specs/output-contract.md#plugin-envelope). Adding
  the tools moved the plugin to 0.4.1.
- **Which turns.** The `messages` table's user rows of the window, leaving out
  group-only rows (a group member's session that was not switched on) and forgotten
  sessions. Lengths count characters after trimming surrounding whitespace. A session
  with no switch has its transcript looked for under each provider. A turn under 20
  characters counts toward the share left out as too short only when it has a reply,
  since that is what "otherwise qualify" means; "left out for no reply" counts turns of
  20 to 500 characters whose reply is missing or fails the checks.
- **The draw.** A seeded Fisher–Yates shuffle (`scribe-tools/src/portrait.rs`), taken
  in shuffled order until 1,000 messages or until the next message would pass 300,000
  characters (its text plus its reply's tail). Stopping at the first message that does
  not fit, rather than skipping it, keeps long messages as likely to be drawn as short
  ones. The seed is the clock port's `seed`, fresh each run; tests fix it.
- **The sample's text.** The opening line is `Left out as too short (under 20
  characters): P% of the N messages that otherwise qualify.`, then for each message
  `[n] YYYY-MM-DD`, `agent: …<reply tail>` and `user: <text>`. A reply's tail is
  redacted, then its whitespace runs are folded to one space and its last 150
  characters kept.
- **Citations.** In the portrait text a citation is `[n]` or `[n, m]` (`#n` is also
  read); a bracket holding anything else is text. Each line also lists its `cites`; a
  line's distinct numbers, from both, must be at least three. Checks run in the order
  shape, unknown citation, thin line, sensitive text. An answer that does not parse
  is `portrait_shape`.
- **The file.** `# Portrait`, then a list giving `date`, `window`, `messages read`,
  `left out for no reply` and `model`, then the portrait, then `## Lines` with one
  `- <line> [<references>]` each. A reference is `session:<id> message:<id>`, the
  session cite and message id a message hit carries; several are joined with `; `. The
  model is the `model` field of Orbit's record of the read when it has one, else the
  crew name.
- **The write.** `apply` journals the replacement in one `Store::write`, audited
  as `memory portrait` with target `memory:portrait`. The file is replaced after
  transaction commit and audit admission; an interrupted replacement is replayed
  by the next memory write. The journal drops portrait content when replay closes it.
  A refusal writes nothing and is not audited as a write. Store formats and the
  schema do not change.
- **Showing it.** `scribe memory show portrait` prints the file, as `kind` `portrait`
  in `--json`; with no file it fails with `memory_not_found` and names the job.

## 7. Stages

1. **Shipped, manual-only: the job and the file.** `scribe-portrait` run by hand,
   writing `memory/portrait.md`, read with `scribe memory show portrait`.
2. **Retired / not built: the lines in the profile.** Portrait lines are not written
   to `profile.md` and do not enter session briefs. The ordinary weekly profile refresh
   remains unchanged.
3. **Retired / not built: the monthly routine.** No routine runs the portrait job.

## 8. Limits and what was not checked

- **One trial, one user, one model, one run.** No second run was made, so how much a
  portrait changes between runs is not known.
- **The trial reader may not have been fully cold.** It ran inside a session that
  carried notes on the owner. It was told to use the messages only, and 20 of its
  citations were checked, but which themes it noticed could have been primed. The job
  here runs with its own prompt and no such notes.
- **The trial read transcripts scribe does not hold.** It used every transcript of one
  provider on one host. The job reads only sessions switched on, which is fewer.
- **A portrait that reads true is not shown to change how agents behave.** Portrait
  lines are not injected into session briefs; whether an agent changes after someone
  explicitly shows them the portrait is not established.
- **The cheapest crew was not tried.**
- **The 20-character minimum was not tried.** The trial read had none; the minimum
  comes from counting what it would have dropped.
- **The store and the reply rule were read, not run.** That the table holds only typed
  turns and cited assistant messages comes from `message::window` and its test. The
  reply rule is tested on fixture transcripts, not on the owner's. The build runs it on
  a few real sessions before the prompt is trusted. A turn typed while the agent was busy
  is a queued command, which the reader keeps as a turn too. The text before it may be
  the middle of a reply rather than its end, and the sample does not tell the two apart.
- **Forgetting does not reach the portrait.** `scribe forget` erases a session's record
  and stored messages. `memory/portrait.md` cites its messages by session and id, and
  nothing here removes or rebuilds it. Stage 1 did not settle how a forgotten
  session's claims leave the portrait: they stay until the next accepted run, which
  draws nothing from that session, or until the user deletes the file. This is open
  for the owner to decide. `scribe memory forget portrait` is refused because it
  does not remove the computed file; delete `memory/portrait.md` directly to remove
  it, or rerun `orbit run job scribe-portrait` to replace it.
- **Third parties and unlisted details are not caught.** The model-free checks match only
  what the redactor masks and what the word lists hold. A third party's identifying
  details, and a health or money detail outside the lists, pass them and rest on the
  model's judgment ([decision](4_decisions.md#the-model-free-guarantee-covers-only-the-redactor-and-the-word-lists)).
- **Cost.** The trial run used about 206,000 tokens, reading the file in parts with a
  tool. One prompt over a 300,000-character sample should be under half of that; this
  is an estimate.
- **There is no loop.** Nothing counts whether a line is holding. A habit that
  persists shows up in the next read, and one that stops falls out of it.

## Task References

- [ORB-34427] — wrote this design.
- [ORB-34455] — set where a turn's reply comes from, after the store was found not to
  hold it.
- [ORB-34440] — built stage 1: the job, the file and `scribe memory show portrait`.
- [ORB-35959] — confirmed manual-only Stage 1 and retired Stages 2–3.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
