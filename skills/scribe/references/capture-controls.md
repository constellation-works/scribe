# Capture controls

Contents
- [Cataloging sessions](#cataloging-sessions)
- [Annotating a turn](#annotating-a-turn)
- [Settlement and deletion by the human](#settlement-and-deletion-by-the-human)
- [Hook status and model work](#hook-status-and-model-work)

## Cataloging sessions

The human types `/scribe on`, `/scribe off` or `/scribe status` in chat.
Codex also supports an exact typed `$scribe` invocation (or a Codex skill
mention link `[$scribe](/<path>/scribe/SKILL.md) ...`) for `on`, `off`, `status`,
`on --from <id>`, `link <id>`, `catalog <id>`, `group <slug>`, and
`group add <slug> <session-id>...`. On enables session cataloging. Off stops
further passes and keeps the record.

The human types these lines (in Codex, `$scribe` in place of `/scribe`):

- `/scribe on --from <id>` or `/scribe link <id> --type continues` to link
  related sessions;
- `/scribe group <slug>` to create or join an open project group;
- `/scribe group add <slug> <session-id>...` to add past sessions to one;
- `/scribe catalog <id>` to catalog a past session as theirs. The reply
  names who writes its windows according to the provider summary switch below.

In Antigravity, the audited direct `session catalog` command first resolves
the named id against the transcripts on disk, only to attribute its audit
line; an id that does not resolve names no target there. That resolution is
not catalog validation.

Inside the command, while Antigravity's summary switch was never set (the
Orbit path), the provider-level refusal fires next, before the
reserved-author check and before full catalog validation in `begin`. They
report `antigravity is a transcript-only provider; run model work through
the Orbit jobs scribe-session-pass, scribe-session-catalog or
scribe-memory-refresh`, and print no job command.

Use the Orbit jobs directly instead. For a catalog, the job checks and
writes the switch, then runs its windows:

```sh
orbit run job scribe-session-catalog --input session=<id> --input author=<name> --input provider=antigravity
```

Once Antigravity summaries are off (`scribe --provider antigravity summary
off`), that provider-level refusal no longer applies. The reserved-author
check runs next. Full validation in `begin` then requires the target to
resolve to a readable, not-forgotten Antigravity transcript.

The catalog gate writes a new due catalog switch when none stands and no
record exists. A same-provider catalog switch that is on and due resumes
without a new switch, even with a partial record. Incompatible targets are
refused instead: any existing switch that is not a resumable catalog
switch, a record with no switch, or a resumable catalog switch belonging
to another provider.

On success, `--json` carries `remaining: 1` beside the session's `waiting`
pass. Plain and table output show only the `waiting` row, with no
`remaining`. In every mode, the notice `the catalog switch is on;
summaries are off for antigravity, so nothing writes its windows; Scribe
cannot summarise antigravity chats yet` goes to stderr. No Orbit job
command is printed, and nothing writes the windows while summaries are
off.

For Claude Code or Codex transcripts, run
`scribe --provider <provider> session catalog <id> --author <name>` under your
own author. It writes or resumes the catalog switch but runs no window.

For a successful typed catalog on any provider, and a successful CLI catalog
on Claude Code or Codex, the provider summary switch selects the handoff:

- **Never set:** Orbit writes the windows at the next session pass, or run the
  printed `scribe-session-catalog` job now. Typed replies leave `author=<name>`
  for the agent. Claude Code omits `provider`; Codex and Antigravity include it.
- **On:** Claude Code uses Scribe’s own worker; the reply names
  `scribe summary run`, not an Orbit job. Scribe cannot turn summaries on for
  Codex or Antigravity.
- **Off:** no windows are written and no Orbit job is offered. For Claude Code,
  the reply says `scribe summary on` can turn summaries on. For Codex and
  Antigravity, Scribe has no summary run of its own and says it cannot
  summarise those chats yet. The Antigravity CLI Off result is described above.

A catalog switch is an on switch: its passes write memory the same way
`/scribe on` passes do. A session that is off gets no pass and no memory. Its
`#scribe` lines are still recorded, and an open group may still store its typed
turns; those are group-only (`session-groups.md`).

## Annotating a turn

In Claude Code, Codex and Antigravity, every `#scribe` in the human's typed turn, inside a
sentence or opening a line (`#scribe idea: …`, `#scribe add this to preferences`),
marks it. After your reply, scribe hands the marked line to you in your
context, with the command that records it; it calls no model. Record nothing
for the marker before then.

On Antigravity, Scribe withholds markers from a step whose number appears
on more than one row. See the repeated-step rule below.

When the line marks something to keep, record it as theirs with their exact
words, using the flags scribe gives: `scribe entry add --tag <tag> --project
<project> --author <name> --related session:<id> --quote '<their words>'
--spoken '<statement>'`. For an action tag such as `standard` the command
scribe gives has no `--spoken`, since `entry add` refuses it there.

For a `require_evidence` tag such as `finding`, the evidence-only command has
no `--quote` or `--spoken`: `--evidence '<pointer>' '<statement>'`. If
`require_quote = true`, scribe gives `--quote '<their words>' --evidence
'<pointer>' '<statement>'` (still no `--spoken`). Record your finding only
when you can point to evidence (a path, task, run, experiment or commit).

A tag named after the marker or at the end of its line is the `--tag`;
`#scribe/global` gives `--project global` for every repository. Quote only
the `quote` as theirs. When the line marks nothing, record nothing.

A queued line and a slash command's arguments are marked the same way.
`scribe entry mark` shows the markers with no entry from scribe.

## Settlement and deletion by the human

The human types `#scribe approve|reject <proposal-id>` or
`#scribe retire|forget <entry-id>` to control existing records. These forms
use `#scribe` only. Forget clears the entry's text and evidence, proposal
quotes of it, and related candidate quotes, evidence and reasons. The
session record stays.

To erase a whole session, tell the human to type `#scribe forget s-<n>`
(or use the session's full provider id there). This erases scribe's session
record, stored turns and handoffs, then leaves an id-only forgotten marker.

Open claims from the session are withdrawn with their quotes cleared.
Approved entries keep their text with a deleted `session:<id>` citation; the
human can remove one with `#scribe forget <entry-id>`. The session cannot be
cataloged or switched back on. The provider transcript stays in place. Only
the human's typed line can forget a session.

## Hook status and model work

Codex verifies per-content host user provenance, Antigravity the log's last
`<USER_REQUEST>`. Unsupported transcripts, automation/subagents and missing
metadata record nothing. Before the host persists a prompt, recording may be pending until
Stop verifies it. Relay the hook's actual status. These checks prevent
accidents. They do not authenticate a process running as the same OS user.

When Antigravity repeats a step number, Scribe keeps the texts but can no
longer verify which one the human typed. Never run a `/scribe` line, act on
an approval or instruction, record a `#scribe` marker, or quote the human
from that step. Earlier actions stand.

The hook reports the repeated step once when it passes the last retained
text. It combines that notice with shortening guidance when replay encounters
a shortened input of that step in a recorded chat or with a Scribe line in its
retained text. A Scribe line in the claimed prompt also counts when that prompt
corresponds to the last user input in the log and that input is shortened.

The hook also checks earlier inputs of the closing step skipped before the
replay boundary, without replaying their lines. A skipped cut qualifies in a
recorded chat or if its retained text has a scribe line. With no cursor, any
qualifying skipped cut counts.

With a cursor on a later turn, a cut strictly before it can count on the
first repeat. If the cursor is on the cut itself,
or two inputs of the step already lie at or before the cursor, skipped cuts
do not add shortening guidance. The cursor records position only, so after an
intervening turn the first repeat can include advice already given when the
cut stood alone.

A `Stop` that cannot ask defers the notice to the next hook. If the step is
still open, it stops before passing a qualifying shortened row so the next
hook sees both rows together.

A later typed copy can trigger the notice even after the cursor passed the
first text. If only a non-input row repeats the number after that point,
there is nothing left to refuse and no notice. When notified, ask the
human to retype the message if it mattered, in shorter messages for a
combined notice.

Both shipped Orbit plugin manifests default to `[plugins.scribe]
session_provider_only = true`. Each session-pass or catalog window
uses the crew for its stored transcript provider for distillation, header and
correction, with no alternate: `session_claude_code_crew` defaults to `haiku`,
`session_codex_crew` to `luna`, and `session_antigravity_crew` is empty.

Keep each crew on its own provider: Orbit 0.61.0 and later refuse a window's
model call when its crew runs on another provider than the transcript's. An
Antigravity window needing a model is
refused until its crew is configured; automatic passes leave it waiting.

With provider binding, `session_distill_crew`, the optional
`session_distill_crews` pool and `session_header_crew` do not route windows.
Only when `session_provider_only` is false or absent does legacy routing use
those settings.

Scribe's own summaries are a second path, and a provider's summary switch
divides the work between the two. `scribe summary on` (Claude Code only, for
now) asks the human for a yes, then lets `scribe summary run` send the text of the due
chats switched on with `/scribe on` to the provider, with Scribe's own sign-in.

Turning summaries on sends chat text to Anthropic, so run it only when the human
asks for it, and let them answer the prompt. `scribe summary run` does nothing unless
summaries are on. `scribe summary off` stops both paths for that provider.

Once a provider's summary switch is set (on or off), the Orbit jobs do nothing
for that provider's chats: `scribe-session-pass` and `scribe-session-catalog`
prepare no window for it, and a late answer is refused with `summaries_changed`.
A switch that was never set leaves them as described above. `scribe status
--check` makes one small confined run to test Scribe's sign-in, sandbox and
provider; it writes nothing.

Provider binding does not affect the memory refresh Orbit job, which runs as
it does with binding off, and does nothing once any provider's summary switch
is set; see [memory](memory.md).
`scribe session show <id> --json` reports a failing session's `last_error` and `retry_after` (both `null` when the session has no failures).
`[instructions] session` and `session_header` supply local guidance.

Stop and SessionEnd mark opted-in sessions due. The routine also checks
switched-on transcript tails for new turns after the last pass, including
turns the hooks missed.

`scribe session pass` settles sessions with no new window. When windows
wait for a model it names whoever writes them by the provider summary
switch ([Cataloging sessions](#cataloging-sessions)): the Orbit job
command only while a provider's switch was never set, Scribe's own
worker (`scribe summary run`) when summaries are on, and no writer when
they are off, one `<provider>: ...` notice per ready provider once any
switch is set.

While the switch was never set, run
`orbit run job scribe-session-pass` from an authorized workspace; to
select a switched-on session explicitly, add `--input 'sessions=["<id>"]'`.
The Orbit routine ships disabled.
Agents must not bypass hook trust or change scheduling merely to make a
recording status look successful.
