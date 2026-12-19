# Session groups

Contents:
- [Group commands](#group-commands)
- [Project groups](#project-groups)
- [Corrections](#corrections)

A group is a named piece of shared work across the sessions on this host. Its
id is `g-<n>`. Use its id, a unique prefix, or a project group slug wherever
a command takes a group selector.
In Codex or Antigravity, put `--provider codex` or `--provider antigravity`
before `group` (`<provider>` in SKILL.md) so scribe can find the calling session
and read its transcript for quote checks.

## Group commands

- **Open.** `scribe --provider <provider> group open --title '<title>' --kind <kind> [--project <project>]
  [--related <ref>] --quote '<their words>'`, with `--related` repeated for each
  task, PR or repository. Open a group only when the human asks: the quote must
  be a verbatim span of one of the human's typed turns in this session.
- **After opening.** Opening warns about any other open group in the project.
  The opener joins separately to take a seat. Opening stores the opener's
  earlier typed turns; they read as part of the group once it holds a seat.
- **Join.** Run `scribe group join <id> --as <seat> --author <name> [--role <role>]`
  in the session that joins, under its own `--author`. Join when the human names
  the group and seat, or when the brief that started the session names them. A
  new seat takes `--role`, which defaults to the seat name and then stays fixed.
  A role is one line of at most 128 characters, such as `captain` or
  `copy editor`; tabs and line breaks are refused.
- **Project group seat.** For a project group, omit `--as` and `--role` to take
  the automatic seat: the 8-character short session id, then the full session
  id, then the full session id with a numeric suffix (`-2`, `-3`, ...; an id
  longer than 116 characters contributes only its first 116). It never
  displaces a seat already held. If this session already holds a seat,
  `group join` without `--as` keeps that seat. The role is `member`.
- **Seat changes.** A session holds one seat at a time; joining the seat it already holds changes
  nothing. A seat held by another session is refused (`seat_occupied`) unless
  its holder has been idle for a day or, in Claude Code, this session was cleared
  from that holder. Pass `--replace`, which takes the seat from its holder, only
  when the human says so. A closed group takes no members.
- **Replaced seat.** A session another session has replaced on its seat is refused
  with or without `--replace`, which does not apply to it. It must run
  `scribe group leave` before rejoining.
- **Leave.** `scribe group leave` takes the calling session off its seat and
  drops the seat when nobody else holds it. Run it when the human asks. It also
  deletes this session's turns held only on group consent (turns it also
  catalogues stay) and clears the group's closing summary if it has one.
- **Seats across a refresh.** In an interactive Claude Code session, a start
  after a clear takes over the seat of the session it was cleared from, under
  that session's author, when that session was the seat's newest transcript and
  the group is still open. The new session holds the seat from then on, and the
  old one holds nothing. Its start context says which seat it holds. The start
  does not switch recording on.
- **Missing seat after a refresh.** If the predecessor is unknown, ambiguous or
  holds no open seat, nothing is inherited and the context says to re-run
  `scribe group join`. Codex inherits nothing. A new chat joins again, and
  until the old transcript is a day idle that join needs `--replace`, which
  the human must ask for.
- **Stored turns.** While the group is open, a member's typed turns are stored.
  Stored turns contain the human's words only and are group-only: no memory
  pass reads them and they make no catalog entry, since a session pass reads
  the transcript, not these rows.
- **Earlier turns.** `group open` and `group join` also store the session's
  own earlier typed turns, from the first line of its transcript, so the line
  that started the work is kept. Capture continues after them, storing none
  twice. A `--replace` or clear successor stores its own earlier turns only.
  `/scribe group add` also backfills eligible older typed turns.
- **Backfill existing seats.** `scribe group backfill <id>` stores eligible earlier typed turns from each current holder’s checked transcript without a model call or changing capture cursors. It reports counts per seat and in total.
  - **Skipped.** Counts turns already stored and turns excluded by a restored holder’s cutoff. On V19-upgraded stores, a missing later membership can conservatively mark a never-displaced holder as restored, so the cutoff excludes its pre-join turns too.
  - Unavailable or refused transcripts are named separately. The command refuses closed groups; repeating it stores nothing twice.
- **Capture exclusions.** Scribe excludes assistant turns, harness and
  `/scribe` control lines, pasted blocks, fenced code, and turns with a
  finance or sensitive-event word. It also excludes peer, agent and
  scheduled messages, including `<teammate-message>`, `<agent-message>`,
  `<scheduled-prompt>`, task notifications and any turn with an agent origin.
- **Capture mechanism.** Scribe redacts stored text. Storing takes no model call
  and creates no session record or switch.
- **Reading.** `scribe group show <id> --json` gives one group: its title, kind,
  project, times, related references, closing summary if closed, and each seat's
  role, its transcripts in join order and its newest handoff id.
- **Roster.** `scribe group list --json` lists groups newest first with their rosters. The
  brief's `## Last group` names the project's newest group. Read a handoff
  with `scribe entry show <id>`.
- **Scoped reads.** Limit reads to member sessions with `--group <id>` on
  `search`, `entry list` and `session list`.

  Start message searches with at most five hits. After reviewing them, raise
  `--limit` for a broader search while keeping the same `--group <id>` filter.

  ```sh
  scribe search "<words>" --kind message --group <id> --limit 5 --json
  ```
- **Citing.** Cite a group as `g-<n>`. Its closing summary is an account the
  closer drafted from evidence, not the human's words. Quote the human only from a
  stored-turn hit titled `(user)`, citing its `session:<id>`.
- **Close.** When the human asks, run `scribe group evidence <id> --json` from the opening session or current holder of the opener's seat. Draft a summary from that evidence and use its returned canonical `id` in `scribe group close <id> --summary '<text>' --if-evidence <evidence_sha256>`. Use `--no-summary` to close explicitly without one. Handle the mixed-session evidence only in an authorized context.
- The headless `scribe-group-close` Orbit job refuses with `not_configured`
  under the shipped `session_provider_only = true` default. When binding is
  disabled, it uses `group_summary_crew` (default `haiku`) and any
  `[instructions] group_summary` guidance. The manual CLI close above is
  separate from this job.
- **Close with a quote.** From any other session, include `--quote '<span>'` on both evidence and close. The span must be the human's own typed words in this session and contain the exact canonical group id (`g-<n>`), not a slug. This does not take a seat.
- **Quote length.** The span may omit other words from that turn only when it
  still contains the complete id and has at least eight characters after the
  shared quote normalization and trimming.
- **Short span.** A span under eight characters is refused (`quote_not_found`)
  even when it names the group. From the typed turn "end g-1 after the release",
  `end g-1` (seven characters) is refused, while `end g-1 after` (thirteen
  characters from the same turn) is accepted.
- **Closing summary.** Evidence includes up to 16 recent active handoffs and 32 recent stored user turns. The supplied summary must be 1–4,000 characters before and after redaction. If evidence changes, the digest check refuses the close; read it again and redraft.
- **Stored closing summary.** When the group has related references, Scribe
  appends a sentence naming them as work missing from the handoffs, then stores
  the summary with the closed time. So the stored closing summary can be longer
  than 4,000 characters.
- **Closed groups.** A closed group takes no members and stores no more turns.
  Closing a closed group returns its record unchanged, and its evidence reads
  `"closed": true` with nothing to summarize.

## Project groups

- **Typed join.** Have the human type `/scribe group <slug>` to join the open
  project group, or create and join it when absent. In Codex they may type
  `$scribe group <slug>`, a skill mention link
  `[$scribe](/<path>/scribe/SKILL.md) group <slug>`, or `/scribe group <slug>`.
- **Slug.** A slug is 1–64 bytes of lowercase ASCII letters, digits and
  interior hyphens (not a `g-<n>` id). The group uses the slug as its title,
  `project` as its kind and the working directory's project. Each typed join
  records under author `user`.
- **Automatic seat.** When the session needs a new seat, Scribe tries its
  8-character short id, then its full session id, then the full session id with
  a numeric suffix (`-2`, `-3`, and so on), using the first name not already
  held in the group. A numbered name uses the first 116 characters of the id,
  which is the whole id when it is shorter. It never displaces a held seat; the
  role is `member`.
- **Agent join.** An agent joining a project group with
  `scribe group join <slug> --author <name>` (prefix `--provider <provider>` before
  `group` in Codex or Antigravity) can omit `--as` and `--role` to take those defaults.

To add past sessions, give the human `/scribe group add <slug> <session-id>...`
to type, naming the sessions to add. It creates the project group when absent
and adds only the named sessions; the session that typed the line is not
enrolled unless it is named. A named session's typed turns are stored only
when its transcript is on disk; otherwise only membership is added.

If any named session already belongs to another group, the whole line is
refused and nothing changes. This is a human-typed prompt line with no terminal
command or agent route, so the agent gives the human the line to type.

A second session joins itself to the existing open group by typing
`/scribe group <slug>` there. A `group add` line joins only the sessions it
names. A session in a group must leave before joining another. Peer, scheduled
and harness prompts cannot give consent. Clear-time seat inheritance also
applies to project groups in Claude Code. The group stays open until
`scribe group close <slug> --summary '<text>'` from its opening session or the current holder of
its seat.

A quoted close, described in the Close with a quote bullet above, names the
group's `g-<n>` id, not the slug.

## Corrections

For corrections, have the human type `/scribe group move <session-id> <slug>` to move a session (stored turns follow), or `/scribe group remove <session-id>` to remove it (group-only turns are erased). To relabel a recorded session, have the human type `/scribe session update <session-id> project <slug>` or `/scribe session update <session-id> title <text>`. These are typed lines only; agents cannot act for the human.
