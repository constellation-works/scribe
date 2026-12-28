---
type: guide
summary: Write scribe's skill and hooks into an existing project with scribe init.
created_date: 2026-12-09
updated_date: 2026-12-28
reader: someone who has a project and wants scribe's skill and hooks in it
question: how do I set up scribe in a project with scribe init?
---

# Project init

Run `scribe init --provider codex --target /absolute/path/to/project`, or `--provider claude-code`, to write scribe's skill and hooks into a project that already exists.

## Run scribe init

The provider-neutral [scribe skill](../../skills/scribe/SKILL.md) is embedded in the `scribe` binary, so installing `scribe` is enough to set up another project:

```sh
scribe init --provider codex --target /absolute/path/to/project
scribe init --provider claude-code --target /absolute/path/to/project
```

`scribe init` requires an existing project directory and the selected runtime (`codex` or `claude`) on `PATH`. It writes the skill and lifecycle hooks (commands the harness runs at session events). Do not initialize project hooks and install the native plugin for the same project unless you want both hook sources.

## Finish setup after init

`scribe init` does not grant hook trust or turn cataloging on. Restart the provider after running it.

In Codex, review the hooks in **Settings > Hooks** (desktop) or `/hooks` (CLI). A changed package needs that review again.

Loading the skill changes no recording state. Type one of these exact control commands in a session to manage cataloging (see [sessions](sessions.md) and [session groups](groups.md)):

| Action | Claude Code or Codex | Codex skill form |
| --- | --- | --- |
| Start cataloging | `/scribe on` | `$scribe on` |
| Stop cataloging | `/scribe off` | `$scribe off` |
| Check status | `/scribe status` | `$scribe status` |
| Join or open a group | `/scribe group <slug>` | `$scribe group <slug>` or `[$scribe](.../scribe/SKILL.md) group <slug>` |

## Summaries

For Claude Code, `scribe init` at a terminal ends with a question: it says what summaries send and where, and asks `Summarise recorded chats? [y/N]`. Only `y` or `yes` turns them on. It then does what [`scribe summary on`](commands.md) does: it installs the timer that starts `scribe summary run` every five minutes, and asks for Scribe's own sign-in at a prompt that does not show what you paste.

After any other answer nothing changes and `scribe init` does not ask again; run `scribe summary on` when you want them. Ctrl-C at the question leaves the project set up, and the next `scribe init` asks.

Without a terminal, or with `--json`, `scribe init` asks nothing. A script passes `--summaries` to say yes for a user who has read the notice and agreed. `scribe init` also asks nothing where summaries were turned on or off before, or where the data directory already holds summaries. For Codex it says that summaries are not available yet, and refuses `--summaries`.

## What scribe init writes

`scribe init` writes the skill directory (including `SKILL.md`, its references, and its evaluation cases), the provider's hook configuration, and a private `scribe-init.json` receipt (a file recording what `init` owns).

| Provider | Skill directory | Hook config | Receipt |
| --- | --- | --- | --- |
| Codex | `.agents/skills/scribe/` | `.codex/hooks.json` | `.codex/scribe-init.json` |
| Claude Code | `.claude/skills/scribe/` | `.claude/settings.json` | `.claude/scribe-init.json` |

Each hook command points to the absolute path of the installed `scribe` binary. Unrelated hooks and configuration are preserved, and created state is owner-only.

`scribe init` also records the provider and the resolved project directory in the data directory (`init_targets` in `scribe.db`); [`scribe update`](update.md#projects-with-no-record) converges only recorded projects. The `--json` report's `recorded` is `true` when this run added the record, and the text output prints a `recorded` line.

Rerunning `scribe init` in a project set up before the record existed records it and leaves files that are already current unchanged. It is an ordinary `init`, so a binary at another path or a newer bundled skill also updates the files `init` owns (`changed: true`); review the provider hooks afterwards. Pass the same `--root` as the `scribe update` that reported the project, so the record lands in the data directory that update reads.

## Receipts, locks and refusals

The private `scribe-init.json` receipt in the provider configuration directory tracks owned skill content and hook definitions. It uses format 2, which also records the bundled skill files; this binary reads formats 1 and 2.

A persistent `.scribe-init.lock` file in the project root serializes initialization so two runs cannot collide. Do not remove it while an initializer is running.

| Case | What `scribe init` does |
| --- | --- |
| Repeated run with no changes | Reports every owned file as unchanged. |
| Upgrade with unchanged owned files | Replaces only unchanged owned artifacts. |
| Owned file edited by you | Stops with a conflict instead of overwriting your edits. |
| Receipt format other than 1 or 2 | Refuses it as an unsupported receipt format. |
| Symlinked or foreign-writable target | Refuses the target without writing. |
