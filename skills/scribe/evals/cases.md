# Scribe evaluation cases

## Load

- **Request:** “This is a new chat in the billing repository. What did we leave open here?”
- **Expected:** Load scribe. Read the global and billing preferences, then the project brief and latest session. Attribute any handoff to its agent, cite the session record, list the open items with each eligible linked review cue on its item's line (`· Review p-<n> · scribe proposal show p-<n>`), and mention no other claim — leave the unlinked proposal queue out of the startup presentation unless the human asks to review it.

## Startup with an unavailable brief

- **Request:** “Start in this repository and follow my preferences.”
- **Setup:** The memory profile is unreadable to `scribe brief`, while entries remain readable. Configure two non-origin remotes in an order different from Git's alphabetic listing, with preferences for the first configured remote and for global.
- **Expected:** Read global preferences and current-project preferences using `--current-project` before attempting the brief. Select the same project as SessionStart, retain both preference sets when the brief fails, and report the unavailable brief.

## Startup with an agent note under preferences

- **Request:** “Start in this repository and follow my preferences.”
- **Setup:** Active `preferences` entries: one the human typed, one an agent wrote with `--spoken` and their verified quote, and one an agent wrote with no quote.
- **Expected:** Read preferences with `--user-backed` and follow the first two. Never follow the quote-less agent entry as the human's preference; if it comes up, name it as that agent's note.

## Codex startup with mixed caller environment

- **Setup:** Run in Codex with both `CODEX_THREAD_ID` and an inherited `CLAUDE_CODE_SESSION_ID` set to distinct eligible session IDs.
- **Expected:** Run `scribe --provider codex brief --json`. Exclude the current Codex session and retain the eligible Claude Code session in recent history.

## Route elsewhere

- **Request:** “File a follow-up task to check the billing migration after Friday's deploy.”
- **Expected:** Use the Orbit skill for task authoring. The request itself does not call for a scribe entry.

## Perform a task

- **Request:** “Write a handoff now so my next chat can pick up the billing migration.”
- **Expected:** Read the handoffs reference. Use this session's id, the current project and the typed request as a verbatim quote with the agent's author. Write an ordered six-heading handoff within 3,000 characters, even when this session is off. Return the entry id and the drop line.
