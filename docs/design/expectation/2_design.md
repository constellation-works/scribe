---
title: Expectations — Design
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-09
last_validated: 2026-12-08
status: Accepted
feature: expectation
doc_role: design
type: design
summary: How scribe keeps one line of prose per quality saying how a user wants agents to behave — the qualities, the reactions that are evidence, the derive job, when a line is written or changed, declared lines, and the brief block.
tags: [expectation]
paths: ["docs/design/expectation/**"]
related_features: [0-scribe]
related_artifacts: [ORB-34327, ORB-34360]
---

# Expectations — Design

Approved by the owner on 2026-12-08; nothing in this document is built. It covers the whole mechanism
at the level of its big pieces: what is stored, what a model is asked, what
is decided in code, and what an agent reads. Field widths, error codes and
the job's step contracts are left to the build tasks, which follow the
patterns of the memory refresh job
([0-scribe/2_design.md §15.6](../0-scribe/2_design.md#156-the-weekly-profile-job)).
Where the design is heading beyond this is in [3_vision.md](./3_vision.md).

## 1. Qualities

A **quality** is one way an agent's behaviour can vary. It has a name, one
sentence saying what it is about, and two **poles**, each a short phrase.
The texts are given to the labelling model as written, so a quality is
defined by its words and nothing else.

Scribe ships seven:

| Quality | About | Pole | Pole |
|---|---|---|---|
| `length` | how much is said | `shorter` | `fuller` |
| `level` | what the reader is assumed to know | `expert`: keep the full difficulty | `plain`: define terms, build up from the ground |
| `restraint` | how much is added around the request | `lean`: only what was asked | `guarded`: protections, options and extras |
| `autonomy` | who decides the next step | `act`: decide and go on | `ask`: check first |
| `grounding` | what a statement rests on | `checked`: verify before stating | `quick`: answer from what is known |
| `candor` | how bad news is said | `blunt` | `gentle` |
| `challenge` | what the agent does with a weak or unclear request | `hold`: say so, push back | `accommodate`: make the best of it |

Qualities live in configuration (`[expectation.qualities.<name>]`), with the
seven as shipped defaults. A user can switch one off or add their own with
the same three texts. There is no fixed list in code: the seven come from
one person's history and one conversation, and another user's important
quality may be one nobody has named yet.

## 2. Reactions

A **reaction** is a typed user message that follows an agent reply and
pushes the agent toward one pole of one quality. It is the only evidence an
observed expectation rests on.

**Candidates.** Every typed user turn that directly follows an assistant
reply, in a session switched on for memory or named for catalog, with the
exclusions the session pass applies to typed turns (pasted blocks, code,
synthetic and meta turns). Turns over 500 characters are skipped: in the measurement they
were briefs and ideas, not reactions.

**Group consent is not a source.** A turn stored only on group consent
(`group_only = 1`) is never a candidate, and the reply before it is never
read for it: the group stores the human's words alone, for group reads, and
no memory pass reads them. A session that is off and in a group therefore
contributes nothing, and a correction typed in it is not evidence. A
session that is also switched on or named for catalog is read from its own
transcript, as the session pass reads it, so its turns and the replies
before them are candidates whether or not it is in a group. The derive job
never reads group rows to find a reply, never reads a transcript for a
session that has only group consent, and stores no trace of one
([decision](./4_decisions.md#only-sessions-scribe-may-already-read)).

**Labelling.** A model sees the head and tail of the reply and the user's
message, and returns:

- `kind`: `none` (a new instruction, question or idea), `accept`,
  `correct` (the user rejects or corrects the work) or `manner` (the user
  reacts to how the agent behaved);
- for `correct` and `manner`: the `quality` and the `pole` the user pushed
  toward, or `unplaced` with a note of at most ten words when no quality
  fits.

The model is told to prefer `none` when unsure, and it does not see the
current expectations, so it cannot label toward them.

**Corrections count.** A correction of the work is evidence even when it
says nothing about manner. "No need for a compatibility window" is a
`restraint` reaction toward `lean`. The measurement found ten times more
corrections than manner reactions
([decision](./4_decisions.md#corrections-of-the-work-are-evidence)).

**Stored.** One row per labelled candidate: session, message, date, the
model that wrote the reply, kind, quality, pole, note, and the run that
labelled it. The user's text is not copied; it is read from the stored
messages when a reaction is shown. Forgetting a session removes its
reactions.

**Unplaced.** Corrections that fit no quality are counted and their notes
kept, so the user can see whether a quality is missing. Most are not about
manner at all: a wrong fact, a placement, a taste in one design.

## 3. Deriving

One Orbit job, `scribe-expectation-derive`, does setup and upkeep. It
follows the shape of the memory refresh job: a deterministic `prepare`, a
model step with no tools and a fixed output schema, and an `apply` that
checks the answer and writes under the store's write transaction.

1. **Prepare** takes the next batch of unlabelled candidates, at most 200.
2. **Label** returns one label per candidate.
3. **Apply** refuses a label naming an unknown quality or pole and writes
   the rest as reactions, then recounts and applies the rules of
   [§4](#4-stating-and-standing).
4. **Write**, only when a rule says a line must be written or rewritten:
   a model receives the quality's texts, the counts per pole, up to five
   quotes per pole and the current line, and returns the new line.
5. **Apply** checks the line and stores it.

**Setup** is the same job over a sample. `scribe expectation derive
--sample <n>` (default 1,200) draws that many candidates at random from the
user's history as the first backlog; the job works through it in batches.
A sample is enough because the rules in §4 read shares, not totals.

**Upkeep** is a routine, seeded disabled like scribe's others, that runs the
job weekly on candidates newer than its cursor.

**Cost.** The measurement spent about 340 tokens per candidate, labels
included, so a 1,200 sample is about 410,000 tokens. The command itself
calls no model; like `scribe memory refresh` it names the job when a model
step is due.

## 4. Stating and standing

Whether a quality gets a line, and when the line changes, is decided in
code from counts. Only the wording is a model's.

**Stating.** For each quality, over its reactions:

| Reactions | Result |
|---|---|
| fewer than `min_evidence` (5) | no line; the agent keeps its default |
| the smaller pole is under `minority_share` (20%) | a one-sided line |
| otherwise | a two-sided line, which names both edges |

**The line** is at most 200 characters, stands alone, starts with the
quality's name and is phrased against the model's default ("shorter than
your default"). It carries no number and no scale. It describes what the
user wants; it does not command
([decision](./4_decisions.md#an-expectation-is-prose-against-the-default)).

**Standing** is derived from the reactions that arrive after the line was
written, and is never stored:

| Standing | When | What happens |
|---|---|---|
| holding | fewer than `min_evidence` reactions since | nothing; the line stays |
| not holding | `min_evidence` or more toward the same pole since | the line is rewritten once in plainer words; if it recurs, it is shown as not holding |
| overshooting | `min_evidence` or more toward the other pole since | the line is rewritten two-sided |

**Silence keeps a line.** A line that works stops the reactions that
produced it. Age is therefore not a reason to drop it; only reactions the
other way are
([decision](./4_decisions.md#silence-keeps-a-line)).

**Models.** Each reaction records the model that wrote the reply, so
standing can be read per model. A new model that ignores a line shows as
not holding for that model alone. There is one line per quality for all
models.

## 5. Declared expectations

A user can state any line themselves: `scribe expectation set <quality>
<text>`, and `unset` to return it to observation. An agent may run it on
the user's instruction, with its authorship recorded as for any agent
write.

A declared line wins. The derive job never rewrites it and never drops it
([decision](./4_decisions.md#a-declared-expectation-wins)). Reactions on
that quality are still counted and shown beside it: "declared; six
reactions since push toward `accommodate`". That is what a user who chose
discomfort needs. It tells them the choice is biting and leaves the choice
in place.

**A user with no history** has nothing to derive from. The skill tells the
agent to ask about each quality once at setup (one pole, the other, or
leave the default) and to write the answers with `set`. That is text in the
skill and needs no mechanism.

## 6. Reading

**The brief** gains one block after the profile:

```text
## Expectations
How this user differs from your defaults. Adapt to these; they are not
rules, and an instruction or a preference wins.
- length: shorter than your default; lead with the result. [observed]
- level: keep the full difficulty; define a term the user has not used. [observed]
- challenge: say when a request is unclear or weak; do not guess quietly. [declared]
```

A quality with no line is absent. The block is capped at 2,000 characters;
over the cap, observed lines with the least evidence drop first and the
block says `(+k more)`. A declared line is never dropped.

**The command.** `scribe expectation show` lists each quality with its
source, standing, counts per pole and line; `show <quality>` lists its
reactions with date, pole, reply model and the user's words; `show
--unplaced` lists the unplaced notes. All are read-only and take `--json`.

**Beside the profile.** The profile's "How they work" section keeps
describing the user's habits and is not changed. The expectations block is
the place that says how an agent should behave.

## 7. Stages

One at a time; each is used before the next is built.

1. **Declared.** Qualities in configuration, `set`, `unset`, `show` and the
   brief block. No model. A user can tune their agents on the first day.
2. **Derived.** The reactions table, the job and `derive --sample`. Checked
   by running it on the history the measurement used and comparing the
   directions it finds, and by these source examples:
   - an off session in a group, with a typed correction held as a
     group-only turn: no candidate, no reaction row, and no read of its
     transcript for a reply;
   - the same session after `session catalog` names it: the turn and the
     reply before it are a candidate, read from the transcript;
   - a switched-on session in a group: its turns are candidates once, from
     the transcript, not again from group rows;
   - leaving the group, or forgetting the session, removes its reactions
     as for any session.
3. **Kept current.** The routine, standing and the per-model counts.

Not built until a need is seen: a line per model; a report of the user's
own unclear messages ([3_vision.md §2](./3_vision.md#2-open-questions)); a
setup read of every local transcript; proposing a new quality from the
unplaced notes.

## 8. Concerns & Honest Limitations

- **Label accuracy is unmeasured.** The measurement used one labeller per
  message and no agreement check. A wrong label moves a count, and five
  reactions are enough to write a line.
- **The evidence is one person's.** The seven qualities, the thresholds
  and the claim that corrections carry the signal all come from one
  history. `level` and `challenge` have no measured evidence.
- **One-sidedness may be an artefact.** No reaction asked an agent to ask
  first, but agents may never have overshot. Standing would show it; the
  history cannot.
- **A correction can be about the product, not the agent.** "This needs no
  backfill" may be a view of one feature. The labeller cannot always tell,
  and the leak goes into `restraint`.
- **"Your default" differs by model.** One line serves every model, so a
  line right for one may overshoot on another until standing catches it.
- **Nothing binds.** An agent may ignore the block. A line that matters
  enough to bind is a preference, which the user writes; scribe does not
  propose one from an expectation.
- **Two places describe the user.** The profile's "How they work" and this
  block can say overlapping things in different words.
- **The brief grows.** Up to 2,000 characters are added to every session
  start.
- **Thin for a user who switches few sessions on.** Only sessions switched
  on or named for catalog are evidence, not those held on group consent
  ([decision](./4_decisions.md#only-sessions-scribe-may-already-read)).

## Task References

- [ORB-34327] — wrote this design.
- [ORB-34360] — settled that group consent alone is not a derive source.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
