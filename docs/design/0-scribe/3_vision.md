---
title: scribe — Vision
owner: claude
created_date: 2026-11-02
updated_date: 2026-12-19
last_validated: 2026-11-02
status: Draft
feature: 0-scribe
doc_role: vision
type: design
summary: Where scribe is heading — a person names the outcomes they want from their records and scribe shapes itself to deliver them — with the open questions and what scribe deliberately leaves out.
tags: [scribe]
paths: ["crates/**", "plugin/**"]
related_features: [scribe]
related_artifacts: [ORB-21747, ORB-21744, ORB-23892, ORB-26219, ORB-26240, ORB-26256, ORB-27911, ORB-33403]
---

# scribe — Vision

This page is the direction scribe is built toward. The design in
[2_design.md](./2_design.md) may change; it changes toward this. Section 1
states the direction the owner set on 2026-12-06, in this document's words;
the owner's own wording is kept in the private record. It is far off, and
scribe starts simple and takes one step at a time. The open questions in
section 2 are
speculative, and passages marked as answered or amended record decisions
already made. The implementation plan is in the
[slice plan](./2_design.md#10-slice-plan).

## 1. Outcome

An agent centres itself on what it reads. How well it does so depends on the
quality, the relevance and the availability of that text. Orbit learned this
about code and its documentation; scribe is where it holds for a person and
their work.

A person names the outcomes they want from scribe, and scribe shapes itself
into the structure that best delivers them. Two examples of an outcome:

- My agents know and understand me, and what is going on in my life.
- The decisions, reasons, goals and expectations of one discussion reach
  wherever they are needed without being carried there, and stay available
  as a reference.

At setup the person tells an agent what they want from scribe, and the agent
adjusts the configuration to match. Supporting a wide range of outcomes, and
combinations of them, needs behaviour that can be tuned finely, through
granular controls.

What scribe holds is the record, kept where an agent that needs it can read
it. Carrying a directive, a request or a report from one seat to another is
Formation's.

## 2. Open Questions

1. **Other providers.** Claude Code and Codex use provider hooks.
   Antigravity is a supported, transcript-only provider
   ([4_decisions.md](./4_decisions.md#antigravity-is-a-transcript-only-provider)).
   Any further provider would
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
   then read Claude Code and Codex sessions; Antigravity has since joined
   them as a supported, transcript-only provider
   ([4_decisions.md](./4_decisions.md#antigravity-is-a-transcript-only-provider)).
   Daniel, of a regular user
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

10. **Outcomes and controls.** Which outcome does scribe shape itself for
    first, and which controls does that one need?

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
- orbit: `docs/design/plugins/1_scope.md`, `docs/design/routines/2_design.md`,
  and the lesson section 1 opens with,
  `docs/design/0-orbit/references/lessons/L07-the-codebase-is-living-documentation.md`.

## Task References

- [ORB-21747] — designed the standalone scribe plugin.
- [ORB-21744] — the orbit-office scribe redesign this plugin supersedes (archived).
- [ORB-26219] — designed the descriptive memory and amended the out-of-scope section (now §3) for it.
- [ORB-26240] — amended the out-of-scope section (now §3) and question 9 for the personal base and light
  catalog entries.
- [ORB-27911] — removed `ask`, the tmux popup and in-process model calls.
- [ORB-33403] — added the outcome in §1 and removed the Prior Work and What May Be Distinctive sections.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
