# Scribe for Claude Code

Scribe records the lines you mark with `#scribe` as your preferences, and — for
sessions you switch on — keeps a searchable record of the chat. This plugin is
the Claude Code side of it: four hooks, one `/scribe` command, and a skill that
teaches the agent the `scribe` command line.

## Before you install: `scribe` must be on PATH

Every hook in this folder runs the `scribe` binary by name (`scribe hook …`),
so this plugin does nothing useful until `scribe` itself is installed and on
your `PATH`. The plugin holds no copy of the program. From a checkout of the
scribe repository, install the binary and then the plugin:

```sh
make install
claude plugin install scribe --marketplace ./plugin
```

## What is recorded by default, and what only after `/scribe on`

By default, with no session switched on:

- A `#scribe` marker in a sentence you type — or opening a line, as in
  `#scribe idea: …` — is noted. Code fences, blockquotes, and quoted mentions
  do not count; text you paste into your own turn does. The marker itself
  writes nothing at prompt time. After the agent replies, scribe hands the
  marked line to the agent with the command that records it, and the agent
  records it only when the line marks something to keep, quoting your exact
  words as the evidence. A line that marks nothing records nothing.
- Whole-line settling commands you type — `#scribe approve <id>`,
  `#scribe reject <id>`, `#scribe retire <id>`, `#scribe forget <id>` — are
  applied to existing records, and scribe replies with what it settled or
  refused.
- Your typed messages are **not** saved, and no session record is written.
  One exception: a session that belongs to an open group stores its typed
  turns for that group even while it is off.

Only after you type `/scribe on` (the hook answers it; the line never reaches
the model):

- Your typed messages are saved to the store as you go, without a model call,
  and the hooks keep saving after each reply and at session end.
- A later session pass reads the transcript and writes the session's catalog
  record — title, summary, goals, and what is next — proposes records worth
  keeping, and updates memory. `/scribe catalog <id>` does the same for a past
  session you name.

Typing `/scribe off` stops the saving and stops further passes for that
session. The record already written stays. `/scribe status` reports whether
cataloging is on or off.

## Where it is kept

Everything scribe records lives in one data directory on this machine:
`~/.scribe` unless you point `--root` or `$SCRIBE_ROOT` at another directory.
Inside it, `scribe.db` holds the records, `memory/` holds the memory files,
`config.toml` holds settings, `audit.jsonl` logs writes with ids and error
codes only — never record text — and `sign-in/` holds Scribe's own sign-in
when you create one (see below). The directory is owner-only, and scribe
refuses to open a store another user owns or that others can read or write.

Claude Code's own transcript file stays where Claude Code keeps it. Scribe
reads it; forgetting a session in scribe does not delete Claude Code's
transcript. Before text is stored or sent to a model, scribe masks the values
of known credential environment variables and common credential shapes
(`Authorization: Bearer …`, `ghp_…`, `sk-…`, private-key blocks, and similar).
That masking has limits: a secret value shorter than eight characters is not
masked as a value, and an arbitrary secret with no known shape is not
detected.

## Which model calls read recorded text, and what leaves this machine

The hooks, the markers, and the everyday `scribe` commands (`list`, `show`,
`search`, entry writes you ask for) call no model and make no network call of
their own. Four things do read recorded text with a model:

1. **Your Claude Code session itself.** At the start of an interactive
   session, `SessionStart` injects a brief built from your records into the
   agent's context, framed as untrusted data: the memory block (your
   profile, current `now` items, and milestones), the project's last group
   when there is one (its title and summary), open items, and recent
   sessions — including, for a session with no record, the subject of its
   newest recent handoff — plus any restored `continue` handoff after a
   clear. Raw preference entries are not injected directly; a preference
   reaches the brief only as reflected in the memory profile. That text is
   sent to Anthropic as part of the session, under your Claude Code
   sign-in, like the rest of the session's context.
2. **Session passes, by default through Orbit.** Until you set summaries on
   or off for Claude Code, the Orbit jobs `scribe-session-pass` and
   `scribe-session-catalog` write the pass windows with a model call. With
   provider binding on, each window uses the crew configured for Claude Code
   transcripts (`haiku` by default), under Orbit's sign-in for that crew —
   not a sign-in of Scribe's own. The transcript text of the switched-on
   chats in the window is what is sent. If a window links sessions, the
   linked session's title and summary travel with it, even across providers;
   its transcript text does not.
3. **Orbit's weekly memory refresh (`scribe-memory-refresh`), when its
   routine is enabled.** Once a week this Orbit job rebuilds your memory
   profile with a model call under Orbit's sign-in, using the
   `profile_refresh_crew` crew (`haiku` by default). It sends the current
   profile, your hand-edit corrections, hints, your saved preferences
   (user-backed preference entries), the `now`, passed, and milestone
   items, and recent session summaries — plus your verbatim typed turns
   from up to three of those sessions. Unlike the session passes it is not
   bound by `session_provider_only`: it runs regardless of that setting,
   and it stops once you have set summaries on or off for *any* provider,
   because the profile is then Scribe's own to write. The routine ships
   disabled; enabling it is yours to do.
4. **Scribe's own summaries, only if you turn them on.** `scribe summary on`
   (Claude Code only, for now) asks you first, then lets
   `scribe summary run` send the text of due, switched-on chats to Anthropic
   using Scribe's own sign-in: a token you create with `claude setup-token`
   (it needs a paid Claude plan and is valid for a year; an API key is not
   accepted), saved in `~/.scribe/sign-in/claude-code`. Turning summaries on
   also installs a per-user timer that runs `scribe summary run` every five
   minutes. `scribe summary run` also runs a weekly profile refresh of its
   own under that same Scribe sign-in: once a week it sends your profile,
   saved preferences, and recent session summaries, with verbatim messages
   from some sessions, to Anthropic to rebuild the profile. If you choose
   a provider to write the profile with `scribe summary profile`, that
   provider's run keeps reading your recorded chats with other providers
   for this weekly refresh even after you set `scribe summary off` for
   those providers; `scribe summary profile --writer none` stops that.
   Once summaries are on or off for a provider, the Orbit jobs stop
   writing that provider's windows. `scribe status --check` sends one
   invented sentence to test the sign-in; it reads no record and writes
   nothing.

## Hooks

Claude Code runs each hook as a `scribe hook …` command at a session event:

| Hook | Command | What it does |
| --- | --- | --- |
| `SessionStart` | `scribe hook session-start` | Tells you the open-proposal and open-item counts when they are nonzero. In an interactive session it also injects the brief described above, and restores a continue handoff after a clear. |
| `UserPromptSubmit` | `scribe hook user-prompt-submit` | Echoes each `#scribe` marker in your typed prompt, applies whole-line settling commands and `/scribe` controls, and replies with what it marked, settled, or refused. In a switched-on chat it also saves what you typed. |
| `Stop` | `scribe hook stop` | After the agent's reply: saves what you typed in a switched-on chat, hands open markers to the agent with the command that records each, fills in the message id of older entries' citations, and marks the session pass due on the configured cadence. Markers are cataloged even when the session is off. This hook calls no model. |
| `SessionEnd` | `scribe hook session-end` | For a switched-on session, marks the last pass due and final, and saves typed messages not stored yet. An off or never-switched-on session is left alone. It prints nothing. |

## Switch recording off, and delete records

- `/scribe off` — stops saving typed messages and stops further passes for
  this session. The record already written stays.
- `#scribe forget s-<n>` (or the session's full provider id) — erases
  scribe's session record, stored turns, and handoffs, and leaves an id-only
  forgotten marker. The session cannot be cataloged or switched on again,
  and Claude Code's transcript is untouched. `#scribe forget <entry-id>`
  blanks one entry's text; `#scribe retire <entry-id>` hides it.
- `scribe summary off` — stops Scribe's own summaries for that provider and
  also stops the Orbit jobs from summarising that provider's chats. One
  exception: if another provider writes your profile (chosen with
  `scribe summary profile`), its weekly profile refresh still reads that
  provider's recorded chats; `scribe summary profile --writer none` stops
  that too. Add
  `--forget-sign-in` to delete Scribe's copy of the sign-in token; deleting
  the copy does not cancel the token with Anthropic.
- To delete everything scribe holds, remove the data directory itself —
  `~/.scribe`, or the directory `$SCRIBE_ROOT` names. Uninstalling the
  plugin (`claude plugin uninstall scribe@scribe-local` for the local
  marketplace) stops the hooks but deletes no records.
