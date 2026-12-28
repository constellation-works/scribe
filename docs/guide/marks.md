---
type: guide
summary: Mark a sentence with #scribe, settle what scribe proposes, and retire or forget a record.
created_date: 2026-12-09
updated_date: 2026-12-28
reader: someone who wants scribe to remember a sentence they typed to an agent
question: how do I mark a sentence, settle what scribe proposes, and retire or forget a record?
---

# Marks

Type `#scribe` in a sentence of your own turn to mark it, settle a proposal with `#scribe approve <id>` or `#scribe reject <id>`, and hide or blank a record with `#scribe retire <id>` or `#scribe forget <id>`.

## What a mark does

In Claude Code, Codex, or Antigravity, typing `#scribe` inside a sentence or at the start of a line (`#scribe idea: …`, `#scribe add this to preferences`) marks that sentence. The prompt hook (the script your coding tool runs when you submit a turn) echoes the mark to both you and the agent on Claude Code and Codex, and as an agent-facing system note on Antigravity (where no user-only prompt echo is printed).

After the agent replies, the `Stop` hook hands the marked line to the agent with no model call. The agent records it with `scribe entry add --spoken`, using its own statement as the content and your words as the `quote`, or records nothing when the line marks nothing.

| Marker form | What `Stop` suggests |
| --- | --- |
| `#scribe <sentence>` | Uses the working directory's project. |
| `#scribe <tag>: …` or `… to <tag>` | Suggests that tag as `--tag` (for example, `… to preferences`). |
| `#scribe/global …` | Suggests `--project global`, so the entry applies to every repository. |

A line you queue while the agent works and a slash command's arguments are marked the same way. Run `scribe entry mark` to see markers that have no entry from scribe yet, or add `--session <id>` (a provider session id or a unique prefix) to narrow it to one session.

## Settle a proposal

A **proposal** is a candidate record scribe suggests from a session or review, waiting for your decision. Run `scribe proposal list --state open --json` to inspect open quotes and their source turns.

- `#scribe approve <id>` creates the entry as yours, citing the original turn.
- `#scribe reject <id>` closes the proposal for good.

## Retire and forget

- `#scribe retire <id>` hides an entry while keeping its text.
- `#scribe forget <id>` blanks the entry's text.

An agent may retire, supersede, or forget your entry, or settle a claim a [session pass](sessions.md) proposed, only on your checked instruction.

Pass `--session` (the session you run in, by id or unique prefix) and `--instruction` together or not at all: `--instruction` must match word for word one of your last three typed turns in `--session` within 30 minutes, naming the id (or answering your reply that names it) and the act. The [scribe skill](../../skills/scribe/SKILL.md) holds the procedure.

## Shipped tags

These built-in tags ship with [catchers](#catchers) already configured:

| Tag | Aliases | What it holds |
| --- | --- | --- |
| `preferences` | `preference`, `pref` | Standing preferences you want agents to follow. |
| `rule` | `rules` | Operating rules for agents across sessions and hosts. |
| `standard` | — | Rules for how code or documentation is written. |

## Catchers

A **catcher** is a tag configuration that decides what a [session pass](sessions.md) (the background job that reads opted-in sessions) catches from transcripts. Each tag's `[tags.<tag>.capture]` table in `config.toml` (the configuration file in your [data directory](data.md)) sets four things:

| Setting | What it controls |
| --- | --- |
| Whose turns it reads | Whether the pass watches user turns, assistant turns, or both. |
| Trigger phrases | Words that flag a turn for review by the pass. |
| Route | Whether a qualifying catch is proposed for review or written at once. |
| Open-claim limit | How many candidate claims may wait open at one time. |

`preferences`, `standard`, and `rule` ship with built-in capture rules (`rule` uses the same capture settings as `standard`). Adding any other catcher requires only config changes; examples are in [specs/catchers.md](../design/0-scribe/specs/catchers.md).

## Action tags

An **action tag** holds work items for a consumer outside scribe to pick up. `standard` ships as an action tag, and `config.toml` may mark another tag the same way.

Agents write action entries with `scribe entry add`. Consumers read them with `scribe entry list --tag <tag> --after <time> --window` and note what they did with `scribe entry pickup`. See [2_design.md §4.6](../design/0-scribe/2_design.md#46-action-tags) and the [scribe skill](../../skills/scribe/SKILL.md) for the rules.
