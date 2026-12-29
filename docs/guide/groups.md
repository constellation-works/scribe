---
type: guide
summary: Put sessions in a group with a typed /scribe group line, and see who scribe takes as the caller.
created_date: 2026-12-09
updated_date: 2026-12-29
reader: someone who runs several sessions on one piece of work and wants them together
question: how do I put sessions in a group, and which session does scribe take as the caller?
---

# Session groups

Type `/scribe group <slug>` in a session to join the open project group titled `<slug>`, which scribe creates first when it is absent.

## Contents

- [Join a group](#join-a-group)
- [How long a session is saved](#how-long-a-session-is-saved)
- [Add past sessions to a group](#add-past-sessions-to-a-group)
- [Codex forms](#codex-forms)
- [Automatic seats](#automatic-seats)
- [Transcript checks and refusals](#transcript-checks-and-refusals)
- [Who the caller is](#who-the-caller-is)

## Join a group

A group links sessions working on the same task and keeps eligible typed turns while it is open. Type `/scribe group <slug>` in Claude Code or Antigravity (or `$scribe group <slug>` in Codex; see [Codex forms](#codex-forms)) to create an open `project` group titled `<slug>` in the working directory's project if absent and join the calling session on an automatic **seat** (the named slot a session holds in a group, with role `member`).

Typing `/scribe group <slug>` from another session joins the same existing open group. A session stays in one group at a time until it leaves with `scribe group leave`; non-typed prompts are refused.

An agent joins from the CLI with the full group ID or a project slug:

```sh
scribe --provider codex group join g-12 --author aide
scribe group join <slug> --author <name>
```

Each join adds that session as its own member. Scribe chooses a free name based on your session ID, so sessions that join at the same time each get their own, and a repeated join changes nothing. The generated name appears in `seats` for compatibility and grants no Formation role. `--as`, `--role` and `--replace` are ignored with a notice: no join renames, replaces or removes another member.

## How long a session is saved

Opening and joining let Scribe save eligible typed messages, including earlier turns. An opener joins separately for ongoing capture.

| What happens | What is saved |
| --- | --- |
| The session stays a member | Its typed messages, until it leaves or the group closes. |
| You hand its work to another chat | Still its typed messages. The new chat joins as a second member. |
| You clear it in Claude Code and one new chat continues it | The new chat's messages from then on, and nothing more from the old chat. |
| The new chat leaves | Nothing more from either. The old chat does not start again. |
| The session leaves | Nothing more, and the messages saved only for the group are erased. |
| The group closes | Nothing more from anyone. What was saved stays. |

To stop saving a chat without closing the group, run `scribe group leave` in it, or type `/scribe group remove <session-id>` in any session. When a new chat was cleared from more than one chat, or another chat already continued the same one, nothing is carried over and the start message asks for a join.

### Close a group

`group close` and `group evidence` accept the same callers:

| Session | Authorized? |
| --- | --- |
| The opening session | Yes, by its own route, which is separate from the seat route. |
| The chat that continued the opening session after a clear, directly or through further clears | Yes, while it is the newest member of the opener's seat chain and its membership has not ended. |
| A chat that an older scribe seated in that chain | Only with `--quote`, even after a real clear, because that build recorded a clear and a replacement alike. |
| A former holder whose membership has ended | Not by the seat route, even when it becomes the last row left after its successor leaves. It may still use `--quote`, as any other session may. |
| Any other session | Only with `--quote` carrying words you typed there that contain the whole group id (`g-1` does not match `g-12`). |

### Close a linked group

If the group belongs to a [Formation](https://github.com/constellation-works/formation) group, close that one first. Then record its handoff in place of a summary. Use the group ID and revision that the successful close returned, not the suspended revision you passed to it:

```sh
scribe group close g-12 --formation-handoff g-12@7
```

Scribe keeps the two identifiers as you gave them. It does not call Formation or check that the close happened. You can add them to a group that is already closed, once: a different handoff is refused.

### Transcript guard

`group evidence` and `group close` check the calling session's transcript:

| Case | What scribe checks |
| --- | --- |
| No `--quote`, on an open group | The calling session's own transcript must verify on this host. |
| No `--quote`, on an already-closed group | The guard applies only when you add a missing Formation handoff. |
| With `--quote` | Scribe verifies the quoted span in the calling session's transcript instead. |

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
