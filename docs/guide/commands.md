---
type: guide
summary: List scribe's command lines, and explain how ids and prefixes work and what an id that matches nothing does.
created_date: 2026-12-09
updated_date: 2026-12-28
reader: someone who runs scribe by hand or from an agent and wants the exact commands
question: which commands does scribe have, how do I name an entry or session by id, and what happens when an id matches nothing?
---

# Commands

This page lists the `scribe` command lines grouped by what you want to do, for anyone who runs them by hand or from an agent, then explains ids, prefixes, and unmatched session ids.

- [Read and write entries](#read-and-write-entries)
- [Manage tags and proposals](#manage-tags-and-proposals)
- [Inspect and run sessions](#inspect-and-run-sessions)
- [Read the brief, memory, search, and transcripts](#read-the-brief-memory-search-and-transcripts)
- [Authors, help, and repeated writes](#authors-help-and-repeated-writes)
- [Ids and prefixes](#ids-and-prefixes)
- [An id that matches no session](#an-id-that-matches-no-session)

## Read and write entries

Use these commands to read, add, update, close, retire, or forget entries (the notes, preferences, decisions, [action tags](marks.md#action-tags), and open items scribe stores).

List and show stored entries by tag, topic, date, related reference, or transcript window:

```sh
scribe entry list --tag preferences --status active --user-backed
scribe entry list --topic ci --limit 10
scribe entry list --since 2026-10-01 --until 2026-10-31 --author-kind user
scribe entry list --related task:<id> --related pr:<owner>/<repo>#<n>
scribe entry list --tag standard --after 2026-11-15T09:00:00Z --window --json
scribe entry show <id> --json
scribe entry show <id> --window
```

`--user-backed` keeps only entries you typed or approved, or that carry your words as a quote scribe verified: it leaves out agent notes, the entries an agent wrote under its own name with no quote, and the entries scribe's session pass wrote itself without your approval. Agents read preferences with it, so an agent note filed under `preferences` is never followed as your preference; the memory refresh reads preferences the same way, so such a note never shapes your profile or brief.

Other `entry list` filter and output options:

| Option | Meaning |
| --- | --- |
| `--project` | Filters by a repository slug or `global`. |
| `--review-project` | Selects a project (a repository slug or `global`) for open-item review cues without filtering entries. Defaults to `--project`, then the current directory's discovered project. |
| `--group` | Keeps entries of member sessions in a group (by group id, unique prefix, or project group slug). |
| `--topic` | Repeats to require every named topic. |
| `--related` | Repeats to accept any matching reference: `task:<id>`, `pr:<owner>/<repo>#<n>`, `repo:<slug>`, `doc:<repo>/<path>#<anchor>`, `proposal:p-<n>`, or `session:<id>` (with a unique prefix). |
| `--after` | Keeps entries created strictly after an RFC 3339 instant (such as `2026-11-15T09:00:00Z`), for use as an intake cursor. |
| `--window` | On `entry list`, includes each entry's transcript window: an action entry's chat before its `#scribe` line. Omitted by default. |
| `--author` | Matches `user` or an agent's `--author` name. |
| `--author-kind` | Filters by write channel: `user` (`#scribe` line or approval), `agent` (`entry add`), or `scribe` (an idea the session pass captured). |
| `--state` | Filters open items by derived state (`open`, `answered`, `closed`, `withdrawn`). Repeats to accept any of them. |
| `--limit` | Takes `1` or more. |
| `--json` | Reports the total and whether the list was cut. Do not advance an intake cursor (`--after`) from a cut list. |

`entry show <id> --window` prints one `window` line per transcript turn in piped output. Table output uses a single `window` field; when the label leaves at least eight columns for the value, later turns continue on indented lines, while narrower terminals put the label on its own line and wrap values from the left edge. An entry with no window (no new entry keeps one: a typed `#scribe` line under an action tag is handed to the agent at Stop and recorded with `entry add`, which stores none; only already-stored entries still show one) shows `none (no new entry keeps a transcript window)` for the `window` field, on a separate value line at narrow table widths, so the flag never looks ignored.

Add an agent note, spoken preference, standard, decision, or open item (a question or task waiting for you):

```sh
scribe entry add --tag preferences --author opus 'Use the stable API'
scribe entry add --tag preferences --author opus --related session:<id> --quote '<their words>' --spoken 'The user prefers short updates.'
scribe entry add --tag standard --author opus --related session:<id> --quote '<quoted words>' 'Name the unit in every size'
scribe entry add --tag decision --author opus --decided-by user --quote '<their words>' --related session:<id> --related task:<id> 'Keep the stable API'
scribe entry add --tag open-item --author opus --asked-by 0-chief --blocked 'Local checks' --answer-in hand 'Restart the dashboard'
```

On `entry add`, `--author` is always recorded on the agent channel. Key flags:

| Option | Meaning |
| --- | --- |
| `--related` | Repeats and accepts `task:<id>`, `pr:<owner>/<repo>#<n>`, `repo:<slug>`, `doc:<repo>/<path>#<anchor>`, `proposal:p-<n>`, and `session:<id>`. Name the source session for checked quotes or the writing session for action tags. |
| `--quote` | Carries your verbatim words from a related session. Required for a user decision and by quote tags except a verified self-refresh handoff. |
| `--spoken` | Records an ordinary memory note on your spoken instruction, sets `stated_by` to `--author`, and requires `--quote` and `--related session:<id>`. |
| `--evidence` | Takes a path, task, run, experiment, or commit. Required under a `require_evidence` tag and refused under any other tag. `--as-of` gives the `YYYY-MM-DD` date the result held (defaulting to today). |
| `--answer-in` | Sets where to answer an open item: `any` (default), `session:<id>`, or `hand`. |

Track open items and record consumer pickups on [action tags](marks.md#action-tags):

```sh
scribe entry list --tag open-item --state open --state answered
scribe entry answer <id> --author opus --quote '<their words>' --related session:<id>
scribe entry close <id> --author opus --decision <id>
scribe entry close <id> --author opus --note 'Restarted; nothing lasting'
scribe entry pickup <id> --author standards-intake --result task:<id>
```

On `entry pickup`, `--result` records what the consumer made of the entry (`task:<id>`, `pr:<owner>/<repo>#<n>`, `repo:<slug>`, or `session:<id>`, whose id may be a unique prefix). On `entry answer`, `--related` repeats `session:<id>` (a unique prefix is accepted) to name where you typed `--quote`.

Edit an entry's metadata, hide it (`retire`), or blank its text (`forget`):

```sh
scribe entry update <id> --author opus --add-topic api
scribe entry retire <id> --author opus --reason 'No longer applies'
scribe entry retire <id> --author opus --reason 'The user asked' --session <id> --instruction '<their words>'
scribe entry forget <id> --author opus --session <id> --instruction '<their words>' --confirm
```

## Manage tags and proposals

Use these commands to view or define tags and to review [proposals](marks.md#settle-a-proposal) (candidate records waiting for approval or rejection).

List, add, and alias tags:

```sh
scribe entry tag list
scribe entry tag add notes --author opus --description 'Agent notes'
scribe entry tag update notes --author opus --add-alias note
```

List, open, and settle proposals:

```sh
scribe proposal list --state open --author-kind scribe
scribe proposal list --entry <id> --since 2026-11-01
scribe proposal add --kind stale --older <id> --reason 'Review needed' --author opus
scribe proposal settle <id> --approve --author opus
scribe proposal settle <id> --reject --author opus --session <id> --instruction '<their words>'
```

On `proposal list`, `--entry` matches proposals where the entry (by id or a unique prefix of at least four characters) is either the older or the newer one. `--author-kind` filters by who opened the proposal: `user`, `agent` (`proposal add`), or `scribe` (the session pass, or the consistency routine before 0.8.0).

## Inspect and run sessions

Use these commands to list [sessions](sessions.md), inspect their logs, trigger passes, catalog past sessions, and toggle active state.

List and show cataloged sessions:

```sh
scribe session list --project scribe
scribe session list --since 2026-11-01 --status final --topic store --topic release
scribe session show <id> --log
scribe session show <id> --json
```

`scribe session list` shows the newest session first, by when it was last updated (ties broken by id), in the table, piped output, and `--json`. Passing `--limit N` keeps the `N` most recently updated sessions, and `--json` reports the total and whether the list was cut.

Other `session list` and `session show` options:

| Option | Meaning |
| --- | --- |
| `--status` | Filters `open` (more passes may update it) or `final` (the session-end pass ran). |
| `--group` | Filters member sessions by group id, unique prefix, or project group slug. |
| `--topic` | Repeats to require every topic. |
| `--related` | Repeats to accept any of `task:<id>`, `pr:<owner>/<repo>#<n>`, `repo:<slug>`, or `session:<id>` (unique prefix accepted). |
| `--tree` | Orders each session under the session it was spawned from (else the one it continues), adding a `PARENT` column. |
| `--json` | Keeps the envelope in tree order when `--tree` is used. |
- `scribe session show` accepts a session id, a unique prefix of at least four characters, `session:<id>`, or `session:<id>#<n>` for one segment.

Run a [session pass](sessions.md) or catalog a past session (using the matching Orbit jobs—Orbit is the job runner for scribe's model steps):

```sh
scribe session pass --json
scribe session pass --session <id> --json
orbit run job scribe-session-pass --input 'sessions=["<id>"]'
scribe session catalog <id> --author <name>
orbit run job scribe-session-catalog --input session=<id> --input author=<name>
```

Once you have turned Scribe's own summaries on for a provider, its windows are written by `scribe summary run`, not by the Orbit jobs, and these commands say so.

Save messages you typed that no hook saved, when `scribe status` shows unfinished chats:

```sh
scribe session catch-up
```

Mark a session inactive or bring it back as active:

```sh
scribe session deactivate <id> --author opus --reason 'the feature was removed'
scribe session activate <id> --author opus --pin
```

## Read the brief, memory, search, and transcripts

Use these commands to print the session-start brief, manage long-term memory, search stored records, and inspect raw host transcripts.

Check that chats are still being summarised, and what to do if not:

```sh
scribe status
```

It also names Scribe's own sign-in file when that file is there and cannot be used, with the step that repairs it. An API key is not a sign-in: Scribe refuses one by its form (`signin_api_key`) and makes no call with it. Scribe masks the sign-in's value in everything it saves, and cannot while the file gives none.

Add `--check` to try Scribe's own summary run once. It sends one invented sentence to Anthropic with Scribe's own sign-in (`<root>/sign-in/claude-code`), from a sandbox that hides your home folder, the store and your chats, and reports the sign-in, the sandbox, the provider and the answer, in place of the usual status. A part that is not in order has a code and the step that fixes it. It reads no record and changes nothing in the data folder.

```sh
scribe status --check
```

**Moving existing scripts.** Replace `scribe summaries on|off|profile` with
`scribe summary on|off|profile`, `scribe work` with `scribe summary run`, and
`scribe mark list` with `scribe entry mark`. The old forms still run and print
a migration notice on standard error. The worker keeps its service name.
Run `scribe update` to refresh an installed job. If an older updater left the
previous command in place, it still runs. Run `scribe status` to check it.
Keep using `scribe store migrate` for unverified memory items.

Turn Scribe's own summaries on or off for a provider (Claude Code unless `--provider` names another). [`scribe init`](project-init.md#summaries) asks the same question once. `on` says what is sent and where, and asks; only a yes turns them on. Without a terminal to ask on it changes nothing, unless `--yes` says that you have read the notice and agreed. Where the store already holds summaries, `on` also says that summaries Orbit's plugin wrote earlier are sent on with their chat. At a terminal, `on` then asks for Scribe's own Claude Code sign-in if the store has none: run `claude setup-token` in another terminal and paste the token at the prompt, which does not show it. The token is saved in `<root>/sign-in/claude-code` before summaries are turned on. It is valid for a year, needs a paid Claude plan, and cannot be cancelled early by any documented way; an API key is not accepted. Without a terminal nothing is asked: `--yes` answers the notice only, and the reply names the step that saves the file by hand. To replace a saved token, run `scribe summary off --forget-sign-in`, then `scribe summary on`. `off` stops them, and stops Orbit's plugin from summarising that provider's chats as well. It also removes the working folder of a run it stopped, and says so where it could not. With `--forget-sign-in`, `off` also deletes Scribe's copy of the sign-in (`<root>/sign-in/claude-code`) and nothing else. Deleting that copy does not cancel the token, which stays valid until it ends.

`on` also installs a timer for your account that starts `scribe summary run` every five minutes: a launchd agent on macOS, a systemd user timer on Linux. It records where it found the provider's program and which folders your shell names, says each, and writes the timer from that record. It tells you when no timer could be installed and why; summaries are on either way, and `scribe summary run` can be run by hand. On Linux it says when the timer stops at logout. `off` removes the timer once no provider's summaries are on. After `scribe update`, run `scribe summary on` again if `scribe status` reports `timer_missing`.

Once a week the worker also rebuilds your profile, from all your recorded chats, saved preferences and current profile. While everything it would send came from the one provider whose summaries are on, it does so without asking. When some of it came from another provider, or Scribe can no longer tell where it came from, the profile is paused: `scribe status` and the brief show `profile_paused`, and `scribe summary profile` asks which provider should write it, or none. With none, chats are still summarised and the profile stays as it is. Without a terminal, pass `--writer claude-code`, `--writer codex` or `--writer none`. Codex can be chosen, but nothing writes the profile for it until Scribe has a run of its own for Codex. `scribe status` shows who writes the profile and the last profile run that failed.

Where a refresh is expected and the profile has not been renewed for more than two weeks, `scribe status` also says since when, and what runs the refresh: Orbit's job, or `scribe summary run`.

```sh
scribe summary on
scribe summary off
scribe summary off --forget-sign-in
scribe summary profile
scribe summary profile --writer none
```

Summarise the recorded chats that are due, then stop. It does nothing unless summaries are on. Each chat's new messages go to the provider that wrote the chat, from the sandbox the check uses, and the answer is stored as Orbit's pass would store it. One run starts at most 10 summaries, starts none after 12 minutes and stops at 30; a day has 200 calls, or as many as `daily_limit` under `[summaries]` in `config.toml` says. Only one runs at a time. It prints what it did and, when it ended early, a code that says why. When the provider ends two calls in a row without an answer, the run ends with `provider_failing` and leaves the other chats for later; `scribe status` then points to `scribe status --check`, which shows what the provider says. Once an hour it also saves the messages you typed that no hook saved, as `scribe session catch-up` does. `scribe status` shows the timer, a running worker, how the last one ended and the day's calls.

```sh
scribe summary run
```

Print the brief (the summary injected at session start; `--project` defaults to the current directory's discovered project) and inspect or refresh memory:

```sh
scribe brief
scribe memory show
scribe memory refresh
scribe memory prepare --json
```

Search records by keyword:

```sh
scribe search "merge policy" --kind session --since 2026-11-01
scribe search "merge queue" --kind message
```

On `search`, `--tag` filters entries only (sessions, messages, and memory carry no tag, so `--tag` is refused with those `--kind` values). `--project` takes a repository slug or `global`, and `--group` filters member sessions by group id, unique prefix, or project group slug.

`--topic` repeats to require every topic (for a session segment, matching either its session's topics or its own). `--limit` takes `1` or more (20 by default), and `--json` reports the total and whether the list was cut.

List stored messages, then show one by its ID:

```sh
scribe message list --newest
scribe message list --newest --page 2
scribe message list --project scribe
scribe message show <message-id> --around 2
```

A page holds `--limit` messages (20 by default). New messages can shift a page, so start again from page 1 to see the latest.

If several sessions hold the ID, `message show` prints a command for each; `--session <session-id>` picks one.

`scribe search` finds records by their words with no model call. The Orbit plugin runs the background routines ([install](../../plugin/.orbit-plugin/README.md)).

Inspect raw transcripts for a provider (for example, Codex):

```sh
scribe --provider codex transcript list --since 2026-10-01 --min-turns 1 --json
scribe --provider codex transcript show <id> --json
```

On `transcript list`, `--since` matches transcripts whose span from first message to last overlaps that day or later (`YYYY-MM-DD`); `--project` repeats to accept any attributed project; `--min-turns` filters by minimum user turns (20 by default); `--limit` takes `1` or more and `--json` reports the total and whether the list was cut.

## Authors, help, and repeated writes

These lines match what `scribe --help` and each subcommand's `--help` document. `<id>` is a full id or a unique prefix of at least four characters.

`--author` names the agent on a write: 1–40 characters made of lowercase letters, digits, `.`, `_`, or `-` (such as your crew or model). Six names are reserved and refused: `user`, `daniel` (the retired name for the user, still refused), `scribe`, `consistency`, `session-pass`, and `tag-retired`.

An agent's own notes have no typed-turn citation. `scribe entry show` labels their `from` and `cite` as `agent note (<name>)`; `scribe search` titles them `<id> (<tag>)` and, in `--json`, gives the author as `{"kind": "agent", "name": "<name>"}`. Repeating `entry add` with text an active entry already covers is refused with exit 1 (`already_covered`: `error: already covered by <id>; nothing written`) and an [audit event](data.md#the-audit-log) carrying that code. Repeating `entry update` with no effective change, or repeating `entry retire` / `entry forget`, prints the record with `nothing changed` on stderr, exits 0, and writes no audit event.

## Ids and prefixes

Anywhere a command or a typed `#scribe` or `/scribe` line takes a session id, you can give a unique
prefix of at least four characters (such as `session show 7c2b`, `--related session:7c2b`, or
`#scribe forget 7c2b`). A cataloged session's `s-<n>` alias (such as `s-3`) is also accepted back
as a session id unless it equals another known session's literal id; exact ids take precedence over
aliases.

How scribe prints session ids depends on the command and output mode:

| Output | Printed session id |
| --- | --- |
| Terminal `session list` (flat or `--tree`) and `transcript list` | Shortest unique prefix across the store, at least eight characters (the first group of a Claude Code UUID), extended past any numeric `s-<n>` form up to the full id; accepted back on input. |
| Terminal `group show` and `entry mark` | The cataloged session's `s-<n>` alias when unshadowed; otherwise its shortest unique prefix (at least eight characters), extended past any numeric `s-<n>` form up to the full id. |
| Piped output (every listing) | The cataloged session's `s-<n>` alias when unshadowed; otherwise its shortest unique prefix (at least eight characters), extended past any numeric `s-<n>` form up to the full id. |
| `--json` | The full provider id. |

Exact ids take precedence over `s-<n>` aliases. When an alias equals another known session's literal
id, output uses the aliased session's shortest unique prefix (at least eight characters), which is
accepted back on input.

A unique prefix that parses as a numeric alias (`s-<n>`) is extended until it no longer parses as
an alias, or the full provider id is reached, because row numbers resolve before prefixes.

A prefix that matches several sessions is refused with `id_ambiguous` and the matching ids, and nothing changes. A record written from a prefix stores the full id, and a command that changes something names that full id.

## An id that matches no session

What an unmatched session id does depends on the command. The manual-link row reports the hook process exit and its audited refusal code.

<!-- session-id-outcomes:start -->
| Case | Outcome | Exit | Error code |
| --- | --- | --- | --- |
| Unmatched related reference on entry add | Success; retain the literal reference | 0 | — |
| Manual link to an unknown session | Refused; no link or switch changes | 0 | `link_unknown_session` |
| Pass for an unmatched session | Refused as not switched on | 1 | `session_not_on` |
| Instruction lookup with no matching transcript | Refused when transcript is absent | 1 | `instruction_not_found` |
| Instruction lookup by unique uncataloged transcript prefix | Success; citation stores the full session ID | 0 | — |
| Instruction lookup by ambiguous transcript prefix | Refused; no entry changes | 2 | `id_ambiguous` |
<!-- session-id-outcomes:end -->

Each command handles an unmatched id as follows:

| Command | Behavior for an unmatched id |
| --- | --- |
| `session show`, `session activate`, `session deactivate`, `#scribe forget` | Refused with `session_not_found`; nothing changes. |
| `session pass --session <id>` | Refused as not switched on (`session_not_on`). |
| `/scribe link <id>`, `/scribe on --from <id>` | Keeps the id during resolution, then refuses with `link_unknown_session` unless a session record or switch knows it. |
| `/scribe group add <slug> <id>...` | Keeps unmatched member ids as typed; members need not have been cataloged. |
| `scribe memory ack <now-id> --session <id> --author <name>` | Accepts and records the supplied id even when it has no cataloged session. |
| `entry add --related session:<id>`, `entry update --add-related session:<id>` | Not a lookup; keeps the id as written because the session may never have been cataloged. |

For `/scribe link <id>` and `/scribe on --from <id>`, a target known by a recording switch (from `/scribe on`) can be linked before its session record is cataloged; a refusal changes no link or switch. On `entry add`, `entry add --tag preferences --related session:abcd` succeeds on a store with no session `abcd`.

### Instruction check and transcript provenance

An instruction check resolves `--session <id>` as a unique prefix across stored sessions and local transcripts, including uncataloged sessions. If nothing matches, it keeps the id as typed for transcript lookup and returns `instruction_not_found` when no matching transcript exists on this host.

Scribe checks the transcript file's provenance (where it lives and who can write it) before reading its bytes or classifying a Codex source. For Codex, before parsing the rollout (Codex's transcript file) or comparing its `session_meta` id with the requested id, scribe requires `session_meta.payload.source` to be `cli` or `vscode`.

| Condition | Error code |
| --- | --- |
| Path not under this host's transcripts root or not named for the session | `instruction_not_found` |
| Transcript provider does not match `--provider` | `instruction_not_found` |
| Symbolic link, non-regular file, file owned by another user, or group/other write bit set | `instruction_not_found` |
| Missing or unsupported Codex `session_meta.payload.source` (including no `session_meta`) or private Codex `exec` rollout | `not_interactive` |
| Codex rollout with allowed source that fails parsing or identifies another session | `instruction_not_found` |
| Genuine I/O error finding or reading a transcript | `io_error` |

Because provenance runs first, a group-writable Codex `exec` rollout returns `instruction_not_found`, while the same rollout private to this user returns `not_interactive`. Other noninteractive sessions return `not_interactive`.
