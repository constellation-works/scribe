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
  The opener joins separately. Opening stores the opener's earlier typed
  turns; they read as part of the group once it joins.
- **Join.** Run `scribe group join <full-id> --author <name>` with your provider,
  in the session that joins, under its own `--author`. Join when the human names
  the group, or when the brief that started the session does. A project slug
  works too. Check `scribe group show --json -- <full-id>` first for the exact
  open group and `seatless_join: true`; an older version needs the assigned
  seat. Never probe with a write or repeat an uncertain join.
- **One member per session.** Every join adds the calling session as its own
  member, under a generated name that gives no Formation authority. `--as`,
  `--role` and `--replace` are ignored with a notice: no join removes another
  session. Joining again changes nothing. A session is in one group at a time,
  and a closed group takes no members.
- **How long it is saved.** A member's typed messages are saved until it leaves
  or the group closes. Handing its work, or a Formation seat, to another chat
  does not stop this. Tell the human so when a chat hands over.
- **Leave.** `scribe group leave` removes the calling session. Run it when the
  human asks. It also deletes this session's turns held only on group consent
  (turns it also catalogues stay) and clears the group's closing summary if it
  has one. No other session starts to be saved by it.
- **After a clear.** In an interactive Claude Code session, a start after a clear
  continues the membership of the one session it was cleared from, when that
  session is still an active member of an open group. The new session is saved
  from then on and the old one no more, also after the new one leaves. The start
  context says so. The start does not switch recording on.
- **Nothing carried over.** If the predecessor is unknown, ambiguous, not a member
  or already continued by another session, nothing is carried over and the
  context says to re-run `scribe group join`. Codex and Antigravity carry
  nothing over: a new chat joins.
- **Continued session.** A session that another continued is refused
  (`seat_occupied`). It must run `scribe group leave` before rejoining, which
  erases its group-only turns, so ask the human first.
- **Stored turns.** While the group is open, a member's typed turns are stored.
  Stored turns contain the human's words only and are group-only: no memory
  pass reads them and they make no catalog entry, since a session pass reads
  the transcript, not these rows.
- **Earlier turns.** `group open` and `group join` also store the session's
  own earlier typed turns, from the first line of its transcript, so the line
  that started the work is kept. Capture continues after them, storing none
  twice. A clear successor that joins stores its own earlier turns only.
  `/scribe group add` also backfills eligible older typed turns.
- **Capture exclusions.** Scribe excludes assistant turns, harness and
  `/scribe` control lines, pasted blocks, fenced code, and turns with a
  finance or sensitive-event word. It also excludes peer, agent and
  scheduled messages, including `<teammate-message>`, `<agent-message>`,
  `<scheduled-prompt>`, task notifications and any turn with an agent origin.
- **Capture mechanism.** Scribe redacts stored text. Storing takes no model call
  and creates no session record or switch.
- **Reading.** `scribe group show <id> --json` gives one group: its title, kind,
  project, times, related references, closing summary if closed, and under `seats`
  each member with the sessions it continued in order and its newest handoff id.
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
- **Close.** When the human asks, run `scribe group evidence <id> --json` from the
  opening session or the session that continued it after a clear.
  Draft a summary from that evidence and use its returned canonical `id` in
  `scribe group close <id> --summary '<text>' --if-evidence <evidence_sha256>`.
  Use `--no-summary` to close explicitly without one. Handle the mixed-session
  evidence only in an authorized context.
- **Close authorization.** `group evidence` and `group close` authorize the same
  callers: the opening session itself, or the active member of its seat chain
  when every step from the opener was a verified clear. A session an older build
  seated in that chain needs `--quote`, even after a real clear: that build
  recorded a clear and a replacement alike.
- **Active member.** The active member is the chain's newest row with `ended`
  unset, so a history row whose membership ended regains no seat-route authority
  by becoming the last row after its successor leaves; the opening session itself
  keeps its own route.
- **Transcript guard.** Without `--quote`, evidence and close on an open group
  also apply the local transcript guard: the caller's own transcript must verify
  on this host. On an already-closed group it applies only to a close that adds
  a missing handoff reference.
- **Close a linked group.** When Formation closed a group with the same id,
  run `scribe group close <id> --formation-handoff <id>@<revision>` with the
  revision its successful close returned, never the suspended one passed to it.
  Scribe cannot tell whether that close happened. It takes no summary.
- **Add a missing reference.** The same command adds it to a group already
  closed without one. A `group_handoff_conflict` means a wrong id or another
  recorded handoff: report it and do not try other revisions.
- **Close with a quote.** From any other session, include `--quote '<span>'` on both evidence and close. The span must be the human's own typed words in this session and contain the exact canonical group id (`g-<n>`), not a slug. This does not join it, and needs no seat: the quote is verified against this session's transcript in place of the no-quote local transcript guard.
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
- **Generated name.** Scribe names a new member by the session's 8-character
  short id, then its full id, then the full id with a numeric suffix (`-2`,
  `-3`, and so on), using the first name not already in the group. A numbered
  name uses the first 116 characters of the id, which is the whole id when it is
  shorter.
- **Agent join.** An agent joins a project group with
  `scribe group join <slug> --author <name>` (prefix `--provider <provider>` before
  `group` in Codex or Antigravity).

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
and harness prompts cannot give consent. A clear in Claude Code continues a
membership in a project group too. The group stays open until
`scribe group close <slug> --summary '<text>'` from its opening session or the
session that continued it after a clear (see **Close authorization** above).

A quoted close, described in the Close with a quote bullet above, names the
group's `g-<n>` id, not the slug.

## Corrections

For corrections, have the human type `/scribe group move <session-id> <slug>` to move a session (stored turns follow; one that another session had continued, or whose group had closed, is saved again from the move on), or `/scribe group remove <session-id>` to remove it (group-only turns are erased).

To relabel a recorded session, have the human type `/scribe session update <session-id> project <slug>` or `/scribe session update <session-id> title <text>`. These are typed lines only; agents cannot act for the human.
