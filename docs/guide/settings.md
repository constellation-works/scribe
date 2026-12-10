---
type: guide
summary: List the environment variables scribe reads, and how output format, color, exit status and activity instructions behave.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who configures how scribe runs and prints
question: what can I set, and what does each setting do?
---

# Settings

This page lists the environment variables scribe reads, with their defaults and the flags that override them, then the output format, color, exit status and activity instructions, for anyone who configures scribe.

## Environment variables

Each variable scribe reads by name is listed here, generated from its
declarations in `scribe_core::composition` and `scribe_core::config`.
Scribe masks the three default credential variables when present. It also
reads names listed in `[redact] env` and refuses writes when any explicit
name has no value in the writing process.

When updating each host, move custom credential variable names from
`[models] credentials` and `[codex.models] credentials` into `[redact] env`.
Remove both retired tables and any retired `[instructions] ask` key before
running the new binary. Keep `[user] name` and the current activity guidance
keys. Choose activity crews in the Orbit plugin settings.

<!-- env-table:start -->
| Variable | Meaning | Default | Flag |
|---|---|---|---|
| `SCRIBE_ROOT` | The data directory. | `$HOME/.scribe` | `--root` |
| `SCRIBE_FORMAT` | The output format. | `auto` | `--format` |
| `SCRIBE_LOG` | The log filter for stderr, in `tracing` syntax such as `debug`. | `warn` | — |
| `NO_COLOR` | Any non-empty value turns color off. | — | — |
| `CLICOLOR_FORCE` | Any non-empty value turns color on for a terminal, even a `dumb` one; `NO_COLOR` still wins. | — | — |
| `TERM` | The terminal type, such as `dumb`. | — | — |
| `COLUMNS` | The width in columns that a table must fit, when it is a positive number. | — | — |
| `HOME` | The home directory; the default data directory is under it. | — | — |
| `CLAUDE_CONFIG_DIR` | Where Claude Code keeps its state, and so its transcripts under `projects`. | `$HOME/.claude` | — |
| `CODEX_HOME` | Codex's state directory. Codex transcripts are read from its `sessions` and `archived_sessions`. | `$HOME/.codex` | — |
| `CLAUDE_CODE_ENTRYPOINT` | Set by Claude Code on its hooks: `cli` in an interactive session, `sdk-cli` for `claude -p`. Only `cli` and `claude-desktop` get the memory page at session start. | — | — |
| `CLAUDE_CODE_SESSION_ID` | The Claude Code session a command runs in. `group` names it as the caller, and `entry add` reads it for a quote-less refresh. | — | — |
| `CODEX_THREAD_ID` | The Codex session a command runs in, which `group` names as the caller for Codex. | — | — |
| `ANTIGRAVITY_APP_DATA_DIR` | Where Antigravity keeps its state and transcripts under `brain`, searched alongside the existing `$HOME/.gemini/antigravity-cli`, `antigravity` and `antigravity-ide` directories. | — | — |
| `ANTIGRAVITY_CONVERSATION_ID` | The Antigravity conversation a command runs in, which `group` names as the caller. | — | — |
| `PATH` | The directories searched for the `claude` or `codex` program, and for `curl` and `npm` by `update`. `init` refuses a runtime that is not executable on them. | — | — |
| `CLAUDE_CODE_OAUTH_TOKEN` | Claude Code sign-in token. Scribe masks its value when set. | — | — |
| `ANTHROPIC_API_KEY` | Anthropic API key. Scribe masks its value when set. | — | — |
| `OPENAI_API_KEY` | OpenAI API key. Scribe masks its value when set. | — | — |
| `COMPUTERNAME` | The host name on Windows, which records carry as their host label. | — | — |
<!-- env-table:end -->

## Output format

`SCRIBE_FORMAT` defaults to `auto`: it selects a table on terminal stdout and
tab-separated lines otherwise. `--format auto|table|json` overrides that
setting; `--json` is shorthand for `--format json`.

`COLUMNS` sets the truncation width for table output only when stdout is a
terminal. It accepts a trimmed positive integer. An unset, empty, zero or
invalid value falls back to the measured terminal width; if no width is
available, the table is not truncated. `COLUMNS` has no effect when stdout is
not a terminal.

## Color

Color is off in a pipe, when `NO_COLOR` is non-empty, and for `TERM=dumb`. A
non-empty `CLICOLOR_FORCE` overrides `TERM=dumb` and never overrides
`NO_COLOR` or a pipe.

## Exit status

Exit status is 0 on success, 1 when a command fails and 2 on a usage error.
`--json` is the contract in the
[output spec](../design/0-scribe/specs/output-contract.md): list envelopes include
`total`, `truncated` and `warnings` alongside a record array keyed by
`entries`, `sessions`, `proposals`, `tags`, `hits`, `transcripts`, `marks` or
`items` (`mark list` uses `marks`; `group list` uses `items`). `truncated` is
true when fewer records are returned than `total`, and false otherwise. A
default `search` adds `message_matches` only when stored messages match the
filters but no visible entry or session does; see the
[search message-hint condition in the output spec](../design/0-scribe/specs/output-contract.md#json-list-envelope).
One record is an object, and an error in JSON mode is one `{"error", "code"}`
object on stderr.

## Instructions and prompts

Prompts generally say "the user", or use `[user] name` from `config.toml`;
session memory instructions always say "the user", even when a name is set.
Text under `[instructions]` for `session`, `session_header` and `profile` is
guidance for the shipped Orbit activity, not a replacement for it. The session
and header texts reach their activities as `request.instructions`; the profile
text reaches its activity as `inputs.instructions`. Each is applied before that
activity's fixed output contract, and the activity's shipped instructions and
reply schema still apply. In the `session`, `session_header` and `profile`
text, `{user}` and `{User}` both expand to the configured name with its casing
preserved. Without a configured name, `{user}` expands to `the user` and
`{User}` to `The user`. For example, with `[user] name = "sam"`,
`{User} can help {user}.` resolves to `sam can help sam.`; without a name, it
resolves to `The user can help the user.`
`group_summary` is the exception to the placeholder rule: it adds optional
guidance beside the fixed instructions and reply schema of Orbit's group-close
summary activity, and the text reaches that activity as written, so `{user}`
stays literal there. The JSON shapes stay fixed in code
([store spec](../design/0-scribe/specs/store.md),
[output contract](../design/0-scribe/specs/output-contract.md)).
