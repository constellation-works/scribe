---
title: scribe — Overview
id: DS-00
owner: claude
created_date: 2026-11-02
updated_date: 2026-12-31
last_validated: 2026-12-31
status: Draft
stage: building
next: S7 discussions unfiled
feature: 0-scribe
doc_role: overview
type: design
summary: A standalone Rust CLI and Orbit plugin that records explicit preferences, catalogs sessions Daniel turns on or names, and lets agents search and manage attributed records through the CLI and one skill.
tags: [scribe]
paths: ["crates/**", "plugin/**"]
related_features: [scribe]
related_artifacts: [ORB-21747, ORB-21744, ORB-21404, ORB-23849, ORB-23892, ORB-25797, ORB-25977, ORB-25980, ORB-25983, ORB-25987, ORB-26214, ORB-26219, ORB-26240, ORB-26256, ORB-26265, ORB-26504, ORB-27638, ORB-27655, ORB-27656, ORB-27657, ORB-27911, ORB-33403, ORB-34327, ORB-34427]
---

# scribe — Overview

scribe is a standalone Rust CLI and Orbit plugin. It records preferences
Daniel explicitly marks, catalogs sessions he turns on or names, and stores
agent-authored records with their authorship. Agents search and manage these
records through the CLI, guided by one skill. Orbit routines keep session
records and proposals current. Scribe replaces the scribe built inside
orbit-office, without the Library, to-dos or calendar around it.

> The design ([2_design.md](./2_design.md),
> [4_decisions.md](./4_decisions.md)) describes the plugin. What is built is
> recorded in its [slice plan](./2_design.md#10-slice-plan) and the status
> notes of its sections; the `stage` and `next` above feed the generated
> [feature board](../FEATURES.md). This overview restates delivery state
> only for the tasks it names.

**Principle (Daniel, 2026-11-20).** "I think scribe's best value is from
providing insights implicitly, rather than explicitly - seamlessly
cataloging things that would've been lost otherwise without any additional
effort. I just turn on scribe, and scribe extracts insights and turn them
into value". For ongoing capture, turning a session on is the one act scribe
asks of him; naming a past session opts that session in as well. A step
that needs him to type, approve or remember has to earn its place. This
widens capture to qualifying material from sessions Daniel chose to
catalog; preferences still require his explicit instruction or checked
approval. What changes and which tasks carry it:
[Directions of 2026-11-20](#directions-of-2026-11-20).

## 1. Directions (Daniel, 2026-11-02)

Quoted verbatim; these are the requirements this design starts from.

- "I don't think auto-backfilling is a good idea. like I said, too noisy. a
  better method is manually specifying which conversation I would like for
  the scribe to catalog. and when there is an explicit tag mention during
  conversations, e.g. #preferences or #decision."
- "I think two should stay separate. \"/scribe on\" catalogs the chat
  session. for the other, we should use \"#scribe add this to decision\" or
  \"#scribe add it to my preference\", and it doesn't catalog the whole
  session and just adds new entry to whatever tag. so, preferences,
  decisions, other tags, are only explicitly added on the instruction of the
  user."
- "I think scribe should be a standalone small orbit plugin. and \"asking\"
  probably better with a decision model; and a routine that checks for
  inconsistencies, outdated record removal, and small model like haiku for
  \"scribe on\"."
- "let's keep #scribe writing. I would rather keep mcp surface small for my
  main agents - they can just have \"ask\" mcp."
- "I just want to make sure that orchestrator agents can ask the scribe on
  anything, e.g. \"can you fetch me last session summary? (works as a
  session handoff)\"."
- "for chat session summaries, we are probably better off using a good
  metadata system in the frontmatter, e.g. tags to filter by" and "same for
  decisions and preferences I suppose".
- "I am trying to graduate to level 4 (1:1:many:many resident orchestrator
  and manager setup), which means the \"agent\" that I will be primarily
  talking to won't be orchestrators anymore. it will be manager, whom I will
  discuss designs, ideas, etc, just like we are doing right now. So, by
  scribing chat sessions, when I mention \"graduate to level 4\", a scribe
  can pull up the session summary on that terminology."
- "I like this kind of setup: knowledgebase/almanac/15-discussions. I used
  to keep selective discussions where we discussed something meaningful.
  and I can reference it later in chats. I want scribe to fill that gap."

Amended 2026-11-20 ([ORB-25980]): `decisions` no longer ships as a tag; a
decision is recorded on its Orbit task or in a feature's `4_decisions.md`
([4_decisions.md](./4_decisions.md#decisions-are-recorded-on-their-orbit-task-not-in-a-shipped-tag)).
Daniel's 2026-11-02 words above are kept as he wrote them.
Amended 2026-11-23 ([ORB-27638]): a decision that outlives one task
returns as a shipped `decision` record, beside `open-item` records for what
waits on Daniel ([2_design.md §18](./2_design.md#18-decisions-and-open-items)).

### Directions of 2026-11-10 ([ORB-23892])

- "limiting each session to 2500 is insufficient for long sessions - e.g.
  after writing first version of the session using all 2500 characters,
  the next update must remove a part of the original. So over multiple
  re-writes, the beginning session's context will get lost, defeating the
  purpose."
- "we should add \"isActive\" field to sessions so that scribe or based on
  configurable duration limit can periodically deactivate stale sessions",
  and "A feature that no longer exists (if it exists in session store)
  should be deactivated."
- "I don't want to keep having to manually search for specific session
  id's to hand to agents; and I am not sure about adding another set of
  MCP tools. so I think a single scribe skill that teaches terminal
  commands will suffice."
- "we need a very simple desktop UI or tmux UI for humans. perhaps tmux
  will be better - having another desktop app will be cumbersome."
- "we need to backfill some of important chat sessions on orbit and scribe
  projects. not everything but certain long ones", then "we don't need to
  go all the way back to aug. those will just add noise. the primary goal
  is to understand the context of existing features, to provide continuity
  ... month of oct will be a good starting point."

### Directions of 2026-11-20

Said in the chief's chat of a formation session ([ORB-25797]), except where
noted. They supersede the 2026-11-02 direction that tags "are only
explicitly added on the instruction of the user" for every tag but
`preferences`.

- The principle quoted at the top of this page.
- To the aide: "we don't really need friction and tasks - they can be
  created via orbit."
- "I think decisions are also weak. we log decisions on the orbit task
  itself mostly, quoting me verbatim."
- Pasting five analysis results from recent sessions: "below are some of
  the things that should be automatically logged into \"findings\". we
  keep forgetting. So I suggest we make these implicit, i.e. have scribes
  add these into findings automatically, instead of explicitly specificying
  them".
- "same for idea - there are probably so many forgotten ideas that never
  got resurfaced. probably mostly bad ideas to begin with but I think it
  would be good to keep them captured automatically."
- On whether preferences should still need his approval: "I agree with the
  explicit for preference."

What he was looking at, measured on his store that day: 4 entries in all
(1 `preferences`, 1 `remind`, 2 `standard`) against 31 cataloged sessions;
none under `task`, `friction`, `decisions`, `finding` or `idea`; and 20 open
proposals, the store-wide cap, so the session pass had asked for no
candidates since 2026-11-17.

| Change | Task | State when filed | Outcome (checked 2026-12-12) |
|---|---|---|---|
| `task` and `friction` stop shipping; work and friction are filed in Orbit | [ORB-25977] | filed, not landed | Landed 2026-11-20; neither ships |
| `decisions` stops shipping; a decision lives on its Orbit task or in a `4_decisions.md` | [ORB-25980] | filed, not landed | Landed 2026-11-20; `decisions` does not ship (the amended row below brought back `decision`) |
| The session pass writes findings itself, verbatim, with no proposal or approval | [ORB-25983] | filed, not landed | Archived 2026-11-21 before it landed: Daniel dropped the `finding` tag in [ORB-26214] ([2_design.md §11.3](./2_design.md#113-the-shipped-tag-set-and-retired-tag-cleanup)); `finding` does not ship |
| The session pass captures his ideas and what became of them, and links near ones | [ORB-25987] | filed, not landed | Archived 2026-11-21 and replaced by [ORB-26265], which was redone as [ORB-26504] ([2_design.md §11.6](./2_design.md#116-idea-capture-after-finding-is-gone)); `idea` has since stopped shipping ([§15.2](./2_design.md#152-tags-are-catchers)) |
| `preferences` keep his typed approval: agents act on them, so a wrong one costs more | none | unchanged | Unchanged: `preferences` ships and its candidates wait for his approval |
| Amended 2026-11-23: a decision that outlives a task is a `decision` record again; open items join it | [ORB-27638], [ORB-27655], [ORB-27656], [ORB-27657] | Records, entry writes, the settling verbs (`entry answer`, `entry close`, `entry list --state`) and reading (the `## Open items` brief part and JSON, the `SessionStart` count, `search` labels) built | Built; `decision` and `open-item` ship |

Two things the principle asks for that no task covers yet:

- **Approving a preference should cost less** than typing
  `#scribe approve <id>`. Four candidates had waited since 2026-11-16.
- **The read side is not measured.** `search` returns ranked hits, but
  scribe does not record whether an entry was later consulted, so it cannot
  tell a useful catalog from a pile.

## 2. Shape

| Part | Does | Model |
|---|---|---|
| `#scribe` marker | The prompt hook marks a typed turn. At Stop, an unresolved marker is handed to the main agent, which records it through the CLI with a checked quote, or records nothing when the line marks nothing. On Claude Code and Codex a refused marker's reason reaches Daniel as a `systemMessage` at prompt time (the agent gets the same echo through `additionalContext`); on Antigravity the reason reaches only the agent at prompt time, and a refused Stop prints `{}` and never asks to continue. | Main agent |
| `/scribe on` and `scribe session catalog` | Catalog the current session or a named past session. The session pass refreshes a header and append-only log from its provider transcript. | Orbit job's crew (while the provider's summary switch was never set), Scribe's local worker via `scribe summary run` (when on), or none (when off) |
| `scribe search` | Ranks entries, session headers and log segments. `--kind message` searches stored turns. Search reads the local store and makes no model or Orbit call. | None |
| `entry`, `proposal`, `memory`, `group`, `brief`, `summary` and `status` | Read and manage entries (including decisions and open items), proposals, memory, session groups, the session-start page, summary switches and status. | None, except `scribe summary run` and `scribe status --check`, which invoke Scribe's local confined worker |
| Orbit plugin | Its jobs call the plugin's prepare/apply tools; the manifest sets every tool's `mcp_scope` to `none`. | Orbit runner (while the relevant summary switch was never set) |
| Backfill by name | `scribe transcript list --since 2026-12-01` lists uncataloged provider transcripts whose span reaches that day or later (`--since` is required). Daniel catalogs his pick by typing `/scribe catalog <id>` in a Claude Code or Antigravity prompt, which records him as the author. An agent catalogs one with `scribe session catalog <id> --author <NAME>`; the CLI requires the author name. | Orbit job's crew (while the provider's summary switch was never set), Scribe's local worker via `scribe summary run` (when on), or none (when off) |

When an entry attributes words to Daniel, it cites his typed turn and keeps
the checked quote; agent-authored records identify their author. The plugin
does not expose its tools over MCP. The `ask` command was removed
([ORB-27911] removed `ask` and the tmux popup; see the [removal decision](./4_decisions.md#ask-the-orbit-task-search-and-the-tmux-popup-are-removed));
agents use the CLI to search and manage records. A session record has a
rewritable header over an append-only log of segments, and an inactive
session is hidden rather than removed.

### Out of scope

- Binding anything Daniel did not mark: no inference of **preferences**
  from behaviour; a preference binds agents only once he approves it. Pass and
  catalog windows may still write non-binding collector entries directly under
  configured `write`-route catchers ([specs/catchers.md](./specs/catchers.md)),
  authored by `scribe:session-pass` (never user-backed).

  Amended 2026-11-21 ([ORB-26219]) for **descriptive memory only**: the
  session pass writes memory items (`profile`, `projects`, `working`, `now`,
  `milestones`) from his typed turns in sessions he switched on, with his
  verbatim quotes and no approval step
  ([2_design.md §13](./2_design.md#13-memory-profile-projects-working-now-and-milestones-proposed)).
  The owner, in the chief's chat of 2026-11-21, asked for a holistic memory,
  covering a user profile, interests, projects and working preferences, and
  for scribe's role to be expanded to manage it. A memory item describes; it
  never binds an agent. A recurring `working` item reaches `preferences` only
  as a candidate he approves
  ([4_decisions.md](./4_decisions.md#scribe-keeps-a-descriptive-memory-the-pass-writes-without-approval)).
- A desktop or web UI. The CLI and the SessionStart line are the views
  (the tmux popup was one until [ORB-27911] removed it; see the [removal decision](./4_decisions.md#ask-the-orbit-task-search-and-the-tmux-popup-are-removed)).
- Scanning or cataloging sessions on scribe's own initiative. Backfill
  catalogs only sessions Daniel names.

  Amended 2026-11-21 ([ORB-26240]) for **interactive sessions only**, then
  parked by [ORB-26256]: the proposal would have fed the personal memory
  base from every session a human types in and, when it was not switched on,
  left a light catalog entry (title, date, short summary), unless he typed
  `/scribe private`
  ([2_design.md §13.12](./2_design.md#1312-a-personal-base-and-a-work-layer-per-session),
  [§13.15](./2_design.md#1315-what-a-session-that-is-not-switched-on-leaves)).
  The owner, in the chief's chat of 2026-11-21, approved the personal base,
  and a light entry for sessions not switched on. Work sessions stay chosen
  one by one with `/scribe on`; backfill still catalogs only sessions he
  names; headless runs are never read.
- Tasks, calendars and the Library: orbit-office keeps those.

## 3. Core concepts

- **Tag** — a named record category supplied by scribe or configured with aliases.
- **Entry** — a stored record with content, an author, status and provenance;
  some entries also carry a checked quote or structured decision, open-item
  or handoff fields.
- **Session record** — the one catalog record of a session Daniel turned on
  or named: a header (title, summary, goals, next) over a log of segments.
- **Segment** — one sealed or open stretch of a session record's log, cited
  `session:<id>#<n>`.
- **Author** — who wrote an entry or proposal: the user (`#scribe`), an agent
  (the CLI) or scribe's routine.
- **Proposal** — a consistency finding ("B supersedes A", "A is stale")
  waiting for Daniel's approval.

Full definitions: [references/glossary.md](./references/glossary.md).

## 4. Questions settled by this design

Each was open when the repository was created; each is now a decision Daniel
can override.

| Question | Decision |
|---|---|
| Whether superseded entries are ever removed, or only hidden (the directions say "outdated record removal") | [Superseded and stale entries are hidden, not removed](./4_decisions.md#superseded-and-stale-entries-are-hidden-not-removed) |
| Storage and search | [The SQLite store and its exported document formats](./specs/store.md); [`scribe search` ranks entries and session records in memory with no persisted index](./4_decisions.md#ask-ranks-in-memory-with-no-persisted-index), and stored turns (`--kind message`) through the store's FTS5 index |
| The migration from the orbit-office scribe (its v1 and v2 records) | [No migration of orbit-office scribe records](./4_decisions.md#no-migration-of-orbit-office-scribe-records) |
| Which tags ship by default | [The shipped tag definitions](./specs/store.md) |

## 5. At a glance

This folder is the design for scribe as a whole (`DS-00`). Every mechanism built so
far is designed here. The withdrawn portrait is archived and is not part of the
product. Where it is heading is in [3_vision.md](./3_vision.md).

Feature folders:

- [Worker](../worker/1_overview.md) (accepted, building) lets Scribe save typed messages by
  hook and run its own confined summaries, without Orbit.
- [Context catalog](../_archived/context-catalog/1_overview.md) (removed in 0.9.0):
  `scribe context` and its index of references. Search found more.
- [portrait](../_archived/portrait/1_overview.md) (withdrawn, 2026-12-19): a model's
  cold read of the user's own typed messages. The job, the plugin tools and
  `memory show portrait` are removed. The design history stays in the archive.

| Concern | Where it lives | Slice |
|---------|--------------------|-------|
| Entries, proposals, memory and the store | `crates/scribe-core/src/app/{entry,proposal,memory}/`, `crates/scribe-store/` | S1, later slices |
| `#scribe` markers and capture | `crates/scribe-core/src/app/hook/`, `crates/scribe/src/command/hook/` | S2, S3, §14 |
| `/scribe on`, catalog and session passes | `crates/scribe-core/src/app/{session,hook}/`, `crates/scribe-tools/src/transcript/`, `crates/scribe/src/command/session/` | S4, S14 |
| Session links (`spawned_from`, `continues`) | `crates/scribe-core/src/app/session/rule/control.rs`, `app/hook/scribe_command.rs`, `crates/scribe-store/`, `command/session/` | ORB-23849 |
| Orbit plugin tree | `plugin/.orbit-plugin/` | S5 |
| Claude Code hooks package | `plugin/claude-code/` | S2 |
| Store format 4: session header and log, `active`, authors (the tags store is S12) | `crates/scribe-store/src/contract/{session,record}.rs`, `app/session/rule/activity.rs`, `crates/scribe-store/` | S8 |
| Segment-writing passes (`session rebuild` removed) | `crates/scribe-core/src/app/session/rule/pass.rs` | S9 |
| Deactivation routes | `crates/scribe-core/src/app/session/activity.rs`, `command/session/activity.rs` | S10 |
| `scribe search`, filters and id prefixes | `crates/scribe-core/src/app/search/`, `crates/scribe-store/src/repository/id.rs`, `crates/scribe/src/command/search.rs` | S11 |
| Agent write verbs, groups and authorship | `crates/scribe-core/src/app/{entry,tag,proposal,group}/`, `crates/scribe/src/command/` | S12, later slices |
| The `scribe` skill | `skills/scribe/`, synced to `plugin/claude-code/skills/scribe/` | S13 |
| `session catalog`, `transcript list/show` | `command/session/catalog.rs`, `command/transcript.rs` | S14 |

## Task References

- [ORB-21747] — designed the standalone scribe plugin.
- [ORB-34327] — designed expectations, the first feature folder, since withdrawn.
- [ORB-34427] — designed the portrait, which replaced expectations.
- [ORB-35959] — retired portrait Stages 2–3, leaving Stage 1 manual-only.
- [ORB-38977] — withdrew the portrait: the job, the plugin tools and `memory show portrait`.
- [ORB-21744] — the orbit-office scribe redesign this plugin supersedes (archived).
- [ORB-21404] — the on-call task the scribe redesign was spawned from.
- [ORB-23849] — session links between session records.
- [ORB-23892] — designed S8–S14: session header and log, the `active`
  flag, the CLI agent surface and skill, the tmux popup, backfill by name.
- [ORB-25797] — the formation session in which Daniel gave the 2026-11-20
  directions.
- [ORB-25977] — stop shipping the `task` and `friction` action tags.
- [ORB-25980] — stop shipping the `decisions` memory tag.
- [ORB-25983] — the session pass writes findings itself (archived, never landed).
- [ORB-25987] — the session pass captures ideas and their outcome (archived, never landed).
- [ORB-26214] — designed claims with context, per-tag capture rules, and dropping `remind` and `finding`.
- [ORB-26219] — designed the descriptive memory and amended the out-of-scope rules for it.
- [ORB-26240] — amended the out-of-scope rules for interactive sessions, and the personal base and light catalog entries.
- [ORB-26256] — parked the ORB-26240 proposal for the personal base and light catalog entries.
- [ORB-26265] — the first rebuild of idea capture, replacing ORB-25987 (archived).
- [ORB-26504] — the redo of ORB-26265 that built idea capture.
- [ORB-27638] — designed the `decision` and `open-item` records.
- [ORB-27655] — built the decision and open-item entry records.
- [ORB-27656] — built open-item answer, close and state commands.
- [ORB-27657] — added open items to the brief and labels to search.
- [ORB-27911] — removed `ask`, the tmux popup and in-process model calls.
- [ORB-33403] — moved this folder to `0-scribe`, gave it the id `DS-00` and added the outcome to the vision.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
