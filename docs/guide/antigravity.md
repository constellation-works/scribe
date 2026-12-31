---
type: guide
summary: Install the scribe package for Antigravity, and see how scribe reads Antigravity transcripts.
created_date: 2026-12-09
updated_date: 2026-12-31
reader: someone who uses Antigravity and wants scribe in it
question: how do I install the Antigravity package, and how does scribe read an Antigravity transcript?
---

# Antigravity

Install the native package with `agy plugin install ./plugin/antigravity`, and read Antigravity transcripts by passing `--provider antigravity`.

- [Antigravity package](#antigravity-package)
- [Antigravity transcripts](#antigravity-transcripts)

## Antigravity package

Validate and install the native Antigravity plugin from a checkout:

```sh
agy plugin validate plugin/antigravity --strict
agy plugin install ./plugin/antigravity
```

You can also install or refresh it with `make update-plugins`, which runs `agy plugin install ./plugin/antigravity` whenever `agy` is on `PATH`.

`plugin/antigravity/` holds `plugin.json`, a root-level `hooks.json`, `bin/scribe-hook`, and a mirrored copy of the [scribe skill](../../skills/scribe/SKILL.md). `scribe init` refuses Antigravity; its lifecycle hooks (commands Antigravity runs on conversation events) come from this native plugin.

### How the hook wrapper finds scribe

The hooks run inside the plugin folder as `sh ./bin/scribe-hook <event>`, which invokes `scribe --provider antigravity hook <event>`. The wrapper resolves the binary in this order:

| Order | Source | Behaviour |
| --- | --- | --- |
| 1 | `SCRIBE_BIN` | A nonempty value selects this override. It is used only when it names an absolute executable; otherwise the hook prints `{}` and stops, without checking `PATH` or Cargo even if either has a working `scribe`. |
| 2 | `scribe` on `PATH` | Checked only when `SCRIBE_BIN` is unset or empty. Uses the first executable `scribe` on `PATH`. |
| 3 | `~/.cargo/bin/scribe` | Checked only when `SCRIBE_BIN` is unset or empty and no executable `scribe` is found on `PATH`. |
| 4 | None found | When `SCRIBE_BIN` is unset or empty and neither fallback has an executable, prints `{}` and records nothing. |

### What each hook does

| Event | Route | Summary |
| --- | --- | --- |
| `SessionStart` | `SessionStart` runs `hook session-start` | Injects the brief as the system message; prints `{}` when there is no brief. |
| `PreInvocation` | `PreInvocation` runs `hook user-prompt-submit` | Verifies typed prompts against the log, applies controls and settling lines, and echoes `#scribe` markers to the agent. |
| `Stop` | `Stop` runs `hook stop` | Hands unrecorded `#scribe` markers to the agent once, replays deferred lines, tells the agent once of a [step written twice](#a-step-number-written-twice), saves what you typed in a recorded chat, and marks switched-on passes due. |
| `SessionEnd` | `hook session-end` (refused) | Antigravity has no `SessionEnd` hook; `hook session-end` refuses it. |

### SessionStart

`SessionStart` injects the brief (`scribe brief`) as the system message: `{"injectSteps":[{"systemMessage":{"systemMessage":"..."}}]}`. Open [proposal](marks.md#settle-a-proposal) and open-item counts are not shown on Antigravity, and they never reach the model. They used to travel in `systemMessage.metadata.user_markdown`, but Antigravity `hub-2.39.0`'s `utils.ScrubInternalFields` panics on that field (`type mismatch: cannot convert string to message`), which dropped the whole reply. Scribe omits `metadata` until Antigravity accepts string entries there.

### PreInvocation

A prompt counts only when the conversation log's last host-attributed `<USER_REQUEST>` matches `lastUserInput`; scribe applies the log's words.

Among the typed controls (`/scribe on|off|status|group|catalog|continue`), `/scribe on|off|status|group|catalog` and a refused `/scribe continue` answer as an `errorMessage` step and end the invocation: `{"injectSteps":[{"errorMessage":{"userMessage":"..."}}],"terminationBehavior":"terminate"}`, spending no model turn. A successful `/scribe continue <handoff-id>` injects the restored handoff as a system message without `metadata` or `terminationBehavior`, so the invocation proceeds. A `#scribe` [marker](marks.md) or settling line does not end the invocation either; its agent-facing echo or note is injected as that system message, and its user-only echo is not printed. A prompt-verification refusal (such as an unverified or missing transcript) also reaches the agent as that system message without terminating.

Scribe uses the ID of the last processed turn as a cursor. A later invocation of the same turn prints `{}`. If the log does not show a prompt yet, Scribe refuses its scribe line until `Stop` can verify it. If a step number appears on more than one row, Scribe runs no line from the ambiguous step and reports only the step number.

### Stop

`Stop` hands unrecorded `#scribe` markers to the agent once with `{"decision": "continue", "reason": ...}`. The notice of a [step written twice](#a-step-number-written-twice), combined with a shortened message where one qualifies, is such a reason too. A stop with `continuationActive: true` hands nothing over and tells nothing, so it never loops; it also stops before a qualifying shortened row of a step still open, so the next hook sends one combined notice.

`Stop` accepts only `decision` and `reason`; Antigravity rejects `injectSteps` there (`unknown field "injectSteps"`). Any other stop message, such as a refusal (a missing transcript or an unverified check) or a replayed control answer, is not printed: `Stop` prints `{}` and never asks the agent to continue. A switched-on conversation's [session pass](sessions.md) is marked due by the same cadence as Claude Code.

## Antigravity transcripts

Pass `--provider antigravity` to list or show Antigravity transcripts from any shell with access to the same roots:

```sh
scribe --provider antigravity transcript list --since 2026-11-01 --json
scribe --provider antigravity transcript show <id> --json
```

Scribe reads `brain/<conversation-id>/.system_generated/logs/transcript_full.jsonl` (the name Antigravity's hooks send in `transcriptPath`), or `transcript.jsonl` when the full log is absent or over 64 MiB, below `ANTIGRAVITY_APP_DATA_DIR` and whichever of these default roots exist:

- `~/.gemini/antigravity-cli`
- `~/.gemini/antigravity`
- `~/.gemini/antigravity-ide`

Only the `<USER_REQUEST>` block in a host-attributed explicit user input supplies typed words. [Group](groups.md) join and backfill use those words and skip injected metadata, settings, skills, and tool output.

### A step number written twice

Each row of the log has a step number. If another row repeats a number, Scribe can no longer tell which text you typed. It keeps the texts but ignores their commands, approvals, instructions and `#scribe` markers. An agent cannot quote them as your words. Actions Scribe took before the repeat still stand.

The hook that passes the last retained text reports the step number once. If `PreInvocation` returns a blocking answer, you see the notice in that answer. Otherwise, a `PreInvocation` notice goes only to the agent as a system message, including when `/scribe continue <handoff-id>` succeeds; a `Stop` notice goes to the agent as a continuation reason. A later typed copy triggers the notice even if the cursor already passed the first text. If only a non-input row repeats the number after that point, there is nothing left to refuse and no notice. Send the message again if it mattered.

If Antigravity cuts a message short in the repeated step, Scribe includes advice to send it again in shorter messages when the chat is recorded or the cut text contains a Scribe line. A Scribe line in your submitted prompt also counts if the prompt corresponds to the last user input in the log and that input is shortened. An earlier cut qualifies through the recorded chat or its own retained text. Scribe never records the cut text.

The hook combines the notices when the pass that closes the repeated step encounters a qualifying shortened input of that step. If Scribe starts mid-chat, the notice can also cover a cut earlier in the same step: with no cursor, Scribe checks that step without replaying old commands; with a cursor on a later turn, it includes the advice on the first repeat. If the cursor is on a cut message already reported, a later plain copy gets only the repeated-step notice. A later copy that is itself shortened and qualifies for advice produces the combined notice.

The combined notice uses the same channels: a blocking `PreInvocation` answer shows it to you before the agent can respond; a non-blocking `PreInvocation`, including a successful `/scribe continue`, sends it only to the agent as a system message. When `Stop` emits it, the agent receives it as the continuation reason.

In a recorded chat, `scribe message list` may still show those texts. Their presence does not establish who typed them. Scribe omits control lines, removes fenced code and excludes empty texts, texts containing finance words and sensitive events.

### A long message in a very long chat

Once a chat's `transcript_full.jsonl` is over 64 MiB, Scribe reads `transcript.jsonl` beside it. Antigravity cuts the middle out of long texts there, at about 4,000 characters. Scribe does not take such a message as typed by you: a `/scribe` line, an approval, an instruction or a `#scribe` marker in it does nothing, an agent cannot quote it, and it is not saved.

In a recorded chat, or when the retained text has a Scribe line, Scribe says so once and names the step. A Scribe line in your submitted prompt also counts when the last user input in the log is the shortened version of that prompt. Send the message again in shorter parts if it mattered.

### Orbit jobs and settings

Antigravity is transcript-only. For model work, use Orbit (the job runner for scribe's model steps) with the jobs `scribe-session-pass` and `scribe-session-catalog`.

When the Antigravity summary switch has never been set, a successful typed `/scribe catalog <id>` starts or resumes the catalog and prints the job command: `orbit run job scribe-session-catalog --input session=<id> --input author=<name> --input provider=antigravity`. The `--input provider=antigravity` flag, after `author`, points the job at the Antigravity transcript. Its windows run on the next `scribe-session-pass` Orbit job run, or now with that command. When summaries are Off, the successful typed hook reply says summaries are off, nothing writes the windows, and Scribe cannot summarise Antigravity chats yet; it offers no job. The audited direct `session catalog` command first resolves the named id against the transcripts on disk, only to attribute its audit line; an id that does not resolve names no target there. That resolution is not catalog validation. Inside the command, while the summary switch was never set (the Orbit path), the provider-level refusal fires next, before the reserved-author check and before full catalog validation (resolving the target to a readable, not-forgotten transcript and reading it), and it prints no job command.

Once `scribe --provider antigravity summary off` has set that switch to off, the provider-level refusal no longer applies. The reserved-author check runs next, then full catalog validation. The catalog gate writes a new due catalog switch when none stands and no record exists. A same-provider catalog switch that is on and due resumes without a new switch, even with a partial record. Incompatible targets are refused instead: any existing switch that is not a resumable catalog switch, a record with no switch, or a resumable catalog switch belonging to another provider.

On success, `--json` carries `remaining: 1` beside the session's `waiting` pass, while plain and table output show only the `waiting` row and no `remaining`. In every mode, the no-writer notice `the catalog switch is on; summaries are off for antigravity, so nothing writes its windows; Scribe cannot summarise antigravity chats yet` goes to stderr, and no Orbit job command is printed: nothing writes the windows while summaries are off and Scribe has no run of its own for Antigravity.

Orbit jobs run in a sandbox and do not search `$HOME`. Set `antigravity_home` in the [Orbit plugin](../../plugin/.orbit-plugin/README.md) (or the [generated Codex package](../../plugin/orbit-codex/README.md)) to one absolute app-data directory, such as `/home/<user>/.gemini/antigravity-cli`, never `~/.gemini` as a whole.

The grant is read-only and defaults to empty, leaving Antigravity transcripts out of the plugin.

Antigravity windows run on `session_antigravity_crew`, which is empty by default: until it names an Orbit crew on Orbit's `antigravity` provider (Orbit 0.61.0 and later refuse a crew on any other), the automatic pass leaves Antigravity sessions waiting, and a named one is refused before any model call. Each window stays on that crew, with no alternate (`session_provider_only`, on by default). Config loading rejects the retired `[models]` and `[codex.models]` tables.
