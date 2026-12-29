# Scribe user guide

Scribe keeps a local record of preferences you mark and chats you choose to catalog. When you come back to a project, you or your agent can search those records and follow a result back to its source.

This guide follows [Scribe v0.10.0](https://github.com/constellation-works/scribe/releases/tag/v0.10.0).

[Install](#install) · [First steps](#first-steps) · [Daily commands](#daily-commands) · [Common trouble](#common-trouble)

## Install

On macOS or glibc-based Linux, use an arm64 or x86_64 machine. With Node.js 18 or newer, follow the [npm installation steps](https://github.com/constellation-works/scribe/tree/v0.10.0/npm) for the global package `@orbit-tools/scribe`. For a signed download, follow [Install without npm](https://github.com/constellation-works/scribe/blob/v0.10.0/README.md#quick-start).

Open a terminal and check which version is on your path.

```sh
scribe --version
```

The examples below use v0.10.0. By default Scribe keeps its data in `~/.scribe`.

## First steps

This walkthrough uses Codex. For another app, see [Claude Code](https://github.com/constellation-works/scribe/blob/v0.10.0/docs/guide/claude-code.md) or [Antigravity](https://github.com/constellation-works/scribe/blob/v0.10.0/docs/guide/antigravity.md).

1. Open a terminal at the root of an existing project. Make sure the Codex CLI is on your path. If you already use the native Scribe plugin here, skip project setup to avoid duplicate hooks.
2. To install the skill and hooks for this project, run the following command.

   ```sh
   scribe init --provider codex --target "$PWD"
   ```

3. Restart or resume Codex in the project. In the desktop app, open **Settings → Hooks** and review the hooks before trusting them.
4. In a chat, type a sentence you want to keep, such as “Always display the timezone beside a timestamp. #scribe”. After the reply, the hook passes the marked sentence to the agent to record with your original words.
5. Look for the saved entry in your terminal.

   ```sh
   scribe search "timezone"
   ```

Marking one sentence and cataloging a chat are separate choices. Project setup leaves recording off. See [session controls](https://github.com/constellation-works/scribe/blob/v0.10.0/docs/guide/sessions.md) to start or stop cataloging.

## Daily commands

| When you want to… | Run |
| --- | --- |
| Catch up before starting work | `scribe brief` |
| Find entries and sessions using local search | `scribe search "timezone"` |
| Read active preferences backed by your words | `scribe entry list --tag preferences --status active --user-backed` |
| List cataloged Codex sessions | `scribe --provider codex session list` |
| Review pending proposals with their sources | `scribe proposal list --state open --json` |

Search runs locally without a model call. A new store can return an empty list. Treat past summaries as context and check the source before acting on an old decision.

## Common trouble

**A marked sentence is missing.** Wait for the reply to finish. Check for marks that still need an entry with `scribe --provider codex mark list`. If you saw no mark when you sent the message, check the project's hooks and restart the app. See [how marks work](https://github.com/constellation-works/scribe/blob/v0.10.0/docs/guide/marks.md).

**The session list is empty.** Check that you opted into cataloging in that chat. Project setup does not start a scheduler. The [Codex guide](https://github.com/constellation-works/scribe/blob/v0.10.0/docs/guide/codex.md#session-pass) explains when a session pass runs.

**Summaries seem stuck.** Run `scribe status` to see waiting chats, the latest success and the suggested next step. This read-only check starts no work.

**Records appear to be missing in another terminal.** Check whether the terminals use the same home directory and `SCRIBE_ROOT`. See [data storage](https://github.com/constellation-works/scribe/blob/v0.10.0/docs/guide/data.md) and the [command guide](https://github.com/constellation-works/scribe/blob/v0.10.0/docs/guide/commands.md).
