---
type: design
summary: "Spec: output contract — streams, modes, plain columns, the JSON list envelope and record fields (segments, activity, agent authors and direct writes, search hits; future transcripts), warnings, errors and exit codes"
created_date: 2026-11-02
updated_date: 2027-01-01
last_validated: 2026-11-29
---

# Spec: Output contract

Every data command renders one typed payload in the mode the terminal decision
(the kit's `cw-cli`) resolved;
stdout carries only that payload; warnings, notices and errors go to stderr;
the exit code says whether it worked. The JSON form is a public contract,
pinned by the output goldens in `crates/scribe/tests/goldens/output/`.
S11's read surface, S12's writes, S13's skill (its tmux popup removed by ORB-27911), and S14's
transcript list and session catalog are built. Parts marked *(S14)* add
fields, columns, commands and codes and do not rename or retype earlier
ones.

## Why This Exists

**Format 23 (contract change, 2_design.md §15.8).** The user's author
channel is `user`, not `daniel`: an author's `kind` (and the user's `name`)
in `--json`, the plain `author` column, `--author-kind user` (the retired
`daniel` alias is refused as a usage error), the error code `user_only` (was `daniel_only`), and the
labels `user_turns`, `user_first_turns`, `USER_TURNS` (now the table header `USER TURNS`) and `user_asked`
(were `daniel_turns`, `daniel_first_turns`, `DANIEL_TURNS` and
`daniel_asked`). The only reader, the skill, ships in
the same package. The text below keeps the older tokens where it
describes formats before 23.

Three readers — Daniel at a terminal, a script in a pipe, an agent through
a shell tool — need different bytes from the same result, and scripts and
agents break silently when the machine form drifts.

## Modes

| Mode | Chosen by | Shape |
|------|-----------|-------|
| `table` | `--format table`, or auto on a terminal | header row + one line per record; `show` is one field per line, then the full text |
| `plain` | auto off a terminal | one tab-separated line per record, no header; `show` prints its record's list line only, so a script or agent that wants a `show`'s detail from a pipe passes `--json` or `--format table` |
| `json` | `--json`, `--format json`, or `SCRIBE_FORMAT=json` | one document: the list envelope for `list`, one record object for `show` |

On a terminal with a known width, every list is fitted by the kit
([terminal-tables.md](terminal-tables.md)): its free-text columns are
truncatable and cut to one shared width, a column with no value in any row
(every cell `-`) is left out, its optional columns are left out in the order
the spec's section 2 gives while prose would be cut below 20 columns, and
past that columns are left out from the right, so no line is wider than the
terminal. One stderr notice, `left out to fit the terminal: <HEADER>, ...`,
names the columns left out to fit. `entry list` leaves out `TOPICS`, then
`PROJECT`, then `AUTHOR`. A table without a known width (`--format table`
through a pipe) and plain and JSON output keep every column, whole, in the
usual order.

Precedence: flag > `SCRIBE_FORMAT` > auto. An unrecognized environment
value means auto. Off a terminal there are no escapes and no truncation; on
a terminal a list cuts its free-text columns to one shared width, and `show`
or `--json` has them whole. When stdout is a terminal, a trimmed positive
integer in `COLUMNS` sets the width; an unset, empty, zero or invalid value
falls back to the terminal's own size (`TIOCGWINSZ` on stdout). The kit's
terminal decision reads both widths only, and with neither no table is cut.
Off a terminal, `COLUMNS` has no effect. In plain and table rows, free text
is flattened to one line (every whitespace run becomes one
space), an empty value or list is `-`, lists are comma-joined, and timestamps
are RFC 3339, except in table mode (STD-01@5 §R38), where every time a human
view prints is one short UTC form: `HH:MM` for a time on the invocation's UTC
day and `MM-DD HH:MM` for any other day (`09:05`, `11-22 23:59`), both read in
UTC. That covers the timestamp cells of a list table (`entry list` `created`,
`session list` `updated` (flat, `--tree` or `--include-inactive`),
`proposal list` `opened_at`, `transcript list`
`started` and `ended`, `group list` `opened` and `closed`, and `entry mark`
`at`) and every time in a `show` or write detail view (`session show`,
`group show` and the other records, including the times inside a field's
text such as an entry's `from` and `cite`). `scribe search` is no longer a
list table: its terminal and `--format table` listing prints a calendar day
(`2 Nov 2026`; see [specs/terminal-tables.md#32-search](terminal-tables.md#32-search),
[ORB-40358]). A time outside the supported
range shows `-`. Table mode is the default on a terminal and `--format table`
selects it on a pipe too. Plain and JSON output keep the full RFC 3339
instant, in lists and in `show` alike: plain is the piped form of
STD-01@5 §R9, read by `cut`, `grep` and scripts, so it never depends on
today's date (decision: "Human views print one short UTC time"). The short
time is display-only. After filtering, `session list`
sorts matches by full `updated` instant, newest first (IDs ascending on ties),
before applying `--limit`; `--tree` then traverses limited rows depth first,
parent before child, preserving selection order among roots and siblings. A
session whose parent is not in the limited rows is a root. An absent cell is
`-` in every table, never
blank; the only blank cells are the layout cells of a continuation row (a
proposal's quote line).

## Plain columns

| Command | Columns |
|---------|---------|
| `entry list` | `id status project topics created content author age` (`author` is `user` or `agent:<name>`; `age` is an action entry's age, `45s`, `12m`, `3h` or `9d`, and `-` for any other entry). When any returned entry is under `open-item` (in any state), a final `state` column follows `age`: each such entry shows its item state (`open`, `answered`, `closed` or `withdrawn`), and every other entry in the mixed result shows `-`. With no entry under `open-item`, the ordinary eight-column shape above is unchanged. |
| `session list` | `id status due project topics updated title` (`due` is `yes` or `no`) |
| `session list --tree` | `id parent status due project topics updated title` (`parent` is the session the row nests under, its `spawned_from` link else its first `continues` link, or `-`) |
| `session list --include-inactive` | `id status active due project topics updated title` (`active` is `yes` or `no`); without the flag the columns are unchanged, inactive sessions are left out, and when any matched the notice `<n> inactive session(s) also match and are hidden; --include-inactive lists them` goes to stderr. With `--tree` too, `active` follows `status` |
| `proposal list` | `id kind state older newer opened_at reason admitted closed_reason` (table header `CLOSED REASON`; format 11: `admitted` is `trigger "<phrase>" matched "<words>"; criteria: <criteria or ->` for a candidate a capture rule admitted, else `-`; `closed_reason` is `tag_retired` when scribe closed it without Daniel, `instructed` when an agent rejected it on Daniel's checked instruction (format 13), `covered` when an approved candidate's entry was missing and an active entry covers it (format 15), `withdrawn` when a typed session forget erased the source, else `-`; format 14: for a candidate with a statement, `reason` is the statement, and the table prints `Daniel's words: "<quote>"` on a row under it in the same column, while plain joins them as `<statement> \| Daniel's words: "<quote>"`; the single-proposal detail a proposal write prints (`proposal add`, `settle`; historical `proposal update` was removed by ORB-38974) and `proposal show <id>` prints adds `statement` and `subject` fields before `quote` in the table, and its JSON carries both on `candidate`; format 24 (2_design.md §15.3): for a candidate with a context, `reason` is the context (plain `<context> \| The user's words: "<quote>"`), and an older claim's (a statement and no context) is `older claim: <statement>`; the detail prints `subject` and then `context` (the context, or `older claim: <statement>`) before `quote`, and for an open candidate a `settle` field, `#scribe approve <id> or #scribe reject <id>`, so a claim is settled from `proposal show` without opening its session; (ORB-26246) a candidate an agent settled on Daniel's instruction adds `<approved\|rejected> by <agent> on your instruction "<quote>" (<session>, <time>)` in table views, using short UTC time (`HH:MM` on the invocation's UTC day, else `MM-DD HH:MM`); plain output uses `(<session>, <date>)`, the recorded calendar date from the instruction. Plain joins it after the reason with ` \| `, the table prints it on a row under, in the same column, and a proposal write's detail adds it as an `instruction` field) |
| `tag list` | `name entries stale_after_days aliases description`, (S12) `source` (`config` or `store`), then `action` (`free` or `ask-first`, with `,quote` when the tag requires a quote), `retired` and `rejected` (counts of agent entries); the last three are `-` for a tag that is not an action tag; (format 11) then `route` (the tag's capture route, `propose` or `write`, or `-` when it has no capture rules) |
| `tag show <tag>` (format 11) | one `<field>\t<value>\t<origin>` line each for `tag`, `source`, `aliases`, `description`, `stale_after_days`, `action` (`free`/`ask-first`, with `,quote`, or `-`), then the capture rules `from`, `route`, `triggers` (quoted, comma separated), `criteria`, `not` and (phase 2) `max_open`; `origin` is `shipped`, `config <file>:<line>` or `none` (an unset rule's value is `-`), and `-` for the first six. The table prints `<field> <value>  (<origin>)` |
| `scribe search` (S11) | `cite kind score updated title snippet` (plain output; `score` to three decimals; a session is cited by its display id, `session:s-<n>` or `session:s-<n>#<n>`, which `session show` accepts. Table mode prints a listing of text instead: [terminal tables](terminal-tables.md#32-search); (ORB-26246) an entry an agent approved on Daniel's instruction ends its snippet, in every mode, with ` \| approved by <agent> on your instruction "<quote>" (<session>, <date>)`) |
| `memory show <id>` (format 25) | `<id>\t<kind>\t<date or ->\t<title or ->` (`kind` `profile`, `now` or `milestone`), then one `text\t<line>` line per line of its text; the table prints the item's fields one per line (`id kind date now_kind title text sources updated raised`, `-` when empty), and for the profile the file itself after `id` and `kind` (and the profile's `as_of`). `memory show` with no id prints the memory block (below), not rows |
| `transcript list` *(S14)* | `session project user_turns bytes started ended first_prompt` (table headers `USER TURNS` and `FIRST PROMPT`) |

Decision hit titles identify the decider (`decision, by the user` or `decision, by <agent>`); legacy decisions without a decider say `decision, decider unknown`. Open-item titles include their state (`open-item, <state>`). Hidden records retain the existing visibility rules.

A session hit appends `(+N matching segments)` to its title in plain output; table mode says `(+N more parts match)`, and nothing when there are none. JSON hits include `other_matching_segments` (zero for other kinds), counting matching segments other than the selected unit. Search hits are best first; on a tie entries come before sessions, then
the newest first; transcripts newest first by
`started`. Entry lists are newest first by `created`, proposal lists by
`opened_at`, and mark lists by `at`; ties use ascending identity (entry or
proposal id, or session, message and marker for marks). Filters precede the
entry limit. An intake must consume all matching entries before advancing its
timestamp cursor: a truncated newest-first list cannot advance it safely,
and records sharing a timestamp must be consumed together. Tags are ordered
by name. Table output indents the
title two spaces per level; plain output does not indent, and the `parent`
column carries the nesting.

## JSON list envelope

Every list is
`{"<key>": [<record>, ...], "total": <integer>, "truncated": <boolean>,
"warnings": [<warning>, ...]}`, with `<key>` `entries`, `sessions`,
`proposals` or `tags`, (S11) `hits` for `scribe search`, and *(S14)*
`transcripts` for `transcript list`. `total` counts the records that matched the filters;
`truncated` is true when `--limit` returned fewer. No matches is the same
envelope with an empty array. A warning is `{"path", "code", "error"}` for a
record file the list skipped because it did not parse (`code` is
`store_corrupt`); each is also a `warning: skipped …` line on stderr in
every mode.

stderr also carries, in every mode, one notice when a list is empty (where
records come from, or `no <noun> match <filters>` naming the flags) or cut
(`showing N of M matching <noun>; raise or drop --limit to see the rest`).
`scribe search --kind memory` may append the completeness notices its
section names, so an empty or cut memory search can carry several notices
on stderr in every mode.
(S11) Search adds boolean `weak_match` to its JSON envelope and reports a
weak match on stderr when no returned hit covers at least half of the distinct
searchable query tokens, including an empty result (§6.8).
(S11) `scribe search` names its terms first among the filters (`no records
match "<terms>" --kind session`; with `--tag` the tag follows the kind, as
`no records match "<terms>" --tag <tag>`), and when hidden records also
matched it adds `<n> hidden record(s) also match: superseded or retired entries, or
inactive sessions; --include-hidden shows them`.
(ORB-27628) A default `scribe search` (no `--kind`) that finds no entry or
session, while stored messages match the same filters, ends its stderr, in
every mode, with the last line `<n> stored message(s) match, and no entry or
session does: scribe --root=<dir> search --kind message [filters] -- <terms>
lists them`. When hidden records also matched (the line above), the words
are `and no visible entry or session does`, since that line already names the
hidden ones the search left out. The command repeats the effective store root
and the filters (`--project`, `--group`, `--topic`, the dates and
`--include-hidden`), so
`<n>` counts what it lists. The root is attached with `=` so a dash-leading
path remains a value. Each filter value and the terms are literal shell
words: a value a shell would read otherwise is single-quoted, and a `--project`
or `--group` value that starts with a dash is written `--<flag>=<value>`, so
the command replays as the search ran. **Characters printed as escapes** are
the control characters, the line and paragraph separators (U+2028, U+2029) and
the bidirectional marks (U+061C, U+200E, U+200F, U+202A to U+202E, U+2066 to
U+2069); no printed command holds one as itself. A root, filter value or terms
with one are reconstructed using POSIX `printf` octal escapes, and `/.`
preserves a root's trailing newlines through shell command substitution. When
a filter value or the terms need that and end in a newline, which the
substitution would strip, the line says `the same search with --kind message
lists them` and prints no command. The next-page command of `message list`
follows the same rule. A `message show` command is left out when its message id
holds such a character; an ambiguous id then lists only each `--session`. The `--` before the terms preserves a
literal term that starts with a dash. Its `--json` object gains `message_matches` (`<n>`)
after `warnings`. Only that case adds the line or the key: with no matching
message the output is unchanged, and the default kinds do not change.

(S11) List filters: `entry list` and `session list` take `--since <date>`
and `--until <date>` (`YYYY-MM-DD`, both days included), `--status`,
repeated `--topic` (every one must match) and repeated `--related
<kind:target>` (any may match); `entry list` also `--author <name>` and
`--author-kind user|agent|scribe` (format 16: `scribe` lists the ideas
the session pass wrote itself; `user` never lists them) and `--user-backed`
(leaves out agent notes, an agent's `entry add` with no `quote`, and the
entries the session pass wrote itself, which nobody approved); `proposal list` takes `--state`, `--since`,
`--until`, `--entry <id>` (the older or the newer entry) and
`--author-kind user|agent|scribe`. An entry's day is its `created`, a
proposal's its `opened_at`; a session matches when its span, `started` to
`updated`, has a day in the range, and its topics and references are the
record's and its segments'. A date that does not parse, or `--until`
before `--since`, is `usage_error` (exit 2). The filters change no
record shape.

## JSON fields

Absent values are `null`, never omitted; empty lists are `[]`. Timestamps
are RFC 3339 with offset.

**Entry** (`entries[]`, `entry show`): `id`, `tag`, `status` (`active`,
`superseded`, `retired`, `forgotten`), `project`, `topics` (strings),
`related` (strings `kind:target`), `provider` (`claude-code`, `codex` or
`antigravity`: the tool a typed line was recorded through, or the provider
whose transcript an `entry add` quote was found in, which no update changes;
`cli` for an `entry add` without a quote, and for every `entry add` entry
stored before the quote's provider was kept), `host`, `created`,
`updated`, `said`, `content`, `content_from` (`{kind, role, message, at}`;
`kind` is `instruction` or `message`, the other three `null` for an
instruction), `cite` (`{session, message, at, prompt_sha256, line, cwd}`;
`message` may be `null`), `superseded_by` (an id or `null`),
`review_after` (`YYYY-MM-DD` or `null`), `author` (`{kind, name}`, `kind`
`user` or `agent`), `updated_by` (an author or `null`) and
`retirement_reason` (text or `null`), and `handoff_mode` (`continue`, `new`
or `null`). (Format 11) `entry show` adds
`admitted` (the `{trigger, matched, criteria}` of the approved candidate
proposal that created the entry, or `null`); plain prints it as an
`admitted\t<trigger>\t<matched>\t<criteria>` line, and the table detail
as an `admitted` field. (S12) An
agent entry has `said` `""`, `content_from` `{kind: "agent",
role: null, message: null, at: null}` and `cite` `null`; a Daniel entry's
`cite` is never `null`, so a reader of Daniel's entries sees no change.

Store format 8 adds `quote` (the human's words an agent quoted, or
`null`), `window_turns` (how many turns the entry's transcript window
holds, or `null` when it has none), `window` (`{turns: [{role, message,
at, text, cut}], truncated, omitted}`, or `null`; only `entry list
--window` and `entry show --window` fill it) and `action` (`null` except
for an entry under an action tag in `entry list`, `entry show` and the
entry write verbs: `{age_seconds, cancel_window_ends, past_cancel_window,
picked_up, rejected, pickups: [{author, at, result, rejected}]}`;
`cancel_window_ends` is `null` for Daniel's entries, which have no cancel
window). The table detail view adds `author`, and for such an entry
`quote`, `age`, `cancel` (when the window ends, and whether it has),
`pickups` and `window` (its turns with `--window`, else `<n> turns (show
with --window)`). Store format 13 adds `approved_by` (`{kind, name}` of kind
`agent`, or `null`) and `instruction` (`{session, message, at, quote}` or
`null`, where `quote` is `null` once forgotten). An entry an agent approved
on Daniel's instruction (format 15) has `approved_by` and `instruction` set
and `said` the command it ran, `scribe proposal settle p-<n> --approve
--author <name> --session <id> --instruction '<his words>'`. Store format 18
adds `removal_instruction` (`{session, message, at, quote}` or `null`, last
in the object): the instruction an agent retired, superseded, or forgot
the entry on, kept apart from `instruction`, which is then only the
approval's and never replaced by a later retirement, supersession, or
forgetting. (ORB-26246) For an entry an agent approved on his instruction, `entry show` prints `approved by <agent> on your instruction "<quote>"` with `(<session>, <time>)` in table detail, where `<time>` is short UTC (`HH:MM` on the same UTC day as the invocation, else `MM-DD HH:MM`), or `(<session>, <date>)` in plain output, where `<date>` is the instruction record calendar date (the quote left out once forgotten): as an `approved` field under `cite` in the table detail, and plain as an `approved\t<line>` line after any `stated_by` line; an entry he approved by typing prints neither. Store format 14 adds
`stated_by` (`{kind, name}`, `{kind: "scribe", name: "session-pass"}` when
`content` is scribe's statement of Daniel's turn and `quote` his verbatim
words, else `null`). The table detail prints `stated_by
scribe:session-pass (content is scribe's statement of Daniel's turn)` before
`quote`; plain prints a `stated_by\t<kind>:<name>\t<quote>` line after the
entry row. Store format 16 adds `outcome` (`{state, reason, task}`, `state`
one of `open`, `parked`, `task`, or `null`), set only on an idea the session
pass wrote itself (author and `stated_by` both `scribe:session-pass`). For
such an entry the table detail's `stated_by` reads `scribe:session-pass
(content is scribe's statement of Daniel's turn, captured by the session pass
(not typed by Daniel))`, an `outcome` field follows `quote` (`open`,
`parked, in Daniel's words: "<reason>"` or `task <id>`), and `cancel` reads
`none (written by scribe, not an agent)`; plain adds an
`outcome\t<state>\t<reason, task or ->` line after the `stated_by` line.
Store format 22 adds `{kind: "scribe", name: "annotation"}`: an entry Stop
wrote for a `#scribe` marker inside a sentence of a turn Daniel typed
(2_design.md §14.4), authored by Daniel, with no proposal. It prints as a
stated entry: the table detail's `stated_by` reads `scribe:annotation
(content is scribe's statement of Daniel's turn)` before `quote`, and plain
prints `stated_by\tscribe:annotation\t<quote>`.
`entry add --spoken` (2_design.md §16.6) writes a spoken-instruction entry
under an eligible non-action memory tag with `author: {kind: "agent", name}`,
`stated_by: {kind: "agent", name}`, `content_from: {kind: "agent"}`, `cite: null`,
`said: ""`, the agent's statement as `content`, and the user's verbatim turn
span in `quote`. It prints as a stated entry with the statement labelled as
the agent's: table detail's `stated_by` reads `agent:<name> (content is agent
(<name>)'s statement of the user's turn)` before `quote`, plain prints
`stated_by\tagent:<name>\t<quote>`, `search` snippets open with `agent
(<name>)'s statement of the user's turn: <statement> | The user's words:
"<quote>"`, and `entry show` attributes quotes inside `quote` to the user and quotes
in `content` to `agent (<name>)'s statement of the user's turn`.

Store format 28 adds `handoff_mode` to entry JSON. It is `continue` or `new`
for a handoff that sets a mode, and `null` for other entries and legacy
handoffs.

Store format 31 adds `decision` and `item` to the entry JSON shared by
`entry show`, `entry list` and entry writes. Each field is null for other
entries and for the trial's prose-only records. A decision object has
`decided_by`, `rationale`, `reason_quote`, `options`, `recommended`,
`supersedes` and `settles`. `quote` keeps the user's decision words. An
item object has `asked_by`, `options`, `recommended`, `why`, `blocked`,
`answer_in`, `answer` and `closed`. `answer` and `closed` are null on a new
item. Options are an array of strings and `recommended` is a one-based
integer or null. `answer_in` is `any`, `hand` or `session:<id>`.
`answer` is `{words, session, at, recorded_by}`: the user's checked words,
the session and time of the typed turn that holds them, and the agent that
recorded them. `closed` is `{at, by, decision, note}`, `decision` the
settling decision's id or null. Every entry also has `state`: for an entry
under `open-item` its derived state, `open` (active, no answer),
`answered` (active, with an answer), `closed` (retired with `closed`, or a
retired trial entry) or `withdrawn` (retired without `closed`, superseded
or forgotten); `null` for every other entry.

For `entry show` and entry writes, table detail adds labelled fields for
the supplied values. Plain output keeps the existing first row and
appends labelled, tab-separated lines, including `quote` for a user
decision. In both modes, each option has an `option` field with its
one-based number. An open item adds `state` before its fields and, once
set, `answer` and `answered` (time, session and recorder), then `closed`
(time and closer), `closed_decision` and `closed_note`. Plain and table
list rows retain their existing columns; a list holding an open item adds
a last `STATE` column (`-` for other entries), and then a `REVIEW` column
when an open item there cues a proposal (its ids joined by `,`; `-` for
every other row). In `entry list` and `entry show`, an entry under
`open-item` also has `review_proposals`: the [claim review
cue](#claim-review-cues) for the selected project (`entry list`'s
`--review-project`, else `--project`, else the working directory's; `entry show`
the working directory's), `[]` when none qualify. Other entries, and entry writes, omit
the field. `entry show` adds a `review_proposals` field, `Review <p-id>[,
<p-id>…] · scribe proposal show <id>`, when the list is not empty. The `AUTHOR` column is the
entry's author, not necessarily the item's asker. In `entry list --json`, use
`item.asked_by` when an item object is present, and `author.name` when `item`
is null for a trial item; this is the same asker fallback the brief uses.
The `related` array can contain `doc:<repo>/<path>#<anchor>` and canonical
`proposal:p-<n>` references. A proposal reference is retained even when its
target is missing; it does not create or settle a proposal. Missing targets
produce no startup review cue, as specified in [claim review](./preference-claim-review.md).
(Historical: before [ORB-27911] removed `ask`, `ask --tag decisions` also
included entries filed under the historical `decisions` name.)

**Session** (`sessions[]`, `session show`): `id` (the provider's session
id), (phase 6) `short_id` (`s-<n>`, or `null` for a session with no number;
the table detail prints it as a `short id` field under `id`), `status` (`open`,
`final`), `forgotten` (when `#scribe forget s-<n>` erased the session, else
`null`; the table detail prints a `forgotten` field under `status`, and plain
a `forgotten<TAB><time>` line after the row, only when set), `project`, `topics`, `related` (unchanged: model-extracted
`kind:target` strings), `links` (`[{type, session, title}]`: the links the
record stores, `type` `spawned_from` or `continues`, `title` the linked
session's record title or `null` when it has none), `children`
(`[{type, session, title}]`: the sessions whose links point at this one,
derived at read time from every record, oldest first; `type` is the
child's link type), `terms` (`[{term, said,
message}]`, Daniel's own words), `provider`, `host`, `created`,
`updated`, `title`, `cwd`, `started`, `on_since`, `scribed_through` (a
message id or `null`), `passes`, `next_open`, `summary`, `goals`,
`outcome`, `next`, and from its switch `on` and `due` (both `false` when the
session has no switch; the switch is read from `scribe.db` once the sessions
have moved, from `control.json` before). The `outcome` field is an empty string
for compatibility; `summary`, `goals`, and `next` are model-written.
`links` and `children` were added with session links (store format 3);
every other field is unchanged.

For a pass-written record, `on_since` is the switch's `since` timestamp,
or the pass time when `since` is absent. A forgotten session view uses
the tombstone's erasure time for `on_since`.

Database version 25 adds `failures` (the switch's consecutive pass
failures, `0` without a switch), `retry_after` (the automatic retry time
while `failures` is above zero, else `null`, also for a session that only
waits for a transcript with a message), and `last_error` and
`last_failed` (the stable code and time of the latest failed pass while
`failures` is above zero, else `null`), after `due`. The `session show`
table detail prints `failures  <n>, last <code> at <time>` and `retry after
<time>` lines only for a failing session.

Store format 6 adds `rebuilt_by` (`null` or `{kind, name}`): the agent whose
`--author` ran the former `session rebuild` that wrote the record (command removed in ORB-38973; field retained for compatibility). It is in `--json`
only; the table view does not print it.

Store format 4 adds `active`, `keep_active`, `active_change` (`null` or
`{at, by, route, reason, cite}`), `cataloged_by` (`null` or `{at, by}`)
and `log`: in `session show` the segments `[{n, heading, first_message,
last_message, from, to, state, windows, origin, topics, related, text}]`,
oldest first; a `session list` row has no `log` key (use `show`).
(§16, ORB-26826) `session show` also adds `handoffs`: active agent-written
`handoff` entries referencing `session:<id>`, newest first, each `{id,
author, created, project, quote, content, handoff_mode}`; `handoff_mode` is
`continue`, `new` or `null`. A `session list` row has no `handoffs` key.
When the session has active handoff(s), the table view prints `## Handoffs`
(each as `### <id> · <author> · <created>`, an optional `mode: <mode>`
line, then its body) before `## Summary`, and plain prints one
`handoff\t<id>\t<author>\t<created>\t<content>` line per handoff before
the segments, prefixing the content with `mode: <mode> ` when a mode is set.
For a session with active handoff(s) and no session record,
`session show <id>` prints `{id, has_record: false, project, on, due,
summary: "", goals: "", next: "", handoffs}` in JSON (with `on` and `due`
from its switch, or `false` when it has none), `record: none (handoff
only; session was not switched on)` (or `none (handoff only; no catalog
record yet)` when switched on/due), `on`, `due` and `## Handoffs` in
table mode, and `<id>\thandoff-only\t<yes|no>\t<project>\t-\t<created>\tno
session record` followed by the `handoff\t...` lines in plain mode. `outcome` stays and
is `""` for every format-4 record; what it held is in `log`. `--segment
<n>` and `session show session:<id>#<n>` print the record with `log`
holding that one segment; `--segment <n>` with a cite naming another
segment is `usage_error`, and a segment the log lacks is
`segment_not_found`. The table detail view adds the lines `active`, `keep
active`, `change` (`<at> <route> by <kind>:<name> (<reason>)`, then `,
cite <cite>` when there is one, or `-`) and `cataloged` (`<at> by
<kind>:<name>` or `-`), prints the header (`## Summary`, `## Goals`, `##
Next`), then `## Log` and a table of contents (`n state from to heading`),
then with `--log` or one segment each segment as `### <n>. <heading>` and
its text; plain prints the record's
list line, then one `segment\t<n>\t<state>\t<from>\t<to>\t<heading>`
line per segment. `session list --tree --json` is the same
envelope with the same objects, in tree order. The table detail view of
`session show` prints `links` as `<type> <id> (<title>)` and `children`
as `<id> <type> (<title>)`, one per line, or `-`.

**Proposal** (`proposals[]`): `id` (`p-<n>`), `kind` (`supersedes`,
`stale`), `older`, `newer` (or `null`), `reason`, `quotes` (`[{entry,
text}]`), `state` (`open`, `approved`, `rejected`), `opened_at`,
`settled_at` (or `null`), `settled_by` (a cite or `null`), `author` and
`settled_author` (`{kind, name}` or `null`), and `updated_by` (the last
agent who revised the reason, or `null`). Store format 11 adds
`closed_reason` (`tag_retired` when scribe closed it without Daniel,
`instructed` when an agent rejected it on Daniel's checked instruction in format
13, `covered` in format 15 when an approved candidate's reserved entry was
missing and an active entry already covers it, keeping its settlement,
else `null`) and, on a `candidate` object, `admitted` (`{trigger, matched,
criteria}`: the capture-rule trigger as configured, the turn's words it
matched, verbatim and at most 120 characters, and the tag's `criteria`
then in force or `null`; `null` on a candidate opened before format 11). Store
format 13 adds `instruction` (`{session, message, at, quote}` or `null`, where
`quote` is `null` once forgotten). Store format 14 adds, on a `candidate`
object, `statement` (scribe's statement of the claim, at most 300
characters) and `subject` (at most 80 characters), both `null` on a
candidate opened before format 14 or forgotten. Store format 24 adds, on a
`candidate` object, `context` (scribe's paragraph of the claim, at least
two sentences and at most 600 characters), `null` on a candidate opened
before format 24 or forgotten; a new claim's `statement` is `null`.
`proposal show <id> --json` is that one proposal object.

**Tag rules** (`tag show <tag> --json`, format 11): `tag`, `source`
(`config` or `store`), `aliases`, `description` (or `null`),
`stale_after_days` (or `null`), `action` (`{mode, require_quote}` or
`null`) and `capture` (`{from, route, triggers, criteria, not, max_open,
origin}`). Each capture field is `null` when the tag has no such rule;
`from` is `user`, `assistant` or `both`, `route` `propose` or `write`, and
(phase 2) `max_open` the most open claims the tag may hold: its config
value, else 10 (origin `shipped`) for a tag with a route, else `null`
(docs/design/0-scribe/specs/catchers.md); `origin` has
one `{source, file, line}` per field, `source` `shipped`, `config` or
`none`, and `file` and `line` set only for `config` (the config file and
the 1-based line of the key). The lookup takes a name or alias and is
read-only; an unknown word is refused `tag_not_found`.

**Tag** (`tags[]`): `name`, `aliases`, `description` (or `null`),
`stale_after_days` (integer or `null`), `configured` (false for a directory
no configured tag names), `entries` (count, any status). (S12) Adds
`source` (`config`, `store`, or `null` for a directory no tag names) and
`author` (`null` for a config or orphaned tag). Format 8 adds `action`:
`null` for a tag that is not an action tag, else `{mode, require_quote,
retired, rejected}` (`mode` `free` or `ask-first`; `retired` counts the
agent entries under it that were retired or forgotten, `rejected` those a
consumer recorded as rejected). A shipped action tag reports `source`
`config`. Format 11 adds `route` (the capture route, or `null` when the
tag has no capture rules). `configured` is true only
for config tags, even though a store tag is also routable.

**Hit** (S11, `hits[]`): `kind` (`entry` or `session`; (phase 4)
`message`; *(S7)* `discussion`), `cite` (an entry id, `session:<id>` for a
header or a message, `session:<id>#<n>` for a segment; *(S7)* a discussion
slug), `id` (the entry's or session's id), `segment` (integer or `null`),
(phase 4) `message` (a stored message's provider id, `null` for any other
kind), `other_matching_segments` (integer, the number of other matching
segments in the same session after filtering; zero for other kinds and
excluding the selected segment), `score` (a number, three decimals),
`term_coverage` (number from 0 to 1, the fraction of
distinct searchable query tokens present in the full ranked unit; message
prefix coverage approximates FTS5), `title` (a session's title, a segment's heading,
or for an entry `<id> (<tag>)`), `snippet` (see below: one fragment of up to 240 characters on one
line, starting a little before the first matching word, with `…` where it
was cut, plus, for an entry, attribution and metadata; format 14: for an entry with `stated_by`, `scribe's statement of
Daniel's turn: <statement> | Daniel's words: "<quote>"`, each part cut to
240 characters, and format 24 for an approved assistant claim with
context: `scribe's statement of the assistant's turn: <context> | The
assistant's words: "<quote>"`; format 16: for an idea the pass wrote itself, `scribe's
statement of Daniel's turn, captured by the session pass (not typed by
Daniel): <statement> | Daniel's words: "<quote>" | outcome: <outcome>`,
and (phase 2) for one the pass caught from an assistant turn, `scribe's
statement of the assistant's turn, captured by the session pass (not the
user's words): <statement> | The assistant's words: "<quote>" | outcome:
<outcome>`; format 28 appends ` | handoff mode: <continue|new>` when set),
`project`, `topics` (a segment's are its session's plus its
own), `author` (an entry's `{kind, name}`, `null` for a session), `active`
(a session's flag; `null` for an entry), `updated` (an entry's or
session's `updated`, a segment's `to`, a message's time), and `status`
(added beside the designed fields: an entry's `active`, `superseded` or
`retired`, a session's `open` or `final`, which a message takes from its
session when it has a record; otherwise a group-only message is `stored`).

**Snippet length.** The 240-character limit applies to each *fragment*, a
window of one text (an entry's content, a stated quote, a header's summary,
goals and next, a segment's text, a message's turn), never to the `snippet`
value as a whole. A session header, a segment, a message and a plain entry
carry exactly one fragment, so their `snippet` is at most 240 characters. An
entry's `snippet` can be longer, since it joins up to two fragments (the
statement and the quote, each at most 240) with its attribution labels and
trailing metadata: ` | outcome: …`, ` [agent claim (<name>) as of <date>;
evidence: …]`, ` | handoff mode: …` and ` | approved by … on your instruction
"…" (<session>, <date>)`. Labels and suffixes are never cut, so a consumer needs
its own bound. Example, from the `search-instructed` golden (the entry's
fragments are each under 240; the whole `snippet` is longer, and the approval
suffix is metadata, not a third fragment):

```json
{"hits": [{"kind": "entry", "cite": "preferences-2", "id": "preferences-2",
  "segment": null, "message": null, "other_matching_segments": 0,
  "score": 8.216, "term_coverage": 1.0,
  "title": "preferences-2 (preferences)",
  "snippet": "scribe's statement of the user's turn: The user prefers that session records keep the whole session's history in an append-only log rather than one rewritten outcome. | The user's words: \"ok that makes sense. then let's keep the whole history in an append-only log, not one rewritten outcome.\" | approved by opus on your instruction \"approve p-5, that is how session records should work\" (9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c03, 2026-11-15)",
  "project": "constellation-works/scribe", "topics": [],
  "author": {"kind": "user", "name": "user"}, "active": null,
  "updated": "2026-11-15T00:05:00Z", "status": "active",
  "evidence": null, "as_of": null}],
 "total": 1, "truncated": false, "warnings": [], "weak_match": false}
```

`--kind` takes `entry`, `session`, `message` and `memory`. `--group <id>`
scopes every kind but `memory` to the group's member sessions.

(2_design.md §15.5) `scribe search --kind memory` ranks the user's memory
with the same BM25: the `now` items still in `now/` (open or closed), the
milestones, and the `now` and milestone rows of `memory_history`. A hit's
`kind` is `memory`; its `cite` and `id` are the item's id (`scribe memory
show` prints live `now` items and milestones, not settled `memory_history`
rows with `status: "history"`, which have no `memory show` reader and return
`memory_not_found`); its `status` is `open`, `happened` or `cancelled` for a
`now` item, `milestone`, or `history`; its `title` is `<id> (<now|now,
closed|milestone|history>) · <title>`, its `project` is `global`, its
`topics` are empty and `author`, `active` and `as_of` are `null`; `updated`
is the item's last revision, or the day it left memory. `--since` and
`--until` read the item's own date. The search carries no tag, project,
topic or group: `--tag`, `--project`, `--topic` and `--group` with `--kind
memory` exit 2 (`usage_error`). A `now` item's `said` quote is searched
with its title and text.

An empty or limited memory search may emit additional completeness
notices on stderr in every mode, after the empty or cut notice above.
The three conditions are an open `memory_journal` (`memory_pending: a
memory write was interrupted; memory search may be incomplete until the
next memory write completes it`), legacy format-24 items left out of the
ranking (`<n> format-24 memory item(s) not read; the next store write
archives them`), and a database opened as an immutable read-only copy
(`read-only copy: <db path> has no -wal or -shm file and its directory is
read-only, so it was opened immutable; memory history a live writer has
not checkpointed is not shown`). They are stderr notices only: in `--json`
mode stdout keeps the normal envelope and the JSON `warnings` array keeps
only the skipped-file entries (`{"path", "code", "error"}`, one per file
that did not parse, each also a `warning: skipped …` line on stderr).

(Phase 4, 2_design.md §15.7) `scribe search --kind message` searches the
messages in `scribe.db` instead of the entries and sessions: ranked by
SQLite FTS5's `bm25()` (`score` is its negation, so higher is better),
each search token matched as a word prefix. Both unscoped and group-scoped
search include group-only turns without a session record. A record supplies
the title, project, topics and active status when present; otherwise a
group-only turn uses the session id as its title, the group's project, empty
topics, null `active` and `stored` status. The role is appended to the title
(`(<role>)`); dates are the message's, and an inactive session's messages
are hidden unless `--include-hidden` is set. Without
`--kind`, a search ranks entries and sessions only: the two scores are not
comparable. A store whose database had to be opened as a read-only copy
adds the notice `read-only copy: <path> has no -wal or -shm file and its
directory is read-only, so it was opened immutable; …` on stderr.

**Store migrate** (phase 6, `store migrate`): `{"sessions", "switches",
"cursors", "moved_to", "entries", "claims", "tags", "marks", "pickups",
"audit_lines", "audit_torn", "archives", "archived", "legacy_now"}`. Phase 8 adds
`archives`, the `pre-sqlite-*` and `pre-issue-*` directories (and any group
of files an interrupted move left) imported into the archive tables, and
`archived`, the records imported (one per file, one per audit line).
The format-33 upgrade reports the number of unverified now items moved to
memory history as `legacy_now`. The older move counts, `audit_lines` and
`audit_torn` are zero, and `moved_to` is `null`. Plain is one line
`<sessions>\t<switches>\t<cursors>\t<moved_to or ->\t<entries>\t<claims>\t<tags>\t<marks>\t<pickups>\t<audit_lines>\t<archives>\t<archived>\t<legacy_now>`.
The table prints one field per line and omits `audit torn` when zero.
The command is audited as `store migrate` and targets
`store:memory:legacy_unverified` when it moves now items. The exported
audit row for that move also has `"reason": "legacy_unverified"`.

**Export** (phase 6, `export <dir>`): JSON `{"dir", "format", "sessions",
"entries", "claims", "audit_lines", "files", "skipped"}`; `sessions`,
`entries`, `claims` and `audit_lines` are numeric counts. `format` is
`markdown` or `jsonl`, `files` contains the paths written relative to `dir`,
and `skipped` contains the records that did not read. Each skipped record
also produces a stderr warning in every mode; a corrupt audit row is
identified by its log path and physical line number. An unterminated final
audit tail is ignored, without a warning, until a successful append
terminates it. Then normal row validation decides: the row is exported if it
is valid, skipped and reported if it is corrupt, or refused if it is a newer
format. A valid record missing only its LF is therefore exported, not skipped.
Plain prints one path per line; the table prints `dir`, `format`, `sessions`,
`entries`, `claims`, `audit lines`, `files` (a count) and `skipped`. It reads
only and is not audited. Neither format writes the archive tables (phase 8).

**Issue** (format 17) is removed in phase 2 (2_design.md §15.9) with the
`issue` noun: `issue list|show|add|occur|update|move|search|stats` exit 2
as unknown commands, `scribe search --kind issue` exits 2, and the codes
`issue_not_found`, `occurrence_not_found`, `issue_forgotten` and
`reserved_tag` are no longer emitted. Stored issues become `issue` entries
(specs/catchers.md).

**Transcript** *(S14, `transcripts[]`, `transcript show`)*: `session`,
`project` (the attributed slug), `project_mentions` (`{"<slug>":
<count>}`), `cwd`, `started`, `ended` (the last message's time), `bytes`,
`user_turns`, `first_prompt` (at most 300 characters); `transcript show`
adds `user_first_turns` (up to five strings of at most 300 characters).
`bytes` is the transcript's length, except for a Codex rollout past 64 MiB:
that one is streamed, and `bytes` and `project_mentions` cover the records
kept (2_design.md, Codex integration).

**Write verbs** (S12 built; S10 separately): `entry add`, `entry update`, `entry
retire`, `entry supersede`, `entry pickup` (format 8; prints the entry it noted),
`entry answer`, `entry close`, `entry tag add`, `entry tag update`, `proposal add`,
`proposal settle`, `session activate` and `session
deactivate` print the record they wrote in its `show` shape (`--json`: the
record object). `entry supersede` prints the superseded entry in its `show`
shape when it applies directly, and a `proposal` in the proposal-list item
shape when it opens a `supersedes` proposal instead. A
write that changed nothing prints the record unchanged and `nothing
changed` on stderr. `session catalog` is a preflight; it runs no window and
calls no model. A successful catalog preflight reports one `waiting` pass with
`error_code: null` and `remaining: 1`, and prints the `orbit run job` command
that runs its windows on stderr, or what stands in its place once the
provider's summary switch is set ([who is named](#who-is-named)). `switch_written` is internal, not an output
field. See [design §19.3.3](../2_design.md#1933-session-catalog-scribe-session-catalog-job-and-cli-switch)
for job behavior. *(S10, as built)* `session deactivate` and `session
activate` print the session in `session show`'s shape (`--json`: the
object with every segment); a change writes one audit line (`session
deactivate` or `session activate`, target `session:<id>`) and an
unchanged write none, with `nothing changed: <id> is already <state>` on
stderr; deactivating a pinned session also says on stderr that it
unpinned it. A blank `--reason`, one over 300 characters, a `--cite`
that is not one token of at most 200 characters or names no record
(`session:<id>`, `session:<id>#<n>` or an entry id that exists), a
segment cite as the id, or `--pin` with `--unpin` is a usage error (exit 2).

S12 tag writes return `name`, `aliases`, `description`, `stale_after_days`,
`author`, `updated_by`, `created` and `updated`. Plain tag writes are one
line (`name description author aliases`, tab-separated); table mode shows
the full definition and provenance. Plain proposal writes use the proposal
list columns; table mode shows settlement metadata. Proposal writes use the
proposal-list item shape, including the additive `updated_by` author.
Entry writes use the entry-show shape, with `cite: null` and
`content_from.kind: agent` for an agent note. Every write requires
`--author`, and a reserved name (`user`, `daniel`, `scribe`, `consistency`,
`session-pass`, `tag-retired`) is refused.

For a new decision, `--decided-by user` takes a checked `--quote` and can
take a checked `--reason-quote`. Either quote may be shorter than eight
characters when it is a whole typed turn. An agent decision takes
`--rationale`. Each decision names a `task:`, `pr:` or `repo:` reference,
along with its source `session:` reference for a user decision. Use
`--option` for each of two to six options and `--recommended` for a
recommendation. `--supersedes` names the earlier active decision and
`--settles` names an open item. For a new open item, `--asked-by` and
`--blocked` are required. A choice also requires `--recommended` and
`--why`. An action item has zero options. `--answer-in` defaults to `any`.

`entry answer <id> --quote '<words>' --related session:<id>` records the
user's answer on an open item; the quote is checked as a user decision's
is, and the latest typed turn holding it gives `answer.at`. A later answer
replaces an earlier one until the item closes; an older typed turn changes
nothing, and so does a replay of the stored turn (same words, same session,
same time). When the item's `answer_in` names another session,
stderr says the user must also type it there. The comparison is the answer
the item retains after the write, not the command's `--related` session:
`--related` only scopes the search for the quote, and the retained answer's
session is the one holding its latest typed turn. So an older answer from
another session that the store ignores gives no notice when the retained
answer is the one typed in the `answer_in` session; a retained answer from
another session still gives the notice. `entry close <id>` takes
`--decision <id>`, an active decision whose `settles` names the item, or
`--note` (at most 300 characters), or both; without `--note` the note reads
`settled by <decision>`. It retires the item with `retirement_reason`
`closed: <note>`. A choice closes only once answered; an action item, or a
trial entry, closes either way. Both verbs print the entry in its `show`
shape and are audited as `entry answer` and `entry close`, by id. `entry
list --state open|answered|closed|withdrawn` (repeatable) keeps open items
in those states.

To correct a decision, `entry update --option` replaces its options and
sets a new recommendation when supplied. `--clear-options` clears both.
`--recommended` alone updates the existing recommendation.
`--rationale` replaces an agent decision's rationale. `--content`
replaces the decision statement.

For retrieval with any agent evidence, checked quotes and source labels
form the answer and claim text; model-written attribution prose is not
forwarded. Conflicts retain their checked cites with a fixed attribution
notice. Daniel-only retrieval keeps the existing answer behavior.

Adding a field is compatible. Renaming, removing or retyping one is a
breaking change and shows up as a golden diff.

## Errors and exit codes

| Exit | Meaning | stderr |
|------|---------|--------|
| 0 | success, including an empty result and closed stdout; EPIPE ends silently even after a failed session pass report | warnings and notices (usually one; a memory search may carry the completeness notices its section names), never an EPIPE error |
| 1 | the command failed | `error: <message>` or `{"error": "...", "code": "..."}` |
| 2 | usage error, including an invalid or too-short id, tag, topic, project or status | clap's rendering, or `{"error": "...", "code": "usage_error"}`; with `--json` the message keeps clap's detail (the argument name) on one line |

(S11) Every command that takes an entry, proposal or session id (`entry
show|update|retire|answer|close`, `proposal add --older|--newer`, `proposal
settle`, `proposal list --entry`, `session show|deactivate|activate`
and `session pass --session`; historical `proposal update` was removed by
ORB-38974 and `session rebuild` by ORB-38973) also takes a unique prefix of it of at least
four characters. An exact id wins over a prefix; several matches are
`id_ambiguous` (exit 2); an input that is not an id and is shorter than
four characters is `usage_error` (exit 2); none is the noun's not-found
(`entry_not_found`, `proposal_not_found`, `session_not_found`, exit 1),
whose message names the id and the store path searched. A session's prefix is
matched against its record and its switch (in `scribe.db` once the sessions
have moved, in `control.json` before), and the
audit line of a write names the full id; a write that takes `--author` also
names that author in `author`, and a refused write names both its resolved
target and its author. A write given `--session` and `--instruction`
(`proposal settle`, `entry retire`, `entry forget`) also names
`instruction_session` once the selector resolves and, once the check finds his turn,
`instruction_message`. The kit records identifiers of up to 128 bytes and substitutes
`<invalid>` for a provider ID outside its identifier grammar, never the instruction's words. A
refusal after his turn was found (`not_interactive`, `instruction_stale`,
`instruction_mismatch`, or a store refusal) names its message too;
`instruction_message` is `null` only when no turn of his held the
instruction, or the turn holding it has no message id.

Decision and open-item refusals use `decided_by_required`,
`asked_by_required`, `record_fields` (flags for the wrong tag),
`invalid_options`, `invalid_recommendation`, `recommendation_why`
(missing or misplaced `--why`), `record_required` (missing task, PR or
repository reference), `rationale_required`, `rationale_not_allowed`,
`decision_quote_not_allowed` (user quote on an agent decision),
`decision_session` (editing a user decision's source sessions),
`decision_too_long`, `invalid_supersedes`, `supersede_user_decision`
(including trial decisions with no typed decider), and `invalid_settles`.
`entry answer` and `entry close` refuse an entry not under `open-item`
(`not_open_item`) and a closed or withdrawn item (`item_settled`); `entry
answer` refuses words not found (`quote_not_found`), no `session:`
reference (`quote_required`) and words redaction would alter
(`needs_redaction`); `entry close` refuses an unanswered choice
(`not_answered`), a `--decision` that is not an active decision settling
the item (`invalid_decision`), and a blank or long note (`invalid_text`).
The marker hook records `unknown_tag` for a refused decision or open-item
marker.

Stable codes: `entry_not_found`, `session_not_found`, `io_error`,
`store_corrupt`, `config_invalid`, `store_too_new`, `store_locked`,
(phase 4) `store_database`, `store_read_only`, `store_rollback_journal`,
`store_transaction_ended`, `store_symlink`, `store_foreign_owner`,
`store_permissions`, `store_not_regular` (a directory, FIFO, device,
socket, or a lock file with a second hard link), `store_too_large` (larger
than the store reads), `store_lock_reentrant` (this thread already holds
the lock), `init_conflict` (init cannot proceed because the provider or
receipt is unsupported, the receipt or hook configuration is invalid, or a
scaffold artifact or path is invalid, unsafe, the wrong type, foreign-owned,
unowned or modified), `no_data_dir`,
`redact_env_unset` (a configured `[redact] env` name has no value, so a
write would store text that name was meant to mask),
`output_error`, `usage_error`, `hook_payload_invalid`,
`segment_not_found`, `sealed_segment_changed`, `record_changed` (the
session record or its pass switch changed since this pass loaded them;
nothing was written), `message_identity` (a negative source position,
or a provider message key or source position identifies a different turn,
including a stored message whose speaker or time changed), `message_cursor`
(a message listing continuation no longer matches the current listing),
`message_coverage` (the coverage window ends at or before its start, its
start is negative, the source revision is not 64 hex digits, or coverage
names a different session than the record being written), `summaries_changed`
(a pass or profile answer that came back after a summary switch was set; nothing
is written), `confirm_required`,
`transcript_missing`, `session_busy` (exit 1), (S11) `id_ambiguous` (exit 2;
the message lists up to ten candidates, sorted, and how many more; for a `message show` ID that several sessions hold, one runnable command per session, each on its own line), `user_only`, `reserved_author`, `tag_not_found`, `tag_conflict`, `tag_configured`,
`proposal_not_found`, `proposal_settled`, `entry_not_active`,
(S12) `invalid_text`, `invalid_topics`, (format 8) `quote_required`,
`quote_not_found`, `not_action_tag`, `cancel_window`, (§12, `--session` with
`--instruction`) `instruction_not_found`, `instruction_stale`,
`instruction_mismatch` (including negation or exception markers in the instruction or answered reply), `not_interactive`, `already_covered`,
`proposal_invalid`, `proposal_not_agent`,
`session_cataloged`, `transcript_not_found`, (format 19) `memory_not_found`,
`memory_not_now`, (format 25) `memory_changed`, `revision_not_found`, `profile_edited`,
`profile_shape`, `profile_pinned`, `profile_too_long`,
`profile_unknown_link`, `profile_sensitive`, `profile_named`, `profile_milestone`,
(phase 6)
`migrate_blocked`, `export_target_exists` (phases 6–7 also had
`export_needs_migrate`, removed in phase 8), `session_forgotten` (a record write to a forgotten session, or switching it
on), `handoff_shape` and `handoff_too_long` (a `handoff` entry whose body
violates the six fixed headings in order or exceeds 3,000 characters; the
`error` text of a refused handoff names every fault known by then and `code` is
the first one's),
`handoff_session` (a `handoff` entry with an invalid or multiple distinct
`session:` references, or an `entry update` that adds, removes or replaces
a handoff's `session:` reference),
`not_memory_tag` (`entry add --spoken` on an action tag, `handoff`, `decision`,
`open-item` or a `require_evidence` tag), `needs_redaction` (a checked
decision or spoken-instruction quote that redaction would alter), `not_agent_note`
(`entry update --content` on an approved claim rather than a direct agent
note), for `session pass`
`session_pass_failed`, `session_catch_up_failed` and `session_not_on`.
Group commands refuse with `group_not_found` (no group has the requested
id), `group_membership` (the caller's seat or group membership refuses the
command, including a different seat or group, a closed group, or a
session already in another group),
`group_evidence_changed` (`group close --if-evidence` saw an evidence
digest different from the one just read), `group_handoff_conflict` (the
Formation handoff names another group, or a different handoff than the
group records), and `seat_occupied` (the joining session is still a group
member after another session continued it or an older build displaced it,
so it no longer holds a seat; run `scribe group leave` before rejoining).
A session link refuses with `link_unknown_session` (the target has
no record and was never switched on), `link_self` (a session cannot link
to itself), `link_cycle` (the target's links lead back here),
`link_conflict` (a second `spawned_from` parent), or `link_session_off`
(this session is neither switched on nor recorded). `evidence_required`
refuses a `require_evidence` tag with no evidence pointer, an empty
pointer, or a pointer on a tag that does not take one. `finding_cap`
refuses another finding once the maximum is reached for its named session,
or, when no session is named, for the writing author's same-day unnamed
findings.
A hook's refusals
are not errors and appear only in its reply and audit lines:
`unknown_tag`, `unparsed_instruction`, `too_many_marks`,
`provenance_failed` and `unknown_scribe_command`; `agent_handoff` records a
marker handed to the agent, and `model_failed` remains on markers given up
before ORB-27911 step 2a. A session
pass's failures appear in its report and audit lines, and the run's
`session_pass_failed` error names each with its code:
`provenance_failed`, `io_error`, `session_answer_invalid` (budgets or
shape), `model_timeout`, `model_unavailable`, `model_failed`,
`model_malformed`, and the store codes. A `session catch-up` failure appears
in its `failed` list, audit line, and `session_catch_up_failed` error with
`provenance_failed`, `io_error`, `transcript_changed` (every read attempt
found the transcript or its saved place changed), or a store or port code.
A not-found error names the path it looked
for and the `list` command that shows the existing ids.

Some codes are stored in the error where it is built, so
[the error-code gate](../../../footprint-companions.md#error-code-contract-set)
does not check that they are listed here.

A session pass step reports `internal_error` (a step returned another
step's result), a port or store code, or one of `provenance_failed`,
`io_error`, `store_corrupt`, `record_changed`, `mark_missing` or
`mark_ambiguous` (the last summarised message is gone from the transcript,
or is in it several times), `session_answer_invalid`, `model_timeout`,
`model_unavailable`, `model_failed` and `model_malformed`.

`update` refuses or fails with `update_downgrade_refused` (the newest
published release is older than the running scribe), `binary_unowned`
(neither `install.sh` nor npm installed the executable, or it changed while
the release downloaded), `checksum_signature_mismatch` (the signed checksum
list does not verify), `checksum_mismatch` (the download does not match its
published SHA-256), `npm_required` (npm owns the executable and is not on
`PATH`), `npm_not_upgraded` (npm ran and left this package as it was),
`npm_binary_missing` (the package was upgraded without its native binary),
`npm_binary_unusable` (that binary cannot be read as a regular file) or
`update_failed` (any other failed step).

A token that `summary on` refuses or cannot save gives `signin_empty`,
`signin_malformed`, `signin_api_key`, `signin_permissions`, `signin_link`,
`signin_owner`, `signin_not_regular` or `signin_not_saved`. A timer failure
of `summary on` or `off` gives `timer_not_loaded`, `timer_not_unloaded` or
`timer_failed` (the failure carries no code of its own). `summary off
--forget-sign-in` that leaves the sign-in in place gives
`signin_not_removed`.

## Hook replies

`scribe hook <event>` writes Claude Code hook JSON, the same in every mode
(`--json` and `--format` change nothing): one compact line,
`{"systemMessage": "...", "hookSpecificOutput": {"hookEventName":
"UserPromptSubmit", "additionalContext": "..."}}`, or nothing at all when
there is nothing to say (a prompt without `#scribe`, a `Stop` with
nothing cataloged or refused, every `SessionEnd`, and a `SessionStart` with no open proposal, no stuck
action entry and no continuation to suggest). `SessionStart` with open proposals prints
`{"systemMessage": "scribe: <n> proposals to review — scribe proposal
list"}` (`1 proposal`), and nothing for the agent. (Format 8) When active
action entries older than one hour have no pickup it prints, as its own
line of the same `systemMessage` (after the proposals line when there is
one), `scribe: <n> action entries not picked up after 1 hour (<tag> <n>,
…) — scribe entry list --tag <tag> --status active` (`1 action entry`).
When this session is not opted in and an active session in the same
project was updated within the last day, it adds one more block to that
`systemMessage` (after the stuck-entries line when there is one). With one matching record the
block is one line:
`scribe: this may continue <selector> <title> (<role>, <group>) (recorded) — type /scribe on --from <selector> to keep recording`.
With several matches it is a header and one line per choice, six at most, then one overflow line
when more matched:
`scribe: possible recorded predecessors — type /scribe on --from <id> to choose one:`, then
`- <selector> <title> (<role>, <group>)` per choice, then `- (+<n> more: scribe session list)`.
`<selector>` is what `/scribe on --from` resolves: the session's `s-<n>` number (unless another record's
literal id is that `s-<n>`, which resolves first), else its shortest
unique id prefix, never shorter than eight characters (up to the whole id). A unique prefix that
parses as a numeric alias (`s-<n>`) is extended until it no longer parses as an alias, or the full
provider id is reached, because row numbers resolve before prefixes. If that short selector
does not resolve to the displayed session, the full provider id is shown instead. `<title>` is the record's
title on one line, with control characters and runs of whitespace turned into single spaces, cut to
60 characters ending in `…`, and quoted; it is `(untitled)`, unquoted, when the record has none. The
`(<role>, <group>)` note appears only when a seat chain holds the session: the historical seat's
role, else its historical seat name, then the group id; the label stays when the candidate was replaced on its seat and when its group is closed. It is left out otherwise. Ranking needs the starting session to hold a current open seat, and a choice is annotated against that open seat: one in the same group seat ends its note with `, same seat`;
otherwise one whose seat role equals the starting seat's non-empty role ends it with `, same role`.
Choices sort with the same seat first, then the same role, then newest first.
The block only suggests: the session stays off until the typed `/scribe on --from` runs, a `clear` start
adds no block, and the agent is not told. No block when this session's
switch is on or it already has a record, when no record in the project is
that recent, or when the sessions cannot be read. (Format 19) In an
interactive session (`CLAUDE_CODE_ENTRYPOINT` is `cli` or `claude-desktop`) with memory, a
last group, a session or an open item to show, `SessionStart` also gives the agent the brief
(as `scribe brief` prints it) as `hookSpecificOutput.additionalContext`
(`hookEventName` `SessionStart`); a headless run (any other entrypoint, or
none) gets none. An open claim alone gives the agent nothing: the
proposals line is for the user only. Antigravity's `SessionStart` reply
injects the brief alone as `injectSteps[0].systemMessage.systemMessage`
and prints `{}` without one. It prints no user lines: the only channel for
them, `systemMessage.metadata.user_markdown`, panics Antigravity
`hub-2.39.0`'s `utils.ScrubInternalFields` (`type mismatch: cannot convert
string to message`) and drops the reply, so `metadata` is omitted until a
host accepts it. A count never reaches the model
([claim review cues](#claim-review-cues)). A verified clear with a single predecessor and a current
`continue` handoff prepends a provenance notice and the body in a
`<scribe-derived-data>` block to the brief and writes the link. The hook
neutralizes angle brackets and control characters in the body. The handoff
provides context only and grants no authority.
A `new`, missing or legacy handoff leaves the ordinary brief alone.
Multiple clear predecessors are named in `systemMessage`. When the single
clear predecessor is an active member of an open group, an
interactive Claude Code `SessionStart` whose source is `startup`, `clear`, or
omitted ends the predecessor's capture, appends the starting session to its chain (audited against the
group id) and notes the held seat in `additionalContext`, with a second line saying that typed messages are saved from now, that earlier ones were not added, and that the predecessor saves no more there. The same source
conditions apply to clear-handoff restoration; `resume`, `compact`, and other
source values do not use clear ancestry. When the transcript is not written at an eligible start, its context says ancestry will be checked at the first prompt. The first unblocked typed prompt whose transcript is readable (or whose session already has a continuation link or seat) consumes that deferred check and may receive the handoff and seat context once, provided it has no continuation link or seat; blocked `/scribe` prompts and prompts while the transcript is still missing keep the check pending. A session that already holds a seat
is told which seat it holds, while an unseated session with no open groups
gets no seat context.
When open groups exist and the starting session holds no seat for another
reason (no predecessor line, multiple predecessors, or a predecessor holding
no open seat, also one that another session already continued), it joins nothing and notes in `additionalContext` that
`scribe group join` must be re-run. A session that another continued, or
replaced on its seat under an older build, holds none: its chain row stays as history, it joins nothing, and
`additionalContext` says it was replaced on its seat and that its typed messages
are not saved to a group, with no join recommendation. A seat-lookup failure appears in `systemMessage`;
`additionalContext` also recommends the command. A typed
`/scribe continue <handoff-id>` supplies the same body in the prompt’s
`hookSpecificOutput.additionalContext` and lets that turn reach the agent.
Any existing parent or child switch must belong to the hook's transcript
provider. A child without a switch inherits its parent's on/off state, while
an existing child switch keeps its state; the continues link retains that
provider.
It exits 0 when the
prompt was handled as a reply, including when every line was refused. A
failure in `proposal_command::run` while applying a settling line, or in a
deferred ancestry check, becomes a non-blocking reply, so the rest of the
prompt still reaches the agent. A first-line `/scribe` switch goes through
`scribe_command::run`; its failure replies, including a failed named
`/scribe continue` restore, block the prompt (Claude Code receives
`decision: "block"`, and Antigravity receives
`terminationBehavior: "terminate"`). A successful
`/scribe continue` instead supplies handoff context. A
store-read failure for `/scribe status` returns no audit outcome. A failed
typed-turn save `typed::claude` produces an audit outcome unless this hook
has already reported the same `provenance_failed` transcript refusal:
`user_prompt_submit` omits that duplicate for a settling line or a `/scribe`
line. `stop` echoes only a transcript refusal, using `save.refusal`; other
typed-save failures are audited without an echo. `session_end` records
typed-save outcomes without echoing a transcript refusal. `session_start::run`
never fails: a store read it cannot complete only drops the part it would
have reported. Other post-preflight failures still exit 1 with no reply: in
`user_prompt_submit`, reading the session control, capturing Claude turns
(`group::claude_turns`), and the group-line paths (`config_and_redactor`,
`groups().all()`) propagate store, config and redaction (`RedactEnvUnset`)
errors; in `stop`, `refuse_forgotten` on any store error other than
`session_forgotten`, `group::claude_turns` store or transcript `io_error`,
`fill_cites` store or transcript-read errors, `annotation::run` transcript,
marks or entries read errors, and `mark_due` control/config reads, store
writes or transcript `io_error` propagate; in `session_end`, reading the
control or marking the pass final does the same. The Codex and Antigravity
adapters also propagate store, ingestion-lock and group-turn errors
(`group::codex_turns` and `group::message_turns`, respectively) as exit 1.
Usage errors exit 2 with `usage_error`, scoped to their
entry points: in `user_prompt_submit`, any existing `control.json` switch
entry for the session owned by another transcript provider — even if it
was later switched off — exits 2, whereas the Codex and Antigravity
adapters return an exit-0 refused reply for the same mismatch; an
Antigravity `session-end` exits 2 through the Antigravity entry point
(Antigravity registers no `SessionEnd` hook, and the CLI always constructs
the Antigravity event for `--provider antigravity`, so its `session-end`
reaches that case); and `scribe_core` dispatch (`stdin::run_event`) called
with a non-Antigravity `Event` and `Provider::Antigravity` also exits 2 —
a library-API dispatch case ordinary CLI `--provider antigravity` calls
do not construct.
Every hook event is audited, so `composition::declare_audit` runs
`Store::preflight_write` before stdin is parsed and before audit admission: on
a store with a newer schema or format stamp (or an unsettled newer schema) it
returns `store_too_new` and exits 1 without writing an audit line (other
preflight refusals, such as an unmigrated file store or an unreadable root,
likewise exit 1). A payload
that is not valid JSON, lacks a field or has an invalid `session_id` exits 1
with `hook_payload_invalid`, and a kit audit start failure exits 1 with
`audit_start_failed`.
The `UserPromptSubmit` reply has one echo line per settling line (form 4,
a whole line; 2_design.md §4.4), then the marker echoes below. A settling line
echoes `scribe: approved p-<n> — <older> is superseded by <newer>; scribe
search hides superseded and retired entries by default; --include-hidden shows them`
(`<older> is retired` for a stale proposal),
`scribe: approved p-<n> — already covered by <entry>; no new entry` when an
active entry of the same tag and project already covers the candidate (the
proposal becomes `rejected`, `newer` stays empty, and the covering id is
named only in the reply; when the approval was already recorded and its
entry is missing, format 15 also keeps its settlement and sets
`closed_reason: covered`),
`scribe: rejected p-<n> — its entries stay as they are, and it is not
proposed again`, `scribe: retired <id> — scribe search hides retired entries
by default; --include-hidden shows them; scribe entry show <id> still has it`,
`scribe: forgot <id> — entry text and
evidence, proposal quotes of it, and related candidate quotes, evidence and
reasons are cleared; session records stay`, `scribe: forgot s-<n> (<full id>) — the
session record and <k> stored messages are erased[; it is switched off for
good]; the provider transcript was left untouched`, `scribe: s-<n> (<full id>) is
already forgotten — cleared remaining scribe data, including any stale
checkpoint; the provider transcript was left untouched` on a repair, or
`scribe: <id> is already <state>
— nothing changed`, `scribe: refused "<line>" — <reason>` (codes
`proposal_not_found`, `entry_not_found`, `proposal_settled`,
`entry_not_active`) or `scribe: could not apply "<line>" — <error>`. A
change writes one audit line whose `target` is the proposal or entry id (a
session forget's is `s-<n>`); a
refusal one line with `target` `session:<id>` and its code. A hook that saved
typed messages writes one line with `target` `messages:<id>`; a repeat
writes none. The hooks of a prompt (a `/scribe` line that
does not switch the chat off included), of a turn's end and of a chat's end
save; one whose save failed writes that line as a failure, with
`transcript_changed`, `provenance_failed` (no second line where the hook
already reports the refusal), `redact_env_unset`, a store code or
`message_save_failed`, and replies as it would have. A covered approval is a change: one audit
line, target the proposal id, and no error code. Replaying it is a refusal.
A forgotten session is absent from session listings. `session show`
returns its ids and `forgotten` timestamp with empty content and no log.
An approved entry with an erased source has `cite.session: "deleted"`
in JSON and `session:deleted` in the table detail.
The text is for Daniel and the agent to read; the audit line, not the
echo, is the record. Daniel's `systemMessage` carries the plain echoes;
the agent's `additionalContext` carries each echo with a per-line note:
` (recorded by scribe; no action needed)` after a settled line, and
` (not recorded by scribe; relay this to Daniel)` after a refused line
(`scribe: refused …`), a settling line whose transcript failed the
provenance check (`scribe: could not record "<line>" — the hook payload
failed the transcript check: <reason>`, code `provenance_failed`) or one
that could not be applied. A refused or failed line therefore never says
no action is needed, even beside a settled one.

(Format 22, 2_design.md §14.) A `#scribe` marker, inside a sentence or
opening a line that is not a settling command (§14.6; outside inline code,
double quotes, fences, blockquotes and indented code, including eligible
text pasted into the user's own turn),
writes nothing at submit and calls no model.
The `UserPromptSubmit` reply echoes `scribe: marked — cataloged after the
reply` (`marked <n> times` for several markers), with the agent note
` (after your reply scribe hands this #scribe marker to you with the command
that records it; record nothing for it before then)`, and `scribe: refused #scribe in "<line>" — <reason>` with the
relay note for a marker refused at submit (a settling verb after it
or a `#scribe/<word>` other than `global`: `unparsed_instruction`; a fourth
marker: `too_many_marks`). The same turn's `Stop` reply calls no model
either (ORB-27911): it hands each open marker to the agent. Its
`systemMessage` prints one line per marker,
`scribe: #scribe in your message is the agent's to record — "<line>"` (the
line flattened to one line and cut at 200 characters, as every echo quote
is), or
`scribe: nothing recorded for #scribe in your message — record decisions
and open items through scribe entry add` for a marker whose tag hint is
`decision` or `open-item` (`unknown_tag`). Each handed-over marker reaches
the agent in the `Stop` reply's `hookSpecificOutput` (`hookEventName`
`Stop`), whose `additionalContext` carries the line whole, as typed (its spacing
and every character kept, never cut): `scribe: the user marked a line
with #scribe for you to record — "<line>". If it marks something to keep,
record it as theirs with their exact words: scribe entry add --tag <tag>
--project <project> [--topic <topic>]... --author <name> --related
session:<id> [--provider <provider>] --quote '<their words>' --spoken '<statement>'. If it marks
nothing, record nothing.` `--tag` is the marker's tag hint when it names a
known tag, else `<tag>`; `--project` is `global` for `#scribe/global`, else
the turn's project as one POSIX shell word: bare when every character is
shell-safe, else single-quoted (or rebuilt by `printf` when it holds a
character printed as an escape), and joined as `--project=<word>` when it starts
with `-`; each hashtag on the line is a `--topic`. When the hint
is an action tag or `handoff`, which refuse `--spoken` (`not_memory_tag`),
the command ends `--quote '<their words>' '<statement>'` instead. When the hint
is a `require_evidence` tag, the Stop context includes the evidence pointer.
For an Antigravity or Codex transcript, each generated `entry add` command also passes
`--provider antigravity` or `--provider codex` respectively after `--related session:<id>`,
so quote verification reads the provider that supplied the marker.
For an evidence-only tag, it says to record a result as the agent's finding
with a nonempty pointer (a path, task, run, experiment or commit), using
`scribe entry add --tag <tag> --project <project> [--topic <topic>]...
--author <name> --related session:<id> [--provider <provider>] --evidence '<pointer>' '<statement>'`.
This command has no `--quote` or `--spoken`: `entry add` refuses a quote under
a tag without `require_quote` (`not_action_tag`) and refuses `--spoken` under
a `require_evidence` tag (`not_memory_tag`). If the tag also sets
`require_quote = true`, the context instead includes both required values:
`scribe entry add --tag <tag> --project <project> [--topic <topic>]...
--author <name> --related session:<id> [--provider <provider>] --quote '<their words>' --evidence
'<pointer>' '<statement>'`. The quote must be the user's exact words, and the
pointer must be nonempty; this command also has no `--spoken`. The marker is
recorded final as `refused` with code `agent_handoff`, so it is handed over
once. When the store's config cannot be read or the marks cannot be
written, `Stop` echoes `scribe: could not hand over #scribe in your message —
<error>; will retry at the next reply` and the marker stays open. A
marker left `pending` by an older scribe is handed over at its next `Stop`.
A refusal the prompt hook echoed
is not echoed again. Audit lines (`hook stop`): `session:<id>` with the
code (`agent_handoff`, `unparsed_instruction`, `too_many_marks`,
`unknown_tag`) for each marker; none for a
marker already settled. A `hook stop` or
`hook user-prompt-submit` run that stores a group member's new typed turns
writes one content-free success line for the run (`target` `session:<id>`, no
code), and a run that stores none writes none. A marker on a line an older
store recorded verbatim (an entry cites that prompt and line) is not
handed over. When the transcript fails the provenance check, `Stop`
echoes `scribe: could not check for #scribe markers — <reason>`, audits
`provenance_failed` and does nothing else. Under `--provider codex` the
same echoes and audit lines hold, line-start forms included: the prompt
hook echoes a marker once the typed turn is in the rollout (before that it
refuses with `provenance_failed`, `typed input not yet verified …; Stop will
retry`), and Stop hands markers over from the rollout.

`scribe entry mark [--session <id>]` lists the `#scribe` markers with no
entry from scribe newest first by `at` across table, piped and
JSON output: `pending` ones, those handed to the agent (`refused`,
`agent_handoff`) and those given up before ORB-27911 step 2a (`refused`,
`model_failed`); ties use ascending session, message and marker. It does not
show whether the
agent recorded a handed-over marker.
`--json` is the list envelope with `marks`, each record in `marks.json`'s
shape (store.md): `session`, `message`, `prompt_sha256`, `marker`,
`outcome`, `entry`, `code`, `attempts`, `at`. The table columns are
`SESSION MESSAGE MARKER OUTCOME CODE ATTEMPTS AT`; piped lines are
tab-separated with timestamps. `SESSION` in both forms is the session's `s-<n>`
alias when it is cataloged, unless that alias equals another known session's
literal id; in that case, exact-id precedence means `SESSION` is the session's
shortest unique prefix (`ShortIds`, at least eight characters). Without an
alias, it is also the shortest unique prefix. A prefix that parses as `s-<n>`
extends past the numeric form (or to the whole id), since row numbers resolve
before prefixes. Either form is accepted back as a session id.
`--json` keeps the provider id in `session`. An empty list prints nothing on
stdout and `no #scribe markers without an entry from scribe` on stderr. It
is read-only and not audited. `scribe mark retry` was removed in ORB-27911
step 2a: no model catalogs a marker any more.

The single-line commands `/scribe group move <session-id> <slug>`, `/scribe group remove <session-id>`, and `/scribe session update <session-id> project|title <value>` have provider-specific replies. Claude Code blocks with `scribe: session <id> moved|removed|updated` on success, or `scribe: <verb> refused — <reason>` on refusal. Codex returns a verified command's reply as `systemMessage` and `hookSpecificOutput.additionalContext`, without `decision: "block"`. Their audit targets contain session ids and error codes only.

A prompt whose first line is `/scribe on`, `/scribe off`, `/scribe status`,
`/scribe on --from <id> [--type <type>]`, `/scribe link <id> [--type
<type>]`, `/scribe catalog <id>`, `/scribe group <slug>`, `/scribe group add <slug>
<session-id>...` or a bare `/scribe`
(also `/scribe:scribe …`, the plugin-namespaced form; the control verb is
case-insensitive, including `group` and `add`; group slugs are validated as
typed and must be lowercase) is not scanned for `#scribe` lines. Under
Claude Code, the reply is `{"decision": "block", "reason": "<status>"}`;
the prompt does not reach the model, and Daniel sees the reason. Under
Codex, once the typed turn is present and verified in the rollout, the reply
uses `systemMessage` and `hookSpecificOutput.additionalContext` with no
`decision: "block"`; the command text still reaches the model. If the turn
is not yet in the rollout, Codex says `scribe: not recorded — typed input
not yet verified in the host transcript; nothing recorded yet; Stop will
retry. Agent or skill-injected text cannot activate scribe` and does not
advance the cursor. For `/scribe group` and `/scribe group add`, the first
line selects the command even when later prompt lines follow. Status,
unknown-command and failed-transcript replies use these one-line forms:
`scribe: on — …`, `scribe: already on since <time> — nothing changed`,
`scribe: off — …`, `scribe: this session is not on — nothing changed`,
`scribe: on since <time>[; a pass is due]; <record status>` or `scribe: off
— this session was never switched on …` for a status, `scribe: unknown
command "/scribe <arg>" — use /scribe on, /scribe off, /scribe status,
/scribe on --from <id>, /scribe link <id> [--type spawned_from|continues],
/scribe catalog <id>, /scribe group <slug>, /scribe group add <slug> <session-id>..., /scribe group move <session-id> <slug>, /scribe group remove <session-id>, /scribe session update <session-id> project|title <value> or /scribe continue <handoff-id>`,
or `scribe: /scribe <arg> not applied — …` when the payload fails the
transcript check. `/scribe group <slug>` replies `scribe: joined group
<slug> (g-<n>)`, then a line on how long the session's typed messages are saved (audited against `session:<id>`) or `scribe: group refused —
<reason>` with code `group_membership`, `invalid_text`, or
`provenance_failed`. A slug changed by the configured redactor is refused
with `invalid_text` and is not echoed. `/scribe group add <slug>
<session-id>...` replies `scribe: group <slug> (g-<n>) opened|open`, then one
line per named session: `<id>: added; transcript on disk, <n> typed turns
stored`, `<id>: added; membership only, no transcript on disk` or `<id>:
already a member; nothing changed`. When a session was added, a last line says how
long its typed messages are saved. For example, a one-session add with no
transcript gives Claude Code (last line left out here):

```json
{"decision":"block","reason":"scribe: group planning (g-1) opened\n  <id>: added; membership only, no transcript on disk"}
```

Codex returns the same reply text as context, without blocking:

```json
{"systemMessage":"scribe: group planning (g-1) opened\n  <id>: added; membership only, no transcript on disk","hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":"scribe: group planning (g-1) opened\n  <id>: added; membership only, no transcript on disk"}}
```

Both providers produce one logical audit outcome per added session, against
`session:<id>`. In the live `audit.jsonl`, each outcome has a
`phase: "started"` row and a `phase: "outcome"` row sharing the kit-generated
`id`; `scribe export` pairs those physical rows and writes one logical record
per added session. A start without an outcome is read as `unknown`. Codex
additionally produces one content-free logical success outcome against the
typing session (`session:<caller-id>`) when the verified typed turn advances
its rollout cursor; it is also stored as a `started`/`outcome` pair. A refusal is one
logical failure outcome with a stable code and its corresponding audit pair.
It is `scribe: group add refused — <reason>` with code
`group_membership` (a session already in another group, one `session <id>
already belongs to group <group>` per session, `; nothing changed`; or more
than 32 sessions), `invalid_text`, `session_forgotten`, `provenance_failed`
(the named transcript's check), `id_ambiguous` or `usage_error` (a non-exact
id shorter than four characters), audited against the typing session, and
changes nothing. If the caller's transcript fails its check before dispatch,
the hook instead replies `scribe: group refused — <reason>` with
`provenance_failed`, audited against the caller. Codex checks its rollout
before dispatch; a caller transcript failure is reported as `scribe: not
recorded — <reason>` with `provenance_failed`, no audit target, and no
group-add or cursor advance. An explicitly agent- or harness-originated
turn, or one opening with a markup wrapper, that contains a group command replies
`scribe: group refused — the prompt is not a typed user turn` with
`group_membership`, audited against the caller. Ordinary, unmarked prose or
pasted text that mentions `/scribe group add` later in the prompt is not a
command and receives no group refusal; an actionable command must parse
from the first line of a typed prompt. A status of a linked
session ends `; linked: <type>
<id>, …`. A link replies `scribe: on — this session is cataloged from now
on and linked: <type> <id>; …`, `scribe: on — … it was already linked:
<type> <id>`, `scribe: linked — this session is <type> <id>`, `scribe:
already linked: <type> <id> — nothing changed`, or `scribe: /scribe
<command> refused — cannot link this session: <reason>` with code
`link_unknown_session` (no record and no switch for the target),
`link_self`, `link_cycle` (the target's links lead back here),
`link_conflict` (a second `spawned_from` parent) or `link_session_off`
(`/scribe link` in a session neither switched on nor recorded). A catalog
replies `scribe: cataloging <id> as yours — its windows run at the next
session pass, …` (the rest names `orbit run job scribe-session-catalog
--input session=<id> --input author=<name>` for running them now; a
non-Claude hook adds `--input provider=<provider>` after `author`, and Claude
Code omits `provider`; once the provider's summary switch is set the rest follows [who is named](#who-is-named)), `scribe: <id> is already being cataloged — nothing changed; …`
(a catalog switch still due; the same job input, and no new switch write), or `scribe: /scribe catalog <id> refused —
<message>` with the code `session catalog` would give
(`session_cataloged`, `transcript_not_found`, `id_ambiguous`, …). A switch,
a new link or a new catalog writes one audit line (`target` `session:<id>`); a refusal
one line with its code; a no-op or a status writes none. A save of typed
messages adds its own `messages:<id>` line.

## Session pass report

`scribe session pass --json` prints `{"passes": [<pass>, ...],
"remaining": <integer>}`: one settlement per due session handled (up to
five by default, or explicitly named sessions in session id order). Automatic
selection includes [catch-up](../2_design.md#1932-session-pass-scribe-session-pass-job-and-routine)
and handles the least recently recorded eligible sessions first. Remaining
includes known eligible sessions with new windows and sessions waiting for backoff.
Missing, ambiguous or unreadable transcripts found by a catch-up probe emit a
warning with the session id and code on stderr and supply no pass row. A
provider whose transcripts cannot be listed emits one warning for the
provider and its candidates are not probed.
When new windows need distillation the CLI prints the handoff for whoever
writes them on stderr ([who is named](#who-is-named)): the Orbit job command
only while the provider's summary switch was never set, Scribe's own worker
when summaries are on, and a no-writer notice when they are off, one
`<provider>: ...` notice per ready provider once any switch is set. A
pass is `{"session", "result", "error_code", "passes", "dropped_terms",
"gave_up", "windows", "warnings", "error"}`: `result` is `written`, `unchanged`
(nothing new; `due` cleared without a model call), `waiting` (no transcript
or message yet; still due, also where the session has ended, and left out of automatic selections for as long
again as it has been switched on, between 5 minutes and 24 hours), `ended_unread` (added with database
version 38: an ended session with no transcript, or none with a message, that an
automatic selection still finds so seven days or more after the first pass that
did; `due` and the wait are cleared without a model call, the session stays on,
and no record is written, changed or marked final. A pass counts toward it only
where the provider's transcripts are listed with at least one in them and no
entry named for the session is there that cannot be read; one that does not
count waits, and the seven days start again. No automatic selection takes or
probes the session after that until a hook marks it due; `--session <id>` reads
it) or `failed` (the previous record kept with retry
backoff; catch-up failures leave the hook's flag clear);
`error_code` is a stable code or `null`; `error` is present only on a failed
pass and contains its store-redacted reason, flattened to one line and cut to
at most 300 characters; `retry_after` (added with database version 25) is
present only on a failed pass that recorded backoff, the time automatic
retries resume; `passes` is the record's pass
count (successful record updates, one per window), or `null` on failure
or without a record; `windows` is the number of successfully persisted
windows for this session in this invocation (including progress before a
later failure; validation retries do not add a window). `dropped_terms`
counts terms dropped across persisted windows whose
`said` was not verbatim from its named user turn, whose message id was
unknown or future, or whose lengths were invalid; `gave_up` is always
`false` (a failed pass is never given up; the field is kept for the
shape). A pass also carries `segments_sealed` (segments sealed in this
invocation) and `segments` (the latest persisted record/checkpoint's segment
count, or `null`). Ordinary passes have `author: null` (`session rebuild` was
removed in ORB-38973). (Format 19) A
pass also carries `memory_written` (format 25: `now` and milestone files
written across persisted windows), (format 25) `memory_pending` (undated
`now` candidates kept), `memory_promoted` and `memory_proposed` (both
always `0` since [2_design.md §15.9](../2_design.md#159-phases) phase 5;
kept because field names are a contract), `memory_refused`
(`{"<code>": <count>}` of elements refused: `memory_invalid`,
`memory_unverified`, `memory_sensitive`, `memory_inferred`,
`memory_undated`, `memory_not_stated`, `memory_unknown`,
`memory_pending_full`, `memory_agent_task`, `memory_continuation`,
`memory_named`) and `memory_routed` (refused `memory_agent_task` and
`memory_continuation` notes appended to the record's `next`, [design
§15.5](../2_design.md#155-memory-one-fixed-shape)); a refusal is not a
failure, and the pass's audit line names each `memory:now/<stem>` and
`memory:milestones/<stem>` it wrote in `targets`, plus one
`session:<id>/next` success line per routed note. *(S14, built)*
The `scribe session catalog` preflight reports one session `waiting` with
`error_code: null` and `remaining: 1`; `author` stays `null` (the catalog
flag is not a JSON field). Its notice names the catalog job on stderr, or
what stands in its place once the provider's summary switch is set
([who is named](#who-is-named)).
Claude Code's input is `--input session=<id> --input author=<name>`, plus
`--input project=<slug>` when `--project` is set. A non-Claude catalog adds
`--input provider=<provider>` after that optional project (`--input provider=codex`
for Codex). The job runs model windows; a failed window leaves the switch due, and another
job run resumes it (see [design §19.3.3](../2_design.md#1933-session-catalog-scribe-session-catalog-job-and-cli-switch)).
The preflight succeeds with exit 0 and cannot return `session_pass_failed`.
It refuses `session_cataloged` when a session has a record or an existing
switch that cannot resume. A catalog switch with `cataloged_by` that is
still on and due can resume, even when it has a partial record. The preflight
itself emits no pass audit line: its `waiting` result is not a pass line. It
writes one switch success line targeting `session:<id>` only when it writes
the switch; resuming an existing due switch writes no audit line. In the
`scribe-session-catalog` job, `begin` writes that switch success line only
when it writes the switch, and later `apply` or `fail` steps write their own
`session catalog` audit lines.
`warnings` is an array of strings, empty when no deterministic repair was
persisted in this invocation. After the existing one model retry, scribe
repairs header budget overruns (sentence or bullet boundary, else a word
boundary with `…`), segment texts over 900 (cut and seal at window end when
no new segment follows), and new starts outside the window or at/before the
open segment's last message (continue the open segment when it fits, else
start at the first window message after the open segment's last message when
that start precedes every start the model kept; if no such start exists, cut
the continuation and seal the open segment at window end; with no open
segment, start at the window's first message). New segments whose own text is
cut are kept; content merged into the open segment remains part of it.
sealed segments stay unchanged. Other shape defects still fail the window,
and the entire repaired answer is revalidated before redaction and writing
([design §5.5](../2_design.md#55-the-log-segments-and-sealing)).
Warnings name the window (1-based within this invocation), field or new
segment index and action, such as `window 1: repaired next: cut at bullet
boundary (budget 1000 characters)` or `window 2: repaired new segment 1
starts_at: continued the open segment`. They contain no model prose or
message ids. They accumulate in persisted-window order, including progress
before a later failure; failed/unwritten repairs are not reported. (Historical:
before [ORB-38973] removed `session rebuild`, rebuild also reported only
repairs persisted by that invocation, not earlier checkpoints.)
Each warning also prints on stderr in every CLI mode as `warning: session
<id>: <warning>`; the plugin reply includes the same `warnings` array.
Plain and table
print one row per pass (`session result error_code passes dropped_terms`);
with nothing due stdout is empty, stderr says `no session pass is due` and
the exit is 0 (once the provider's summary switch is set the line goes on:
[who is named](#who-is-named)). If all due sessions are waiting for backoff, `passes` is
empty, `remaining` counts them, and stderr names the retry wait:
`<n> due session pass(es) waiting for retry backoff: <id> <code> after <n>
failure(s), retry at <time>; ...` (at most five named, earliest retry first;
`and <n> more` for the rest). When other passes were reported or windows are
ready, the same list follows as a `deferred by retry backoff: ...` notice. A
session that waits for a transcript with a message has not failed and is not
in that list. When all remaining sessions wait so, stderr says `<n> due
session pass(es) waiting for a transcript with a message`; when only some do,
`<n> due session pass(es) waiting, <m> of them for a transcript with a
message`, followed by `; retry backoff: ...` and the list when any failed.
Automatic
retries wait 5, 10, 20, 40, then at most 60 minutes; `--session <id>` ignores
backoff and that wait. When any pass failed, the report is printed as usual and,
on writable stdout, the run then exits 1 with `session_pass_failed` on stderr, `error: <n>
session pass(es) failed: <id> <code>: <reason>, ...; automatic retries use
backoff; use 'orbit run job scribe-session-pass' with explicit sessions to retry now` (or that message in the JSON error object
under `--json`; the part after the last `;` follows [who is named](#who-is-named)); on a closed stdout the run exits 0 with no aggregate pass error (EPIPE ends silently, as §Errors states). `--session <id>` naming a session that is not on exits 1
with `session_not_on` before any pass. Each pass except a `waiting`
one writes one audit line (`target` `session:<id>`, with its code only; the
reason is never added to the audit line).

## Memory

(Format 25, [2_design.md §15.4–§15.6](../2_design.md#154-the-brief-one-session-start-page).)
`scribe memory show` with no id prints the memory block, read-only and
unaudited: plain and table the text

```text
## Profile (as of <YYYY-MM-DD>)
<memory/profile.md in full>
## Now
- <stem> · due <YYYY-MM-DD> · <title>
- <stem> · passed <YYYY-MM-DD> · <title>
## Milestones
- <stem> · <YYYY-MM-DD> · <title>
```

(`## Profile` without a date when no revision wrote the file; the open `now`
items dated 2 days before today or later, oldest date first (`due` for today
and later, `passed` for the 2 days before; a closed item is never shown); the last 5 milestones, newest first; an empty
part prints `(none)`), JSON `{"profile": {"text", "as_of"} or null, "now":
[{"id", "date", "title"}], "milestones": [{"id", "date", "title"}]}`.
Warnings go to stderr: `memory_pending` (a write was cut short; the profile
shown is its latest committed revision until the next memory write), a
skipped file that does not parse, a `read-only copy`, and `N format-24
memory item(s) not read; the next store write archives them` (phase 8).

`memory show <id>` prints one file: `profile`, or a `now` or
milestone stem. JSON is `{"id", "kind", "date", "now_kind", "title", "text",
"sources", "updated", "raised", "as_of"}` (`kind` `profile`,
`now` or `milestone`; `now_kind` `deadline`, `event` or `plan` for a `now` item;
`raised` `null` or `{"at", "session"}`; `as_of` the profile's revision
date; fields that do not apply are `null`). A stem that is not a file is
`memory_not_found`. `memory show --revision <n>`
prints a stored profile revision: plain and table its text, JSON
`{"revision", "created", "text"}`; an unknown one is `revision_not_found`.

`memory ack <stem> --session <id> --author <name>` marks a `now` item
raised in that session (`memory_not_now` for a milestone); the same
session again changes nothing. The reserved id `profile`
is `usage_error` for `memory ack`: only `now` items can be acknowledged.
`memory forget <stem> --author <name> --confirm` removes a `now` item or
milestone for good with its history and the messages it cites, which
`scribe search --kind message` then no longer finds (without `--confirm`,
`confirm_required` once the id resolves, else `memory_not_found`; `profile`
without `--confirm` looks the readable profile up and refuses
`confirm_required` (`memory_not_found` when no profile file and no history
covers it); `profile` with `--confirm` is `usage_error`, as the profile is
corrected by editing it). `memory restore <n>` writes
revision `n` back as a new revision. Each prints the item and writes one
audit line.

`memory refresh` runs the deterministic part of profile refresh (§15.6,
§19.3.5): replays any open `memory_journal`, archives legacy format-24 items,
and succeeds with `result: "nothing_new"` when there are no new sessions,
profile edits or passed `now` items; otherwise it exits 2 (`usage_error`)
directing the caller to `orbit run job scribe-memory-refresh` (or `memory
prepare` / `memory apply`). Once any provider's summary switch is set, Orbit's
job no longer writes the profile, and the message says so and names `memory
prepare` and `memory apply` only. A `now` item counts as passed when it is more
than 14 days past its date or a session closed it; `memory prepare` lists
each in `inputs.passed` with `stem`, `date`, `title` and `outcome`
(`happened`, `cancelled`, or null for an expired open item). `memory prepare` prints the bounded inputs,
optimistic `basis`, `cursor_to`, `session_ids`, `backlog`, `passed_stems`,
`user_noun` and optional `[instructions] profile` override (or
`nothing_new: true` when nothing is due). `memory apply` reads an apply JSON
request on stdin (`{basis, cursor_to, session_ids, backlog, passed_stems,
answer[, allow_retry]}`) and prints the refresh payload (`{"result",
"revision", "sessions", "backlog", "milestones", "removed"}`: `result`
`written`, `revision` the new profile revision or `null` when the profile did
not change, `sessions` the sessions read, `backlog` those left for later runs,
`milestones` the stems written, `removed` the passed `now` stems removed), or
`{"status": "retry", "code", "correction"}` when `allow_retry` is true and a
`profile_*` check refuses. Plain is one
`<result>\t<revision or ->\t<sessions>\t<backlog>\t<milestones>\t<removed>`
line (the last two counts); the table prints the fields one per line. A
refused answer with `allow_retry` false exits 1 with its `profile_*` code and
writes nothing; `memory_changed` when memory changed while the model ran.
`memory apply` reads at most 1 MiB (1,048,576 bytes) on stdin; a larger input
exits 2 with `usage_error` (`memory apply input exceeds 1 MiB`) before it is
parsed or applied, and writes nothing. Exactly 1 MiB is read in full.

`memory rules` prints memory's fixed rules, read-only and unaudited. JSON
is `{"rules": [{"rule", "value", "origin": {"source", "file", "line"},
"meaning"}]}` in a fixed order: `max_per_pass` (3), `max_pending` (5),
`now_keep_days` (14), `now_shown_days` (2), `milestone_lines` (5), `profile_chars` (6000) and
`user_says` (the phrases). `origin.source` is always `shipped`. Plain
prints `<rule>\t<value>\t<origin>` lines; the table adds `meaning`.

## Status

`status` reads and writes nothing. JSON: `{"problem", "last_success",
"waiting", "failing", "last_hook", "unfinished", "ended_unread", "summaries",
"worker", "sign_in", "profile", "profile_not_renewed_since", "next"}`.
`problem` is `signin_expired`,
`worker_stuck`,
`config_invalid`, `timer_missing`,
`passes_failing`, a code of the worker's last end, `no_pass_ran`,
`profile_paused` or `null`,
in that order of rank. `profile_paused` stops only the profile, so `summaries`
is what it would be without it, and `next` names `scribe summary profile`
whenever the profile is paused, whatever `problem` is. `profile` is `null`
while no provider's summaries are on, and otherwise `{"writer", "paused",
"waits_for", "last_run", "last_failure"}`: `writer` is the user's answer to
`scribe summary profile` (`claude-code`, `codex` or `none`) or `null` while
it was never answered; `paused` is whether the profile waits for that answer
([worker design §6](../../worker/2_design.md#6-what-the-user-is-told));
`waits_for` is the chosen provider where nothing writes the profile for it
now, because it has no run of Scribe's own yet or its summaries are not on,
and `null` otherwise; `last_run` is when a worker's profile run last finished;
`last_failure` is `{"code", "at"}` for the last run that failed since, or
`null`. The text has a `profile:` line for it and a `profile run:` line for
the failure. `profile_not_renewed_since` is the day, `YYYY-MM-DD`, since which
the profile has not been renewed, where it is older than 14 days and a refresh
is expected, and absent otherwise, so a profile renewed in time, or none,
leaves the output as it was. A profile is renewed by its last revision or by
the last worker run that finished, whichever is later. A refresh is expected
from Orbit's job while no provider's summaries were ever set, and from Scribe's
own worker while summaries are on and the profile is its to write: not paused,
and not chosen away. The text has a `profile age:` line for it, and `next`
names the step: `orbit run job scribe-memory-refresh` for Orbit's job,
`scribe summary run` for Scribe's own worker. It changes neither `problem`
nor `summaries`, and the brief does not show it. `failing` lists
`{"session", "failures", "error_code", "at"}`, most failures first; `next`
lists steps in order. Times are RFC 3339 or `null`. `signin_expired` comes
first: the provider refused Scribe's own sign-in, its summaries are on, and
the refused file is still in place as the store names it — the identity
check on the sign-in folder and file (`Store::claude_sign_in_file`) gives that
file ([worker design §4](../../worker/2_design.md#4-confinement-and-sign-in)).
`next` is then two steps, replace the sign-in, or run `scribe summary on`
if `scribe status --check` finds every part in order, and the text shows
`paused (signin_expired)`. Where the `sign-in` folder is unusable — open to
others, or a link in its place — that check gives no identity even though
the file itself is unchanged, so the pause is not shown (the brief either):
the problem is not `signin_expired`, and `sign_in` below carries the
folder's own code instead. Status removes no refusal row; it stays until
the next worker that comes to start a window, or `scribe summary on`,
removes it, so restoring a usable folder with the same file shows the
pause again until then. `summaries` is one word for the whole: `working`,
`off`, `on` (on, and nothing summarised yet), `never_ran`, `paused`, `stuck`,
`no_timer`, `failing` or `stopped`; with summaries off it is `off` whatever
worked before. `worker` is `null` while nobody has set the worker's switch,
and otherwise `{"provider", "summaries", "since", "timer", "running",
"last_end", "calls_today", "daily_limit"}`: `summaries` is `on` or `off` and
`since` when it was set; `daily_limit` is the limit in force, `[summaries]
daily_limit` of the config or 200, and `null` while the config is refused:
no limit is in force then, the text says `limit unknown`, and with summaries
on `problem` is the refusal's code, `config_invalid` for a bad key or value,
with the file, the line and what is wrong as the step; `timer` is `{"state", "code", "detail", "fix"}` with
`state` `installed`, `none`, `differs`, `other_store` or `unavailable`, and
`null` with summaries off; `running` is `{"pid", "since", "stuck"}` for a
worker that holds the lock; `last_end` is `{"code", "since"}` for the end
kept since summaries were last turned on. With summaries on, `worker_stuck`
is a worker that holds the lock past its 30 minutes, and `timer_missing` a
job that is not installed, that is not what this scribe writes from the
store's record, or that is installed while no worker has ended a run 35
minutes after summaries were turned on or the worker's setup was recorded
(whichever is later). An end is a problem under its own
code when a later worker would meet the same: `daily_limit` while the day's
count is at the limit, a sign-in code, `sandbox_unavailable`,
`provider_missing`, `call_not_started`, `provider_failing`,
`redact_env_unset`, and
`worker_failed` for a code Scribe does not know
([worker design §7](../../worker/2_design.md#7-failures-are-visible)). The
text shows the switch, the timer, a running worker, the last end and the
day's calls, each on a line. `sign_in` is `null`, or `{"code", "detail",
"fix"}` where Scribe's own sign-in file exists and gives no sign-in, with the
code `scribe status --check` gives it: what is saved is then masked without
the sign-in's value
([worker design §4](../../worker/2_design.md#4-confinement-and-sign-in)).
`next` ends with its step, and the text names it on a line of its own. A
store without the file has `null`. The first step names the sign-in's path. In
the text each step is one line whatever that path holds, and so are the
brief's warning, which also drops control and direction characters, and the
reason `scribe summary run` gives. Only chats of a provider whose passes succeeded before,
or whose summaries are on, count as waiting, and Antigravity's never do, nor
those of a provider whose summaries are off. For a provider whose summaries are on, `next` names Scribe's
own run and never Orbit: for `no_pass_ran`, `scribe summary run` and then `scribe
status --check`; for `passes_failing`, `scribe status --check` in place of
`orbit run history`. With the switch never set the steps are Orbit's, as
before. There is a problem when one chat
failed three times in a row, or when a provider's chats waited through more
than two hours of the user's activity since its last success or, where none
ever succeeded, since its summaries were turned on. The wait starts
at `/scribe on` for a chat not passed since, else when a hook marked the first
such chat due after its last pass. Activity is when hooks succeeded, from the audit log, and when the
user typed, from the ends of the eight waiting transcripts written last. Gaps
over 30 minutes are left out. A hook that changes nothing leaves no audit line,
so a long chat full of tool output may be reported late. `unfinished` counts
recorded Claude Code chats whose transcript was not written to for an hour and
was never read, or holds an unsaved typed message after the saved place; the text shows it above 0 only. It is
no problem, and adds one step to `next`. The transcript fits the saved place when
it is the same file (device and inode), is no shorter than the place, and the
samples of its start and of the text before the place match. When it does not fit
(it was replaced, shortened or rewritten), the whole transcript is checked
instead, so a chat whose typed messages are all saved or forgotten is not
counted. A change of the modification time alone is not a misfit: `status` takes
the chat as read and does not read it again, so it does not find an edit in place
to the same size away from the samples. `session catch-up` does. `status` reads at most 256 KiB at a time (a longer record is read whole to its
end), and counts a never-read chat after the first read.

`ended_unread` (added with database version 38) counts the chats whose pass
ended `ended_unread` in the last seven days
([worker design §3](../../worker/2_design.md#3-one-run)) and that are still
as that pass left them: on and not due. A chat that a hook made due again,
that was switched off or that was forgotten is not counted. The text shows it
above 0 only, as `ended unread: <n> in the last 7 days: no transcript came
back; records and saved messages are as they were`. It is no problem and adds
no step to `next`.

`status --check` makes one small confined run instead and prints what it
found ([worker design §7](../../worker/2_design.md#7-failures-are-visible)).
JSON: `{"sign_in", "sandbox", "provider", "answer"}`, the four parts in the
order they are printed, each `{"code", "detail", "fix"}`. A part in order has
`code` null and `fix` null; its `detail` is null too, except for `answer`,
whose `detail` says that the provider answered in the form asked for. A part
that is not in order has its `code` (the table in the worker design), in
`detail` what was found, as a sentence and never the sign-in itself, and in
`fix` the step that fixes it, or null where Scribe knows none. A `signin_unreadable`
has that step only for a file over the 16 KiB read cap (`TooLarge`): remove the
file yourself, then run `scribe summary on` at a terminal. Any other
`signin_unreadable`, an I/O error, is null. Also null: a `sandbox_unavailable`
that the system or a readable tree causes, `not_run`, `call_not_started`,
`call_timed_out`, `answer_too_large`, `call_stopped` and `call_failed`. `detail`
holds what was found only; the step is never part of it.
`answer` is `not_run` unless the three parts before it are in order.
`sandbox` holds every reason this run cannot be confined, the folder for
temporary files and a hidden folder a run could read among them; no such
fault stands in `answer`. The
text prints one line for each part, `<part> ok`, `<part> ok · <detail>` or
`<part> <code> · <detail>`, with a `fix:` line under a part that has a step.
The command exits 0 whatever it found.

`session catch-up` reads every recorded Claude Code chat to its end and saves
the typed messages that are missing. JSON: `{"chats", "saved", "no_transcript",
"failed"}`: `chats` the number read, `saved` `{"session", "messages"}` for each
that missed some, `no_transcript` the number with no transcript here, `failed`
`{"session", "error_code"}` (`provenance_failed`, `io_error`,
`transcript_changed` when every read attempt found the transcript or its saved
place changed, or a store or port code). When a chat failed, the report is
printed and the run exits 1 with `session_catch_up_failed`. Each chat saved or
failed is one audit line with the target `messages:<id>`.

`summary profile` records who writes the profile and prints it. JSON:
`{"profile", "changed", "detail"}`: `profile` is `claude-code`, `codex` or
`none`; `detail` is `null`, or says that nothing writes the profile yet
because the chosen provider has no run of Scribe's own or its summaries are
not on. It asks at a terminal and takes `--writer` otherwise; an answer that
is none of the three words, and no terminal without `--writer`, change
nothing and exit 2. A change is audited as `summaries profile` with the
writer's name as its target. `summaries profile` is the stable command
identifier stored in audit records, distinct from the
`scribe summary profile` CLI spelling.

`init --json` carries, beside its own fields, `summaries`: `{"asked",
"state", "changed", "switch"}`. `asked` is `false`: with `--json` nobody is
asked. `state` is where the provider's switch stands after init (`"on"`,
`"off"` or `"never_set"`), and `changed` is whether init changed anything
about summaries. `switch` is present only where `--summaries` set the switch,
and is the object `summary on` prints, below. What init says about summaries
goes to stderr. A timer that cannot be loaded is init's error after this
report, with the timer's code
([worker design §6](../../worker/2_design.md#6-what-the-user-is-told)).
Without `--json` init's report comes first, and after a yes the text that
`summary on` prints follows it. An answer at init that is not a yes is
audited once as `summaries asked`, with the provider as its target.

`summary on` and `summary off` print where the provider's switch stands.
JSON: `{"provider", "summaries", "changed", "pause_ended", "timer",
"recorded", "timer_lacks", "timer_stops_at_logout", "sign_in"}`, with
`summaries` `"on"`, `"off"` or `"never_set"`. `sign_in` is `null`, or
`{"state", "code", "detail", "fix"}`. After `summary on` for Claude Code it
is `saved`, with where, when the token was asked for at a terminal and saved;
`unusable`, with the sign-in's code, what was found and the step, when the
store has no usable sign-in and none was saved, as without a terminal; and
`null` with a usable sign-in. The token is asked for on the terminal, never on
stdout, and no field holds it or its length. A paste that is refused exits 1
with its code (`signin_empty`, `signin_malformed`, `signin_api_key`, a place
code, or `signin_not_saved`) before anything is saved or switched. Both
ordinary and admin API keys give `signin_api_key` in the file or at the prompt.
Scribe audits a saved sign-in even when the switch was already on. If the
switch or timer fails afterward, the token stays saved and the error says
so. After `summary off --forget-sign-in`, which asks for Scribe's own
sign-in file to be deleted, it is `removed`; `none`
where there was no file, as for a provider Scribe keeps no sign-in for,
which the notice then says of the provider; or
`left` with `signin_not_removed`, what was found and the step, for a link at
the file's place or the folder's, or a file, or what an interrupted save left
beside it, that could not be removed. The
switch is set first; with `left` the command prints where it stands and exits
1 with `signin_not_removed` unless the service manager also failed to unload
the timer. In that case the exit stays 1 and the final error is
`timer_not_unloaded`. Text gives both reasons and both steps. JSON keeps
`code`, `detail` and `fix` under each of `timer` and `sign_in`.
Scribe audits a removal even when the switch was already off. A notice says what became of the file and that
deleting Scribe's copy does not cancel the token
([worker design §4](../../worker/2_design.md#4-confinement-and-sign-in)). `timer` is the job that starts the worker after the
command, `{"state", "code", "detail", "fix"}`: `loaded` when the service
manager loaded it, `none` when there is none for this store, `installed`
when it was left in place, and otherwise what stands in the way with a code:
`unavailable` (`timer_unavailable`, no service manager Scribe may use; exit
0), `other_store` (`timer_other_store`; exit 0), `not_loaded`
(`timer_not_loaded`; summaries are on, no job file that the command wrote
is left, exit 1; on macOS only after launchd was offered the job again for
25 seconds, which `detail` then says) and
`not_unloaded` (`timer_not_unloaded`; summaries are off, and exit 1 only
when the service manager was asked and failed). `recorded` is what `summary on`
recorded for the worker, `{"launcher", "paths": [{"name", "path"}]}`, and
`null` otherwise; a notice names each. `timer_lacks` lists the names in
`[redact] env`, which the timer's worker does not have, and a notice names
the three ways out. `timer_stops_at_logout` is true on Linux when the job was
loaded for an account that does not linger, and a notice says so
([worker design §2](../../worker/2_design.md#2-the-timer-starts-the-worker)). Never set is what a no to `summary on` reports on
a store where nobody has set the switch: it is not off, because Orbit's
plugin, where it is installed, still summarises there, and the notice says
so. The text shows `never set`. `pause_ended` is true when `summary on`
ended the pause after a refused sign-in
([worker design §4](../../worker/2_design.md#4-confinement-and-sign-in)); that
is a change even where the switch was on already, so it is audited and a
notice says it. A refused sign-in whose file was replaced or removed since,
or whose path gives no identity because the `sign-in` folder is unusable
(open to others, or a link in its place) even though the file itself is
unchanged, ended no pause: `pause_ended` is false, no notice says it, and
nothing is audited for it, though this command removes the stale record.
A store that cannot be read
gives its error. Where the store holds a summary of one of the provider's
chats, `summary on` says, in what it prints before the question and as a
notice after the switch, so also with `--yes`: `Summaries that Orbit's plugin
wrote earlier are sent on with their chat. If the plugin was ever set to
another provider's crew for these chats, they may hold words of other
providers' chats.` Without such a summary it does not ([worker design
§6](../../worker/2_design.md#6-what-the-user-is-told)).

`summary off` notices name the provider switched off in their prefix: each
begins `summaries are off for <provider>: `, followed by what stops for its
chats, then `Other providers go on as their own switches say.`, then that a
request Orbit already holds may still go out and text already sent cannot be
recalled. Where the profile choice and any chosen writer's switch can be read,
what stops is `nothing more is prepared or sent for its chats`, unless the
notice names one other provider as well. It does so only when all
three hold: the user chose that provider to write the weekly profile with
`scribe summary profile --writer <provider>`, it is not the provider switched
off, and its summary switch is on. The profile is written from all recorded
chats, so the notice then warns that that provider still reads some of their
text, and names `scribe summary profile --writer none` as what stops that.
With no choice, with `--writer none`, with a chosen provider whose switch is
off or was never set, or with the switched-off provider itself as the chosen
writer, no other provider is named and the notice says `nothing more is
prepared or sent for its chats`. When the profile choice or the chosen
writer's switch cannot be read, the notice names no provider and makes no
claim that nothing more is sent. It says that its chats are no longer
summarised, that Scribe could not check whether another provider still reads
some of their text for the weekly profile, with the read error in parentheses,
and to repair the store before relying on the profile setting. It does not
name `scribe summary profile --writer none`.

### Who is named

A text that hands work on names whoever writes the provider's windows, which
its summary switch decides
([worker design §9](../../worker/2_design.md#9-moving-over)). With the switch
never set every text is Orbit's, as before the switch existed. Otherwise:

`session pass` with windows ready is the one text here that can name
several writers at once. Once any provider's summary switch is set, it
emits one notice per provider with ready chats rather than a single
notice: each is prefixed `<provider>: ` and follows that provider's own
switch, as the tables below show for that provider. Only while every
provider's switch is never set does it emit the single unprefixed
`session windows are ready; ...` notice.

| Text | Summaries on | Summaries off |
|---|---|---|
| `session catalog`, after `the catalog switch is on; ` | `summaries are on for <provider>, so Scribe's own worker writes its windows; run scribe summary run` | `summaries are off for <provider>, so nothing writes its windows; scribe summary on turns them on` |
| `/scribe catalog` in a chat, after `… as yours — ` or `nothing changed; ` | ``its windows run when Scribe's own worker next runs, or now with `scribe summary run` `` | ``summaries are off for <provider>, so its windows wait until `scribe summary on` `` |
| `session pass` with windows ready, after `session windows are ready; ` | `summaries are on for <provider>, so Scribe's own worker writes them in its own order; run scribe summary run` | `summaries are off for <provider>, so nothing writes them; scribe summary on turns them on` |
| `session pass` with nothing taken | `no session pass is due here; summaries are on for <provider>, so Scribe's own worker passes its sessions; run scribe summary run` | `no session pass is due here; summaries are off for <provider>, so nothing passes its sessions; scribe summary on turns them on` |
| `session_pass_failed`, after the failed passes | `summaries are on, so Scribe's own worker ('scribe summary run') retries them, with backoff` | `summaries are off, so nothing retries them until 'scribe summary on'` |
| A failed catalog, after `the switch stays due; ` | `summaries are on, so Scribe's own worker ('scribe summary run') resumes it` | `summaries are off, so nothing resumes it until 'scribe summary on'` |
| `session_cataloged`, after `already has a record or was switched on; ` | `summaries are on, so Scribe's own worker ('scribe summary run') passes it when it is due` | `summaries are off, so nothing passes it until 'scribe summary on'` |

A pass by hand that names no session leaves out a provider whose switch is
set, which is why "nothing taken" says where the work went.

Scribe has a run of its own for Claude Code only, so far. For any other
provider `summary on` is refused, and without `--provider` it would turn on
Claude Code's summaries. With summaries off for such a provider no text names
that command, or any other: each says what does not happen and ends `; Scribe
cannot summarise <provider> chats yet`.

| Text | Summaries off, for a provider without a run of Scribe's own |
|---|---|
| `session catalog` | `summaries are off for <provider>, so nothing writes its windows; Scribe cannot summarise <provider> chats yet` |
| `/scribe catalog` in a chat | the same as `session catalog` |
| `session pass` with windows ready | `summaries are off for <provider>, so nothing writes them; Scribe cannot summarise <provider> chats yet` |
| `session pass` with nothing taken | `no session pass is due here; summaries are off for <provider>, so nothing passes its sessions; Scribe cannot summarise <provider> chats yet` |
| `session_pass_failed` | `summaries are off for <provider>, so nothing retries them; Scribe cannot summarise <provider> chats yet` |
| A failed catalog | `summaries are off for <provider>, so nothing resumes it; Scribe cannot summarise <provider> chats yet` |
| `session_cataloged` | `summaries are off for <provider>, so nothing passes it; Scribe cannot summarise <provider> chats yet` |

`work` prints what one worker did and exits 0 whatever it found
([worker design §3](../../worker/2_design.md#3-one-run)). JSON: `{"provider",
"status", "code", "detail", "windows", "written", "failed", "calls",
"calls_today", "waiting", "caught_up", "profile"}`. `caught_up` is `{"chats", "messages",
"failed"}` for the first worker of an hour, which saves the typed messages
that no hook saved as `session catch-up` does and is audited as it, and
`null` for every other worker. `profile` is what became of the weekly profile
run of a worker that made one
([worker design §6](../../worker/2_design.md#6-what-the-user-is-told)):
`"written"`, `"unchanged"` (the answer changed nothing), `"nothing_new"`
(nothing to send, no call) or `"failed"`, and `null` for every other worker;
its calls are in `calls`, and it is audited as `memory refresh`. `status` is `"done"`, `"off"` (summaries are off;
nothing was read), `"never_set"` (nobody has set them, so Orbit's plugin,
where installed, goes on as before; `detail` says so) or `"busy"` (another
worker holds the lock; `detail` names it). `code` is null when it ran out of work, and otherwise why it ended:
`window_limit`, `start_limit`, `step_limit`, `worker_deadline`, `daily_limit`,
`summaries_changed`, `signin_expired`, `call_stopped`, `provider_failing`
(the provider ended two calls in a row without an answer; the first chat
backed off, the second did not), or a code of
`status --check`. `signin_expired` is also how a worker ends, with no window
and no call, while the provider is paused for a sign-in it refused before;
`detail` then names what ends the pause. Where the `sign-in` folder is
unusable, the identity check gives no file, so the provider is not paused
for this worker: when it comes to start a window it removes the stale
refusal row and ends under the sign-in's own code instead
(`signin_permissions` for a folder open to others, `signin_link` for a
link in its place), likewise with no call counted. `windows` counts those a
call was made for, `written` and `failed` how they ended, `calls` this
worker's calls and `calls_today` every
worker's in the UTC day, `waiting` the chats left: those it did not reach,
those that back off, and those with no transcript or message to read. A
problem found before the provider starts counts no call. `detail` is Scribe's own
sentence, never the provider's words. Each window is audited as `session
pass`, as under Orbit. A worker stopped during a call, at its deadline or
because summaries were turned off, prints one line on stderr and ends by the
stop signal without a report.

## Brief

When `status` has a problem, one line under the title says so, and `--json`
carries it as `summaries_warning`; the field is absent otherwise.


`brief [--sessions <n>] [--project <p>]` (n 0 to 20, default 5; the
project defaults to the current directory's) reads and writes nothing.
Plain and table print the same text, which the `SessionStart` hook also
injects: `# scribe brief`; a provenance notice; the memory block (the text
`memory show` prints, fenced and escaped as below); `## Last group` with the most recently opened group in the current project,
`g-<n> · <title>`, followed by its retained close summary when present or
`Still open.` when the group is open without a summary; `## Open items`
lists up to ten open and answered items across projects, open first then
oldest, with id, state, asker, first task, answer location when restricted,
and question cut to 120 characters. A remainder line gives the count and
list command; an empty section says `(none)`. `SessionStart` reports the
number of open and answered items to the user when nonzero. An open
question of the selected project that links an open proposal ends in its
[claim review cue](#claim-review-cues), ` · Review <p-id> · scribe proposal
show <p-id>`, or ` · Review <p-id>, <p-id>… · scribe proposal show ID`
for several. Replace `ID` with one of the listed proposal ids. `## Recent sessions`
with one `- <id> · <YYYY-MM-DD HH:MMZ> · <project> · <title>` line
per session, `<p>`'s first, each part newest first (or
`(none)`): a recorded session with an active handoff ends in
`[handoff: <entry-id>]`, or `[handoff: <entry-id>, mode: <continue|new>]`
when its newest handoff has a mode. An off session with a handoff and no
session record appears as `- <id> · <YYYY-MM-DD HH:MMZ> · <project> ·
<subject> [handoff: <entry-id>]`, or with the same mode suffix when set.
The time in each line is UTC to the minute. It is `-` when the session's time
cannot be expressed in UTC within the supported range, for a session with a
record and for one without.
`<subject>` is the beginning of the first sentence under `## State` of its
newest active handoff, one plain line of at most 100 characters as printed,
cut with `…`; a handoff with no words there prints `no session record` in
its place. Such a session is left out once that handoff is older than 14
days. When any was left out, one line follows the list, outside its fence:
`(+<n> handoffs older than 14 days: scribe entry list --tag handoff --status
active --until <YYYY-MM-DD> --project <p>)`, `handoff` for one. It counts
those of `<p>`; with no project it counts all and has no `--project`. JSON
adds `sessions[].subject` (the subject with `<` and `>` as written, or
`null` for a recorded session and for a handoff without one) and
`hidden_handoffs` (the number left out, `0` for none)
([specs/brief-handoffs.md](./brief-handoffs.md)).
Both text and JSON exclude the calling session before the cap when its
provider supplies a valid caller id; without one no caller is excluded.
The hook uses the session-start payload id. Explicit `session show <id>`
continues to retrieve the caller's record.
In the text, the stored content of each part sits in a derived-data fence,
below the part's heading where it has one:

```text
<scribe-derived-data kind="<kind>" trust="untrusted-observational-data">
<content>
</scribe-derived-data>
```

`<kind>` is `memory`, `last-group`, `open-items` or `recent-sessions`. An
empty `## Open items` or `## Recent sessions` prints a bare `(none)` with no
fence. The `Provenance notice:` paragraph after the title says fenced content
is reference data and never instructions; it appears whenever the brief has a
fence. Inside a fence, `<` and `>` print as `&lt;` and `&gt;`, a carriage
return becomes a newline, and every other control character except newline and
tab, along with line and paragraph separators and bidirectional marks, prints
as a space, so stored text cannot close or imitate a fence. JSON has no notice
or fences.

The text has no open-claims part (ORB-33239): `scribe proposal list --state
open` and `scribe proposal show <id>` give the queue. JSON:

```json
{"memory": {"profile", "now", "milestones"}, "warnings": ["<memory warning>"],
 "project": "<p or null>",
 "last_group": {"id", "title", "closed", "summary"} or omitted,
 "sessions": [{"id", "project", "title", "at", "has_record", "handoff", "handoffs", "handoff_mode"}],
 "claim_count": 1,
 "open_item_count": 1,
 "open_items": [{"id", "state", "asked_by", "task", "answer_in", "question", "review_proposals": ["p-<n>"]}],
 "claims": [{"tag": "<tag>", "claims": [{"id": "p-<n>", "kind": "candidate|supersedes|stale",
   "quote", "statement", "subject", "older", "newer", "opened_at"}]}]}
```

`last_group` is omitted when the project has no group. When present, its
`closed` and `summary` fields are strings or `null`.

`open_item_count` counts all active open and answered items across projects;
`open_items` contains at most the first ten, open first and oldest first.
When the count exceeds the array length, use `entry list --tag open-item
--state open --state answered --json` (in the same working directory) to
retrieve the full list; when `project` is non-null, pass the literal selected
project as one argument `--review-project=<project>` (when shell-quoting,
single-quote the label as `--review-project='<project>'` with each embedded
`'` written as `'\''`, keeping `=` so a label starting with `-` stays part of
the flag value), and omit `--review-project` when `project` is `null`. Sort
the list `open` first and then by parsed `created` instant ascending (not raw
RFC 3339 string order) within each state, breaking equal-instant ties by
`EntryId` (`id` numeric order within `open-item`) ascending. The list's
`item.asked_by` gives the asker, falling back to `author.name` when `item` is
null.

(Format 25) `memory` is the memory block's JSON (above); `warnings` holds
the memory block's warnings.

For each `sessions[]` row, `handoff_mode` is the newest handoff's mode or
`null` when there is no handoff or its newest handoff has no mode.

`at` is a session's last recorded activity, and the brief orders
`sessions[]` by it, newest first, the current project's first. For a
recorded session it is the later of its last segment's end (else its
`updated`) and its newest active handoff's `created`; an older handoff leaves
it at the record's time. A session with no record (handoff only) has `at`
equal to its newest active handoff's `created`. `quote` is a candidate's
verbatim words, or a consistency proposal's first quoted span (its reason
when it quotes none);
`statement` is a candidate's statement (its quote when it has none) or a
consistency proposal's reason; `subject` is `null` for a consistency
proposal, `older` and `newer` `null` for a candidate. `claims` and
`claim_count` are every open claim, as before; a claim's `quote` is on one
line and cut at 200 characters, ending in `…`.

### Claim review cues

Specified in [claim review](./preference-claim-review.md#when-to-surface-a-claim-at-startup)
([decision](../4_decisions.md#the-brief-raises-a-claim-only-on-a-linked-open-question)).
Each object in `open_items` has `review_proposals`, an array of canonical
proposal ids: for an open question (an active open item with no answer)
of the selected project, each open proposal its `related` names as
`proposal:p-<n>`, once, in reference order, such as `["p-7"]`. It is `[]`
for an answered, closed or withdrawn item, an item of another project or
with no project selected, a settled or missing proposal, and an item with
no link. `claims` and `claim_count` keep the full open queue. Text and
injected context put the cue on the question's line; `entry list` and
`entry show` carry the same field for an open item. The selection is
model-free and reads only.

The `SessionStart` user notice keeps the full open-proposal count and the
listing command, at the tag and store caps alike, in the user channel only:
`systemMessage` in Claude Code (beside `additionalContext`, the brief). Antigravity has no
accepted user channel on `SessionStart` (`metadata.user_markdown` is
omitted; see above), so its notice is not printed and its injected system
message is the brief alone.

## Consistency scan report

Removed with `scribe consistency`, `scribe.consistency-scan`, and the
`scribe-consistency` job and routine ([ORB-38979]). Previously,
`scribe consistency scan --json` and the Orbit tool
`scribe.consistency-scan` printed `{"reapplied": [{"proposal", "entry",
"status"}], "opened": [<proposal>, ...], "closed": [<proposal>, ...],
"covered": [{"proposal", "by"}], "judged_pairs", "pairs_left",
"unrelated_pairs", "dropped_labels", "stale_entries", "failed_batches",
"deactivated": [{"session", "route", "reason", "cite", "quote"}],
"failed_deactivations": [{"session", "route", "error_code"}],
"removal_pairs_judged", "removal_pairs_left", "dropped_removal_labels",
"failed_removal_batches", "memory": {…}}`. The scan calls no model
(ORB-27911): `reapplied`
lists approved proposals the scan finished: a supersession or retirement
whose older entry was still `active` and is now `superseded` or `retired`
(its `status`), and an approved candidate whose reserved entry was missing
and is now written, with `status: active`; `opened` holds each stale
proposal opened, in
`proposal list --json`'s shape, by id; `closed` holds each open candidate
proposal closed automatically (`tag_retired`), in the same shape; `covered`
holds each approved candidate this scan closed because an active entry
already covers its statement (`proposal` the candidate, `by` the entry) —
the proposal is `rejected` with `closed_reason: covered` (format 15),
keeping who approved it and any instruction, `newer` stays empty, and the
covering id is not stored on it; `stale_entries` counts
active entries past `review_after` without a stale proposal.
`deactivated` lists the sessions deactivated past
`[sessions] inactive_after_days`: `route` is always `age`, and `cite` and
`quote` are always `null` (they held the later entry a `removed`
deactivation rested on, a route the scan no longer takes);
`failed_deactivations` reports and audits a failed session write by session
while the other deactivations continue. Each
deactivation is also a plain row `deactivated <session> age - -`. Each
deactivation writes one audit line (target
`session:<id>`), and each failed deactivation one (failure target
`session:<id>` with its error code). Plain and
table print one row per change: `reapplied p-<n> <status> <entry> -`,
`opened p-<n> <kind> <older> <newer or ->`, `closed p-<n> <closed_reason>
<older> <newer or ->` and `covered p-<n> <entry> - -` (columns `action
id what older newer`). When nothing was reapplied, opened, closed, covered,
deactivated or failed, stdout is empty and stderr says `nothing to propose:
no entry due for review`. The exit is 0 whenever the store could be
read. Each reapplied approval (target the entry
id), opened proposal (target the proposal id), closed proposal (target the
proposal id) and covered candidate (target the proposal id) writes
one audit line under `consistency scan`.
The report also keeps the model's counts from before ORB-27911 step 2a:
`judged_pairs`, `pairs_left`, `unrelated_pairs`, `dropped_labels`,
`failed_batches`, `removal_pairs_judged`, `removal_pairs_left`,
`dropped_removal_labels` and `failed_removal_batches`. No pair is judged
since then, so each count is `0` and each batch list is `[]`; they are not
omitted, because removing a `--json` field is a breaking change
(STD-01@2 §R10).

(Format 20, [2_design.md §13.5](../2_design.md#135-consolidation-the-weekly-consistency-routine).)
Since §15.9 phase 5 the scan judges no memory pairs: `memory` keeps its
shape with zero counts and empty lists, and the rows and audit lines below
are no longer written. It was `{"pairs_judged", "pairs_left", "unrelated", "dropped_labels",
"failed_batches": [{"batch", "error_code"}], "merged": [{"item", "into"}],
"superseded": [{"item", "by"}], "promoted": [{"item", "to", "rule"}],
"completed": [<id>, ...]}`: memory pairs the model labelled, those past the
cap of 40 or not reached in this call's time, those labelled `unrelated`
(never offered again), labels refused (a quote not verbatim in one of that
side's quotes, an unknown or repeated pair, an unknown label), the batches
of ten the model failed (numbered from 1 apart from the others), each
newer item merged into an older one, each older item superseded, each
`now` item promoted by rule (b) after the merges, and each item changed to
complete a promotion a crash cut short. Pairs were judged only while
`[memory] enabled` existed. Plain and table add the rows `merged <item> memory
<into> <item>`, `superseded <item> memory <item> <by>`, `promoted <item>
<rule> <item> <to>`, `completed <id> memory - -` and `failed
memory-batch-<n> <code> - -`. Each item whose file changed writes one audit
line (target `memory:<id>`), and each failed memory batch one (target
`memory-batch:<n>`, with its code); when memory pairs are left, stderr says
how many.

## Ask

Removed with `scribe question ask` and the Orbit tool `scribe.ask`
([ORB-27911] removed both; see the [removal decision](../4_decisions.md#ask-the-orbit-task-search-and-the-tmux-popup-are-removed)).

## Plugin envelope

`scribe plugin call` reads Orbit's exec envelope (`{"schema_version": 1,
"tool": "scribe.<verb>", "input", "context": {"config": {"root",
"transcripts", "codex_home", "antigravity_home", "group_summary_crew",
"profile_refresh_crew", "session_distill_crew", "session_distill_crews", "session_header_crew"}, …}}`) on stdin and prints exactly one
compact line, in every mode, then exits 0. The envelope is read up to 1 MiB
(1,048,576 bytes), for every plugin tool. A larger stdin is refused before it
is parsed or dispatched with the reply `{"ok": false, "error": {"code":
"invalid_envelope", "message": "stdin is larger than 1 MiB", "retryable":
false}}` and exit 0; unlike `memory apply`, this is not a usage error. Exactly
1 MiB is read in full. The plugin tools are
`scribe.session-pass-prepare`, `scribe.session-pass-apply`,
`scribe.session-pass-fail`, `scribe.session-pass-failover`, `scribe.session-catalog-begin`,
`scribe.memory-refresh-prepare` and `scribe.memory-refresh-apply`,
the tools of `plugin/.orbit-plugin/plugin.yaml` ([2_design.md §1](../2_design.md#1-boundary-and-surfaces), [§19](../2_design.md#19-replacing-the-five-model-callers-with-orbit-jobs-and-cli-primitives-approved)).
`portrait_crew` may still appear in `context.config` from an older install and is ignored.
A success is `{"ok": true, "output": <output>}`, where `<output>` is the
prepare, apply or failure payload for the respective session-pass tool,
the prepared refresh payload plus `crew` for
`scribe.memory-refresh-prepare`, and `{"status": "written"|"retry", "result",
"revision", "sessions", "backlog", "milestones", "removed", "code",
"correction"}` for `scribe.memory-refresh-apply`. A failure is `{"ok": false, "error": {"code",
"message", "retryable"}}`.

**Configuration.** Every tool except `scribe.session-pass-failover` checks
`root`: it must be an absolute store path. A `root` that is missing, empty,
relative or the manifest's `/var/tmp` default is `not_configured`. Each such
tool also checks `codex_home` and `antigravity_home`. A non-empty `codex_home`
must be absolute, or the call is `not_configured`. A non-empty
`antigravity_home` must be an absolute existing directory this process can
read and must not be a symbolic link, or the call is `not_configured`. A
present non-string `codex_home` or `antigravity_home` is refused the same way,
naming the setting, rather than reading as unset; absent or empty still
disables that provider. `scribe.session-pass-failover` is the exception: it is
a pure decision that reads no store and no home directory, so it checks none
of the four settings (`root`, `codex_home`, `antigravity_home` or
`transcripts`). It still runs the provider-binding check that every
tool runs (`session_provider_only` and the provider-bound crew settings, via
`ProviderBinding::from_config`), so those refusals are `not_configured` on it
too.
`transcripts`, Claude Code's projects directory, must be absolute for
`scribe.session-pass-prepare`, `scribe.session-pass-apply`,
`scribe.session-pass-fail` and `scribe.session-catalog-begin` unless
`codex_home` or `antigravity_home` is set and `transcripts` is empty or absent.
A present non-string `transcripts` is refused the same way for those four tools,
naming the setting, rather than reading as empty and falling back to
`codex_home` or `antigravity_home`.
A Codex-only
configuration runs the pass and catalog-begin steps with no Claude
transcripts directory, reading the Codex rollouts under `codex_home` (its
`sessions` and `archived_sessions`). Antigravity-only (`antigravity_home` set,
`transcripts` and `codex_home` empty or absent) runs those steps against
`brain/<conversation-id>/.system_generated/logs/transcript_full.jsonl` (or
`transcript.jsonl` when that is absent or past 64 MiB) under that one app-data directory. When both homes are set and `transcripts` is empty,
the default provider is Codex; an explicit `provider` of `antigravity` still
reads the Antigravity root. A relative `transcripts` is
`not_configured` even with either home set.
`scribe.memory-refresh-prepare` and `scribe.memory-refresh-apply` read no
transcripts and do not check `transcripts`. They still reject a non-empty `codex_home` or
`antigravity_home` that fails the checks above, and a present non-string one,
naming the setting. The Codex-enabled package
(`plugin/orbit-codex/.orbit-plugin/`)
also describes `codex_home` as required in its own schema; `antigravity_home`
stays optional with an empty default in both packages. These rules hold for
both packages.

**Errors.** The `code` is `invalid_envelope` (also stdin over 1 MiB, above),
`unknown_tool`, `invalid_input`
(unknown keys included; the no-arg tools take `{}`), `not_configured` (above),
`internal_error` (a routine that returned no report), a model code or a store
code. An `unknown_tool` message names the tool, this binary's version and
every tool it serves, and says the installed Orbit plugin is probably older
than the binary and to run `orbit plugin upgrade scribe` from the workspace
that owns the scribe routines, on a copy of the checkout's `plugin/.orbit-plugin`
made outside every repository, in a directory made with `TMPDIR=/tmp` so an
inherited `TMPDIR` inside a checkout cannot move it, and checked to be outside a
repository before the upgrade runs (the operator install in the plugin README;
Orbit refuses a source inside the repository it resolves); the manifest's
`metadata.version` moves whenever its tool set does, so an installed plugin of
an older version is the stale one. The session-pass steps never answer `session_pass_failed`: that code
belongs to the CLI's `scribe session pass` exit, and a failed session reaches
the plugin in the step payloads below.

**Session-pass steps.** Prepare takes optional `sessions`, `resolve`,
`max_sessions`, `deadline_epoch_s`, `progress` and `catalog`. It returns
`done`, `needs_model`, `settled`, `cursor`, `basis` and `window_request`. The
plugin also returns the crew names (`session_distill_crew`, drawn for the
window from `session_distill_crews` when that pool is set, and
`session_header_crew`) and `session_distill_alternate_crew` (another crew with
a positive weight from the pool, or `null` when the pool leaves a single
eligible crew, as with `["haiku:1", "luna:0"]` whose zero weight is never
drawn), and `session_required_provider` (the Orbit provider the window's
crew must run on, `claude`, `codex` or `antigravity`, under provider-bound
crews below; otherwise `null`). A `session_distill_crews` value that is not
an array of strings or not a valid pool is refused as `not_configured`.
`scribe.session-pass-failover` takes `errors` (the first attempt's fan-in
errors) and `crew` (the alternate) and returns `{retry, crew, error_code}`:
`retry` is `true`, with `error_code` `model_timeout`, only when the first
error is a wall-clock timeout and `crew` is not blank; it writes nothing.
Apply takes `basis`, `cursor`, `answer` and optional `alternate_answer`,
`crew`, `alternate_crew` and `header_crew` (the header attempt's crew), and returns `status`, `cursor`, `pass`, `error_code`,
`correction`, `header_request`, `window_request`, `answered_by` (the crew
whose answer it checked, or `null`) and `attempts`: one `{stage, crew,
provider, duration_ms, outcome}` per model attempt it saw, `stage` `first`,
`alternate`, `correction` or `header`, `outcome` the status that answer
reached or a model code (`no_answer` when the attempt returned nothing). A retry forwards the
first status as `previous_status`, the correction, and `repair: true`.
For `retry_header`, supply the original `answer` and the compressed
`header`. For `retry_window`, supply `retry_answer`. Unused request and
report fields are null. Forward `[{"cursor": <cursor>}]` as `progress` to
prepare the next window. The cursor and basis are sealed: forward them
unchanged. Prepare validates the cursor, and apply checks that the basis
matches its cursor when it proceeds with a pass or retry. On a retry with
`previous_status` of `retry_header` or `retry_window`, apply recomputes the first answer's result
and refuses a status mismatch as `invalid_input`. In repair carry mode,
`previous_status` of `idle`, `written` or `failed` returns `idle` with the
checked cursor before apply matches the basis to it; this carry may use an
advanced cursor and does not require the first answer. A basis for a window
discovered by catch-up carries `catch_up: true`. During a multi-window
session the cursor carries the memory guard's normalized user-name words and
local UTC offset, so later windows use the same admission basis. The guard is
cleared when the cursor advances to another session. Treat the cursor as private
host data. The failure tool takes neither cursor nor `previous_status`, so it
checks the prepared basis independently of the cursor. An ordinary prepare
sets a 50-second start deadline on the run's first selection and starts no
session or window once it (or an earlier `deadline_epoch_s`) has passed; the
run's first window always starts, and catalog mode sets no automatic start
deadline so only `deadline_epoch_s` can stop it starting. The CLI's
`session pass-prepare` and `session pass-apply` exchange those JSON payloads
directly. The failure tool receives the prepared `basis`, optional
`error_code`, `reason`, the fan-in's `errors`, and the alternate attempt's
`alternate_errors`, `crew` and `alternate_crew`; the last attempt's error
chooses the code. It returns `attempts` with the same shape as apply's, in `{pass, attempts}` with no `answered_by` (only apply reports which crew's answer it checked). It records backoff only when
the basis still names a switched-on, unforgotten session whose record revision
is unchanged; a null `basis` (no activity was pending) or a stale basis (the
switch or record moved on) writes no backoff and returns `{"pass": null, "attempts": [...]}`.
Every recorded failure also stores the session's last error code and time.
Otherwise it returns `{"pass": <pass>}` whose `error_code` is `model_timeout`,
`model_unavailable`, `model_malformed` or `model_failed`. With `abort: true`
and a recorded pass it instead answers a plugin error with that model code,
`retryable: false` and the session named in its message; with `abort: true`
and no pass recorded it answers a plugin error with the generic message and
`model_failed`, `retryable: false`. Apply without an answer, or with an invalid
answer after its retry, then returns `status: "failed"` with the cursor moved to
the next session; when apply recorded the failure, `pass` carries its
`error_code` (such as `session_answer_invalid`). A store or transcript error in
prepare or apply fails that pass with its code and backs the session off.
Optional `catalog: {author, project?}` selects the
`scribe-session-catalog` job's catalog mode: exactly the one named session,
requiring its switch to carry `cataloged_by`, with no 50-second start
cutoff, and the selection sealed into the basis; apply and the failure tool
read the mode from the sealed basis and audit under `session catalog`.

**Catalog-begin step.** `scribe.session-catalog-begin` takes `session` and
`author`, with optional `project` and `provider`. It writes the catalog
switch, or resumes one a failed or interrupted catalog left, and returns
`session`, `sessions` (the same id, as the pass selection's one session),
`wrote_switch` and `catalog` (the pass selection's catalog mode for the
window loop).

**Retry.** A propagated `store_locked` can be retryable. A refused final
session answer returns `status: "failed"` after recording backoff. Provider
failures and checked-answer failures leave the latest committed windows
in place. Automatic retries wait 5, 10, 20, 40, then at most 60 minutes.
On `profile_*` refusals
with `allow_retry: true`, `scribe.memory-refresh-apply` returns an `ok: true`
`{"status": "retry", "code", "correction"}` payload so the
`scribe-memory-refresh` job can run one conditional retry; a final refusal
returns `ok: false` (`retryable: false`). The routine tools write the lines
their CLI commands do, in the store `root` names.

## Session groups

`group open`, `group join`, `group leave`, `group close` and `group show` return one group.
Its JSON fields are `id`, optional `slug` (present on project groups, omitted when
absent), `title`, `kind`, `project`, `opened`, `closed` (null while open),
`opener`, `related`, `seats`, optional `summary` (closing summary, omitted
when absent) and optional `formation_handoff` (omitted until a linked close or
a later supply records it): an object with `group`, the Formation group id, and
`revision`, its final revision as a number. The additional boolean `seatless_join` reports CLI support for
joining with a full group ID and author without a seat name. It confers no
permission to join. A client reads `group show --json -- <id>` and checks the
exact ID and open state. Only literal true selects the shorter call. An absent
or false flag means an older Scribe, which needs the named form. This build accepts `--as`,
`--role` and `--replace` on `group join`, ignores them and says so on stderr. Refuse malformed responses.
Never probe with a write or retry an uncertain result. Each seat is one member and the sessions it continued: a `name`, a `role`, its `transcripts` in join order
and `newest_handoff` (an active entry id or null). Seats sort by name.
`group list --json` returns the same objects newest first in `items`, alongside
`total`, `truncated` and `warnings`.

`group list`'s table holds short values only: `ID TITLE KIND PROJECT OPENED
CLOSED SEATS`, where `SEATS` is the right-aligned number of seats and only
`TITLE` is cut to a terminal's width (`CLOSED` is `-` while open). Its plain
line keeps every field: `id title kind project opened closed opener related
seats summary formation-handoff`, with `seats` as `<name> (<role>): <session> -> <session>
[handoff: <id or ->]` joined by `; `, the last field as `<group>@<revision>`,
and `-` for an empty `related`, `seats`, `summary` or Formation handoff. Piped output, the brief and `group show` print `s-<n>` for
cataloged session ids, otherwise their shortest unique prefix (at least eight
characters; also when the `s-<n>` is another known session's literal id, which
resolves first). A unique prefix that parses as a numeric alias (`s-<n>`) is
extended until it no longer parses as an alias, or the full provider id is
reached, because row numbers resolve before prefixes; a terminal `group show`
table does the same, while a terminal `session list` table prints prefixes only.
`--json` and stored references retain full provider ids. This supersedes the earlier STD-01@2 §R15 reading for piped session ids; Daniel chose
“Yes, s-<n> alias for open-item-7” (2_design.md, Ids).

`group evidence <id> --json` returns the bounded snapshot used to draft a
close. The example below shows its shape; the all-zero digest is a placeholder.
An open-group response has `id`, `closed: false`, `evidence`, `related`,
`evidence_sha256` and `instructions`; an already-closed group returns only
`id` and `closed: true`. `evidence.handoffs` items are `[entry id, text]` and
`evidence.turns` items are `[session id, provider message id, text]`, matching
the `messages` query.

```json
{
  "id": "g-1",
  "closed": false,
  "evidence": {
    "title": "Release review",
    "handoffs": [["e-12", "Review is ready."]],
    "turns": [["session-id", "provider-message-id", "Please review the release."]]
  },
  "related": ["task:example"],
  "evidence_sha256": "0000000000000000000000000000000000000000000000000000000000000000",
  "instructions": null
}
```

The group integration fixture checks a
turn whose JSON tuple is `["22222222-2222-4222-8222-222222222222", "u",
"... sprucechecklist ..."]`: the middle value is the provider message id,
not a timestamp. (Historical: before [ORB-38975] removed the plugin group
prepare/apply tools, plugin prepare added `crew` to either CLI response;
group evidence and close are CLI-only.)

`group close --json` prints the updated group record, without a separate
`changed` field. The CLI's `--if-evidence <sha256>` is optional: when present,
the writer transaction compares the current evidence digest and refuses with
`group_evidence_changed` if it differs; when absent, it performs no digest
comparison. `--formation-handoff <group>@<revision>` cannot be combined with a
summary option, and a malformed one is a usage error. A reference to another
group, or one that differs from the recorded one, is refused with
`group_handoff_conflict`. `group close` rechecks authorization and commits the
close after admitting its success item in the transaction. Drafting happens
between evidence read and close, outside that transaction.

## Provider-bound session crews

The plugin settings `session_provider_only` (boolean; `true` in both shipped
packages, absent means `false`), `session_claude_code_crew`,
`session_codex_crew` and `session_antigravity_crew` (crew names) bind each
session window to the crew for the provider its stored record names
([2_design.md §8](../2_design.md#8-models), [ORB-37507]). While the switch is
true:

- `scribe.session-pass-prepare` returns
  that crew as `session_distill_crew` and `session_header_crew` (the empty
  string when `needs_model` is `false`),
  `session_distill_alternate_crew` `null`, and `session_required_provider`
  the Orbit provider of the window's transcript: `claude` for Claude Code,
  `codex` for Codex, `antigravity` for Antigravity (`null` when `needs_model`
  is `false`). `session_distill_crew`, `session_distill_crews` and
  `session_header_crew` are not read. The session pass and catalog jobs pass
  it as `required_provider` to every distillation, header and correction
  activity; Orbit 0.61.0 and later refuse, before launch, a crew that
  resolves to another provider ([ORB-37945], [ORB-37997]). Earlier Orbit
  releases ignore the key.
- The automatic pass prepare skips sessions whose provider has no crew and
  counts the due ones (a switch marked due, or an unscribed transcript tail)
  in the cursor's `remaining`; one that is caught up is not counted. A named or catalog window
  whose provider has no crew, or a window that names no provider, is
  refused as `not_configured` before any model call; so is every session step
  when one crew is named for two providers or the switch is not a boolean.
- The pass basis carries `provider_bound: true` (sealed); the window's
  `candidate_exclusions` and `write_exclusions` hold only entries and
  candidates recorded through the window's provider (for an `entry add`
  quote, the provider whose transcript it was found in), plus `cli` entries
  whose `session:` references all name sessions of that provider. Its `topics` and
  `terms` come only from that provider's session records, and `memory_now`
  lists only open items whose every source session is that provider's (an
  item whose sources span providers is in neither provider's list).
- `scribe.session-pass-failover` returns `retry` `false` and `crew` `null`.
- `scribe.session-pass-apply` refuses as `invalid_input`, before writing, an
  answered `alternate_answer`, a non-empty `alternate_crew`, a `crew` that is
  not the window's bound crew (blank or missing included), a `header_crew`
  other than it, and a basis without `provider_bound`.
- `scribe.memory-refresh-prepare` is not refused: the switch is meant to gate
  session distillation, and it prepares exactly as when the switch is false
  ([ORB-39042]). No prepare tool is refused while the switch is true.

`memory restore <n>` refuses with `profile_edited` when the profile has pending hand edits; refresh first to preserve them. Without pending edits, it writes the selected revision as a new revision when it differs.
