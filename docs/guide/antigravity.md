---
type: guide
summary: Install the scribe package for Antigravity, and see how scribe reads Antigravity transcripts.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who uses Antigravity and wants scribe in it
question: how do I install the Antigravity package, and how does scribe read an Antigravity transcript?
---

# Antigravity

Install the native package with `agy plugin install ./plugin/antigravity`, and read Antigravity transcripts by passing `--provider antigravity`.

## Antigravity transcripts

Select Antigravity with `--provider antigravity`. Scribe reads
`brain/<conversation-id>/.system_generated/logs/transcript.jsonl` below
`ANTIGRAVITY_APP_DATA_DIR` and the existing
`~/.gemini/antigravity-cli`, `~/.gemini/antigravity`, and
`~/.gemini/antigravity-ide` roots. List and show work from any shell with access to the same roots.

```sh
scribe --provider antigravity transcript list --since 2026-11-01 --json
scribe --provider antigravity transcript show <id> --json
```

Only the `<USER_REQUEST>` in a host-attributed explicit user input supplies
typed words. Group join and backfill use these words and skip injected
metadata, settings, skills, and tool output.

Antigravity is transcript-only. For model work, use the Orbit jobs
`scribe-session-pass`, `scribe-session-catalog`, and `scribe-session-rebuild`.
A typed `/scribe catalog <id>` there includes `"provider":"antigravity"`
in the catalog job input. The direct `session catalog` command refuses
Antigravity and prints no job command.
Those jobs run in Orbit's sandbox, so they do not search `$HOME`. Set
`antigravity_home` in the [Orbit plugin](../../plugin/.orbit-plugin/README.md)
to one absolute app-data directory, for example
`/home/<user>/.gemini/antigravity-cli`, never `~/.gemini` as a whole. The
grant is read-only and the default is empty, which leaves Antigravity
transcripts out of the plugin. The same setting exists on the
[generated Codex package](../../plugin/orbit-codex/README.md). The retired
`[models]` and `[codex.models]` tables are rejected by config loading.
`scribe init` refuses Antigravity; its lifecycle hooks come from the native
plugin below.

## Antigravity package

`plugin/antigravity/` is a native Antigravity plugin: `plugin.json`, a
root-level `hooks.json`, `bin/scribe-hook` and a mirrored copy of the scribe
skill. Install it from a checkout with `make update-plugins` (it runs
`agy plugin install ./plugin/antigravity` when `agy` is on `PATH`), or by hand:

```sh
agy plugin validate plugin/antigravity --strict
agy plugin install ./plugin/antigravity
```

The hooks run in the plugin folder as `sh ./bin/scribe-hook <event>`, which
runs `scribe --provider antigravity hook <event>`. The wrapper uses
`SCRIBE_BIN` (an absolute path), then `scribe` on `PATH`, then
`~/.cargo/bin/scribe`. Without a binary it prints `{}` and records nothing.

- `SessionStart` runs `hook session-start`. It injects the brief as the
  system message and shows you the open proposals and open items counts as
  `user_markdown`, so the counts never reach the model.
- `PreInvocation` runs `hook user-prompt-submit`. The prompt counts only when
  the conversation log's last host-attributed `<USER_REQUEST>` has the same
  text as `lastUserInput`; the log's words are applied. A
  `/scribe on|off|status|group|catalog|continue` line answers in
  `user_markdown` and ends the invocation with
  `terminationBehavior: "terminate"`, so it spends no model turn. A
  `#scribe` marker or settling line is echoed without ending it. Each typed
  turn applies once: the ingestion cursor holds the last turn processed, so a
  later invocation of the same turn prints `{}`. A scribe line in a prompt the
  log does not show yet is refused, and Stop applies it once the log has it.
- `Stop` runs `hook stop`. Unrecorded `#scribe` markers are handed to the
  agent with `{"decision": "continue", "reason": ...}`, once. A stop with
  `continuationActive: true` hands nothing over, so it never loops. Any other
  stop message, such as a refusal (a missing transcript or an unverified
  check) or a replayed control answer, is shown to you in `user_markdown` with
  no `decision`. A switched-on conversation's pass is marked due by the same cadence as
  Claude Code. Antigravity has no `SessionEnd`; `hook session-end` refuses it.
