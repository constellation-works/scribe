---
type: guide
summary: Install the Claude Code package for scribe and see what its four hooks do.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who uses Claude Code and wants scribe in it
question: how do I install scribe for Claude Code, and what do its hooks do?
---

# Claude Code package

From a checkout of scribe, run `make install` and then `claude plugin install scribe --marketplace ./plugin`; the package's four hooks then run `scribe` in your Claude Code sessions.

## Install

Install from this checkout after `make install`:

```sh
claude plugin install scribe --marketplace ./plugin
```

[`plugin/.claude-plugin/marketplace.json`](../../plugin/.claude-plugin/marketplace.json)
is the local marketplace that command adds. `claude plugin validate plugin/claude-code`
checks the package. An install after a plugin change runs:

```sh
claude plugin marketplace update scribe-local
claude plugin update scribe@scribe-local
```

`make update-plugins` runs those two commands and the Codex
`codex plugin add scribe@scribe-local --json` in one step.

Orbit's copy of the plugin is installed from outside the repository. The
commands and the reason are in the
[plugin README](../../plugin/.orbit-plugin/README.md#install-operator).
`claude plugin update` applies on the next Claude Code restart.

The package ships the same skill, which teaches the [CLI](commands.md). The skill is
for sessions on the machine where the data directory lives.

## Hooks

`plugin/claude-code/` registers four hooks that run the `scribe` binary on
`PATH`, and the `/scribe` command.

- `SessionStart` runs `scribe hook session-start`. It tells you how many
  proposals are open and how many open items wait for you (when nonzero)
  and, in an interactive session, gives the agent the brief
  (`scribe brief`: memory, the selected project's most recently opened group
  when one exists, `## Open items` across projects, and the last sessions;
  JSON adds `open_items` and every open claim by tag). An open question of
  the selected project that links an open proposal (`--related proposal:p-<n>`)
  ends in `Review p-<n> · scribe proposal show p-<n>`; settled proposals and
  missing targets produce no cue. Other claims stay off
  the page and in `scribe proposal list`, and an open claim alone gives the
  agent nothing. Plain
  output omits the `Last group` section and JSON omits `last_group` when that
  project has no group.
- `UserPromptSubmit` runs `scribe hook user-prompt-submit`. It echoes each
  `#scribe` marker of the typed prompt (code fences, blockquotes and quoted
  mentions are skipped; text you paste counts as typed), applies each whole-line
  `#scribe approve|reject|retire|forget`, and replies with what it marked,
  settled or refused.
- `Stop` runs `scribe hook stop`. It hands the session's open markers to the
  agent, with the `entry add` command that records each, echoes each to you,
  and fills the message id of an older entry's cite. A line an older store
  already recorded verbatim is not handed over again, and settling commands are
  not replayed. For a session that is on, Stop also marks a pass due on the
  `[catalog]` cadence in `config.toml`.
- `SessionEnd` runs `scribe hook session-end`, which marks the last pass due
  and final.
