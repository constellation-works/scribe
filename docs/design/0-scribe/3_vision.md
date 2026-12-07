---
title: scribe — Vision
owner: claude
created_date: 2026-11-02
updated_date: 2026-12-06
last_validated: 2026-11-02
status: Draft
feature: 0-scribe
doc_role: vision
type: design
summary: Where scribe is heading — a person says a thing once and every later agent session knows it and can cite it — with what done looks like, the smallest version that proves it, the open questions and what scribe deliberately leaves out.
tags: [scribe]
paths: ["crates/**", "plugin/**"]
related_features: [scribe]
related_artifacts: [ORB-21747, ORB-21744, ORB-23892, ORB-26219, ORB-26240, ORB-26256, ORB-27911, ORB-33403]
---

# scribe — Vision

This page is the direction scribe is built toward. The design in
[2_design.md](./2_design.md) may change; it changes toward this. Section 1 is
a draft that Daniel has not reviewed. The open questions in section 2 are
speculative, and passages marked as answered or amended record decisions
already made. The implementation plan is in the
[slice plan](./2_design.md#10-slice-plan).

## 1. Outcome

A person who works through agent sessions says a thing once. Every later
session, of any supported provider, starts knowing it and can cite the words.
No record attributes to them words they did not type.

**What it is.** The record of what one person said, decided and worked on,
kept on their own machine: preferences they marked, sessions they switched on,
handoffs between sessions, and a descriptive memory. Each record of their
words names the typed turn it came from, and the quote is checked against
that turn. Agent-written records carry the agent's name.

**Who it is for.** Daniel first, across Claude Code, Codex and Antigravity
sessions. Then a regular user of Claude Code or Codex who wants a memory that
stays on their machine.

**What it is not.** Section 3 lists what scribe leaves out and why: nothing
binds an agent that the person did not mark, there is no desktop or web UI,
scribe does not catalog sessions on its own initiative, and it holds no
tasks or calendars. There is no hosted server
([decision](./4_decisions.md#scribe-reads-claude-code-and-codex-sessions-only)).

**What done looks like.**

1. A preference typed once is followed in a later session of another
   provider with no reminder, and the entry cites the typed turn.
2. After a clear or in a new session, the brief and the last handoff let the
   agent continue, and the person does not retype the context.
3. "Did I say that?" has an answer from `scribe search`: a verbatim quote
   with its citation, or a plain statement that nothing was captured.
4. Every entry in the person's name passes the quote check against its
   source turn. An agent's summary is never shown as their words.
5. Someone who is not the author installs scribe and gets the first three
   lines without a hosted service.

**The smallest version that proves it.** The first release, used for two
weeks by one person other than its author. If their second week's sessions
start from a brief they did not have to write, lines 1 to 3 hold outside the
machine scribe was built on. Lines 1 to 4 can be checked on Daniel's store
today; line 5 cannot.

**What would change the direction.**

- The claims queue grows faster than it is settled. Then approval one claim
  at a time is the wrong unit (question 5).
- Search keeps missing paraphrases, so answers of "not captured" are wrong
  often enough to stop being trusted (question 3).
- A regular user's sessions live with a provider scribe cannot read.

## 2. Open Questions

1. **Other providers.** Claude Code and Codex use provider hooks.
   Antigravity supports local transcript reads. Any further provider would
   need a hook or transcript contract that preserves typed provenance.
2. **Two hosts.** Sessions run on the Mac and on dk-server-1, each with its
   own `~/.scribe`. Should one host own the store and the other forward
   `#scribe` writes to it (over the SSH transport Daniel already uses), or
   should `scribe search` read both? Either changes the provenance story.
3. **Retrieval beyond BM25.** When paraphrase misses start to show up in
   `scribe search`, is a query-expansion step (which keeps the store
   index-free) enough, or does the store need
   embeddings and a persisted index after all
   ([4_decisions.md](./4_decisions.md#ask-ranks-in-memory-with-no-persisted-index))?
4. **Importing orbit-office decisions.** An opt-in, one-shot importer could
   turn each human-decided ledger line with a verbatim quote into a
   proposal Daniel approves one by one. Is that worth building, given
   [the no-migration decision](./4_decisions.md#no-migration-of-orbit-office-scribe-records)?
5. **Where Daniel reviews.** Proposals are listed at session start and
   settled with `#scribe approve`. If the queue grows, does it want a
   digest (an Orbit notice, a mail through orbit-decision-mail) rather than
   a session-start line?
6. **Session records as evidence.** Session headers and segments are model
   summaries. `scribe search --kind message` can already find stored
   transcript turns. Should a summary hit also link to the turns it covers?

7. **A view for humans.** The tmux popup was removed (ORB-27911): Daniel
   called it "just bad way to do things". If a human view is wanted again,
   it starts from what he needs to see, not from the popup.
8. **Box workers and the agent surface.** The `scribe` skill serves Mac
   sessions only. If box workers need scribe, does that wait for a
   cross-host store (question 2), or does the skill learn to reach the Mac
   over SSH?
9. **Memory for a user who lives elsewhere.** Answered 2026-11-21: scribe
   then read Claude Code and Codex sessions only. Daniel, of a regular user
   ("She is bounded to chatGPT and resistant to change because of
   memory"), then: "no hosted server - I am not managing other's memory.
   claude code and codex support only then. so be it". There is no
   ChatGPT-export import, app connector or hosted server, as future work
   or otherwise ([4_decisions.md](./4_decisions.md#scribe-reads-claude-code-and-codex-sessions-only)).
   The third route, always-on capture of a session that is not switched on
   with `/scribe private` as the off switch, was designed for the sessions
   scribe already reads
   ([2_design.md §13.12](./2_design.md#1312-a-personal-base-and-a-work-layer-per-session))
   and is parked, with its personal base, light catalog entries, `people`
   and recurring dates
   ([4_decisions.md](./4_decisions.md#the-personal-base-people-recurring-dates-and-light-catalog-entries-are-parked)).

## 3. Deliberately Out of Scope

- Binding anything Daniel did not mark: no inference of **preferences**
  from behaviour, and no tag entries from session passes; a preference
  binds agents only once he approves it.

  Amended 2026-11-21 ([ORB-26219]) for **descriptive memory only**: the
  session pass writes memory items (`profile`, `projects`, `working`, `now`,
  `milestones`) from his typed turns in sessions he switched on, with his
  verbatim quotes and no approval step
  ([2_design.md §13](./2_design.md#13-memory-profile-projects-working-now-and-milestones-proposed)).
  Daniel, chief's chat, 2026-11-21: "I think we should expand scribe's role
  to manage memory system … What we are lacking is a holistic memory, e.g.
  user profile, interests, projects, working preferences, etc." A memory
  item describes; it never binds an agent. A recurring `working` item
  reaches `preferences` only as a candidate he approves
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
  Daniel, chief's chat, 2026-11-21: "I am fine with using personal as the
  base", and to a light entry for sessions not switched on: "Yes, light
  entry". Work sessions stay chosen one by one with `/scribe on`; backfill
  still catalogs only sessions he names; headless runs are never read.
- Tasks, calendars and the Library: orbit-office keeps those.

## 4. References

**Project-internal**

- [1_overview.md](./1_overview.md), [2_design.md](./2_design.md),
  [4_decisions.md](./4_decisions.md)

**External**

- orbit-office: `docs/design/office/specs/scribe.md`,
  `docs/design/claude-code-scribe/4_decisions.md`,
  `app/packages/server/src/features/scribe/contradictions.ts`.
- orbit: `docs/design/plugins/1_scope.md`, `docs/design/routines/2_design.md`.

## Task References

- [ORB-21747] — designed the standalone scribe plugin.
- [ORB-21744] — the orbit-office scribe redesign this plugin supersedes (archived).
- [ORB-26219] — designed the descriptive memory and amended the out-of-scope section (now §3) for it.
- [ORB-26240] — amended the out-of-scope section (now §3) and question 9 for the personal base and light
  catalog entries.
- [ORB-27911] — removed `ask`, the tmux popup and in-process model calls.
- [ORB-33403] — added the outcome in §1 and removed the Prior Work and What May Be Distinctive sections.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
