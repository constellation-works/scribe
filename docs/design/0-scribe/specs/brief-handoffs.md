---
type: design
summary: "Spec (built): in the brief a session that has a handoff and no record shows what the handoff is about in place of `no session record`, leaves the list once its newest handoff is older than 14 days, and is counted in one line that names the command listing what was left out"
created_date: 2026-12-26
updated_date: 2026-12-26
last_validated: 2026-12-26
---

# Spec: Handoffs in the brief

> **Status: built.** Designed on 2026-12-24 and approved the same day
> [ORB-41300]. It changes what `scribe brief` and the `SessionStart` hook print
> under `## Recent sessions` ([design §16 and §18](../2_design.md)); the store,
> `session show`, `search` and `entry list` are unchanged.

A new chat is told the last five sessions. This page says what it is told of
a session that was never recorded and has a handoff.

## What was wrong

A session that was never switched on has no title. Where it had a handoff,
its line read `no session record [handoff: handoff-68, mode: new]`: no
subject, only an id to look up. A handoff also never aged, so in a store in
daily use most of the active ones were older than two weeks, and they filled
the five lines.

| A chat starts in | Before | Now |
|---|---|---|
| a project with four such handoffs, two of them old | 4 nameless handoffs, 1 session | 2 handoffs with their subject, 3 sessions |
| a project whose four handoffs go back four weeks | 1 session, 4 nameless handoffs | 4 sessions, 1 handoff with its subject |
| a project where nothing is old | 3 nameless handoffs, 2 sessions | the same five, and each handoff says what it is about |

## The rules

1. **A handoff says what it is about.** In place of `no session record`
   stands the subject of the session's newest active handoff: the beginning
   of its first sentence under `## State`. The mark
   `[handoff: <id>, mode: <mode>]` stays as it was.

   ```text
   - s-2863 · 2026-12-17 10:16Z · scribe · <subject> [handoff: handoff-68, mode: new]
   ```

2. **An old one leaves the list.** A session without a record is left out
   once its newest active handoff is older than 14 days. A recorded session
   is not affected and keeps its handoff mark, however old the handoff. The
   sessions behind take the free lines, up to the same cap.

3. **What is left out is said.** One line follows the list, outside its
   fence, when at least one session was left out:

   ```text
   (+3 handoffs older than 14 days: scribe entry list --tag handoff --status active --until 2026-12-09 --project orbit)
   ```

   It counts the sessions of the project the chat starts in, or of every
   project when it starts in none, and then the command has no `--project`.
   There is no line when nothing was left out. The `SessionStart` hook
   injects a brief that holds this line and nothing else to list.

Nothing is retired, changed or deleted.

## The subject

The subject is taken from the handoff's body each time the brief is built;
nothing is stored.

- **Where it starts.** At the first words under `## State`. A line that only
  opens or closes a code block, a rule and a blank line are passed over. The
  marks that begin a quote, a heading, a list item or a task box are taken
  off, so a State that starts with a list gives its first item and one that
  starts with a code block gives its first line of code.
- **Where it ends.** At the first `.`, `!` or `?` that a space follows, the
  mark included; else at the end of the paragraph or list item. A sentence
  that runs over several lines is joined with spaces. A line of code is taken
  alone.
- **One plain line.** Backticks are taken out. Every control character, line
  or paragraph separator and bidirectional mark becomes a space, and runs of
  spaces become one.
- **At most 100 characters as printed.** The text prints `<` and `>` as
  `&lt;` and `&gt;` inside its fence, and each counts as the four characters
  of its escape. A longer subject is cut and ends in `…`. The cut falls
  between characters, never inside such an escape, and never inside a mask
  that Scribe wrote in place of a secret (`[redacted:<name>]`): what does not
  fit whole is left out whole.
- **None.** A handoff with no words under `## State`, or one from before the
  six headings were required, has no subject, and its line says `no session
  record` as before.

## The age

The age is counted in days, as `entry list --until` reads a day: a handoff
is older than 14 days when the day it was written is before the fourteenth
day back from today. One written 14 days ago is listed until the day ends;
one written 15 days ago is left out from the first second. The `--until` of
the line is therefore the fifteenth day back, and the command lists every
active handoff of the project up to that day: those of the sessions left
out, and with them an older handoff of a session that is still listed.

The number is the count of sessions left out, one for each line that is
missing, not of handoff entries.

## JSON

Two fields are added and none is renamed or retyped:

- `sessions[].subject`: the subject, or `null` for a recorded session and for
  a handoff without one. It holds `<` and `>` as written, and is at most 100
  characters.
- `hidden_handoffs`: how many sessions were left out, `0` for none.

## Choices

- **Age only, not "picked up".** Scribe does not record that a handoff was
  picked up, so it cannot tell. The line says how old, and claims no more.
  Recording pickups would be a new feature with a store change, for little
  gain.
- **Newest first stays.** Recorded chats could have come first. The table
  speaks against it: a fresh handoff is often the best account of the last
  piece of work, and with a subject it earns its line.
- **14 days is fixed**, with no setting. Nobody has asked for one.

## Risk

- Text that an agent wrote reaches every new chat without being asked for.
  Before, only the id did. It stands inside the fence that marks derived
  data as untrusted, whose notice names it; it is one line without control
  characters; `<` and `>` are escaped there, so it cannot close the fence;
  and it was masked when it was saved.
- A subject can hold words that look like Scribe's own mark or separator.
  They stay inside the line, and the line still ends in the mark Scribe
  wrote.
- A handoff somebody still waits for is left out after two weeks. The line
  under the list names the command that lists it.
