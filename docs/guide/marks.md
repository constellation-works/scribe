---
type: guide
summary: Mark a sentence with #scribe, settle what scribe proposes, and retire or forget a record.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who wants scribe to remember a sentence they typed to an agent
question: how do I mark a sentence, settle what scribe proposes, and retire or forget a record?
---

# Marks

Type `#scribe` in a sentence of your own turn to mark it, settle a proposal with `#scribe approve <id>` or `#scribe reject <id>`, and hide or blank a record with `#scribe retire <id>` or `#scribe forget <id>`.

## What a mark does

In Claude Code, Codex or Antigravity, a `#scribe` you type in your own turn, inside a
sentence or opening a line (`#scribe idea: …`, `#scribe add this to preferences`),
marks that sentence. The prompt hook echoes it. After the reply, Stop hands
the marked line to the agent, with no model call: the agent records it with
`scribe entry add --spoken`, its content the agent's statement and its `quote`
your words, or records nothing when the line marks nothing. A tag named by the
marker, or written at the end of the line (`… to preferences`), is the `--tag`
Stop suggests. `#scribe/global` instead of `#scribe` suggests `--project
global`, for every repository; otherwise the entry keeps the working
directory's project. A line you queue while the agent works and a slash
command's arguments are marked the same way. `scribe mark list` shows the
markers with no entry from scribe.

## Settle a proposal

`scribe proposal list --state open --json` shows the quotes and the source
turns. `#scribe approve <id>` creates the entry as yours, citing the original
turn. `#scribe reject <id>` closes it for good.

`scribe consistency scan`
proposes retiring an entry due for review, with no model call. You settle each with `#scribe approve <id>` or `#scribe reject <id>`.

## Retire and forget

`#scribe retire <id>` hides an entry and keeps its text. `#scribe forget <id>`
blanks it.

Only on your checked
instruction (`--session` and `--instruction`, a turn you typed in the last 30
minutes) may an agent retire or forget your entry, or approve or reject a
claim a session pass proposed. The [skill](../../skills/scribe/SKILL.md) is the
procedure.

## Catchers

Catchers decide what the pass catches. Each tag's `[tags.<tag>.capture]` names
whose turns it reads, the trigger phrases, whether a catch is proposed or
written at once, and how many claims may wait open. `preferences` and
`standard` ship. A new catcher is config only. Examples are in
[specs/catchers.md](../design/0-scribe/specs/catchers.md).

## Action tags

Action tags hold work for a consumer outside scribe. `standard` ships, and
config may mark another tag the same way. Agents write them with `entry add`,
and consumers read them with `entry list --tag <tag> --after <time> --window`
and note what they did with `entry pickup`. The rules are
[2_design.md §4.6](../design/0-scribe/2_design.md#46-action-tags) and the
[skill](../../skills/scribe/SKILL.md).
