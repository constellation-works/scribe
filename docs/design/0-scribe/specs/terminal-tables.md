---
type: design
summary: "Spec (built): which columns keep the width in scribe's terminal tables, which are left out and in what order, the 80-column fit, and wrapped values in detail views"
created_date: 2026-11-28
updated_date: 2026-12-31
last_validated: 2026-12-31
---

# Spec: Terminal tables

Rules 1 to 5 and the lists of section 2 are built [ORB-30273], and
`memory rules` [ORB-30341]. Rule 6 and the detail views of section 3 are
built [ORB-30274]. It changes only what a
person sees on a terminal.
Plain output, JSON and every stored record are untouched, and the
[output contract](output-contract.md) stays the reference for those.

Daniel approved a first version on 2026-11-29. A review then found it could
not be met as written. This version closes those findings. Two things in it
are new. He approved the first on 2026-11-29: each optional column has a
stated order, and no table is reordered. The second, the 80-column fit,
applies to scribe's lists the kit rule he accepted the same day, that a
table never runs past the terminal [ORB-30261].

Scribe takes the kit's additions (one cap shared by every cut column,
optional columns with a stated order, columns of no values left out, no row
ever wider than the terminal, and a text wrapper) by moving its kit pin, to
satellites `e8e3eb5` [ORB-30272].

## Why This Exists

Scribe's lists print one line per record with short times and right-aligned
numbers. On a terminal on 2026-11-29 the width still went to the wrong
columns:

| View | Seen | Cause |
|------|------|-------|
| `entry list` | at 110 columns, `CONTENT` cut to 7 characters and every row 134 wide | fixed first by a bug fix inside scribe [ORB-30257] |
| `session list` | at 140 columns, `TITLE` cut to 14 characters beside a `TOPICS` column up to 73 wide | only `TITLE` is truncatable, so it pays for everything |
| `proposal list` | `REASON` cut to 7 characters beside an `ADMITTED` column 55 wide, `-` in most rows | the kit shrinks truncatable columns first to last |
| `search` | `SNIPPET` 19 characters wide beside a 47-column `CITE` | a session cite prints its full provider id in a table, though the plain form prints the display id |
| `tag list` | ten columns; `ACTION`, `RETIRED`, `REJECTED` and `ROUTE` are `-` for most tags | no column can be left out |
| `proposal list`, `session list --tree --include-inactive`, `transcript list` | wider than an 80-column terminal before their prose column starts, with a 26-character project | fixed columns only, none optional |
| every `show` | a long value is one line that the terminal breaks in the middle of a word; `group show` prints every seat in one value | detail values are not wrapped |

## 1. Rules

1. **Prose columns share the width.** Every free-text column of a list is
   truncatable, and the kit cuts them to one cap. This replaces "cuts its
   last free-text column" in the output contract.
2. **Each list names its optional columns and the order they go in.** The
   kit leaves them out, in that order, while prose would be cut below its
   readable width. A column may be optional only when `--json` or a detail
   command shows it.
3. **An absent value reaches the kit as absent.** The shared table helper
   hands the kit an absent cell wherever a row holds `-` or nothing, so the
   kit can leave out a column with no value in any row. Today most of them
   reach it as the text `-`.
4. **Every list fits an 80-column terminal** with its fixture data and a
   26-character project. Below the width a list's remaining columns need,
   the kit leaves out columns from the right, so no row is ever wider than
   the terminal.
5. **`search` cites a session by its display id** (`s-46`), as its plain form
   does today. Its terminal listing of section 3.2 prints the same cite, never
   the full provider id. `session list` and `transcript list` show the shortest
   unique id prefix of at least eight characters, lengthening when needed to
   disambiguate collisions or avoid a numeric `s-<n>` alias shadow (up to the
   full provider id).
6. **A detail value is wrapped at word boundaries** under its own start. If
   the label leaves fewer than eight columns, the value starts on the next
   line without an indent. A value that is a list of records prints one record
   per line.

## 2. Lists

The optional columns of each list, first to go on the left:

| List | Prose, sharing the width | Optional, in the order they go |
|------|--------------------------|--------------------------------|
| `entry list` | `CONTENT` | `TOPICS`, `PROJECT`, `AUTHOR` |
| `session list`, with `--tree` and `--include-inactive` | `TITLE`, `TOPICS` | `TOPICS`, `PROJECT`, `DUE` |
| `proposal list` | `REASON`, `ADMITTED` | `ADMITTED`, `CLOSED REASON`, `NEWER`, `KIND` |
| `tag list` | `DESCRIPTION` | `ROUTE`, `REJECTED`, `RETIRED`, `ACTION`, `SOURCE`, `ALIASES` |
| `group list` | `TITLE` | `KIND`, `PROJECT` |
| `transcript list` | `FIRST PROMPT` | `BYTES`, `ENDED`, `USER TURNS`, `PROJECT` |
| `entry mark` | `MESSAGE` | `ATTEMPTS`, `MARKER` |
| `memory rules` | `VALUE`, `MEANING` | `MEANING`, `ORIGIN` |

- **`entry list`** keeps the order and the 20 columns of room its bug fix
  shipped [ORB-30257]. Its columns are declared to the kit and the fitting
  written for the fix is removed, so one implementation remains. The fix's
  promise holds at every width: no line wider than the terminal. If even the
  ID alone is wider, it is cut to fit, with an ellipsis; plain and JSON retain
  the full ID. This is the narrow exception to STD-01@6 §R37 recorded in
  [the decision](../4_decisions.md#an-entry-id-wider-than-the-terminal-is-cut-std-016-r37).
  Under about
  40 columns the kit leaves out columns from the right where the fix cut
  them, so that layout may differ.
- **`session list`:** `TOPICS` is both prose and the first to go. At 140
  columns it shares the width with `TITLE`; on a narrow terminal it is left
  out.
- **`proposal list`:** the continuation row under a candidate stays. Its
  layout cells are empty and do not keep a column alive.
- **`search`** was a table until [ORB-40358] made it a listing of text
  ([section 3.2](#32-search)).
- **`tag list`:** `tag list --json` carries every optional column, and
  `tag show` prints the action and the route. `tag show` does not change.
- **`memory rules`** is a table of seven fixed rules, not a list of records.
  `VALUE` is prose: the `user_says` phrases make it 73 columns, so `RULE`
  and `VALUE` alone are 90 and fixed columns cannot fit 80. `MEANING` is
  prose too. Both are cut to one width and `--json` carries them whole.
  `ORIGIN` is always `shipped` and `MEANING` is the longest column, so they
  are optional, `MEANING` first. `RULE` is never left out. At 80 columns
  all four stay, `VALUE` and `MEANING` cut to about 25; a terminal under
  68 columns leaves out `MEANING`, and one under 46 `ORIGIN` too.
- **Headers** are written with spaces, as `STALE DAYS` is: `CLOSED REASON`,
  `FIRST PROMPT`, `USER TURNS`.
- **A list this table does not name** that cannot fit 80 columns with its
  fixture data is a finding to report, not a reason to cut a fixed column.

`session list`, now and proposed, at 140 columns:

```
ID        STATUS  DUE  PROJECT        TOPICS                                                                UPDATED     TITLE
36aab0b9  open    yes  constellation  task-pilot,orbit-orchestrate,agent-handoff,crew-routing,design-docs   2026-11-27  Formation g-7 …
```

```
ID        STATUS  DUE  PROJECT        TOPICS                                      UPDATED     TITLE
36aab0b9  open    yes  constellation  task-pilot,orbit-orchestrate,agent-handof…  2026-11-27  Formation g-7 chief session: routing live,…
```

## 3. Detail views

Built [ORB-30274]. Every `show` drawn by the shared detail layout wraps a
value wider than the terminal at word boundaries, each later line indented to
the value's start:
`entry show`, `group show`, `tag show`, `session show`, `proposal show` and
`transcript show`. The section bodies of `session show` (summary, goals,
next, handoffs, log) wrap with no indent. The kit's `wrap` does the
wrapping; scribe has no wrapper of its own. The kit does not wrap when the
entire terminal is narrower than eight columns. The views that are not named
(`memory show`, `store` and `export` reports) are drawn as before.

`group show` prints `seats` one seat per line on a terminal. With no width it
keeps its seats in one value, as `--format table` through a pipe does today:

```
seats       0-advisor (advisor): s-1060 [handoff: -]
            0-aide (aide): 487ed1e0 [handoff: -]
            0-chief (chief): s-1038 [handoff: -]
```

### 3.1 `message list` and `message show`

Built [ORB-40345]. A listing of turns is read as text, so on a terminal it is
not a table: one heading per session (its short ID, title, project and first
day), then each turn's time, speaker and whole message ID over its words,
wrapped and indented. Times are UTC, and a new day within a session gets its
own line.

```
01a2060b  Water Economy UI and monthly crew MVP changes  constellation  23 Nov 2026
  01:51  user  msg_01a20619-edac-7031-8415-ab9bca9bc4f8
      let's try all of your suggestions. you can employ subagents to help you
      through them.

page 1 of 2285, 2285 messages; next: scribe message list --limit 1 --page 2
```

- A turn of more than seven lines keeps its first three and last three around
  a note with the `message show` command. Both ends stay because a provider can
  put attachments first and the typed words last.
- Message IDs and the printed commands are never cut or wrapped, so a narrow
  terminal may break those lines.
- Text the redactor changed is marked `(secrets masked)`, and text of unknown
  origin `(may differ from the original)`. Byte ranges, order certainty and
  coverage counts are left to `--json`. A tag, topic or anchor listing names
  the entries that cite a turn.
- `--newest` lists by time, latest first, so a session gets a heading each time
  the listing returns to it.
- `message show` uses the same layout and prints its turns whole. With
  `--around`, `>` marks the turn that was asked for.

### 3.2 `search`

Built [ORB-40358]. As a table at 100 columns the snippet had about 25, too few
to judge a hit by. On a terminal each hit is now its ID, day and title, then
its matching words at full width. An ID wider than the line is never broken: it
stands whole on a line of its own, and the day, cite and title wrap under it.
The page ends with a command that opens the best hit of each kind shown:

```
decision-2  2 Nov 2026  (decision, by the user)
  squash-merge agent PRs; keep merge commits for releases

session:s-3#1  2 Nov 2026  Merge policy for agent PRs (+1 more parts match)
  Squash-merge agent PRs; releases keep merge commits.

Open one: scribe entry show decision-2
          scribe session show 'session:s-3#1'
```

A message ID that several sessions hold gets `--session`. Memory kept only as
history has no reader, so no command is printed for it.

The score, kind and project are left to `--json`. The ID of a superseded or
retired entry, or of an inactive session, is muted.

## 4. Left alone

- **`memory show` and the brief.** Each "Now" line leads with its id, a slug
  of up to 56 characters, before its text. The page is what a session reads
  at its start, a person reads it rarely, and its text is fixed by the hook
  fixtures.

## 5. Compatibility

- Plain output and JSON are byte-identical. No payload gains a field.
- `--format table` through a pipe has no width, so nothing there is cut,
  left out or wrapped. It changes in three ways: the three headers, the
  display id for a session cite in `search`, and a `search` title longer than
  40 columns, which now prints whole. `search` prints no table on a terminal
  or through a pipe with `--format table`: both print the listing of
  section 3.2, so no `CITE` column exists to hold these values.
- Terminal fixtures change with each view.

## 6. Verification

- At 80, 90, 110 and 140 columns, each list in section 2 prints one line per
  record and no line wider than the terminal, with its fixture data and with
  a 26-character project.
- At 80, 90, 110 and 140 columns `memory rules` prints one line per rule and
  no line wider than the terminal. At 80 columns `RULE` and `VALUE` show,
  with the longest value cut; at 50 `MEANING` is left out, and at 30
  `ORIGIN` too.
- At every width `entry list` prints no line wider than the terminal, cuts an
  ID wider than the terminal, retains it whole when it fits, and
  leaves out `TOPICS`, then `PROJECT`, then `AUTHOR`.
- At 140 columns `session list` shows `TOPICS` and `TITLE` cut to the same
  width. At 80 columns `TOPICS` is absent and stderr names it.
- A session cite printed by `search`'s listing of section 3.2, on a terminal
  or through a pipe with `--format table`, is accepted by `scribe session
  show`.
- At 36, 40 and 41 columns `search` prints a 40-column message ID once, whole,
  on a line of its own, and no line under it is wider than the terminal.
- At eight columns or more, a wrapped detail value has no line wider than
  the terminal, and prints whole with no width.

## Task References

- [ORB-30341] — Found that `memory rules` could not fit 80 columns on fixed columns, declared its prose and optional columns, and built it.
- [ORB-30274] — Built rule 6 and the detail views of section 3: every named `show` wraps its values with the kit's `wrap`, and `group show` prints one seat per line.
- [ORB-30273] — Built rules 1 to 5 and the lists of section 2 on the kit's table fit, and removed `entry list`'s own fitting.
- [ORB-30272] — Built the kit's table fit rules and text wrapper in cw-cli.
- [ORB-30262] — Designed which columns keep the width in terminal tables, their drop order, the 80-column fit and wrapped detail values.
- [ORB-30261] — Designed the kit's table fit rules and text wrapper this spec builds on.
- [ORB-30257] — Fixed `entry list` rows that wrapped and cut `CONTENT` to a few characters, inside scribe.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
