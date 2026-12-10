---
type: guide
summary: Put sessions in a group with a typed /scribe group line, and see who scribe takes as the caller.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who runs several sessions on one piece of work and wants them together
question: how do I put sessions in a group, and which session does scribe take as the caller?
---

# Session groups

Type `/scribe group <slug>` in a session to join the open project group titled `<slug>`, which scribe creates first when it is absent.

## Typed group lines

`/scribe group <slug>` creates an open
`project` group titled `<slug>` in the working directory's project if absent and
joins the calling session on an automatic seat: the first eight ID characters,
then the full ID, then the first available numbered name. Numbered names use
the first 116 ID characters plus `-2`, `-3`… (or the whole ID when shorter),
so a 128-character ID of `a`s gets 116 `a`s plus `-2` when its short and full
names are already taken. A join never displaces a seat and uses role `member`;
when typed from another session, the command joins the existing open group
(one group per session until `scribe group leave`; non-typed prompts are
refused). `/scribe group add <slug> <session-id>...` adds only the named
sessions to the group, creating it when absent. The session typing the line is
included only when its ID is explicitly named. For each named session, scribe
checks and reads a transcript on disk before storing its typed turns; if no
transcript exists, the session gets membership only.
If a present transcript fails its checks or cannot be read, the hook refuses
the whole line before writing membership; it does not treat that transcript as
absent. An unreadable Codex or Antigravity transcript also refuses the line. Claude
Code skips lines that are not valid JSON, so a transcript with no parseable
lines can still be added with zero typed turns. A session already in another
group also refuses the whole line. It is a typed line only; there is no
terminal command. Codex accepts the
same `/scribe group <slug>`, `$scribe group <slug>`,
`$scribe group add <slug> <session-id>...`, and skill mention link `[$scribe](.../scribe/SKILL.md) group <slug>` once the host
rollout verifies the typed turn.

## Who the caller is

Inside Antigravity,
`ANTIGRAVITY_CONVERSATION_ID` identifies the calling session for group
commands. Group commands infer the caller from `CLAUDE_CODE_SESSION_ID`, then
`CODEX_THREAD_ID`, then `ANTIGRAVITY_CONVERSATION_ID`. An explicit
`--provider` selects only that provider's session variable and does not fall
back. List and show work from any shell with access to the same roots. back.

```sh
scribe group join <group> --as reviewer --author aide
```
