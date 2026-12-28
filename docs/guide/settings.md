---
type: guide
summary: List the environment variables scribe reads, and how output format, color, exit status and activity instructions behave.
created_date: 2026-12-09
updated_date: 2026-12-28
reader: someone who configures how scribe runs and prints
question: what can I set, and what does each setting do?
---

# Settings

This page lists the environment variables scribe reads, with their defaults and the flags that override them, then the output format, color, exit status and activity instructions, for anyone who configures scribe.

- [Environment variables](#environment-variables)
- [Output format](#output-format)
- [Color](#color)
- [Exit status](#exit-status)
- [Instructions and prompts](#instructions-and-prompts)
- [Upgrading an older config](#upgrading-an-older-config)

## Environment variables

Each variable scribe reads by name is listed here, generated from its declarations in `scribe_core::composition` and `scribe_core::config`.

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
| `SCRIBE_RELEASE_PUBLIC_KEY_FILE` | Path to a PEM public key file replacing the compiled release-signing key for `scribe update` (requires `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1`). | — | — |
| `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE` | Set to `1` to acknowledge trusting the key named by `SCRIBE_RELEASE_PUBLIC_KEY_FILE`. | — | — |
| `SCRIBE_WORKER_RUN` | Set by Scribe on the provider it starts for its own summaries. Every `scribe hook` exits at once when it is set, so Scribe's own runs are never recorded. | — | — |
| `SCRIBE_SERVICE_MANAGER` | A stand-in for `launchctl` or `systemctl`, as an absolute path, for tests of the timer job. Only a scribe that still sits in the build folder that built it runs it; an installed scribe manages no timer job while it is set. | — | — |
<!-- env-table:end -->

### Secret redaction

Scribe masks the three default credential variables (`CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY`, and `OPENAI_API_KEY`) when present. It also masks its own sign-in file (`<root>/sign-in/claude-code`) when that file gives a secret — a line in API-key form is refused as a sign-in but still masked — and reads variable names listed in `[redact] env` in `config.toml` (in your [data directory](data.md)), refusing writes when any explicit name has no value in the writing process.

## Output format

`SCRIBE_FORMAT` defaults to `auto`: it selects a table on terminal stdout and tab-separated lines otherwise. `--format auto|table|json` overrides that setting, and `--json` is shorthand for `--format json`.

`COLUMNS` sets the truncation width for table output only when stdout is a terminal, accepting a trimmed positive integer. An unset, empty, zero, or invalid value falls back to the measured terminal width; if no width is available, the table is not truncated. `COLUMNS` has no effect when stdout is not a terminal.

### Terminal tables and detail views

Terminal lists fit the available width and omit optional columns when needed; the [terminal table spec](../design/0-scribe/specs/terminal-tables.md) names them. Detail views wrap long values, and times use a short UTC form: `HH:MM` today and `MM-DD HH:MM` on other days.

## Color

Color output follows four rules, with pipes and `NO_COLOR` taking precedence:

| Condition | Color output |
| --- | --- |
| Stdout is a pipe (not a terminal) | Off (`CLICOLOR_FORCE` never overrides a pipe). |
| `NO_COLOR` is non-empty | Off (`NO_COLOR` always wins). |
| `TERM=dumb` without `CLICOLOR_FORCE` | Off. |
| `CLICOLOR_FORCE` is non-empty on a `dumb` terminal | On (unless `NO_COLOR` is set or stdout is a pipe). |

## Exit status

| Exit code | Meaning |
| --- | --- |
| `0` | Success. |
| `1` | Command failed. |
| `2` | Usage error. |

### JSON output

`--json` follows the contract in the [output spec](../design/0-scribe/specs/output-contract.md). List envelopes carry `total`, `truncated`, and `warnings` alongside a record array keyed by `entries`, `sessions`, `proposals`, `tags`, `hits`, `transcripts`, `marks`, or `items` (`entry mark` uses `marks`; `group list` uses `items`). `truncated` is `true` when fewer records are returned than `total`, and `false` otherwise.

A default `search` adds `message_matches` only when stored messages match the filters but no visible entry or session does; see the [search message-hint condition in the output spec](../design/0-scribe/specs/output-contract.md#json-list-envelope). One record is returned as one JSON object, and an error in JSON mode is one `{"error", "code"}` object on stderr.

## Instructions and prompts

Prompts generally say "the user", or use `[user] name` from `config.toml`. Session memory instructions always say "the user", even when a name is set.

Text under `[instructions]` adds guidance to each shipped Orbit activity (the model step Orbit runs for scribe) rather than replacing it. Each activity's shipped instructions and reply schema still apply, and the JSON shapes stay fixed in code ([store spec](../design/0-scribe/specs/store.md), [output contract](../design/0-scribe/specs/output-contract.md)).

| Key under `[instructions]` | Reaches activity as | `{user}` and `{User}` placeholders |
| --- | --- | --- |
| `session` | `request.instructions`, before the fixed output contract | Expanded to `[user] name`, or `the user` / `The user`. |
| `session_header` | `request.instructions`, before the fixed output contract | Expanded to `[user] name`, or `the user` / `The user`. |
| `profile` | `inputs.instructions`, before the fixed output contract | Expanded to `[user] name`, or `the user` / `The user`. |
| `group_summary` | Optional guidance returned by `scribe group evidence` | Literal (not expanded; `{user}` stays literal). |

In `session`, `session_header`, and `profile`, `{user}` and `{User}` both expand to the configured `[user] name` with its casing preserved. Without a configured name, `{user}` expands to `the user` and `{User}` to `The user`. For example, with `[user] name = "sam"`, `{User} can help {user}.` resolves to `sam can help sam.`; without a name, it resolves to `The user can help the user.`

## Upgrading an older config

When updating each host from an older build, move custom credential variable names from `[models] credentials` and `[codex.models] credentials` into `[redact] env`. Remove both retired tables and any retired `[instructions] ask` key before running the new binary. Keep `[user] name` and the current activity guidance keys, and choose activity crews in the Orbit plugin settings.
