---
type: guide
summary: List scribe's command lines, and explain how ids and prefixes work and what an id that matches nothing does.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who runs scribe by hand or from an agent and wants the exact commands
question: which commands does scribe have, how do I name an entry or session by id, and what happens when an id matches nothing?
---

# Commands

This page lists the `scribe` command lines for entries, tags, proposals, sessions, memory, search and transcripts, for anyone who runs them by hand or from an agent, then explains ids and prefixes.

- [The command list](#the-command-list)
- [Search](#search)
- [Ids and prefixes](#ids-and-prefixes)
- [An id that matches no session](#an-id-that-matches-no-session)
- [Agent notes and repeated writes](#agent-notes-and-repeated-writes)

## The command list

These are the lines `scribe --help` and each command's `--help` document.
`<id>` is an id or a unique prefix of at least four characters. `--author` is
the agent name on a write; the reserved names are `user`, `daniel` (the retired
name for the user, still refused), `scribe`, `consistency`, `session-pass` and
`tag-retired`.

```sh
scribe entry list --tag preferences --status active
scribe entry list --topic ci --limit 10
scribe entry list --since 2026-10-01 --until 2026-10-31 --author-kind user
scribe entry list --related task:<id> --related pr:<owner>/<repo>#<n>
scribe entry list --tag standard --after 2026-11-15T09:00:00Z --window --json
scribe entry show <id> --json
scribe entry show <id> --window
scribe entry add --tag preferences --author opus 'Use the stable API'
scribe entry add --tag preferences --author opus --related session:<id> --quote '<their words>' --spoken 'The user prefers short updates.'
scribe entry add --tag standard --author opus --related session:<id> --quote '<quoted words>' 'Name the unit in every size'
scribe entry add --tag decision --author opus --decided-by user --quote '<their words>' --related session:<id> --related task:<id> 'Keep the stable API'
scribe entry add --tag open-item --author opus --asked-by 0-chief --blocked 'Local checks' --answer-in hand 'Restart the dashboard'
scribe entry list --tag open-item --state open --state answered
scribe entry answer <id> --author opus --quote '<their words>' --related session:<id>
scribe entry close <id> --author opus --decision <id>
scribe entry close <id> --author opus --note 'Restarted; nothing lasting'
scribe entry pickup <id> --author standards-intake --result task:<id>
scribe entry update <id> --author opus --add-topic api
scribe entry retire <id> --author opus --reason 'No longer applies'
scribe entry retire <id> --author opus --reason 'The user asked' --session <id> --instruction '<their words>'
scribe entry forget <id> --author opus --session <id> --instruction '<their words>' --confirm
scribe tag list
scribe tag add notes --author opus --description 'Agent notes'
scribe tag update notes --author opus --add-alias note
scribe proposal list --state open --author-kind scribe
scribe proposal list --entry <id> --since 2026-11-01
scribe proposal add --kind stale --older <id> --reason 'Review needed' --author opus
scribe proposal update <id> --author opus --reason 'New evidence'
scribe proposal settle <id> --approve --author opus
scribe proposal settle <id> --reject --author opus --session <id> --instruction '<their words>'
scribe session list --project scribe
scribe session list --since 2026-11-01 --status final --topic store --topic release
scribe session show <id> --log
scribe session show <id> --json
scribe session pass --json
scribe session pass --session <id> --json
orbit job run scribe-session-pass --input 'sessions=["<id>"]'
scribe session rebuild <id> --author <name> --confirm
orbit job run scribe-session-rebuild --input '{"session":"<id>","author":"<name>","confirm":true}'
scribe session catalog <id> --author <name>
orbit job run scribe-session-catalog --input '{"session":"<id>","author":"<name>"}'
scribe session deactivate <id> --author opus --reason 'the feature was removed'
scribe session activate <id> --author opus --pin
scribe brief
scribe memory show
scribe memory refresh
scribe memory prepare --json
scribe search "merge policy" --kind session --since 2026-11-01
scribe search "merge queue" --kind message
scribe consistency scan --json
scribe --provider codex transcript list --since 2026-10-01 --min-turns 1 --json
scribe --provider codex transcript show <id> --json
```

`scribe session list` shows the newest session first, by when it was last
updated (ties by id), in the table, piped output and `--json`; `--limit N`
keeps the N most recently updated.

## Search

`scribe search` finds records by their words, with no model call. The Orbit
plugin runs the routines ([install](../../plugin/.orbit-plugin/README.md)).

## Ids and prefixes

A session id may be given as a unique prefix of at least four characters
wherever a command or a typed `#scribe` or `/scribe` line takes one: `session
show 7c2b`, `--related session:7c2b`, `#scribe forget 7c2b`. A terminal `session
list` (flat or `--tree`) and `transcript list` table print each session id as
its shortest prefix that no other session in the store shares, at least eight
characters (the first group of a Claude Code UUID), and a prefix printed there
is accepted back. A terminal `group show` and `mark list` print a cataloged
session as its `s-<n>` alias instead. Piped output prints that alias for every
listing. A session with no alias shows its shortest prefix instead. An alias
such as `s-3` is accepted back as a session id. `--json` keeps the full
provider id. A prefix that matches several sessions is refused with
`id_ambiguous` and the matching ids, and nothing changes. A record written from
a prefix stores the full id, and a command that changes something names it.

## An id that matches no session

What an id that matches no session does depends on what the command does with
it:

The manual-link row reports the hook process exit and its audited refusal code.

<!-- session-id-outcomes:start -->
| Case | Outcome | Exit | Error code |
| --- | --- | --- | --- |
| Unmatched related reference on entry add | Success; retain the literal reference | 0 | — |
| Manual link to an unknown session | Refused; no link or switch changes | 0 | `link_unknown_session` |
| Pass for an unmatched session | Refused as not switched on | 1 | `session_not_on` |
| Instruction lookup with no matching transcript | Refused when transcript is absent | 1 | `instruction_not_found` |
| Instruction lookup by unique uncataloged transcript prefix | Success; citation stores the full session ID | 0 | — |
| Instruction lookup by ambiguous transcript prefix | Refused; no entry changes | 2 | `id_ambiguous` |
<!-- session-id-outcomes:end -->


- A command that acts on a session the store knows refuses it with a not-found
  error (`session_not_found`) and changes nothing: `session show`, `session
  activate`, `session deactivate`, `session rebuild` and `#scribe forget`.
- `session pass --session <id>` refuses it as not switched on
  (`session_not_on`).
- The `/scribe link <id>` and `/scribe on --from <id>` resolvers keep an
  unmatched target as typed, but the final link check requires an otherwise
  valid target known by a session record or switch. Otherwise it refuses with
  `link_unknown_session` and changes no link or switch; a target known by a
  switch can be linked before its record is cataloged. `/scribe group add
  <slug> <id>...` keeps unmatched member ids as typed; those members need not
  have been cataloged.
- `scribe memory ack <now-id> --session <id> --author <name>` accepts and records
  the supplied id even when it has no cataloged session.
- An instruction check resolves `--session <id>` as a unique prefix across
  stored sessions and local transcripts, including uncataloged sessions. If
  there is no match, it keeps the id as typed for transcript lookup. If there
  is no matching transcript on this host, the check returns
  `instruction_not_found`. The transcript file's provenance is checked before
  its bytes are read or its Codex source is classified: a path that is not
  under this host's transcripts root or not named for the session, a provider
  that does not match `--provider`, a link, a file that is not regular, a file
  another user owns, or a file with a group or other write bit returns
  `instruction_not_found`. So a group-writable Codex `exec` rollout returns
  `instruction_not_found`, and the same rollout private to this user returns
  `not_interactive`. For Codex, before parsing the rollout or comparing its
  `session_meta` id with the requested id, scribe requires a
  `session_meta.payload.source` of `cli` or `vscode`; a missing or unsupported
  source, including a rollout with no `session_meta`, returns
  `not_interactive`. After an allowed source, a rollout that fails parsing or
  identifies another session returns `instruction_not_found`. A genuine I/O
  error finding or reading a transcript is `io_error`. Other noninteractive
  sessions, such as a private Codex `exec` rollout, return `not_interactive`.
- A `session:<id>` reference is not a lookup. `--related` on `entry add` and
  `entry update --add-related` keeps an id that matches no session as written:
  `entry add --tag preferences --related session:abcd` succeeds on a store with
  no session `abcd`, because the session may never have been cataloged.

## Agent notes and repeated writes

An agent's own notes have no typed-turn citation. `scribe search` labels them
`agent note (<name>)`. Repeating an unchanged write prints the record with
`nothing changed` on stderr and writes no audit event.
