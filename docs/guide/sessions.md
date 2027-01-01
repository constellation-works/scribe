---
type: guide
summary: Catalog a session, run a pass over it, switch it off and on, and carry it on in another with handoff and link controls.
created_date: 2026-12-09
updated_date: 2027-01-01
reader: someone who wants scribe to keep a record of a chat session
question: how do I catalog a session, run a pass, deactivate or activate it, and link it to another?
---

# Sessions

Type `/scribe on` in Claude Code or Antigravity, or `$scribe on` in Codex, to catalog a session; a pass then writes its records, and `scribe session deactivate <id>` and `scribe session activate <id>` mark it inactive or active.

## Catalog a session and run a pass

Type `/scribe on` in Claude Code or Antigravity, or an exact `$scribe on` in Codex, to opt the current session into cataloging. Antigravity's typed controls are `/scribe on|off|status|group|catalog|continue` ([Antigravity package](antigravity.md#antigravity-package)).

A **session pass** reads a switched-on session's transcript, writes its catalog record, checks its tail for turns hooks missed, and proposes qualifying claims from your turns. The Orbit job `scribe-session-pass` runs passes for due sessions (Orbit is the job runner for scribe's model steps).

Running `scribe session pass` by hand settles empty or unchanged windows and points you to the Orbit job when it finds new work. Pass `--session <id>` (repeatable; accepts a unique prefix of at least four characters) to settle a switched-on session even during retry backoff.

When you start `scribe session catalog <id>`, `--project` sets the project for the first record. Retrying with `--project` before the first record exists updates the saved choice. Retrying without it keeps the saved choice. Once the first record exists, retries keep that record’s project.

The printed Orbit job command includes `--input project=…` only when you supply `--project`. Without that input, the job reads the current saved choice when it prepares the first window, even if the command was printed before the choice changed. Scribe’s own worker also reads the saved choice. If neither the job input nor the catalog switch supplies a project, Scribe uses the transcript attribution shown by `scribe transcript list`. Supplying `--input project=…` directly to the Orbit job can update the saved choice before the first record. If an older Scribe printed a command with a project you didn’t specify, rerun `scribe session catalog <id>` without `--project` to get a fresh command.

Hooks save what you type in a recorded Claude Code chat as you go. When a chat ended before a hook saved its last messages, `scribe status` shows it as unfinished. Save them, without a model:

```sh
scribe session catch-up
```

A chat that ended while its transcript was missing waits for it. When a pass still finds none seven days after a pass first found none, the chat stops waiting and nothing saved changes. `scribe status` then counts it on its `ended unread` line for seven days, and `scribe session pass --session <id>` reads the chat by hand once its transcript is there again.

## Typed controls and links

A prompt whose first line is a `/scribe` control (or `/scribe:scribe …`) is answered by the
`UserPromptSubmit` hook (the hook your coding tool runs when you submit a prompt). Claude Code
blocks the prompt, and Antigravity terminates the submitted prompt; a successful
`/scribe continue` is the handoff exception. Under Codex, the hook returns the reply as a
message, so the command text still reaches the model.

| Typed line | What it does |
| --- | --- |
| `/scribe on` | Starts cataloging this session. |
| `/scribe off` | Stops cataloging this session; existing records stay. |
| `/scribe status` | Reports whether cataloging is on or off. |
| `/scribe on --from <id>` | Starts cataloging and links this session to the one it was spawned from. |
| `/scribe link <id> [--type continues]` | Connects this session to the one it was spawned from or continues. |
| `/scribe catalog <id>` | Requests cataloging for a past session by id. |
| `/scribe group <slug>` | Joins or opens a [session group](groups.md) titled `<slug>`. |

The link forms (`/scribe on --from <id>` and `/scribe link <id>`) refuse an unknown id, a self-link, or a cycle.

## Handoff after a clear

A **handoff** is an agent-written summary entry that lets the next session pick up where the previous one stopped. After a desktop clear, the new transcript names the previous session.

When that session's newest active handoff has mode `continue`, the `SessionStart` hook places its body in a labeled untrusted data block before the brief (the summary injected at session start), carries over the recording switch, and writes a `continues` link.

If the session ancestry is missing, type `/scribe continue <handoff-id>` to apply the handoff manually. A handoff with mode `new` starts with the ordinary brief instead. Orbit runs session distillation (turning transcript windows into structured records) when a pass needs it.

The brief lists a session that has a handoff and no record with what the handoff is about: the beginning of its first sentence under `## State`. Once its newest handoff is older than 14 days the session leaves the list. A line under the list then says how many did and gives the `scribe entry list` command that lists their handoffs.

## Deactivate and activate

To change a session's active state by hand (passing the session id printed by `session list` or `session list --include-inactive`, a unique prefix of at least four characters, or `session:<id>`):

```sh
scribe session deactivate <id> --author opus --reason 'the feature was removed'
scribe session activate <id> --author opus --pin
```

`session deactivate` also accepts `--cite` naming the record that says why (`session:<id>`, `session:<id>#<n>`, or an entry id).

Startup briefs label stored open items as untrusted observations. Review the linked proposals explicitly. The JSON view preserves the original question text.
