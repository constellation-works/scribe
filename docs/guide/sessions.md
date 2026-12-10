---
type: guide
summary: Catalog a session, run a pass over it, switch it off and on, and carry it on in another with handoff and link controls.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who wants scribe to keep a record of a chat session
question: how do I catalog a session, run a pass, deactivate or activate it, and link it to another?
---

# Sessions

Type `/scribe on` in Claude Code or Antigravity, or `$scribe on` in Codex, to catalog a session; a pass then writes its records, and `scribe session deactivate <id>` and `scribe session activate <id>` mark it inactive or active.

## Catalog a session and run a pass

`/scribe on` in Claude Code or Antigravity, or an exact `$scribe on` in Codex,
catalogs that session. Antigravity's typed controls are
`/scribe on|off|status|group|catalog|continue` ([Antigravity package](antigravity.md#antigravity-package)).
The Orbit job `scribe-session-pass` writes records for due sessions and
checks the tails of switched-on sessions for turns the hooks missed. It
proposes qualifying claims from your turns. `scribe session pass` settles
empty or unchanged windows and points you to the job when it finds new work.

## Typed controls and links

A prompt whose first line is `/scribe on`, `/scribe off` or `/scribe status`
is answered by `UserPromptSubmit` and never reaches the model. So are
`/scribe on --from <id>`, `/scribe link <id> [--type continues]`, `/scribe catalog <id>`,
and `/scribe group <slug>` (also `/scribe:scribe …`). The link forms connect
this session to the one it was spawned from or continues, and refuse an
unknown id, a self-link or a cycle.

## Handoff after a clear

After a desktop clear, the transcript names
the previous session. When its newest active handoff has mode `continue`, the
hook puts that body before the brief, carries the recording switch and writes
a `continues` link. If the ancestry is missing, type
`/scribe continue <handoff-id>`. A `new` handoff starts with the ordinary
brief. Orbit runs session distillation when a pass needs it.

## Deactivate and activate

The scan also deactivates sessions with no messages for
`[sessions] inactive_after_days` (the default named in `scribe consistency scan
--help`). By hand:

```sh
scribe session deactivate <id> --author opus --reason 'the feature was removed'
scribe session activate <id> --author opus --pin
```
