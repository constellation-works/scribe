---
type: guide
summary: Put sessions in a group with a typed /scribe group line, and see who scribe takes as the caller.
created_date: 2026-12-09
updated_date: 2026-12-28
reader: someone who runs several sessions on one piece of work and wants them together
question: how do I put sessions in a group, and which session does scribe take as the caller?
---

# Session groups

Type `/scribe group <slug>` in a session to join the open project group titled `<slug>`, which scribe creates first when it is absent.

## Join a group

A group links sessions working on the same task and keeps eligible typed turns while it is open. Type `/scribe group <slug>` in Claude Code or Antigravity (or `$scribe group <slug>` in Codex; see [Codex forms](#codex-forms)) to create an open `project` group titled `<slug>` in the working directory's project if absent and join the calling session on an automatic **seat** (the named slot a session holds in a group, with role `member`).

Typing `/scribe group <slug>` from another session joins the same existing open group. A session stays in one group at a time until it leaves with `scribe group leave`; non-typed prompts are refused.

An agent joining from the CLI can use an automatic seat or pick a seat name directly with `--as`:

```sh
scribe --provider codex group join g-12 --author aide
scribe group join <slug> --author <name>
scribe group join <group> --as reviewer --author aide
```

Use the full group ID when joining without a seat name. Scribe reuses your membership or chooses a free name based on your session ID, so sessions that join at the same time each get their own. The generated name appears in `seats` for compatibility and grants no Formation role. A project slug still works. Only use `--replace` with an explicit seat.

Opening and joining let Scribe save eligible typed messages, including earlier turns. Ongoing capture follows the current holder of each seat while the group is open. An opener joins separately for ongoing capture.

On `group join`, `--role` is a single line of up to 128 characters; it defaults to `member` for a new automatic or project-group seat and otherwise to the seat name, and omitting it on an existing seat keeps its current role.

On `group close`, a session that holds no seat in the group may still close it with `--quote` carrying words you typed in that session that contain the whole group id (`g-1` does not match `g-12`).

## Add past sessions to a group

Type `/scribe group add <slug> <session-id>...` to add only the named sessions to `<slug>`, creating the group when absent. The session where you type the line is included only when its ID is explicitly named. This is a typed line only; there is no terminal command for it.

For each named session, scribe checks and reads a transcript on disk before storing its typed turns. If no transcript exists on disk, the session receives membership only.

## Codex forms

Once the host rollout (Codex's session transcript file; see [Codex](codex.md)) verifies the typed turn, Codex accepts four forms:

| Form | What it does |
| --- | --- |
| `/scribe group <slug>` | Joins the calling session to `<slug>`. |
| `$scribe group <slug>` | Joins the calling session to `<slug>`. |
| `$scribe group add <slug> <session-id>...` | Adds the named sessions to `<slug>`. |
| `[$scribe](.../scribe/SKILL.md) group <slug>` | Joins the calling session via a skill mention link. |

## Automatic seats

A typed join never displaces an existing seat and always uses role `member`. Scribe chooses the first free seat name in this order:

| Order | Seat name tried |
| --- | --- |
| 1 | The first eight characters of the session ID. |
| 2 | The full session ID. |
| 3 | The first available numbered name: the first 116 ID characters (or the whole ID when shorter) plus `-2`, `-3`, and so on. |

For example, a 128-character ID of `a`s gets 116 `a`s plus `-2` when its short and full names are already taken.

## Transcript checks and refusals

When `/scribe group add` hits an unreadable transcript or membership conflict, it refuses the whole line before writing any membership:

| Case | Outcome |
| --- | --- |
| Present transcript fails checks or cannot be read | Refuses the whole line; never treated as absent. |
| Unreadable Codex or Antigravity transcript | Refuses the whole line. |
| Claude Code transcript with invalid JSON lines | Skips invalid lines; a file with no parseable lines still adds with zero typed turns. |
| A named session is already in another group | Refuses the whole line. |

## Who the caller is

Group CLI commands infer the calling session from environment variables in this order:

| Order | Environment variable | Provider |
| --- | --- | --- |
| 1 | `CLAUDE_CODE_SESSION_ID` | Claude Code |
| 2 | `CODEX_THREAD_ID` | Codex |
| 3 | `ANTIGRAVITY_CONVERSATION_ID` | Antigravity |

Inside Antigravity, `ANTIGRAVITY_CONVERSATION_ID` identifies the calling session for group commands. Because scribe checks these variables in order, you do not need `--provider` just to identify the current session. Passing an explicit `--provider` selects only that provider's session variable and does not fall back to the others.
