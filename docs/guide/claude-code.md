---
type: guide
summary: Install the Claude Code package for scribe and see what its four hooks do.
created_date: 2026-12-09
updated_date: 2026-12-24
reader: someone who uses Claude Code and wants scribe in it
question: how do I install scribe for Claude Code, and what do its hooks do?
---

# Claude Code package

From a checkout of scribe, run `make install` and then `claude plugin install scribe --marketplace ./plugin`; the package's four hooks then run `scribe` in your Claude Code sessions.

## Install

Build and install the `scribe` binary with `make install`, then add the plugin from this checkout:

```sh
make install
claude plugin install scribe --marketplace ./plugin
```

That command registers [`plugin/.claude-plugin/marketplace.json`](../../plugin/.claude-plugin/marketplace.json) as a local marketplace (a manifest that installs from your checkout rather than a public registry). To verify the package layout, run `claude plugin validate plugin/claude-code`.

The package also ships the [scribe skill](../../skills/scribe/SKILL.md), which teaches the agent the [CLI](commands.md). Use it in sessions on the machine that holds your [data directory](data.md).

## Update the installed plugin

After a plugin change in this checkout, refresh the local marketplace and update the plugin:

```sh
claude plugin marketplace update scribe-local
claude plugin update scribe@scribe-local
```

`claude plugin update` takes effect the next time you restart Claude Code.

`make update-plugins` refreshes Claude Code (those two commands), Codex (`codex plugin add scribe@scribe-local --json`), and Antigravity (`agy plugin install ./plugin/antigravity`) in one step. Any harness not on `PATH` is skipped.

Orbit (the job runner for scribe's background passes) installs its copy of the plugin from outside the repository. See the [Orbit plugin README](../../plugin/.orbit-plugin/README.md#install-operator) for the commands and why.

## Hooks

`plugin/claude-code/` registers the `/scribe` slash command and four hooks (commands Claude Code runs at session lifecycle events). Each hook invokes the `scribe` binary on `PATH`.

| Hook event | Command | What it does |
| --- | --- | --- |
| `SessionStart` | `scribe hook session-start` | Shows open proposal and open-item counts when nonzero; injects the brief in interactive sessions. |
| `UserPromptSubmit` | `scribe hook user-prompt-submit` | Echoes `#scribe` markers, runs whole-line settling commands, and replies with what it marked, settled or refused. In a recorded chat it saves what you typed. |
| `Stop` | `scribe hook stop` | Saves what you typed in a recorded chat, hands open markers to the agent, fills older entry cite IDs, and marks switched-on passes due. |
| `SessionEnd` | `scribe hook session-end` | Marks the last pass due and final for a switched-on session. In a recorded chat it also saves the typed messages not stored yet. |

### SessionStart: counts and the brief

When nonzero, `SessionStart` tells you how many [proposals](marks.md#settle-a-proposal) (candidate records awaiting your decision) are open and how many open items (unresolved questions or tasks) wait for you.

In an interactive session, it also gives the agent the brief (`scribe brief`): memory, the selected project's most recently opened [group](groups.md) when one exists, `## Open items` across projects, and the last [sessions](sessions.md). Plain output omits `Last group` and JSON omits `last_group` when that project has no group. JSON adds `open_items` and every open claim grouped by tag.

An open question in the selected project that links an open proposal (`--related proposal:p-<n>`) ends with a review cue. With one linked proposal, it reads `Review p-7 · scribe proposal show p-7`. With several, it lists their IDs and ends with the literal `scribe proposal show ID`, for example `Review p-2, p-1 · scribe proposal show ID`; replace `ID` with one of the listed proposal identifiers to open that proposal. Settled proposals and missing targets produce no cue. Other claims stay off the brief and in `scribe proposal list`, and an open claim alone gives the agent nothing.

### UserPromptSubmit: markers and settling

`UserPromptSubmit` echoes each `#scribe` [marker](marks.md) in a typed prompt. Code fences, blockquotes, and quoted mentions are skipped; text you paste counts as typed.

It also applies each whole-line settling command (`#scribe approve`, `#scribe reject`, `#scribe retire`, or `#scribe forget`) and replies with what it marked, settled or refused.

### Stop: handoff, cites and cadence

`Stop` hands the session's open markers to the agent with the `entry add` command that records each, and echoes each marker to you. It also fills the message ID of an older entry's cite (the transcript pointer recording where an entry came from).

A line an older store already recorded verbatim is not handed over again, and settling commands are not replayed. For a session that is switched on, `Stop` also marks a [session pass](sessions.md) due on the `[catalog]` cadence in `config.toml` (the configuration file in your [data directory](data.md)).
