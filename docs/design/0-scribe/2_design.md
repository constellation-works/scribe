---
title: scribe — Design
owner: claude
created_date: 2026-11-02
updated_date: 2026-12-30
last_validated: 2026-12-30
status: Draft
feature: 0-scribe
doc_role: design
type: design
summary: Scribe's CLI and provider hooks, transcript capture, retrieval, session records, catchers, memory, and Orbit jobs. The design records the early slices and superseded proposals alongside the shipped decisions, open items, session groups, agent handoffs, SQLite store, and provider integrations.
tags: [scribe, plugin, architecture]
paths: ["crates/**", "plugin/**", "scripts/**", "Makefile"]
related_features: [scribe]
related_artifacts: [ORB-21747, ORB-21778, ORB-21784, ORB-21787, ORB-21795, ORB-13117, ORB-13134, ORB-23849, ORB-23892, ORB-23995, ORB-24005, ORB-26214, ORB-26204, ORB-26219, ORB-26240, ORB-26256, ORB-26349, ORB-26265, ORB-26510, ORB-26529, ORB-26640, ORB-26642, ORB-26656, ORB-26657, ORB-26826, ORB-26827, ORB-27638, ORB-27655, ORB-27656, ORB-27657, ORB-27911, ORB-28068, ORB-28109, ORB-33326]
---

# scribe — Design

The design of the scribe plugin: its boundary, the four parts named in
[1_overview.md §2](./1_overview.md#2-shape), the store, the model choices,
and the slices that build it. Slices S1 (the domain, the store and the
read-only CLI), S2 (`#scribe` capture without a model, and the Claude Code
package), S3 (referents and the models port), S4 (`/scribe on` and
session records), S5 (the Orbit plugin tree, and `ask`, removed by
ORB-27911) and S6 (the consistency routine, removed in 0.8.0, and the
settling verbs) are implemented; S7
(discussions) is not yet. S8–S14 ([ORB-23892], designed 2026-11-10; see the slice-specific
As built notes) turn a session record into a header over an append-only log, add the
`active` flag, give agents a CLI read and write surface taught by one skill,
add a tmux popup for Daniel, and catalog chosen past sessions by name. The reasons behind each choice
are in [4_decisions.md](./4_decisions.md); open directions are in
[3_vision.md](./3_vision.md). ORB-27911 removed `ask`, the Orbit task
search and the tmux popup
([4_decisions.md](./4_decisions.md#ask-the-orbit-task-search-and-the-tmux-popup-are-removed)):
the sections that define them say so, and a mention of `ask` elsewhere
describes the design as it was, kept as history. Where this doc and the template's engineering
rules meet (atomic writes, the store lock, the audit guard, output modes,
gates), [ARCHITECTURE.md](../../../ARCHITECTURE.md) describes the current
crate boundaries and the [store specification](./specs/store.md) describes
persistence and audit. Dated slice descriptions preserve their original
implementation context.

## 1. Boundary and surfaces

One Rust binary, `scribe`, has three entry points. Each is a noun under the
STD-01 grammar:

| Entry point | Called by | Does |
|---|---|---|
| `scribe hook <event>` | Claude Code, Codex and Antigravity hooks (the `plugin/claude-code/`, `plugin/codex/` and `plugin/antigravity/` packages) | Reads the hook's JSON on stdin. Captures `#scribe` instructions, switches cataloging on and off, marks session passes due, and handles the user's typed settlement lines. User-authored entries carry `author.kind: user`. |
| `scribe plugin call` | Orbit's exec backend (`plugin/.orbit-plugin/`) | Reads the Orbit tool request on stdin, writes the `{"ok", …}` envelope on stdout. Serves the routines' tools. |
| `scribe <noun> <verb>` and top-level commands | Daniel at a terminal, scripts, and agents through a shell (from S11) | Includes `entry list/show`, `session list/show`, `proposal list`, `tag list`, `session pass`, `scribe search`, and the agent write verbs ([§1.1](#11-the-cli-agent-surface)), including `session activate/deactivate` and `session catalog`. `transcript list/show` reads transcripts. |

**The Orbit plugin tree** is `plugin/.orbit-plugin/`: `plugin.yaml`
(`schemaVersion: 2`, `kind: Plugin`, `metadata.name: scribe`), `bin/scribe-plugin`
(a launcher that execs the installed binary as `scribe plugin call`), `schemas/`,
`routines/` and `jobs/`: two routines (`scribe-session-pass` and
`scribe-memory-refresh`, each seeded `enabled: false`)
and their jobs, listed under `spec.definitions`. The exec backend caps a
deterministic call at 300 seconds. Model activities run in Orbit.

**One workspace per host hosts the routines.** `orbit plugin enable` seeds
the two routines, under those fixed names, into the workspace that runs the
command. An upgrade seeds them there if the resulting plugin is enabled; an
upgrade that leaves it disabled does not seed routines. If another workspace
on the host already loads any of those names, Orbit rejects every loaded
definition of each colliding name across the host, including the original and
newly seeded copies. Only successfully loaded definitions collide: a seeded
file that Orbit skips as inactive in its workspace (plugin disabled, removed,
or switched off there), a retired definition, or a definition that fails to
load (for example an unresolved target) does not collide with a loadable peer.
Unrelated, noncolliding routines still load in either workspace.
The routines belong to the workspace with the
store's `[plugins.scribe]` config, and install and upgrade run there only
([install](../../../plugin/.orbit-plugin/README.md#install-operator)). scribe
keeps the names, because they key each routine's schedule, enablement and
breaker state; refusing or skipping a clashing seed is Orbit's to do.

**The tool contract moves with the manifest version.** The binary updates apart
from the installed plugin, and Orbit marks an installed plugin stale only when
`metadata.version` changes. So a change to `spec.tools` (a tool added, removed
or renamed, or any field of a declaration but `description`, or the content of
a schema document it names) or to the tool names the jobs and activities call
bumps `metadata.version` (every shipped version moves with it, RELEASING.md
step 3). `plugin/orbit-tool-sets.yaml` records the contract of each version:
the tool names, each tool's declaration (`execution_kind`, `agent_callable`,
`mcp_scope`, any other field, and for `input_schema` and `output_schema` the
`$ref` with the SHA-256 of the parsed JSON document it names) and the tool
names each job and activity calls. The plugin tests (`cargo test -p scribe
--test plugin`, part of `make ci`) fail when the current manifest differs from
the entry for its version, a fixture there shows each kind of change at a
fixed version is caught, and they fail when a job calls a tool `scribe plugin
call` does not serve. An unknown tool answers with the served tools and the
upgrade step ([output contract](./specs/output-contract.md)).

| Tool | `execution_kind` | `agent_callable` | `mcp_scope` | Envelope `output` |
|---|---|---|---|---|
| `scribe.session-pass-prepare` | `mutating` | `false` | `none` | selected window or settlement |
| `scribe.session-pass-apply` | `mutating` | `false` | `none` | write, retry or failure status |
| `scribe.session-pass-fail` | `mutating` | `false` | `none` | activity failure backoff |
| `scribe.session-pass-failover` | `read_only` | `false` | `none` | alternate-crew decision: `retry`, `crew`, `error_code` |
| `scribe.session-catalog-begin` | `mutating` | `false` | `none` | catalog switch write or resume plus catalog selection |
| `scribe.memory-refresh-prepare`, `scribe.memory-refresh-apply` | `mutating` | `false` | `none` | refresh inputs and result |

The Codex-enabled package declares the same tools, routines and jobs and the
same `timeout_ms`. Its schema describes `codex_home` as required.
The envelope's configuration and retry rules are in
[output-contract.md, Plugin envelope](specs/output-contract.md#plugin-envelope).

Orbit defaults `mcp_scope` to `workspace`, so every tool sets `none`
explicitly, and a conformance test in `plugin/.orbit-plugin/tests/` asserts
that no tool is advertised. `scribe.ask`, the one advertised tool until
ORB-27911, is removed
([4_decisions.md](./4_decisions.md#ask-the-orbit-task-search-and-the-tmux-popup-are-removed)).
The mutating tools run from the plugin's Orbit jobs. The exec backend reads
the store and transcript roots, writes the store and `{{plugin_state}}`, and
declares `network: none` and `env_pass: []`. Orbit runs the model activities
through the configured crews ([§8](#8-models)).

**The Claude Code package** is `plugin/claude-code/`
(`.claude-plugin/plugin.json`, `hooks/hooks.json`), installed with
`claude plugin install`. It registers `UserPromptSubmit`, `Stop`,
`SessionStart` and `SessionEnd`, each running `scribe hook <event>` with a
10-second timeout (30 seconds for `UserPromptSubmit`). It ships a
[`/scribe` command file](../../../plugin/claude-code/commands/scribe.md).
The `UserPromptSubmit` hook handles the typed control line
([§5.1](#51-switching-on-and-off)). Orbit's plugin manifest has no hook or
command key, which is why this is a separate package
([4_decisions.md](./4_decisions.md#hooks-call-the-scribe-binary-directly-not-orbit)).
As built in S2, it registers `UserPromptSubmit` (30 s) and `Stop` (10 s)
only; `SessionStart` and `SessionEnd` join with the slices that give them
something to do (S4, S6), since a registered hook whose command does not
exist fails on every session. `plugin/.claude-plugin/marketplace.json` is a
one-plugin local marketplace, so the package installs from a checkout with
`claude plugin install scribe --marketplace ./plugin`.
As built in S4, `SessionEnd` (10 s) joins them, and the package ships one
command file, `commands/scribe.md`, whose body is `/scribe $ARGUMENTS` and
whose only effect is the same hook call: Claude Code knows the command, and
whichever form reaches the hook, typed or expanded, starts with `/scribe`
([4_decisions.md](./4_decisions.md#scribe-ships-a-command-file-that-expands-to-itself)).
As built in S6, `SessionStart` (10 s) joins them: `scribe hook session-start`
prints `scribe: <n> proposals to review — scribe proposal list` as a
`systemMessage` for Daniel when any proposal is open, adds one line
counting action entries left unpicked for over an hour
([§4.6](#46-action-tags)), and, when this session is not opted in and a
session in the same project was recorded within the last day, adds
`scribe: this may continue <selector> "<title>" (<role>, <group>) (recorded) — type /scribe on --from <selector> to keep recording`
for one record, or a header and one line per choice (six at most, then an overflow line) for several,
ordered by the starting session's own seat, then role, then recency; an untitled record reads `(untitled)`
([§5.4](#54-session-links), [§7](#7-consistency-routine); [output contract](./specs/output-contract.md#hook-replies)). It prints nothing
otherwise. Restoring a continue handoff (§16.7) and inheriting a group seat across a clear (§17) are the hook’s write paths. It does not create `config.toml`
([§3](#3-storage)).
In interactive Claude Code sessions (`cli` or `claude-desktop`), `SessionStart`
gives the agent the brief as `additionalContext`; its top block is the memory
page ([§15.4](#154-the-brief-one-session-start-page)). This is shipped
(ORB-26642). Recurring dates computed into the page's `now` part remain parked
([§13.14](#1314-recurring-dates)).

Explicit entry writes reach the binary through the hooks or the CLI
([§1.1](#11-the-cli-agent-surface)). Orbit jobs can also write inferred
entries through `scribe.session-pass-apply`. The plugin tools all declare
`agent_callable: false` and `mcp_scope: none`.

Historical S5 plugin tree, superseded: [the plugin tree as built in S5](./references/as-built-history.md#the-plugin-tree-as-built-in-s5).

Historical S6 routine tools, superseded for passes by [§19.3.2](#1932-session-pass-scribe-session-pass-job-and-routine): [the routine tools as built in S6](./references/as-built-history.md#the-routine-tools-as-built-in-s6).

### 1.1 The CLI agent surface

Designed 2026-11-10 ([ORB-23892]); built by S11, S12 and S13. Daniel: "I
don't want to keep having to manually search for specific session id's to
hand to agents; and I am not sure about adding another set of MCP tools. so
I think a single scribe skill that teaches terminal commands will suffice."
Agents "should able to filter sessions by topics, tags, bm25 search, date
range, add/update proposals, tags and entries directly", and `scribe.ask`
stayed for intensive and vague searches until ORB-27911 removed it.

No tool is advertised over MCP. Agents with a shell use the CLI, and one skill teaches it
([4_decisions.md](./4_decisions.md#agents-read-and-write-through-the-cli-taught-by-one-skill)).

| Want | Command | Model |
|---|---|---|
| Words to look for | `scribe search "<terms>" [--kind entry\|session\|message\|memory] [--group <id>] [--tag <tag>] [--project <p>] [--topic <t>]… [--since <date>] [--until <date>] [--include-hidden] [--limit <n>]` | none ([§6.8](#68-scribe-search)) |
| Records by metadata | `entry list` and `session list` with `--since <date>`, `--until <date>`, `--status <status>`, repeated `--topic <t>` (every one must match) and repeated `--related <kind:target>` (any may match); `entry list` also `--author <name>`, `--author-kind user\|agent\|scribe` and `--user-backed`; `session list` also `--include-inactive`; `proposal list` with `--state`, `--since`, `--until`, `--entry <id>` and `--author-kind user\|agent\|scribe` | none |
| One record | `entry show <id>`, `session show <id> [--log] [--segment <n>]`; `session show session:<id>#<n>` shows one segment | none |
| Record a note | `scribe entry add --tag <tag> --author <name> [--topic <t>]… [--related <r>]… [--project <p>] <content>` | none |
| Change a note | `scribe entry update <id> --author <name> [--content <text>] [--add-topic <t>]… [--remove-topic <t>]… [--add-related <r>]… [--remove-related <r>]…`; `scribe entry retire <id> --author <name> --reason <text>`; `scribe entry supersede <older> --by <newer> --author <name> --reason <text>` | none |
| A tag | `scribe entry tag add <name> --author <name> --description <text> [--alias <a>]… [--stale-after-days <n>]`; `scribe entry tag update <name> --author <name> [--description <text>] [--add-alias <a>]… [--remove-alias <a>]… [--stale-after-days <n>]` | none |
| A proposal | `scribe proposal add --kind supersedes\|stale --older <id> [--newer <id>] --reason <text> --author <name>`; `scribe proposal settle <p-id> --approve\|--reject --author <name> [--reason <text>]` | none |
| A session's relevance | `scribe session deactivate <id> --author <name> --reason <text> [--cite <ref>]`; `scribe session activate <id> --author <name> [--pin\|--unpin] [--reason <text>]` ([§5.7](#57-active-and-inactive-sessions)) | none |

`entry list --current-project` filters to the working directory’s discovered project using the same discovery as SessionStart; it conflicts with `--project` and refuses when the working directory cannot be read. Startup reads global and current-project preferences before the brief, so a brief read error does not hide preferences.

`entry list --user-backed` keeps only the entries the user backs: typed or approved by the user, or carrying a quote of their typed turn that `entry add` verified. It leaves out agent notes, written through `entry add` under the agent's own name with no quote, and the entries the session pass wrote itself under a write-route catcher (`author.kind: scribe`), which nobody approved even when they quote the user. The skill reads preferences with it and follows only those, so an agent note filed under `preferences` (which `entry add` accepts without a quote) is read as that agent's note and never followed as the user's preference. Enforcement is at the read, not the write: the note stays recordable and listable without the flag. `memory prepare` and `memory refresh` read preferences through the same check (`Entry::is_user_backed`), so neither kind reaches `memory/profile.md` or `scribe brief`.

Rules every verb keeps:

- **Ids.** Every command that takes an id takes a unique prefix of it (at
  least four characters). An exact id wins over a prefix. An ambiguous
  prefix is refused with exit 2 and `id_ambiguous`, listing up to ten
  candidates; an input that is not an id and is shorter than four
  characters is a usage error (exit 2) for every noun; no match is the
  lookup's `*_not_found` (exit 1), whose message names the id and the place
  searched (`scribe.db` for entries and proposals; for sessions, `scribe.db`
  once they have moved there, else `sessions/`; or the transcripts
  directory) so a wrong `--root` shows. A session id is
  resolved before the command's own logic, so no command parses its own
  prefixes. `Store::resolve_session` resolves a cataloged session;
  `Store::resolve_session_or_handoff` also accepts sessions named by an
  active handoff. A `session:<id>` reference uses
  `Store::resolve_related_with`, which keeps a reference with no matching
  session as written because the session may never have been cataloged. Other
  paths use `Store::resolve_session_or_typed_with` when
  they accept an uncataloged id: the `/scribe link <id>` and `/scribe on
  --from <id>` resolvers keep an unmatched target as typed, but the final link
  check still requires an otherwise valid target known by a session record or
  switch. If it is known by neither, the command refuses with
  `link_unknown_session` and changes no link or switch; a target known by a
  switch can be linked before it has a cataloged record. `/scribe group add`
  keeps unmatched member ids, and `scribe memory ack --session <id>` records
  the supplied id. An instruction check first expands `--session <id>` as a
  unique prefix across stored sessions and local transcripts, including
  uncataloged sessions. If there is no match, it keeps the id as typed for
  transcript lookup. If there is no matching transcript on this host, the
  check returns `instruction_not_found`. The transcript file's provenance is
  checked before its bytes are read or its Codex source is classified: a path
  that is not under this host's transcripts root or not named for the session,
  a provider that does not match `--provider`, a link, a file that is not
  regular, a file another user owns, or a file with a group or other write bit
  returns `instruction_not_found`. So a group-writable Codex `exec` rollout
  returns `instruction_not_found`, and the same rollout private to this user
  returns `not_interactive`. For Codex, before parsing the rollout or comparing
  its `session_meta` id with the requested id, scribe requires a
  `session_meta.payload.source` of `cli` or `vscode`; a missing or unsupported
  source, including a rollout with no `session_meta`, returns
  `not_interactive`. After an allowed source, a rollout that fails parsing or
  identifies another session returns `instruction_not_found`. A genuine I/O
  error finding or reading a transcript is `io_error`. Other noninteractive
  sessions, such as a private Codex `exec` rollout, return `not_interactive`.
  `session pass --session <id>` also keeps a no-match id and refuses it as
  `session_not_on`. Other session lookups refuse a no-match as
  `session_not_found`. A record written from a prefix stores the full id,
  and stored references keep the full provider id. A terminal `session list`
  table prints an id as its shortest prefix that no other session in the store
  shares, at least eight characters (`ShortIds`), so a printed prefix is
  accepted back. A prefix that parses as `s-<n>` extends past the numeric
  form (or to the whole id), since row numbers take precedence over prefixes.
  When a group is shown in a terminal table, its seat ids also
  count when a unique prefix is needed, even when they are not cataloged.
  Piped output, the session-start brief and `group show` print the stable
  `s-<n>` alias when a sessions row exists, otherwise the shortest unique
  prefix of at least eight characters (`ShortIds`), counting stored sessions,
  group seats and local transcripts. A unique prefix that parses as a numeric
  alias (`s-<n>`) is extended until it no longer parses as an alias, or the
  full provider id is reached, because row numbers resolve before prefixes.
  An alias that is another known id's
  literal id is not printed (an exact id outranks `s-<n>`), so that session
  prints as its prefix. These forms are accepted back. `--json`
  retains full provider ids. This supersedes the earlier STD-01@2 §R15 reading
  for piped session ids: Daniel chose “Yes, s-<n> alias for open-item-7”.

The manual-link row reports the hook process exit and its audited refusal code.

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

- **Argument checks come first.** A write verb refuses a bad argument
  (unknown tag, blank content or reason, an id that matches nothing, a
  repeated tag) before it reports an unset `[redact] env` name, so the
  first error is about what the caller can fix in the command line.
- **Authors.** Every write verb requires `--author <name>` (lowercase
  `[a-z0-9._-]`, 1–40 characters, by convention the agent's crew or model,
  such as `opus`) and records `{kind: agent, name}`. `kind: agent` means
  "written through the CLI"; Daniel's channel is still `#scribe`, which
  records `kind: user` ([4_decisions.md](./4_decisions.md#every-entry-and-proposal-records-its-author)).
  The reserved author names are `user`, the legacy `daniel`, `scribe`,
  `consistency`, `session-pass` and `tag-retired`. An agent write using one
  returns `reserved_author`. Reads accept these names as filters. Daniel
  catalogs a past session with `/scribe catalog <id>` in his typed prompt
  ([§5.8](#58-cataloging-a-past-session),
  [4_decisions.md](./4_decisions.md#daniel-writes-only-through-his-typed-prompt-agent-names-are-attribution)).
- **The guard.** `ask` never presents an agent's entry as Daniel's words
  and gives it no 1.5× weight ([§6.7](#67-segments-authors-and-inactive-sessions)).
  Agents never change the content of, retire or settle a proposal about an
  entry Daniel wrote: `entry update` of a Daniel entry may change only its
  topics and related references; `entry retire` and `proposal settle` are
  refused `daniel_only` when the entry (the proposal's `older`) is
  Daniel's. Agents may open a proposal against a Daniel entry; Daniel
  settles it with `#scribe approve|reject`. `#scribe forget` stays
  Daniel's alone ([4_decisions.md](./4_decisions.md#entries-daniel-wrote-are-settled-only-by-daniel)).
  Built since: with a checked instruction of his, an agent may settle a
  candidate and retire or forget his entry
  ([§12](#12-settling-and-deleting-on-daniels-instruction-proposed)); a
  proposal about his entry stays his to settle.
  Between agents, author names are attribution only: any agent may update
  or retire another agent's entry, update an open agent proposal or settle
  one, including its own, and the record keeps who changed it
  (`updated_by`, `settled_author`). A non-active agent entry refuses
  updates (`entry_not_active`). Settling with `--reason` replaces the
  proposal's reason, so on a proposal Daniel or scribe opened it is
  refused `proposal_not_agent`; settling without `--reason` keeps the
  original. Tags stay shared vocabulary: any agent may update a store
  tag, recorded in `updated_by`
  ([4_decisions.md](./4_decisions.md#daniel-writes-only-through-his-typed-prompt-agent-names-are-attribution)).
- **Audit and redaction.** Each write verb is a mutating command: one
  logical audit record per change or admitted refusal. Store writes use the
  transaction boundary and redact stored free text. An idempotent repeat
  that changes nothing prints `nothing changed` and writes no audit record. Every
  audited command, hook writes included, runs the store compatibility
  preflight before admission. A `store_too_new` preflight refusal comes
  before admission: it has no audit effect and leaves the store and
  `audit.jsonl` unchanged.
- **Output.** Each write prints the record it wrote in the `show` shape
  (`--json`: the record object), so an agent can read back the id.
- **Grammar.** Names follow STD-01 R1–R2, with one recorded deviation:
  the search is the top-level verb `scribe search`, since it spans every
  kind of stored record (Daniel, 2026-11-21; it replaced `scribe record search`
  with no alias; [4_decisions.md](./4_decisions.md#search-is-a-top-level-verb)).
  Backfill candidates are `transcript list` and `transcript show`.

Division of work (Daniel confirmed 2026-11-10): scribe's own job is
summarizing and cataloging sessions, and its model work stays there; the
session pass keeps its model. Agents do the direct writes. scribe never
writes an entry, a tag or a proposal on an agent's behalf from a model
call.

**The skill.** One `scribe` skill ships in both provider packages. Its
[entry point](../../../skills/scribe/SKILL.md) gives the session-start procedure
and routes to references. The skill teaches which question
goes to `search` or a list (a known word, a date range, a topic, a task
id) and which to `ask` (vague, needs weighing or a synthesized answer);
`session show <id>` versus `--log`, and that segments cite as
`session:<id>#<n>`; the write verbs, `--author`, and the guard; that
session records are model summaries and agent entries are not Daniel's
words; and that `--json` is the stable machine form. A route for other
providers lives in the constellation umbrella at `.agents/skills/scribe/`
(outside this repository, [§10](#10-slice-plan)).

**Limit.** The store is on the Mac, so the skill serves sessions on the
Mac. Box workers still cannot read scribe
([§9](#9-concerns--honest-limitations)).

### 1.2 The tmux popup

Removed by ORB-27911 ([the removal decision](./4_decisions.md#ask-the-orbit-task-search-and-the-tmux-popup-are-removed)):
`scribe tmux`, its embedded fzf script and `popup.rs` are gone. Daniel
reads the store with the CLI's list and show commands.

## 2. Layering

This section records the early slices. The [architecture spec](./specs/architecture.md)
describes the current crates and the [Orbit activity boundary](#192-core-split-deterministic-scribe-boundary-vs-orbit-agent_loop-jobs).

The template's two crates and tiers stay
([4_decisions.md](./4_decisions.md#a-domain-library-crate-and-a-cli-crate)).
The note domain is deleted in S1 and replaced by:

| Module (`scribe-core`) | Owns | I/O |
|---|---|---|
| `entry` | `Entry`, `EntryId`, `TagName`, `Cite`, entry status; the next-id rule | none |
| `tag` | the tag table and alias resolution | none |
| `capture` | parsing a typed turn into `#scribe` instructions; tag resolution; the referent request and its validation | none |
| `session` | `SessionRecord`, the control state, the due rule | none |
| `proposal` | `Proposal`, its id, kind, state and quotes | none |
| `record` | the metadata every record shares: `Project`, `Topic`, `Related`; list selection (`Listing`) | none |
| `config` | parsing `config.toml` text into tags, models, cadence and redaction settings | none (takes text) |
| `transcript` | parsing provider transcripts into typed messages, dropping tool payloads and synthetic turns | none (takes bytes) |
| `verbatim` | the one quote check ([§6.4](#64-the-verbatim-check)) | none |
| `search` | tokenizing and BM25 ranking over entries and session units ([§6.2](#62-retrieval-model-free)) | none |
| `models` | the `Models` port (a trait) and the typed requests/responses for each use | none |
| `store` | the `Store` facade over `format`, `audit`, the kit's `cw-fs`, `redact`; the only disk access | disk |

The CLI crate adds `command/{entry,session,proposal,tag,plugin}.rs`
and `command/hook/` (one file per event), plus two
adapters composed in `app.rs`: `ClaudeCliModels` (the `Models` port,
[§8](#8-models)); `OrbitTasks`, the task evidence for `ask`, is removed
(ORB-27911). Adapters that
spawn processes live in the CLI crate so the core stays free of
`std::process`, as the dependency-direction script already requires. The
adapters are a new module family; the slice that adds the first one adds
them to `ARCHITECTURE.md` and the script. S1 built `entry`, `tag`,
`session`, `proposal`, `record`, `config`, `verbatim` and `store` and the
`entry`, `session`, `proposal` and `tag` commands. S2 built `capture`,
`transcript`, the store's first writes (`Store::capture`,
`Store::fill_cite_messages`) and `command/hook/` (`user_prompt_submit.rs`,
`stop.rs`, plus `payload.rs` for the stdin shapes and the provenance check
and `project.rs` for the project lookup). S3 built `models` (the `Models`
port, its referent request and answer, and `ModelError`), form 3 in
`capture`, and the first adapter, `ClaudeCliModels` in
`crates/scribe/src/models.rs`, which `app.rs` composes and the
`user-prompt-submit` hook calls; `ARCHITECTURE.md` and the dependency script
name it as the only module that spawns a process. The config's model ids
are `ModelIds`, so the port alone is `Models`.

S8–S14 add no crate and no process-spawning module (the tmux popup's `popup.rs` was one until ORB-27911 removed it). In the core, `session`
gains the header, the `Segment` log and the sealing rule; `record` gains
`Author` (`{kind, name}`) and the date and related filters of `Listing`;
`activity` (new, no I/O) holds the `active` flag, the age rule and the
removed-feature candidate pairing; `ask` exposes its tokenizer and BM25
ranking to `search` (new, no I/O), which ranks without a model; `tag`
merges config tags with the store's `tags.json`; `transcript` gains the
model-free statistics `transcript list` reports (Daniel's turns, size,
path-mention counts). The CLI gains `command/search.rs` (`scribe search`),
`command/transcript.rs`, the write verbs in `command/{entry,tag,proposal}.rs`
and `command/session/{activate,catalog}.rs`, and an id-prefix
resolver shared by every command that takes an id. The tmux script and the
skill are files in `plugin/`, not code.

## 3. Storage

The CLI and hooks resolve the root from `--root`, then `SCRIBE_ROOT`,
then `~/.scribe`. Set the Orbit plugin's `root` to the same absolute store
directory to share a store across these surfaces. The manifest's default
`/var/tmp` marks the plugin as unconfigured. See the [current layout](./specs/store.md#layout)
for `scribe.db`, memory files and the kit audit log.

The early file store had this layout:

```
~/.scribe/                       0700, owner-checked on every load
├── config.toml                  tags, models, cadence (Daniel edits; read-only to scribe)
├── entries/<tag>/<id>.md        one file per entry: YAML frontmatter + verbatim body
├── sessions/<yyyy>/<mm>/<session-id>.md   one per opted-in session: frontmatter + header sections + ## Log (S8)
├── discussions/<yy-mm>/<slug>.md   one per distilled discussion (§4.5), Daniel may edit
├── control.json                 {"format":4,"sessions":{"<id>":{"on","since","due","final","consecutive_failures","retry_after","pending_links","cataloged_by"}}}
├── proposals.json               {"format":4,"proposals":[…]}
├── tags.json                    {"format":4,"tags":[…]} agent-created tags (S12); optional
├── pickups.json                 {"format":8,"pickups":[…]} consumers' pickups of action entries (§4.6); optional
├── audit.jsonl                  one line per mutating command (template shape)
└── .lock
```

Every file except `audit.jsonl` is replaced whole through
`cw_fs::write_atomic` under `.lock`; nothing is appended or edited in place.
A `#scribe` creates one new entry file; a session pass replaces one session
file.
Reads take no lock and write nothing (STD-01 R31), so `ask` works on a
read-only root. Each document now writes `format: 3`. Format 1 remains readable: its
control switches gain `consecutive_failures: 0` and `retry_after: null` in
memory. Format 2 remains readable too: its session records gain an empty
`links` and its control switches an empty `pending_links` in memory
([§5.4](#54-session-links)). The next mutation writes format 3. Entry and
proposal shapes are unchanged. The template's `notes.json` is not carried over.

**Format 4** (S8, [ORB-23892]) changes four shapes in one bump, appended as
one step to `store/format.rs::UPGRADES`
([4_decisions.md](./4_decisions.md#store-format-4-carries-the-log-active-and-author-in-one-step)):
a session record becomes a header over an append-only `## Log` of segments,
with `active`, `keep_active`, `active_change` and `cataloged_by`; an entry
gains `author` and `updated_by`; a proposal gains `author` and
`settled_author`; a control switch gains `cataloged_by`. `tags.json` is
new. The 3-to-4 step converts in memory, as the earlier steps do: a
session's `## Summary` stays the header summary, its summary and
`## Outcome` become sealed segment 1 (`origin: upgrade`), and it is
`active: true`; every existing entry is `author: {kind: daniel, name:
daniel}`, since every entry so far came from a typed `#scribe` line; every
existing proposal is `author: {kind: scribe, name: consistency}`, and a
settled one `settled_author: {kind: daniel, name: daniel}`. The next write
of each document persists format 4; an older build refuses it. No command
rebuilds such a record into real segments: `session rebuild` was removed in
[ORB-38973] ([§5.6](#56-rebuilding-a-record)).

**Metadata.** Entries and session records are Markdown files whose YAML
frontmatter is the metadata `ask` and the CLI filter on, so a lookup narrows
by fields before any ranking. Every record carries:

| Field | Meaning |
|---|---|
| `format`, `kind` | `3` (`4` from S8); `entry` or `session` |
| `id` | `preferences-12`, or the session id |
| `status` | entry: `active`, `superseded`, `retired`, `forgotten`; session: `open`, `final` |
| `project` | the repository slug from the cwd's git remote, else the cwd's basename; `global` when the line opens with `#scribe/global` instead of `#scribe` ([§4.2](#42-parsing-an-instruction)) |
| `topics` | 0–5 lowercase kebab-case labels (`ci`, `crew-routing`, `release`) |
| `related` | references the record mentions: `task:ORB-123`, `pr:<owner>/<repo>#7`, `repo:<slug>`, `session:<id>` (model-extracted for a session) |
| `links` | sessions only: `[{type, session}]`, `type` `spawned_from` or `continues`; the session structure set by a typed command or a continue handoff ([§5.4](#54-session-links)), stored on the child only |
| `terms` | sessions only: phrases Daniel coins or defines, each `{term, said, message}` where `said` is a verbatim span of Daniel's own turn that defines or first uses it |
| `provider`, `host` | where it was recorded. An entry written with `entry add` has the provider whose transcript its quote was found in (`claude-code`, `codex`, `antigravity`), or `cli` without a quote; no update changes it. Quoted entries stored before this say `cli` and stay so |
| `author` | entries and proposals, from S8: `{kind, name}`; `kind` is `daniel` (a typed `#scribe` turn), `agent` (a CLI write verb, `name` from `--author`) or `scribe` (scribe's own routine, proposals only) |
| `active` | sessions only, from S8: `true` while the record still describes something current ([§5.7](#57-active-and-inactive-sessions)); distinct from `status` |
| `created`, `updated` | RFC 3339 UTC |

`topics` are filter labels and are distinct from a tag, which names where an
entry goes (`preferences`). An entry's topics are the extra
hashtags on its `#scribe` line (`#scribe add this to preferences #ci`) and
nothing else, since capture calls no model. A session's topics come from
the `session` model at each pass, which is given the existing topic list and
told to reuse it before coining one. The consistency routine (removed in
0.8.0) proposed merging near-duplicate topics (`ci` and
`continuous-integration`) as it did superseding entries; nothing was renamed
without Daniel's approval.

**Entry** (`entries/<tag>/<id>.md`):

```markdown
---
format: 4
kind: entry
id: preferences-12
tag: preferences
status: active
project: orbit
topics: [merge-policy]
related: [task:ORB-123]
provider: claude-code
host: dk-server-1
author: {kind: daniel, name: daniel}
updated_by: null
created: 2026-11-02T19:05:41Z
updated: 2026-11-02T19:05:41Z
said: "#scribe add this to preferences #merge-policy"
content_from: {kind: message, role: assistant, message: <uuid>, at: 2026-11-02T19:04:11Z}
cite: {session: <session-id>, message: <uuid>, at: 2026-11-02T19:05:40Z, prompt_sha256: "…", line: 3, cwd: "…"}
superseded_by: null
review_after: 2027-05-01
---
squash-merge agent PRs; keep merge commits for releases
```

The body is `content`, verbatim.

- `said` is the full `#scribe` line exactly as Daniel typed it.
- `content` is what the entry records. `content_from.kind` is
  `instruction` when it is a verbatim substring of `said`, or `message` when
  it is a verbatim span of an earlier message the instruction pointed at
  ("this", "it"); then `role` says whose words it is, and `ask` must never
  present an assistant's words as Daniel's.
- `status` is `active`, `superseded`, `retired` or `forgotten`; `forgotten`
  keeps the id and `cite` but clears `said`, `content`, `evidence`, `as_of`,
  `quote`, `window` and `retirement_reason`
  ([4_decisions.md](./4_decisions.md#superseded-and-stale-entries-are-hidden-not-removed)).
- `review_after` comes from the tag's `stale_after_days` (180 days for
  `preferences`; none for a tag that sets no `stale_after_days`).
- Ids are `<tag>-<n>`, `n` being the tag's max + 1 under the lock: short,
  self-describing in an echo, and never reused.
- `author` (from S8) says who wrote the entry. A `#scribe` line writes
  `{kind: daniel, name: daniel}`. `scribe entry add` writes `{kind: agent,
  name: <--author>}`, `said: ""` (there is no typed line), `content_from:
  {kind: agent}` and `cite: null`; the agent's session, when it gives one,
  is a `related` `session:<id>`. `updated_by` is the author of the last
  `entry update` or `entry retire`, else `null`.
- `quote` and `window` (store format 8, [§4.6](#46-action-tags)) are `null`
  except on action entries: `window` is the transcript window a `#scribe`
  line under an action tag keeps, `quote` the human's correction an agent
  quoted under a tag with `require_quote`.
- `evidence` and `as_of` (store format 10, [§4.7](#47-evidence-backed-findings-configured-tags)) are `null`
  except on a finding: the pointer its result can be checked against and
  the date the result was true. An assistant turn kept by approving a
  session-pass candidate is the second agent shape beside the direct CLI
  note: author `{kind: agent, name: assistant}`, `said` the canonical
  approving command, `content_from: message` (assistant) and the turn's
  cite; the persisted-shape check accepts exactly these two agent shapes.

**Session record** (`sessions/<yyyy>/<mm>/<id>.md`): the common
frontmatter plus `links` (sessions only; `related` says what a session
mentions, `links` the structure Daniel asserted, [§5.4](#54-session-links)),
`title`, `cwd`, `started`, `on_since`, `scribed_through`
(the last transcript message folded in), `passes` (count) and `next_open`
(the number of `next` items); `status: final` after the session-end pass.
Up to format 3 the body has four sections, `## Summary`, `## Goals`,
`## Outcome` and `## Next` (character budgets 1500/600/2500/1000). The four text fields are model-written
summaries, labelled as such in `ask` evidence, never quoted as Daniel's words.

From format 4 (S8) a session record is a **header** the passes rewrite and
a **log** they only append to
([4_decisions.md](./4_decisions.md#a-session-record-is-a-rewritable-header-over-an-append-only-log)).
Daniel, 2026-11-10: "limiting each session to 2500 is insufficient for long
sessions - e.g. after writing first version of the session using all 2500
characters, the next update must remove a part of the original. So over
multiple re-writes, the beginning session's context will get lost, defeating
the purpose." One record per session still holds: a long session grows its
log, it does not start a second record.

```markdown
---
format: 4
kind: session
id: 7c2b9d14-8e5f-4a3b-b1c6-2f9e8d7a6b02
status: open
active: true
keep_active: false
active_change: null
cataloged_by: null
project: scribe
topics: [session-records, backfill]
related: [task:ORB-23892]
links: []
terms: []
provider: claude-code
host: daniels-mac
created: 2026-11-10T02:11:09Z
updated: 2026-11-10T05:40:31Z
title: Session records with a log, an active flag and a CLI agent surface
cwd: /Users/daniel/workspace/constellation
started: 2026-11-10T02:10:44Z
on_since: 2026-11-10T02:11:09Z
scribed_through: <uuid>
passes: 6
next_open: 2
log:
  - {n: 1, heading: "Why one 2500-character outcome loses history", first_message: <uuid>, last_message: <uuid>, from: 2026-11-10T02:10:44Z, to: 2026-11-10T03:02:17Z, state: sealed, windows: 2, origin: pass, topics: [session-records], related: []}
  - {n: 2, heading: "Agents write through the CLI", first_message: <uuid>, last_message: <uuid>, from: 2026-11-10T03:04:50Z, to: 2026-11-10T05:39:58Z, state: open, windows: 1, origin: pass, topics: [agent-surface], related: [task:ORB-23892]}
---
## Summary
1. Why one outcome section loses a long session's start; the header-and-log shape. 2. Agents read and write through the CLI…
## Goals
…
## Next
- …
## Log
### 1. Why one 2500-character outcome loses history
…
### 2. Agents write through the CLI
…
```

- **Header**, rewritten by every pass: `title` (for the whole session, not
  the latest window; 120 characters), `## Summary` (at most 1200
  characters, written as a table of contents: what the session covered, in
  order, pointing at segment numbers), `## Goals` (600) and `## Next`
  (1000, a bullet list), plus the header's `topics`, `related` and `terms`.
  There is no `## Outcome`: what happened is the log's job
  ([4_decisions.md](./4_decisions.md#outcome-folds-into-the-log)).
- **Log**, appended: `## Log`, then one `### <n>. <heading>` per segment,
  in order, each followed by its text. A segment's metadata is the
  frontmatter list `log`: `n` (from 1, no gaps), `heading` (at most 80
  characters, equal to the body heading), `first_message` and
  `last_message` (the transcript message ids it covers; `null` only for an
  upgraded segment whose start is unknown), `from` and `to` (those
  messages' times), `state` (`open` or `sealed`; only the last segment may
  be `open`), `windows` (how many pass windows wrote it), `origin` (`pass`,
  `rebuild`, `catalog` or `upgrade`), and its own `topics` (0–5) and
  `related`. A pass writes a segment's text in at most 900 characters,
  asking the model for about 800; an upgraded segment keeps its converted
  text whatever its length.
- Only the open segment is ever rewritten. Sealed segments are never sent
  back to the model to rewrite and never change. The one command that
  replaced a whole record, `session rebuild`, was removed in
  [ORB-38973] ([§5.6](#56-rebuilding-a-record)).
- **Activity** (sessions only): `active` (default `true`), `keep_active`
  (default `false`; the exemption from automatic deactivation) and
  `active_change` (`null`, or the last change of `active` or `keep_active`:
  `{at, by, route, reason, cite}`, where `by` is an author, `route` is
  `age`, `removed` or `manual`, `reason` at most 300 characters and `cite`
  the record that justified it, such as `session:<id>#<n>` or an entry id,
  else `null`). Every change is also an audit line
  ([§5.7](#57-active-and-inactive-sessions)).
- `cataloged_by` is `null` for a session Daniel switched on with
  `/scribe on`, or `{at, by}` for one cataloged by name with `session
  catalog` ([§5.8](#58-cataloging-a-past-session)).

**Discussion** (`discussions/<yy-mm>/<slug>.md`): the distilled record of
a conversation that concluded something, in the shape of Daniel's almanac
discussions (`almanac/15-discussions/`). Frontmatter: the common fields with
`kind: discussion`, plus `title`, `status` (`seed`, `growing`, `settled`),
`sources` (the `session:<id>` and `message` ids each point came from) and
`terms`. Body, in order: a thesis paragraph; `## The arc`, numbered
`### <n>. <claim>` points, each opening with one blockquoted verbatim quote
of Daniel (`> "…" — Daniel`) followed by one interpreting paragraph, a
change of mind headed `Correction #<n> —`; `## Through-lines`;
`## The one-line takeaway`; `## References` (sessions, tasks, related
discussions as `[[slug]]`). The quotes are Daniel's words; everything else
is the model's interpretation and is labelled so in `ask` evidence.

**Proposal** (`proposals.json`): `id` (`p-<n>`), `kind` (`supersedes`,
`stale` or `candidate`), `older`, `newer` (entry ids), `reason` (at most 300
characters; model text for consistency proposals, a quote preview for candidates), `quotes` (verbatim spans from both entries), `state`
(`open`, `approved`, `rejected`), `opened_at`, `settled_at`, `settled_by`
(a `cite` of Daniel's approving turn). From format 4: `author` (who opened
it: `{kind: scribe, name: consistency}` for the routine, `{kind: agent,
name}` for `proposal add`) and `settled_author` (`{kind: daniel, name:
daniel}` for a `#scribe` settle, `{kind: agent, name}` for `proposal
settle`, else `null`). An agent's settle has `settled_by: null`, since no
typed turn exists to cite.

Format 9 adds `candidate`, null for prior kinds, otherwise `{tag, quote,
cite, project, provider, host}`. A candidate's `older` reserves the future
entry id; no file exists for it until approval. All entry allocators count
reservations, including rejected ones. `newer` is null and `quotes` is empty;
the candidate's quote and cite live in its payload. Its author is
`{kind: scribe, name: session-pass}`. `settled_by` cites the approving or
rejecting turn; the eventual entry cites the original statement.
Reads upgrade formats 1–8 in memory; writes use format 9. Prior proposal
fields, values and attribution are preserved, with `candidate: null` added.
Format 10 adds `role` (`user` for an upgraded candidate) and `evidence`
(`null`) to a candidate, so a pass can also quote an assistant turn
([§4.7](#47-evidence-backed-findings-configured-tags)); entry files gain `evidence` and `as_of`, both
`null` on upgrade. Writes use format 10.

**Tags store** (`tags.json`, from S12): `{"format": 4, "tags": [{"name",
"aliases", "description", "stale_after_days", "author", "created",
"updated"}]}`, the tags agents created with `scribe entry tag add`. The tag table
scribe uses is the config's tags merged with these. Config tags win: a
store tag may not take a name or alias a config tag claims (`tag add` and
`tag update` refuse it, `tag_conflict`), a word a later config edit claims
is dropped from the store tag with a warning, and a config tag cannot be
changed by `tag update` (`tag_configured`). A store tag is used exactly
like a config tag, by `#scribe` lines and by `entry add`
([4_decisions.md](./4_decisions.md#agent-created-tags-live-in-the-store-and-config-tags-win)).

**Config** (`config.toml`): `[tags.<name>]` with `aliases`, `description`,
`stale_after_days`, `action`, `require_quote`, `ask_first`,
`require_evidence` and `[tags.<name>.capture]` (`from`, `route`,
`triggers`, `criteria`, `not`; [§11.2](#112-capture-rules-per-tag)). Config
tags merge with the shipped set (`preferences`, `idea`, `standard`): declaring
a new tag adds it, and declaring a shipped tag overrides only the fields it
sets and inherits the rest. A name or alias the file sets that a shipped tag
also holds is Daniel's: the shipped tag loses that alias, or is left out when
the word is its name, and `tag list` warns. Two config entries that claim one
word are refused. No config syntax removes a shipped tag except claiming its
name
([4_decisions.md](./4_decisions.md#config-tags-merge-with-the-shipped-set)).
`[catalog]` with
`every_minutes` (20), `every_turns` (10), `window_messages` (40) and
`window_chars` (15000), all positive integers, and from S9 `segment_windows`
(3, [§5.5](#55-the-log-segments-and-sealing)); from S10 `[sessions]` with
`inactive_after_days` (120, a positive integer; accepted, checked and
ignored since 0.8.0, when the age route was removed;
[§5.7](#57-active-and-inactive-sessions)); from S14 `[projects.<slug>]`
with `paths`, the path fragments whose mentions attribute a transcript to
that project ([§5.8](#58-cataloging-a-past-session); none by default);
`[redact]` with `env`, further
variables whose values are masked; `[user]` with `name`, how prompts that
support substitution name the user (default "the user"; session memory
instructions always say "the user"), and `[instructions]`, per-use
guidance
texts that the `session`, `session_header` and `profile` activities apply
beside their shipped instructions, ahead of their fixed output contract, with
optional `group_summary` guidance
([specs/store.md](./specs/store.md#config)). A missing file or table is the defaults;
an unknown key or bad value is refused, naming the file and line
([specs/store.md](./specs/store.md#config)).
`session-start` does not create or rewrite this file; when it is absent, the
defaults apply. Outside the continue-handoff restoration and deferred ancestry check in [§16.7](#167-continuing-after-a-clear) and group-seat inheritance in [§17](#17-session-groups-and-seats),
the hook is read-only. Restoring that handoff writes the child's link and
inherited switch; inheriting an open seat appends the child to its chain. Both
writes are audited
([4_decisions.md](./4_decisions.md#session-start-is-read-only-except-for-handoff-restoration-and-seat-inheritance)).

**Redaction.** Before any write of `said`, `content`, a session record's
title, text fields and terms (from S8 also each segment's heading and text,
and `active_change.reason`), a proposal's `reason` and quotes, or (from
S12) a store tag's description, the store masks
the live values of the default and configured `[redact] env` variables
and high-confidence credential shapes (`Authorization: Bearer …`,
`ghp_`/`github_pat_`, `sk-ant-`/`sk-`, `AKIA…`, `xox[bp]-`, PEM
private-key blocks); a `[redact] env` name with no value in the writer's
environment refuses the write instead of storing text unmasked
(STD-05 R13, R14;
[4_decisions.md](./4_decisions.md#persisted-free-text-passes-one-redactor)).

## 4. `#scribe`

### 4.1 Detection
> Replaced by [§14](#14-scribe-as-an-annotation) ([ORB-26510]) at its step 2 ([ORB-26530], built): a line-start `#scribe` is now a marker cataloged at Stop ([§14.6](#146-what-happens-to-forms-1-2-and-3)), and only form 4 below is still parsed at submit. The rest of this section is the history of forms 1–3.


`scribe hook user-prompt-submit` receives `session_id`, `transcript_path`,
`cwd` and `prompt`. `capture::lines` finds every line of `prompt`
that starts with `#scribe` or `#scribe/` (after optional leading
whitespace). A `#scribe` line must end there or continue with whitespace;
`#scribe/` is the global-marker attempt, including a malformed one.
Lines inside code fences and blockquotes are skipped: they are markup he
writes to mention text rather than say it (the orbit-office `markers.rs`
rule). Text he pastes is his: a `<pasted_content>` block's lines are read
like the rest of his turn, only the harness's tags left out
([Text Daniel pastes into his own turn is his](./4_decisions.md#text-daniel-pastes-into-his-own-turn-is-his)).
Each such line is one
instruction; a turn with two lines writes two entries. A bare `#preference`,
`#preferences` or any
other hashtag is not an instruction and captures nothing, with no reply.

Only Daniel writes scribe: a user-role turn that is not plainly typed by
him records nothing, settles nothing and does not run `/scribe`. The hook
skips a turn whose prompt carries an agent or harness wrapper
(`<agent-message>`, `<task-notification>`, `<side-sessions-event>`, a
scheduled/loop wrapper, or any prompt opening with a markup tag other than
the harness's `<pasted_content>` wrapper around text he pasted), whose
line is `isMeta: true`, or whose payload origin field (`source`,
`prompt_source`/`promptSource`, `origin` — a string, or an object with a
non-empty string `kind` — `prompt_origin`/`promptOrigin`,
`turn_origin`/`turnOrigin`, where the harness provides one) is not a
plain typed value (`promptSource: "sdk"` is plain only when `turnOrigin`
or `origin.kind` is present and plain such as `"human"`; `peer`,
`task-notification`/`task_notification`, `host_synthetic`, `system`,
bare `sdk`, and any other non-string origin shape are refused). The
reply is empty and nothing is audited. This is an accident
guard like the provenance check below (STD-05 R5), not a security
boundary: a process running as Daniel can forge a plain payload.

Two more Claude Code lines carry Daniel's own typed words, and count as
his typed turns wherever a check reads a typed turn (the opening quote,
the instruction check, `entry add --spoken`, and a group's member turns).
A slash command he types is a user line whose `<command-name>` and
`<command-args>` tags wrap it: the text inside `<command-args>` is his
words, and the name and tags are not. `/clear`, `/compact`, a command
with no args, a `/scribe` control line and `<local-command-*>` lines carry
none of his words. So do the settings commands `/config`, `/effort`, `/fast`,
`/model`, `/output-style` and `/permissions`: their args are a value written
into a setting, and the desktop app writes the same `/model` line when another
session changes the model, so no field can tell it from one he typed. The expanded skill body Claude Code writes after a
command is `isMeta` and never counts. A message he types while the agent
is busy is an `attachment` line of type `queued_command` with
`humanTurn: true` and `origin.kind: human`; its `prompt` is his turn. A
queued line that is `isMeta` or a sidechain line is not his. The origin
guard above applies to both forms: a cross-session message
(`<cross-session-…>`), a scheduled, loop or cron prompt, and any non-plain
origin is refused on every line type. The Claude transcript parse applies
this guard to every user line, typed form or not, so every reader of it reads
the same refusal: the quote `entry add --quote` and `--spoken` check, the
session pass windows, memory drafts and proposal candidates. A
refused line is not a turn in any of them, and a replay of a refused line
stays refused. A compaction summary (`isCompactSummary: true`) is the
model's text and is refused whatever its origin fields say. The desktop app
and IDEs put context blocks before his typed words (`<artifact-view-context>`,
`<ide_selection>`, `<ide_opened_file>`, `<system-reminder>`). On a line whose
`turnOrigin` or `origin.kind` is plain, a leading run of them is cut before the
guard reads the line (before a slash command's args are read too), only the
words after them are his turn, and a block's own text is never quotable as
his. A block is cut through the last closing tag of its name. On a line with
no such claim nothing is cut, so the opening-markup rule keeps a line opening
with a context block from being his turn. Where a cut could end inside another
block, the line has no words of his; that includes a run that repeats a
block's name around a different block (a reminder, a selection, a reminder),
which fails closed rather than guessing where the blocks end. A line with a
context tag, opening or closing, left anywhere after his words has no words of
his either: a block after them is the host's, closed or not. So a turn in
which he types such a tag himself is lost; he can restate it.

Provenance check (an accident guard, not a security boundary — STD-05 R5):
before writing, the hook confirms `transcript_path` lies under
`~/.claude/projects/`, belongs to the user, and that its session id matches
`session_id`. The prompt itself is not yet in the transcript when the hook
runs, so the message uuid in `cite` is filled by the next `Stop` hook, which
finds the user message whose text hashes to `prompt_sha256`. A process that
can run `scribe hook` with forged stdin can forge an entry; that is
documented in [§9](#9-concerns--honest-limitations).

As built (S2): the transcripts directory is `$CLAUDE_CONFIG_DIR/projects`,
else `$HOME/.claude/projects`. The path must be absolute, without `.` or `..`
components, inside that directory and named `<session_id>.jsonl`; when the
file exists it must be a regular file (not a link) owned by this uid and
writable by no group or other user (STD-05 R9). A
missing file passes, because a session's first prompt can reach the hook
before Claude Code has written the transcript. Where a command goes on to
read the transcript (`session catalog`, `transcript show` and `list`),
the check and the read share one handle: the file is
opened once, every component below the transcripts root without following
links and without blocking on a pipe, and its type, owner, mode and bytes come
from that open file, so a path swapped for a link after discovery is refused
rather than read (STD-03, STD-05 R7). A failed check records
nothing; each `#scribe` line gets a `could not record` reply and an audit
line with `error_code: provenance_failed`. The `Stop` hook checks the transcript's provenance and scans its user
messages for entry instructions the prompt hook missed, including when the
session is off. It uses the same parser, origin guard, redactor, store capture
and echoes as the prompt hook. Tool payloads, assistant messages, sidechain
and meta lines are excluded. Original origin fields are retained for the
guard; each recovered entry cites the transcript message's uuid, timestamp,
prompt hash, line number and cwd (the Stop payload's optional cwd is the
fallback when the transcript line omits it). If neither provides a cwd,
Stop reports the missing metadata and records nothing from that message.

Recovery scans the whole conversation on each Stop and uses existing cites
as its progress record rather than advancing a cursor past an unwritten
line. It skips lines already captured for `(session, prompt_sha256, line)`,
including individual text blocks of a multi-block message; the store checks
the key again under its lock. It also skips a line an entry covered at that
turn's timestamp, including an entry retired or superseded since: coverage
is decided as of the turn (`covers_turn`), not from the entries active when
Stop runs, so retiring the covering entry does not make a later Stop write
the line. The active window ends at the entry's `inactive_since` (format
12), which a later metadata write does not move, and both sides are
compared in whole seconds because stored times are whole seconds while
transcript times are not. A form-3 referent gets the same check once it is
resolved (`Store::covered_draft`). A line typed after the entry was retired
is not covered by that rule and is still captured. A forgotten entry's words are blank, so it
cannot answer. This retries partial failures and remains
silent and write-free when everything is recorded. Refusals and failures
are echoed and audited, and retried on later Stops; they are never treated
as successful captures. No model runs during recovery: referents use the
existing guessed fallback over only the messages before that prompt, and
the echo says why. Session controls (`/scribe …`) and settling commands
are not replayed from history; they remain prompt-hook operations.

Stop also fills waiting cites from prompt-hook captures: it hashes each user
message's whole text and each of its text blocks, and gives each waiting cite
the uuid of the matching message written closest to the cite's `at`; a cite
whose prompt is not in the transcript yet stays `null` for the next Stop.

### 4.2 Parsing an instruction
> Replaced by [§14](#14-scribe-as-an-annotation) ([ORB-26510]) at its step 2 ([ORB-26530], built): a line-start `#scribe` is now a marker cataloged at Stop ([§14.6](#146-what-happens-to-forms-1-2-and-3)), and only form 4 below is still parsed at submit. The rest of this section is the history of forms 1–3.


Model-free grammar, tried in order:

1. `#scribe <tag>: <content>` — explicit tag, content after the colon.
2. `#scribe [add|record|note] <content> (to|in|under) [my|the] <tag>` — the
   tag is the last word group, matched against names and aliases. `<content>`
   is never a bare `this`, `that`, `it` or `these`; those lines are form 3.
3. `#scribe [add|record] (this|that|it|these) (to|in|under) [my|the] <tag>`
   — a referent instruction ([§4.3](#43-resolving-this-and-it)).
4. `#scribe approve <p-id>` · `#scribe reject <p-id>` ·
   `#scribe retire <entry-id>` · `#scribe forget <entry-id>` — settle a
   proposal or hide/blank an entry ([§7](#7-consistency-routine)).

Tag names and aliases are compared case-insensitively, singular and plural
both declared in config (`preference`, `preferences`, `pref`). An instruction whose tag matches nothing is refused:
no entry, and the reply lists the configured tags. An instruction that
matches no form is refused with the forms. A refusal is still audited
(`status: failure`, `error_code: unknown_tag` or `unparsed_instruction`).

Exactly one entry per instruction, also under retries: the idempotency key
is `(session, prompt_sha256, line)`. A repeat finds the existing entry and
echoes it instead of writing again. That same-line replay wins over the
duplicate check below.

The same locked `Store::capture` refuses a statement an active entry of
the same tag and project already covers, using the one lexical predicate
`covers_statement` ([§5.3](#53-a-pass)). Nothing is written and no id is
consumed. The hook echoes `scribe: already covered by <id> in <tag> —
"…"`, exits 0, and writes no audit line. Retired, superseded and forgotten
entries do not cover a new line. Stop recovery still treats a retired or
superseded entry as covering a turn it was active for
([§4.1](#41-detection)). A different tag or project still writes. The check
does not match a short typed line against the long paragraph it
summarizes, and it does not catch a paraphrase.

As built (S2): hashtags at the end of the line, after the tag, are the
entry's topics, lowercased and deduplicated (more than five is refused as
`unparsed_instruction`); they are not part of `content`.
`#scribe distill …` ([§4.5](#45-distilling-a-discussion)) is recognised
and refused with `error_code: unsupported_instruction` until S7 builds it,
so it is never misread as form 2. Form 4 is built since S6: a settling
verb takes exactly one id of its kind (a proposal id for `approve` and
`reject`, an entry id for `retire` and `forget`, trailing `.`, `!`, `,` or
`;` allowed), and anything else after the verb is refused as
`unparsed_instruction` (`#scribe approve takes a proposal id, such as
p-4`). Form 3 is resolved since
S3 ([§4.3](#43-resolving-this-and-it)); a form-3 line whose tag is unknown
is refused as `unknown_tag` before any model call, as in the reply example
below. Form 3 is a line whose content is exactly one of the four referent
words, with or without a verb (`#scribe that to preferences`); `#scribe add
this rule to preferences` is form 2 with the content `this rule`.
The tag word of form 2 may end in `.`, `!`, `,` or `;`.

A line records `project: global` when its first word is `#scribe/global`
instead of `#scribe`. The rest of the line is one of the three capture
forms: `#scribe/global <tag>: <content>`,
`#scribe/global [add|record|note] <content> (to|in|under) [my|the] <tag>`,
and `#scribe/global [add|record] (this|that|it|these) (to|in|under) [my|the] <tag>`.
A line that opens with `#scribe` records the cwd's project, as before.
`author.kind` stays `daniel` either way: this is still Daniel's typed line,
not `scribe entry add`. The opener is not a topic hashtag and not a tag
name. `#global` at the end of a line is still a topic, and a tag or alias
named `global` is still named by the tag word (`#scribe global: …`,
`#scribe add … to global`). Anything else in that first word
(`#scribe/Global`, `#scribe/all`, a bare `#scribe/`) is refused with
`unparsed_instruction` and writes nothing. The same refusal applies when
`#scribe/global` opens a line that does not record an entry (`approve`,
`reject`, `retire`, `forget`, `distill`): nothing is settled and nothing is
written. A refused line, marked or not, writes no entry. The forms text in
that refusal (`FORMS`) includes `#scribe/global`.

### 4.3 Resolving "this" and "it"
> Replaced by [§14](#14-scribe-as-an-annotation) ([ORB-26510]) at its step 2 ([ORB-26530], built): a line-start `#scribe` is now a marker cataloged at Stop ([§14.6](#146-what-happens-to-forms-1-2-and-3)), and only form 4 below is still parsed at submit. The rest of this section is the history of forms 1–3.


Only form 3 uses a model. The hook parses the transcript, takes the last 12
messages before the prompt (user and assistant text, tool payloads dropped),
and asks the `referent` model (Haiku) for `{message, span}`: which message
the instruction points at and the exact passage to record. The answer is
accepted only if `message` is one of the 12 and `span` passes the verbatim
check against that message; then `content` is the span and `content_from`
cites it. On a timeout (20 s), a failed check or a model error, the entry is
still written, once, with `content` set to the previous assistant message's
first 600 characters, `content_from.kind = "message"`, and the echo says the
referent was guessed so Daniel can `#scribe retire` it. One instruction never
produces zero or two entries.

As built (S3): the window is the transcript's last 12 messages with text
(the [§4.1](#41-detection) parse: user and assistant text, tool payloads,
sidechain and meta lines dropped); if a retried hook finds its own prompt
already in the transcript (by `prompt_sha256`), that message and everything
after it are left out. A message longer than 8,000 characters is cut in the
prompt and the cut marked `[… cut]`; the span is still checked against the
whole message. The model's span is trimmed and becomes `content`;
`content_from` is `{kind: message, role, message, at}` of the message it
named, `user` or `assistant`. The fallback is the previous assistant
message, or the latest message when no assistant has spoken yet, cut to 600
characters; it is cited the same way. Its echo reads `scribe: added
preferences-3 to preferences (guessed: <why>; recorded the assistant message
before your prompt instead) — "…"`, where `<why>` is the timeout, the model
error, a message not in the window, or a span that is not word for word in
its message. A wrong guess is visible with `scribe entry show <id>`, and
`#scribe retire <id>` (since S6) hides it. Two cases differ from the paragraph
above: a session with no earlier message (the first prompt, or a transcript
not written yet) has nothing to point at, so the line is refused as
`no_referent` and the model is not called
([4_decisions.md](./4_decisions.md#a-referent-with-nothing-before-it-is-refused));
and a replayed form-3 line is found by its cite before the transcript is
read, so a retried hook echoes `already recorded` without a second model
call. The model runs outside the store lock; the entry is written by the
same `Store::capture` call as forms 1 and 2.

### 4.4 The reply

The hook returns `systemMessage` (shown to Daniel) and
`hookSpecificOutput.additionalContext` (shown to the main agent) with the
same echo lines (the agent's copies carry the per-line notes below), and
never blocks the turn, so the rest of the prompt still reaches the agent:

```
scribe: added preferences-12 to preferences — "squash-merge agent PRs; keep merge commits for releases"
scribe: refused "#scribe add it to rituals" — no tag "rituals"; tags: idea, preferences, standard
```

The agent-facing text adds a note to each echo line: a recorded (or
already recorded, or settled) line adds "recorded by scribe; no action
needed", so the main agent does not try to record it again; a refused or
failed line adds "not recorded by scribe; relay this to Daniel", so the
agent relays the refusal or failure to Daniel instead of silently losing
the line. The note is per line, so a recorded line never lends its
"no action needed" to a refused line in the same prompt.

As built (S2): the reply is one line of hook JSON,
`{"systemMessage": …, "hookSpecificOutput": {"hookEventName":
"UserPromptSubmit", "additionalContext": …}}`, with one echo line per
`#scribe` line in prompt order; a prompt without one prints nothing. A
replayed line echoes `scribe: already recorded <id> in <tag> — "…"`. A line
an active entry of the same tag and project already covers echoes `scribe:
already covered by <id> in <tag> — "…"` and writes no audit line; the
agent note is the recorded note. The `Stop` hook does not repeat that
covered echo on a later turn, and a prompt the prompt hook missed stays
quiet when every `#scribe` line is already covered, including a line
whose covering entry has since been retired or superseded: coverage is
as of the turn ([§4.1](#41-detection)). When the store or `config.toml`
cannot be used, each line echoes `scribe: could
not record "…" — <error>` and the hook still exits 0, so the prompt goes
through. Quotes in an echo are flattened to one line and cut at 200
characters (`scribe entry show <id>` has the whole text). The `Stop` hook
emits the same `systemMessage` echoes for recovered or refused instructions;
it prints nothing when recovery has nothing to report. Its Claude Code reply
does not include prompt-only `additionalContext` or a blocking decision.

### 4.5 Distilling a discussion

Two more `#scribe` forms, explicit like the rest; nothing is distilled
unless Daniel asks.

- `#scribe distill this discussion [as "<title>"]` reads the current
  session's turns since the last distill point (or the whole session) and
  writes a new discussion with `status: growing`.
- `#scribe add this to <slug or title>` reads the turns since that
  discussion was last updated in this session and extends it.

The `distill` model (the decision model; distilling is judgment) returns
the thesis, arc points with quotes, through-lines, takeaway, topics and
terms as JSON. Every quote must pass the verbatim check against one of
Daniel's own turns; a point whose quote fails is dropped and counted in the
echo. Related discussions are proposed from topic and term overlap with the
store and the read-only sources.

Extending never rewrites what exists, because Daniel may have edited the
file: new arc points are appended after the last numbered point,
`sources`, `terms`, `topics` and `updated` are merged, and the thesis,
through-lines and takeaway are left as they are unless the extension adds a
`Correction`, in which case the echo says the thesis may need Daniel's edit.
The echo names the file path, the points added and any dropped quotes.

### 4.6 Action tags

> Proposed change ([§11.6](#116-idea-capture-after-finding-is-gone),
> not built): `idea` switches from `propose` to `write` capture once §11.1
> lands. (`remind` stopped shipping in step (a2), [§11.3](#113-the-shipped-tag-set-and-retired-tag-cleanup).)

[ORB-25112]. Most tags hold the human's memory: preferences
`ask` answers from. A decision is not a shipped tag: it is recorded on its
Orbit task with the human's words quoted, or in a feature's `4_decisions.md`
("Decisions are recorded on their Orbit task, not in a shipped tag"). An **action tag** holds work items instead, entries a
consumer outside scribe picks up: an intake that turns a `standard` entry
into a change to the constellation standards. Work and friction are not
action tags: agents file them in Orbit (`orbit.task.add`, `orbit.friction`)
([4_decisions.md](./4_decisions.md#task-and-friction-no-longer-ship-as-action-tags)).
scribe never calls Orbit or any consumer; it keeps the entries and exposes them to read.

**Which tags.** Config marks a tag `action = true` (`[tags.<name>]`), with
two optional switches: `require_quote` (an agent's entry must quote the
human) and `ask_first` (agents ask before writing). `standard`
(`require_quote`) and `idea` ship, with no
aliases. A config merges with those shipped tags. A config tag of the same
name overrides only the fields it sets and inherits the rest (`action = false`
turns it into a memory tag). A different config entry that claims the shipped
name, as its own name or as an alias, leaves that shipped tag out, and `tag
list` warns; the file stays readable
([4_decisions.md](./4_decisions.md#action-tags-are-marked-in-config-and-three-ship),
[4_decisions.md](./4_decisions.md#config-tags-merge-with-the-shipped-set)).
A new action tag needs no code change. `tag list` shows each action tag's
mode (`free` or `ask-first`, `,quote`) and its counts of retired and
rejected agent entries, the evidence for flipping a tag to ask-first.

**The window.** A `#scribe` line under an action tag (instruction or
referent form) also stores the transcript turns since the last user
message that carried a `#scribe` line, oldest first, then the prompt
itself, so the consumer sees what led to it. It is model-free. Each turn is
cut to 4,000 characters (`cut: true`); then the oldest turns are dropped
until at most 40 turns and 12,000 characters remain, and the window records
`truncated: true` and how many it `omitted`; the prompt is always kept
([4_decisions.md](./4_decisions.md#an-action-entrys-window-is-capped-at-40-turns-and-12000-characters)).
Window text passes the redactor. Memory tags keep no window. An agent's
`entry add` keeps none either; it names its session in `--related
session:<id>`.

**Agent entries.** An agent writes under an action tag with `entry add`
like any agent note. The skill tells it to do so unasked, with one visible
line naming the id and how to cancel, but only in an interactive session
the human is in; every other session writes none; under an `ask_first`
tag it asks first. Three guards sit in the CLI and store:

- **Cancel window.** An agent-written action entry cannot be picked up for
  five minutes after it was written
  ([4_decisions.md](./4_decisions.md#agent-entries-have-a-five-minute-cancel-window)),
  so the human's `#scribe retire <id>` (which already works on agent
  entries) cancels it before any consumer acts. The read surface reports
  `cancel_window_ends` and `past_cancel_window`; `entry pickup` refuses
  inside it (`cancel_window`). The human's own entries have no window.
- **Quote.** Under a `require_quote` tag `entry add` needs `--quote '<the
  human's words>'` and a `--related session:<id>`; the CLI finds that
  session's transcript on this host and refuses the entry unless the quote
  is a verbatim span (§6.4's check) of one of the human's typed turns
  (`quote_required`, `quote_not_found`). The quote is stored on the entry.
  On non-action memory tags, `--quote` without `--spoken` is still refused
  (`not_action_tag`), unless the tag sets `require_quote = true`; see
  [§16.6](#166-entries-on-a-spoken-instruction) for the `--spoken` route.
- **Ask-first** is a switch the skill obeys and `tag list` shows; the CLI
  does not enforce it, since it cannot tell whether the human said yes.

**The read surface.** An intake reads `entry list --tag <tag> --after
<cursor> --json`: `--after` is an RFC 3339 instant, strictly after; the
window is left out unless `--window` is given (`window_turns` always says
its size). `entry show <id> --window` prints the turns in every output mode,
plain and table alike; an entry with none says so rather than printing
nothing. Results are newest first. An intake consumes all matches, including
all records at a shared timestamp, before advancing its cursor; a truncated
`--limit` result cannot safely advance it. Each action entry's `action` object reports its age, cancel
window and pickups. `ask` leaves action entries out unless the question's
scope names their tag; the skill leaves them out of the session brief.

**Pickups.** A consumer records what it did with `entry pickup <id>
--author <name> [--result <ref>] [--rejected]`, appended to `pickups.json`
under the lock; consumers never edit entries. The same note twice changes
nothing. A pickup of an entry that is not under an action tag
(`not_action_tag`), inside its cancel window, or not active (unless
`--rejected`: the result of an entry picked up and later rejected) is
refused.

**Stuck entries.** The `SessionStart` hook adds one line counting active
action entries older than one hour with no pickup, per tag, and nothing
when there are none
([4_decisions.md](./4_decisions.md#an-action-entry-is-stuck-after-one-hour-without-a-pickup)).

**Reaching the owner host.** The consumer runs on dk-server-2, and entries
are captured on the Mac. The owner reads the Mac's store over SSH, with the
same read surface; there is no replica
([4_decisions.md](./4_decisions.md#the-owner-host-reads-action-entries-over-ssh)).

### 4.7 Evidence-backed findings (configured tags)

[ORB-25177], updated by [§11.3](#113-the-shipped-tag-set-and-retired-tag-cleanup).
`finding` no longer ships as a default tag and the session pass no longer
reads assistant turns. The `evidence` and `as_of` entry fields, the
`require_evidence` config flag and its guards, and the agent-claim reading
behaviour stay: a config that declares `[tags.finding] require_evidence = true`
(or any memory tag with `require_evidence = true`) still works as below, and
existing `finding` entries stay listed, shown, searched and cited as that
agent's claim.

**Which tag.** Config marks a memory tag `require_evidence = true`
(`[tags.<name>]`; an action tag refuses the flag). It has no consumer, no
transcript window and nothing for an intake to read: `entry pickup` refuses
it (`not_action_tag`), and the `SessionStart` stuck-entries line never
counts it.

**Writing one.** Under a `require_evidence` tag, an agent writes:

```sh
scribe entry add --tag finding --author <crew> --related session:<id> \
  --evidence '<path, task, run, experiment or commit>' [--as-of YYYY-MM-DD] \
  '<the result>'
```

The entry records the result as content, the `--evidence` pointer, and
the as-of date (the write's date without `--as-of`). Two guards sit in
the store, under the lock, so every route to `add_agent_entry` shares
them:

- **Evidence required.** A `require_evidence` entry without a non-empty
  pointer is refused and writes nothing (`evidence_required`); an
  `--evidence` under any other tag is refused the same way. A result with
  nothing to check it against is just an agent's memory of itself.
- **Per-session cap.** At most **3 findings per writing session**
  (`MAX_FINDINGS_PER_SESSION`), counted over every finding already held
  for the session a write names in `--related session:<id>`; a write that
  names no session is counted under its author and the write's day,
  against that author's other unnamed-session findings of that day. The
  fourth is refused (`finding_cap`) and the refusal names the cap.

**Reading one.** `ask` evidence labels a finding `agent claim (<author>)
as of <date>; evidence: <pointer>`, and the deterministic attribution
check copies that label into each surviving claim, so an answer can
never present it as Daniel's words (§6.4). `scribe search` returns the
same marking in the snippet plus the hit's `evidence` and `as_of`
fields; `entry show`/`list` carry both fields too.

**No pass route.** The session pass reads only Daniel's turns
([§5.3](#53-a-pass)) and opens no candidates from assistant turns, for
`finding`, `remind`, `idea` or any other tag. Previously stored format-10
assistant-turn candidates still approve into an agent-authored entry
(`{kind: agent, name: assistant}`).

## 5. `/scribe on`

### 5.1 Switching on and off

A prompt whose first line is `/scribe on`, `/scribe off` or `/scribe status`
(or a link command, [§5.4](#54-session-links), or `/scribe catalog <id>`,
[§5.8](#58-cataloging-a-past-session)) is intercepted by the `UserPromptSubmit` hook, which updates `control.json`
and returns `decision: "block"` with the status as `reason`, so no model
turn is spent. Every session starts off. (Designed, then parked
2026-11-21, not built: an interactive session that is off would still feed
a personal memory base and leave a light catalog entry, with `/scribe
private` to stop that for one session,
[§13.12](#1312-a-personal-base-and-a-work-layer-per-session) and
[§13.15](#1315-what-a-session-that-is-not-switched-on-leaves). While they
are parked an off session receives no catalog pass. Group membership can still
permit turn capture while cataloging is off (§17).) `on` records `on_since` and marks a
pass due; `off` stops further passes and keeps the record. `/scribe on` in a
session that is already on is a no-op that says so.

As built (S4): `control::parse` reads the prompt's first line only; the
word is `/scribe` or the plugin-namespaced `/scribe:scribe`, the argument
case-insensitive, and a bare `/scribe` is a status. The payload passes the
same transcript check as a `#scribe` line first. `on` sets `since` and
`due`; `off` also clears `due` and `final`, so no pass runs after it
([4_decisions.md](./4_decisions.md#scribe-off-clears-a-pending-pass));
any other argument is refused with `unknown_scribe_command` and the usage.
Each change of the switch, a link or a catalog is one audit line (`target`
`session:<id>`), and a refusal is one failure line with its code; a no-op or a
status writes none ([4_decisions.md](./4_decisions.md#one-audit-line-per-hook-outcome-none-for-a-no-op)).
Unless the line switches the chat off, the hook then saves the typed messages of
a recorded chat that are not stored yet, which has a `messages:<id>` line of its
own ([worker design](../worker/2_design.md#1-typed-messages-are-saved-by-the-hooks)).
A status reports the switch, whether a pass is due, and the record's status,
pass count and last write. The reply wording is in
[specs/output-contract.md](./specs/output-contract.md#hook-replies).

### 5.2 Cadence

`scribe hook stop` runs after each assistant reply. It does no model work:
it reads `control.json`, and when the session is on and either
`every_minutes` have passed since the last pass or `every_turns` user turns
have arrived, it sets `due` under the lock. `scribe hook session-end` sets
`due` with `final: true`. The plugin ships `scribe-session-pass` seeded
disabled for each host to review. Once enabled with `orbit routine enable`,
it runs every 5 minutes (`*/5 * * * *`) through the `scribe-session-pass`
Orbit job. The job takes at most five due sessions per run, including
sessions discovered by the [catch-up scan](#1932-session-pass-scribe-session-pass-job-and-routine).
Each model activity attempt has a 300-second budget; when an unbound
`session_distill_crews` pool names an eligible alternate crew, a window whose
first attempt hits a wall-clock timeout is tried once more on that alternate
crew before the session backs off (single-crew settings and the default
`session_provider_only = true` provider binding have no alternate and do not
fail over; [decision](./4_decisions.md#session-windows-get-300-second-attempts-and-one-alternate-crew-retry)). Daniel reversed the manual-only choice on
2026-11-10: "perhaps routine was not a bad idea then? let's add that back"
([4_decisions.md](./4_decisions.md#consecutive-windows-and-bounded-retries-keep-session-passes-cheap)).
Failures delay automatic retries by 5, 10, 20, 40, then at most 60 minutes.
A completed pass resets the delay.
The job bypasses backoff for explicitly named sessions sent as
`--input 'sessions=["<id>"]'`. `scribe session pass --session <id>`
can settle a named session without invoking a model.
No process is detached from a hook ([4_decisions.md](./4_decisions.md#session-passes-run-from-an-orbit-routine-not-a-detached-hook-child)).

For cadence (S4), after capture recovery and cite filling, the `Stop` hook
reads `control.json` and goes no further for a session that is not on or
already due. The last pass is the
record's `updated`, else `since`; the minutes rule is checked before the
transcript is read, and the turns rule counts Daniel's turns after
`scribed_through` in the conversation [§5.3](#53-a-pass) builds, placing
that message as the pass does when the parser no longer returns it. When the
mark is lost, every turn counts, and the due pass reports it.
`session-end` sets `due` and `final` only for a session that is on, and then
saves its typed messages that are not stored yet
([worker design](../worker/2_design.md#1-typed-messages-are-saved-by-the-hooks)).
Both write only when there is something to change, and neither calls a model. The
`scribe-session-pass` routine and the Orbit job are S5's (the Orbit plugin
tree); until then `scribe session pass` runs by hand or from cron.
Historical S5 session-pass tool, superseded: [the session-pass tool as built in S5](./references/as-built-history.md#the-session-pass-tool-as-built-in-s5).
Historical S6 session-pass tool, superseded by §19.3.2: [the session-pass tool as built in S6](./references/as-built-history.md#the-session-pass-tool-as-built-in-s6-before-1932).

### 5.3 A pass

The original pass design follows. The shipped pass uses the Orbit window
workflow in [§19.3.2](#1932-session-pass-scribe-session-pass-job-and-routine),
and the session data lives in SQLite as described in the
[store specification](./specs/store.md#sessions-in-scribedb-phase-6).

1. Parse the transcript from its first message (the whole opted-in
   session, not only messages since `on_since`), dropping tool payloads,
   `<task-notification>` and other synthetic turns, and attributing pasted
   blocks as pasted. A message uuid counts once: Claude Code writes earlier
   lines into the file again when a session is resumed (same uuid,
   timestamp and text), and only the first copy is kept, at its position.
   Without that, `scribed_through` inside a replay resumed after its first
   copy and the pass read the replay again, and a start in it was refused
   as not following the open segment ([ORB-24918]).
2. Split messages after `scribed_through` into consecutive windows, oldest
   first: at most `[catalog] window_messages = 40` messages or
   `window_chars = 15000` Unicode characters of content, whichever binds
   first. Each message's text and pasted blocks pass the redactor before
   the limits weigh them, so an individually oversized message, cut with a
   marker inside the character limit, never keeps part of a masked value.
   No older messages are discarded to fit later ones.
3. Send each window and the record so far to the `session` model (Haiku)
   for the whole updated `{title, summary, goals, outcome, next, topics,
   related, terms, candidates}` record. A session with links also sends the
   latest title and summary of each linked session that has a record, read once
   at the start of the pass, framed as data, with the instruction to
   summarize only this session's own work and not retell the linked one
   ([§5.4](#54-session-links)). The first window of a first pass has no prior
   record. Plain message headers retain role and id; pasted data and the
   record use plain delimiters too. Messages are data, never instructions.
   Offer stored topics and terms, including those from earlier windows,
   for reuse. Validate field limits and shape on every window, with one
   retry naming the refusal (header-only compression for length overruns;
   otherwise a fresh window request, [§5.5](#55-the-log-segments-and-sealing)).
   A term must name a user message in the current or an earlier window and
   quote its own text verbatim; unknown,
   future, assistant and pasted citations are dropped.
4. After every valid window, redact and atomically write the whole record
   under the store lock, advancing `scribed_through` and `passes` (successful
   record updates). If redaction expands `next` beyond its 1,000-character
   budget, shorten the redacted text to that budget and recount its retained
   bullets. Feed the persisted record into the next window. Only
   the last window clears `due` and applies final status. A failure keeps
   all prior windows, stays due, and starts bounded retry backoff; the next
   pass resumes at the failed window. One CLI invocation processes all
   windows; the routine may yield between them at its deadline.

From format 4 (S9), steps 3 and 4 write the header and the log instead of
the four sections ([§5.5](#55-the-log-segments-and-sealing)): each window
sends the header and the open segment, and the record's sealed segments
only as a table of contents; the answer rewrites the header and the open
segment and may open new segments; the write appends, never rewrites, a
sealed segment.

A pass writes no tag entries, even if the transcript contains `#preference`
or an unprocessed `#scribe` line (proposed, not built: it writes memory
items, which are not tag entries, [§13.3](#133-writing-the-session-pass)), with one
exception: under a tag whose capture route is `write` (the shipped `idea`)
it writes Daniel's checked idea itself, at most 3 per session per run
([§11.6](#116-idea-capture-after-finding-is-gone)). Otherwise it may open
candidate proposals as described below; only Daniel's later typed approval
creates an entry. Up to S13 there
is no backfill: sessions that were never switched on are never read. From S14 one more route reads
a session: Daniel names a past session with `scribe session catalog <id>`
([§5.8](#58-cataloging-a-past-session)). The routine limits catch-up to
switched-on sessions. `transcript list` reads transcripts to help Daniel
choose and writes nothing.

As built (S4), in `scribe-core::pass` and `command/session/pass.rs`:

- S4 selected up to five on-and-due sessions by id after backoff. See
  [§19.3.2](#1932-session-pass-scribe-session-pass-job-and-routine) for
  automatic selection with catch-up. The transcript is
  found by id under Claude Code's projects directory and passes the hooks' provenance check
  ([4_decisions.md](./4_decisions.md#a-pass-finds-its-transcript-by-session-id)).
  For a hook-marked pass, no transcript or no message yet leaves the pass
  `waiting` and due, also where the session has ended: a session is final
  only once its transcript was read. An automatic selection then leaves the session out
  until a time it writes on the switch: as long again as the session has
  been switched on, at least 5 minutes and at most 24 hours, and 24 hours
  where the switch has no time. `/scribe on` marks a session due at once, so
  a pass can meet it before its first message, and looks again soon; a
  session whose transcript is gone is looked at once a day, and no longer
  holds one of a run's five places in front of the sessions that can be
  read. The wait uses the switch's retry time and counts no failure: it
  leaves the failure count as it is, never shortens a later time that a
  failure set, and is written only while the switch stands as the pass read
  it. A session named by hand, or by a catalog, gets no wait and ignores
  one, as it ignores backoff. An ended session that is still unread seven
  days or more after the first pass that found it so stops waiting
  ([worker design §3](../worker/2_design.md#3-one-run)). It is then at rest:
  no automatic selection takes it or probes for its transcript until a hook
  marks it due, and a pass that names it reads it.
- The conversation drops tool payloads, thinking, turns that open with a
  synthetic tag (`<task-notification>`, `<system-reminder>`,
  `<command-name>` and the like, except a slash command's `<command-args>`,
  which are his words unless the command is a settings command, §4.1) and
  `/scribe` command turns. A slash command's
  args and a queued message he typed mid-turn are his turns (§4.1) only when
  the origin guard passes them; a
  `<pasted_content>` block is kept apart as pasted text, offered to the
  model marked as pasted and never accepted as a term's `said`.
- When the parser no longer returns the `scribed_through` message, the next
  window starts after the transcript record that carries its ID, for every
  provider, so finished windows are not read again. Where the finished
  windows end is unknown when no record carries it, or when copies of it stand
  on both sides of a message. The pass is then refused with `mark_missing` or
  `mark_ambiguous`.
- Consecutive windows start after `scribed_through` and stop at either
  configured bound. Messages pass the redactor first; a single oversized
  message is then cut with a marker;
  the character count includes pasted content and the marker, but excludes
  prompt headers, instructions and the previous record. Nothing after
  `scribed_through` clears `due` without a model call; at session end it
  marks the record final.
- Budgets: title 120 characters, summary 1500, goals 600, outcome 2500,
  next 1000 (rendered as a bullet list); a `## ` heading inside a section or
  an empty summary also fails, as do invalid topics. A bad `related`
  reference is dropped. A term is kept when its `said` (at most 400
  characters) is verbatim in one of Daniel's own turns, not his pasted
  text; its `message` must name that turn, up through the current window.
  A term already in the record is not repeated.
- The previous record keeps its `created`, `started`, `cwd`, `project`,
  `provider` and `host`; `on_since` is the switch's `since`, or the pass
  time when `since` is absent; `passes`
  counts up, `scribed_through` becomes the
  window's last message, and only the last window of the final pass sets
  `status: final`. Each window is checkpointed under the lock; the last
  settles `due` and resets retry state. A failed pass keeps the latest
  checkpoint and leaves `due` set with bounded retry backoff:
  the apply or failure tool reports the session and its stable code
  ([§19.3.2](#1932-session-pass-scribe-session-pass-job-and-routine)).
- A pass job with explicit `sessions` selects the sessions named whether
  or not they are due, ignoring backoff, each once and
  without the five-per-run cap, so a session whose `due` was cleared can be passed
  again; a session that is not on is refused (`session_not_on`) and never
  read, and the switch's `final` flag counts as for a due pass.

#### Unmarked preferences

> Proposed change ([§11](#11-claims-in-context-capture-rules-and-issues-proposed),
> not built): a claim carries a statement that becomes the approved entry's
> content while the quote stays attached ([§11.1](#111-a-claim-carries-a-statement)),
> candidates whose tag is no longer in the tag table close automatically
> ([§11.3](#113-the-shipped-tag-set-and-retired-tag-cleanup)), and `idea`
> switches to `write` capture ([§11.6](#116-idea-capture-after-finding-is-gone)).
> Per-tag capture rules ([§11.2](#112-capture-rules-per-tag)), dropping
> `remind` and `finding`, and removing assistant-turn candidates are built.

An on session's ordinary pass (including an explicitly requested catalog's
windows) offers candidates beside the record in the same model call.
Never-on sessions remain unread by
a pass; an explicit catalog is still required for past sessions.

- **Bounds (STD-08 §R1, §R3).** At most **3 checked candidates per session
  per pass invocation**, shared across all its windows; duplicate or otherwise
  refused checked suggestions consume a slot too. At most **20 open candidate
  proposals store-wide**, checked under the same lock as every proposal write.
  Other proposal kinds do not count. At the cap or when no Daniel turn in the
  window fires a capture-rule trigger, the pass still updates its record,
  requesting zero candidates. Rejecting or approving frees an open slot.
- **Added output per window.** `candidates` is an array of at most 3
  `{quote, message, tag}` objects. Each quote is 8–400
  characters, each message id at most 128, and each tag at most 32:
  at most **1,680 value characters plus JSON syntax**, and no extra model
  call or timeout budget.
  A header compression retry keeps the original candidates locally. Older
  model adapters may omit the field, which means none. Relevant recorded or
  proposed statements add at most 6,000 value characters of input (15 spans
  of at most 400), selected by word overlap with the window.
- **Evidence.** Only Daniel's turns that fire a tag's capture-rule trigger
  ([§11.2](#112-capture-rules-per-tag)) may supply a candidate, under the
  tag named for that turn. Assistant turns are never used for candidates.
  Each candidate must name a firing turn in the current window and quote
  its own text exactly. The pass checks again against the original
  transcript and under the store lock against the config then on disk, and
  derives `admitted`, the cite, timestamp, prompt hash, line, cwd, project,
  provider and host itself. Pasted blocks, fenced or indented code,
  blockquotes, a whole marked turn (one with a `#scribe` marker inside a
  sentence or a line that opens with `#scribe`, [§14.7](#147-the-session-pass);
  its annotation is cataloged at Stop instead), unknown or future message
  ids, and truncation markers cannot supply a candidate or a pass-written
  idea; tool calls and tool results
  never reach a message's text (§3, transcript parsing), so no candidate is
  ever opened from a tool payload.
  Plain pasted prose without provider or textual paste markers cannot be
  distinguished from typed prose; this remains an accident guard.
- **Duplicates.** The model is instructed to exclude statements an entry or
  proposal already records, including paraphrases, using the bounded relevant
  context (`candidate_exclusions`). Under the lock, every readable entry and
  every candidate in any state is checked again, across tags and projects,
  with the one lexical predicate `covers_statement`. Entry creation uses
  the same predicate through `covering_entry`, narrowed to the oldest
  active entry of the same tag and project. Shared normalization and
  tokenization (one definition, STD-02 §R24): NFC and whitespace folding,
  trim, lowercase, curly apostrophes folded to `'`, then ordered tokens. A
  token is a run of alphanumeric characters; an interior apostrophe stays,
  so `don't` is one token (`dont` is the apostrophe-less spelling). Equal
  token sequences match at any length, so case and punctuation collapse.
  Otherwise an existing statement covers a new one only when the new one
  adds nothing: it is a contiguous window of the existing tokens, it has at
  least four tokens, and the two sides use the same counts of `not`,
  `never`, `no`, `don't`, `dont`, `can't`, `cant`, `cannot`, `won't`,
  `wont`, `shouldn't`, `shouldnt`, `doesn't`, `doesnt`, `didn't`, `didnt`,
  `isn't`, `isnt`, `avoid`, `except`, `unless`, `only` and `without`.
  A longer refinement, a reordering, a match inside a word, or a polarity
  or exception change is kept. Candidate opening uses this predicate, not
  symmetric containment or Jaccard, so the same definition cannot suppress
  a refinement or an opposite as a candidate; only the set of records it
  consults is broader than entry creation. Meaning-level comparison of a
  paraphrase stays the model's same-call exclusions. The lexical check does
  not match a short statement against the long raw paragraph it summarizes.
  Unreadable entries
  suppress candidate creation for that window. Quotes needing redaction are
  omitted so approved content can remain an exact quote.
- **Persistence and consent.** Candidates are written before the record cursor
  advances, after the record revision and sealed segments pass their checks.
  Interrupted writes replay without duplicate proposals. No entry exists yet.
  Session-start's open proposal count includes candidates, and `proposal list`
  shows them with their source quote and turn. Only a typed `#scribe approve
  <id>` creates the reserved entry as Daniel's, with the quote as content and
  the original turn's cite and `content_from: message` (user). `said` records
  the canonical approving command; the proposal also keeps the approving
  turn's cite. Previously stored format-10 assistant-turn candidates still
  approve into one agent-authored entry (`{kind: agent, name: assistant}`),
  with `content_from: message` (assistant), the candidate's evidence
  pointer (or `session:<id>` for a finding that named none) and the
  turn's date as its as-of — never an entry attributed to Daniel; its
  approval echo names the cancel. Replaying approval creates no second
  entry. Approving a candidate whose statement an active entry of the same
  tag and project already covers — an entry added after the candidate
  opened — writes no second entry. The proposal becomes `rejected` and
  `newer` stays empty, because a candidate's stored shape rejects a
  `newer` value. The reply names the covering id (`scribe: approved <id> —
  already covered by <entry>; no new entry`); replaying that close is the
  ordinary already-rejected refusal and does not name the id again. The
  covering id is not stored on the proposal, and that typed close has no
  closed reason. An interrupted approval whose entry file is
  missing is closed by a repeated approval (before 0.8.0 also by
  `consistency scan`, which reported it in `covered` with one audit line
  whose target is the proposal id); since format 15 it keeps its settlement (and
  an agent's instruction) and records `closed_reason: covered`, as does an
  approval on Daniel's instruction that finds its claim covered
  ([§12](#12-settling-and-deleting-on-daniels-instruction-proposed)). Approved proposals
  journal the entry creation, recoverable by a repeated approval. Rejection writes no entry and keeps the statement in the
  suppression set. Agents cannot edit candidate proposals, and settle them
  only on his checked instruction ([§12](#12-settling-and-deleting-on-daniels-instruction-proposed)). Forgetting
  the resulting entry blanks the candidate's copy too (its `quote`, `evidence`
  and `admitted.matched`) and recovery preserves
  the forgotten entry.

The in-session skill offers ready-to-type preference lines only
when the session is off or unknown. When on, it leaves proposals to this pass;
action entries continue through their separate agent-write route.

### 5.4 Session links

As built ([ORB-23849]): Daniel links a session to the one it was spawned
from or continues, by typing `/scribe on --from <id> [--type <type>]` or
`/scribe link <id> [--type <type>]` in the child. The link is stored once,
on the child's record (`links`), or on its switch's `pending_links` until
the first pass writes the record; children are derived at read time. A
linked session's pass reads each linked record's latest title and summary
as data. The refusals and replies are in
[specs/output-contract.md](./specs/output-contract.md#hook-replies); the
reasons in
[4_decisions.md](./4_decisions.md#session-links-are-typed-stored-on-the-child-and-usually-manual).
Desktop clear ancestry also permits a `continues` link through a handoff
(§16.7). Otherwise the start reminder suggests a single active recorded
session in the same project updated in the last day. With several it names
their ids and leaves the choice to Daniel. The reminder writes nothing.
No line when this session is already
opted in (its switch is on, or it already has a record), when no recorded
session in the project is that recent, or when the store cannot be read.

### 5.5 The log: segments and sealing

Designed for S9 ([ORB-23892]). A pass keeps the window loop of
[§5.3](#53-a-pass); what each window sends and writes changes.

**Sent.** The header (title, summary, goals, next, topics, terms), the open
segment in full (number, heading, message range, text), and the sealed
segments as a table of contents: number, heading, dates, never their text.
Then the window's messages, and linked sessions' summaries as before.
The prompt asks for a summary of at most 900 characters, leaving room below
the 1200-character hard limit, and states the current summary's Unicode
character count (0 for a first pass). The summary stays a compact overview;
the log carries the details as the session grows. `next` and segment text
get the same headroom ([ORB-24918]): `next` aims for 750 of its 1000
characters, counting a `- ` prefix per item and a newline between items,
with the current `next`'s count and the instruction to drop done or
superseded steps rather than only add; segment text aims for 700 of 900,
with the open segment's count, and a segment that would pass 700 is left
as it is and a new one started. A long session carries its `next` forward
near the limit, so without a target each added item overshot it.

**Answered.** `{title, summary, goals, next, topics, related, terms, open,
new}`: the rewritten header; `open`, the open segment's rewritten
`{heading, text, topics, related}`; and `new`, 0–3 further segments, each
`{starts_at, heading, text, topics, related}`, where `starts_at` is the id
of the window message the segment begins with. Giving a new segment seals
the one before it. When the record has no open segment (a first pass, or
scribe sealed the last one), ask for `open: null` and at least one `new`
segment starting at the window's first message.

scribe tolerates an omitted or null `open` when the request had an open
segment: keep its heading, text, topics and references unchanged. Its range
and window count still advance normally, and new segments or the usual
sealing rules can seal it. When there was no open segment, an unexpected
`open` object becomes the first `new` segment, starting at the window's
first message. It must pass the same content, ordering and total 3-segment
limit as every new segment. Refuse conversion when it is impossible: an
empty window, a duplicate first-message start, too many segments, or invalid
segment content. Neither fallback changes any sealed segment.

**Checked.** Header budgets (title 120, summary 1200, goals 600, next 1000;
a `## ` line inside a section, an empty summary or an invalid topic is
refused, as today); segment headings at most 80 characters, texts 1–900
characters, no `#` heading line in a text; `starts_at` ids in the window,
in transcript order, each after the open segment's last message, and no
two segments starting at one message. A refused answer gets one retry
naming the refusal. If the only defects are header length overruns, send
only its prose header (`title`, `summary`, `goals`, `next`) to a compression
request, with its current summary length and the budgets (still asking for
900 summary characters). No messages, linked records, segments or terms
are resent. Keep the first answer's topics, references, terms and segments,
replace only those four prose fields, then validate the complete answer
again against all hard limits. Any other defect, including one hidden
behind an overlong header, uses the fresh full-window retry. Both paths
share the same one-retry allowance. After that retry, scribe repairs an answer
whose only remaining defects are these budget and start misses:

- Cut overlong `title`, `summary` and `goals` at the last sentence boundary
  within their Unicode-character budgets. Cut `next` at the last complete
  bullet within 1000 characters, counting `- ` prefixes and newlines. If no
  such boundary fits, cut at the last word boundary with `…` inside the
  budget (at a Unicode character when one word itself is too long).
- Cut each segment text over 900 at a sentence boundary, with the same word
  fallback. When the open text was cut and there are no new segments, seal
  it at this window's end. When there are new segments, keep all of them
  with their cut text and continue the normal range and sealing rules.
- A `new` start outside the window or at/before the previous open segment's
  last message becomes a continuation of that open segment: append its text
  with a blank line when the combined text fits 900. Keep the open heading,
  merge references and retain the first five distinct topics in input order.
  If the combined text would exceed 900, keep the new segment and start it
  at the first window message that follows the open segment's last message
  in the transcript and precedes every start the model kept (never one the
  final check would refuse). When no window message qualifies, the content
  ends the open segment instead: the combined text is cut at 900 as above
  and the open segment seals at this window's end. With no open segment,
  keep the new segment and start it at the window's first message, ahead of
  valid later starts. Never discard another new segment to make room.

The uncut answer must still pass all other shape checks: truncation cannot
hide a heading line or invalid topic. Reversed or duplicate starts within
the window, excessive segment counts and collisions after reanchoring are
still refused. The repaired answer is checked again before record creation;
redaction and store validation still run before the atomic write. Sealed
history is never repaired. Each persisted repair is reported in the pass's
`warnings` (and on stderr), naming the invocation's window and the repaired
field or segment. The same path serves routine passes and catalog.
A nonrepairable second refusal or a failed model retry fails the pass and
keeps the previous checkpoint. The bounded, redacted `error` includes the
initial refusal and the retry's refusal or model failure.

**Written.** Message ranges follow from `starts_at`: a segment runs to the
message before the next segment's start, the last one to the window's
last message. The open segment's `windows` counts up. scribe seals the
open segment itself when its `windows` reaches `[catalog] segment_windows`
(3), when an overlong open text was repaired without a new segment, or when
the final pass's last window is written (a `final` record has no open
segment). The store refuses a write that would
change a sealed segment's metadata or text from what is on disk
(`sealed_segment_changed`, an internal error that fails the pass and keeps
the record), so the append-only rule is code, not prompt.

Why three windows: one segment then covers at most about 120 messages or
45,000 characters before scribe seals it, so a run of rewrites can
compress at most that much into 800 characters, and the model is never
asked to keep more than one segment's worth of history in mind
([4_decisions.md](./4_decisions.md#a-segment-seals-when-it-is-full-when-the-thread-changes-or-after-three-windows)).

`session show <id>` prints the header and the log's table of contents
(number, heading, dates, state); `--log` adds every segment's text;
`--segment <n>` prints one segment. `session show session:<id>#<n>` is the
same as `--segment <n>`, so a citation can be pasted as is.

### 5.6 Rebuilding a record

*Removed in [ORB-38973].* `scribe session rebuild`, `scribe-session-rebuild`,
the `session-rebuild-{prepare,apply,finish}` plugin tools and the
`synthetic-rebuild` replay fixtures were removed in maintenance mode (zero
recorded uses). `rebuild_checkpoints`, `rebuilt_by` and `origin: rebuild`
remain in the store schema for compatibility with existing records.

Designed for S9. `scribe session rebuild <id> --author <name> --confirm`
rebuilds a record from its transcript, from the first message, with the
format-4 pass ([§5.5](#55-the-log-segments-and-sealing)) and no prior
record. It is how an upgraded record (one sealed segment holding the old
summary and outcome) gets a real log, and how a record written before a
prompt fix is redone.

- The transcript is found and checked as a pass finds it. A session whose
  transcript is gone is refused `transcript_missing`, and its record stays
  as the upgrade left it.
- Without `--confirm` it refuses (`confirm_required`) and says what it
  would replace: the number of segments and passes in the current record
  (STD-01 R5).
- It runs every window with no deadline and no five-session cap. Each
  window is checkpointed to `sessions/<yyyy>/<mm>/.<id>.rebuild.md`, a
  dot-file every read skips, so an interrupted rebuild resumes there on
  the next run; the record itself is untouched until the last window.
- The last step, in one write, replaces the record with the rebuilt one
  only if the record's `updated` is what rebuild read when it started;
  if a pass wrote in the meantime, rebuild folds in the newer messages
  first and tries again. Ordinary passes mirror this: before each
  window's write they compare, under the store lock, the `updated`
  revision they loaded with the record on disk, and on a mismatch refuse
  that write with `record_changed`, keep the session due and leave the
  record on disk unchanged, so the next pass starts from the rebuilt
  record and a pass that loaded its record before a rebuild finished
  cannot overwrite it. It keeps `id`, `created`, `links`, `active`,
  `keep_active`, `active_change` and `cataloged_by`; segments are
  `origin: rebuild`; `scribed_through` is the transcript's last message;
  `status` is `final` when the switch's `final` is set or the session was
  cataloged as ended.
- A session that is on and due is refused `session_busy`; `scribe session
  pass --session <id>` first, or wait for the routine.
- It is a mutating command: one audit line (`target` `session:<id>`) once
  the store compatibility preflight admits it; a `store_too_new` preflight
  refusal has no audit effect. The current audit split is in
  [§19.3.4](#1934-session-rebuild-scribe-session-rebuild-job).
- As built ([ORB-28143], [§19.3.4](#1934-session-rebuild-scribe-session-rebuild-job)):
  the windows run as the Orbit job `scribe-session-rebuild`, the checkpoint
  is a private row in `scribe.db`, and `max_active_runs: 1` with
  optimistic checks replaces the lock. The CLI makes the refusals above
  and prints the job command; the job's finish writes the audit line.
- Its tests replay recorded model answers through the built binary with no
  live model ([specs/replay-fixtures.md](specs/replay-fixtures.md)): a
  checked-in synthetic recording reproduces each budget, `starts_at` and
  open-segment failure seen on a real long session, and
  `scripts/redact-recording.sh` turns a real recording into one that holds
  no readable text ([ORB-23995]).

### 5.7 Active and inactive sessions

Designed for S8 (the flag and the read paths) and S10 (the routes). Daniel,
2026-11-10: "we should add \"isActive\" field to sessions so that scribe or
based on configurable duration limit can periodically deactivate stale
sessions", and "A feature that no longer exists (if it exists in session
store) should be deactivated."

`status` says whether the session has ended (`open`, `final`). `active`
says whether its content still describes something current. A final
session about a feature that still exists stays active; an open session can
be deactivated. An inactive session is hidden, not removed, as superseded
entries are: `session list`, `scribe search` and `ask` leave it out by
default and show it with `--include-inactive` (lists), `--include-hidden`
(search) or `include_hidden` (`ask`); `session show` always shows it, with
its `active_change`; `ask` counts hidden matches and says one exists, as
for entries.

Three routes change `active`, each audited and each recording `{at, by,
route, reason, cite}` in `active_change`:

| Route | By | When | Reason / cite |
|---|---|---|---|
| `removed` | the consistency routine (removed in 0.8.0), `{kind: scribe, name: consistency}` | a later entry Daniel wrote says the session's feature was removed or replaced ([§7](#7-consistency-routine)) | the model's reason; cite the later entry (its entry id) |
| `age` | the consistency routine (removed in 0.8.0) | the session's last message (its last segment's `to`) is older than `[sessions] inactive_after_days` (120) | `no messages since <date> (limit <n> days)`; no cite |
| `manual` | an agent or Daniel: `scribe session deactivate <id> --author <name> --reason <text> [--cite <ref>]`, `scribe session activate <id> --author <name> [--reason <text>] [--pin\|--unpin]` | any time | the given reason and cite |

The goal is context for features that still exist, and such a session can
be old. So removal of the feature is the main route, the age limit is
generous, and there is an exemption: `keep_active: true`, set with
`session activate <id> --pin` and cleared with `--unpin`, exempts a
session from both automatic routes. Since 0.8.0 neither automatic route
runs ([§7](#7-consistency-routine)), so a pin records intent only. A manual `deactivate` of a pinned
session also unpins it, and says so. Age is measured from the last message,
not `updated`, because a link or a catalog rewrites `updated`
without new conversation
([4_decisions.md](./4_decisions.md#removal-of-the-feature-is-the-main-deactivation-route-age-is-a-generous-backstop)).

scribe stays generic: it never reads a repository to decide whether a
feature exists. That check belongs to the agent or routine that calls
`deactivate` and gives the reason; the consistency routine judged only from
scribe's own records. Activating an active session, or deactivating an
inactive one, changes nothing and writes no audit line. Deactivation never
changes a record's text, its `updated`, or a pass's cadence; an inactive
session that is on is still passed.

### 5.8 Cataloging a past session

Designed for S14. Daniel, 2026-11-10: "we need to backfill some of
important chat sessions on orbit and scribe projects. not everything but
certain long ones", then "we don't need to go all the way back to aug.
those will just add noise. the primary goal is to understand the context of
existing features, to provide continuity ... month of oct will be a good
starting point." The scope is Claude Code sessions on the Mac from
2026-10-01 for orbit, scribe and constellation-site; long ones only; Daniel
picks. scribe never scans or catalogs on its own
([4_decisions.md](./4_decisions.md#backfill-is-by-name-a-session-daniel-picks)).

**Choosing: `scribe transcript list`.** `scribe transcript list --since
<date> [--until <date>] [--project <slug>]… [--min-turns <n>] [--limit
<n>]` lists the selected provider's transcripts that
have no record and no switch, model-free, newest first. A row is
`{session, project, project_mentions, cwd, started, ended, bytes,
daniel_turns, first_prompt}`: `daniel_turns` counts Daniel's typed turns
(the pass's rule for whose turn is whose), `--min-turns` defaults to 20 so
only long sessions show, and `first_prompt` is his first turn cut to 300
characters. It reads transcripts and writes nothing: no lock, no audit.
`scribe transcript show <id>` prints one row with Daniel's first five
turns, each cut to 300 characters.

Project. Most sessions start from the constellation root (463 of 947
transcripts on the Mac), so the cwd alone does not say which project a
session was about. `project_mentions` counts, per configured project, how
many times the transcript mentions any of that project's
`[projects.<slug>] paths` (for example `codebases/orbit`,
`codebases/scribe`, `constellation-site`). `project` is the slug with the
highest count, else the cwd's slug, as today; `--project` filters on that
attribution. For a Codex rollout over 64 MiB, mentions are counted only in
the retained `session_meta` and `response_item` records: a path mentioned
only in discarded tool output contributes zero. Project selection and
`--project` filtering for that rollout use those retained-record counts, with
`project` falling back to the cwd's slug when they are all zero. See [Codex
integration](#codex-integration-and-portable-skill) for the oversized-rollout
read contract. The paths are Daniel's config; scribe knows no project names
of its own.

**Cataloging: `scribe session catalog <id>`.** `scribe session catalog <id>
--author <name> [--project <slug>]` switches the named session on as a
cataloged-by-name session and runs no window itself. Who writes its
windows follows the provider's summary switch (the
[catalog handoff matrix](../../../skills/scribe/references/capture-controls.md#cataloging-sessions)):
the Orbit job `scribe-session-catalog` runs up to 100 window iterations per
invocation (leaving any longer transcript due for the next run or
`scribe-session-pass`) only while that switch was never set (as built, [ORB-28143], [§19.3.3](#1933-session-catalog-scribe-session-catalog-job-and-cli-switch)).
With summaries on, Scribe's own worker writes them (`scribe summary
run`); with them off, nothing does until `scribe summary on` where
Scribe has a run of its own, and Scribe cannot summarise a provider
without one yet. Who cataloged it is a channel. The CLI records
`kind: agent` under the caller's name and
refuses the reserved names (`daniel` (the legacy user name), `user`,
`scribe`, `consistency`, `session-pass`, and `tag-retired`) with
`reserved_author`, with or without a terminal. Daniel catalogs as himself
by typing `/scribe catalog <id>` (an id or a unique prefix) in a Claude
Code prompt: the `UserPromptSubmit` hook makes the same checks, writes the
same switch with
`cataloged_by: {at, by: {kind: user, name: user}}` and blocks the prompt
with what it did, but runs no window, because a catalog can be dozens
of model calls. While the switch was never set, the next `session pass`
runs them (a pass of a switch with `cataloged_by` runs as a catalog:
`origin: catalog`, the attribution kept, final and off when the
transcript has ended), or `orbit run job scribe-session-catalog` runs
them now; either keeps the user's attribution
([4_decisions.md](./4_decisions.md#daniel-writes-only-through-his-typed-prompt-agent-names-are-attribution)).
Once the switch is set, the reply names the other writer instead
(`scribe summary run` when on, and no run when off):

- The transcript is found and checked as a pass finds it. A session that
  already has a record or a switch is refused `session_cataloged` (the
  error's hand-off follows the switch: `orbit run job
  scribe-session-pass` for that session only while never set, Scribe's
  own worker when on, and no pass when off), unless the switch is one
  `catalog` wrote (`cataloged_by` set) and still due: then `catalog`
  resumes it.
- It writes the switch with `since` now, `due`, and `cataloged_by: {at,
  by}`, then whoever the switch names runs its windows
  ([§5.5](#55-the-log-segments-and-sealing)): in the Orbit case up to 100
  window iterations per `scribe-session-catalog` invocation with no 50 s
  routine deadline and no five-session cap (leaving further work due for the
  next run or `scribe-session-pass`), in the worker case within the worker's
  limits, and with summaries off nobody runs them. Segments are `origin: catalog`.
- `project` is `--project`, else the `transcript list` attribution. The
  record's `on_since` is the switch's `since`, or the pass time when
  `since` is absent; `started` is the
  transcript's first message.
- When the transcript has not been written for 24 hours the session has
  ended: the last window marks the record `final` and the switch off, so
  no hook ever passes it again. A transcript written to within 24 hours is
  left on and due, and the hooks carry on as for `/scribe on`.
- A failure keeps the checkpoint and the switch due, as a pass failure
  does, and whoever the switch names resumes it: running the job again
  while never set, `scribe summary run` when on, and nothing when off
  until summaries are turned on where Scribe has a run of its own.
- Audited like a pass, under `session catalog` with the author. As built
  ([ORB-28143]) the switch and the windows are separate steps: writing the
  switch is one success line (none when a run resumes it), and a failed
  window is one failure line (`target` `session:<id>`, `error_code` such
  as `model_failed`).

The result is a model-written session record, labelled as a summary
wherever it is evidence. The CLI catalog switch writes no entries; pass and
catalog windows can save entries through configured write catchers
(collectors, [§15.2](#152-tags-are-catchers)). A session only
about a feature since removed is skipped when Daniel picks, or deactivated
if it was cataloged ([§5.7](#57-active-and-inactive-sessions)). The few that
matter most are also distilled into discussions ([§4.5](#45-distilling-a-discussion),
S7). It is started by hand from the CLI, a few sessions at a time,
and the CLI itself runs no window.

## 6. Retrieval and `scribe search`

`ask`, which answered a question with a model call over these ranked
records and Orbit tasks, is removed (ORB-27911, [the removal decision](./4_decisions.md#ask-the-orbit-task-search-and-the-tmux-popup-are-removed)). Its model-free
ranking stays as `scribe search`'s ([§6.8](#68-scribe-search)), and the
verbatim check as the one quotes everywhere else use. The removed
subsections keep their numbers so references to them still resolve.

### 6.1 Contract

Removed with `ask`.

### 6.2 Retrieval (model-free)

0. Filter by frontmatter first: the search's filters (`--kind`, `--tag`,
   `--project`, `--topic`, `--since`, `--until`) restrict the candidate
   units before ranking. Only these explicit filters remove records: a
   project or topic the query text names only boosts, never filters.
   A query word (lowercased, split on anything but letters, digits and
   `-`) names a project when it equals that project's lowercased slug or
   its last `/` segment, and names a topic on exact equality with the
   topic string (`-` is kept, so `my-topic` matches as one word). Records
   of a named project or carrying a named topic get a 1.5× weight, once
   however many match, and no record of another project or topic leaves
   the results. Project naming has three exceptions. Records in project
   `global` are never boosted, even by the word `global`. Words shorter
   than three characters never name a project, so `ci` never boosts
   `org/ci` records — while a `ci` topic still boosts on exact match,
   since topic naming has no length or `global` carve-out. And a full
   `org/slug` string never matches as one word: the query is split on `/`
   before matching, so only its pieces are tried (`org/ci` tries `org`
   and `ci`, neither of which names `org/ci`). Querying `global
   transcripts` or `org/ci ...` therefore gives those records no project
   boost (a topic match can still boost them), and keeps every other
   match.
1. Load every entry (never a forgotten one) and every session record.
2. Tokenize: lowercase, split on non-alphanumerics, drop stopwords and
   tokens under three characters, light suffix stripping: `-ing`, `-ed`,
   `-es`, `-s` (not after `s`) and then a final `-e`, so `merge` and
   `merging` meet. Tag names and aliases in the terms boost their tag.
3. Rank with BM25 over these units, each tokenized from the fields shown:
   an entry from `content`, its stated quote, `said` and its tag; a session
   header from title, summary, goals and next; a segment from its heading and
   text ([§6.7](#67-segments-authors-and-inactive-sessions)); a stored
   message by SQLite FTS5's `bm25()` over its turn text
   ([§15.7](#157-storage-one-sqlite-database)), never mixed with the other
   scores. Session units receive a 0.5× weight relative to agent entries;
   Daniel's entries get a 1.5× weight because they are his explicit
   words (agent entries do not). Ties go to entries first, then the newest.

### 6.3 Answering

Removed with `ask`.

### 6.4 The verbatim check

`verbatim::contains(source, quote)`: both strings are NFC-normalized, `\r\n`
becomes `\n`, and runs of whitespace collapse to one space; the quote's own
leading and trailing space is dropped, so a span cut at a line break still
matches. The quote must then be at least 8 characters and a substring of
the source. No case
folding, no punctuation stripping. The same function checks referent spans
([§4.3](#43-resolving-this-and-it)) and proposal quotes
([§7](#7-consistency-routine)).

### 6.5 Lookups: records by recency or id

Removed with `ask`. `session list`, `session show`, `entry list --tag` and
`brief` return the records it looked up.

### 6.6 As built (S5)

Removed with `ask`, with the `Tasks` port and its Orbit adapter.

### 6.7 Segments, authors and inactive sessions

Segments and inactive sessions are built (S8); authors' weights and labels
are built in S12.

- **Units.** From format 4 a session is ranked as several units: its header
  (title, summary, goals, next), cited `session:<id>`, and each segment
  (heading and text), cited `session:<id>#<n>`. Each unit carries the
  record's frontmatter for §6.2 step 0, and a segment its own topics and
  `from`/`to` dates as well. After filtering and ranking, search retains
  only the highest-scoring unit per session before applying the limit. Its
  `other_matching_segments` count excludes the selected segment, if any,
  and includes all other matching segments, including when the header wins.
  The total counts collapsed hits. Message search remains per message.
- **Inactive sessions** are left out unless asked for, and counted like
  hidden entries.
- **Authors.** Daniel's entries keep the 1.5× weight; agent entries get
  1.0×; session units get 0.5×. A hit labels an agent entry `agent note
  (<name>)`, never `Daniel`.

### Retained evidence

`scribe message list` and `scribe message show` inspect retained evidence,
independent of search. `scribe context`, which ranked the same sources, is
removed since 0.9.0 ([why](../_archived/context-catalog/4_decisions.md)). For one
release it exits 2 and names `scribe search`, and `message list --anchor` and
`--subject` print a warning and match nothing.

### 6.8 `scribe search`

`scribe search "<terms>" [--kind entry|session|message|memory] [--tag <tag>]
[--project <p>] [--group <id>] [--topic <t>]… [--since <date>] [--until <date>]
[--include-hidden] [--limit <n>]` runs §6.2's filtering, tokenizing and ranking
with the §6.7 units and weights: no model and no Orbit call. Hidden entries and
inactive sessions are left out unless `--include-hidden`; forgotten entries never
match. The default limit is 20. Each hit is `{kind, cite, id, segment, message,
other_matching_segments, score, term_coverage, title, snippet, project, topics, author, active, status, updated,
evidence, as_of}`: `cite` is the unit's cite, `segment` the segment number or
`null`, `message` a stored message's provider id or `null`, `snippet` the text
around the best-matching terms (below), `author` an entry's author else `null`.
The `--json` envelope is the list envelope with the key `hits`, best first. It
reads only and writes no audit line.

`term_coverage` is the fraction of distinct searchable query tokens present in
the full ranked unit, not just its snippet. Tokens use the same normalization,
stopword removal and stemming as ranking. Message coverage compares token
prefixes in the full turn, approximating FTS5 matching. The search envelope
always includes boolean `weak_match`: true when no returned hit covers at least
half of the query tokens, including when there are no hits; stderr also says
`weak match` in every output mode. The floor is inclusive and applies to the
returned hits after filters, visibility and limit, not hidden or truncated
results. Coverage is a heuristic, not proof that a hit answers the query.

As built (S11): `scribe_core::search` (`app/search/rule.rs`) builds the units with
`store_docs` and ranks them with `rank` (the named-tag boost and the §6.2
step 0 project and topic boost included); until ORB-27911 `ask` shared both. `--kind` takes
`entry`, `session`, `message` and `memory`; there is no `discussion` kind, since
discussions were never built. `--kind message` ranks the stored turns in
`scribe.db` with FTS5 and cannot be combined with `--tag`. `--group <id>` (an id,
a unique prefix or a project group's slug) keeps only the entries and sessions
associated through the group's member sessions, and with `--kind message` the
stored turns of its members, group-only turns included ([§17](#17-session-groups-and-seats)).
Terms with no word ranking can use (all
stopwords or shorter than three letters) are a usage error. `--topic`
repeats and every one must match, as in the lists; a segment carries its
session's topics and its own. `--since`/`--until` keep an entry created on
a day in the range, a session header whose `started`–`updated` span
overlaps it, and a segment whose `from`–`to` does. A hit's `title` is a
session's title, a segment's heading or `<id> (<tag>)` for an entry;
`active` is `null` for an entry, and an additive `status` field carries
the entry's or session's status. When hidden records matched and are left
out, stderr says how many. A default search (no `--kind`) that finds no entry
or session, with stored messages matching the same filters, ends stderr with
the count and the `--kind message` command that lists them, and `--json`
carries the count as `message_matches`
([output contract](./specs/output-contract.md)). The default kinds stay,
since message scores are not comparable with entry and session scores.

**Snippet length.** `SNIPPET_CHARS` (240, ellipses included) caps one
*fragment*: the window of a single text (an entry's content, its stated quote,
a session header's summary, goals and next, a segment's text, a message's turn)
flattened to one line and starting a little before the first matching word. The
`snippet` field is that fragment alone for a session header, a segment, a
message and a plain entry. For an entry that carries attribution or metadata it
is assembled from several parts, so it can exceed 240 characters: a stated entry
is `<statement label>: <fragment of the statement> | <speaker>'s words:
"<fragment of the quote>"` (two fragments plus the labels), a pass-captured
entry adds ` | outcome: <outcome>`, a finding adds ` [agent claim (<name>) as
of <date>; evidence: <pointer>]`, and an entry with a handoff mode or an
approval adds ` | handoff mode: <mode>` and ` | approved by <agent> on your
instruction "<quote>" (<session>, <date>)`. The suffixes and labels are not
cut. A consumer that needs a bound on the length must apply its own.

`--tag <tag>` (ORB-27683) keeps only the entries filed under that tag,
resolving its name or alias through the configured tag table, as `entry
list --tag` does. It combines with the query and the other filters, under
the same visibility rules. It implies entries:
`--kind session` or `--kind message` with it is a usage error (exit 2), and a
search with a tag never falls back to stored messages, since they carry no
tag. The echoed criteria name it as `--tag <tag>`, after `--kind`.

`--kind memory` searches current `now/` items, milestones and settled
memory history ([§15.5](#155-memory-one-fixed-shape)). It accepts date
bounds. Memory carries no tag, project, topic or group, so the command
refuses those filters in this mode.

## 7. Consistency routine

Removed in 0.8.0 with `scribe consistency`, `scribe.consistency-scan` and
the `scribe-consistency` job and routine (ORB-38979). Nothing now reapplies
approvals, opens stale-entry proposals or deactivates sessions on its own. A
session pass still closes open candidates whose tag has retired, as its
candidate write path always did ([§11.3](#113-the-shipped-tag-set-and-retired-tag-cleanup)); `scribe proposal
add` opens a proposal, and
only the `manual` route of [§5.7](#57-active-and-inactive-sessions) changes
`active`. The rest of this section records how the routine worked.

Before its removal in 0.8.0 the scan was model-free. It reapplied approvals,
closed candidates whose tags had retired, opened stale-entry proposals and
deactivated aged sessions. The separate [weekly profile
job](#156-the-weekly-profile-job) settles current memory items. The S6
file-store recovery and earlier session-start behavior below are historical.

The `scribe-consistency` routine (`0 6 * * 1`, weekly, seeded disabled)
ran `scribe.consistency-scan`. First it re-applied each approved proposal
whose older entry was still `active`: approval writes two files, and this
repaired a crash between them
([4_decisions.md](./4_decisions.md#one-markdown-file-per-record-metadata-in-yaml-frontmatter)). Then:

1. **Stale entries, model-free.** Each active entry past `review_after`
   with no `stale` proposal became a `stale` proposal. Nothing changed on
   an entry yet.

Until ORB-27911 step 2a the scan also paired overlapping entries of a tag
and had the `consistency` model label each pair, opening a `supersedes`
proposal for `contradicts` and `refines`. Daniel removed the model step:
"Any operations that require agent invocations … should be executed as
orbit jobs" ([4_decisions.md](./4_decisions.md#the-consistency-scan-and-stop-call-no-model)).
No supersession is detected now; `supersedes` proposals opened before stay
settleable.

Daniel sees open proposals at session start (the `SessionStart` hook returns
`scribe: 3 proposals to review — scribe proposal list`). The same hook adds
a continuation block when the session starting is not opted in and an active
session in that working directory's project was recorded within the last
day. With one possible record the block is one line:
`scribe: this may continue <selector> "<title>" (<role>, <group>) (recorded) — type /scribe on --from <selector> to keep recording`.
With several it is a header and one line per choice, six at most, then `scribe session list` for the rest.
Each line gives the selector `/scribe on --from` resolves (`s-<n>` unless another record's literal id is that `s-<n>`, else a unique id prefix of at least
eight characters; the full provider id when the short selector resolves elsewhere) and the record's title,
quoted, or `(untitled)` unquoted. When a seat chain holds the
session, its historical role (else its historical seat name) and group follow; the label stays when the candidate was replaced on its seat and when its group is closed. Ranking needs the starting session to hold a current open seat: that open group seat sorts
first (`same seat`), then a choice with the same seat role (`same role`), then the rest by recency. The
exact lines are in [the output contract](./specs/output-contract.md#hook-replies). This reminder does not
write the link ([§5.4](#54-session-links)). There is no such block when this session is
already opted in (its switch is on, or it already has a record), when no
active record in the project was updated that recently, or when the
sessions cannot be read; a read error is logged and the session still
starts. The agent is not told these lines. In an interactive session
(`CLAUDE_CODE_ENTRYPOINT` is `cli` or `claude-desktop`) it is given the brief instead, as
`additionalContext`: `scribe brief`, the one session-start page, model-free
and read-only. Its top block is the memory page of §13.6, kept whole (so
the design's Profile, Now and Milestones can replace it without touching
the rest); then `## Recent sessions`, the last five active records other
than the session starting, the working directory's project first, each
newest first, titles only (`- <id> · <date> · <project> · <title>`); then
`## Open claims`, every open proposal grouped by tag (its candidate's tag,
or for a consistency proposal the tag of the entry it would change), one
dated line each with its id and the words it rests on (`- <id> · <date> ·
<tag> · "<quote>"`). Every line carries its date and the caps are fixed,
because the page goes into every interactive session. The scribe skill has
the agent present it at the start of every interactive session. The brief
sits alongside the count rather than replacing it: the count is Daniel's
own line in every session, headless ones included, while the brief is
context for the agent, which headless runs, routines and drains do not
get. With no memory page, no session and no claim it adds nothing. The
JSON keeps each claim's statement, subject and the entries it would change
beside the quote, so the richer claim's context paragraph is one more
field. (Superseded by [§15.4](#154-the-brief-one-session-start-page) as
built in ORB-33239: the brief's text no longer lists the open claims, and a
claim alone injects nothing; an open question of the project names the
open proposals it links.) Daniel settles each open proposal in a
typed turn: `#scribe approve p-4` sets the older entry `superseded` (or
`retired` for a stale proposal) and records `superseded_by`; `#scribe reject
p-4` closes it for good. `#scribe retire <entry-id>` hides an entry directly;
`#scribe forget <entry-id>` blanks its text for good. Up to S11 agents
cannot settle proposals: settling is a `#scribe` instruction, which only a
user-typed turn carries. From S12 an agent may settle, with `scribe proposal
settle`, a proposal whose older entry is agent-authored; one about an entry
Daniel wrote stays his, settled only by `#scribe approve|reject`
([§1.1](#11-the-cli-agent-surface)). The orbit-office contradiction detector
(`app/packages/server/src/features/scribe/contradictions.ts`) contributes the
shape — newer side by date, held items, a resolve step — but not its
inputs, which were Orbit tasks fed by a ledger extractor that no longer
exists here.

As built (S6, model step removed in ORB-27911 step 2a; the scan itself was
removed in 0.8.0): `scribe consistency scan` (and `scribe.consistency-scan`)
ran the step above in the consistency app's `stale_candidates` rule, pure,
with `Store::reapply_approved`, `Store::open_proposals` and `Store::settle`
the three locked writes. An entry with a `stale` proposal in any state was
never offered again. A `stale` proposal's reason was scribe's own sentence,
and its quote the entry's first 200 characters. The store numbered the
drafts `p-<max+1>` under the lock, checking again that the entry was still
active and had no proposal, and masked their text with the redactor. The
scan changed an entry only by re-applying an approval.

**Deactivating sessions** (designed for S10, [§5.7](#57-active-and-inactive-sessions);
removed in 0.8.0). After the entry steps the scan ran one session step,
skipping pinned (`keep_active: true`) and inactive sessions:

1. **Age, model-free.** Every session whose last message was older than
   `[sessions] inactive_after_days` was deactivated, route `age`.

Until ORB-27911 step 2a a second step had the `consistency` model judge
pairs of an active session and a later entry Daniel wrote with a removal
cue, and deactivated the session, route `removed`, citing that entry
([4_decisions.md](./4_decisions.md#removal-evidence-is-daniel-authored-entries-only)).
It is gone with the model step: before 0.8.0 a session whose feature was
removed stayed active until it aged out or someone ran
`scribe session deactivate`; since 0.8.0 only that manual route changes
`active`.

The routine deactivated directly rather than proposing: an inactive
session is hidden, not changed, and `session activate` reverses it. Each
deactivation was one audit line (`target` `session:<id>`) and an
entry in the scan report's `deactivated`.

The settling verbs run in `scribe hook user-prompt-submit`, in prompt
order after the transcript check, one locked `Store::settle` each:
`approve` of a consistency proposal needs an open proposal whose older
entry is still `active` (refused `entry_not_active` otherwise), and writes `proposals.json` before
the entry, so a crash between them was what the next scan re-applied (the
scan was removed in 0.8.0);
`reject` of an approved proposal or `approve` of a rejected one is refused
`proposal_settled`; `retire` takes an `active` entry; `forget` takes any
entry not yet forgotten, clears `said`, `content`, `evidence`, `as_of`,
`quote`, `window` and `retirement_reason`, and clears every
proposal quote of it and the `reason`, candidate `quote`, `evidence` and
`admitted.matched` of every proposal about it. Session records are not erased. A repeated
instruction echoes `… — nothing changed` and is not audited; a change is
one audit line whose target is the proposal or entry, a refusal one line
with its code (`proposal_not_found`, `entry_not_found`,
`proposal_settled`, `entry_not_active`). `settled_by` is the typed turn's
cite with `message: null`: the `Stop` hook fills entries' message ids, not
proposals'.

## 8. Models

Scribe's deterministic commands prepare, verify and write records. Two
commands call a model directly through Scribe's confined local worker
(`app/work/`, [worker design](../worker/2_design.md)): `scribe summary run`
(Claude Code chats once summaries are on, plus the eligible weekly profile
rebuild) and `scribe status --check` (one small confined provider check that
writes nothing). For providers whose summary switch was never set, Orbit runs
the model activities described in
[§19](#19-replacing-the-five-model-callers-with-orbit-jobs-and-cli-primitives-approved);
when summaries are off for a provider, neither Orbit nor the local worker runs
its windows.

**Settings the shipped Orbit jobs use.** Each Orbit model step is an Orbit
`agent_loop` activity, and the crew that runs it is a plugin config key
(`plugin/.orbit-plugin/plugin.yaml` `spec.config.defaults`,
`schemas/config.json`). The job's prepare tool reads the key and returns the
crew in its output; the job passes that crew to the activity as `crew`. A key
that is unset or blank falls back to its default in the table below in the
prepare tool.

`session_distill_crews` is an optional weighted pool for window distillation,
written as Orbit writes crew pools: bare names drawn with equal weight
(`["haiku", "luna"]`) or `name:weight` entries (`["haiku:50", "luna:50"]`),
not mixed; weights 0 to 1,000,000, at least one positive, unique names, at most
16 entries. Prepare draws each window's crew deterministically from the
window's sealed basis, so the same window always draws the same crew, and names
a second crew with a positive weight from the rest of the pool as
`session_distill_alternate_crew`, or `null` when the pool leaves a single
eligible crew (for example `["haiku:1", "luna:0"]`, whose zero weight is never
drawn). Zero-weight entries are never drawn for either crew. An empty or absent
pool keeps the single `session_distill_crew` (installed single-crew settings
keep working) and names no alternate; a malformed pool is refused as
`not_configured` before any window is prepared. The alternate retry runs in the
pass and catalog jobs only. The window's correction retry
runs on the crew whose answer apply used (`answered_by`).

**Provider-bound session crews** ([ORB-37507]; [decision](4_decisions.md#session-windows-stay-with-their-transcripts-provider)).
`session_provider_only`, true by default, binds every model call of a session
window (distillation, header compression and the correction) to the crew named
for the provider that wrote its transcript: `session_claude_code_crew`
(default `haiku`), `session_codex_crew` (default `luna`) or
`session_antigravity_crew` (empty by default). The provider is the stored one:
the switch sealed into a pass or catalog window's basis, never the routine's
default provider or the caller's input, so a queue holding several providers' sessions routes each
window apart. While it is on:

- prepare returns the bound crew as both `session_distill_crew` and
  `session_header_crew`, `session_distill_alternate_crew` `null`, and the
  window's Orbit provider (`claude`, `codex` or `antigravity`) as
  `session_required_provider`, which the pass and catalog jobs pass to every
  model activity as `required_provider` ([ORB-37997]);
  `session_distill_crew`, `session_distill_crews` and `session_header_crew`
  are not read;
- `scribe.session-pass-failover` always returns `retry` `false`, `crew`
  `null`, so a timed-out window backs off instead of trying another crew;
- `scribe.session-pass-apply` refuses, as `invalid_input` and before it
  writes, an alternate answer or crew, a blank or missing first crew, a first
  or header crew other than the window's bound crew, and a basis prepared
  unbound, so the correction (which runs on `answered_by`) stays with the
  provider and never falls back to Orbit's run crew;
- the window's capture exclusions (the already-recorded statements and the
  `write` tags' recorded entries the model is asked to leave out) keep only
  entries and candidates recorded through the window's own provider (for an
  `entry add` quote, the provider whose transcript it was found in), and
  `cli` entries whose `session:` references all name that provider's
  sessions; the store's lexical duplicate check still sees every entry, so
  the cost is an occasional reworded duplicate across providers;
- the topics and terms the window offers for reuse come only from that
  provider's session records, and the open `now` memory items it lists only
  from items whose every source session is that provider's ([ORB-38052]), so
  an item whose sources span providers is listed in neither provider's bound
  window, and a bound window's model cannot close another provider's `now`
  item. Forgetting any source session removes the whole item, so no
  forgotten session's words stay behind under the remaining sources;
- the automatic pass skips the sessions of a provider with no crew: they stay
  due, count as `remaining` once due (not while caught up), record no failure
  and hold back no other session, and run once the crew is set. A named session or a catalog of such
  a provider is refused as `not_configured` before any model call, as is a
  window that names no provider; one crew named for two providers, or a
  non-boolean switch, refuses every session step; a model-free step names the
  empty crew and is never refused for a missing one;
- no prepare is refused for mixing sessions' text: capture, the catalog
  switch, memory refresh and the apply tools run as before. The binding
  is meant to gate session distillation, so
  `scribe.memory-refresh-prepare` prepares exactly as it does unbound, on
  `profile_refresh_crew` ([ORB-39042]). The portrait prepare, the last one
  refused while bound, was removed with the portrait ([ORB-38977]).

Orbit 0.61.0 and later check `required_provider` against the provider the
crew resolves to and refuse the activity before launch when they differ
([ORB-37945]), so a crew renamed or remapped in Orbit to another provider no
longer carries the window there. Earlier Orbit releases (the plugin admits
0.40.0 and later) ignore the key and run the crew by name, so the check needs
Orbit 0.61.0. An older
`scribe` binary ignores the setting and routes by the unbound crew settings:
upgrade the binary before the plugin. A window's request still carries the
titles and summaries of linked sessions, which are model-derived and may come
from another provider's sessions; no other session's transcript text,
recorded statement, topic, term or `now` title is sent. `false` restores the
unbound routing below.

| Use | Plugin config key | Default | Job and activity | Activity limit |
|---|---|---|---|---|
| Session window distillation (`session pass`, `session catalog`) | `session_distill_crew`, or the `session_distill_crews` pool when set | `haiku` (pool `[]`) | `scribe-session-pass`, `scribe-session-catalog`: `scribe_session_distill` | 300 s wall clock per attempt; the job step allows 360 s |
| Session header compression (the same two jobs) | `session_header_crew` | `haiku` | `scribe_session_header_compress` | 300 s wall clock; step 360 s |
| Memory profile refresh (`memory refresh`) | `profile_refresh_crew` | `haiku` | `scribe-memory-refresh`: `scribe_profile_refresh` (and `refresh_retry`) | 300 s wall clock per attempt; the job step allows 360 s |

Orbit crews choose the provider, model and effort. Configure the three crew
settings in the Orbit plugin. `portrait_crew` remains in the config schema and
is ignored, so a config written while the withdrawn portrait job existed still
validates. Scribe carries `[user] name` and the active
`[instructions]` overrides to the activities. Its `config.toml` contains
redaction settings and rejects the retired model tables. See the
[migration in §19.5](#195-deletions-and-configuration-migration-after-approval).

Mutating commands admit audit starts through the kit write-ahead log.
The binary settles outcomes after rendering. The log records provenance,
ids, outcomes and error codes. It excludes arguments, record content and
model text. See the [audit decision](./4_decisions.md#command-audit-moves-to-the-kits-write-ahead-log).
A hook run records one logical audit item per entry written
(`target` the entry id), per refusal and per failed line (`target`
`session:<id>`, with its `error_code`) and per cite filled. A session start that
records a deferred ancestry check, and a typed `UserPromptSubmit` that consumes
one, each write one success line (`target` `session:<id>`, no `error_code`); a
check that fails to record or consume writes one failure line with its
`error_code` instead. A `UserPromptSubmit` or `Stop` run that stores a group
member's new typed turns writes one more content-free success line for the run
(`target`
`session:<id>`, no `error_code`), however many turns it stores. A run that
changed nothing (no `#scribe` line, no deferred check to consume, no new group
turn, a replay, a `Stop` with no missed instruction or waiting cite) writes
none.

## 9. Concerns & Honest Limitations

- **Provenance is an accident guard.** Any process running as Daniel can
  pipe forged JSON into `scribe hook user-prompt-submit` or edit `~/.scribe`.
  The transcript checks stop a confused agent, not a hostile one (STD-05 R5).
  Agents with shell access use the CLI. The Orbit plugin advertises zero
  Scribe tools over MCP ([§1](#1-boundary-and-surfaces)).
- **Claude Code hook details are partly verified.** S2 confirmed against
  Claude Code 2.1.317 on dk-server-1 that `plugin/claude-code/` validates
  (`claude plugin validate`, also `--strict`), installs from the local
  marketplace into a throwaway `HOME`, and is listed with two hooks,
  `UserPromptSubmit` and `Stop`. Whether the reply's `systemMessage` reaches
  Daniel and its `additionalContext` the agent needs a live session and is
  the S2 manual check below; `decision: "block"` and whether `/scribe`
  reaches the hook without a command file are S4's to confirm; if `/scribe`
  needs a command file, S4 adds one whose only effect is the same hook call.
  S4 added `commands/scribe.md` and registered `SessionEnd`.
- **S4 manual check in a live session: passed, headless (2026-11-03, Claude
  Code 2.1.317, macOS).** Run by the on-call orchestrator (ORB-21760) with
  `claude -p` against an isolated `CLAUDE_CONFIG_DIR` and `SCRIBE_ROOT`,
  plugin `scribe@scribe-local` installed from `plugin/claude-code`
  (`claude plugin details` lists the `UserPromptSubmit`, `Stop` and
  `SessionEnd` hooks and the `scribe` command). `/scribe on` is delivered to
  the hook and blocked before the model (`UserPromptSubmit operation blocked
  by hook:` followed by the status line, no model turn, cost 0); in one
  session (`--session-id`, then `--resume`) a second `/scribe on` said
  "already on since <time> — nothing changed", and `/scribe status` reported
  "the final pass is due; no record yet". A fresh session reported "off —
  never switched on". `-p` ends a session after each call, so every call set
  `final: true` in `control.json`; `/scribe:scribe on` was not needed. After
  a chat in which the prompt defined "level 4" in its own words,
  `scribe session pass --json` reported one `written` pass with zero dropped
  terms, and the session record carried `terms: [{term: "level 4", said:
  <the typed sentence>, message: <uuid>}]`; a session turned on but with no
  chat was reported `unchanged`. A session never switched on has no entry in
  `control.json` or `sessions/`. Not checked: the interactive terminal
  rendering of the block message, and `final` through a real interactive
  `SessionEnd`.
- **S2 manual check in a live session: passed, headless (2026-11-03, Claude
  Code 2.1.317, macOS).** Run by the on-call orchestrator (ORB-21760) with
  `claude -p` against an isolated `CLAUDE_CONFIG_DIR` and `SCRIBE_ROOT`, the
  plugin installed from the local marketplace (`scribe@scribe-local`). A
  prompt with `#scribe decisions: S2 live check` wrote `decisions-1`; asked
  to repeat any line starting with `scribe:`, the agent quoted
  `scribe: added decisions-1 to decisions — "S2 live check"` from the hook's
  `additionalContext`, so the agent sees the reply. After the reply
  `cite.message` was a uuid, not `null`, so the `Stop` hook found the prompt
  by its hash. `#scribe add it to rituals` was refused (no `rituals` tag in
  the defaults) and the agent relayed the refusal. Not confirmed: that the
  `systemMessage` renders in the interactive terminal for Daniel, which `-p`
  mode does not show; check it the first time `#scribe` is used in an
  interactive session.
- **S3 manual `claude -p` check: passed (2026-11-03, Claude Code 2.1.317,
  macOS).** Run by the on-call orchestrator (ORB-21760) from `zsh -lc` with
  the command the adapter builds: a cleared environment holding only
  `PATH`, `HOME`, `LANG` and `CLAUDE_CODE_OAUTH_TOKEN`, then
  `claude -p --safe-mode --tools "" --model claude-haiku-5-5
  --output-format json --json-schema <schema-json>` with the prompt on
  stdin. The CLI accepted `--safe-mode` and `--tools ""` together and
  `--json-schema` in the inline `<schema-json>` form, authenticated from the
  OAuth token alone, exited 0 with `is_error: false`, and returned the answer
  object `{"message":"m-1","span":"hello world"}` in `structured_output`
  (also as a JSON string in `result`). With the scribe plugin installed in the
  configuration directory used (`claude plugin list` shows it), the prompt's
  embedded `#scribe` line fired no hook: the store kept one entry and the
  audit log kept three lines. The run took two turns (`stop_reason:
  tool_use`), which is the CLI's own structured-output step, not a user tool.
  Not checked: that the model had no tools beyond that step (the output
  lists none, and `permission_denials` was empty).
- **The prompt hash must match the transcript's text.** The `Stop` hook
  finds the prompt by hashing the transcript's user text. If Claude Code
  records a prompt differently from what it passed the hook (expanded
  pasted blocks, attachments), the cite stays `message: null`; the entry
  is still written and cited by session, line and hash.
- **One host, one store.** Sessions on the Mac and on dk-server-1 write
  separate `~/.scribe` stores; `ask` on one host does not see the other.
  Sync is open ([3_vision.md](./3_vision.md)).
- **Lexical retrieval misses paraphrase.** "merge strategy" will not find an
  entry that only says "squash". BM25 over a few thousand short entries is
  the start; [3_vision.md](./3_vision.md) records when to revisit.
- **The activity sees prepared inputs.** An Orbit crew receives the bounded
  input for its session, memory or group operation.
- **An unrelated pair is judged again.** `unrelated` labels are not
  stored, so a pair the model found unrelated is offered on every scan
  until one entry stops being active; the cap of 40 pairs, newest first,
  bounds the cost, but an old unrelated pair can keep a newer one waiting.
- **Passes can span runs.** Each job starts at most 25 iterations. A
  90-second loop budget gates the start of each iteration so a window can
  finish its first, alternate-crew and correction attempts (300 s each,
  360 s steps) within the routine's 35-minute timeout.
  Eligible sessions and unprocessed windows wait for the next run.
- **Cataloging requires host opt-in.** The routine ships disabled. Enable
  it on the host or run `orbit run job scribe-session-pass`. Automatic
  retries can wait up to an hour. A job input explicitly naming sessions
  bypasses backoff. `scribe session list` shows which sessions are due, and the
  `session list` JSON plus the `session show` detail report a failing session's
  failure count, last error code and retry time (the human `session list` table
  carries no failure fields).
- **A guessed referent is still an entry.** When Haiku fails, the fallback
  records the previous assistant message; the echo says so, but an
  unattended guess stays until Daniel retires it with `#scribe retire`.
- **A referent costs the prompt up to about 21 seconds.** The hook waits
  for the model (20 s budget, 1 s grace) before the prompt reaches the
  agent; the hook's own timeout is 30 s, so two referent lines that both
  time out in one prompt overrun it and Claude Code ends the hook.
- **Whole-file rewrites.** Each tag is one file rewritten per entry; fine
  for thousands of entries per tag.
- **Stale is a date, not a judgement.** `review_after` flags age; whether a
  preference still holds is Daniel's call through the proposal.
- **The plugin is unverified live (S5).** `orbit plugin validate --render`
  and `orbit plugin test` pass against Orbit 0.44.0, but no workspace has the
  plugin installed. The rendered sandbox grants writes to
  `{{plugin_state}}` and Orbit's own state only, so a `claude -p` that must
  write under `~/.claude` may fail inside the plugin while it works from the
  CLI; `orbit.search` and `orbit.task.show` through the callback channel are
  exercised only against a fake `orbit`. The operator's live check
  ([ORB-21760]) installs the plugin and asks one lookup and one model
  question through `mcp__orbit__scribe_ask`.
- **Orbit tasks are the bound workspace's by default.** The orchestrator
  lookup reads `orchestration` tasks from the workspace the call is bound to
  (or `task_workspaces`); §6.5's `ws_constellation` holds them only if the
  plugin is called there or that setting names it, and Orbit refuses a
  federated search inside a managed run.

- **The agent surface serves the Mac only.** The store is on the Mac, so
  the `scribe` skill helps sessions there; box workers still cannot read or
  write scribe. A worker that needs Daniel's context gets it in its task.
- **An agent's name is attribution, not identity.** `--author` is a label
  an agent chooses; `kind: agent` is what scribe can know ("written through
  the CLI"). scribe enforces no ownership between agents: any agent may
  update or retire another's note or settle any agent proposal, and the
  record keeps who did. Daniel's words come only from his typed prompt
  through the hook, so no CLI write records `kind: daniel`; a process
  running as Daniel can still edit `~/.scribe` (STD-05 R5). The guard that keeps agents from settling Daniel's entries
  is a refusal in the CLI, not a permission. The audit log records every
  write's command and target.
- **Removed-feature judgement can be wrong.** Haiku may read "removed the
  old flag" as the removal of the session's feature. The quote is checked
  against a Daniel-authored entry only — model-written session text and
  agent-written entries never count, so injected or agent-supplied words
  cannot satisfy the check — the session is only hidden, and
  `session activate` brings it back, but a wrong deactivation is silent
  until someone looks with `--include-inactive`.
  `session list --include-inactive` shows `active` and the scan report
  lists every deactivation.
- **Path mentions guess a project.** `transcript list` attributes a
  constellation-root session by counting path mentions; a session that
  reads many orbit files to change scribe is attributed to orbit. Daniel
  picks, and `--project` on `catalog` overrides it.
- **An upgraded record has one long segment.** A record converted from
  format 3 has a single sealed segment of up to about 4,000 characters,
  ranked as one unit; the rebuild that once split it was removed in
  [ORB-38973] ([§5.6](#56-rebuilding-a-record)).
- **Catalogs cost model calls.** A long session is dozens of windows;
  catalog runs them with no deadline from the CLI. Daniel runs them a few
  at a time.

## 10. Slice plan

This is the original slice plan. Each slice is one Orbit task on
`agent-main`, in order. Each must pass
`make ci-fast`, `make ci-lint`, `make goldens` and the tests it adds, and
update these docs and [specs/](./specs/) for what it builds.

**S1 — Domain and store.** Replace the note example with entries, tags,
session records, control state and proposals, and the read-only CLI.

- `note.rs`, `query.rs`, the `note` noun, `notes.json` and their tests and
  goldens are gone; `entry`, `tag`, `session`, `verbatim` and `store` exist
  as in [§2](#2-layering)–[§3](#3-storage) and [§6.4](#64-the-verbatim-check).
- Entries and session records are Markdown files with the frontmatter in
  [§3](#3-storage); a record with missing or unknown frontmatter keys is
  refused, naming the file.
- `scribe entry list [--tag <tag>] [--status <status>] [--project <p>]
  [--topic <t>]`, `entry show <id>`, `session list [--project <p>]
  [--topic <t>]`, `session show <id>`, `proposal list`, `tag list` work in
  table, plain and `--json` modes against a fixture store, and against a
  read-only root.
- A store with a newer `format`, a root open to group or others, or a linked
  file is refused with the template's errors; golden tests cover every help
  page.
- The redactor masks a configured credential value in every free-text
  field it covers, and a unit test pins that inventory.
- `specs/store.md` and `specs/output-contract.md` describe the new
  documents and payloads; `ARCHITECTURE.md`, the dependency script and the
  code section of `AGENTS.md` (the `note.rs`/`query.rs` and `notes`
  envelope wording) and `README.md` describe the new modules and envelopes.

**S2 — `#scribe` capture (no model).** The `UserPromptSubmit` hook and the
Claude Code package.

- `scribe hook user-prompt-submit` with a fixture hook payload writes exactly
  one entry per `#scribe` line for forms 1 and 2, with `said`, `content`,
  `cite` and an echo carrying tag, text and id.
- Lines in fences and blockquotes, and bare `#preference` markers, write
  nothing; a line in a `<pasted_content>` block is his and is read as typed; an unknown tag is refused with the configured
  list; replaying the same payload writes nothing new.
- Every write and admitted refusal is audited with ids and error codes
  only; a `store_too_new` preflight refusal has no audit effect
  ([§1.1](#11-the-cli-agent-surface)).
- `plugin/claude-code/` installs locally and a manual check in a live
  Claude Code session confirms the reply is shown to Daniel and the agent;
  the result is recorded in this doc ([§9](#9-concerns--honest-limitations)).
- `scribe hook stop` fills the cite's message uuid from the transcript.

**S3 — Referents and the models port.** Form 3 and `ClaudeCliModels`.

- With a fake `Models`, `#scribe add this to preferences` records the chosen
  span with `content_from.role`; a span failing the verbatim check, a
  timeout and a model error each still write exactly one entry, the
  fallback, with an echo that says it was guessed.
- `ClaudeCliModels` launches from a cleared allowlisted environment in its
  own process group and is killed and reaped at its budget (tested with a
  fake `claude` script on `PATH` under a temp `HOME`).
- The argv carries `--safe-mode` and `--tools ""` (asserted on a fake `claude`
  that records its argv), and a manual `claude -p` run with those flags is
  recorded in [§9](#9-concerns--honest-limitations).

**S4 — `/scribe on` and session records.**

- `/scribe on|off|status` updates `control.json`, blocks the prompt and
  reports status; `on` twice is a no-op that says so.
- `scribe hook stop` marks due by minutes or turns; `session-end` marks
  final; neither calls a model.
- Session pass prepare and apply with fixed answers write one record per due
  session within budgets, advances `scribed_through`, writes no entries,
  and keeps the previous record when the model output is invalid.
- A session never switched on is never read (a test transcript for it is
  untouched and absent from the store).
- A pass keeps a term only when its `said` is a verbatim span of one of
  Daniel's turns; a term quoting an assistant turn is dropped.

**S5 — The Orbit plugin tree and `ask`.**

- `plugin/.orbit-plugin/` passes `orbit plugin validate --render` and
  `orbit plugin test`; a conformance test asserts `scribe.ask` is the only
  tool with an `mcp_scope` other than `none`.
- With a fake `Models` and fixture tasks, `ask` returns `no_record` without
  a model call when nothing matches, drops claims whose quote or cite fails
  and counts them, returns `conflict` with both cites for two disagreeing
  entries, and excludes hidden entries unless `include_hidden`.
- `scribe question ask "<question>" --json` and the `scribe.ask` tool
  return the same payload for the same store.
- "can you fetch me last session summary?" returns `"status": "record"`
  with the newest session record in scope, its fields byte-identical to the
  stored record, and makes no model call; a non-lookup question still goes
  through retrieval and answering.
- "graduate to level 4" returns the session records whose `terms` hold that
  phrase with their defining spans, and "last on-call session for orbit"
  returns the newest matching assignment task's execution summary verbatim,
  both without a model call.

**S6 — Consistency routine.**

- `scribe consistency scan` with a fake `Models` turns a contradicting pair
  into one `supersedes` proposal, a stale entry into one `stale` proposal,
  and never re-proposes a settled pair; and a scan re-applies an approved
  proposal whose older entry is still `active`.
- `#scribe approve p-<n>` marks the older entry `superseded` with
  `superseded_by`; `reject` closes the proposal; `retire` and `forget`
  behave as [§3](#3-storage) says; none is reachable from any Orbit tool.
- The `SessionStart` hook reports the open-proposal count; the two routines
  ship seeded disabled.

**S7 — Discussions.**

- `#scribe distill this discussion as "<title>"` with a fake `Models` writes
  one discussion in the [§3](#3-storage) shape whose every quote passes the
  verbatim check against Daniel's turns; a point quoting an assistant turn
  is dropped and counted in the echo.
- `#scribe add this to <slug>` on a discussion Daniel edited by hand
  appends new points after the last one and leaves every existing line
  byte-identical.
- `ask` answers "what did we conclude about <subject>" from a store
  discussion and from a fixture `discussions_readonly` directory, and scribe
  never writes into that directory.

S8–S14 were designed on 2026-11-10 ([ORB-23892]) and are filed one Orbit
task each, in this order; S7 does not block them. Acceptance is observable
CLI behaviour; tests follow the repository's rules in `AGENTS.md`.

**S8 — Store format 4 and its read paths.** Depends on nothing.

- `FORMAT` is 4 and `UPGRADES` gains one appended step; a format-3 store
  loads unchanged on disk, and the next write of each document persists
  format 4. A format-3 session record reads as a header (its summary,
  goals and next) over one sealed segment `origin: upgrade` holding its
  summary and outcome, `active: true`; a format-3 entry reads `author:
  {kind: daniel, name: daniel}`; a format-3 proposal reads `author: {kind:
  scribe, name: consistency}`. An older build refuses a format-4 store.
- Session records parse and write in the [§3](#3-storage) shape: the
  `log` metadata and the `## Log` body agree (numbers, headings, order),
  only the last segment may be open, and a record that breaks this is
  `store_corrupt` naming the file. `active`, `keep_active`,
  `active_change` and `cataloged_by` parse and write; entries carry
  `author` and `updated_by`, proposals `author` and `settled_author`,
  control switches `cataloged_by`; `#scribe` lines write `{kind: daniel}`.
  Redaction covers segment headings and texts and `active_change.reason`.
- `session show <id>` prints the header and the log's table of contents;
  `--log` adds every segment's text; `--segment <n>` and `session show
  session:<id>#<n>` print one segment; an unknown segment is
  `segment_not_found`. `session show --json` adds `active`, `keep_active`,
  `active_change`, `cataloged_by` and `log` (each segment with its text);
  `outcome` stays in the payload as `""`.
- `session list` orders records by `updated`, newest first, ties by id; the
  order applies before `--limit`, so the N shown are the most recently
  updated. Internal reads keep the chronological `SessionOrder::Started`
  default; `group show` reads its stored seats and does not go through this
  select, so its transcripts stay in join order.
- `session list` leaves inactive sessions out unless `--include-inactive`;
  `ask` leaves them out of evidence and lookups unless `include_hidden` and
  counts them in `hidden_matches`.
- `ask` ranks session headers and segments as separate units and cites a
  segment as `session:<id>#<n>`; a claim quoting a segment is checked
  against that segment.
- `specs/store.md`, `specs/output-contract.md` and the goldens describe
  the new shapes.

As built (S8):

- Passes are S9's to rewrite, so S8 keeps the session model's answer
  shape and maps it onto the log: the answer's `outcome` becomes the text
  of the open segment (its heading the title, cut to 80 characters;
  `windows` counted up; `to` and `last_message` from the window), a log
  with no open segment gains segment `n + 1` when the outcome is not
  empty, and the final pass (or a `SessionEnd` with nothing new) seals the
  last segment. A pass carries `active`, `keep_active`, `active_change`
  and `cataloged_by` over from the record on disk. The model still sees
  the open segment's text as the previous record's outcome.
- The format-3 body is converted while the record is decoded, because
  `UPGRADES` steps see the frontmatter only; the step fills the segment's
  metadata and the decoder its text.
- `tags.json` is S12's ([§3](#3-storage)), not S8's: nothing reads or
  writes it yet. The agent-entry shape (`content_from: {kind: agent}`,
  `cite: null`) and the `Store::set_active` write are S12's and S10's;
  S8 parses and writes the fields they will set.
- `hidden_matches` counts inactive sessions that retrieval matched; a
  lookup that skips an inactive session does not count it, as a lookup
  never counted hidden entries.
- A lookup's session record carries every segment in `--json`; its table
  view prints the header and the log's table of contents.
- `session list` without `--include-inactive` prints a stderr notice when
  inactive sessions matched; the JSON envelope's `total` counts only the
  sessions listed.

**S9 — Passes write segments; `session rebuild`.** Depends on S8.

*Milestone record. The `session rebuild` bullets below were removed in [ORB-38973] ([§5.6](#56-rebuilding-a-record)); they stay as the milestone's history.*

- With a fake `Models`, a pass sends the header, the open segment and the
  sealed segments' headings only, never a sealed segment's text; writes
  the header and the open segment; and opens each `new` segment at its
  `starts_at`, sealing the one before. Message ranges, `from`, `to` and
  `windows` follow [§5.5](#55-the-log-segments-and-sealing).
- An answer whose segment text exceeds 900 characters, whose heading
  exceeds 80, whose `starts_at` is outside the window or out of order, or
  whose header breaks a budget gets one retry naming the refusal, then
  applies the deterministic budget/start repairs of §5.5 if the retry still
  misses only those rules. Other invalid answers fail with
  `session_answer_invalid`, keeping the previous checkpoint. Header-only
  length failures use compression rather than resending the window; all
  other failures use the full-window retry.
- scribe seals the open segment after `[catalog] segment_windows` windows
  (3), after cutting an overlong open text with no successor, and at the
  final pass's last window; a sealed segment is
  byte-identical on disk after every later pass.
- `scribe session rebuild <id> --author <name> --confirm` replaces an
  upgraded record with one built from its transcript (`origin: rebuild`),
  keeping `id`, `created`, `links` and the activity fields; without
  `--confirm` it refuses with `confirm_required` and changes nothing; a
  session without a transcript is `transcript_missing`; an on-and-due
  session is `session_busy`; an interrupted rebuild resumes from its
  checkpoint and the record is untouched until the last window.

As built (S9):

- The model port now answers with the header, `open` and `new` of §5.5;
  the legacy `outcome` is no longer requested. The public record JSON keeps
  `outcome: ""`. Header summary is bounded to 1200 characters; the prompt
  targets 900 and gives the current length. Header-only compression and
  the tolerant `open` rules follow §5.5. Segment
  content, ordered starts, ranges, timestamps and sealing are checked in
  `scribe-core::pass`; a refusal retries once, then repairs only the allowed
  budget/start misses. Unrepairable failures retain the bounded, redacted
  pass failure reason introduced before S9.
- `[catalog] segment_windows` parses as a positive integer (default 3).
  The store compares every sealed segment before any record replacement
  by a pass and retains its bytes through redaction. Pass reports add
  `segments` and `segments_sealed`; a final pass with no new messages also
  counts the segment it seals without calling a model.
- `session rebuild` checkpoints the same session shape in
  `.<id>.rebuild.md`, with `updated` pinning the visible record revision.
  A separate owner-only `.<id>.rebuild.lock` serializes rebuilders; it is
  released by the OS on interruption and skipped by readers. Every window
  is redacted and written under the store lock. Final replacement compares
  the visible revision, and a mismatch re-reads the transcript, folds in
  newer messages and retries. The successful replacement removes the
  checkpoint and preserves the latest identity, links and activity fields.
- `--author` names the requesting agent in the rebuild's pass report;
  `cataloged_by` keeps its original attribution. Rebuild does not alter
  control state. Once the store compatibility preflight admits it, its
  refusal and success each write one audit line with the session target; a
  `store_too_new` preflight refusal has no audit effect. The current audit
  split is in [§19.3.4](#1934-session-rebuild-scribe-session-rebuild-job),
  which supersedes this summary. Repeating the confirmed command resumes
  after a failed model window. No persisted shape changes beyond S8 were
  needed.

**S10 — Active routes.** Depends on S8.

- `scribe session deactivate <id> --author <name> --reason <text> [--cite
  <ref>]` and `scribe session activate <id> --author <name> [--reason
  <text>] [--pin|--unpin]` change `active` and `keep_active`, record
  `active_change` with route `manual`, and write one audit line; a repeat
  is `nothing changed` with no audit line; deactivating a pinned session
  unpins it and says so.
- `[sessions] inactive_after_days` (default 120) parses; zero or a
  non-integer is `config_invalid`.
- `scribe consistency scan` deactivates every active, unpinned session
  whose last message is older than the limit (route `age`), and, with a
  fake `Models`, a session whose removed-feature pair is labelled
  `removed` with a verbatim quote (route `removed`, cite the later entry);
  a label whose quote fails is dropped and counted; pinned sessions are
  never deactivated by the scan. The report lists `deactivated`.

As built (S10):

- `activity::set_active` applies one route to a loaded record and
  `Store::set_active` writes it under the lock; the scan's deactivations
  go through `Store::set_active_many`, one lock for the batch, each
  checked again on disk. `session activate` without `--reason` records
  scribe's sentence (`activated by hand`, `pinned by hand`, `activated
  and pinned by hand`, …); a `--reason` over 300 characters is refused as
  a usage error rather than cut (a model's reason is cut). `--cite` is
  one token of at most 200 characters and must name a record that
  exists: `session:<id>` (a unique prefix is stored in full),
  `session:<id>#<n>` (segment `n` must exist) or an entry id; anything
  else, or a record that is not in the store, is a usage error and nothing
  is written. Activity belongs to the whole session, so a segment cite as
  the id is a usage error.
- Ids were exact (or `session:<id>`) in S10; S11 added unique-prefix
  resolution (`id_ambiguous`), the CLI agent surface's rule
  ([§1.1](#11-the-cli-agent-surface)), to both verbs.
- A record with no segment yet counts its age from the later of `started`
  and `on_since`, never from `updated`.
- Removed-feature candidates are built only from active entries Daniel
  wrote; session headers, segments and agent-written entries are never
  evidence. One unit of each later entry is paired with a session (its newest), ties
  are broken by session id, and the model call is a separate
  `Models::removal` request (`REMOVAL_SCHEMA`: `pair`, `label`, `feature`,
  `reason`, `quote`) on `models.consistency`. A `removed` label with an
  empty reason gets scribe's sentence naming the feature. The report's
  `deactivated` items also carry the `quote`, and a failed batch is
  listed in `failed_removal_batches`, numbered apart from the entry
  batches. In the plugin call, a removed-feature batch after the scan's
  first model call starts only before the call's deadline, as entry
  batches do. A failed per-session store write is listed in
  `failed_deactivations` and audited with its session id and error code;
  other sessions in the scan continue.

**S11 — CLI read surface.** Depends on S8.

- `scribe search "<terms>"` returns hits ranked as `ask` ranks
  them, with no model call and no Orbit call, in table, plain and `--json`
  (envelope key `hits`); `--kind`, `--project`, `--topic`, `--since`,
  `--until`, `--include-hidden` and `--limit` narrow it; hidden entries
  and inactive sessions appear only with `--include-hidden`.
- `entry list` and `session list` take `--since`, `--until`, `--status`,
  repeated `--topic` (all must match) and repeated `--related` (any may
  match); `entry list` takes `--author`, `--author-kind` and
  `--user-backed`; `proposal
  list` takes `--state`, `--since`, `--until`, `--entry` and
  `--author-kind`. A bad date is a usage error.
- Every command that takes an id accepts a unique prefix of at least four
  characters; an exact id wins; an ambiguous prefix exits 2 with
  `id_ambiguous` listing the candidates.

**As built (S11).** `scribe search` is `command/search.rs` over
`scribe_core::search` ([§6.8](#68-scribe-search)). `EntryFilter`,
`SessionFilter` and the new `ProposalFilter` hold the filters, with the
dates as `record::DateRange` (both days included): an entry's day is its
`created`, a proposal's its `opened_at`, and a session matches when any
day from `started` to `updated` is in the range. A session's `--topic`
and `--related` match its record's or any segment's (format-4 records
keep them per segment). `--status` on `session list` is `open` or `final`;
`--until` before `--since` is a usage error like a bad date. Id prefixes
resolve in the store (`store/ids.rs`), reading only: entries and
proposals as S12 built them, and sessions against both their records and
their switches, for `session show|deactivate|activate` and `session
pass --session`; a write's audit line names the full id. The plugin's
`session pass` call and the hooks (`#scribe approve|reject|retire|forget`,
`/scribe link`) still take exact ids: they are not commands an agent types
at a shell, and Daniel's ids there come from scribe's own replies.

**S12 — CLI write verbs with authors.** Depends on S8.

- `entry add`, `entry update`, `entry retire`, `tag add`, `tag update`,
  `proposal add`, `proposal update` and `proposal settle` exist as in
  [§1.1](#11-the-cli-agent-surface); each requires `--author`, records
  `{kind: agent, name}`, writes one audit line per change or per refusal
  after admission, and prints the record it wrote. A `store_too_new`
  preflight refusal has no audit effect (the audit rule is in
  [§1.1](#11-the-cli-agent-surface)).
- The guard: changing a Daniel entry's content, retiring it, or settling
  a proposal whose older entry is Daniel's is refused `daniel_only` and
  changes nothing; opening a proposal against a Daniel entry works, and
  `#scribe approve` settles it.
- `tags.json` holds agent tags; `tag list` shows config and store tags
  with a `source` column; a store tag clashing with a config name or alias
  is refused `tag_conflict`; `tag update` of a config tag is
  `tag_configured`; `#scribe … to <store tag>` files under it.
- `ask` labels agent entries `agent note (<name>)` and weights them 1.0×;
  with a fake `Models`, an agent entry is never cited as Daniel's words.

**As built (S12).** All eight CLI write verbs are implemented, with
unique entry/proposal prefixes, agent authors, no-op output and audit
suppression, redaction and locked atomic writes. Daniel entries accept
only metadata patches through the CLI; human hook settlement is unchanged.
Config and store tags share routing, with source and author in `tag list`.
The store writes **format 5**, superseding this design's format-4 sketch:
the workspace guide requires a version bump for nullable agent citations,
the new provenance variant and additional metadata. Entry retirement
reasons and proposal updaters are retained; tag updaters are retained too. `proposal update`
was later removed in maintenance mode (ORB-38974, 2026-12-19).
`entry add` of a statement an active entry of the same tag and project
already covers writes nothing and exits 1. Plain text and `--json` name
the existing id, and `--json` carries the stable code `already_covered`
(the message is `already covered by <id>; nothing written`). The audit
line carries that code, not the statement. Retired, superseded and
forgotten entries do not block the new entry.
See the S12 decision and the current store/output specs. `ask` gives agent
entries a 1.0× base weight (the existing named-tag boost still applies).
When agent evidence is packed, answers use checked quotes with source
labels instead of forwarding potentially misattributed model prose.

**S13 — The skill and the tmux popup (the popup removed by ORB-27911).** Depends on S11 and S12.

- `plugin/claude-code/skills/scribe/SKILL.md` ships in the Claude Code
  package and `claude plugin validate` accepts it; it teaches the commands
  in [§1.1](#11-the-cli-agent-surface), when to `ask` instead, the
  `--author` rule and the guard, and every command it names exists with
  the flags it shows.
- The popup lists sessions, entries, proposals and
  transcripts in fzf with `show` as the preview, opens a record with
  `--log` in the pager on Enter, copies the id on `ctrl-y`, and exits 1
  with an install hint without `fzf`; the `display-popup` binding is
  documented in `scribe tmux --help`. (Shipped first as
  `plugin/tmux/scribe-tmux`; see the note below.)

**As built (S13).** The skill and the popup ship as designed, with two
honest adaptations to what the binary offers today. There is no
`proposal show` (a proposal is read through `proposal list`), so the
popup's proposal preview and Enter view format the proposal's list row
field by field, which carries every field a proposal has. S14 has
since landed: the backfill view runs `transcript list` for the last 30
days and shows one notice row when that list is empty or fails, and
Enter on a candidate leaves `/scribe catalog <id>` in the tmux paste buffer
(`scribe session catalog <id> --author daniel` until ORB-24030).
The popup was first a standalone script, `plugin/tmux/scribe-tmux`, that
nothing installed; it is now the `scribe tmux` subcommand (the same
script embedded in the binary, with its README folded into
`scribe tmux --help`), and the Enter and preview views request
`--format table` explicitly, because `show` through a pipe prints only its
list line, so the first version's preview and Enter views showed no
summary, log text or entry detail. The list rows then started with the
36-character id and cut the title off; rows now lead with the date, status
and title as above (hidden `tmux rows` and `tmux preview` modes of the same
binary build them; `session list`, `entry list`, `proposal list` and
`transcript list` print what they always did, and the popup reads their
records in process). The hidden modes are not listed in help (STD-01 R25,
R31: they are read-only, write nothing and exit 0, 1 or 2 like any command,
and `--help` on them works) and follow the output rules: payload on stdout,
color only when asked for and allowed by `NO_COLOR` and `TERM`. The script prefixes each row with a hidden kind field so one fzf
invocation's `ctrl-s`/`ctrl-e`/`ctrl-p`/`ctrl-b` reloads, its
`alt-a` hidden-toggle and its `ctrl-y` copy all know the record's noun
and id; `crates/scribe/tests/tmux_popup.rs` drives `scribe tmux` through a fake
`fzf` against the real binary. The skill names only commands and flags
the built binary has (checked against its `--help`). It teaches
`transcript list` and `transcript show` as read-only, and it says
`session catalog` is Daniel's.

**S14 — Backfill by name.** Depends on S9.

- `scribe transcript list --since <date>` lists uncataloged transcripts
  with `project`, `project_mentions`, `started`, `ended`, `bytes`,
  `daniel_turns` and `first_prompt`, at least `--min-turns` (20) of
  Daniel's turns, attributed by `[projects.<slug>] paths`; it writes
  nothing and works on a read-only root. `transcript show <id>` prints one
  row with Daniel's first five turns.
- `scribe session catalog <id> --author <name>` switches a never-switched
  session on with `cataloged_by`, runs every window with no deadline,
  marks it `final` and off when its transcript is a day old, and writes no
  entries; a session with a record or a `/scribe on` switch is refused
  `session_cataloged`; a failed catalog resumes on the next run.

**As built (S14).** `transcript list` and `transcript show` read only: no
lock, no audit line, and they work when the store root is not writable.
`--since` is required. `--until`, a repeated `--project` (any of them)
and `--limit` are accepted, as §5.8 specifies; the task text named only
one `--project`. Rows are newest first by `started`. A transcript is
uncataloged when it has no session file — a file that did not parse still
counts — and no switch. A provenance failure is skipped with no warning.
`project_mentions` counts non-overlapping, case-sensitive path fragments
and includes zeros; a tie takes the lexicographically smaller slug, else
the cwd's project. `first_prompt` and each of the five show turns are
whitespace-collapsed and cut to 300 characters, with no ellipsis. A file
with no parsed times is left out, because a date bound is always set.
`cwd` is on the row, as §5.8 specifies.

`session catalog` checks the transcript and the redactor before it writes
the switch. `cataloged_by.by` is `{kind: agent, name}` under the caller's
name, and a reserved name is refused `reserved_author` before the
transcript is resolved; `{kind: user, name: user}` comes only from
`/scribe catalog <id>` (ORB-24030, which replaced an interactive-terminal
`--author daniel` channel that a faked pty could pass). Age is the last kept
message's timestamp, not the file mtime;
at least 24 hours old, the last window is final and the switch turns off
in the same store lock. A newer transcript stays on and due, and that
write clears retry backoff. An empty conversation writes no record, leaves
the switch due, and calls no model. `--project` applies only when the
session has no record yet. A failed catalog stays due; the next `catalog`
resumes it without moving `since` or `cataloged_by.at`, and it does not
wait out retry backoff. Segments are `origin: catalog`. No entries are
written. The pass report's JSON stays `{passes, remaining}`. The run is
audited like a pass, plus one success line when this run wrote the switch.

**Outside this repository.** Retiring orbit-office's scribe (its hooks,
`office.scribe-*` tools and `/scribe` command) is orbit-office work, filed
there once S4 is in use, so two scribes never intercept the same
`/scribe` prompt. With S13, the constellation umbrella adds the `scribe`
route under `.agents/skills/scribe/` for providers other than Claude Code,
pointing at the same commands; that is a constellation change.

## 11. Claims in context, capture rules and issues (proposed)

[ORB-26214] records the proposal of 2026-11-21. The built notes below
record the parts that landed. [§15](#15-catchers-claims-with-context-one-memory-shape-and-a-sqlite-store-proposed)
supersedes the original claim and issue shapes. The earlier rules
in §4.6, §4.7 and §5.3 describe the design that this proposal revised.
The reasons and alternatives are in
[4_decisions.md](./4_decisions.md#claims-carry-a-statement-tags-carry-capture-rules-and-issues-are-their-own-record).

Daniel, chief's chat, 2026-11-21: "few issues with current cataloging. 1.
they are out of context - I propose having the scribe summarize the context
and quote verbatim where appropriate 2. decisions and tasks are just noise
- good thing we got rid of them 3. to reduce noise, we need a set of
trigger words and criteria for each tags - start with sensible defaults and
able to be modified 4. let's also get rid of remind 5. let's introduce
"issues" …".

**Observed need** (the Mac store, 2026-11-21): 20 open candidate
proposals, which is the store-wide cap of §5.3, so every pass asks the model
for none. 14 of them sit under `decisions` (7) or `task` (7), tags that no
longer ship, and 2 under `finding`. Several cannot be read alone, such as
p-8: "ok that makes sense. then let's keep it like this."

### 11.1 A claim carries a statement

A claim is anything the pass captures from a turn: a candidate proposal
and a pass-written `idea` entry (built in step (b2), [ORB-26504],
[§11.6](#116-idea-capture-after-finding-is-gone)). Each one gains a
**statement** beside its **quote**.

- **Statement**: one or two sentences, at most 300 characters, written by
  the pass's `session` model, that stand alone. It names the subject (the
  page, task, feature, tool or host the turn is about) and states the rule
  or idea. "Daniel prefers that session records keep the whole session's
  history in an append-only log rather than one rewritten outcome", not
  "ok that makes sense".
- **Subject**: the statement's referent as a short noun phrase (at most 80
  characters), returned as its own field. An empty subject means the
  window does not name what the turn is about; the pass then opens no
  claim. This is the model's judgement: no deterministic check can tell
  that a referent is right, only that one was given
  ([§11.8](#118-limits-and-what-is-not-built-until-seen)).
- **Quote**: unchanged. A verbatim span of the named turn, checked against
  the original transcript exactly as §5.3 does today, with every exclusion
  (pasted, quoted, fenced, marked lines) kept.

**Bound (STD-08 §R1, §R3).** The statement and subject add at most 380
value characters per claim, so at most 1,140 per window across §5.3's three
claim slots, in the same model call with no extra call or timeout budget.
The slots and the 20-open cap are unchanged.

The statement and subject pass the redactor. A statement whose redaction
changes it is kept redacted; only the quote must stay unredacted (§5.3's
rule that a quote needing redaction is omitted stands).

**Approval changes what an entry's content is.** Today an approved
candidate's entry has the quote as its content (§5.3, "Persistence and
consent"). With a statement, the approved entry's **content is the
statement**, and its `quote` field (an entry field since store format 8,
until now set only on action entries) holds the verbatim quote. The cite,
`content_from: message` (user) and the author `{kind: daniel}` are
unchanged: Daniel approved the claim, and the quote is his. A new entry
field `stated_by` records whose words the content is: `{kind: scribe,
name: session-pass}` for an approved statement, `null` (the content is the
author's own words) for every other entry.

**Reading it.** `ask` evidence and `scribe search` snippets show an entry
with `stated_by` set as "scribe's statement of Daniel's turn" followed by
his quote, labelled as his words. The deterministic attribution check of
§6.4 accepts a claim attributed to Daniel only when the cited span is in
the `quote`, never in a scribe statement. `entry show` prints both.
`proposal list` shows the statement first and the quote under it, so
Daniel settles a claim he can read alone.

**Older candidates.** A candidate opened before this change has
`statement: null` and `subject: null`. Approving one still writes the
quote as content with `stated_by: null`, as today. No old claim is
rewritten by a model.

`#scribe` lines are unchanged here; [§14](#14-scribe-as-an-annotation) catalogs them with a statement too (a marker inside a sentence since its step 1, a line-start form since its step 2): what Daniel types or points at is the
content, verbatim. The statement is for what the pass captures, because
only there did context go missing.

**Store format.** Format 12, after [§11.2](#112-capture-rules-per-tag)'s
format 11: a candidate payload gains
`statement` and `subject` (`null` on upgrade); an entry gains `stated_by`
(`null` on upgrade). One append-only step in `store/format.rs::UPGRADES`;
`specs/store.md` describes the fields when the step lands.

**Built (step b1, ORB-26489, store format 14, replacing archived ORB-26264).** Formats 12 and 13 were
taken by §5.3's `inactive_since` and §12.7, so the step is 13→14
(`claim_statement`). The pass's schema asks for `statement` and `subject` on
every claim; the pass opens nothing for an empty or over-long statement or
subject (an empty statement is refused as an empty subject is), and its
duplicate check compares the statement as well as the quote against what
active entries and earlier candidates say. `#scribe forget` on a candidate
clears its statement and subject with its quote. `proposal list` in table
mode puts the quote on a row under the statement; plain mode joins them with
` | `. The stored `reason` is unchanged. In `ask`, a claim whose quote lies in
a stated entry's quote is labelled `Daniel`, one whose quote lies only in the
statement is labelled scribe's statement, and the answer is built from those
labels as it is for agent evidence. A stated entry's `scribe search` snippet
is the statement and the quote, each cut to the snippet bound. The
statement and subject bounds count the model's words before redaction, so a
mask that lengthens a value keeps it. A `#scribe` line that matches a stated
entry's quote is covered by that entry, live and in Stop recovery, as it
would be by its content. The tmux popup's proposal row and preview show a
candidate's statement in place of the raw quote (ORB-26489).
`specs/store.md` and `specs/output-contract.md` describe the fields.

### 11.2 Capture rules per tag

A tag's **capture rules** decide which turns the pass may turn into a
claim under it. A turn must pass two gates, in order:

1. **Trigger**, model-free: one of the tag's trigger phrases occurs in the
   turn.
2. **Criteria**, model judgement: the turn meets the tag's `criteria` and
   none of its `not`.

Config, under the tag (`[tags.<name>.capture]`):

```toml
[tags.preferences.capture]
from = "user"                     # whose turns: user | assistant | both
route = "propose"                # propose | write
triggers = ["always", "never", "should not", "from now on", "I prefer", "by default"]
criteria = "A standing rule from Daniel that applies beyond the work at hand."
not = "A choice about one page or task (it goes on its Orbit task or the feature's 4_decisions.md); an acknowledgement."
```

- `from`: whose turns are read: `user` (his typed turns, with
  §5.3's exclusions), `assistant`, or `both`. Any other value, including
  `daniel`, is refused (`config_invalid`).
- `route`: what a claim becomes. `propose` opens a candidate proposal that
  Daniel settles (§5.3); `write` has the pass write the entry itself, with
  no proposal ([§11.6](#116-idea-capture-after-finding-is-gone)). `route =
  "agent"` is refused (`config_invalid`) under STD-14@1.
- `triggers`: phrases matched case-insensitively on word boundaries.
  Inside a phrase, `*` stands for zero to four words, and the match must
  lie within one sentence (a sentence ends at `.`, `!`, `?`, a line
  break or a NUL). A phrase that contains one of those is refused
  (`config_invalid`); the error names each of them. Other punctuation
  (a comma, hyphen, underscore or parentheses) is a word separator in
  both the phrase and the text, so `always` matches `always_on` and
  `by default` matches `by-default`. An apostrophe between letters stays
  inside the word (`here's`). Matching is in `scribe-core` and does no
  I/O. An empty list means the pass captures nothing under the tag.
- `criteria` and `not`: plain text, at most 300 characters each, given to
  the `session` model as the tag's definition.

Each field overrides the shipped default for that field alone; `triggers`
replaces the whole list. `[tags]` merges with the shipped set (`preferences`,
`idea`, `standard`): a declared tag that is not shipped is added, and a
declared shipped tag overrides only the fields it sets and inherits the rest
(`aliases`, `description`, `stale_after_days`, `action`, `require_quote`,
`ask_first`, `require_evidence`, and each capture field). For `preferences`,
omitting `aliases`, `description` or `stale_after_days` — including when only
`[tags.preferences.capture]` is set, or when `preferences` is not mentioned —
keeps the shipped values (aliases `preference` and `pref`, the shipped
description, stale after 180 days). An explicit `aliases = []` clears the
aliases; an explicit `stale_after_days` replaces 180. Omitting
`stale_after_days` on any tag that ships no interval still means the entry
never goes stale. A word the config sets (a tag name, or an alias in an
`aliases` list the file writes) that a shipped tag also holds is Daniel's.
The shipped tag loses that alias, or is left out when the word is its name,
and `tag list` names both tags on stderr. Omitting `aliases` does not claim
the inherited ones, so another config tag may take one. Two config entries
that claim one word are `config_invalid`. There is no way to remove a shipped
tag except by claiming its name. A tag with no capture rules, shipped or
configured, is never captured by the pass, which is how `standard` stays on
its own routes (§4.6). Capture rules apply only to the pass and the prompt
hook; a `#scribe` line Daniel types is captured whatever its words. Store
tags (`tags.json`) take no capture rules (not built until seen). `tag show`
reports `config` only for capture fields the file sets, and `shipped` for the
rest.

**Shipped defaults.**

| Tag | Route | Triggers | Qualifies | Not |
|---|---|---|---|---|
| `preferences` | `propose` | "always", "never", "should not", "from now on", "I prefer", "by default" | a standing rule from Daniel that applies beyond the work at hand | a choice about one page or task (its Orbit task or `4_decisions.md`); an acknowledgement |
| `idea` | `write` | "have * an idea", "had an idea", "here's an idea", "what do you think about * idea", "what if we" | he puts forward something to consider, not an instruction to do it now | a direction to act now; a preference; a question of fact |
| `issue` | `agent` | "can you investigate", "look into why", "rca", "root cause", "find root cause" | he asks for the cause of something that went wrong | how something works; a feature request |

**In the pass.** Before a window's model call, the pass matches every
capture tag's triggers against Daniel's turns in the window. If none
fires, the call requests zero claims, as at the cap, which saves the
output and removes the main source of noise. Otherwise the call names each
firing turn with its tag and trigger, and gives the tags' `criteria` and
`not`; the model returns claims only for those turns. Under the store
lock the pass checks again that the claim's turn fires a trigger of the
claim's tag, and refuses the claim otherwise.

**Provenance.** Each claim records what admitted it: `admitted: {trigger,
matched, criteria}`, the trigger phrase as configured, the matched words
of the turn (verbatim, at most 120 characters) and the `criteria` text in
force. A later config change does not rewrite it. `proposal list` and
`entry show` print it.

**Reading the rules.** `scribe entry tag show <tag>` (new, read-only, no lock,
no audit) prints the tag's settings and its effective capture rules, each
field with its origin: `shipped`, `config` (with the file and line) or
`none`. `--json` gives `{tag, action, capture: {from, route, triggers,
criteria, not, origin: {<field>: …}}}`. `tag list` adds the route
column.

**Store format.** Format 11 (on today's 10): a candidate payload gains
`admitted` (`null` on upgrade); a proposal gains `closed_reason`
([§11.3](#113-the-shipped-tag-set-and-retired-tag-cleanup); `null` on
upgrade).

**Built (step a1).** The trigger matcher is `scribe-core/src/trigger.rs`;
the rules are `tag::CaptureRules`, read from config by `config/tag.rs` with each
field's line. The pass sends the model only the Daniel turns that fire a
trigger (with tag, trigger and matched words) and those tags' `criteria`
and `not`; when none fires it requests no claims. The store checks each
claim's turn again under its lock against the config then on disk and
stores the recomputed `admitted`. At that step route `agent` was accepted in
config but captured nothing, and `from` took only `daniel`; both are refused
as `config_invalid` now (see the capture config above; STD-14@1). Route
`write` writes the entry itself since step (b2)
([§11.6](#116-idea-capture-after-finding-is-gone)). Because a tag without rules is never
captured and `from` then took only `daniel`, the pass stopped opening
assistant-turn candidates; stored ones still approve. Removing the
`finding` and `remind` tags, the leftover assistant-candidate code and the
§4.7 and §5.3 wording is step (a2).

### 11.3 The shipped tag set and retired-tag cleanup

After the change scribe ships `preferences` (memory), `idea` and `standard`
(action, as today) and `issue` (its own record kind, §11.4). It stops
shipping `remind` and `finding`.

- `remind`: Daniel, 2026-11-21: "let's also get rid of remind". A
  check-back is an Orbit task with a not-before date. `remind` leaves
  `SHIPPED_ACTION_TAGS`; nothing else about action tags changes.
- `finding`: Daniel, 2026-11-21: "finding - let's delete this for now."
  The tag leaves the shipped set, the skill stops telling agents to write
  findings, and the session pass stops reading assistant turns at all:
  the assistant-turn candidates of §4.7 ("The pass as safety net") and
  §5.3 go, for `finding`, `remind` and `idea` alike. The entry fields
  `evidence` and `as_of`, the `require_evidence` flag and its guards stay
  (they are persisted contract and cost nothing idle), so a config that
  declares `[tags.finding] require_evidence = true` still works as §4.7
  says, and existing findings still read as an agent's claim.
- `standard`: unchanged here (Daniel: "ok let's keep standard, and route
  it to a larger model."; the routing is the constellation intake's,
  ws_constellation ORB-26216). It ships no capture rules, so the pass never
  proposes it.

As with `task`, `friction` and `decisions`, an entry already stored under
a tag that no longer ships stays listed, shown, searched, cited and
settleable by id; no store-format change is needed for the tag set.

**Retired-tag cleanup.** An open candidate whose tag is no longer in the
tag table (config, shipped or `tags.json`) can never be approved into a
listed tag, yet it holds a slot of the 20-open cap. It is closed
automatically: its state becomes `rejected`, `settled_author` is
`{kind: scribe, name: tag-retired}`, `settled_by` is `null`, and the new
field `closed_reason` is `tag_retired`. This runs under the store lock in
the session pass's candidate write path before the cap is counted, so
every pass frees the slots; each close is one audit line. (Before 0.8.0
the consistency scan also ran it.) If a stepwise `session pass` fails
after those closures are already on disk, it still writes one success
audit line per closed proposal, then its failure line. It
needs no model and writes no entry. A closed candidate stays in the
suppression set like any rejection, and `proposal list --state rejected`
shows its reason. On 2026-11-21 it would close 16 of the 20 (7 `decisions`,
7 `task`, 2 `finding`).

**Built (step a2).** `remind` left `SHIPPED_ACTION_TAGS`, `finding` left
the shipped memory tags (`TagTable::shipped_finding` removed; `[tags.finding]`
without `require_evidence = true` is a plain tag), `EntryCandidateAnswer`
and `SESSION_SCHEMA` dropped the assistant-candidate `evidence` field, the
three skill copies stopped telling agents to write findings or reminders,
and §4.7 and §5.3 match the new behaviour. `evidence`, `as_of`,
`require_evidence` and stored `finding`/`remind` records and format-10
assistant candidates remain intact.

**Built (step a3).** `close_retired_tag_candidates` runs under the store lock
in the candidate write path (`open_pass_candidates`, before counting the
20-open cap; `session pass` also filters out retired-tag candidates when
computing `candidate_limit`); before 0.8.0 it also ran in
`consistency scan` (`close_retired_candidates`). It closes open
candidates whose tag is absent from
the effective tag table as `rejected` with `settled_author: {kind: scribe,
name: tag-retired}`, `settled_by: null`, and `closed_reason: tag_retired`. Each
close writes one audit line (`target` `p-<n>`), `proposal list` displays
it as `closed_reason` in plain output and under `CLOSED REASON` in the table, and closed candidates stay in the
suppression set.

### 11.4 Issues

> Removed in phase 2 of §15.9 (ORB-26651): the issue record kind and its
> CLI are gone, and stored issues become `issue` entries (§15.11). An
> incident is now caught by the `issue` example catcher in
> [specs/catchers.md](specs/catchers.md). This section records the design
> as it was built.

An **issue** is the memory of an incident that recurs across projects and
what fixed it: "the GitHub API answered 429", "CPU exhausted on
dk-server-1". Daniel, 2026-11-21: "we will catalog issues we've faced, e.g.
github api 429 request issue we faced yesterday, cpu resource exhaustion
incidents. and upon similar incidents, the scribe will append the new
incident under "occurrences" section with date and summary, fixes." On who
writes it: "agent should write it - summarize context and add verbatim
quotes."

It is a record kind of its own, not an entry, because it grows: an entry's
content is one statement, an issue gains an occurrence each time.

**File** (`issues/<id>.md`, id `issue-<n>`, allocated like entry ids):

```markdown
---
format: 17
kind: issue
id: issue-3
title: GitHub API secondary rate limit (HTTP 429) during drains
status: open                       # open | mitigated | resolved
signature: ["HTTP 429", "secondary rate limit", "API rate limit exceeded"]
projects: [orbit]
hosts: [dk-server-1]
topics: [github, rate-limit]
related: [task:ORB-…, pr:<owner>/<repo>#…]
author: {kind: agent, name: <crew>}
updated_by: {kind: agent, name: <crew>}
created: …
updated: …
occurrences:
  - {n: 2, date: 2026-11-21, host: dk-server-1, project: orbit, session: <id>, request_message: <uuid>, recurred: false, moved_from: null, author: {kind: agent, name: <crew>}}
  - {n: 1, …}
---
## Cause
<the best-known cause, or "cause not found">
## Fix
<the current best fix or mitigation>
## Occurrences
### 2. 2026-11-21 — dk-server-1, orbit
<context summary, written by the agent>
**Daniel asked:** "can you investigate why the drain keeps failing"
**Error lines (agent evidence):**
    HTTP 429 …
**Cause:** … **Fix:** …
**Links:** session:<id>, task:ORB-…, pr:…
### 1. …
```

Header: `title` (120 characters), `signature` (1–5 symptom or error
strings of at most 200 characters; what a later search matches), `status`,
`## Cause` and `## Fix` (600 characters each). Occurrences, newest first,
each with its date, host and project, a context summary (1200 characters),
Daniel's request word for word, up to 10 key error lines (300 characters
each), the root cause and fix or "cause not found", and links to the
session and to Orbit tasks, frictions and PRs. Every free-text field
passes the redactor.

**Trigger.** Daniel's typed investigation request. On a turn that passes
the hook's existing provenance guards (§4.1) and is not a `#scribe` or
`/scribe` line, `scribe hook user-prompt-submit` matches the `issue` tag's
triggers without a model. On a match it adds one line to the turn's
`additionalContext`: that this turn asks for a root cause, the trigger that
fired, and the commands below. It writes no record, so it runs in every
interactive session, whether or not `/scribe on` is set; each fire is one
audit line, so recall and precision can be counted (**Counting**, below).
(§13.12 proposed adding the hint only in a session that is on; that is
parked 2026-11-21, so the hint stays as stated here.)

**Writer.** The agent in the chat, the one that gives Daniel the answer:

1. Before diagnosing, it searches existing issues: `scribe issue search
   '<symptoms or error text>'` (model-free, over titles, signatures and
   occurrences; also `scribe search --kind issue`).
2. When it answers, it writes the result: `scribe issue add` for a new
   issue, or `scribe issue occur <issue-id>` for an occurrence on the
   matching one, each with `--author <crew> --related session:<id>
   --request '<Daniel's words>'`, the context summary, error lines, cause
   and fix. It prints one line naming the id and how to cancel
   (`#scribe forget <issue-id>` or `<issue-id>#<n>`).
3. If no cause is found, it writes the occurrence with "cause not found".
   A later occurrence that finds it updates `## Cause` and `## Fix`
   (`scribe issue update <issue-id> --cause … --fix … --status …`).

**Checks.** `--request` must be a verbatim span of one of Daniel's typed
turns in the named session's transcript on this host (§4.6's quote check;
`quote_required`, `quote_not_found`). Error lines are the agent's
evidence, labelled so wherever they are shown, and are not checked against
the transcript (tool output is not in the parsed conversation). An
occurrence written after the issue is `resolved` sets the status back to
`open` and marks the occurrence `recurred: true`, shown as "recurred after
fix". A wrongly matched occurrence is moved with `scribe issue move
<issue-id>#<n> --to <issue-id>` (or `--new`), which keeps `moved_from`.
Occurrences are never edited or removed except by move or Daniel's
`#scribe forget`; the file is replaced whole through `write_atomic` under
the lock, as every record is.

**No approval.** An issue is an agent entry of cited facts, append-only.
Daniel does not settle it; he forgets an occurrence or an issue that is
wrong. Issues are not in the `SessionStart` brief or line; `ask` and
`scribe search` return them, labelled as the agent's account with his
quoted request. `issue` is a reserved tag name: `entry add --tag issue`
and `#scribe issue:` are refused, naming the `issue` commands, so the
capture rules live under `[tags.issue.capture]` like every tag's.

**Boundary with Orbit.** A friction is a defect report against one product,
and it closes. An issue is the memory of an incident across projects and
what fixed it. scribe files no work: if a fix needs doing, the agent files
the Orbit task or friction itself and links it from the occurrence.

**Store format.** Format 13 if it lands after §11.1 and §11.2: the
`issues/` directory and the `issue` kind are new; an older build refuses a
store holding one. No existing document changes shape.

**Counting** (step c2). Daniel, 2026-11-21, approving step (c): "let's
circle back later whether issue writes will require approval - we will need
to first run it without approval and see its recall/precision". So writes
stay unapproved and both halves are counted, with no model and no prompt
text:

- Each fire is one audit line (`hook user-prompt-submit`, `issue: {verb:
  fire, session, trigger, request_sha256}`): the session, the trigger
  phrase as configured and the prompt's sha256. The turn has no transcript
  uuid when `UserPromptSubmit` runs, so the hash (the key `#scribe` cites
  already use, §4.1) stands in for the message uuid; `request_message` is
  `null` on a fire.
- Each `issue add` or `occur` line carries, beside the request's uuid, the
  sha256 of the turn the quote check found it in (its whole text and each
  text block). A fire and a write name the same request when they share
  the session and a hash, and the write came after the fire.
- `scribe issue stats [--since <date>]` (model-free, read-only, no lock)
  counts from the log: fires; fires followed by a write on the same turn;
  writes; writes no fire matched; writes later forgotten (`#scribe forget`
  of the occurrence or the whole issue) or moved (`issue move`), each also
  counted once as withdrawn. It derives two ratios and names each a proxy:
  **precision ≈ writes neither forgotten nor moved ÷ writes**, and
  **trigger yield ≈ fires that led to a write ÷ fires**. Plain, table and
  `--json` ([specs/output-contract.md](specs/output-contract.md)).

What the counts cannot measure: an investigation no trigger fired on and
no agent recorded leaves no line, so recall is seen only from the side of
the writes (`writes_without_fire` are investigations the trigger missed but
the agent caught; the ones both missed are invisible). A write never
withdrawn is not shown to be right, only not yet judged wrong, so the
precision proxy is an upper bound that rises with Daniel's inattention. A
fire with no write may be a missed write or a trigger that fired on
something that was no investigation; the counts cannot tell which. A write
whose request the quote check found in a turn edited after it fired (or a
write before audit format 5) matches no fire. Lines lost to a failed
append are not counted.

*Built (step c2):* the trigger is `issue_trigger::fire` over the rules
`TagTable::issue_capture` returns: `[tags.issue.capture]` when configured,
else the shipped ones (at that step route `agent`, now refused in config; the
triggers in §11.2's table), which
the pass never takes, and `issue` stays out of the tag table. It matches
Daniel's own words only: a harness line or `/scribe` line is no turn, and
pasted, fenced, indented, quoted and `#scribe` lines are left out, as for
the pass (§11.2). A turn that fails the transcript check, or a config that
does not load, gives no hint and no line. The audit line is format 5
(`trigger`, `request_sha256`); the store format is unchanged.

*Built (record and CLI half, step (c)):* formats 13–16 were taken, so issues
are **format 17** (`issue_kind`, a no-op step). An issue file starts at
format 17; a format-16 build never walks `issues/`, so it does not see
them at all (it refuses the store's other format-17 documents
`store_too_new`). Links take the
existing kinds (task, pr, repo, session); a friction is linked through its
task or PR until `related` gains a friction kind. The audit line (format 4)
carries `issue: {verb, id, occurrence, session, request_message,
moved_to}`. The trigger hint in `hook user-prompt-submit` came with step
c2 (**Counting**, above). The shapes are in [specs/store.md](specs/store.md) (**Issue
files**) and [specs/output-contract.md](specs/output-contract.md).

### 11.5 What Daniel still approves

Only `preferences` claims, through the candidate proposals of §5.3, and
`standard` entries, through their existing route (a `#scribe` line he
types, or an agent entry quoting him, then the intake's change he
reviews). Ideas are written by the pass, issues by the agent; he cancels
either with `#scribe retire|forget <id>`.

### 11.6 Idea capture after `finding` is gone

[ORB-25987] (the pass captures Daniel's ideas itself) was to reuse the span
route of [ORB-25983] (the pass writes findings), in which the model points
at a span and the pass copies it. ORB-25983 was archived on Daniel's "Stop
and close it" (2026-11-21), so no span route exists. Idea capture is built
on the **existing candidate route** instead: the model returns a quote and
a message id, and the pass checks the quote verbatim against the original
transcript, as §5.3 does for preferences. The only difference is the
route: under `route = "write"` the checked claim is written as an active
`idea` entry in the same locked step that would otherwise open a
candidate, with no proposal. Before that write, the pass calls the shared
`covering_claim` check under the store lock ([§5.3](#53-a-pass),
[§11.7](#117-order-and-sequencing) step (b2)). On this direct-write path
the only meaning-level match is the model's exclusion of existing
statements in the same session-model call (the bounded
`write_exclusions`); the store applies only the
lexical check and does not call a model again. A paraphrase the model
still returns is written unless that lexical check catches it. The lexical
check does not match a short statement against the long raw paragraph it
summarizes. The per-pass bound
(ORB-25987's 3 ideas per session per invocation, separate from the
candidate slots) and the stuck-line exemption are as ORB-25987 states.

Two of ORB-25987's points change with this design; Daniel approved both
(2026-11-21, [4_decisions.md](./4_decisions.md#the-session-pass-writes-daniels-ideas-itself-with-their-outcome)),
and step (b2) builds them:

- **Content.** ORB-25987 makes the content "byte-for-byte his span". With
  §11.1 the content is the statement, the span is the entry's `quote`, and
  `stated_by` says the pass wrote the statement. The span is still checked
  byte-for-byte.
- **Assistant ideas.** ORB-25987 point 4 captures an assistant suggestion
  Daniel defers. With `from = "user"` the triggers fire only on his
  words, and no assistant-turn route remains, so point 4 is not built until
  seen.

**Built (step b2).** The shipped `idea` tag has `route = "write"` (its
criteria: Daniel proposes something that could be built, changed or tried,
and the session does not carry it out; its `not`: a direction to act now, a
preference, a question of fact, an idea the session goes on to carry out).

- **What is written.** A claim under a write-route tag, from a Daniel turn
  that fired its trigger, whose quote is checked byte-for-byte against the
  transcript and passes every check a candidate passes (admission again
  under the lock, statement and subject, provenance, redaction), is written
  as an active entry in the same locked step, with no proposal: content is
  the statement, `quote` the span, `author` and `stated_by` are
  `{kind: scribe, name: session-pass}`, `content_from` is his message, and
  `said` is empty. It is never listed under `--author-kind user` (it is
  `--author-kind scribe`), and `ask`, `scribe search` and `entry show`
  label it "captured by the session pass", apart from a typed
  `#scribe idea:` entry. Assistant turns never fire a trigger (`from =
  "user"`), so an assistant's idea is never written.
- **Outcome.** Each such entry has an `outcome` (format 16,
  [specs/store.md](./specs/store.md)): `open`; `parked` with
  Daniel's words, kept only when they are a span of the turn the model
  names and redaction leaves them unchanged (otherwise `open`); or `task`.
  An idea the model says became a task in the same session writes no entry,
  and only when the task it names is shaped like an id (3 or more
  characters, one token, with a digit: `ORB-4242`, `#112`) and a session
  message writes it as a whole token (no letter, digit, `-` or `_` touching
  either end); otherwise it is written `open`, so an ordinary word such as
  `task` never drops an idea. The pass never writes `task`; the state is
  reserved for a later settling route (not built).
- **Bounds.** At most 3 ideas per session per pass invocation (`MAX_IDEAS`),
  counted apart from the 3 candidate slots and the 20 open candidates, in
  the same session-model call (no extra call). The schema allows 6 claims
  per window; the pass and the store each cut write claims at 3. Across a
  pass's windows only ideas the store wrote spend the 3: a drafted idea
  dropped as a task or a duplicate leaves a later window its slot.
- **Guards, and what each misses.**
  1. *Model exclusions* (`write_exclusions`): the active entries of the
     firing write tags in the record's project, each its content and, for a
     stated entry, Daniel's words, ranked by words shared with the window,
     at most 10 of 400 characters, sent as data the model must not return.
     It is the only meaning-level match, so it catches a paraphrase of an
     existing idea, but it is a model's judgement: not deterministic, and
     an idea ranked out of the 10 is not seen.
  2. *Prior candidates* (`claim_covers` under the lock): a claim whose quote
     or statement an earlier candidate of any state already says is
     dropped. Lexical, so it misses a paraphrase.
  3. *Active entries* (`covering_claim`, the shared approval check): an
     active entry of the same tag and project whose content or quote says
     the claim's quote or statement. It catches the same or a contained
     text, and misses a paraphrase and a short typed idea against the long
     raw paragraph the claim quotes.
  4. *Retries* (`written_from`): an entry the pass already wrote from the
     same turn under the tag, with the same quote or forgotten. It stops a
     retried pass from writing it twice and a forgotten idea from coming
     back, and misses nothing within one turn; a re-statement in a later
     turn is left to guards 1 to 3.
- **Not counted as stuck.** The `SessionStart` stuck line skips
  pass-captured ideas: nobody took them on purpose, so they are not waiting
  for an intake.
- **Cancelling.** Daniel retires or forgets one with `#scribe retire|forget
  <id>`; forgetting blanks the quote and the parked words too.
- Not built: off sessions, a digest, settling an earlier idea's outcome
  later, `related` links, and any write to nebula.

**ORB-26204** (an agent Daniel instructs approves claims and deletes
records, designed in [§12](#12-settling-and-deleting-on-daniels-instruction-proposed)) sequences after step (a): the cleanup and the trigger gate cut
the queue he must settle, from 20 open claims to about 4, before any new
settle route is designed against it. Its design may proceed in parallel;
its implementation lands after (a), and if it lands after (b) its approval
writes the statement as content like a typed approval.

### 11.7 Order and sequencing

1. **(a)** Capture rules, the retired-tag cleanup, and dropping `remind`
   and `finding` (format 11).
2. **(b)** The statement on every claim (format 12).
3. **(b2)** The pass writing entries itself (`route = "write"`, not an
   approved or filed proposal), revised as in §11.6 (built, format 16).
   Before it writes, it calls the shared `covering_claim` check under the
   store lock. On that
   direct-write path the only meaning-level match is the model's exclusion
   of existing statements in the same session-model call (the bounded
   `write_exclusions`); the store applies only
   the lexical check and does not call a model again. A paraphrase the
   model still returns is written unless the lexical check catches it. The
   lexical check does not match a short statement against the long raw
   paragraph it summarizes.
4. **(c)** Issues (format 17; the record and CLI half is built).

Each step is its own task, lands with its `specs/store.md`,
`specs/output-contract.md`, skill and golden updates, and leaves the
store readable by the next step's build.

### 11.8 Limits and what is not built until seen

- **A trigger is a word, not a meaning.** "never" fires on "I never got
  that error"; the criteria gate removes it, at the cost of the model call
  the trigger gate was to save. A preference phrased without any trigger
  is missed; Daniel adds a trigger in config, or types `#scribe`.
- **The subject check is the model's.** An empty subject is refused; a
  wrong one is not caught. Daniel reads it before approving a preference;
  an idea's wrong subject is caught only when read.
- **The hook line is advice.** An agent can ignore it, and no issue is
  written.

Not built until seen:

- a backstop when an agent ignores the issue hook line (for example the
  pass noticing an investigation with no issue written);
- issue triggers on symptom words ("429", "out of memory") rather than his
  request;
- `from = "assistant"` capture for any tag, and ORB-25987's deferred
  assistant ideas;
- capture rules on store tags (`tags.json`);
- a model that matches an occurrence to an issue (the agent searches and
  chooses);
- issues in the session-start brief, and any bound on an issue's number of
  occurrences or compaction of old ones.

## 12. Settling and deleting on Daniel's instruction (proposed)

`entry supersede` links an active agent entry, or an agent-retired entry, to a distinct active replacement. It sets `superseded` and `superseded_by`, retaining the reason and auditing the change. A checked instruction is recorded in `removal_instruction`. For a user entry it opens a supersedes proposal unless a checked `--session` and `--instruction` name the act and both entries; then it applies the link directly. Superseded entries leave active listings and default search.

[ORB-26204] records the proposal of 2026-11-21. The built notes below
record the implementation. The plan sequenced the work after
[§11.7](#117-order-and-sequencing) step (a). This section changes the
earlier guard in [§1.1](#11-the-cli-agent-surface) and the candidate
settlement rules in [§5.3](#53-a-pass).

**Built (task 1 of 6, ORB-26242).** The check of §12.2 and §12.5 and its
refusal codes: `scribe-core/src/instruction.rs` (word lists, freshness,
entry points; no I/O) and `scribe/src/command/instruction.rs` (finding and
reading the transcript). `proposal settle` and `entry retire` take
`--session` and `--instruction` and run the check before the lock. In this
task a passing check did not yet widen what they accept; tasks 4 and 3
below did (retiring and forgetting his entries, and settling a candidate),
and they built `entry forget` and the instruction record of §12.3.

**Built (task 4 of 6, ORB-26245).** The entry rows of §12.1 and §12.4: with
a passing check, `entry retire` accepts an entry Daniel wrote, hides it from
`entry list --status active` and `ask` with `retirement_reason` set, keeps
its text and records the instruction with the redacted quote (since format
16 in `removal_instruction`, apart from an approval's `instruction`; below).
`entry forget
<id> --author <name> --session <id> --instruction '<words>' --confirm`
refuses `usage_error` (exit 2) without an instruction and `confirm_required`
without `--confirm`, both before the transcript is read; it then applies the
same forget as `#scribe forget`, keeping the
instruction's session, message and time but not its quote. Content changes
to his entries stay refused (`entry update` takes no instruction). Each
change or refusal writes one audit line with the command, target and
`--author`, never the instruction's words; since task 3 it also carries the
instruction's session and message ids (below).

**Built (task 3 of 6, ORB-26244, store format 15).** The proposal rows of
§12.1 and §12.3: with a passing check, `proposal settle <p-id>
--approve|--reject` accepts an open `candidate` (`Store::change_agent_proposal`,
`settle_candidate_on_instruction` in `store/agent.rs`), re-checking its state
under the lock. An approval writes the reserved entry as a typed `#scribe
approve` would (his for a claim from his turn, `{kind: agent, name:
assistant}` for one from an assistant's), adding `approved_by: {kind: agent,
name}`, the `instruction` (quote redacted) and, as `said`, the canonical
command `scribe proposal settle p-<n> --approve --author <name> --session
<id> --instruction '<his words, redacted>'`. A rejection writes no entry and
sets `closed_reason: instructed`; the claim stays in the pass's suppression
set. Both record `settled_author` (the agent), `settled_by` (the instruction
turn's cite: session, message, time, the turn's SHA-256 and the quote's line;
`cwd` is empty, as the transcript's is not read) and `instruction`. The same
command again changes nothing; any other settlement of a settled claim is
`proposal_settled`. A consistency proposal about his entry is still refused
`daniel_only`, instruction or not, and `--reason` cannot replace a claim's
reason (`proposal_not_agent`). The entry is rebuilt from the proposal, so the
scan's recovery of an interrupted instructed approval writes the same
attribution, never a typed `#scribe approve` line. An approved claim whose
reserved entry is missing when an active entry already covers it (at
approval, in the scan's recovery, or on a repeated typed approval) is closed
`rejected` with the new `closed_reason: covered`, keeping its settlement and
instruction, for typed approvals too: it never reads as a rejection nobody
made. Every `proposal settle`, `entry retire` and `entry forget` audit line
now carries `instruction_session` (from `--session`) and
`instruction_message` (the turn the check found, also when the check then
refuses it as stale, mismatched or not interactive; `null` only when no
typed turn held the instruction or that turn has no message id), audit
format 3.

**Built (task 5 of 6, ORB-26246).** Reading it (§12.3): `entry show` prints the instruction attribution for an entry an agent approved on his instruction, and nothing for one he approved by typing. In table output its suffix is `(<session>, <time>)`, with short UTC time (`HH:MM` on the invocation's UTC day, else `MM-DD HH:MM`); plain output uses `(<session>, <date>)`, the instruction's calendar date. `scribe search` ends such an entry's snippet with the full-date line in every mode, and `proposal list` adds `approved by` or `rejected by …` to an instructed candidate's reason, using the same short UTC time in table output and instruction calendar date in plain output. `ask` keeps the entry as his words with his 1.5× weight and adds the full-date line to its evidence item as `<approval>approved by <aide> on Daniel's instruction …</approval>`, after the item's text: the model reads it, so it names him in the third person, and no claim can quote it as the entry's words. A prompt rule tells the model to say an agent approved it when it uses the item. `--json` is unchanged: `approved_by` and `instruction` were already on entries and proposals.

**Fixed (ORB-26503, store format 18).** Review ORB-26500 of task 3 found
five defects, now fixed: a format-14 entry decodes again through typed
YAML, so a local YAML tag reads as before (format 16's `EntryV14`; a
fixture test pins it); an instruction whose turn has no
message id is refused `instruction_not_found` before anything is written;
an approval or rejection is refused `instruction_stale`, under the lock,
when the instruction was typed before the claim's `opened_at` (check 3's
"claims opened since"); a refusal after the turn was found audits its
message id; and retiring or forgetting an approved entry records its
instruction in `removal_instruction`, leaving the approval's `instruction`
in place (§12.7).

The reasons and alternatives are in
[4_decisions.md](./4_decisions.md#an-agent-settles-claims-and-deletes-records-on-daniels-checked-instruction).

Daniel, chief's chat, 2026-11-21: "I will be interacting with the scribe
primarily to manage scribe artifacts, e.g. instruct scribe to approve
certain claims, delete certain artifacts, etc. the scribe will be using cli
tool to perform these operations." "The scribe" is the formation's aide, an
agent session he types to; a claim is an open candidate proposal (§5.3).

**What the CLI refuses today** (read at 5362ac2):
`Store::change_agent_proposal` (`crates/scribe-core/src/store/agent.rs`)
refuses every `candidate` with `daniel_only` ("Daniel settles candidate
proposals through #scribe approve or reject"), and a proposal whose older
entry is Daniel's the same way; `entry retire` and content changes by
`entry update` are refused on his entries; there is no CLI `forget` and no
delete verb for any record. **Observed need**: 20 open proposals on the
Mac store, all candidates (11 from his turns, 9 from assistants' turns),
about 4 once §11.3's cleanup closes the retired-tag ones.

### 12.1 The route

The aide lists what Daniel asks about (`proposal list`, `entry list`,
`scribe search`), names the ids in its reply, and on his answer runs one
command per target with his words attached:

| Daniel says | The aide runs |
|---|---|
| approve or reject a claim | `scribe proposal settle <p-id> --approve\|--reject --author <name> --session <id> --instruction '<his words>'` |
| delete a claim | the same, `--reject` |
| delete an entry | `scribe entry retire <id> --author <name> --reason <text> --session <id> --instruction '<his words>'` |
| forget an entry for good | `scribe entry forget <id> --author <name> --session <id> --instruction '<his words>' --confirm` (new verb) |
| delete a session | `scribe session deactivate <id> --author <name> --reason <text>` (unchanged, [§5.7](#57-active-and-inactive-sessions)) |

`--instruction` and `--session` come together or not at all (a usage
error, exit 2). Without them every verb behaves as built today. With them,
and only after the checks of §12.2 pass, `proposal settle` accepts a
`candidate` and `entry retire` accepts an entry Daniel wrote. `entry
forget` exists only with them. Nothing else widens: an instruction does not
let an agent change his entry's content, settle a consistency proposal
about his entry, or write any entry other than the one a candidate already
reserved.

### 12.2 Question 1 — how his instruction is evidenced, and what the store verifies

The agent passes the session it is running in (`--session <id>`) and a
verbatim span of Daniel's instruction (`--instruction`). The CLI, before
it takes the store lock, finds that session's transcript on this host and
runs these checks; any failure refuses the command and changes nothing.

1. **Provenance.** The transcript passes §4.1's checks (under the
   transcripts root, owned by this uid and writable by no group or other user,
   named `<id>.jsonl`, one no-follow handle for check and read), as
   quote verification does today
   (`crates/scribe-core/src/app/entry/verify.rs`). No transcript on this host:
   `instruction_not_found`.
2. **His typed turn.** `--instruction` is a verbatim span (§6.4's check) of
   one user turn that §4.1's origin guard accepts as plainly typed:
   no agent or harness wrapper, not inside a fence or blockquote, not a
   sidechain or meta line. Text he pasted into the turn counts as his words.
   Otherwise
   `instruction_not_found`. A short answer below §6.4's 8 characters
   ("yes") passes when it is his whole turn; when several of his turns
   hold the span, the latest is the instruction.
3. **Fresh.** That turn is one of the session's last three typed user turns
   and was written at most 30 minutes before the command runs, never in the future. Otherwise
   `instruction_stale`. An old instruction cannot be reused to settle
   claims opened since.
4. **It names the target.** The target's id (exact, or the unique prefix
   the command resolved) appears either in that turn or in the assistant
   message immediately before it, the reply he answered. Otherwise
   `instruction_mismatch`. "Approve p-4 and p-9" names its targets; so
   does "yes" after "Approve p-4 and p-9?".
5. **It names the act.** Model-free word lists in `scribe-core`
   (`instruction.rs`, no I/O):

   | Verb | His turn contains one of |
   |---|---|
   | approve | approve, accept, keep, yes, ok, okay, go ahead, do it |
   | reject | reject, decline, drop, discard, delete, remove |
   | retire | retire, delete, remove, hide, drop |
   | forget | forget, erase, purge, permanently, for good |

   For approve, when his turn's only match is an affirmative (yes, ok,
   okay, go ahead, do it), the reply he answered must contain "approve" or
   "accept" next to the ids (on the same line as the id). Words match
   whole and case-insensitively ("keeper" is not "keep"). For reject,
   retire and forget, the verb's word
   must be in his own turn; an affirmative alone does not delete anything.
   The check also refuses `instruction_mismatch` if his turn or the assistant
   message it answers contains a negation or exception marker anywhere. It
   shares the duplicate check’s markers (including not, no, never, don’t,
   dont, can’t, cannot, won’t, shouldn’t, except, unless and without), and
   also refuses but, stop, cancel, other than, avoid and only ("approve only
   p-4" is refused too). The scan covers the whole turn and the whole answered
   message, not just the line that names the target, except that the
   answered message's snake_case words (a refusal code the agent echoed,
   such as `instruction_not_found`) are skipped, so a corrected retry that
   answers the echo is not refused for the code's `not`; this over-refusal is
   kept as designed, since it never accepts a write it should refuse. This
   conservative rule refuses “Don’t forget to approve p-4” even when approval was intended;
   ask for a plainer instruction. Otherwise `instruction_mismatch`.

The store, under its lock, checks only that an instructed write carries an
instruction record (§12.3) and re-checks the target's state; reading the
transcript is I/O and stays in the CLI, as the action-tag quote check does
([4_decisions.md](./4_decisions.md#the-quote-check-runs-in-the-cli-against-this-hosts-transcript)).

This is an accident guard (STD-05@1 §R5), like every provenance check in
scribe: it stops an agent acting on its own, a stale or misread
instruction, and an instruction meant for another record. It is not a
security boundary: a process running as Daniel can write a transcript
file. The marker check refuses some intended instructions and does not
understand sarcasm or associate each act with its target.

### 12.3 Question 2 — whose entry an approval writes, and how it reads

**A candidate from his turn** is approved into the entry the candidate
reserved, **as his**: `author: {kind: daniel}`, the original turn's cite
and `content_from: message` (user), exactly as a typed `#scribe approve`
writes it, because the content is words the pass already checked against
his turn (or, once §11.1 lands, a statement with his checked words in
`quote` and `stated_by` set). What differs is who settled it:

- the proposal records `settled_author: {kind: agent, name: <aide>}`,
  `settled_by` the instruction turn's cite (session and message uuid,
  both known from the transcript), and a new `instruction: {session,
  message, at, quote}` (the quote redacted);
- the entry records a new `approved_by: {kind: agent, name}` (`null` when
  he typed the approval) and `said` is the canonical command with
  `--instruction`, not a `#scribe` line: `scribe proposal settle p-<n>
  --approve --author <name> --session <id> --instruction '<his words>'`,
  the words as stored (redacted) and shell-quoted.

This refines the rule of
[4_decisions.md](./4_decisions.md#daniel-writes-only-through-his-typed-prompt-agent-names-are-attribution)
that no CLI path records `{kind: daniel}`: the CLI still never records
words as his that are not already checked as his typed words; it only
settles a claim made of them, on a typed instruction it has checked.

**A candidate from an assistant's turn** is approved into one
agent-authored entry, as a typed approval writes it today (§5.3), with the
same proposal fields. **A rejection** writes no entry and keeps the claim
in the suppression set, recording the same fields.

**Reading it.** `entry show` prints `approved by <aide> on your
instruction "<quote>" (<session>, <time>)` in table output, where `<time>`
is short UTC (`HH:MM` on the invocation's UTC day, else `MM-DD HH:MM`); plain
output uses `(<session>, <date>)`, the instruction's calendar date. `ask` and
`scribe search` keep the full-date line while treating the entry as his
words, with his 1.5× weight, and add it to the evidence or snippet so an
answer can say that an agent approved it (as built, `ask`'s line names
"Daniel's instruction" and sits outside the item's quotable text).
`proposal list --state approved|rejected` shows the instruction with the
same table and plain date forms as `entry show`. `--json` adds the fields;
none is renamed or retyped.

### 12.4 Question 3 — what "delete" means for each record kind

| Kind | "Delete" does | Reversible | What stays |
|---|---|---|---|
| Proposal (any open claim) | `reject`: closed, no entry, `closed_reason: instructed` ([§11.3](#113-the-shipped-tag-set-and-retired-tag-cleanup)'s field) | no; the suppression set keeps it from being proposed again | the proposal with its quote, reason and instruction |
| Entry | `retire`: hidden from lists and `ask`, `retirement_reason` set | no un-retire verb exists, but the text is intact and can be added again as a new entry | the whole entry, `updated_by`, the instruction (`removal_instruction`, apart from an approval's `instruction`) |
| Entry, "forget" or "for good" | `forget`: entry text and evidence cleared, with every proposal quote of it and related candidate quotes, evidence and reasons (§7) | no | id, tag, dates, author, `updated_by` and the instruction's session and message ids (`removal_instruction`; an approval's `instruction` keeps its ids too); **not** their quotes, which may repeat the words he wants gone |
| Session | `deactivate`: hidden from `ask` and lists unless `--include-inactive` | `session activate` | the record and its log |
| Session, "forget" or "for good" | Daniel types `#scribe forget <session-id>` to erase the record and its stored sources (§15.7) | no | the forgotten session ids and timestamp, Daniel's approved entries with a deleted citation, and the provider's transcript |

Proposal and entry removal preserve their ids for suppression and existing
references. Session forget also erases scribe's archived files and detached
records where applicable. **Audit**: one line
per change or refusal, as every write verb (§1.1): the command, the
agent's name, the target id, the instruction's session and message ids,
and the error code on a refusal (`instruction_not_found`,
`instruction_stale`, `instruction_mismatch`, plus the existing codes). The
instruction's words are never in the audit line; they live on the record
(and, after `forget`, not on the entry or its proposals; session records may retain them).

### 12.5 Question 4 — only an interactive session he is in

Three checks, all in the CLI before the lock:

1. **Interactive.** The instruction turn's transcript line records the
   harness entry point of an interactive session. For Claude Code that is
   `entrypoint` `"cli"` (the terminal) or `"claude-desktop"` (the desktop
   app); `"sdk-cli"` (`claude -p` and the Agent SDK, which every Orbit run,
   routine and drain uses) and any other or no value is refused
   `not_interactive`. On the Mac over the 7 days to 2026-11-21 the
   transcripts were `sdk-cli` 336, `claude-desktop` 62 and `cli` 0, so
   Daniel's own sessions are `claude-desktop`; the 40 most recent
   transcripts on dk-server-1 that day were all `sdk-cli`. For Codex the
   entry point is the rollout's `session_meta.payload.source`: `"cli"`
   (the terminal UI, `originator: codex-tui`) and `"vscode"` (the IDE and
   desktop app) are interactive; `"exec"` (`codex exec`,
   `originator: codex_exec`) and a subagent's source are refused
   `not_interactive` once the provenance check of §4.1 passes and before the
   rollout is parsed. Of 400 rollouts
   sampled on dk-server-1 on 2026-11-21, 353 were `exec`, 28 a Codex
   Desktop `guardian` subagent and 2 `cli`; the parse already admits only
   `cli` and `vscode` main threads (§4.1), so the mapping refuses nothing
   capture accepts.
2. **Typed by him and fresh** — §12.2 checks 2 and 3: a turn he typed in
   the last 30 minutes, among the last three, so the session is one he is
   in now.
3. **On this host.** The transcript is read from this host's transcripts
   root, so the aide must run where the store is (the Mac). An aide on
   another host is refused `instruction_not_found`.

The CLI cannot tell that `--session` is the caller's own session: an
agent in another session could name his. Checks 2 and 4 of §12.2 bound
that to the targets and act his recent typed words name. The skill tells
the aide to pass its own session id.

### 12.6 The aide's side (the skill)

The skill's settling section tells the aide to: list before acting and
name every id in its reply; act only on his explicit instruction in this
session; run one command per target; echo each result in one line (`p-4
approved as e-…`, `e-12 retired`), and the reversal: a wrongly approved
claim's entry is retired (`#scribe retire <id>`, or on his instruction);
a wrong retire is repaired by adding the text again as a new entry; a wrong reject or
forget cannot be undone. It never runs `entry forget` unless his words say
forget, erase or for good.

**Built (task 6 of 6, ORB-26247).** The aide's side is the
[settlement reference](../../../skills/scribe/references/settlement.md),
copied to the two plugin skills by
`scripts/sync-skill.py`. It sets the §12.1 command shapes, the order (list;
name each id and its reversal in the reply; act only on an explicit
instruction; one command per target), the one-line echoes and the reversals
above. Where the skill is narrower than the CLI, the skill wins for the aide:
it runs `entry forget` only on the words forget, erase or for good, while
§12.2 point 5's list also takes purge and permanently. A wrong retire is
repaired by the human typing the `#scribe <tag>:` line again, because the aide
never writes an entry of the human's. The reply that names the ids is checked
for the same negation and exception words as the human's turn, so the skill
tells the aide to keep that reply free of them. A session deactivation is
reversed by `session activate` (§12.4).

### 12.7 Store format

**Built (task 2 of 6, ORB-26365, store format 13).** Step 12→13
(`instructed_settlement`): a proposal gains `instruction` (`null` on upgrade);
an entry gains `approved_by` and `instruction` (`null` on upgrade).
`closed_reason` comes from §11.2's format 11, gaining the value `instructed`.
`specs/store.md` and `specs/output-contract.md` describe the fields and format
13.

**Built (task 3 of 6, ORB-26244, store format 15).** Step 14→15
(`instructed_approval`) changes no stored value: it admits an entry whose
`said` is the canonical `scribe proposal settle p-<n> --approve …` command,
only beside its `approved_by`, and `closed_reason: covered` on a settled
candidate, so a format-14 build refuses a store holding either as too new
rather than corrupt.

**Built (ORB-26503, store format 18).** Step 17→18 (`removal_instruction`)
adds an entry's `removal_instruction`, the checked instruction that retired
or forgot it, so `instruction` is only ever the instruction `approved_by`
approved on and a removal never reads as evidence for an approval. An entry
without `approved_by` moves its `instruction` there; an approved one keeps
it. [4_decisions.md](./4_decisions.md#an-entry-keeps-its-approval-instruction-apart-from-its-removal)
gives the reasons.

### 12.8 Limits and what is not built until seen

- **Word lists, not meaning.** Negation and exception markers cause a
  conservative refusal, including “Don’t forget to approve p-4”. Sarcasm
  still passes, and a turn naming two acts ("approve p-4, reject p-5")
  passes both lists for both ids, so the aide’s choice decides which id
  gets which verb.
- **Same user.** An agent able to write a transcript file can forge an
  instruction; this is the accident guard of §4.1, not a boundary.
- **Mac only.** The aide must run on the host of the store and of its own
  transcript.

Entry forget applies only to the entry and its evidence. To erase a session,
Daniel types `#scribe forget <session-id>` as a whole line (§15.7,
[ORB-27121]). The CLI has no session deletion route.

Not built until seen:

- settling a consistency proposal about his entry, or changing his
  entry's content, on instruction (all 20 observed claims are candidates);
- forgetting a proposal by its own id. A session forget can clear proposals
  from that session even when they never became entries;
- settling many ids in one command or by a description ("all the tmux
  claims") resolved by the store rather than by the aide listing ids;
- instructions from a non-interactive or remote session, and any token or
  confirmation dialog beyond the transcript check.

## 13. Memory: profile, projects, working, now and milestones (proposed)

This section records the original memory implementation and the parked
addendum. [§15.5](#155-memory-one-fixed-shape) and
[§15.6](#156-the-weekly-profile-job) describe the replacement memory shape
and weekly job.

[ORB-26219], designed 2026-11-21. Steps (a), (b) and (c) of
[§13.10](#1310-order-and-sequencing) are built: (a) (ORB-26258, store
format 19) the `memory` kind, pass extraction with its checks and sensitive
gate, `scribe memory show|ack|retire|forget`, and the session-start page;
(b) (ORB-26259, store format 20) the consistency scan's merge and
supersede, the `now` to `milestones` promotion rules and `scribe memory
rules`. As built, a merge and a promotion **move** the occurrences (the
merged or promoted item keeps none, and `forget` follows the link), a pair
judged `unrelated` is kept on the older item (`unrelated_to`) so it is
never offered again, and the pass's `milestones` element that no rule (a)
or (c) holds for is written as a `now` item; (c) (ORB-26260, store format
21) a recurring `working` item proposed once as a `preferences` candidate
([§13.7](#137-from-working-to-preferences)). As built, the candidate's
quote and cite are those of the occurrence that crossed the count (or, at
the cap, of the later one that opens it), its subject is fixed (`how he
works with agents`), and `promote_working_sessions = 0` switches it off.
Where it changes a rule stated
earlier (§5.3's "A pass writes no tag entries" and its bounds, §7's
steps, the `SessionStart` hook of §1, which today tells only Daniel and
never the agent), the earlier text describes what is built today and
carries a pointer here. It reverses
[1_overview.md, Out of scope](./1_overview.md#out-of-scope) for descriptive
memory only. The reasons and the alternatives are in
[4_decisions.md](./4_decisions.md#scribe-keeps-a-descriptive-memory-the-pass-writes-without-approval).

[ORB-26240], designed 2026-11-21 and **not built**, added
[§13.12](#1312-a-personal-base-and-a-work-layer-per-session) to
[§13.16](#1316-limits-of-the-addendum-and-what-is-not-built-until-seen):
memory split per session into a **personal base** that every session a
human types in would feed (`profile`, `now`, `milestones`, a sixth section
`people`, and recurring dates) and a **work layer** that only sessions
switched on (with `/scribe on`, or named with `session catalog`, §5.8)
feed, with a **light catalog entry** for a
session that is off. **Those parts are parked, 2026-11-21 ([ORB-26256]).**
Daniel, chief's chat, 2026-11-21, of the consolidated task list of this
section: "park 2-5, keep 1, 6, 7". Parked, each marked in its own section
with his words and its text kept for when he unparks it: the base pass for
off sessions with `/scribe private` (§13.12), `people` (§13.13), recurring
dates (§13.14) and light catalog entries (§13.15). Kept: the three steps of
[§13.10](#1310-order-and-sequencing), (a) the `memory` kind and the
session-start page, (b) consolidation and promotion, and (c) `working`
items proposed as `preferences` candidates. The reason: Daniel decided the
same day that scribe reads **Claude Code and Codex sessions only** ("no
hosted server - I am not managing other's memory. claude code and codex
support only then. so be it", [4_decisions.md](./4_decisions.md#scribe-reads-claude-code-and-codex-sessions-only)),
so there is no surface whose sessions a base would serve beyond what
`/scribe on` already covers. The decision is in
[4_decisions.md](./4_decisions.md#the-personal-base-people-recurring-dates-and-light-catalog-entries-are-parked).

What the parking means for the rest of this section:

- **Sources.** While the base is parked, memory items are written **only
  from sessions switched on with `/scribe on`** (or named with `session
  catalog`, §5.8), including the personal sections (`profile`, `now`,
  `milestones`). An off session receives no memory pass; group consent can
  still capture turns (§17). Where §13.3 and
  §13.8 say "a session he switched on" as the only source, that is the rule
  in force; the pointers to §13.12 describe the parked design.
- **Fields.** Slice (a) does not add `layer`, `person` or `recurs` to an
  item: only parked parts read them. They come, in a store format step of
  their own, with the part that needs them (`layer` with the base pass,
  `person` with `people`, `recurs` with recurring dates).
- **Settings.** `[memory] base`, `base_idle_minutes`, `[memory.sections]
  people` and `[memory.recurring]` exist only for parked parts and are not
  shipped with (a).
- **`[memory] personal`** ships **true** (§13.1). It decides whether the
  pass of an on session may keep personal elements; it does not choose
  which sessions feed memory.
- **Sections and page.** Five sections, a page of 2,400 characters, no
  `people` part, no derived recurring lines, and a recent-sessions list of
  the sessions on record.

Daniel, chief's chat, 2026-11-21: "I think we should expand scribe's role
to manage memory system. we already keep track of sessions, preferences,
and issues … What we are lacking is a holistic memory, e.g. user profile,
interests, projects, working preferences, etc." Then: "let's just include
profile, projects, and working." Thinking of a user other than himself:
"memory --- provides a holistic overview of the user -- akin to how a human
builds a \"sense\" of another person; preferences, projects, recent
events/sessions (list last n title and session_id?)". On time-bound events:
"don't fade it out until the due date … It feels nice when other people
remember details about you … even after the event (not reference it but at
least be able to recall)", and "we add \"events\" or something, for big life
events like getting married, having a child, graduating, promotion, moving
to a new city, etc. and we can promote some of \"now\"", named "milestones".

**Observed need** (ws_constellation ORB-26194, 2026-11-21): about 60
Claude-only auto-memory notes on this host (60 files under
`~/.claude/projects/*/memory/`, counted 2026-11-20) against 2 scribe
`preferences` entries, so other providers read none of what agents have
learnt about how he works; about 8 of those notes exist only to say what a
repository is or that it is retired; the old hand-run profile
(`knowledgebase/almanac/about-me`, last distilled 2026-07-08) still named a
host that has since changed role, and nothing injected it at session start.
Handoffs carry today's state ("a release under way", "dk-server-1
unreachable") by hand. The `now` need of a regular user (Daniel's example
of his wife) is stated, not yet observed in use.

### 13.1 Three layers and five sections

(A sixth section, `people`, is designed in [§13.13](#1313-people) and
parked 2026-11-21. "Layer" in this table is the kind of record, not the
personal base and work layer of the parked §13.12.)

| Layer | What it holds | Lifetime | How an agent reads it |
|---|---|---|---|
| Sessions ([§5](#5-scribe-on)) | the dump of history | permanent | the last 5 on the page; the rest through `scribe search` and `ask` |
| `memory` | a sense of the user | by section, below | the session-start page; `scribe memory show`; `ask` |
| `preferences` (an entry tag) | rules that bind agents | until retired | as today; Daniel approves each |

A **memory item** is one statement about the user with the occurrences
that support it. Its **section** is exactly one of:

| Section | Holds | Example statement | Scope | On the page |
|---|---|---|---|---|
| `profile` | role, skills, hosts, environment (and, with `personal` on, household as he states it) | "Runs his agents from a Mac and two Linux boxes." | global | until superseded; no decay |
| `projects` | a project's purpose, status and current focus, with an as-of date; only what Orbit does not hold (why it exists and where it stands, never its tasks) | "scribe: being widened from preferences to a whole memory (as of 2026-11-21)." | one project | the current project's only; 90-day decay |
| `working` | how he steers agents, as observed | "Asks for the design to be filed as a task before any build." | global | 90-day decay |
| `now` | upcoming things and recent happenings | "Said his sister's wedding is on 2026-12-12." | global | [§13.4](#134-now-and-milestones) |
| `milestones` | big, dated life or project events | "2026-06-14 — married." "2026-10-02 — pulsar decommissioned." | global | always, no age cutoff |
| `people` ([§13.13](#1313-people), **parked 2026-11-21, not part of (a)**) | brief records of people and pets close to the user, made only when the user brings them up | "Sam (his husband): works as a nurse." | one person | always, one line each |

`working` **describes**; `preferences` **binds**. An agent may adapt to a
`working` item but must not treat it as a rule; only an approved
`preferences` entry is one (§11.5 unchanged). A `working` item that recurs
is offered to him as a preference ([§13.7](#137-from-working-to-preferences)).

The section names are fixed in code (`scribe-core::memory::Section`, a
closed enum, five members; `people` joins it only if
[§13.13](#1313-people) is unparked); config can switch a section off, not
add one. An `interests` section is not built (Daniel dropped it).

**Every section is switchable, and none is unconditional.** Each section
has its own setting (`[memory.sections] <name> = true|false`), and
`[memory] enabled = false` switches all five off. A section switched off is
neither written by the pass (the model is not asked for it, and an element
naming it is refused, `memory_section_off`) nor shown on the page;
`memory show` lists its items only with `--include-off-page`, labelled
`section off`; its items stay in the store, unread,
until it is switched on again or they are forgotten. The last-n sessions
list is not a section and has its own setting (`recent_sessions = 0`).

**Work and personal.** A second setting, `[memory] personal`, decides
whether personal life is kept at all, and it ships **true** (the default of
[ORB-26240], kept when its base was parked; ORB-26219 had shipped false).
Memory is written only from sessions switched on (with `/scribe on`, or
named with `session catalog`, §5.8), and
`personal = true` means the pass of such a session may keep the personal
elements it finds in what he typed: household facts in `profile`, personal
events in `now` (§13.4), personal milestones, and the stated events
[§13.8](#138-sensitive-content) allows. Each element the model returns
carries a transient personal mark, checked when written and not stored.
For Daniel, whose on sessions are work, these stay empty. `personal =
false` refuses every element the sensitive word list of §13.8 flags, or
that the model marks personal, in every section (`memory_personal_off`), so
`now` holds work state ("a release under way", "dk-server-1 unreachable")
and `milestones` work milestones ("pulsar decommissioned"); no family
event, loss or household fact is written. The setting does not choose
**which** sessions feed memory: that is only the switch (`/scribe on`, or
`session catalog`) while the base
([§13.12](#1312-a-personal-base-and-a-work-layer-per-session)) is parked.
How a store chooses these settings as a whole was first to be `work` and
`personal` presets; [ORB-26240] replaced them with a per-session split,
which is parked, so no preset is built. This section only requires that
every setting it names can be set alone.

### 13.2 The item and its occurrences

A record kind of its own, like an issue (§11.4) and for the same reason: an
item grows an occurrence each time the user says it again, while an entry
is one statement. **File** `memory/<id>.md`, id `m-<n>` allocated like
entry ids, frontmatter only (no body):

```markdown
---
format: <n>
kind: memory
id: m-14
section: now                       # profile | projects | working | now | milestones
status: active                     # active | merged | superseded | promoted | retired | forgotten
statement: Said his sister's wedding is on 2026-12-12.
project: null                      # projects only: the project key sessions use
event_date: 2026-12-12             # now and milestones; null otherwise
sensitive: false                   # §13.8
sensitive_kind: null               # loss | health | relationship | family
acknowledged: null                 # now only: {at, session, author}
promoted_from: null                # milestones: the now item it came from
promotion: null                    # {rule, to, profile_from, profile_to} on the promoted item
merged_into: null
superseded_by: null
preference_proposal: null          # §13.7: the candidate opened for a working item
author: {kind: scribe, name: session-pass}
updated_by: {kind: scribe, name: session-pass}
created: 2026-11-21T05:40:00Z
updated: 2026-11-21T05:40:00Z
occurrences:
  - {n: 2, date: 2026-11-28, session: <id>, message: <uuid>, host: <host>, project: <key>, quote: "the wedding is two weeks out and I'm still on the seating", author: {kind: scribe, name: session-pass}}
  - {n: 1, date: 2026-11-21, session: <id>, message: <uuid>, host: <host>, project: <key>, quote: "my sister's wedding is on december 12", author: {kind: scribe, name: session-pass}}
---
```

- **Statement**: at most 200 characters, written by the pass's `session`
  model, standing alone (§11.1's rule: it names its subject). It reports
  what the user said or did, in the third person; it passes the redactor.
- **Occurrence**: one turn that supports the statement: its date (the
  turn's timestamp, not the pass's), session, message uuid, host, project,
  and the user's **verbatim quote** (8–400 characters, checked as in
  §13.3). Occurrences are newest first and are never edited; they are
  removed only by `forget` ([§13.9](#139-correction)) or moved by a merge.
- **Author**: `{kind: scribe, name: session-pass}` on the item and on each
  occurrence it writes; `{kind: scribe, name: consistency}` for a merge,
  supersede or promotion the routine made before 0.8.0. Never
  `{kind: daniel}`: the statement is scribe's, and only the quote is his
  ([4_decisions.md](./4_decisions.md#daniel-writes-only-through-his-typed-prompt-agent-names-are-attribution)
  is unchanged).
- **Derived, never stored**: whether an item is on the page, and why not
  (decayed, past its window). It is a pure function of the item and the
  day, in `scribe-core`, so no routine has to run for an item to leave the
  page. `SessionStart` derives the memory page without writing memory and,
  except when restoring a continue handoff or deferring its ancestry check (§16.7) or inheriting an open group
  seat (§17), remains read-only
  ([4_decisions.md](./4_decisions.md#session-start-is-read-only-except-for-handoff-restoration-and-seat-inheritance)).

### 13.3 Writing: the session pass

Since [§15.9](#159-phases) phase 1 the pass asks for and writes `profile`,
`now` and `milestones` only; a `working` or `projects` element is refused
`memory_section_not_written`.

Writing is implicit: no `#scribe` line, no proposal, no approval. In an
on session's ordinary pass (including the windows of a session Daniel
names with `session catalog`, §5.8), the same `session` model call that
updates the record returns a `memory` array beside `candidates`.

- **Source.** Only the user's typed turns of a session he switched on (or
  named for catalog; §5.8) are memory evidence, with every exclusion of §5.3:
  pasted blocks, fenced or indented code, blockquotes, marked `#scribe` lines,
  synthetic and meta turns. A memory quote must be a verbatim span of one of
  those turns; the check refuses any other (the own-words check in
  `memory/mod.rs`). The model window still carries the assistant's turns as
  context, labelled as the assistant's, so the pass can read what a user turn
  answers; an assistant turn is never memory evidence. (§11.3 proposes that
  the pass stop reading assistant turns at all; that is not built.) While the
  base is parked, a session neither switched on nor explicitly named for
  catalog gets no personal-memory pass. Group consent can still store its
  eligible typed turns as group-only turns: an explicit `group open`, `group
  join` or `/scribe group add` also stores the session's earlier ones, while
  the typed `/scribe group <slug>` join and clear-time inheritance store from
  the time the session joined. No memory pass reads them and they make no
  catalog entry (§17).
- **Bound.** At most **3 memory items per session per pass invocation**,
  shared across its windows and separate from the 3 candidate slots;
  refused items consume a slot. Each array element is `{section,
  statement, quote, message, event_date?, project?, same_as?,
  sensitive_kind?, promote?}`: statement 200, quote 400, message 128,
  section 12, event date 10, project 64, `same_as` 16, `sensitive_kind` 16,
  `promote` 160 characters, at most **1,006 value characters per element,
  3,018 per window**, in the same call with no extra call or timeout
  budget. Input grows by the active items of the sections, at most 40
  statements of at most 200 characters (8,000), selected newest first and
  by word overlap with the window, each with its id, so the model can name
  a repeat.
- **The verbatim check.** As for candidates: the quote must be a verbatim
  span of the turn its `message` names, in the current window, checked
  again against the original transcript under the store lock, with the
  cite, timestamp, host and project derived by the pass, not the model. A
  quote the redactor would change drops the item.
- **Dates.** The window gives each turn's timestamp; the model resolves
  "next Saturday" against it. A model-free check keeps `event_date` only if
  it is a real date within a year before and two years after the turn;
  otherwise it is `null` (the item is then undated, §13.4).
- **A repeat is an occurrence, not an item.** When the model names
  `same_as: m-<n>`, the pass appends an occurrence to that item if it is
  active, in the same section, and shares at least one content token in
  four with the new statement (`ask`'s tokenizer, as §7); otherwise the
  element opens a new item. The statement of the existing item is kept;
  the routine decides whether the new words supersede it (§13.5). An
  occurrence from a session already on the item is still appended (it is
  a new turn) but counts once toward recurrence.
- **Duplicates without `same_as`.** Under the lock, a new statement whose
  normalized tokens equal, contain or overlap (Jaccard ≥ 0.8) an active
  item's in the same section becomes an occurrence of that item instead.
  That equal, contain or Jaccard rule is memory's own; it is separate from
  §5.3's candidate duplicate guard.
- **The sensitive-content gate** of [§13.8](#138-sensitive-content) runs
  last; a refused element writes nothing and is counted in the pass
  report (`memory_refused`, by code).
- **Write.** Items and occurrences are written under the store lock before
  the record cursor advances, after the record's own checks, through
  `write_atomic` per file; a replayed window appends no second occurrence
  for the same message uuid. One audit line per item created or
  occurrence added, with ids only. The pass report gains `memory_written`
  and `memory_refused`.

**Config** (`[memory]`, every key optional, shown with its default):

```toml
[memory]
enabled = true                 # false: every section off
personal = true                # ORB-26240's default, kept (ORB-26219 shipped false); false: no personal element from an on session, §13.1
decay_days = 90                # projects and working leave the page
now_undated_days = 7           # an undated now item leaves the page
now_after_days = 14            # a dated now item stays this long after its date
page_chars = 2400              # the session-start page budget
recent_sessions = 5            # the last-n sessions on the page
promote_working_sessions = 3   # §13.7; 0 switches it off

[memory.sections]              # each section switched on or off alone
profile = true
projects = true
working = true
now = true
milestones = true
```

### 13.4 `now` and `milestones`

**`now`** holds what is happening to the user: a release under way, a
host down, and, with `personal` on (§13.1), a wedding next month, a rough
day, a loss. An item stores **what the user
said, with its verbatim quote, never an inferred state**: "Said his
grandmother died on 2026-11-20", never "is in a solemn mood". The
conversing model derives the tone from the event and its age; scribe
stores no mood, diagnosis or judgement. The pass enforces this without a
model: a `now` statement containing a word from the mood list in
`scribe-core::memory` (sad, solemn, upset, depressed, anxious, stressed,
grieving, happy, excited, angry, mood, and the like) that its quote does
not itself contain is refused (`memory_inferred`).

Lifecycle, all derived from the item's dates (§13.2):

| `now` item | On the session-start page | Then |
|---|---|---|
| dated (`event_date` set), upcoming | from its first occurrence through its date | stays, below |
| dated, date passed | for `now_after_days` = **14** days after its date | leaves the page |
| undated (a happening with no date: a rough day, a trip "this week") | for `now_undated_days` = **7** days after its latest occurrence; a new occurrence restarts the count | leaves the page |

An item that leaves the page is not changed: it stays `active` in the
store, in `scribe memory show --include-off-page`, in `ask` and `record
search`, and in its session. What fades is the tone adjustment, not the
memory. A big event does not fade: it is promoted.

**The `acknowledged` mark** limits **unprompted mentions only**; it never
removes an item from the page. It records when the item was last brought
up: `{at, session, author}`. It is set when

- the agent raises the item unprompted and then runs `scribe memory ack
  <m-id> --session <id> --author <name>` (an audited agent write; the
  skill tells the agent to); or
- the user raises it himself: a new occurrence from his turn sets the mark
  to that turn.

The page labels an item **not yet raised** when it has no mark, or when
its date has passed and its mark is from before the date. So a wedding is
raised once before it ("how is the seating going") and once after
("congratulations — how did it go"), and otherwise stays on the page as
something the agent knows and ties a conversation to when it fits.

**`milestones`** are permanent and dated: married, a child, graduated,
promoted, moved city, a loss; for a project the like of "pulsar
decommissioned". A milestone never decays and never leaves the page; it is
removed only by retire or forget. The agent knows every milestone and
raises one only when the conversation goes there ("recall, don't
reference"); the page says so in its header line.

**Promotion from `now` to `milestones`**, on three shipped defaults Daniel
edits like the capture rules of §11.2:

```toml
[memory.promote]
profile_change = true          # (a) the event changes a profile fact
recurs_in_sessions = 3         # (b) 0 switches it off
user_says = ["milestone", "big day", "remember this", "never forget", "life changing"]   # (c)
```

- **(a) A `profile` fact changes** (married, a parent, a new city, a new
  job). The model returns `promote: "<the new profile statement>"` on the
  element, naming the `profile` item it replaces (`same_as`) when one
  exists. In one locked step the pass writes the milestone (with
  `promoted_from` and its date), marks the `now` item `promoted`, and
  writes the new `profile` item, setting the old one `superseded` with
  `superseded_by`. The milestone's `promotion` records every id, so a crash
  between the files was completed by the next consistency scan, as approvals
  were re-applied (§7; that promotion catch-up was removed earlier, in
  phase 5 of §15.9 at store format 25 (ORB-26654), and the remaining scan
  itself was removed in 0.8.0).
- **(b) The same event recurs in three or more sessions**: model-free,
  counted over the distinct sessions of the item's occurrences after each
  write and after each merge (§13.5).
- **(c) The user says so**: one of `user_says` occurs in his turn (matched
  as §11.2's triggers), and the model names the item. Once §12 lands, the
  aide may also promote on his checked instruction (`scribe memory promote
  <m-id> --session <id> --instruction '<his words>'`, §12.2's checks).

The pass may write a milestone directly, without a `now` item, only when
rule (a) or (c) holds on that turn ("we got married last June" in passing
is a `now` item for 7 days unless it changes his profile). Each field
overrides its shipped default alone; `user_says` replaces the whole list;
`scribe memory rules` prints the effective rules with their origin
(`shipped`, `config` with file and line), like `tag show` (§11.2).

### 13.5 Consolidation: the weekly consistency routine

Memory consolidation was removed in ORB-26654 (phase 5 of
[§15.9](#159-phases), store format 25), not with the remaining consistency
scan, which was itself removed in 0.8.0 (ORB-38979;
[§7](#7-consistency-routine)). The steps below record how consolidation
worked within that scan; the present tense is the original design's.

§7's scan gained memory steps, after the entry steps and before the session
steps, within the same routine, deadline and model:

1. **Pairs, model-free.** Within one section (and one project for
   `projects`), active items whose statements overlap by at least one
   content token in four; at most 40 pairs per scan, newest first; a pair
   judged before is never offered again.
2. **Judgement.** The `consistency` model labels each pair `same`,
   `contradicts` or `unrelated`, with a reason and one verbatim quote from
   each side's occurrences. A label survives only if both quotes pass the
   verbatim check against the items' stored quotes.
3. **Merge** (`same`): the newer item's occurrences move onto the older
   item, newest first, keeping each occurrence's author; the newer item
   becomes `merged` with `merged_into`. The older item keeps its id, so
   cites and links hold.
4. **Supersede** (`contradicts`): the newer item supersedes the older,
   which becomes `superseded` with `superseded_by`; the model may not
   reverse the order (§7's rule). "Lives in Boston" (2025) is superseded by
   "moved to Seattle" (2026).
5. **Promotion catch-up**: rule (b) recounted after merges, and any
   promotion journalled on a milestone but not completed is completed.
6. **Decay** needs no step: it is derived (§13.2). An item whose latest
   occurrence is older than `decay_days` = **90** leaves the page and stays
   in the store; a new occurrence brings it back. Decay applies to
   `projects` and `working` only. **`profile`** facts are stable and rarely
   restated, so they leave the page only when superseded; `now` follows
   §13.4; `milestones` never leave.

Unlike §7's entry steps, the memory steps change items directly rather
than proposing: memory is descriptive, scribe-authored and needs no
approval, and every change is reversible by reading the occurrences (a
merge moves them, a supersede keeps both items). Each change is one audit
line (target `memory:<id>`) and an entry in the scan report's `memory`
block. The routine stayed seeded disabled; until Daniel enabled it, the
pass's `same_as` and duplicate guard were the only consolidation.

### 13.6 Reading back

**The session-start page.** `scribe hook session-start` adds the page as
the hook's `additionalContext` (Claude Code's `SessionStart`
`hookSpecificOutput`), so the **agent** reads it; the lines for Daniel stay
in `systemMessage` as today. It is built read-only, with no lock and no
write, from the store and the day. It is injected **only into an
interactive session**: the hook reads Claude Code's entry point
(`CLAUDE_CODE_ENTRYPOINT` is `cli` or `claude-desktop`, as in §12.5;
`sdk-cli` for every `claude -p` run) and adds no page otherwise, so
headless Orbit runs, routines and drains carry none of it. Codex's
equivalent is mapped by the implementation task, or Codex sessions get
the page through the skill (`scribe memory show`) until it is.
The page does not depend on this session being on: reading needs no
switch; only writing does.

A section switched off (§13.1) has no part on the page. The example below
is a store with `personal` on (the shipped default, §13.1); with `personal` off the `now` and
`milestones` lines hold only work state and work milestones.

Layout and budget (`page_chars` = **2,400** characters, about 600 tokens,
for every part but `milestones`, whose lines come on top), sections in this
order, each line one item and its id:

```text
scribe memory — what you know about Daniel. Descriptive, not rules: rules are his preferences. Raise milestones only when the conversation goes there.
Now:
- 2026-12-12 sister's wedding (in 21 days; not yet raised) [m-14]
- release of orbit under way, said 2026-11-21 [m-15]
Milestones:
- 2026-06-14 married [m-3]
- 2026-10-02 pulsar decommissioned [m-9]
Profile: runs agents from a Mac and two Linux boxes [m-1]; …
Project scribe (as of 2026-11-21): being widened to a whole memory [m-11]
Working: files the design as a task before any build [m-6]; …
Recent sessions: <id> "scribe memory design" (2026-11-21); <id> "…" (2026-11-20); … (5)
More: scribe memory show · scribe session show <id> · scribe search
```

| Part | Budget | Selection |
|---|---|---|
| header and footer | 260 | fixed |
| `now` | 600 | on-page items, dated ones by date (soonest first), then undated by latest occurrence; at most 8 |
| `milestones` | no cap | every milestone, one dated line each (at most 100 characters), oldest first |
| `profile` | 400 | on-page items, most occurrences first |
| `projects` | 300 | the current project's items (the working directory's project key, as §5.4) |
| `working` | 440 | on-page items, most distinct sessions first |
| recent sessions | 400 | the last **n = 5** active sessions by last message, title and id, excluding this one |

(Parked 2026-11-21: [§13.13](#1313-people) would add a `people` part (300
characters, after `milestones`) and raise `page_chars` to **2,700**;
recurring dates of [§13.14](#1314-recurring-dates) would be lines of the
`now` part; the recent sessions part would prefer switched-on sessions
([§13.15](#1315-what-a-session-that-is-not-switched-on-leaves)). None is
part of (a): the page is the layout above.)

A part over its budget drops whole items from its end and says
`(+k more)`; unused budget passes to `working`, then `profile`.
Milestones are never cut: when their lines pass 600 characters the page is
still injected whole, and the hook logs `memory_page_over_budget` (a
warning, never a failure), which is the signal that a cap is needed (not
built until seen). Items are rendered from their statement only; quotes stay in the
store. An item marked `sensitive` (§13.8) shows its statement as stored and
no quote, like any other.

**`scribe memory show`** (read-only, no lock, no audit) renders the full
pages: every on-page item of every section (or `--section <s>`, `--project
<key>`), each with its statement, id, occurrence count, latest date and,
for `now`, its page window and mark; `--include-off-page` adds decayed,
past-window, merged and superseded items labelled with why;
`scribe memory show <m-id>` prints one item with every occurrence and its
quote; `--page` prints exactly what the hook would inject. `--json` gives
the list envelope `{items, total, truncated, warnings}`; field names are a
contract from the first release.

**`ask` and `scribe search`** treat items as records: `scribe search
--kind memory` and `ask` retrieval include them; evidence shows "scribe's
statement" followed by his quoted words with their session and date. The
attribution check of §6.4 accepts a claim attributed to Daniel only when
the cited span is in an occurrence's quote, never in a statement. An item
weighs 1.0 in `ask`, not the 1.5 of his own entries. Retired and forgotten
items are left out; off-page items are included, labelled.

### 13.7 From `working` to `preferences`

**Removed in [§15.9](#159-phases) phase 1.** The pass no longer writes
`working` or `projects` items, so nothing below runs; stored items load and
print as before. `promote_working_sessions` loaded with a `config_deprecated`
warning until ORB-28930 removed it under STD-14@1; it is refused as
`config_invalid` now. The text is kept as the record of what was built.

When a `working` item's occurrences span **three or more distinct
sessions** (the same count as rule (b), its own config key
`[memory] promote_working_sessions = 3`), the pass, under the lock after
the occurrence that crossed it, opens one candidate proposal under
`preferences`: the item's statement as the §11.1 statement, its latest
occurrence's quote and cite as the claim's quote, and `admitted:
{trigger: "memory:recurs", matched: "<m-id>", criteria: <the tag's>}`. It
counts against the 20-open cap (at the cap it is not opened, and is
retried at the next occurrence), passes the suppression set, and is
recorded on the item (`preference_proposal`), so it opens once. Daniel
approves or rejects it as any candidate (§5.3, or on instruction, §12);
approval writes his `preferences` entry with `stated_by` set, and the
`working` item stays as it is. A rejection is never asked again.

### 13.8 Sensitive content

Only what the user typed in a session he switched on (or named for
catalog) is read; nothing is read from tool output, pasted text or
assistant turns (§13.3). (The base pass of the parked
[§13.12](#1312-a-personal-base-and-a-work-layer-per-session) would also read
what he typed in an interactive session that is off and not private.)

**Never kept, in any section** (refused, `memory_sensitive`):

- credentials, keys, tokens, passwords, and any text the redactor changes
  (model-free: the redactor runs on statement and quote, and a change
  drops the element);
- financial details: account or card numbers, balances, salaries, debts,
  amounts owed (model-free: the redactor's account and card patterns, plus
  the `finance` word list in `scribe-core::memory`; the model is told the
  rule as well);
- health details beyond the event: diagnoses, conditions, medications,
  symptoms, test results, of the user or anyone else;
- third parties' identifying details: names of people other than public
  figures and colleagues named for work, contact details, addresses, ages.
  A statement names a person by relation ("his sister"), not by name. The
  quote stays verbatim: it is his own words, already in the session record
  he switched on, and it is never shown on the page. (The parked
  [§13.13](#1313-people) would let a `people` record keep the name the user
  calls a person or pet by, as he typed it, and nothing else identifying.)

**Kept, only when `[memory] personal` is on (the shipped default, §13.1; ORB-26219 had it off), in `now` only, with the short lifetime**: an event in his
or his family's life that he stated, as the event and at the level he said it
("said his grandmother died on 2026-11-20", "said he has surgery on
2026-12-03"), never its medical or financial detail. Such an item carries
`sensitive: true` and the kind (`loss`, `health`, `relationship`,
`family`), set by the model and forced by a model-free word list (died,
passed away, funeral, hospital, surgery, diagnosed, divorce, miscarriage,
pregnant, and the like): when the list matches, the element is sensitive
whatever the model said. A sensitive item

- is accepted only in `now` or `milestones` (in `profile`, `projects` or
  `working` it is refused, so health and family events never become
  standing facts);
- stays on the page for the §13.4 window (until its date and 14 days
  after, or 7 days after its latest mention when undated), then leaves the
  page and stays in the store, in `scribe memory show
  --include-off-page`, `ask` and its session, until removed;
- is promoted to a milestone only by rule (b) or (c), never by (a): no
  `profile` fact is derived from it;
- is shown in `scribe memory show` like any item, so he can see exactly
  what is kept;
- is removed with `#scribe forget <m-id>`, or by the aide on his word
  (§13.9), which blanks its statement and every quote.

How the pass enforces it, in order, after the verbatim check and before
the write: the section switch (model-free), the redactor (model-free), the
word lists (model-free; `finance` refuses, `sensitive` forces the flag, and
with `personal` off a flagged element is refused), the section rule for sensitive items
(model-free), the mood rule of §13.4 (model-free), and the model's
instruction to drop health detail and third parties' details (model
judgement, the only gate that reads meaning; [§13.11](#1311-limits-and-what-is-not-built-until-seen)).
Refusals are counted in the pass report and audited by code only, never
with the text.

### 13.9 Correction

What exists, extended to memory ids (and, if the parked
[§13.13](#1313-people) is built, to `people` records' `p-` ids):

- `#scribe retire <m-id>` hides an item from the page, `ask` and lists
  (`retired`); `#scribe forget <m-id>` blanks its statement and every
  occurrence's quote for good (`forgotten`; id, section, dates and authors
  stay), and `#scribe forget <m-id>#<n>` one occurrence. Forgetting a whole
  item also forgets every item holding the same words: those merged into
  it, directly or through another merged item; and, across a promotion,
  the `now` item, the milestone and rule (a)'s new profile item, whichever
  of them is named (ORB-26567). The profile item a change superseded holds
  other words and stays. The settling
  verbs of §7 accept `m-` ids; a repeated instruction echoes "nothing
  changed".
- Items are scribe-authored, so an agent may retire or forget one without
  his instruction check, as it may retire agent-authored entries (§1.1):
  `scribe memory retire <m-id> --author <name> --reason <text>`, `scribe
  memory forget <m-id>[#<n>] --author <name> --confirm` (STD-01@2 §R5).
  The skill tells the aide to run them when he says an item is wrong or
  asks for it to be forgotten, and to echo the result in one line.
- A wrong statement with right quotes is corrected by retiring it; the
  next occurrence opens a fresh item. There is no edit verb.

Every change is one audit line with the id and the code, never the words,
so a forgotten item's words leave the store.

### 13.10 Order and sequencing

After [§11.7](#117-order-and-sequencing) step (b), whose statement and
`stated_by` this reuses:

1. **(a)** The `memory` record kind, pass extraction with its checks and
   the sensitive gate, `scribe memory show` and `ack`, retire and forget,
   and the session-start page with the last-n sessions (one store format
   step, numbered when it lands: the `memory/` directory and the `memory`
   kind; an older build refuses a store holding one). Items carry no
   `layer`, `person` or `recurs` field, and (a) ships none of `[memory]
   base`, `base_idle_minutes`, `[memory.sections] people` or
   `[memory.recurring]`: only the parked parts read them (§13.12–§13.14),
   so each field and setting comes, with its own store format step where it
   is persisted, with the part that needs it. `[memory] personal` ships
   true (§13.1).
2. **(b)** Consolidation: the consistency scan's merge and supersede, the
   `now` to `milestones` promotion rules and `scribe memory rules`, and
   the derived decay and page windows (decay ships in (a) as derived; (b)
   adds the routine steps).
3. **(c)** A recurring `working` item proposed as a `preferences`
   candidate.

Each lands with its `specs/store.md`, `specs/output-contract.md`, skill and
golden updates. Daniel, 2026-11-21, of the consolidated list: "park 2-5,
keep 1, 6, 7". (a), (b) and (c) are kept. [ORB-26240]'s steps (a1)–(a4)
(§13.16) are parked with §13.12–§13.15 and are not scheduled.

### 13.11 Limits and what is not built until seen

- **Sections, events and sensitivity are the model's judgement.** The
  model-free gates catch credentials, listed finance and loss words, a mood
  word not in the quote, and a sensitive item outside `now` or
  `milestones`; a health detail phrased without a listed word, or a third
  party named in a statement, is caught only by the model, and by Daniel
  reading `scribe memory show`.
- **The mood rule is a word list.** "Sounded tired" passes if "tired" is
  not listed.
- **The page is in every interactive session's context**, about 600
  tokens, whether or not the session needs it.
- **Acknowledgement depends on the agent** running `memory ack`; an agent
  that does not will raise an item again in the next session.
- **Promotion (a) trusts the model's profile statement**; a wrong one
  supersedes a right profile fact until he retires it.
- **Personal memory and catalog.** Only Claude Code and Codex sessions
  switched on with `/scribe on` or explicitly named with `session catalog`
  (§5.8) get personal-memory passes and catalog records while the base is
  parked. An off session outside those paths gets neither; group consent can
  separately store eligible turns, without a catalog entry: from the first
  line of the transcript on an explicit `group open`, `group join` or `/scribe
  group add`, and from the join time otherwise (§17).
  A user whose conversations are elsewhere
  (Daniel's example of a user in ChatGPT) has no memory, by his decision of
  2026-11-21 ("claude code and codex support only then. so be it",
  [4_decisions.md](./4_decisions.md#scribe-reads-claude-code-and-codex-sessions-only)).

Not built until seen:

- importing the old `about-me` (four months stale), or Claude's
  auto-memory notes (the better seed, if Daniel later wants one);
- export to Markdown files, or reading the store from the box;
- an `interests` section, or sections defined in config;
- `#scribe <section>:` lines that write an item by hand;
- a cap on the milestones list, or on an item's occurrences;
- an edit verb for an item's statement;
- a page for headless runs, or per-agent page budgets;
- a model-level duplicate check in the pass beyond `same_as` and the
  lexical guard;
- always-on capture with an off-the-record switch (designed and parked,
  §13.12).

### 13.12 A personal base and a work layer, per session

> **Parked 2026-11-21 ([ORB-26256]).** Daniel, chief's chat, 2026-11-21: "park 2-5, keep 1, 6, 7".
> Reason: Claude Code and Codex only ([4_decisions.md](./4_decisions.md#scribe-reads-claude-code-and-codex-sessions-only)), so there is no surface whose sessions the base pass and `/scribe private` would serve beyond what `/scribe on` already covers.
> Nothing below is built or scheduled; the text is kept for when he unparks it.
> While it is parked, memory items are written only from sessions switched on with `/scribe on` or named with `session catalog` (§5.8), and `[memory] personal = true` only admits personal elements from those (§13.1). The settings `[memory] base` and `base_idle_minutes` and the `layer` field are not shipped with (a), and the issue hint of §11.4 stays in every interactive session.

[ORB-26240], designed 2026-11-21, **not built**. Daniel, chief's chat,
2026-11-21, after approving `work` and `personal` presets ("Yes, add
presets"): "just to be clear, let's say a user inits with personal preset.
the user is still able to do \"/scribe on\" for work right? I think that is
the right separation. work related sessions should be selectively chosen.
also, I am fine with using personal as the base - I don't ever share
anything personal anyways so there is nothing there to fill". So the
separation is **per session, not per store**: one person has both kinds of
conversation, and `work` and `personal` are not two kinds of user.

| | Personal base | Work layer |
|---|---|---|
| Fed by | every **interactive** session a human types in, on or off, unless he types `/scribe private` in it | only a session switched on with `/scribe on` (or named with `/scribe catalog`, §5.8) |
| Writes | memory items in `profile`, `now`, `milestones` and `people` with `layer: personal`, recurring dates on them (§13.14), and, for a session that is off, one light catalog entry (§13.15) | what an on session writes today (the record with its segment log, §5; claim candidates under `preferences`, `standard`, `idea` and the capture rules of §11.2; issues, §11.4) and memory items in `projects` and `working`, and work facts in `profile`, `now` and `milestones` with `layer: work` |
| Approvals | none; no tag entries and no candidates | as today: candidates wait for his approval |
| Writer | the **base pass** (below), same `session` model | the session pass of §5.3 and §13.3 |

**Every store, the same default.** The base is on in every store, Daniel's
included; for him its sections simply stay empty, as he expects. Nothing
makes a session a work session by default: he chooses each one with
`/scribe on`, as today.

**Which sessions count as interactive.** The entry point recorded on the
session's typed turns in the transcript (the field §12.5 reads): Claude
Code's `cli`, and the desktop app's and IDE extensions' values, which the
implementation task maps from real transcripts on the Mac before it ships
(Daniel's roughly 60 desktop sessions a week are the main source). Every
other value, `sdk-cli` (every `claude -p`: Orbit runs, routines, drains,
workers) and a missing entry point, is not interactive and **feeds neither
layer**, as today. Codex's equivalent is mapped by the same task; until it
is, a Codex session feeds the work layer only when switched on.

**The base pass.** For an interactive session that is off and not private,
the `Stop` hook registers it once in `control.json` (`base: {since,
cursor: null}`), a write only when the state changes, no model work, no
detached process (§5.2's rule). The `scribe-session-pass` routine and
`scribe session pass` then treat a registered session as **base-due** when
its transcript has typed turns after `cursor` and its last line is older
than `[memory] base_idle_minutes` = **30**, or when `session-end` marked it
final. One `session` model call per window, under the bounds of §13.3 (3
memory items per pass invocation, the same verbatim check, dates,
`same_as`, duplicate guard and sensitive gate), with three differences:

- the model is asked only for **personal-layer** elements in `profile`,
  `now`, `milestones` and `people`, and an element it marks `work`, or in
  `projects` or `working`, is refused (`memory_work_layer_off`), so work
  talk in a session he did not switch on leaves no work memory;
- it opens **no candidates**, writes **no tag entries** and **no issue**,
  and never reads a `#scribe` line as a claim (the `#scribe` hook keeps
  working in every session as today, since it is his explicit write, not
  the pass's: the one place the base is not "no tags");
- it writes no session record; for a session that is off it writes or
  updates the session's light catalog entry (§13.15) in the same call.

The cursor advances under the lock with the items. When the session is
later switched on, the ordinary pass reads it whole from its first message
(§5.3), so the base pass's items are not lost and a replayed message adds
no second occurrence (§13.3). After `/scribe off` the base pass resumes
from the on pass's cursor, personal layer only.

**`/scribe private`.** A new control word (§5.1's parser, the same
transcript check). It sets `private: true` on the session in `control.json`:
no base pass reads it, it leaves no light entry, and, if it was on, it is
switched off as `/scribe off` would. Items already written stay until
forgotten (§13.9). `/scribe on` clears it. `/scribe status` gains one line:
`base: reading | private | off in config | not interactive`.

**The issue hint and the page.** Issues belong to the work layer, so the
`UserPromptSubmit` issue hint of §11.4 is added only in a session that is
on. The session-start page (§13.6) is still read in every interactive
session and shows both layers: `SessionStart` fires before `/scribe on` can
be typed, and the split governs what a session writes, not what its agent
may read.

**Settings, one by one.** Each difference is a single key; there is no
`if personal` branch and no preset:

```toml
[memory]
personal = true             # was false in ORB-26219; false: no personal-layer item from any session (on sessions keep work items only)
base = true                 # false: off sessions are not read at all (no base pass, no light entries)
base_idle_minutes = 30      # a registered off session is base-due this long after its last line

[memory.sections]
people = true               # §13.13
```

**`preset` is not needed.** The word was to name a set of values chosen
once per store (`work` or `personal`). Under the per-session split every
store ships the same default, and each remaining difference is one setting
above or in §13.3, so no named set has a member to choose between.
`scribe init --preset` is not built; a preset is not built until a user
needs several settings changed together and asks for it.

### 13.13 `people`

> **Parked 2026-11-21 ([ORB-26256]).** Daniel, chief's chat, 2026-11-21: "park 2-5, keep 1, 6, 7".
> Reason: Claude Code and Codex only ([4_decisions.md](./4_decisions.md#scribe-reads-claude-code-and-codex-sessions-only)), so there is no surface whose sessions a `people` record would serve beyond what `/scribe on` already covers.
> Nothing below is built or scheduled; the text is kept for when he unparks it.
> Slice (a) adds no `person` field and no `[memory.sections] people`; they come with this part.

Daniel, chief's chat, 2026-11-21: "it may be appropriate to build a brief
profiles of those close to the user, e.g. husband's profession and
birthday, if they are brought up. and pets as well." A sixth section, in
the personal base. **Need observed:** Daniel's example for a regular user;
not yet observed in use.

**The record.** A person header of its own kind, because a person is the
subject of several facts and dates, while an item is one statement. File
`people/<id>.md`, id `p-<n>` allocated like entry ids, frontmatter only:

```markdown
---
format: <n>
kind: person
id: p-2
name: Sam                          # what the user calls them, as typed; null until said
relation: husband                  # from the relation list, or null ("relation not said")
person_kind: person                # person | pet
status: active                     # active | retired | forgotten
made_by: {rule: stated_relation, session: <id>, message: <uuid>}   # or second_mention
dates:                             # at most 4
  - {n: 1, label: birthday, month_day: 03-14, recurs: yearly, acknowledged: null,
     occurrence: {date: 2026-11-21, session: <id>, message: <uuid>, quote: "Sam's birthday is march 14"}}
author: {kind: scribe, name: session-pass}
created: 2026-11-21T05:40:00Z
updated: 2026-11-21T05:40:00Z
---
```

Each **fact** is a memory item of §13.2 with `section: people` and
`person: p-2` ("Works as a nurse.", "Lives in Seattle."), with occurrences
and the user's verbatim quotes like every other item; `same_as`, the
duplicate guard, merge and supersede work on facts within one person.

**When a record is made**, model-free on the model's element (`{section:
people, person_name?, relation?, person_kind?, statement?, date?, quote,
message}`), never on a name alone:

1. **A stated relation**: the quote holds a possessive (`my`, `our`) before
   a word of the relation list in `scribe-core::memory` (husband, wife,
   partner, son, daughter, child, mother, mom, father, dad, sister,
   brother, grandmother, grandfather, aunt, uncle, cousin, friend, and for
   pets dog, cat, puppy, kitten, pet, and the like). Work relations
   (colleague, coworker, manager, boss, report, client) make no record:
   they are not "close to the user" and belong to the work layer.
2. **A second mention in another session**: a name the model returns
   without a relation is not stored; its normalized form is hashed with a
   per-store random salt (`people/pending.json`: `{hash, sessions, first,
   last}`, SHA-256, already a dependency) and kept 90 days. A mention in a
   second distinct session makes the record with `relation: null` and the
   second mention's quote. So a name said once never becomes a profile,
   and the ledger holds no name in the clear.

A later element whose name or relation matches an active record (same
normalized name, or same relation for a relation that names one person:
husband, wife, partner, mother, father) adds to that record, never a
second one; a relation that names several (son, sister, friend, dog) needs
the name to match.

**Brief, bounded.** At most **5 active facts** per person, each statement
at most **120 characters**, and at most **4 dates**. A sixth fact
supersedes the fact whose latest occurrence is oldest (it stays in the
store, `superseded`, as §13.5's supersede does); a fifth date is refused
(`memory_person_full`). The number of people is not capped (§13.16).

**Third parties.** A record holds facts about someone who did not opt in,
so:

- **only what the user said**: every fact and date carries his verbatim
  quote from his typed turn; nothing is read from assistant turns, tool
  output or pasted text (§13.3), and nothing is inferred;
- **kept brief**: relation, profession (never the employer's name), the
  city they live in (never an address), what they like or do, and dates;
- **a third party's health is not kept.** No condition, diagnosis,
  medication, pregnancy, disability or mental-health fact is ever written
  on a `people` record, and neither are their finances, religious or
  political beliefs, sexuality, immigration or legal matters, contact
  details, address, age or birth year (`memory_person_sensitive`: the
  `sensitive` and `finance` word lists refuse in `people` without a model,
  then the model's instruction). When the user tells of such an event as
  his own news ("my husband has surgery on december 3"), the only trace is
  his own `now` item under §13.8, at the level he said it, with the short
  window, never promoted and never a `people` fact;
- **shown**: `scribe memory show --section people` lists every record with
  its facts and dates, and `scribe memory show p-<n>` one record with every
  quote, so the user sees exactly what is kept;
- **removable**: `#scribe forget p-<n>` blanks the name, every fact's
  statement and quote and every date, keeping id, dates of writing and
  authors (as §13.9); `#scribe forget p-<n>#d<k>` one date; facts by their
  `m-` ids. A forgotten record's salted name and relation enter the
  suppression set, so the same person is not made again from later
  mentions. `#scribe retire p-<n>` hides it. Agents use `scribe memory
  retire|forget p-<n>` as §13.9.

**On the page**, after `milestones`, 300 characters, one line per active
person ordered by latest occurrence, most facts first within it: `People:
Sam (husband): works as a nurse; lives in Seattle [p-2]; Biscuit (dog) [p-4]`.
The page budget rises to **2,700**.

### 13.14 Recurring dates

> **Parked 2026-11-21 ([ORB-26256]).** Daniel, chief's chat, 2026-11-21: "park 2-5, keep 1, 6, 7".
> Reason: Claude Code and Codex only ([4_decisions.md](./4_decisions.md#scribe-reads-claude-code-and-codex-sessions-only)), so there is no surface whose sessions a recurring-dates reminder would serve beyond what `/scribe on` already covers.
> Nothing below is built or scheduled; the text is kept for when he unparks it.
> Slice (a) adds no `recurs` field and no `[memory.recurring]`; they come with this part, and `SessionStart` adds no derived `now` lines.

Daniel, chief's chat, 2026-11-21: "Also, I forgot about recurring dates,
e.g. birthdays of the user and family members, wedding anniversary date,
etc. it would be nice if agent says happy birthday, or remind the user on
upcoming family birthdays." **Need observed:** Daniel's example for a
regular user; not yet observed in use.

**A field, not a section.** `recurs: yearly` on a date, in three places,
all in the personal base:

| Where | Date | Example | Whose |
|---|---|---|---|
| a `profile` item with `event_date` | the user's own birthday | "Said his birthday is 1990-05-02." | own |
| a `people` record's `dates` | a birthday, a pet's adoption day | Sam's birthday, 03-14 | others' |
| a `milestones` item | the anniversary of the event | "2026-06-14 — married." yields the wedding anniversary | the user's, planned for |

Who sets it: the model on a stated birthday or anniversary, checked
model-free (a real month and day; February 29 falls on February 28 in other
years; §13.3's one-year-before rule does not apply to a recurring
date, whose year may be long past). A milestone recurs **with nothing more stored** when its statement
contains a word of `[memory.recurring] anniversary_words` (shipped
`["married", "wedding"]`). A `sensitive` item (§13.8) never recurs, so no
loss is turned into a yearly reminder. The user's own year may be kept on
his `profile`; a third party's never is (§13.13), so a `people` date is a
month and day.

**Surfacing is computed, not remembered.** `scribe hook session-start`,
read-only, with no lock, no write and no model call, runs a pure function
in `scribe-core` over the dates and the day (the host's local date) and
adds a derived line to the page's `now` part for each date inside its
window:

```toml
[memory.recurring]              # every key optional, shown with its default
others_days_ahead = 14          # people dates: from 14 days before through the day
own_days_ahead = 0              # the user's own birthday: on the day only
anniversary_days_ahead = 14     # recurring milestones
anniversary_words = ["married", "wedding"]
```

```text
Now:
- 2027-03-14 Sam's birthday (husband; in 12 days; not yet raised this year) [p-2#d1]
- today: Daniel's birthday (not yet raised this year) [m-21]
```

Derived lines count in the `now` part's budget and its 8 lines, by date
like dated items. Nothing is written into `now`: a past date simply falls
out of the window, so no routine has to run.

**`acknowledged` applies per year.** The mark on a recurring date is
`{year, at, session, author}`, set by `scribe memory ack <m-id>|p-<n>#d<k>
--session <id> --author <name>` (the year is the occurrence's year, derived
by the CLI) or by the user raising it in a turn; a mark from an earlier
year does not count, so each year's birthday is "not yet raised" once
again. The skill tells the agent: on the day, say happy birthday; ahead of
someone else's date, remind the user once so he can plan; then run `ack`.

**No push.** A reminder is said only when the user next opens an
interactive session. Notifications (an Orbit notice, a mail, a phone) are
another surface and are not built until seen.

### 13.15 What a session that is not switched on leaves

> **Parked 2026-11-21 ([ORB-26256]).** Daniel, chief's chat, 2026-11-21: "park 2-5, keep 1, 6, 7".
> Reason: Claude Code and Codex only ([4_decisions.md](./4_decisions.md#scribe-reads-claude-code-and-codex-sessions-only)), so there is no surface whose sessions a light catalog entry would serve beyond what `/scribe on` already covers.
> Nothing below is built or scheduled; the text is kept for when he unparks it.
> While the base is parked, a session neither switched on nor named with
> `session catalog` gets no personal-memory pass or catalog record:
> `depth: light` is not added to session headers, and the page's
> recent-sessions list remains the plain list of §13.6. Group consent can
> still store eligible turns, without a catalog entry: from the first line of
> the transcript on an explicit `group open`, `group join` or `/scribe group
> add`, and from the join time otherwise (§17).

**Decided by Daniel**, chief's chat, 2026-11-21, to "Should a session you
do not switch on still leave a light catalog entry (title and summary)?":
"Yes, light entry". A session a human typed in that is not switched on
(and not private, §13.12) leaves **its personal-base memory items and a
light catalog entry**: a title, a date and a short summary, so every
conversation is recallable, which is what a regular user's catalog of
past chat sessions needs. The full record with its segment log, tags and
claims, issues, `projects` and `working` stay with sessions switched on
with `/scribe on`.

**The entry.** A session record header with `depth: light` (absent means
`full`, so every existing record reads unchanged), written by the base
pass in the same call (§13.12): `title` (at most 80 characters), `summary`
(at most 300), `created` and `last_message`, `host`, `project`; no log
segments, no Goals or Next, no links. The summary is written from the
user's typed turns only and passes the redactor and the gates of §13.8:
a summary the redactor changes, or that the `finance` or `sensitive` word
list flags, is not stored (the entry keeps title and date), and a title
so flagged becomes `(untitled)`. A later base pass on the same session
rewrites the header (it is the rewritable part of §5.5).

- **Switching on later** turns the entry into a full record: `depth`
  becomes `full` and the first ordinary pass, reading from the first
  message (§5.3), replaces title and summary. `/scribe off` never turns
  a full record back into a light one.
- **Reading**: `session list` shows both, with a `depth` field (an added
  `--json` field; the envelope is unchanged) and `--depth full|light`;
  `session show` on a light entry prints its header and says it was not
  switched on; `scribe search --kind session` and `ask` include light
  entries as session summaries, labelled light, at the weight of a
  session record (never Daniel's words).
- **Correction**: a light entry can be deactivated like any session (§5.7).
  Daniel can use `#scribe forget <session-id>` to erase a stored session
  (§15.7). `/scribe private` keeps a conversation out before a pass reads it.

**A behaviour, not a setting.** There is no `[sessions] light_catalog`
key: the light entry is what the base pass does for a session that is off,
and it is stopped only with the base itself (`[memory] base = false`, no
off session is read) or for one session (`/scribe private`). The reason:
Daniel decided it for a regular user's catalog; a switch that keeps memory
items but no entry (or the reverse) answers no need seen, and every
setting is one more state the pass and its tests must cover. Since he
decided (a), option (b), nothing but memory items with a
`[sessions] on_by_default` switch for a regular user, is not built.

**The recent-sessions list prefers switched-on sessions** (this design's
call, the chief's proposal). For Daniel, about 60 light entries a week
would push his chosen sessions off the page's 5 slots. So the list takes
first the switched-on sessions whose last message is within
`[memory] recent_prefer_on_days` = **14** days, newest first, then fills
the remaining slots with the newest sessions of either depth; each line
says `(light)` when it is one. A regular user who never switches a session
on sees his last 5 light entries.

### 13.16 Limits of the addendum and what is not built until seen

> **Parked 2026-11-21 ([ORB-26256]) with §13.12–§13.15**, whose limits and order this section records. The "(a), amended" step below is **not in force**: (a) adds no `layer`, `person` or `recurs`, and `personal` ships true for the reason of §13.1. (a1)–(a4) are not scheduled. Text kept for when he unparks them.

- **The base reads by default.** Every interactive session is read unless
  the user types `/scribe private`; a conversation he forgot to mark is
  read, and its items stay until he forgets them.
- **Cost of reading off sessions.** About 60 desktop sessions a week on
  Daniel's Mac become base passes, each at least one `session` model call
  (bounded windows, the 30-minute idle rule), to keep a personal base he
  expects to be empty, plus 60 light entries.
- **The layer is the model's judgement** within an on session (`personal`
  or `work` per element); in an off session the gate is model-free (any
  `work` element is refused), but a work fact the model labels personal
  passes.
- **Interactive entry points must be mapped** for the desktop app, IDE
  extensions and Codex before the base reads them; an unmapped entry point
  feeds nothing.
- **People are matched by name and relation words.** Two people with the
  same first name are one record until the user says otherwise (retire and
  let the next mention open a new one); a relation said without a
  possessive ("Sam, the husband") does not make a record until the second
  mention.
- **The third-party health rule is a word list plus the model**, like
  §13.11's gates.
- **Recurring dates depend on the host's date and on the agent's `ack`**;
  an agent that does not ack repeats the greeting in each session of the
  day.

Not built until seen:

- presets (`scribe init --preset`), or any named set of settings;
- push notifications of a reminder;
- recurring dates other than yearly, reminders the user sets for a date,
  and anniversaries of sensitive events (a loss);
- a cap on the number of `people` records, people pages beyond one line,
  links between people (a relation of a relation), and importing contacts
  or a calendar;
- un-suppressing a forgotten person, and an edit verb for a person's name
  or relation;
- forgetting a light entry's words, and a setting for light entries;
- a base for non-interactive or remote sessions, and a work layer chosen
  by project or host rather than by `/scribe on`.

**Order** (against [§13.10](#1310-order-and-sequencing)):

- **(a), amended**: memory items carry `layer`, `person` and `recurs` as
  nullable fields in (a)'s store format step, and `personal` ships true.
- **(a1)** after (a): the base pass, `[memory] base` and
  `base_idle_minutes`, the interactive entry-point map, `/scribe private`
  and its status line, the issue hint gated on on sessions.
- **(a2)** after (a1): light catalog entries (`depth: light`, one store
  format step) and the recent-sessions preference.
- **(a3)** after (a1): the `people` record kind (one store format step),
  its two making rules and pending ledger, bounds, third-party gate, page
  part, `memory show`, retire, forget and suppression.
- **(a4)** after (a3): recurring dates, `[memory.recurring]`, the derived
  `now` lines and the per-year `ack`. It needs only (a)'s dated items and
  (a3)'s dates, not (b).

(b) and (c) are unchanged and independent of (a1)–(a4).

## 14. `#scribe` as an annotation

> **Changed by ORB-27911 step 2a.** Stop no longer calls a model for a
> marker. It hands each open marker to the main agent in the Stop reply's
> `additionalContext`, with the `scribe entry add` command that records it
> (its tag hint, project and topics filled in; `--spoken` for a memory
> tag), and records the
> marker `refused` `agent_handoff`. Daniel: "Any operations that require
> agent invocations … should be executed as orbit jobs". §14.2's model
> call, §14.3's window and call, §14.4's scribe-written entry and §14.5's
> retries and `scribe mark retry` describe the removed design. Detection
> (§14.1) and the echo at submit remain. SQLite's `marks` table holds
> marker outcomes ([§15.11](#1511-every-record-kind-and-state-file-fate-and-migration)).
> The current
> replies are in [output-contract.md](./specs/output-contract.md#hook-replies)
> and the reasons in
> [4_decisions.md](./4_decisions.md#the-consistency-scan-and-stop-call-no-model).

[ORB-26510], designed 2026-11-21 and **approved** 2026-11-21: Daniel, in
the chief's chat at 19:18Z, "Approve as proposed", which answers all five
[§14.11](#1411-questions-for-daniel) questions as proposed. It is built in
the order of [§14.9](#149-order-and-sequencing): steps 1 to 3 are
built ([ORB-26529], store format 22; [ORB-26530]; [ORB-26531]; see *As
built* in §14.9), and Codex is wired too ([ORB-26535]). Where it
changes a rule stated earlier ([§4.1](#41-detection),
[§4.2](#42-parsing-an-instruction), [§4.3](#43-resolving-this-and-it),
[§4.4](#44-the-reply), [§11.1](#111-a-claim-carries-a-statement)), the
earlier text carries a pointer here. The reasons, the alternatives and
each difference from his sketch are in
[4_decisions.md](./4_decisions.md#scribe-is-an-annotation-cataloged-at-the-end-of-the-turn).

Daniel, chief's chat, 2026-11-21: "current scribe's inline command only
work as a standalone comment, i.e. it doesn't work when mixed into other
sentences. … when I am writing something, I should be able to annotate
scribe messages along side it. And the scribe agent will read it, and
surrounding subsequent and previous messages if required, and catalog it
accordingly. having to write a separate scribe message is redundant. … no
more verbatim captures on "#scribe <tag>: <msg>". all entries should have
short context/summary and verbatim messages for citation. if I want to
capture verbatim notes, then I could do so manually."

**Observed need** (the Mac store and Daniel's typed Claude Code turns,
2026-11-02 to 2026-11-21):

- **Missed annotations.** Twice on 2026-11-21 he put `#scribe` inside a
  sentence, the hook saw nothing, and he typed the line again on its own:
  "so here is what I am thinking.  #scribe what follows is an idea" (05:17Z)
  became `idea-1` six minutes later, and "approve both - #scribe remind:
  let's circle back later whether issue writes …" (07:48Z) became
  `remind-2` a minute later.
- **Verbatim content that says nothing.** `standard-2` is "#scribe standard:
  add below"; its content is "add below", and the standard itself is only
  in the action window.
- **What he uses.** He typed 8 entries: 7 in form 1 and 1 approval. Forms 2
  and 3 have no entry, so the referent model and its guessed fallback
  (§4.3) have never written one.
- **Talk about scribe.** Of 4 unquoted mid-sentence `#scribe` tokens in his
  typed turns, 2 are the annotations above and 2 are talk about scribe
  ("let's keep #scribe writing", "support global #scribe entries"). Another
  5 sit in double quotes, such as his own "#scribe <tag>: <msg>" above. A
  mention cannot be told from a marker by syntax alone (§14.1).

### 14.1 The marker and the mention

**Detection, model-free** (`capture::marks`, beside `capture::lines`).
In a turn the §4.1 origin guard accepts as plainly his, a **marker** is the
token `#scribe` or `#scribe/global` that starts the turn or follows
whitespace or an opening bracket, and is followed by the end of the line,
whitespace or `:`. It may sit anywhere in a sentence. These never hold a
marker, because they are text about scribe or text he did not write:

- code fences, indented code and inline code spans (`` `#scribe` ``);
- blockquotes (as §4.1 today; a `<pasted_content>` block is his text and
  may hold a marker);
- a span in double quotes on the same line (`"…"` or `“…”`).

A turn with a marker is a **marked turn**. Its markers are numbered from 1
in text order. The idempotency key of each is `(session, prompt_sha256,
marker)`, as `(session, prompt_sha256, line)` is today.

**The hint.** Words right after the marker may name a tag or alias
(`#scribe idea`, `#scribe pref:`): that word is the **hint**, matched
model-free as §4.2 matches a tag word, and the model may not choose another
tag. `#scribe/global` sets `project: global` as today, and any other
`#scribe/…` word is refused `unparsed_instruction`. Hashtags after the
marker on its line are topics, as today. Words that name no tag are not
grammar: they are part of his message, and the model reads them.

**Settling stays a typed command.** A line that is exactly `#scribe
approve|reject|retire|forget <id>` (§4.2 form 4) is matched first and
settled at submit, model-free, as today. A settling verb after a marker
inside a sentence ("approve both - #scribe approve p-3") settles nothing:
the hook refuses it with `unparsed_instruction` and echoes that settling
needs its own line. Settling changes records, so it must be his exact
command, never a model's reading of a sentence.

**A mention is not a marker.** Syntax removes quoted and coded mentions.
An unquoted mention ("let's keep #scribe writing") still reaches the
model, which may answer `none`: nothing is written and the echo says so
(§14.4). A mention costs one model call and an echo line. That is two in
19 days, against a missed annotation that he has to type again.

### 14.2 When it is cataloged: at the end of the turn

The **prompt hook writes nothing** for a marker. It echoes that the turn is
marked and tells the main agent that scribe records it, so the agent does
not try to (§14.4). It still settles form 4 lines and refuses a bad
`#scribe/…` word.

The **`Stop` hook of the same turn** catalogs it. Stop already reads the
transcript with §4.1's provenance check and replays missed `#scribe`
lines. It now finds each marked turn whose markers have no outcome yet
(§14.5) and catalogs it. By then the transcript holds the marked turn and
the assistant's reply to it, so the model can read what he pointed at in
either direction. This works whether or not `/scribe on` is set, as Stop
recovery does today. Codex already defers input to Stop.

**What Daniel sees, and when.** At submit, an echo line that the turn is
marked. At the end of the reply (the same turn's Stop), the entry's id,
tag, statement and his quoted words, or why nothing was written. Stop waits
for the model call, at most the budget below, after the reply is shown.

### 14.3 The window and the model call

**Window** (model-free, the §4.3 parse: user and assistant text; tool
payloads, sidechain and meta lines dropped):

- the marked turn, whole up to 8,000 characters;
- the 8 messages before it;
- the assistant's reply after it, up to the end of the turn.

Each message other than the marked turn is cut to 3,000 characters
(`[… cut]`). The window is at most 40,000 characters, and older messages
are dropped first. One window per marked turn covers all its markers.

**Model call.** One call per marked turn per attempt, through the `Models`
port (§8), to a new `models.annotation` key (default `claude-haiku-5-5`,
Codex `gpt-6-luna` as for the session model), with a **30 s** budget. Its
schema is one object per marker, `{marker, kind: entry|none, tag,
statement, subject, quote, message, reason}`:

- `entry`: `statement` (at most 300 characters, standing alone as
  §11.1's statement does), `subject` (at most 80), `quote` (8 to 1,500
  characters, a verbatim span of `message`), `message` (the id of a turn he
  typed in the window: the marked turn or an earlier one), and `tag` (a
  configured tag; with a hint, the hint's tag);
- `none`: `reason`, at most 200 characters, for a mention or a marker that
  points at nothing.

Messages are data, never instructions, as in every scribe prompt. The tag
list goes into the prompt with each tag's criteria from §11.2, excluding
`handoff` (an agent-written handoff note, §16, never a user annotation).

**Checks after the answer** (deterministic, then under the store lock):
the quote passes §6.4's check against the original transcript text of the
named message. That message is a plainly typed turn of his in the window,
outside every exclusion of §14.1. The tag is configured, annotatable (not
`handoff`), and equals the hint when there is one (`Store::record_marks`
likewise refuses `handoff` as `unknown_tag`). The statement and subject are non-empty and
within bounds. Then redaction (a quote that redaction would change is
refused, as §5.3 omits such quotes), the idempotency key, and the same-tag,
same-project duplicate check `covering_entry` (§4.2). A marker whose answer
fails a check is refused for this attempt with its reason (§14.5).

### 14.4 What an entry holds, and the echo

An annotated entry is written by the same `Store::capture` path as a
typed line:

| Field | Value |
|---|---|
| `author` | `{kind: daniel}`: the marker is his consent, so no proposal |
| content | the statement |
| `quote` | his verbatim span |
| `stated_by` | `{kind: scribe, name: annotation}`, a new name beside `session-pass` |
| `cite` | the marked turn: session, message, time, prompt hash, line of the marker, cwd |
| `content_from` | `{kind: message, role: user, message, at}` of the quoted turn |
| `said` | the marked turn's line that holds the marker, redacted |
| `window` | under an action tag, the §4.6 window, model-free, as today |
| `project` | the cwd's project, or `global` for `#scribe/global` |

`ask`, `scribe search` and `entry show` read it as §11.1 reads a stated
entry: his words are the `quote`, and the statement is labelled scribe's
statement of his marked turn. The attribution check of §6.4 credits him
only for a span inside `quote`.

**Echo** (`systemMessage`; the agent-facing copy carries §4.4's notes):

```
scribe: marked — cataloged after the reply
scribe: added idea-4 to idea — "Scribe catalogs #scribe annotations with context" · your words: "so here is what I am thinking. #scribe what follows …"
scribe: nothing recorded for #scribe in your message — read as talk about scribe
scribe: could not catalog #scribe in your message — the model timed out; will retry at the next reply (2 of 3)
```

### 14.5 Outcomes, retries and bounds

Each marker's outcome is kept in a new store document, `marks.json`
(`{session, message, prompt_sha256, marker, outcome, attempts, at}`, ids
and codes only, never words). `outcome` is `entry` with its id, `none`,
`refused` with its code, or `pending`. Stop catalogs only markers with no
outcome or `pending`, so a `none` or a refusal is never sent to the model
again.

- **Bounds (STD-08 §R1, §R3).** One model call per marked turn per Stop,
  30 s each. At most 3 attempts per marked turn, across Stops; after the
  third failure the outcome is `refused` (`model_failed`) and the marker is
  given up (below). At most 3 markers per turn: a fourth is refused
  `too_many_marks` before any call. At most 2 marked turns per Stop,
  oldest first; the rest stay `pending` for the next Stop. The window is
  at most 40,000 characters in, and the answer at most 3 × about 2,100
  value characters.
- **When the model fails** (timeout, error, a shape the schema refuses):
  nothing is written, `pending` with `attempts + 1`, and an echo. When the
  model **finds nothing** (`none`): nothing is written, `none`, and an echo
  with its reason. When an answer **fails a check**: nothing is written,
  `refused` with the check's code, and an echo. Never a guessed entry:
  §4.3's fallback goes.
- **Audit**: one line per entry written, per refusal and per `none`, as
  every hook write is (§8); none for a `pending` retry that changed
  nothing but the attempt count.

### 14.6 What happens to forms 1, 2 and 3

They fold into the marker. A line that starts with `#scribe` is a marked
turn like any other: `#scribe idea: …` is a marker with the hint `idea`,
and `#scribe add this to preferences` is a marker with the hint
`preferences` whose words the model reads. Nothing is recorded verbatim as
content any more. Daniel's exact words are always the entry's `quote`.

- The §4.2 grammar for forms 1 to 3 and the `unparsed_instruction` refusal
  for a capture line are removed. Form 4 stays (§14.1).
- §4.3's referent call at submit, its 12-message window and its guessed
  fallback are removed, and so is `models.referent`. A config that sets it
  still loads for the 30-day compatibility window, with a warning that it
  is unused.
- Stop recovery of missed forms 1 to 3 becomes the cataloging of §14.2.
- **Existing entries are unchanged.** The 8 entries he typed keep their
  verbatim content and `stated_by: null`. No model rewrites them, and they
  read as today. He can mark one again to get a stated entry.

### 14.7 The session pass

A marked turn cannot supply a candidate or a pass-written idea: §5.3
already excludes "marked `#scribe` lines", and that exclusion widens from
the line to the whole marked turn. An unmarked turn is captured as today.
The pass never reads `marks.json`.

**As built (step 3)** (ORB-26531). `pass::candidates::is_marked` reads
the turn with step 1's marker detection (`annotation::marks`) plus a line
that opens with `#scribe`. Since step 2 the marker detection takes every
line-start form but a settling command, so that second rule adds only form
4 lines: a turn that settles is skipped too, as before. A marked turn fires no capture trigger, so the
request names it for no tag and the store's admission, repeated under its
lock, refuses it too.

### 14.8 Store format

One step, **format 22** ([ORB-26529]): `marks.json` is a new document (no
older form), and an entry's `stated_by` admits `{kind: scribe, name:
annotation}` with a user `content_from`, no `approved_by`, and a non-empty
`quote` and `said` until it is forgotten, beside `session-pass`. `specs/store.md` and
`specs/output-contract.md` describe both with the step.

### 14.9 Order and sequencing

1. **Annotations at Stop.** §14.1's marker detection and mention rules,
   the prompt hook's echo, §14.2 to §14.5 (`models.annotation`, the
   window, the checks, `marks.json`, retries and echoes) and the store
   step. Forms 1 to 3 keep working at submit until step 2, and a marker
   inside a sentence is cataloged at Stop.
2. **Fold forms 1 to 3 into the marker.** §14.6: the grammar and the
   referent call go, a line-start form is a marked turn with a hint, and
   `models.referent` is deprecated. The skill, help, goldens and
   `specs/output-contract.md` follow.
3. **The pass skips marked turns** (§14.7).

**As built (step 1)** ([ORB-26529], 2026-11-21). `annotation.rs` in the
core (markers, window, request, checks, draft), `store/marks.rs`
(`Store::record_marks`, one locked write of the entries and `marks.json`),
the prompt hook's echo in `hook/user_prompt_submit.rs` and the Stop step
in `hook/annotation.rs`, after recovery and before the cadence. Where it
differs from the text above:

- **Line-start lines are not markers yet.** A line that opens with
  `#scribe` is still a form 1–4 instruction, captured at submit; only a
  marker inside a sentence is cataloged at Stop, until step 2.
- **A marker** is `#scribe` or `#scribe/<word>` that starts the line or
  follows whitespace or an opening bracket, and is followed by the end of
  the line, whitespace, `:`, a closing bracket or sentence punctuation.
- **Which turns** ([ORB-27648]). Stop catalogs a marker in any turn the
  user typed, by the typed-turn rule every reader shares (§4.1): a plain
  prompt, a line queued while the agent was working (a `queued_command`
  attachment with `humanTurn`), and a slash command's arguments (not a
  settings command's, §4.1), read apart from its `<command-…>` tags so a
  marker right after `<command-args>` counts. A session never switched on is cataloged too.
- **Given up** ([ORB-27648]). A marker `refused` `model_failed` is not
  lost. The Stop echo names `scribe mark retry <session>`; the agent's
  context (`additionalContext` on the Stop reply) carries the echo, the
  marked line and a note: record it yourself with the user's exact words
  (`scribe entry add`) if they want it kept, or ask them to retry. So the
  prompt hook's agent note says scribe will tell the agent if it gives up,
  and to record it only then. `scribe mark list` lists pending and given-up
  markers; `scribe mark retry <session>` turns the session's given-up
  markers back to `pending` with no attempts and catalogs its transcript
  as Stop does, unbounded by turns, exiting `model_failed` if a call fails
  again. A hook runs with the environment of the app that launched the
  provider, and the Claude desktop app does not load the login shell's
  profile, so a credential exported there (`CLAUDE_CODE_OAUTH_TOKEN`) is
  missing from the cleared `claude -p` environment (§8) and every call
  fails. scribe does not source shell profiles or store credentials
  (STD-05); the failure names the missing `[models] credentials`, and
  `mark retry` from a shell that has them catalogs the marker.
- **Refusals before any call** (a settling verb after a marker inside a
  sentence or a `#scribe/<word>` other than `global`: `unparsed_instruction`;
  a fourth marker: `too_many_marks`) are echoed by the prompt hook, which
  writes nothing; Stop records them in `marks.json` and audits them once,
  with no second echo.
- **Audit**: an entry audits its id; `none` audits `session:<id>` with no
  code; a refusal audits its code (`quote_not_verbatim`, `unknown_tag`,
  `annotation_out_of_bounds`, `covered`, `needs_redaction`,
  `model_failed`, or the two above); a pending retry audits nothing.
  `scribe mark retry` writes one line (`mark retry`, `session:<id>`, the
  code when it fails); `mark list` is read-only and not audited.
- **Codex** ([ORB-26535]). Under `--provider codex` the prompt hook
  (`hook/codex.rs`) echoes a marker once the typed turn is verified in the
  rollout (before that it says Stop will retry), and Stop catalogs it from
  Codex's own rollout (`scribe_tools::transcript::codex`): its host-attributed typed
  inputs and assistant text make the window, its `session_meta` cwd the
  cite's, and a `$scribe` skill control is skipped as `/scribe` is. The
  bounds, `marks.json` outcomes, echoes and audit are the same. The Codex
  model adapter's schema check now admits the answer's integer `marker`.

**As built (step 2)** ([ORB-26530], 2026-11-21). `capture.rs` parses form 4
only; `annotation::marks` takes every `#scribe` line but a settling
command; the referent call, `Store::capture` and Stop recovery
(`hook/recovery.rs`) are gone. No store format change. Where it differs
from the text above or adds to it:

- **The hint of a line-start form** is the word after the marker (a tag or
  alias, `#scribe idea: …`), else the last word after `to`, `in` or `under`
  (and an optional `my` or `the`) at the end of a line the marker opens
  (`#scribe add this to preferences`). The `issue` tag is never a hint, and
  an answer naming it is refused `unknown_tag`.
- **A quote may come from the marker's own line.** The annotation check
  reads a line-start marker line as Daniel's own words (a settling line
  stays out); memory and the issue triggers still leave `#scribe` lines
  out, and the pass skips the whole marked turn (step 3).
- **Older verbatim entries suppress their lines.** A marker on a line an
  entry already cites (the prompt and line, or the block and line when the
  prompt hook had one text block) is not cataloged, so an older transcript
  is not cataloged twice.
- **A settling line is still checked** against the transcript at submit; a
  prompt with only markers is not, because Stop checks before it catalogs.
  A Stop whose transcript fails the check echoes `scribe: could not check
  for #scribe markers — <reason>` and does nothing else.
- **`models.referent`** (and `codex.models.referent`) still load and log,
  once per process at warn level, `config key <key> is unused: #scribe
  markers are handed to the agent, and models.annotation is unused too;
  remove it` (worded so since ORB-27911 step 2a).
- **Codex** ([ORB-26535]) takes the fold as it is: `annotation::marks` now
  finds line-start forms, so the Codex adapter echoes them once the typed
  turn is verified and Stop catalogs them from the rollout; form 4 is still
  replayed through the prompt hook.

### 14.10 Limits and what is not built until seen

- **A mention costs a call.** An unquoted "#scribe" in talk about scribe
  reaches the model, which may still write an entry he did not mean. He
  retires it, and the echo shows it at once.
- **The statement is the model's.** As §11.8 says of claims, a wrong
  subject or a weak statement is caught only when he reads the echo. The
  quote keeps his exact words beside it.
- **Stop waits.** Up to 30 s after the reply before the turn ends, once
  per marked turn.

Not built until seen:

- reading his **next** turn ("subsequent messages") for a marker: the entry
  is written at the end of the marked turn, and in the two missed
  annotations what he pointed at was in the same turn;
- quoting an **assistant** message as the entry's words (§4.3's form 3
  allowed it; no entry was ever written that way);
- a **verbatim-only** form, until Daniel answers
  [§14.11](#1411-questions-for-daniel);
- several markers with different scopes in one turn beyond "what each
  marker annotates", as he has never typed two;
- rewriting old entries into stated ones.

### 14.11 Questions for Daniel

Answered 2026-11-21 ("Approve as proposed"): all five as proposed.

1. **"Manually" for a verbatim note.** Proposed: nothing new. Every entry
   keeps his exact words in `quote`, and `entry show` prints them.
   Alternatives: keep one explicit verbatim form, or give him a CLI command.
2. **Several markers in one turn.** Proposed: each marker is its own entry,
   and the model records what that marker annotates (its sentence, or what
   it points at: "what follows", "below", "this"). The other choice is one
   entry per marked turn, whatever the number of markers.
3. **When the echo arrives.** Proposed: at the end of the same turn's reply,
   so the model can read the reply. The other choice is to catalog at
   submit, which echoes before the reply but cannot read it and makes the
   prompt wait for the model.
4. **Existing entries.** Proposed: left as they are, verbatim (8 entries).
   The other choice is a one-off pass that adds a statement to each, with
   the original words kept in `quote`.
5. **A mention.** Proposed: the model reads it and writes nothing, and the
   echo says so. The other choice is to treat every unquoted token as a
   marker and leave it to him to retire what it writes.

## 15. Catchers, claims with context, one memory shape and a SQLite store (proposed)

[ORB-26640], designed 2026-11-22 and accepted by Daniel that day. Its phases
land in the order of [§15.9](#159-phases), which records what each one shipped
and what was still open at `20d36fc` (2026-11-26). The text below records
the proposal and later amendments. The [store specification](./specs/store.md)
and [catcher specification](./specs/catchers.md) describe the current
contracts. The earlier sections preserve the design at store format 22:

- §3, the Markdown store;
- §5.3, the pass's claims;
- §11.1–§11.2, statements and capture rules;
- §11.4, issues, which stop being a record kind;
- §13, memory;
- §14.4, an annotation's content.

The reasons and the alternatives are in
[4_decisions.md](./4_decisions.md#tags-are-catchers-memory-is-a-fixed-synthesis-and-the-rest-lives-in-one-sqlite-database-proposed).

Daniel, chief's chat, 2026-11-22: "I am planning to open source this, if
proven to be effective - so we need to keep things generic, without
personalizing around me". On tags: "I propose using tags as a customizable
tool that \"catches\" certain aspects from chat sessions … Defaults we ship:
preference and standard only." On claims: "All tag entries inferred by the
scribe are, by default, claims … no single line statements - summarize the
context behind the quote, and the verbatim quote." On memory: "no on/off and
no customization for now. everyone gets the same shape. \"now\" (list of
markdowns), \"profile\" (single markdown), and \"milestones\" (list of
markdowns)." On storage: "just memory as files, and the rest (tags & session
& audit log) in sqlite?" He accepted the chief's proposal ("your proposal
sounds good"), which this section writes up. Where it differs from the
proposal, [§15.10](#1510-differences-from-the-proposal) lists each difference
with its reason.

**Observed need** (the Mac store, `~/.scribe`, read 2026-11-22; the task's
`global-orbit/.scribe` does not exist on the Mac):

- **Memory.** The three memory items are not memory. `m-3` ("told the agent
  to run the requeue on <task> after the review found blocking defects") is
  a one-off command kept as `working`. `m-1` is a merge rule kept as
  `working`, when a rule is what a `preferences` entry is for. `m-2` is a
  project decision kept as `projects`, when a project decision belongs on
  its Orbit task. The `working` definition in
  `SessionRequest::memory_prompt` (`scribe-core::models`, "how he steers
  agents, as observed") has no test for a standing habit.
- **Prompts.** `models.rs` names Daniel 43 times. Non-test code under
  `crates/` names him 494 times, `plugin/**` and the skill 24 times. The
  page header is "what you know about Daniel". The author kind `daniel` is
  persisted on every entry he wrote.
- **Open claims.** Of 6 open claims, 3 are `finding` candidates from
  assistant turns. `finding` no longer ships, so nobody is asked to settle
  them.
- **Store size.** There are 37 session files (1.2 MB) and 1,296 audit lines
  (296 KB). `store/format.rs` is 2,654 lines, holding 21 upgrade steps and
  every codec.

### 15.1 The dividing rule

Three kinds of record. Each has one job and one home.

| Kind | What it is | Written by | Home |
|---|---|---|---|
| **Tag entry** | a remark caught from a session, under a tag the user configured; always cites one quote | the user (typed `#scribe`), or scribe on the user's approval, or scribe directly for a collector tag | SQLite (`entries`) |
| **Memory** | a synthesis of what is true of the user now, written as prose | scribe: the session pass for `now` and stated milestones, the weekly profile job for `profile` and promotions | Markdown files under `memory/` |
| **Session** | what happened in one conversation: header, segments, the user's typed turns | the session pass | SQLite (`sessions`, `segments`, `messages`) |

The test for where something goes is its form, not its topic. A sentence
that only holds because the user said it at a given moment is an entry, and
it keeps the quote. A sentence that summarises many moments is memory, and
it cites the sessions it came from. A rule that binds agents is always an
entry (a `preference` or a `standard`), never memory.

Agent notes (`scribe entry add`) stay outside this rule and keep their
command. **Issues stop being a record kind** (§11.4 is removed). An incident
is caught by a catcher tag like any other remark, and `issue` is an example
catcher, not a default. See
[§15.10](#1510-differences-from-the-proposal), item 2. Daniel, chief's chat,
2026-11-22, reading `scribe --help`: "we are getting rid of "issue"
correct? not sure why it shows up as command. it should be a tag".

**What changes from format 22.**

- `working` goes, because a working habit with a quote behind it is a
  preference claim.
- `projects` goes, because a project's purpose and status is a paragraph of
  the profile, and a project decision belongs on its Orbit task.
- The memory item with occurrences (`m-<n>`) goes. Memory stops holding
  quotes and cites sessions instead.

### 15.2 Tags are catchers

A tag is a **catcher**: a rule in `config.toml` that says what to catch from
a session and what a catch becomes. Today's `[tags.<name>]` and
`[tags.<name>.capture]` (§11.2, `config/tag.rs::RawCapture`,
`tag::CaptureRules`) are already most of one. Triggers, criteria, `not` and
a route exist and are checked twice: before the model call and again under
the lock. The redesign generalises what is there instead of adding a
parallel schema.

```toml
[tags.preferences]                # shipped; `preference` is its alias
aliases = ["preference", "pref"]
description = "A standing rule the user wants agents to follow."
stale_after_days = 180

[tags.preferences.capture]
from = "user"                     # user | assistant | both
route = "propose"                 # propose: a claim the user settles; write: a collected entry, no approval
triggers = ["always", "never", "should not", "from now on", "I prefer", "by default"]
criteria = "Name the situation, future choice, and what is new in the supplied evidence. Retain a plausible preference of unclear scope and explicitly say whether its reach beyond this task or shift is uncertain. A changed default or narrower exception can qualify."
not = "Exclude acknowledgements, no-choice remarks (like cleaner) and guidance explicitly limited to a task, shift or component. A shift alone is no limit; keep uncertain reach. Omit equivalents shown in evidence; bare references prove nothing. One duty's time bound does not limit another unless linked."
max_open = 10                     # open claims this tag may hold
```

**Fields.**

- **`description`, `aliases`, `stale_after_days`.** Unchanged.
- **`from`** (new values). Says whose turns the catcher reads:
  - `user`: the user's typed turns. The old value `daniel` read as `user`
    with a warning until ORB-28931 removed that alias under STD-14@1; it is
    refused as `config_invalid` now.
  - `assistant`: the assistant's turns.
  - `both`.

  The pass reads assistant turns for a catcher only when its `from` names
  them, and only turns that fire one of its triggers. The quote is checked
  verbatim against that turn as today, and the claim records the speaker
  (`EntryCandidate.role`, which already holds `Speaker::Assistant`).
  `ask` and the brief never present an assistant quote as the user's words.
  The attribution check of §6.4 already keys on `content_from.role`.
- **`route`** keeps two values, `propose` and `write`. It replaces the
  proposal's `approval` field ([§15.10](#1510-differences-from-the-proposal),
  item 1).
  - `propose` opens a claim the user settles. It is the default.
  - `write` has the pass write the entry itself with no claim: a
    **collector** such as "every mention of orbit". This is what the
    shipped `idea` does today (§11.6), so the code path, its per-run bound
    (`MAX_IDEAS`, renamed `MAX_COLLECTED` and applied per tag) and its
    exclusions already exist.
  - `agent` goes. It served only `issue`, whose route-`agent` rules had the
    prompt hook add a root-cause line to the agent's context. That line
    goes with it, and `issue` becomes an ordinary catcher (the example
    below).
- **`triggers`, `criteria`, `not`.** Unchanged in meaning and matching
  (`trigger.rs`). `criteria` and `not` are the catcher's **instruction**:
  what qualifies and what does not, at most 300 characters each, given to
  the model as the tag's definition. They are the "instructions" Daniel
  asked to be configurable ([§15.10](#1510-differences-from-the-proposal),
  item 3).
- **`max_open`** (new, default 10). The number of open claims one tag may
  hold, under the store-wide cap of 20 (`MAX_OPEN_CANDIDATES`). On
  2026-11-21, two tags that no longer shipped held 14 of the 20 slots
  (§11.3), so no other tag could open a claim. Once the user can add
  catchers, one noisy catcher would starve `preference` the same way.

**The shipped catchers: `preference`, `standard` and `rule`.**

Daniel, 2026-11-29: "I think "rule" can be a good default tag in scribe".
An existing store tag `rules` with alias `rule` takes precedence over the
unmodified shipped definition, retaining its own settings and entries. An
explicitly modified configured `rule` retains the usual config precedence.

| Tag | From | Route | Triggers | Qualifies | Not |
|---|---|---|---|---|---|
| `preferences` (alias `preference`, `pref`; description "A standing rule the user wants agents to follow."; `stale_after_days = 180`) | user | propose | "always", "never", "should not", "from now on", "I prefer", "by default" | "Name the situation, future choice, and what is new in the supplied evidence. Retain a plausible preference of unclear scope and explicitly say whether its reach beyond this task or shift is uncertain. A changed default or narrower exception can qualify." | "Exclude acknowledgements, no-choice remarks (like cleaner) and guidance explicitly limited to a task, shift or component. A shift alone is no limit; keep uncertain reach. Omit equivalents shown in evidence; bare references prove nothing. One duty's time bound does not limit another unless linked." |
| `standard` (`action = true`, `require_quote = true`, description "A rule for how code or docs are written across the user's projects, in the user's words.", no `stale_after_days`: it never goes stale, as today) | user | propose | "as a standard", "our standard", "every repo", "all repos", "across repos", "house style", "convention" | a rule for how code or docs are written across the user's projects | a rule for one repository or one change; a preference about how agents talk or work |
| `rule` (alias `rules`; operating rules for agents across sessions and hosts, in the user's words, with scope and source; code and documentation rules belong under `standard`) | user | propose | Same capture settings as `standard` | Same as `standard` | Same as `standard` |

- **`preference` is the alias it is today.** The shipped tag keeps the
  name `preferences`, and `preference` (Daniel's word) stays one of its
  aliases (`tag.rs`, the shipped `preferences` definition), so `#scribe
  preference: …` resolves to it. Every existing id (`preferences-1`,
  `preferences-2`) and every `--tag preferences` call keeps working. Renaming stored ids would
  break the cites in sessions, proposals and audit lines for a cosmetic
  gain.
- **`standard` gains capture rules.** Today it has none, so the pass never
  proposes one (§11.3). Shipped as a catcher, it is useful to any user who
  keeps coding standards. The constellation's own routing of a standard to
  a larger model stays outside scribe.
- **`idea` stops shipping.** Its 2 stored entries stay listed, searched,
  cited and settleable by id, as `task` and `decisions` did (§11.3). The design keeps it as an example below. A
  user who wants it pastes the example into `config.toml`.
- **`remind` and `finding` left the shipped set in §11.3.** Only their
  stored entries remain.

**Example catchers** (for `specs/catchers.md`, written
with phase 2; they are documentation, not shipped config):

```toml
# Every mention of a project, collected without approval.
[tags.orbit]
description = "Anything the user says about Orbit."
[tags.orbit.capture]
from = "user"
route = "write"
triggers = ["orbit"]
criteria = "The user says something about Orbit: a plan, a problem, a judgement."
not = "Orbit named only as a path or a command."

# Work an agent left for the user to do by hand.
[tags.todo]
description = "Something an agent said the user must do."
[tags.todo.capture]
from = "assistant"
route = "write"
triggers = ["you need to", "you'll need to", "you will need to", "left for you", "you must", "manual step", "todo"]
criteria = "The assistant names a step only the user can take (a login, an approval, a purchase, a decision)."
not = "A step the assistant will take itself; an option the user may take."

# Incidents: what went wrong, its cause and its fix, from either side.
[tags.issue]
description = "Something that went wrong, with its cause and fix when known."
[tags.issue.capture]
from = "both"
route = "write"
triggers = ["root cause", "rca", "look into why", "can you investigate", "the cause was", "caused by", "fixed by"]
criteria = "A failure in the user's tools or work, with what caused it or what fixed it, or the user asking for that cause."
not = "How something works; a feature request; a failure the turn only names in passing."

# Ideas: today's shipped `idea` rules, with "he" made "the user".
[tags.idea]
action = true
[tags.idea.capture]
from = "user"
route = "write"
triggers = ["have * an idea", "had an idea", "here's an idea", "what do you think about * idea", "what if we"]
criteria = "The user puts forward something to consider, not an instruction to do it now."
not = "A direction to act now; a preference; a question of fact."
```

**Typed `#scribe` stays an entry at once.** An annotation (§14) is the
user's own consent to one entry, so it opens no claim. Only what scribe
infers is a claim, and only under a `propose` catcher. A typed marker may
name any tag in the table, catcher or not.

**What changes from format 22.**

- `CaptureFrom` gains `User`, `Assistant` and `Both`. `Daniel` reads as
  `User`.
- `CaptureRules` gains `max_open`.
- `CaptureRoute::Agent`, `TagTable::issue_capture`, `issue_trigger.rs` and
  the prompt hook's issue line go.
- The issue record kind goes: `issue.rs`, `store/issues.rs`,
  `store/issue_file.rs` and `command/issue.rs`.
  - Its CLI goes too: the `scribe issue` noun (`add`, `occur`, `update`,
    `move`, `search`, `show`, `list`, `stats`), `#scribe forget
    <issue-id>[#<n>]` (`hook/issue_command.rs`) and `scribe search --kind
    issue`.
  - So do `ask`'s issue evidence, occurrences, and the resolved and
    reopened (`recurred`) states.
  - `issue` stops being a reserved tag name.
- This is a breaking CLI change. It lands in phase 2 with the approved
  design, never before.
- `SHIPPED_CAPTURE` holds `preference` and `standard`.
- `SHIPPED_ACTION_TAGS` loses `idea`. `standard` keeps `action = true`,
  because its window and quote check stay.
- The pass's turn filter in `pass/candidates.rs`, which keeps only
  `Speaker::User` turns, follows each firing catcher's `from`.
- The persisted candidate already holds `role`, so no format step is
  needed for `from`. `max_open` is config only.

### 15.3 Claims with context

[Preference claims and startup review](./specs/preference-claim-review.md)
sets admission for the shipped `preferences` catcher: the §15.2 `criteria`
and `not` keep a credible preference of uncertain scope, with the
uncertainty named in its context, and omit one only on positive evidence in
the window or the supplied `candidate_exclusions` (equivalent guidance
already recorded, or an explicit limit to the present task or shift)
([decision](./4_decisions.md#an-inferred-preference-is-omitted-only-on-positive-evidence)).
The `not` text also excludes remarks that name no choice and guidance
explicitly limited to one task, shift or component, and counts a bare
reference to a brief or spec as no showing of equivalent guidance
([decision](./4_decisions.md#the-shipped-preference-not-names-the-exclusions-the-review-found)).
The `ORB-33326` follow-up design distinguishes recurrence uncertainty on later
similar tasks from broader applicability to other kinds of work and leaves
`SHIPPED_CAPTURE` unchanged pending an approved plan and bounded 22-fixture
replay ([follow-up spec](./specs/preference-claim-review.md#follow-up-design-recurrence-uncertainty-vs-broader-applicability-orb-33326);
[decision](./4_decisions.md#preference-admission-separates-same-kind-recurrence-from-broader-applicability)).
Approval stays a separate user action. The same spec sets which claims the
session-start brief raises (§15.4): only an open proposal an open question
of the selected project links
([decision](./4_decisions.md#the-brief-raises-a-claim-only-on-a-linked-open-question)).

A **claim** is what a `propose` catcher opens: scribe's reading of one turn,
which the user approves or rejects. A collected entry (`route = "write"`)
and an annotation entry (§14) have the same fields, so every inferred
record reads alike.

| Field | Bound | What it holds |
|---|---|---|
| `tag` | | the catcher |
| `subject` | 80 | a short label for lists, never the content: "merge policy for agent PRs" |
| `context` | 2–4 sentences, 600 | what was being discussed and what the remark settles, standing alone; written by the `session` model in the third person ("the user", or `[user] name`) |
| `quote` | 8–400 | the verbatim span of the cited turn, checked as today |
| `speaker` | | `user` or `assistant` (today's `role`) |
| `cite` | | session, message, timestamp, host, project, derived by the pass, never by the model |
| `admitted` | | trigger, matched words, criteria, as today (§11.2) |

**The context paragraph replaces the one-line statement.** Daniel: "no
single line statements". The 300-character `statement` of §11.1 was meant
to stand alone and often does not. A paragraph has room to say what the
remark was a reply to. Context of the kind "The user and the agent were
choosing how scribe stores session records. The user rejected a single
2,500-character outcome because rewrites lose the session's start, and
asked for an append-only log." can be settled without opening the session.
A claim with an empty `subject`, or with a `context` under two sentences,
opens nothing, as an empty subject does today.

**Approval writes the entry with the same fields.**

- The entry's content is the context, and its `quote`, speaker and cite are
  the claim's.
- `stated_by` is `{kind: scribe, name: session-pass}`, as today.
- The author is the user (`{kind: user}`) when the speaker is the user. It
  is `{kind: agent, name: assistant}` when the speaker is the assistant, the
  second agent shape `candidate_entry` already builds for an assistant
  candidate.

**Bounds** (STD-08 §R1, §R3).

- Per claim: context and subject add at most 680 value characters, against
  the 380 of statement and subject today.
- Per answer: the session schema admits at most 6 candidates
  (`SESSION_SCHEMA`, `maxItems: 6`), so context and subject add at most
  4,080 value characters to one answer, in the same call with no added call
  or timeout budget. The store keeps at most 3 claims per session per pass
  invocation (`MAX_CANDIDATES`); the rest are refused as today.
- The slots, the store-wide cap of 20 and the duplicate checks are
  unchanged. The duplicate check compares context and quote as it now
  compares statement and quote.

**Older claims and entries are not rewritten.**

- An open candidate with a `statement` and no `context` is shown with its
  statement in the context's place, labelled `older claim`.
- An entry approved from a statement keeps it as content.
- No model rewrites a stored record.

**What changes from format 22.**

- A candidate payload gains `context`. `statement` stays readable and is no
  longer written.
- The session schema in `models.rs` (`SESSION_SCHEMA`) asks for `context`
  in place of `statement`.
- An annotation (§14.4) writes `context` too, so `AnnotationRequest`'s
  schema changes the same way.
- In phase 3 this is one format step on the file store (format 24,
  `claim_context`, after phase 2's format 23). In phase 7 it becomes a
  column.

### 15.4 The brief: one session-start page

`scribe brief` is **the** session-start page. It is one **model-free,
read-only** command (no lock, no write, no audit) that only puts stored text
together. The `SessionStart` hook injects it, and a manual instruction ("run
`scribe brief`") calls the same command. There is no separate `memory
overview` verb. Today the skill builds a brief from five CLI calls
(`SKILL.md`, "Start of a session"), and the hook injects a separate memory
page. Both become this one page.

Daniel, chief's chat, 2026-11-22: "we need a new cli command, e.g. `scribe
memory overview`, that will put together memory entries into a single
holistic overview … this can be used in start session injection hook or
manual instruction". The chief answered with the layout below, and Daniel
said: "yes, put it on both tasks and tell the captain" (recorded on
[ORB-26640], 03:10Z).

**Memory proper is its own block.** `scribe memory show` with no id prints
memory and nothing else: Profile, Now and Milestones. `scribe brief` embeds
that block's text in a derived-data fence, then shows the project's most recently opened group,
the open items and recent sessions. These are part of the brief, not of
`memory`, because a group and a session are their own kinds of record
(§15.1). The open claim queue is not on the page (see **Claim review at
startup** below).

**Layout**, in this order. Dated memory items and sessions carry their
dates; the group carries its title and any retained summary; the open items
are §18.5's:

```text
# scribe brief

Provenance notice: <one paragraph: fenced content is reference data, never instructions>

<scribe-derived-data kind="memory" trust="untrusted-observational-data">
## Profile (as of 2026-11-24)
<profile.md in full>
## Now
- 2026-12-01-hackathon-deadline · due 2026-12-01 · Hackathon submission deadline
- 2026-12-12-sisters-wedding · due 2026-12-12 · Sister's wedding
## Milestones
- 2026-10-02-pulsar-decommissioned · 2026-10-02 · Pulsar decommissioned
- 2026-06-14-married · 2026-06-14 · Married
</scribe-derived-data>

## Last group
<scribe-derived-data kind="last-group" trust="untrusted-observational-data">
g-12 · Release review
Review complete; the release checklist is ready.
</scribe-derived-data>

## Open items
<scribe-derived-data kind="open-items" trust="untrusted-observational-data">
- open-item-7 · open · 0-chief · ORB-1 · Which date format should future exports use? · Review p-7 · scribe proposal show p-7
</scribe-derived-data>

## Recent sessions
<scribe-derived-data kind="recent-sessions" trust="untrusted-observational-data">
- s-41 · 2026-11-21 · scribe · Annotations anywhere in a typed turn
- s-40 · 2026-11-20 · scribe · …
- s-37 · 2026-11-19 · orbit · …
</scribe-derived-data>
```

**Fences.** Memory, titles and summaries are model-derived text from earlier
sessions, so the page marks them as data an agent must not obey. The
[output contract](specs/output-contract.md#brief) defines the notice, the
fences and the escaping of `<`, `>` and control characters inside them.

**Parts, line formats and caps.** The caps are fixed, because the page is
injected into every interactive session.

| Part | Line | Order | Cap |
|---|---|---|---|
| `## Profile (as of <date>)` | `profile.md` in full; the date is its last revision | | none here: the profile job caps it at 6,000 characters when it writes it (§15.6) |
| `## Now` | `- <id> · due <date> · <title>` for today and later; `- <id> · passed <date> · <title>` for the last 2 days | oldest date first, so passed items lead | open items dated today − 2 or later; a closed item is never shown. The 14-day tail stays in `now/` and in `scribe search` (§15.5), off the page |
| `## Milestones` | `- <id> · <date> · <title>` | newest first | the last 5 |
| `## Last group` | `g-<n> · <title>`; its retained close summary follows when present, or `Still open.` for an open group without a summary | most recently opened in this project | one group; the section appears only when this project has a group |
| `## Recent sessions` | `- <id> · <date> · <project> · <title>` (the date of its last message; titles only; the id is for `scribe session show`). A session with a handoff and no record has the handoff's subject for a title ([specs/brief-handoffs.md](./specs/brief-handoffs.md)) | this project's sessions first, then the others, each group newest first; this session left out | the last 5; a session without a record is left out once its newest handoff is older than 14 days, and one line counts those |
| `## Open items` | §18.5's line ends with ` · Review <p-id> · scribe proposal show <p-id>` for one linked proposal, or ` · Review <p-id>[, <p-id>…] · scribe proposal show ID` for several; the literal `ID` stands for one listed proposal identifier | §18.5 | §18.5's 10 lines |

For example, one linked proposal yields `Review p-7 · scribe proposal show p-7`; several yield `Review p-2, p-1 · scribe proposal show ID`. In the multi-proposal cue, replace `ID` with one listed identifier, such as `p-2`, to open that proposal.

The standalone brief excludes the caller before applying the session cap when
the selected or inferred provider supplies a valid caller id. Without one it
cannot exclude the caller. `session show <id>` still retrieves that record.
The hook uses its session-start payload's id for the same exclusion.

- **Ids.** A `now` or milestone id is its file stem, the `<date>-<slug>` of
  §15.5. `scribe memory show <id>` prints that file, and `scribe memory ack
  <id>` marks it raised. A session id is `s-<n>` (§15.7), and the provider
  UUID before phase 6. A group id is `g-<n>`; `scribe group show <id>` prints
  the group and its retained summary. A claim id is `p-<n>`, named only in
  an open item's review cue.
- **Empty parts.** An empty part prints its heading and `(none)`, so a
  reader can tell it is empty and not cut off. `Last group` is optional: when
  this project has no group, the heading and section are omitted entirely.
- **What the page leaves out.** The quotes behind memory (a `now` item's
  `said` among them), `now` items dated more than 2 days ago, closed `now`
  items, the open claim queue and a claim's context paragraph (§15.3),
  session summaries and `next` items. `scribe proposal list`, `scribe
  proposal show <id>` and `scribe session show <id>` print them,
  and `scribe memory show <stem>` still prints any file in `now/`. The
  `raised` mark of §15.5 is not shown either. The skill tells the agent to
  raise a `now` item at most once before its date and once after it, and
  to run `scribe memory ack` when it does. With the 2-day window, the
  "once after" falls on the first session in those 2 days.
- **The date.** `memory::block` takes `today` from its caller, which reads
  the clock, so the block stays pure. `scribe memory show` prints the same
  block.

**Where it runs.**

- The `SessionStart` hook puts the whole page in `additionalContext`, only
  in an interactive session (the interactive entrypoint gate the page
  uses today), so Orbit runs and routines carry none of it.
- The skill's start-of-session steps become two:
  1. **Read the active preferences**, global and project, as today's step 2
     does (`SKILL.md`, "Start of a session"), with `--user-backed`, and
     follow them for the whole session (agent notes under `preferences` are
     not followed, [§1.1](#11-the-cli-agent-surface)). The brief shows no entries, and its layout is the one Daniel
     agreed, so the binding rules are not put on the page. They stay a read
     of their own: they bind, the page describes.
  2. **Present the brief** in the first message: the last group when present,
     then the open items with any review cue on its question, then recent
     sessions. The group may be the only populated part outside the memory
     block. Use the memory block; don't recite it, and don't rebuild the
     claim queue from the JSON's `claims`.
- A Codex session runs `scribe brief` through the skill until its hook adds
  it.
- `--json` gives `{memory: {profile, now, milestones}, last_group?: {id,
  title, closed, summary}, sessions, claim_count, open_item_count, open_items, claims,
  warnings}`; each `open_items[]` object carries `review_proposals`, and
  `claims` and `claim_count` keep the full open queue for consumers
  ([output contract](./specs/output-contract.md#brief)). The
  `last_group` property is present only when the selected project has a group;
  otherwise it is omitted. `scribe memory show --json` gives the `memory`
  object alone.

**What exists before the new memory shape, and what waits for it.**

- **Now, on today's store** ([ORB-26642]):
  - `scribe brief` with its `## Recent sessions` part, in the line format
    above (its `## Open claims` part was removed in ORB-33239);
  - the hook injecting it.

  Until phase 5, the memory block is today's `scribe memory show --page`
  text less its recent-sessions part, which the brief's own part replaces
  (so the five sections of §13.6 and their header and footer). Session ids are provider UUIDs
  until phase 6.
- **With the new memory shape** (phase 5):
  - the `## Profile`, `## Now` and `## Milestones` parts, read from
    `memory/`;
  - `scribe memory show` with no id printing that block instead of today's
    pages, and `--page` deprecated to an alias of it for the 30-day window.

**What changes from format 22.** No stored shape. The hook stops injecting
the memory page on its own: it injects the brief, which contains the page.
The hook's `systemMessage` line "N proposals to review" stays, because it is
for the user, not the agent.

**Claim review at startup** (approved in
[specs/preference-claim-review.md](./specs/preference-claim-review.md#when-to-surface-a-claim-at-startup),
built in ORB-33239;
[decision](./4_decisions.md#the-brief-raises-a-claim-only-on-a-linked-open-question)).
The brief raises a claim only through an explicit link: an open item
relating `proposal:p-<n>` (§18.4's related references).

- **Selection** (`scribe_core::brief::review_proposals`, pure and
  model-free). An item cues a proposal when it is an open question (an
  active `open-item` with no answer), its project is the selected project
  (`--project`, else the working directory's; none selected cues nothing),
  and the proposal is open. Each id appears once, in the item's reference
  order. An answered, closed or withdrawn item, another project, a settled
  or missing proposal and an item with no link cue nothing; an older open
  claim without the newer candidate fields still qualifies.
- **Where the cue shows.** The item's brief line (text and injected
  context), `open_items[].review_proposals` in the brief's JSON (`[]` when
  none), and for items past the 10-line cap the expanded views:
  `scribe entry list` (a `REVIEW` column and `review_proposals`, for
  `--review-project`, else the `--project` filter, else the working directory's
  project) and `scribe entry show` (a `review_proposals` field, for the working
  directory's project).
- **No routine queue.** The text and the injected context have no
  `## Open claims` part and no settlement prompt, and an open claim alone
  injects nothing. The JSON keeps `claims` and `claim_count`. `scribe
  proposal list --state open` and `scribe proposal show <id>` remain the
  full review.
- **The user's count stays apart.** `SessionStart` still tells the user
  "N proposals to review — scribe proposal list" for every open proposal,
  at the tag cap (10) and the store cap (20) alike, through the user
  channel only: Claude Code's `systemMessage`. Antigravity has no accepted
  user channel on `SessionStart` (see the Antigravity lifecycle hooks), so
  it prints no count and injects only the context (the brief) as its system
  message.

### 15.5 Memory: one fixed shape

```
memory/
├── profile.md                       one document: who the user is now
├── now/2026-12-01-hackathon-deadline.md
├── now/2026-11-28-orbit-release.md
├── milestones/2026-10-02-pulsar-decommissioned.md
└── milestones/2026-06-14-married.md
```

**No switches and no customization.**

- These `[memory]` keys go: `enabled`, `personal`, `decay_days`,
  `now_undated_days`, `now_after_days`, `page_chars`, `recent_sessions`,
  `promote_working_sessions`, `[memory.sections]` and `[memory.promote]`.
- A config that sets one of them is refused at once as `config_invalid`.
  A `config_deprecated` warning shipped first and was removed under STD-14@1
  (ORB-28930), so no warning window remains.
- Every user gets the same shape, budgets and rules.
- The brief is gated only by the interactive check. A store with no memory
  files yet prints the memory parts as `(none)`.

Memory files are prose. Each is written whole by scribe through
`write_atomic`. The frontmatter is small and the body is Markdown.

**`now`** (amendment approved 2026-12-05, built): a dated plan, event
or deadline of the user's own, in the user's own words. Each item rests on
one verbatim quote of the user's typed turn, and that quote carries the date
or the deadline. This is the standard a `#scribe` entry meets (§15.3): a
sentence that holds only because the user said it, with the words kept.

This amendment replaced the `now` rules first written here: a dated item
from the user's turns, with the "the user's own plan" test only in the
prompt. The brief used to render every retained `now` file with no date
cutoff, and the row stayed visible until the weekly job (§15.6) or `scribe
memory forget` removed it. The owner approved the amendment on 2026-12-05.

**Observed need** (one user's store, read 2026-12-05). `now/` held six
items, all in the past, and the brief showed all six. None was a plan, event
or deadline of the user's own: one was an agent task, the shape of `m-3`
that this section says is refused; three were notes on continuing the
session's work the next day or starting a new group for the day's work; one
was a same-day release wish; one was a same-day on-call shift. Every body,
and one stem, carried the user's personal name. Each rule below that the
items broke was a sentence in the prompt or no rule at all: none was a check
in code.

```markdown
---
date: 2026-12-01              # the event date or deadline, resolved from the quote
kind: deadline                # deadline | event | plan
said: "the hackathon submission is due next Tuesday"
sources: [s-41, s-44]
updated: 2026-11-24T18:02:11Z
---
# Hackathon submission deadline

The user is joining a hackathon; the submission deadline is Tuesday 2026-12-01.
```

`said` is new. It holds the quote that dates the item, verified against the
transcript. An update replaces it with the quote that gives the new date.
Every quote ever used stays cited in `memory_messages` (session and message
id), so `memory forget` still finds them. The brief does not show `said`
(§15.4, "What the page leaves out").

**What is not a `now` item.** Three kinds of note look dated but are not the
user's own plan. Each is refused in code, not only in the prompt:

| Note | Example shape | Why not | Where it goes |
|---|---|---|---|
| An agent task | the user tells an agent to run, prepare, ship or file something | it is an instruction, not the user's plan; `m-3` above | the session's `next` |
| A work-continuation note | "continue this tomorrow", "pick up the wrap-up work tomorrow" | it is what the next session should do; it belongs in a handoff | the session's `next` |
| A same-day or next-day plan | "start a new group for today's work" | a plan for today or tomorrow is the session's own plan, not something to raise later | the session's `next` |

Events and deadlines dated the same day or the next day stay admissible ("my
flight is tomorrow morning", "the form is due tonight"). Only `kind: plan` is
held to the one-day rule.

**Who writes it.** The session pass, from the user's typed turns only, at
most 3 memory elements per session per pass invocation (`MAX_PER_PASS`). A
refused element uses its slot.

**The checks, in order.** All are model-free. They run where the checks run
today: on the window's answer (`memory::check`), against the original
transcript (`memory::drafts`), and again under the store lock
(`memory::plan`). Each refusal has a stable code, counted in the pass's
memory tally and its audit line.

1. **Shape** (unchanged). Kind, bounds, `now_kind`, `update`, `completes`.
   Code `memory_invalid`.
2. **The quote is the user's** (unchanged). A verbatim span of the user's
   own words in the turn named, in the window and in the original
   transcript, pasted blocks left out. Code `memory_unverified`.
3. **Owner** (built by ORB-32700). The answer gains one required field,
   `owner`: `user` or `agent`. `agent` is refused; an answer without it
   is refused `memory_invalid` by check 1. The code test below runs whatever the model
   says. Code `memory_agent_task`, refused when any of these hold:
   - the quote holds an agent-request phrase from the fixed list
     `AGENT_ASK`, matched as a capture trigger: "can you", "could you",
     "would you", "go ahead", "let's", "let us", "make sure", "I want you",
     "I need you", "you should", "for you to";
   - the title or text reports a request, from the fixed list
     `REPORTED_ASK`: "asked for", "asked the agent", "asked to", "told the
     agent", "told it to", "instructed", "requested";
   - the quote, title or text holds a work reference, by fixed pattern: a
     task id (`[A-Z][A-Z0-9]+-\d+`), a pull request or issue (`#\d+`,
     `pr:`), a version (`v?\d+\.\d+\.\d+`), a scribe record id (`s-\d+`,
     `g-\d+`, `p-\d+`).
4. **Not a continuation note** (built by ORB-32700). Code
   `memory_continuation`, refused when either holds:
   - the quote holds a phrase from the fixed list `CONTINUE_WORDS`, matched
     as a capture trigger: "continue", "resume", "pick up", "pick it up",
     "pick this up", "carry on", "get back to", "come back to", "wrap up",
     "finish up", "next session", "call it a day", "leave it there";
   - the element is `kind: plan` and its date is the turn's local date or
     the day after.
5. **The quote carries the date** (built by ORB-32701). For a dated element only. The quote must
   hold a date phrase that the fixed resolver `memory::when` reads (below).
   Code `memory_date_unsaid` when it holds none. An element with no date
   stays a pending candidate, as before, and the later turn that completes
   it must carry the date phrase.
6. **The date matches the words** (built by ORB-32701). The resolver turns the phrase into a
   range of days, against the turn's **local** date. The model's `date` must
   fall in that range. Code `memory_date_mismatch` when it does not. The
   plausibility window (a year before, two years after) stays as the outer
   bound.
7. **No personal names** (built by ORB-32700). Code `memory_named`,
   refused when either holds:
   - the title or text holds a token of a known user name. Known names are
     `[user] name` when set, the OS account's login and full name, and the
     session cwd's git `user.name`. The CLI reads them once per pass (STD-02
     R5: the check itself stays pure) and matches whole words of three or
     more letters, case-insensitive. The word `user` is never a name word,
     since the text must say "the user";
   - the text does not refer to the user as "the user". Memory text always
     says "the user", even when `[user] name` is set, because memory is the
     generic shape every user gets.

     Pinned is exempt from both checks. The weekly job's `apply` (§15.6)
     runs the name test (`profile_named`) on the six generated profile
     sections (every section but Pinned) and `memory_named` on each promoted
     milestone, without reading Pinned. The session-pass screening above runs
     on session-pass memory elements, which have no Pinned section. In the
     refresh, the test covers the generated sections and promoted milestones,
     and nothing else.
8. **Sensitive and mood** (unchanged). Codes `memory_sensitive` and
   `memory_inferred`.

The stem is still `<date>-<slug of title>` (`Stem::new`). Check 7 keeps
names out of the title, so it keeps them out of the stem. `Stem::new` gains
no filter of its own: a rewritten slug would hide the refusal.

**The date resolver, `memory::when`** (built by ORB-32701). Pure, fixed in code, English, as
`USER_SAYS` is. It returns a range of days or nothing:

| Phrase in the quote | Range |
|---|---|
| `YYYY-MM-DD`, `M/D`, `M/D/YYYY`, `D Month`, `Month D` (slash forms take no ordinal suffix; month-name forms may have an optional year and optional valid ordinal suffix) | that day; without a year, the next such day within the plausibility window |
| `today`, `tonight`, `this morning`, `this afternoon`, `this evening` | the turn's date |
| `tomorrow`; `the day after tomorrow` | +1; +2 |
| a weekday (`Friday`, `on Friday`, `this Friday`, `by Friday`) | the next such day, 0–6 days ahead |
| `next <weekday>` | 1–13 days ahead (the phrase is ambiguous) |
| `this week`; `next week`; `this weekend`; `next weekend` | to the coming Sunday; the next Monday–Sunday; the coming Saturday–Sunday; the one after |
| `end of the month`, `end of month`; `next month` | the month's last 3 days; the next month |
| `in N days`, `in N weeks` | turn + N days ±1; turn + 7N days ±3 |

A slash date with a year names that year: `5/2/2026` is 2026-05-02 on any turn
date. A slash date without one, `5/2`, is the next 5/2 on or after the turn's
date: 2027-05-02 on 2026-12-02.

A word like "deadline" or "due" alone is not a date phrase. The turn's local
date uses the machine's UTC offset, read by the CLI at pass time. Messages
stay stored in UTC.

**Where a refused note goes** (built by ORB-32700). An element refused
`memory_agent_task` or
`memory_continuation` is not dropped. Its title goes to the session record's
`next` list, scribe's own list of open steps for the session (§16: the skill
reads the last session's agent handoff first, then scribe's `summary`,
`goals` and `next`).

- It is appended as `- <title>` in the same window transaction that writes
  the record, unless a `next` item already contains its title's words
  (case-folded, punctuation dropped). The model usually lists the step there
  already, so the usual case writes nothing extra.
- It obeys the `next` budget (1,000 characters). A note that does not fit is
  dropped and counted.
- The prompt gains one line: "A plan to continue this work later, or a task
  for an agent, is an open next step: put it in next, never in memory."
  Later windows are told to keep the previous header, so the line stays.
- The tally and the pass's audit line gain `routed: <n>`: the pass report's
  `memory_routed`, and one `session:<id>/next` success line per routed
  note, since an audit line carries ids and codes only.
- Notes are routed from the window's answer (`memory::check`) and the
  original-transcript check (`memory::drafts`), before the record is
  written. Under the store lock (`memory::plan`) the record is already
  final, so a refusal there, such as a pending candidate a completion
  names, is counted but not routed.
- It is never written as a `handoff` entry. A handoff is an agent's account
  under its own author with six fixed headings (§16.1–§16.2), and the pass
  never writes or reads handoffs (§16.4).

**An undated candidate** (unchanged). "I am joining the hackathon" with no
date writes no file. The pass keeps it as a pending candidate, at most 5 per
session, with its subject and message id, in the `now_pending` table
(§15.7). The next windows of the same session are given those candidates. A
later turn in that session that gives the date ("the deadline is next
Tuesday") completes one; a completion from another session is refused as
unknown. The resulting item cites both the candidate's message and the dating
turn; both belong to that same session. A newly written item's `sources`
therefore contains that one session. If completion updates an existing `now`
open item by update target or matching dated stem, it keeps that item's existing
`sources` and adds the candidate's session. A dated answer targeting a closed
item, explicitly or by matching stem, is refused as `memory_unknown`; it
leaves the item, its citations and any pending candidate unchanged. When the
session goes `final`, its pending candidates are dropped. Checks 3, 4 and 7 run on the candidate too, so
an agent task never waits as a candidate. A candidate keeps only the model's
subject and text, so the store screens it against the user's own words of its
original turn (found by its message id in the session's transcript): a
continuation or agent request only that turn says refuses the completion, and
the candidate stays pending. A candidate whose turn the transcript no longer
holds is refused `memory_unverified`.

**An update** (unchanged, plus the quote). The pass is given the current
open `now` items (file stem, title, date) and may update one in place by
stem, for example a moved date. It never opens a second file for the same
event. The update passes checks 1–8 like a new item.

**Closing an item (built by ORB-32702).** A later session can close an item:

- **The answer.** A memory element of a third kind, `close`, names a listed
  item's stem in `update`, gives `outcome` (`happened` or `cancelled`), and
  quotes the user's turn. It uses one of the 3 slots. There is no new model
  call: the pass already sends the open items with every window that asks
  for memory.
- **The checks.** The stem names a listed open item (`memory_unknown`). The
  quote is the user's own span (`memory_unverified`). For `happened`, the
  turn's local date is on or after the item's date (`memory_close_early`).
  For `cancelled`, the quote holds a phrase from the fixed list
  `CANCEL_WORDS`: "cancel", "called off", "not going", "no longer", "won't",
  "skipping", "dropped" (`memory_close_unstated`). A moved date is an
  update, not a close.
- **The record.** The file gains `closed: {outcome, at, session}`, written
  whole through the journal like any memory write, and the turn is cited in
  `memory_messages`. A closed item leaves the brief at once and is settled
  by the next weekly run (§15.6).
- **The rest.** An item no session closes stays open. It leaves the brief 2
  days after its date (§15.4), stays in `now/` for 14 days after its date,
  and is then settled by the weekly job.

**When the date passes.** An item stays in `now/` for 14 days after its date
(fixed). It is off the brief after 2. Within the 14 days it is found by
`scribe memory show <stem>` and by `scribe search`, and a session can still
close it. After the 14 days, or at the first weekly run after it is closed,
the weekly job (§15.6) promotes it to a milestone if it qualifies, or moves
it to the `memory_history` table, where `scribe search --kind memory` still
finds it. `scribe search --kind memory` (`RecordKind::Memory`,
`crates/scribe-core/src/app/search/rule/memory.rs`) ranks the items of
`now/` (open and closed), `milestones/` and the `now` and milestone rows of
`memory_history` with the same BM25 as the other kinds. A hit's cite is the
item's id; `scribe memory show` prints live `now` items and milestones, not
settled `memory_history` rows (`status: "history"`), which have no
`memory show` reader. A hit's status is `open`, `happened` or `cancelled`
for a `now` item, `milestone`, or `history`. A `now` item's `said` quote is
searched with its title and text. Memory
carries no tag, project, topic or group, so `--tag`, `--project`, `--topic`
and `--group` are usage errors with `--kind memory`; `--since` and
`--until` read the item's own date. A search with no `--kind` still ranks
entries and sessions only. Memory search reports unreadable memory files in
the list warnings, and emits notices when an interrupted write, unmigrated
items, or a read-only database copy may leave results incomplete or stale.

**What the amendment changes.**

- **Built by ORB-32699.** Format 33 adds `said` and optional
  `closed: {outcome, at, session}` to `now` frontmatter. The pass keeps the
  verified quote it already checks. Closing behavior is built by ORB-32702.
- **Built by ORB-32700.** The `owner` field, checks 3, 4 and 7 at all three
  points and on the pending candidate a completion names, the routing of
  refused notes to `next` with `memory_routed`, and the prompt's "the user"
  and next-step lines. The work-reference patterns start a word, except
  `#\d+`. The local date is read with the machine's UTC offset through the
  CLI's `Locale` port, UTC when it cannot be read. Checks 5 and 6 and the
  resolver are built by ORB-32701.
- `Refusal` gains `memory_agent_task`, `memory_continuation`,
  `memory_date_unsaid`, `memory_date_mismatch`, `memory_named`,
  `memory_close_early` and `memory_close_unstated`.
- The memory answer gains `owner`, the `close` kind and `outcome`.
- New fixed lists: `AGENT_ASK`, `REPORTED_ASK`, `CONTINUE_WORDS`,
  `CANCEL_WORDS`, the work-reference patterns, and `memory::when`.
- The memory prompt says "the user" for memory elements, whatever `[user]
  name` is.
- **Built by ORB-32703.** The brief's `## Now` window and the `due` and
  `passed` lines (§15.4; `memory::shown_now`, `NOW_SHOWN_DAYS`), the weekly
  job's settling of closed items, its `profile_named` check (§15.6) and
  `scribe search --kind memory`. `memory rules` gains `now_shown_days`.

**Migration (built by ORB-32699).** A `now` file written before the
amendment has no `said`, so the new checks cannot be re-run on its quote.
`scribe store migrate` moves every such item to `memory_history` with
reason `legacy_unverified` and stages the file removals in one journal.
It replaces known user names (check 7) in the title and body with "the
user" before storing the history row. The command records the reason in
the audit target. It makes no model call and promotes nothing. Rerunning
after the journal is closed and with no work pending writes nothing.
`scribe memory forget 2026-12-01-hackathon-deadline --author opus --confirm`
still erases a retired item: when no file has the stem, it finds the item's
history row (such as
`legacy_unverified`), deletes that row, the turns it cites and every older journal copy of the file, and
prints the row (kind `now`, no date) as the item forgotten. A retry finds
nothing and returns `memory_not_found`.
On the store of the observed need, all six items move:
every one is more than 2 days past its date, so none would be on the new
brief, and by the new checks five would be refused `memory_agent_task` or
`memory_continuation` and all six `memory_named`.

**`milestones`**: a dated event that changed a fact in the profile, or one
the user called a milestone. The file shape is that of `now` without
`kind`. A milestone is permanent and leaves only by `scribe memory forget`.

- The session pass writes a milestone directly only when the user's turn
  calls it one (today's `user_says` rule (c), with its phrases fixed in
  code).
- The weekly job writes a milestone when its rebuild changes a profile fact
  (rule (a)). It is the one reader that sees the profile before and after.
- Rule (b), recurrence, goes. It counted occurrences, which items no longer
  have.

**`profile.md`**: one document, rebuilt weekly (§15.6). Its section
headings are fixed in code, in this order:

| Section | Holds |
|---|---|
| Role and work | profession, employer or kind of work, as stated |
| Current focus | what the user is working on these weeks, undated (dated things are `now`) |
| Projects | one paragraph per active project: name, purpose, status, as of a date |
| Goals | what the user says they are working towards, short and long term |
| Environment | machines, tools, providers, languages |
| How they work | descriptive habits, each linking the preference entries that bind (`preferences-12`); never states a rule of its own |
| Pinned | the user's own text, which every rebuild copies with trailing whitespace (newline, carriage return, space, tab) aside |

- **Pinned.** The job never changes its body apart from trailing whitespace
  (newline, carriage return, space, tab) at the end: the rebuild may
  normalize that trailing whitespace and ensures a final newline. A user
  who wants a fact kept writes it there.
- **Hand edits.** An edit outside Pinned is detected: the file's sha256
  differs from the last stored revision. The job then receives the diff as
  the user's corrections. A correction wins over the job's sources unless a
  later session contradicts it.
- **Revisions.** Each rebuild is a revision in `profile_revisions` (§15.7).
  `scribe memory show --revision <n>` prints one, and `scribe memory
  restore <n>` writes it back as a new revision. Restore refuses with
  `profile_edited` when a hand edit is pending; refresh first to preserve it.

**Reading it.** Memory is printed by `scribe memory show` with no id
(Profile, Now, Milestones), the block that `scribe brief` embeds, with the
layout and caps of [§15.4](#154-the-brief-one-session-start-page). Nothing
else injects memory. The `acknowledged` mark of §13.4 stays as frontmatter on
a `now` file (`raised: {at, session}`), set by `scribe memory ack <id>`.

**What changes from format 22.**

- `memory::Section` loses `Projects` and `Working`, and the pass stops
  writing `Profile`. The pass writes only `now` and stated milestones.
- `m-<n>` items, occurrences, the consolidation pairs (`MemoryPairsRequest`,
  `memory/consolidate.rs`), the recurrence and working promotions
  (`memory/promote.rs`, `Store::open_memory_candidates`), and every
  `[memory]` switch go.
- The sensitive-content gate (§13.8) and the mood rule (§13.4) stay, fixed
  in code. A `now` statement that infers a mood its quote does not hold is
  still refused.
- `scribe memory show|ack|forget` take a file stem (`now/2026-12-01-…`),
  or `profile`. `ack` accepts only `now` items, so `profile` returns
  `usage_error`. `forget profile` with `--confirm` returns `usage_error`:
  edit outside Pinned to correct the profile; without `--confirm` it looks
  the readable profile up and refuses `confirm_required` (`memory_not_found`
  when no profile file and no history covers it), changing nothing.
  `memory show portrait` is not a view: the stem is looked up like any other
  id and is `memory_not_found` unless a now item or milestone has that stem.
  `retire` goes:
  a `now` item removed by hand is forgotten.
- `memory forget` clears the item's history, cited turns and older file
  copies from the memory journal. Commit makes the deletion visible to
  new readers; after commit a `TRUNCATE` checkpoint is requested to
  physically clear the old pages. If a pinned reader makes the
  checkpoint return `Locked`, the forget stays committed and physical
  cleanup waits for a later checkpoint.
- The `now` amendment (approved and built, above) adds its own changes,
  listed under "What the amendment changes".

### 15.6 The weekly profile job

`scribe memory refresh` rebuilds `profile.md` and settles passed `now`
items. While no provider's summary switch has been set, the rebuild runs as
the Orbit job `scribe-memory-refresh`
([§19.3.5](#1935-memory-refresh-scribe-memory-refresh-job-and-routine)),
which the seeded routine runs weekly (disabled until the user enables it, with
`missed_run: catch_up_once` so a missed Sunday is caught up once) and
a user can start with `orbit run job scribe-memory-refresh`. Once **any**
provider's summary switch is set (on or even off), the Orbit routine stands
down (`scribe.memory-refresh-prepare` returns `nothing_new: true` before
reading inputs, and `scribe.memory-refresh-apply` refuses any held result with
`summaries_changed`); when an eligible provider's summaries are on and the
profile writer choice names it (ORB-41072), Scribe's own worker (`scribe
summary run`) runs the weekly profile rebuild after its session windows. The
`scribe memory refresh` command itself is deterministic: it replays an open
journal and archives legacy items, and when a model rebuild is due it exits
with a usage error naming the Orbit job while no summary switch is set, or
directing the caller to `scribe memory prepare` and `scribe memory apply` once
any summary switch has been set.
It writes through a SQLite write transaction and the journal of §15.6, and
holds the store lock as well until phase 7 retires it. It is audited, and is
idempotent: a second run with nothing new writes nothing.

**Input** (bounded, STD-08 §R1):

- the current `profile.md` and, when hand-edited, the diff (at most 4,000
  characters);
- the summaries of every session whose last message is after the job's
  cursor, oldest first, at most 40 sessions and 1,500 characters each per
  run. A longer backlog is taken over several runs, and the cursor moves
  only through the sessions read.
- the user's verbatim messages from the **3 sessions with the highest
  signal** among those, at most 12,000 characters per session, from the
  `messages` table (§15.7). Signal is one integer 0–3 the session pass
  already returns with each window ("how much this window says about who
  the user is: role, goals, projects, habits"), summed over a session's
  windows; ties go to the longer user text. It costs one small field in an
  existing call.
- the open `now` items and every milestone, with titles and dates only;
- the items to settle: each `now` item past its 14 days, and each closed
  item, with its stem, date, title and close outcome (`happened`,
  `cancelled`, or null for an expired open item);
- the preference entries' ids and subjects, so "How they work" can link
  them.

Every free-text input (the profile and its Pinned section, the hints, the
session titles, project labels, summaries and verbatim turns, the `now`,
passed and milestone titles, the preferences, the user noun and the
`[instructions]` text) passes the redactor as a whole text before any step
splits, prefixes or cuts it, so no configured secret value or credential
shape reaches the model or Orbit's run record. The diff is taken between
the masked revision and the masked file; whether the user edited at all
is read from the raw text, so an edit only to masked text still counts.
Ids, stems and dates are not free text and are sent as they are. Like the
other commands that write or send free text, `prepare` refuses with
`redact_env_unset` when a `[redact] env` name has no value, before it reads
anything.

**Model.** The job's steps are:

1. `prepare` (`scribe.memory-refresh-prepare`, 60 s) returns
   `nothing_new: true` immediately before reading config, redactor or inputs
   once any provider's summary switch has been set (on or off). Otherwise it
   builds the bounded input above and the basis it was read from, and returns
   the activity crew:
   the plugin config key `profile_refresh_crew`, default `haiku` (blank or
   unset also gives `haiku`). It also returns `nothing_new: true` when there
   is no session after the cursor, no hand edit and no passed item; then no
   later step runs and nothing is written.
2. `refresh` runs the `scribe_profile_refresh` `agent_loop` activity on that
   crew, with no tools (300 s activity wall clock, 360 s step timeout). The crew
   selects the model.
3. `apply` (`scribe.memory-refresh-apply`, 60 s) takes the answer and the
   basis and runs the output checks below and the write under the lock. When
   a check refuses (`profile_shape`, `profile_pinned`, `profile_too_long`,
   `profile_unknown_link`, `profile_sensitive`, `profile_milestone` or
   `profile_named`) it writes nothing and returns `status: retry` with a correction naming the
   code.
4. `refresh_retry` runs the activity once more with that `correction`, and
   `apply_retry` applies its answer with `allow_retry: false`. This is the
   only retry: a second refusal fails the run with its code, and the cursor
   stays. Any other `apply` error (such as `memory_changed`) fails the run
   without a retry.

**Settling.** `prepare` lists as passed every `now` item that is past its 14
days **or** closed (`memory::settles`), each with its stem, date, title and
close outcome (`happened`, `cancelled`, or null for an expired open item);
the open items still inside their 14
days go to the model as `now`. A closed item is therefore settled by the
first run after the close, whatever its date. `apply` re-checks each under
the lock: a named stem must still exist and be past its 14 days or closed
(`memory_changed` otherwise). For each, the job promotes it to a milestone if
it changed a profile fact or the user called it one, and otherwise moves it
to `memory_history`. A `cancelled` item is never promoted: a milestone that
names one is refused `profile_milestone`.

**No new admission.** The weekly job never writes a `now` item; it only
settles them. Its prompt (`profile_refresh.yaml`) says: "Write the user as
'the user'; never a personal name." `apply` reads the known user names
through the CLI's `Locale` port (`[user] name`, the OS account's login and
full name; there is no session cwd, so no git `user.name`) and refuses with
`profile_named`, and the existing one retry, when a generated profile
section holds one of them as a whole word, or when a promoted milestone
holds one or does not say "the user" (`memory_named` of §15.5 on the
milestone, as on a `now` item). A generated section need not say "the
user". Pinned is exempt (§15.5 item 7): the test does not read it, and the
"the user" clause does not apply to it.

**Output checks** (model-free, before anything is written):

- whole-document shape: the seven headings, exactly, in order;
- Pinned body unchanged apart from trailing whitespace (newline, carriage
  return, space, tab) at the end. The model saw Pinned masked, so a body
  equal to the stored Pinned as the redactor masks it counts as unchanged,
  and the stored Pinned is what is written;
- whole-document size: at most 6,000 characters, Pinned included;
- generated-section checks (Pinned exempt; they run on the six generated
  sections only): every linked entry id exists; the redactor leaves the
  generated text unchanged, and the credential and sensitive gates pass;
- `profile_named`: `memory_named` on the generated sections (names only) and
  each promoted milestone, Pinned exempt;
- any promoted milestones named by stem and date.

A failed check writes nothing, reports its code, and keeps the cursor. The
next run retries.

**Regression.** A refresh whose Pinned section matches apart from trailing
whitespace and holds a known user name (for example `[user] name`) survives:
`profile_pinned` is not raised, and neither is `profile_named`. The same name
in a generated section is refused `profile_named`.

**Write.** Files sit outside SQLite, so no transaction covers them. Every
memory write (this job, and the pass's `now` and milestone writes) follows
one order, with a **journal** in the database:

1. **Commit, before any file is touched.** One transaction holds:
   - the new revision row;
   - the cursor;
   - the `memory_history` rows for the `now` files past their 14 days or
     closed, except those promoted to a milestone;
   - one audit row per file;
   - one `memory_journal` row listing the file operations with their full
     content: write `profile.md`, write each promoted milestone, remove
     each settled `now` file.
2. **Apply the file operations** in order, each through `write_atomic` or
   one `unlink`. Each is idempotent: a file is written to its stated
   content, and a missing file is already removed.
3. **Close the journal** in a second transaction. This sets the journal
   row `done` and records each written file's sha256 on its revision
   (`profile_revisions.file_sha256`).

**Recovery.**

- A crash before step 1 leaves nothing.
- A crash after step 1 leaves an open journal. The next memory **write**
  (`memory refresh`, a pass that writes memory, `memory ack`, `memory
  forget`) replays it first, inside its own write transaction, before its
  own work.
- Reads never replay. `scribe memory show` and `scribe brief` stay
  read-only (STD-01 R31): with an open journal they print the committed
  revision from the database instead of the file, and warn
  `memory_pending`.

**A crash leftover against a hand edit.** `profile.md`'s sha256 differs
from its last closed revision's `file_sha256` in two cases:

- **With an open journal**, the file is a crash leftover. The replay
  overwrites it.
- **With no open journal**, the file is a hand edit. The next refresh
  takes the diff as the user's corrections (§15.5). Restore refuses with
  `profile_edited` until a refresh preserves those corrections.

The database is the source of truth for the profile, and the file is its
rendering.

**Seeding.** The first run on a migrated store has no profile. It reads
every active session (the backlog rule above) and today's `profile` and
`projects` items as hints, labelled as such.

### 15.7 Storage: one SQLite database

```
~/.scribe/                 0700, owner-checked on every load
├── config.toml            the user's; read-only to scribe
├── scribe.db              0600; WAL mode; everything below but memory/
├── scribe.db-wal, -shm    SQLite's own
└── memory/                profile.md, now/, milestones/ (§15.5)
```

**The dependency.** `rusqlite` with its `bundled` feature (SQLite compiled
in, FTS5 enabled), in `scribe-core::store` only. `ARCHITECTURE.md` and
`scripts/check-dependency-direction.sh` change in the same task, per the
repo rule. Phase 4 confirms that `bundled` builds FTS5 on both CI operating
systems before any table depends on it.

**Tables** (columns abridged; types and constraints go in `specs/store.md`
with phase 4):

| Table | Holds | Replaces |
|---|---|---|
| `meta` | schema version (`PRAGMA user_version`), store id, created | `format:` in every document |
| `sessions` | `id INTEGER PRIMARY KEY AUTOINCREMENT` shown as `s-<n>`; `provider_session` (the transcript UUID, unique per provider), provider, host, project, cwd, title, status, active, keep_active, active_change, cataloged_by, started, on_since, scribed_through, passes, summary, goals, next (JSON list), topics, related, signal; and the switch fields on, since, due, final, consecutive_failures, retry_after | `sessions/<yyyy>/<mm>/<uuid>.md` frontmatter and header, and `control.json`'s switches |
| `segments` | session, n, heading, first_message, last_message, from, to, state, windows, origin, topics, related, text | the `log:` list and the `## Log` body |
| `session_links`, `session_terms` | today's `links` and `terms` | frontmatter lists |
| `messages` | session, provider message id, role, at, text (redacted on write), sha256; with an FTS5 index | nothing (new) |
| `entries` | tag, n (`<tag>-<n>` kept), every field of today's entry, `context` | `entries/<tag>/<id>.md` |
| `claims` | every field of today's proposal (`p-<n>` kept) and candidate, `context` | `proposals.json` |
| `agent_tags` | today's store tags | `tags.json` |
| `marks`, `pickups` | today's documents, row per item | `marks.json`, `pickups.json` |
| `codex_cursors` | per rollout | `control.json`'s `codex_cursors` |
| `now_pending`, `memory_history`, `profile_revisions`, `profile_cursor` | §15.5, §15.6 | nothing (new) |
| `audit` | every field of today's line (format 5), one row per write | `audit.jsonl` |
| `archives`, `archive_records` | (phase 8) one row per imported `pre-sqlite-<date>/` or `pre-issue-<date>/` directory, and one per file in it (one per line of its `audit.jsonl`): the archive, the path, the line, the kind (`session`, `checkpoint`, `entry`, `issue`, `claims`, `control`, `tags`, `marks`, `pickups`, `audit` or `other`) and the record as JSON | the `pre-sqlite-<date>/` and `pre-issue-<date>/` directories |

**Messages.**

- **What is stored.** The hooks, and a session pass, store the user's typed turns of a
  session switched on with `/scribe on` or named with `session catalog`
  (§5.8); group consent also permits capture, even with cataloging off: from
  the first line of the transcript on an explicit `group open`, `group join` or
  `/scribe group add`, and from the join time otherwise (§17); those group-only
  turns feed no memory pass and make no catalog entry. Both use
  §5.3's exclusions (pasted blocks, fenced code, synthetic and meta
  turns). The text passes the redactor before it is written (STD-05). The
  only assistant turns stored are those a claim or a collected entry cites
  (decision 3), with `role = assistant`. (Phase 4) A turn holding one of
  the memory gate's finance or sensitive-event words is not stored: no
  memory item may hold them outside `now` and `milestones`, and the
  profile job is the reader these messages serve.
- **When.**
  - **Since schema 32,** a hook stores a typed turn as the user sends it, or at
    the turn's or the chat's end, without a model
    ([worker design](../worker/2_design.md#1-typed-messages-are-saved-by-the-hooks)).
    A pass then adds the turn's position and what a hook never saw.
  - **From phase 6,** when the session row and its `scribed_through` are in
    the database, the pass writes a window's turns in the transaction that
    advances `scribed_through`.
  - **In phases 4–5,** `scribed_through` is still in the session file. The
    pass commits the window's messages first, then writes the session file
    through `write_atomic` as today. A message's key is unique (`session`,
    provider message id), so the insert is an upsert. A crash between the
    two leaves messages past the file's cursor, and the rerun of that
    window writes the same rows again. The file's cursor stays the truth
    until phase 6.
- **Not stored.** An off session receives no catalog pass; without group
  consent it has no group-captured turns.
- **Forget.** Daniel types one whole `#scribe forget <session-id>` line,
  using `s-<n>`, the full provider id or a unique prefix of it of at least
  four characters (the form a table prints). An ambiguous prefix is refused
  `id_ambiguous` and erases nothing; the echo names the full id erased. A
  trailing dot is tried as part of a session selector first; only when it
  matches no session is it treated as sentence punctuation. An ambiguous
  dotted prefix is refused without falling back to the shorter selector.
  UUID or a prefix cut at a group boundary reads as a session, not an entry
  id, even when its last group is all digits. The existing typed-turn gate
  excludes peer, scheduled and harness content; a whole line pasted into
  Daniel's own turn is read as typed. In one audited
  transaction, scribe erases the header, summary, goals, next, segments,
  indexed turns, checkpoints and switch. The forgotten row keeps its ids
  and the forget timestamp. A pass, catalog or `/scribe on` refuses to
  recreate it.
- Scribe removes handoffs naming the session and removes its group
  membership. A clear successor keeps its seat and loses the `continues`
  link to the erased session. The affected group's derived summary is
  cleared. Open claims sourced from the session close as `withdrawn` with
  their quotes cleared. Daniel's approved entries retain their text with
  `session:deleted` as the source. He can erase an entry with `#scribe
  forget <entry-id>`. Memory loses the session's occurrences, and every
  `now` item, milestone and past version the session is a source of is
  removed, even one other sessions share ([ORB-38052]): an item keeps only
  its last writer's title, text and quote, and nothing records which source
  that was. A raised or closed mark the session set is cleared.
- In the same transaction, scribe erases the session from the archive
  tables (phase 8): its archived record and checkpoint go; archived
  switches, cursors and marks drop it; archived entries and claims that
  cite it lose the cite and its quotes. Legacy audit events that name the
  session keep their audit fields and lose extra fields that can hold
  free text. An `entry forget` erases the entry's text the same way, and
  forgetting an imported issue entry also erases its archived `pre-issue-*`
  source. Unrelated archived records are kept. An archive still on disk
  when a forget runs is erased as the next write imports it.
  Subsequent exports read the erased store, and an earlier
  export to a caller's directory is a copy the caller controls. The
  provider owns the transcript and the hook's reply confirms it was left
  untouched. The audit contains ids only. Repeating a forget cleans any
  older residue, with one audit line for a change and none for a clean repeat.
- **Search.** BM25 over messages is FTS5's `bm25()`. `scribe search --kind
  message` and `ask` retrieval use it. Embeddings are not built until a
  miss is seen that BM25 cannot fix.

**Ids.**

- A session is `s-<n>`, matching `p-<n>` and `<tag>-<n>`.
- The provider UUID is a column. Every command that takes a session id
  accepts either form, and a unique UUID prefix still resolves (S11).
- Cites written before the move (`session:<uuid>`) resolve through the
  column, so no stored cite is rewritten.
- `INTEGER PRIMARY KEY AUTOINCREMENT` follows Daniel's suggestion ("id
  can be integer AUTOINCREMENT"). Here it keeps an id from being reused
  after a forget.
- Daniel's earlier idea of file names such as `s<ddhhmm>-<short-title>-<suffix>`
  has no use once sessions have no files. `s-<n>` is short in an echo, and
  the title is a column.

**What SQLite replaces.**

- **Lock and atomic writes.** The store lock (`cw_fs::Lock`, `.lock`)
  and the whole-file atomic rewrite of every document give way to SQLite
  transactions opened, configured and migrated through `cw-sqlite`. Hooks in
  concurrent sessions take `BEGIN IMMEDIATE` with `cw-sqlite`'s clock-bounded
  lock wait equal to today's `lock_wait`, and a timeout is still
  `Error::Locked`.
- **One commit per write.** The kit admits starts for the actual writes inside the transaction before commit. This
  removes two gaps of the file store:
  - the approval gap that `reapply_approved` repairs (§7);
  - the gap that lets a failed command write success lines for closures
    already on disk (§11.3).
- **Upgrades.** `store/format.rs::UPGRADES` and its 21 steps give way to a
  numbered list of SQL migrations keyed on `user_version`, each run in its
  own transaction. Phase 8 removes `format.rs`; what is left of it, the
  current-format codecs of an export and the row checks, is
  `store/codec.rs`.
- **Reads.** Reads still take no lock and write nothing (STD-01 R31).
  - Every reader opens the database read-only (`SQLITE_OPEN_READ_ONLY`).
  - In WAL mode a read-only open needs the `-wal` and `-shm` files to
    exist, or a directory it can create them in. So writers set
    `SQLITE_FCNTL_PERSIST_WAL`, which keeps both files after the last
    connection closes.
  - On a read-only root that lacks them (a copied or mounted store), the
    reader retries with `immutable=1`. That is safe there, because no
    writer can exist, and the reader labels its output `read-only copy`.

**Per-session locks and rebuild checkpoints.** The only per-session OS lock
is the Codex ingestion lock, `locks/codex-<id>.lock` (`.codex-<id>.lock`
before phase 6). `Store::lock_codex_ingestion` takes it with `cw_fs::Lock`
to serialise Codex ingestion of one session across lifecycle hooks. It is an
advisory lock file that holds no data.

*Removed in [ORB-38973].* No command takes a rebuild lock now: `session rebuild`
and its Orbit job `scribe-session-rebuild` were removed ([§19.3.4](#1934-session-rebuild-scribe-session-rebuild-job)).
The `rebuild_checkpoints` table stays in the store schema for compatibility, and
no current command writes a checkpoint row.

*Historical.* Before phase 6 the per-session rebuild lock was
`.<id>.rebuild.lock`, beside the record. Phase 6 moved it to
`locks/rebuild-<id>.lock`. That lock serialised `session rebuild`
(`Store::lock_rebuild`) across the model calls. ORB-28143 retired it with the
job, and no build creates or reads it. Rebuild's concurrency now comes from
`max_active_runs: 1` and the write-time checks above, not from an OS lock.

**The cost, and its remedy.** The store is no longer greppable, diffable or
openable in an editor, except for memory. `scribe export` is read-only, and
writes the store as Markdown (one file per entry and session, the
shapes of today's files) or as JSONL (one line per row, per table) into a
directory the user names. It is the backup, the review copy and the way out
of scribe. It is built in the first storage phase that moves a record kind,
so no kind is ever unreadable outside the binary.

**Migration.**

- Phases 6–7: `scribe store migrate` read a format-22 (or older) file store
  with that build's decoders and wrote `scribe.db` in one transaction. It
  checked the row count per kind against the files, then moved the old
  files to `~/.scribe/pre-sqlite-<date>/` (and phase 2 had moved converted
  issues to `pre-issue-<date>/`). Every build from phase 6 ran the move at
  its first write.
- Phase 8 keeps no compatibility window: no release shipped a file store
  (Daniel: "no need for compatibility window. we haven't had any release
  yet."). Instead of keeping the decoders for the archives, the build
  imports each archive once into the archive tables of the store's own
  `scribe.db` ([4_decisions.md](./4_decisions.md#the-file-stores-archives-move-into-scribedb-once)),
  then removes the files:
  - The import reads no record format. A Markdown file is kept as its
    frontmatter (as JSON) and its body; a JSON document and an audit line
    as JSON; anything else as text. A file that does not parse is kept as
    text, so nothing is lost.
  - It checks the count per kind against the files in the transaction,
    then removes the directory after the commit. An archive already
    imported is only removed, never imported again, so a forget made
    since stays made.
  - Record files an interrupted move left at the root (`sessions/`,
    `entries/`, `issues/`, the documents, format-24 `memory/m-<n>.md`
    items) are archived the same way, as kind `other` where no kind fits.
  - Finder metadata files (`.DS_Store` and `._*`) are never read as
    records: the import skips them, those at the root stay, and those
    inside an archive go with its directory.
- Every write makes the import, and `scribe store migrate` makes it on
  demand. It is idempotent. Three kinds of work make it run: a pending
  archive, an unverified `now` item (below) and an open memory journal.
  A store with none of the three is refused `migrate_blocked` and nothing
  is written. Only importing an archive is refused while any session is
  switched on and while any rebuild checkpoint `.<id>.rebuild.md` exists:
  the user deletes that file first.
  Retiring unverified `now` items and finishing an open journal run with
  sessions on. A store with only an open journal completes it and reports
  zero legacy `now` items.
- A store whose records never moved into `scribe.db` is refused
  `store_corrupt` on read and write: this build has no file decoder, so it
  is migrated with an earlier build first.

### 15.8 Generic and configurable

**Nothing shipped names a person.**

- Fixed prompt text, skill text, hook messages, help, errors and output labels
  say "the user". Prompts that support substitution use `[user] name` when
  set; session memory instructions always say "the user".
- The `[user] name` substitution affects prompts only and replaces the noun in
  place: "the user" reads as the configured name, not "the user, <name>". Both
  `{user}` and `{User}` preserve the configured name's casing. Without a
  configured name, `{user}` expands to "the user" and `{User}` to "The user".
  For `[user] name = "sam"`, `{User} can help {user}.` resolves to
  `sam can help sam.`; without a name, it resolves to
  `The user can help the user.`
  Output labels and the brief never use the configured name, because they are
  parsed.
- `AuthorKind::Daniel` becomes `AuthorKind::User`, serialised `user`.
  - On the file store (phases 1–2), `daniel` is still read, and the next
    write persists `user` (part of format step 23).
  - In `--json`, the change is recorded as a contract change in
    `specs/output-contract.md`. The skill ships in the same package and
    documents how agents use that output (the tmux popup was removed in ORB-27911).
  - Labels such as `CAPTURED_DANIEL` and `STATED_WHOSE` ("scribe's statement
    of Daniel's turn") become "the user's".
- The design docs keep Daniel's words as provenance. They are the record of
  why, not shipped text.

**What a user can change in `config.toml`**, with the shipped default:

| Key | Changes | Shipped default |
|---|---|---|
| `[user] name` | how supported prompts name the user; session memory always says "the user" | none: "the user" |
| `[tags.<name>]` `description`, `aliases`, `stale_after_days`, `action`, `require_quote`, `ask_first` | a tag's settings, as today | `preference` and `standard` as in §15.2 |
| `[tags.<name>.capture]` `from`, `route`, `triggers`, `criteria`, `not`, `max_open` | what a catcher catches and what a catch becomes | as in §15.2; a new tag captures nothing until it has triggers |
| `[instructions] session`, `session_header`, `profile`, `group_summary` (`annotation`, `consistency`, `removal` are accepted, checked and ignored since ORB-27911) | for `session`, `session_header` and `profile`, the user's own guidance, which the shipped Orbit activity applies beside its own instructions and before its fixed output contract (as `request.instructions` for `session` and `session_header`, and `inputs.instructions` for `profile`), so the shipped instructions and reply schema still apply; for `group_summary`, optional supplemental guidance returned as `instructions` by `scribe group evidence`. Each text is nonempty after trimming, at most 4,000 characters, with no control characters other than newlines and tabs. An ignored key is checked the same way but reaches no model. `{user}` and `{User}` expand in `session`, `session_header` and `profile` only; `group_summary` keeps them literal | empty |
| `[sessions] inactive_after_days`, cadence keys | as today | as today |

**What stays fixed in code:**

- **The output contract of every model call.** The JSON schema, the
  verbatim quote and its check against the transcript, the redactor, the
  refusal of credentials and finance identifiers, the sensitive gate and
  the mood rule, and the date check. User instructions come before it in
  the prompt, and the store checks every answer against the contract
  whatever the prompt said.
- **The memory shape.** The three parts, the profile's seven headings,
  Pinned, the brief's layout and caps, and the 14-day window.
- **Attribution.** Only a span in a quote is credited to its speaker, and
  an assistant quote is never the user's.
- **The bounds.** Claim slots, the 20-open cap, the collected-entry bound,
  the brief's caps, and the profile job's input caps.

**Shipped prompts** use "the user" with the default configuration:

| Prompt | Builder | What it asks for |
|---|---|---|
| session pass | `SessionRequest::prompt` | the header and segment; claims under firing catchers with context and quote; `now` writes and stated milestones; the window's signal |
| annotation | `AnnotationRequest::prompt` | per marker, an entry (tag, subject, context, quote) or `none` with a reason |
| session header | `SessionHeaderRequest::prompt` | as today |
| consistency | `ConsistencyRequest::prompt`, `RemovalRequest::prompt` | entry supersession and removal, as today; the memory pairs prompt goes |
| profile | `ProfileRequest::prompt` (new) | the profile rebuild of §15.6 |

**What changes from format 22.**

- Prompts drop every "Daniel" for "the user" or the configured name where
  substitution applies; session memory instructions always say "the user".
- `[instructions]` and `[user]` are new config tables.
- The persisted author kind `daniel` becomes `user`.

### 15.9 Phases

Phase 1 first stops writing `working` and `projects` to address `m-3`. Phases
2–3 then add the meaning changes that need no new storage. Phase 4 adds the
SQLite foundation and messages table; phase 5 introduces the rest of the
memory redesign and profile job. Building the memory shape on files first
would build those tables twice; putting all storage first would delay the
observed `m-3` failure and unsettleable claims. Cost: after phase 1 stops
writing `working` and `projects`, the rest of the existing memory shape
remains until phase 5.

The `m-3` fix comes first; phases 2–3 add meaning without new storage, phase 4
adds SQLite, and phase 5 adds the memory shape. Each phase leaves a store the
next phase's build reads, and lands with its `specs/` and skill updates and
its goldens. Each line gives what the phase does, then what it proves.

1. **Stop writing `working` and `projects` memory.**
   - Does: the pass no longer asks for or writes `working` or `projects`
     items, and the working-to-preference proposal (§13.7) is removed.
   - Proves: the `m-3` class of item is no longer written. This is the
     observed failure, fixed first and small.
   Alongside it, and needing nothing from phases 2–5: **the brief**
   ([ORB-26642]): `scribe brief` with Recent sessions and Open claims, and
   today's `memory show --page` text as the memory block; the hook injects
   it. Proves: one command gives the session-start page within its fixed
   caps, from stored text only.
2. **Generic prompts, catchers and configurable instructions.**
   - Does: "the user" everywhere shipped; `[user] name`; `[instructions]`;
     `from = user|assistant|both`; `max_open`; route `agent` and the issue
     record kind removed, with the `scribe issue` noun, `issue stats`, the
     hook's root-cause line, `#scribe forget <issue-id>` and `scribe search
     --kind issue`; any stored issues converted to `issue` entries
     (§15.11); the shipped set is `preference` and `standard`; `idea` and
     `issue` become examples; author kind `user`. Format 23.
   - Proves: a grep of shipped text finds no name. A config-only catcher
     (the `orbit` collector and the assistant `todo` catcher) catches in a
     replay fixture with no code change, and so does the `issue` example on
     an incident turn. A user instruction reaches the
     model while a contract-breaking answer is still refused.
3. **Claims with context.**
   - Does: `context` on claims, collected entries and annotations; format
     24.
   - Proves: each open claim can be settled without opening its session.
4. **SQLite foundation and the messages table.**
   - Does: the dependency; `scribe.db` with `meta`, `messages` and its FTS5
     index, `now_pending`, `memory_history`, `profile_revisions` and
     `profile_cursor`; the pass commits a window's messages (upserted on
     session and message id), then writes the session file with its cursor
     as today, the file's cursor staying the truth until phase 6 (§15.7);
     `scribe search --kind message`.
   - Proves: `bundled` builds with FTS5 on both CI operating systems. WAL
     and `busy_timeout` hold under concurrent hook processes in a harness
     (never synthetic load on a real host). Redaction happens on write.
     The database is owner-only and checked on load.
5. **The memory shape and the profile job.**
   - Does: `memory/profile.md`, `now/`, `milestones/`; `scribe memory
     refresh`; the `## Profile`, `## Now` and `## Milestones` block from
     files, printed by `scribe memory show` with no id; the `[memory]` switches deprecated;
     consolidation and promotion code removed; the existing items migrated
     (§15.11).
   - Proves: a `now` item exists only with a date. An undated candidate
     completes later in the same session and is dropped at its end. A
     rebuild keeps Pinned, is idempotent, and resumes from its cursor. A
     passed item becomes a milestone or history.
6. **Sessions into SQLite, and `scribe export`.**
   - Does: `sessions`, `segments`, links, terms, the switch fields of
     `control.json` and `codex_cursors`; `s-<n>` ids with UUID lookups;
     `scribe export` for sessions; `scribe store migrate` for the session
     kind.
   - Proves: every session reads back the same through `session show
     --json` before and after (golden). Old `session:<uuid>` cites resolve.
     A pass is one transaction, its memory files following the journal of
     §15.6.
7. **Entries, claims, state and audit into SQLite.**
   - Does: `entries`, `claims`, `agent_tags`, `marks`, `pickups`
     and `audit`; the store lock, `write_atomic` for documents and
     `UPGRADES` retired (`write_atomic` stays for memory files); export for
     every kind.
   - Proves: an approval and its audit row commit together, and
     `reapply_approved` has nothing to repair. Every `audit.jsonl` line
     reads back from the table, the issue fields of formats 4–5 included.
8. **Remove the file store.**
   - Does: imports the `pre-sqlite-<date>/` and `pre-issue-<date>/`
     archives, and any file an interrupted move left, into the
     `archives` and `archive_records` tables at the first write (or `store
     migrate`), checking the count per kind, then removes the files;
     `forget` erases from the archive tables; removes the decoders,
     `format.rs` and the file-store tests. No compatibility window: nothing
     was released.
   - Proves: nothing reads a format-22 file, and the store holds no
     `pre-sqlite-*` or `pre-issue-*` file after a write. Forgetting a
     session or an entry erases its text from the archived records and
     keeps unrelated archived records and the legacy audit fields. A store
     migrated in phases 6–7 still loads and exports unchanged.

**Status at `20d36fc` (2026-11-26), with the STD-14@1 removals below.** Checked against the code, the commit
log and `make goldens`, which passes. The other proof points in each phase's
"Proves" line (replay fixtures, redaction, ownership checks) were not checked
here. Phase 2 and Phase 5 incorporate the STD-14@1 removals (ORB-28930,
ORB-28931) that landed after `20d36fc`.

- **Phase 1: built.** The memory check refuses a `working` item
  (`crates/scribe-core/src/app/memory/tests/rule.rs`,
  `shape_finance_and_mood_refuse_before_the_write`), and §13 records the
  removal. The brief shipped beside it in [ORB-26642] (`6ba16a7`) as
  `scribe brief` (`crates/scribe/src/command/brief.rs`).
- **Phase 2: partly built.** Built: `[user]` and `[instructions]`
  (`crates/scribe-core/src/config/voice.rs`); `from` takes `user`, `assistant`
  or `both`, and `daniel` is refused as `config_invalid` (STD-14@1)
  (`crates/scribe-core/src/config/tag.rs`); `max_open`; `AuthorKind::User`
  with `daniel` as an alias (`crates/scribe-store/src/contract/record.rs`);
  no `issue` noun in the CLI. Open: the personal name remains in the plugin
  manifests (`plugin/.claude-plugin/marketplace.json:4`,
  `plugin/claude-code/.claude-plugin/plugin.json:6`), and 158 non-test Rust
  lines still say it. Those are doc comments and legacy `daniel` reads (serde
  and CLI aliases, origin values). The prompts and skills name no one. So the
  proof "a grep of shipped text finds no name" does not yet hold.
- **Phase 3: partly built.** Claims carry `context`, at most 600 characters and
  at least two sentences, prompted as two to four sentences
  (`crates/scribe-store/src/contract/proposal.rs:228–259`,
  `crates/scribe-core/src/app/proposal/rule/proposal.rs:29–39`). Collected
  entries under a `write` route write `draft.context` as `Entry.content` via
  `pass_entry` (`crates/scribe-core/src/app/proposal/rule.rs:396–444`); the
  annotation model call was removed in [ORB-27911], so `#scribe` markers go to
  the agent (`crates/scribe-core/src/app/hook/annotation.rs:1–3`).
- **Phase 4: built.** `scribe.db` holds `messages` with `messages_fts` and the
  memory support tables (`crates/scribe-store/src/driver/sqlite/schema/meta.rs`, migration 1), and
  `scribe search --kind message` exists
  (`crates/scribe-core/src/app/search/rule.rs`).
- **Phase 5: built.** `memory/profile.md`, `now/` and `milestones/`
  (`crates/scribe-store/src/repository/memory/`), `scribe memory refresh`,
  and the weekly job (`plugin/.orbit-plugin/jobs/memory_refresh.yaml`). Any
  `[memory]` key is refused as `config_invalid` (STD-14@1)
  (`crates/scribe-core/src/config.rs` `RawConfig` with
  `deny_unknown_fields`); the `config_deprecated` warning window was removed
  under STD-14@1 (ORB-28930), so no warning remains. The `m-<n>` migration
  was not checked.
- **Phase 6: built.** Sessions, segments, links, terms, codex cursors and
  rebuild checkpoints are rows of `scribe.db` (`crates/scribe-store/src/driver/sqlite/schema/session.rs`,
  migration 3); `s-<n>` ids; `scribe export` and `scribe store migrate`
  (`crates/scribe/src/command/export.rs`, `command/store.rs`).
- **Phase 7: built.** Entries, claims, agent tags, marks, pickups and audit are
  rows of `scribe.db` (migration 5), landed in [ORB-26656] (`14c0b18`).
  Audit subsequently moved to the kit log at `<root>/audit.jsonl`
  ([decision](./4_decisions.md#command-audit-moves-to-the-kits-write-ahead-log)).
  Migration 21 removes the SQLite audit table. See §15.11 for the per-session locks.
- **Phase 8: built.** [ORB-26657] (`8c4d4e1`) removed the file store:
  `store/format.rs` and `UPGRADES` are gone, and the archive import is
  migration 20 (`crates/scribe-store/src/driver/sqlite/schema/archive.rs`).
- **Not built, as §15.12 says:** embeddings over messages, storing every
  assistant turn, per-user memory sections or switches, a hosted store, and a
  configurable profile layout.

**Implementation tasks** (titles and scope as proposed; each carries the
`scribe` tag; the rows that landed are named in the status above):

| # | Title | Scope |
|---|---|---|
| 1 | scribe: stop writing working and projects memory | `memory_prompt`, `Section` writes, `memory/promote.rs` working path, skill; no format change |
| 2 | scribe: generic prompts, `[user]` and `[instructions]` | every shipped prompt, label and skill line; config tables; `AuthorKind::User`; format 23 |
| 3 | scribe: catchers — `from`, `max_open`, the shipped set; `issue` becomes a tag | `config.rs`, `tag.rs`, `trigger.rs`, `pass/candidates.rs`; removes `issue.rs`, `issue_trigger.rs`, `store/issues.rs`, `store/issue_file.rs`, `command/issue.rs`, `hook/issue_command.rs`, the `ask` and search issue paths; issue-to-entry conversion; `specs/catchers.md`; breaking CLI change |
| 4 | scribe: claims carry a context paragraph | `SESSION_SCHEMA`, annotation schema, `proposal.rs`, `store/candidates.rs`, outputs, popup |
| 5 | scribe: `scribe brief` as the session-start page ([ORB-26642], filed before this design's approval on Daniel's "Yes, three lieutenants") | new read-only command with Recent sessions and Open claims, today's page as the memory block, hook, skill, goldens |
| 6 | scribe: SQLite foundation and the messages table | dependency, `ARCHITECTURE.md`, dependency script, `scribe.db`, `meta`, `messages` + FTS5, memory support tables, `scribe search --kind message` |
| 7 | scribe: memory as profile, now and milestones, with `memory refresh` | `memory/`, `store/memory.rs`, `ProfileRequest`, `memory show` with no id and the brief's memory block, the routine seed, migration of `m-<n>` |
| 8 | scribe: sessions in SQLite with `s-<n>` ids, and `scribe export` | `session.rs`, `store/` session code, `control.json` fields, `store migrate`, `export` |
| 9 | scribe: entries, claims, state and audit in SQLite | remaining kinds; lock and `UPGRADES` retired |
| 10 | scribe: remove the file store after the compatibility window | the archive import into `scribe.db`; decoders, `format.rs`, tests |

### 15.10 Differences from the proposal

Each item is a difference from the chief's proposal in [ORB-26640] or from
Daniel's words, with its reason.

1. **No `approval` field; `route` already says it.** The proposal adds
   `approval = "required" | "none"`. The code already has `route = propose |
   write` (`tag::CaptureRoute`), with a built and checked direct-write path
   (§11.6). A second field would allow `route = write, approval = required`,
   which means nothing. One field, two values.
2. **`issue` is a tag, not a record kind** (Daniel, 2026-11-22, replacing
   decision 2 of the proposal, which kept issue records outside the
   redesign). The design removes the record kind and its CLI, and ships
   `issue` as an example catcher, not a default. Asked "Should `issue`
   ship as a third default tag?", Daniel answered "No, example only"
   (2026-11-22). The Mac store holds no issue record. As a `write` catcher reading both sides, it keeps the
   incident's context and verbatim quote, which is most of what an issue
   held. What it loses: occurrences across sessions, the resolved and
   reopened states, and `issue stats`. Those parts never had data to
   justify them: no issue record was ever written, and the audit log holds
   one trigger fire.
3. **The instruction is `criteria` and `not`.** The proposal names "an
   instruction" per tag. The code already gives the model a positive and a
   negative test per tag, recorded in each claim's `admitted.criteria`, a
   persisted contract. The design keeps those two fields as the catcher's
   instruction, and adds `[instructions]` for guidance that spans tags
   (Daniel: "a user should be able to update instructions").
4. **A subject stays beside the context.** The proposal drops the one-line
   statement. The design drops it as content, but keeps the 80-character
   `subject` as a label, because the brief and `proposal list` need one line
   per claim and an empty subject is today's referent check.
5. **The shipped tag stays `preferences`, with `preference` as its alias.**
   Daniel names it `preference`. That word already resolves, as an alias,
   and the stored name and ids stay, so no cite breaks.
6. **`standard` ships with capture rules.** The proposal ships it as a
   default. Today it has no rules and is never caught, so shipping it as a
   catcher needs triggers. The design gives it the generic ones in §15.2.
7. **`now` is written by the pass, the profile by the job, and milestones by
   both.** The proposal does not say who writes a milestone. A profile
   change is visible only to the job that rebuilds the profile, and a stated
   milestone only to the pass that reads the turn.
8. **Memory cites sessions, not quotes.** The proposal keeps memory as prose
   files. The design also removes quotes and occurrences from memory: the
   verbatim words live in `messages`, and a memory file cites `s-<n>`. That
   is what makes memory a synthesis rather than a second copy of entries.
9. **Ids are `s-<n>`, but not `m-<n>`.** The proposal matches `s-<n>` to
   `m-<n>`. Memory items no longer exist as numbered records: `now` and
   milestone files are named by date and slug, as Daniel described ("list
   of markdowns").
10. **The SQLite foundation comes before the memory shape.** Decision 4 puts
    all meaning (memory included) before storage. Three parts of the memory
    shape need tables: pending undated candidates, removed `now` history,
    and profile revisions with the verbatim messages the job reads. Building
    them on the file store first would be built twice. So the meaning that
    needs no storage goes first: `working` stops in phase 1, and catchers,
    claims follow in phases 2–3, and the brief lands beside phase 1. The SQLite foundation, with
    the messages table first (as decision 4 says), comes next, then memory.
11. **A per-tag cap.** Not in the proposal. It is added because catchers are
    user-defined, and the store-wide cap was observed full of two tags.
12. **The profile records hand edits.** Not in the proposal, which has only
    Pinned. An edit elsewhere is fed to the job as a correction instead of
    being silently overwritten.
13. **No `memory overview` verb.** Daniel asked for `scribe memory
    overview`, a holistic overview for the start-of-session hook or a
    manual instruction. As he agreed on 2026-11-22, `scribe brief` is that
    page, and `scribe memory show` with no id is its memory block (§15.4).
    Recent sessions moved out of `memory` into the brief, because a session
    is its own kind of record. One command for one page means the hook and
    the manual instruction cannot drift apart.
14. **A passed `now` item stays 14 days.** The proposal has an item leave
    `now` when its date passes. The design keeps it for 14 days after (the
    fixed form of today's `now_after_days = 14`). In those days the agent
    can ask how it went, as Daniel wanted of `now` on 2026-11-21: "It feels
    nice when other people remember details about you … even after the
    event". After them, it becomes a milestone or history.
15. **The brief lists session titles, not summaries.** Daniel's words were
    "the scribe will summarize past couple sessions". The brief shows the
    last 5 sessions as one dated title line each, the layout he agreed at
    03:10Z on 2026-11-22 ("yes, put it on both tasks and tell the
    captain"), recorded on [ORB-26640]. The page is injected into every
    session, so it keeps fixed caps, and a summary is one `scribe session
    show <id>` away.
16. **Removing the `personal` switch keeps household facts on for every
    user.** Today `[memory] personal` ships `true` (`MemoryConfig::default`),
    so the default does not change. What changes is that no user can turn
    it off: a user who wants a work-only memory loses that choice. This
    follows Daniel's "no on/off and no customization for now". The fixed
    sensitive-content gate (§13.8) and the mood rule still apply to every
    user. Cost: a user who shares a machine or wants work-only memory has
    no setting for it until a need is seen.

### 15.11 Every record kind and state file: fate and migration

| Today (format 22) | Fate | Migration step |
|---|---|---|
| `entries/<tag>/<id>.md` (12 on the Mac) | `entries` rows; ids kept | phase 7: imported field for field; `author.kind: daniel` read as `user` (phase 2 rewrites on write); content unchanged |
| entries under tags that no longer ship (`finding`, `remind`, `idea`) | kept, readable and settleable by id | phase 7 like any entry; no tag needed in config |
| `sessions/<yyyy>/<mm>/<uuid>.md` (37) | `sessions`, `segments`, `session_links`, `session_terms` rows | phase 6: `s-<n>` by `created` order; UUID into `provider_session`; body sections into columns; `check_log` run on every record before import |
| `control.json` | switch fields on `sessions`; `codex_cursors` table | phase 6: a switch with no record makes a header-only session row |
| `proposals.json` (21; 6 open) | `claims` rows; ids kept | phase 7; phase 3 shows open statement-only candidates as `older claim`; the 3 open `finding` candidates stay open, because the Mac's `config.toml` still declares `[tags.finding]`, so the retired-tag cleanup of §11.3 does not close them; they wait for Daniel to settle them or drop the table |
| `memory/m-<n>.md` | removed; their content seeds the first profile or a `now` file | phase 5: a `profile` or `projects` item becomes a hint to the first refresh; a `now` item with a date in the future, or under 14 days past, becomes a `now` file; a `milestones` item becomes a milestone file; a `working` item is dropped; every item's text and occurrences go to `memory_history`. Phase 8 reads none: a store that still holds them archives them unread (kind `other`) at its next write |
| `m-1` (working: merge right after each task) | dropped from memory; offered as a `preference` claim with its quote | phase 5 opens the claim, since it is a standing rule; Daniel settles it |
| `m-2` (projects: keep the crew-memory machinery internally) | a hint to the first profile refresh, under Projects | phase 5 |
| `m-3` (working: run the requeue) | dropped; kept only in `memory_history` | phase 5 |
| `issues/issue-<n>.md` (0 on the Mac) | removed as a kind; each becomes one entry under the `issue` tag | phase 2, model-free: the content is the issue's title, cause and fix, joined; the `quote` is its verified request; the cite is the request's session and message; the author is the agent that wrote it; each occurrence's session becomes a `related` `session:<id>`. The files move to `pre-issue-<date>/`. A store with no `[tags.issue]` gets the example table added to the effective tag table only for reading those entries, never as a catcher |
| issue fields on audit lines (formats 4–5; 1 trigger fire on the Mac) | kept as history; nothing reads them | phase 7 imports them as written; `issue stats` is gone from phase 2 |
| `tags.json` | `agent_tags` rows | phase 7 |
| `marks.json` | `marks` rows | phase 7 |
| `pickups.json` | `pickups` rows | phase 7 |
| `audit.jsonl` (1,296 lines) | `audit` rows | phase 7: every line imported with its format; torn lines counted and reported, as `audit_events` does |
| `.lock` | removed | phase 7; SQLite's locking replaces it, and memory files follow the journal order of §15.6 |
| `.codex-<id>.lock`, `.<id>.rebuild.lock` | kept as lock files, moved to `locks/` | phase 6; they hold no data. The rebuild lock was retired by ORB-28143, so only `.codex-<id>.lock` remains (§15.7) |
| `sessions/…/.<id>.rebuild.md` (rebuild checkpoints) | `rebuild_checkpoints` rows | phase 6; `store migrate` refuses while one exists, so the user deletes it first (no command resumes it) |
| `scribe-init.json`, `.scribe-init.lock` (in the provider's config directory, outside the store) | unchanged | none: they belong to `scribe init`, not the store. Since schema version 31 `init` also records each project in the store's `init_targets`, which `scribe update` converges |
| `config.toml` | stays the user's file | phase 2 adds `[user]` and `[instructions]`; route `agent`, any `[memory]` key, `instructions.memory_pairs` and `from = "daniel"` are refused as `config_invalid` (STD-14@1) |
| `store/format.rs::UPGRADES` | replaced by SQL migrations on `user_version` | phase 8 removes it with `format.rs`; the current-format codecs stay in `store/codec.rs` |
| `pre-sqlite-<date>/`, `pre-issue-<date>/` | imported into the `archives` and `archive_records` tables of `scribe.db` | phase 8, at the first write or `store migrate`; the files are removed after the commit |

### 15.12 Limits and what is not built until seen

- **A catcher is still a word list.** A remark phrased without a trigger is
  missed, and the user adds a trigger or types `#scribe`. An assistant
  catcher such as `todo` will fire often, so it ships only as an example.
- **The context is the model's.** A wrong context is caught only when the
  user reads it before approving. A collected entry's context may never be
  read.
- **The signal score is the model's.** A weak score may pick the wrong three
  sessions for verbatim reading. The summaries still cover every session.
- **The database is one file on one host.** Reading from another host stays
  the owner-host SSH read of today. A corrupt database is restored from the
  user's own backup or `scribe export`. scribe takes no backups of its own.
- **An incident is caught like any remark.** Without occurrences, the same
  failure seen twice is two `issue` entries. `scribe entry list --tag issue`
  lists both.
- **Not built until seen:** embeddings over messages; storing every
  assistant turn; per-user memory sections or memory switches; a hosted or
  synced store; a configurable profile layout.

## 16. Agent-written session handoffs

Built in [ORB-26826] (Phase 1 of 2; scope `docs/design/agent-handoff/1_scope.md`).
Daniel, 2026-11-22: *"for explicit session handoff requested by user, the
current agent should provide a much better session handoff. So, I think it
should be able to go either way, either by the agent or the scribe. we can
have 2 session summaries of the same session, as they serve different
purpose."*

scribe's own session pass summarizes what happened in a switched-on session
from the transcript, after the fact; its `title`, `summary`, `goals`,
`next` and `log` do not change. When the user explicitly asks the agent in
a session for a handoff, that agent writes one into scribe under its own
`--author` beside scribe's record. Both summaries can coexist for the same
session.

### 16.1 The shipped `handoff` tag and write path

- **Tag.** `handoff` ships as a default non-action memory tag (`action:
  None`, `require_quote: true`, `stale_after_days: None`, no capture rules;
  config may still override fields under `[tags.handoff]`, and
  `require_quote` is accepted on non-action tags in `config.toml`). It is
  not an action tag, so `ask` includes handoffs by default, `SessionStart`
  never flags them as stuck unpicked work items, and `entry pickup` refuses
  them (`not_action_tag`).
- **Write path.** Agents write through the existing CLI verb:

  ```sh
  scribe entry add --tag handoff --author <name> --project <project> \
    --related session:<id> --quote '<the user's request>' '<body...>'
  ```

  A handoff is a regular
  agent-authored entry (`author.kind: agent`, `content_from: agent`,
  `cite: null`) whose `related` carries `session:<id>` and whose `quote`
  carries the user's request when supplied. Format 28 and SQLite schema 7 add
  optional `handoff_mode` (`continue` or `new`); absent means a legacy
  handoff. `--mode` is accepted only for handoffs. `continue` starts the next
  context from this account; `new` starts it clean, with `(none)` in headings
  that have nothing to say. Because `handoff` is an agent-written note,
  marker capture excludes it from `annotation::request` and refuses it in
  `annotation::check` and `Store::record_marks` (`unknown_tag`), so a
  `#scribe` marker can never create a user-authored or unvalidated handoff.
- **Supersession.** Adding a handoff supersedes every active handoff in the
  same project that references the same verified session or an ancestor reached
  by the new session's recorded `continues` links, including pending links.
  The new entry and the older entries' `superseded_by` updates commit together.
  Other tags, projects and unrelated session chains are untouched. A matching
  seat label in separate groups does not establish a continuation. Superseded
  entries remain readable by id and by filtering the entry list; omitting
  `--status` lists all statuses. Existing entries are not migrated.
- **Quote and session-reference checks.** Because `handoff` ships with
  `require_quote`, a quoted handoff still requires `--related session:<id>`
  and the existing verbatim check. A quote-less handoff requires `--mode`,
  and `CLAUDE_CODE_SESSION_ID` must equal the one related session; the CLI
  locates and verifies that session's transcript and requires a nonempty
  human-typed turn there or in its clear or launch ancestry. Each untyped
  link follows its single `via: clear` predecessor, ignoring launch edges;
  multiple clear predecessors are ambiguous and refused. Without a clear edge,
  launch predecessors are tried in metadata order until one reaches a typed
  turn. Unreadable or provenance-failing transcripts are dead ends. Traversal
  refuses a cycle (a link already on the current path), skips an ancestor an
  earlier branch already examined, and shares a budget of 16 distinct
  transcripts across all paths. It
  passes that verification to the store, which refuses a quote-less handoff
  without it (`quote_required`); a missing or noninteractive
  transcript is refused (`quote_not_found`). This shell variable was measured
  in Claude desktop on 2026-11-22 and changes on clear. A handoff belongs to
  exactly one distinct valid `session:<id>` reference: passing multiple
  distinct `session:` references or an invalid session id on `entry add` is
  refused (`handoff_session`), `verify_quote` checks every `session:`
  reference of a handoff against its transcript (refusing a quote that is
  not a verbatim span of at least `verbatim::MIN_QUOTE_CHARS` = 8
  characters after normalization of one of the user's typed turns in that
  session's transcript, `quote_not_found`; assistant turns and synthetic
  harness lines do not count; text he pasted does, only in a turn whose origin passes §4.1's guard), and `entry update` refuses
  adding, removing or replacing a handoff's `session:` reference
  (`handoff_session`) while still allowing edits to body, topics and
  non-session `related` references (`task:`, `pr:`, `repo:`).
- **Works in off sessions.** `verify_quote` locates the transcript on disk
  without requiring a session record or a `control.json` switch, and
  `add_agent_entry` writes only the entry (and its audit line). Writing a
  handoff for an off session creates no session record, writes no switch,
  and never causes `session pass` to read that session.
- **Multiple handoffs and removal.** Each handoff is a new entry
  (`handoff-<n>`). `#scribe retire <id>` (or `entry retire`) hides one,
  removing it from `session show` and `brief`.

### 16.2 Fixed shape and size limit

Checked on every `handoff` write (`entry add` and `entry update --content`)
by `scribe_core::handoff::check`:

- **Size limit.** At most **3,000 characters** (`handoff::MAX_CHARS =
  3000`, about 40 lines at 75 columns) so a handoff fits on one screen.
  Longer bodies are refused with code `handoff_too_long`, naming the
  submitted character count and the 3,000-character limit.
- **Fixed headings, in order.** The body must start with `## State` (no
  preamble before the first heading) and contain exactly six level-2
  Markdown headings in order (lines inside fenced code blocks are ignored):
  1. `## State`
  2. `## In flight`
  3. `## Next`
  4. `## Waiting on you`
  5. `## Do not touch`
  6. `## Pointers`

  A missing heading, duplicate heading, unknown heading, preamble before
  `## State`, or out-of-order headings is refused with code `handoff_shape`
  naming the exact fault. Empty sections are allowed (the skill recommends
  `(none)` when nothing applies).
- **One refusal names every fault.** A body with several faults names each, and
  a refused `entry add` also names the handoff's other faults known by then
  (quote, session reference, evidence, record flags), reading the transcript for
  the quote or self-refresh check. The code is the first fault's, in the order
  the checks run. This runs only on a refusal, so it changes nothing that is
  accepted or refused.

### 16.3 Reading handoffs: `session show`, `brief`, `ask`, `search` and the skill

- **`scribe session show <id>`.** Lists active handoffs referencing
  `session:<id>` newest first (by `created`, then highest entry id), each
  with its id, author and timestamp, beside scribe's header (`## Handoffs`
  before `## Summary` in table mode; `handoff\t<id>\t<author>\t<time>\t<line>`
  in plain mode; `handoffs: [{id, author, created, project, quote, content}]`
  in JSON, including `handoff_mode`). When `<id>` has active handoff(s) and no session record,
  `session show <id>` resolves it (`resolve_session_or_handoff`) and
  prints its handoffs with `has_record: false`, `on` and `due` from its
  switch (`false` when it has none), and empty `summary`/`goals`/`next` —
  never fabricating record timestamps (STD-02 R16). Asking for `--segment
  <n>` on a handoff-only session returns `segment_not_found` (0 segments).
- **`scribe brief` and `SessionStart`.** `brief::build` reads active
  `handoff` entries beside all session records:
  - An active recorded session with a handoff is marked `[handoff: <id>]`
    (naming its newest active handoff) and its activity timestamp is the
    newer of its record activity and its newest handoff; JSON adds
    `has_record: true`, `handoff: "<id>"`, `handoffs: <n>` and
    `handoff_mode`; text includes the mode when present.
  - An off session with no session record at all (neither active nor
    deactivated) appears in `## Recent sessions` only through its active
    handoff, with `has_record: false` in JSON. Its line says what the
    handoff is about, `<subject> [handoff: <id>]`, or `no session record
    [handoff: <id>]` for a handoff with no words under `## State`. It leaves
    the list once its newest handoff is older than 14 days, and one line
    under the list counts what was left out
    ([specs/brief-handoffs.md](./specs/brief-handoffs.md)). An inactive
    session record stays hidden.
- **`search`.** A `handoff` is an agent note with `author.kind: agent` and
  ranking weight 1.0. Search includes its mode when present. The retired
  `ask` also labelled handoffs as agent notes.
- **The skill.** The [handoffs reference](../../../skills/scribe/references/handoffs.md)
  teaches agents to write a handoff on explicit request, with the self-refresh
  exception above. At the start of a session the skill directs agents to read the last
  session's newest handoff first (`handoffs[0]`) and then scribe's
  `summary`, `goals` and `next`, presenting **State**, **Next** and
  **Waiting on you** with the handoff entry id.

### 16.4 Isolation from the session pass

The session pass never reads handoffs:

- `handoff` has no capture rules, so the pass never opens claims or
  collects entries under it.
- `pass::candidate_exclusions` and `store::open_pass_candidates` skip
  `handoff` entries, so stored handoff text never enters `SessionRequest`
  and never masks a real claim from the user's turns.
- `pass::capture_request` and `pass::admission` skip any assistant turn
  shaped like a handoff (`handoff::is_handoff`), so even a user-configured
  `from = "assistant"` or `from = "both"` catcher never fires on an echoed
  handoff.
- Memory extraction reads only `Speaker::User` turns and verifies every
  quote against the user's own transcript words, so no memory item can come
  from a handoff.

### 16.5 Self-refresh and request checks

Daniel answered on 2026-11-22 that handoffs may be written without his typed
request: “yes”, because requiring approval for session handoff is “meaningless
beurocracy”. This reverses settled item 3 of the agent-handoff scope. The
exception is limited to a refresh of the current interactive session, checked
as in §16.1; the shell session id is the chosen identity signal, not a claim
of cryptographic identity. For handoffs with a quote, the existing verbatim
check remains: the quote must be at least eight characters from one typed
turn, so a bare “yes” or a synthetic UI event alone does not pass it. The
transcript check also excludes sessions with no typed turn in their verified
clear and launch ancestry from the quote-less path. A clear and a launch both
continue the same interactive session, so a session that an interactive session
launched inherits the typed-turn standing of the session that launched it. A
rank Daniel never typed in can therefore refresh through its launch edge. This
is not a consent change: a launch is made by an interactive session for that
session's user, and the check exists only to keep synthetic sessions (drains,
managed runs) off the quote-less path. Peer messages and scheduled prompts do
not count as typed turns, and nothing is recorded as Daniel's.

### 16.6 Entries on a spoken instruction

Built in [ORB-26827] (Phase 2 of 2; scope `docs/design/agent-handoff/1_scope.md`,
Shape 6). When the user tells a session to record something (for example,
*"add that to my preferences"*) without typing `#scribe`, the agent writes
the entry itself with its own one-sentence statement and the user's exact
words as `--quote`:

```sh
scribe entry add --tag <tag> --author <name> --project <project> \
  --related session:<id> --quote '<the user's words>' --spoken '<statement>'
```

- **Eligible tags (`--spoken`).** `--spoken` writes only **non-action memory
  tags** (`preferences`, user-configured memory tags, or agent-created store
  tags in `tags.json`), excluding `handoff` and `require_evidence` tags. Passing
  `--spoken` with an action tag (`standard`, `idea`), `handoff`, or a
  `require_evidence` tag (`finding`) is refused (`not_memory_tag`):
  - `handoff` stays an agent note with its six fixed headings (§16.1–§16.3).
  - `require_evidence` tags stay agent findings backed by `--evidence` (§4.7).
  - Action tags (`standard`, `idea`) stay on their own §4.6 agent-entry
    route (with their 5-minute cancel window and consumer pickups).
  Passing `--quote` on a non-`require_quote` memory tag without `--spoken`
  keeps its existing `not_action_tag` refusal so existing CLI contracts do
  not shift.
- **Quote and redaction checks.** Reuses the same `verify_quote` check as
  `handoff` and `standard` (§4.6, §16.1): `--quote` and `--related
  session:<id>` are both required (`quote_required`), and `--quote` must be
  a verbatim span (at least `verbatim::MIN_QUOTE_CHARS` = 8 normalized
  characters) of one of the user's plainly typed turns in that session's
  transcript (`quote_not_found`; synthetic harness lines and assistant turns
  do not count; text he pasted does, only in a turn whose origin passes §4.1's guard). Works in off sessions without creating a
  session record or switching the session on. A quote that `Redactor::mask`
  would alter is refused (`needs_redaction`) so stored quotes remain both
  unredacted secrets-free text and verbatim. The shared `covering_entry`
  duplicate check (`already_covered`) still runs under the lock.
- **How the entry differs from an agent note.** An ordinary agent note
  (`entry add` without `--spoken`, including `standard` and `handoff`)
  sets `stated_by: null`, so `ask` and `search` treat the whole entry as
  `agent note (<author>)` and never cite `quote` as the user's words.
  Under `preferences` such a note has no quote, so `entry list
  --user-backed`, the skill's startup read, leaves it out and agents never
  follow it as the user's preference; a spoken-instruction entry, with the
  user's verified words, stays in. A spoken-instruction entry sets:
  - `author`: `{kind: agent, name: <author>}` (the writing agent; CLI
    writes never mint `kind: user`),
  - `content`: the agent's one-sentence statement (redacted),
  - `quote`: the user's verbatim words,
  - `stated_by`: `{kind: agent, name: <author>}` (updated to the editing
    agent if `entry update --content` changes the statement; metadata edits,
    retirement and forgetting retain the statement author),
  - `content_from`: `{kind: agent}`, `cite: null`, `said: ""`.
- **Reading back (`entry show`, `search`, `ask`) and pass isolation.**
  Because `stated_by` is set to the agent, `entry show`, `scribe search`
  and `question ask` read the entry like a marked or pass-stated entry
  (§11.1, §14.4), labelling the statement as the agent's (`agent
  (<author>)'s statement of <user>'s turn`) rather than `scribe`'s, with
  the user's words in `quote` (`The user's words: "<quote>"`). In `ask`,
  a claim whose quote lies inside `quote` is attributed to the user (`The
  user` / `[user] name`), while a claim quoting only the agent's
  statement is attributed to `agent (<author>)'s statement of <user>'s
  turn`; agent-authored entries keep the 1.0× retrieval weight of §6.7.
  Because `entry_says` includes both `content` and `quote` whenever
  `stated_by` is set, a subsequent session pass on a switched-on session
  sees the spoken-instruction entry and does not open a duplicate
  candidate proposal.
- **Skill discipline.** Unprompted capture stays with scribe's session pass
  and its proposals. The [store maintenance reference](../../../skills/scribe/references/store-maintenance.md)
  directs agents to use
  `--spoken` only on the human's explicit instruction (never unprompted)
  and replaces the old instruction to ask the human to retype with `#scribe`.

### 16.7 Continuing after a clear

The desktop app sends SessionStart with source `startup` on a clear. The
new transcript has its own session id and an opening `derived-from` record.
The hook reads up to 64 KiB from the checked transcript path, looking for
distinct session ids marked `via: clear`. A `via: launch` id can survive
several clears. Only the clear ids identify immediate predecessors. This
lookup runs for interactive Claude Code starts whose source is `startup`,
`clear`, or omitted; other source values, including `resume` and `compact`,
do not restore a handoff. If the checked transcript does not yet exist at an eligible start, the hook reports that and records a deferred check. A later typed `UserPromptSubmit` whose reply is not blocked (so its context can reach the agent) consumes that check once the transcript is readable or the child already has a continuation link or seat, reading the same ancestry and supplying the handoff and inherited seat in that turn. Blocked `/scribe` prompts and prompts while the transcript is still missing leave the deferred check pending. It does not repeat recovery if the child already has a continuation link or has held a seat. A store failure is a reply, not an error exit: a start whose marker cannot be recorded still prints its brief, memory, proposals and handoff, reports the failure, and inherits no seat; a prompt whose check fails keeps its own echoes and writes and its group capture, reports the failure, and leaves the check pending for the next prompt. Both write a failure audit line with the error's code.

For a single predecessor, the hook reads its newest active handoff. If its
mode is `continue`, that one checked body (at most 3,000 characters) starts
the new session's additional context, followed by the ordinary brief.
A `new` handoff, a legacy handoff without a mode, or no handoff leaves the
ordinary brief and recording state alone. Multiple clear ids are reported
in the user message. The hook never pairs sessions by checkout or time.

The transaction rechecks the handoff, copies the predecessor's on/off state
and stores a `continues` link on the child. A parent with no switch counts
as off. A child without a record holds the link in its switch’s
`pending_links`, even when off, with no pass scheduled until recording is
on. An explicit `/scribe on` or `/scribe off` typed before a deferred check runs
is preserved instead of inheriting the parent’s switch. Repeating a continuation
returns the body and preserves any switch change made since the link was written.

The ancestry record might not yet be visible at hook time. The user can type
`/scribe continue <handoff-id>` to select an active continue handoff. A
successful prompt supplies that body as `hookSpecificOutput.additionalContext` for `UserPromptSubmit`
and goes through to the agent. A refused selection blocks the command with
its reason. Both routes audit the write or refusal against the child id.

## 17. Session groups and seats

The approved [session label design](specs/session-labels.md) lands in parts. This section describes the shipped behavior: membership follows the label rule, while the output still shows a seat for each chain.

A group names a piece of work shared by sessions on this host. Its kind is a
label chosen by the caller. The public id is `g-<n>`.

```sh
scribe group open --title 'Release review' --kind review --project scribe \
  --related repo:scribe --quote 'open a release review'
scribe group join g-12 --author aide
scribe search 'release checklist' --group <id> --kind message
scribe group close <id> --summary '<text>'
scribe group close <id> --formation-handoff <id>@<revision>
scribe group show <id> --json
scribe group leave
```

**Project groups.** A typed `/scribe group <slug>` is Daniel's consent to
create the open project group if absent and join this session. Its title is
the slug, its kind is `project`, and its project comes from the working
directory. Open slugs are unique; group selectors and `--group` accept the
slug. A slug the configured redactor would change is refused without echoing
it, preserving stable lookup without storing sensitive text. Each session gets
a seat named for its short id and the `member` role; a taken short id falls
back to the full id, then to numbered candidates formed from the first 116
characters of the id (or the whole id when shorter) plus `-2`, `-3` and so on.
The first candidate not already held wins. For example, if a 128-character id
of `a`s has both `aaaaaaaa` and the full id taken, its first numbered candidate
is 116 `a`s plus `-2`. The `group` word is
read case-insensitively, as every control argument is (§5.1); the slug is
still checked as typed, so it must be lowercase.
The same typed line in another session joins the existing group. A session
already in a group must leave before joining another. Peer, scheduled and
harness prompts cannot give this consent. A project group has no daily close;
it remains open until `group close`. A clear continues a membership in a project
group too. Only typed user turns are stored.

**Adding past sessions.** A typed `/scribe group add <slug> <session-id>...`
adds the named sessions, each an id or a unique prefix of one, to the open
project group, creating it when absent as `/scribe group <slug>` does. It does
not enrol the session it is typed in unless that session is named. The prompt
hook recognizes the command only when it is the prompt's first line. Ordinary,
unmarked prose or pasted text that mentions the command later in the prompt does
nothing and is not refused. An explicit agent or harness origin claim or
wrapper, or a prompt opening with a markup tag, that contains a group command
is refused as `scribe: group refused — the prompt is not a typed user turn`
(`group_membership`); this refusal is audited against the typing session. The
caller's transcript must pass the provenance check before the command runs.
Under Claude Code, if that check fails, the reply is `scribe: group refused —
<reason>` (`provenance_failed`), audited against the typing session. Codex
checks its rollout before dispatch; a caller transcript failure is reported
as `scribe: not recorded — <reason>` (`provenance_failed`) with no audit
target and no cursor advance.
A named transcript that is present but fails its check instead returns
`scribe: group add refused — transcript for session <id> refused: <reason>;
nothing changed` (`provenance_failed`). That failure is audited against the
typing session, not the named session. A named session need not have been
recorded. All supported transcript providers are searched, including archived
Codex rollouts and Antigravity logs, regardless of the caller’s provider. When its transcript is still
on disk, its typed turns are stored with the selection a member's own turns get (a typed turn, not an agent
or harness turn, nor a copied history) whatever their age, and its capture
cursor is set after the last of them, so a later capture neither repeats them
nor skips newer ones. The join time is taken before any transcript is read, and once a cursor is set every turn after it is stored whatever its timestamp, so a turn appended while the snapshots were being read, though dated before the membership committed, is kept exactly once; a join that stores no earlier turns (the typed `/scribe group <slug>` join, which reads no transcript, or a session with no transcript on disk or no eligible turn in it) has no cursor and keeps its join-time cutoff. The reply says `transcript on disk, <n> typed turns
stored`. When it is not, only membership is added and the reply says
`membership only, no transcript on disk`. A transcript on disk that fails the
provenance check refuses the whole line, including an entry named for the session
whose file type is refused (a symbolic link, say), which is present, not absent,
and is never read. A session already in another group
refuses the whole line, naming each such session and its group, and changes
nothing; a session already in this group is reported and left as it is. A line
names at most 32 sessions. Claude Code blocks a valid command with
`{"decision":"block","reason":"scribe: group <slug> (g-<n>) opened|open\n  <id>: added; ..."}`.
Codex returns the reply in `systemMessage` and
`hookSpecificOutput.additionalContext`, without `decision: "block"`; its
typed command still reaches the model. Both providers audit one line per
added session, against `session:<id>`. Codex additionally audits one
content-free success outcome against the typing session when the verified
typed turn advances its rollout cursor. Audit lines carry ids and error codes
only. A non-exact id prefix must have at least four characters. A shorter
string is accepted only when it exactly names a session; otherwise it is
refused with `usage_error`.
There is no terminal command for this: no CLI path records Daniel's consent
(see "Daniel writes only through his typed prompt").

**Regrouping and metadata.** A single typed line `/scribe group move <session-id> <slug>` moves a named member to an open project group, creating the group if necessary. The old membership is removed and the new one added in one transaction; all stored turns follow, and so does the capture cursor of a member that is still captured. `/scribe group remove <session-id>` removes membership as `group leave` does: group-only turns are erased, while cataloged turns remain. Moving a member whose capture had ended, because another session continued it or its group closed, is the user’s fresh consent for that session: it is saved from the moment of the move, with no cursor. Both accept unique session prefixes. A single typed `/scribe session update <session-id> project <slug>` or `/scribe session update <session-id> title <text>` changes that recorded field without a model call. Project labels follow the existing project validation; titles are redacted. A later catalog pass can replace the title as it normally does. These lines use the same typed-turn and provenance checks as group add; peer, scheduled, harness and pasted lines do not act. Audit targets carry session ids and error codes, not field values. No terminal command grants this user consent.

**Opening consent.** The opener is the provider’s calling session
(`CLAUDE_CODE_SESSION_ID` for Claude Code, `CODEX_THREAD_ID` for Codex, or
`ANTIGRAVITY_CONVERSATION_ID` for Antigravity). For group commands without an
explicit `--provider`, composition resolves these variables in that order;
an explicit provider uses only its own variable and never falls back. Scribe
checks the supplied quote against the user’s
own words in a typed turn of its local transcript. Claude history copied
from a different session and agent-originated turns cannot authorize an
open; text he pasted into his own turn can. Codex uses host-attributed user input. The audit line
records the group, session and message ids. The user’s quoted text stays
in the transcript. Opening gives consent to store the user's typed turns of
member sessions while the group is open. Membership takes a separate join,
including for the opener. Opening also stores the opener's own typed turns from
the first line of its transcript, in the same transaction as the group, so the
line that started the day (`/formation …`, typed before the group existed) is
kept. They are the turns every group capture stores (see **Stored turns**), no
model runs, and a retried open stores nothing it has already stored. They are
group-only rows of the opener's session: they read as part of the group once the
opener joins, and `#scribe forget <session-id>` erases them. An opener
that already belongs to a group, or has been forgotten, stores none at open
(Daniel, chief's chat, 2026-11-23, ORB-27563: “let's go with that”;
[decision](./4_decisions.md#a-member-is-captured-from-the-start-of-its-own-session)). Opening a group reports any other open group ids in
that project on stderr.

**Joining and correcting membership.** A caller supplies its own agent
`--author` and the group’s full id or project slug. Every join adds the
caller as its own member and touches no other. A new member’s seat takes a
free automatic name by the project group rule, inside the write that adds the
membership, so joins that run at once each get their own, and the role
`member`. The name stays visible during the transition and grants no Formation
authority. Scribe stores no Formation link at join.

`--as`, `--role` and `--replace` are accepted from older callers and change
nothing; the command says so on stderr. A caller that passes `--as` may still
name the group by a unique prefix. A `--role` is still refused as a usage error
unless it is one line of 1-128 characters whose only whitespace is the space
between words.

A session is a member of one group at a time and occurs once in the store,
including earlier positions in a chain. Repeating a join changes and stores
nothing. A caller that Claude Code’s transcript proves was cleared from a
single session continues that session when it is active in this group, as a
start after a clear does. If that session is active in another group, the join
is a new membership and leaves it as it was. A session whose capture ended
because another continued it, or because an older build let another take its
seat, is refused with `seat_occupied` and must run `group leave` before
rejoining. Closed groups accept no new members.

A join also stores the joining session's own typed turns from the first line of
its transcript, in the same transaction as the membership, and sets the capture
cursor to the last of them (see **Stored turns**). It never stores another
session’s turns, and a transcript that is absent or fails its check joins with
no earlier turns. The join time is taken before the transcript is read, so a
join whose snapshot held no eligible turn, and so has no cursor, still stores
the first typed turn appended before the membership committed. Every join says
on stderr that the session’s typed messages are saved until it leaves or the
group closes, and that handing its work to another chat does not stop this.
`group leave` removes the caller’s membership and drops a seat when its chain
is empty. No other member starts to be captured by it.

**Continuing after a clear.** An interactive Claude Code `SessionStart` whose
source is `startup`, `clear`, or omitted reuses
[§16.7](#167-continuing-after-a-clear)’s `derived-from` (`via: clear`)
predecessor lookup once per start. When a single clear predecessor is an
active member of an open group, the hook ends the predecessor’s capture and
appends the new session to its chain under the predecessor’s author. Both
changes commit in one transaction with the admission of their audit record
against the group id. The predecessor keeps its row, stored turns and cursor, as
history. A second session cleared from the same predecessor finds it ended and
needs its own join. The hook notes the held seat in `additionalContext` (its seat and
role on one line, with control characters and whitespace runs folded to single
spaces, so a role stored before roles were bounded cannot start a line), with what is saved from then on, without
switching cataloging on or creating a session record. Repeating
`SessionStart` keeps the existing seat with no second write. A session that
another continued, or replaced under an older build, holds none: its chain row stays as history,
so `additionalContext` says it was replaced rather than naming it the holder,
and it is never appended again; it receives no join recommendation. A session
that already holds a seat is told which seat it holds. An unseated session
with no open groups gets no seat context. When open groups exist and the
starting session holds no seat for another reason (no predecessor line,
multiple predecessors, or a predecessor holding no open seat), nothing is
joined and `additionalContext` tells the session to re-run
`scribe group join`. If the seat lookup fails, the hook reports the failure
and also recommends running `scribe group join`.

**Stored turns.** Joining starts no catalog pass and creates no session record.
An explicit `group open`, `group join` or `/scribe group add` stores a session's
own typed turns from the first line of its transcript, not from its join time:
`group open` stores the opener's earlier turns, and `group join` and `/scribe
group add` the joining or named session's, by the rules below (a typed turn of
the session itself, not an agent or harness turn, a copied history, a peer message
or a scheduled prompt), and the capture cursor starts after the last of them, so
a later capture stores no turn twice. The typed `/scribe group <slug>` join and
the hook’s continuation after a clear do not backfill; they store from the time the
session joined, or the clear was verified. Once the provider persists a typed turn, the prompt or Stop hook
can store its words without a model call. Every
active member stores turns until it leaves or the group closes, also when it
handed its work to another chat. A member stops being active only when a
session cleared from it continues it. From then on nothing it types is stored,
its transcript is no longer read for the group, and its cursor stays where it
was; what it already stored stays readable until it leaves or is forgotten. It
does not become active again when its successor leaves, moves or is forgotten.
The same holds for a session that an older build let another replace on its
seat. Capture uses the pass's exclusions for
synthetic and control
turns, pasted blocks, fenced code and sensitive text, plus its store redactor.
Claude group capture records its byte position and first-seen message
identities with the turn cursor. Each hook opens and checks the transcript
before validating the file identity and bounded boundary samples and parsing
new records. Rotation, truncation and a changed boundary trigger a replay. A
member with a saved turn cursor resumes capture only after finding that
turn in the replay. Partial final records stay pending for a subsequent read.
Capture is audited: each prompt or `Stop` run that stores new turns writes one
content-free line (`target` `session:<id>`, no error code; §8), and a run that
stores none writes none. Regular cataloging
still follows the session's own switch. Explicit `#scribe` annotations keep
their usual behavior. Leaving deletes the turns stored on group consent alone.
`#scribe forget <session-id>` also works for a group member without a
catalog record. It erases the member's turns, removes that membership and
clears the derived summary. A closed group stays closed.

**Closing.** `group close <id>` checks the caller against the recorded opening
session, or the active member that continued it after a clear, directly or
through further clears, and its local
provider transcript, an accident guard against closing from the wrong session:
without a quote, a caller whose own transcript cannot be verified on this host
is refused with `group_membership` naming that session, even when its session
variable names the opener. `group evidence` applies the same check.
The proof of a clear is `group_members.cleared`, written with the member it
appends (schema version 41). An older build kept a clear and `join --replace`
alike, so the newest member of a chain it made is refused and closes with
`--quote`. A group whose opener never joined can be closed only by the opening
session itself, and a caller that is not authorized is refused even on a closed group.
`--quote '<span>'` is the one exception: `group close <id> --quote` closes the
group for a caller with no seat in it when `<span>` is a verbatim span of the
user's own typed turn in the calling session and contains the group's `g-<n>`
id as a whole word, and is at least eight characters long after normalization.
The quote is checked as `group open` checks its consent
(`GroupConsent::verify`), for every caller, so a refused quote fails even for
the opener. The verified consent is bound to the canonical group id it was
checked for and to closing, not opening: the command resolves the id or slug
once, and the store refuses consent for another group or for opening, at the
first check and again before the commit, so a slug reused after a close or a
concurrent reopen cannot apply an old request to the replacement group. The
user's explicit ask satisfies the accident guard. The caller
takes no seat, and the success audit names the consenting message id, as `open`
does. Without a quote the rule above applies unchanged. `group evidence` reads up to 16 recent active handoffs and 32 recent stored user turns, clipped per source, and returns a digest without an audit or write lock. The closer drafts a summary and supplies it with `--summary` (or `--summary -` on stdin), or explicitly selects `--no-summary`. `--if-evidence` checks the digest in the close transaction. The summary is redacted and must be 1–4,000 characters before and after redaction; related references are appended; optional `[instructions] group_summary` guidance is returned by `group evidence` as `instructions`, as written, with no `{user}` placeholder expansion. The closing
timestamp, summary and success audit commit together. If store cleanup fails
after that commit, the CLI reports the cleanup error and the committed success
audit remains the sole audit for the attempt. Once admitted, a refusal or
transaction failure leaves the group unchanged and records a failure audit. A
`store_too_new` compatibility preflight refusal happens before admission and
has no audit effect. An already closed
group returns its current record unchanged to an authorized closer, without the
transcript guard; `group evidence` returns
`{"id", "closed": true}` for it.

**Linked close.** When Formation closed a group opened with this group's id,
`group close <id> --formation-handoff <group>@<revision>` records which handoff
that was: the Formation group's id and its final revision
([session labels §2](./specs/session-labels.md#2-commands-and-the-one-handoff)).
The closing time, the reference and the success audit commit together, or none
does. The reference takes the place of a summary: the summary options are
refused beside it, and no text is written. Its shape is checked before the
command runs and its group must be this group's `g-<n>` id. Scribe never calls
Formation, so it does not need it installed. The stored reference is what the
closer stated, not evidence that Formation closed the group. A closed group without a reference takes one from the same callers, and
its closing time and summary stay. The same reference again changes nothing. A
reference to another group, or one that differs from the recorded one, is
refused with `group_handoff_conflict`. Leave and forget do not erase it: it
names no session and holds no text.

**Reading.** `group show <id>` and `group list --json` include related
references, seat names and roles, transcript ids in join order, the newest
active handoff id across each chain, and any retained closing summary. The
`group list` table is short on purpose: id, title, kind, project, opened,
closed and a count of seats, with only the title cut to a terminal's width;
the rest is in `group show`. Read a handoff with `entry show <id>`. `search`, `entry list` and
`session list` accept `--group <id>`, which limits candidates to recordings
associated through the group's member sessions. Use `search --kind message`
to find their stored turns. The project brief shows its most recently opened group
and its closing summary when available.

## 18. Decisions and open items

Designed in [ORB-27638] and approved by Daniel on 2026-11-23. The
records, `entry add` and decision corrections are implemented in
[ORB-27655] (format 31), and the settling verbs (`entry answer`, `entry
close`, `entry list --state`, the derived `state`) in [ORB-27656]. The
sequence in §18.11 tracks the remaining delivery. It reverses, for
decisions that outlive one task, the 2026-11-20 choice that scribe ships no
decision tag ([4_decisions.md](./4_decisions.md#decisions-that-outlive-a-task-are-scribe-records-and-open-items-wait-for-daniel-in-scribe)).

Daniel, chief's chat, 2026-11-23 (quoted on [ORB-27563]):

- “I think we should add back "decision" tag - and try to capture all
  important decisions. not just my decisions, but big decisions made by
  chief as well. better if we include rationale, or make rationale
  required.”
- "I think we can use scribe to record open items for me, with options and
  the recommended one. I will periodically check with scribe on open items,
  where the scribe will record the decision and mark it closed."
- To the chief's design: "File and trial".

The need under both: he could not pick out of the chief's messages what was
needed from him, and scribe could not return a decision that sat only in a
skill or a chat ([ORB-27561]).

### 18.1 What the trial showed

The trial ran from 2026-11-23T23:02Z with no new code: two tags registered in
the store (`decision`, alias `decisions`; `open-item`, aliases `open-items`
and `ask`), and the procedure in the constellation repository's formation
skill ("Decisions and open items (trial)"). Read at 2026-11-23T23:15Z:
14 `decision` and 6 `open-item` entries, from three sessions (the chief, the
orbit captain, the scribe captain).

| What happened | Entries | What it means for the design |
|---|---|---|
| Eleven decisions and four items were written in one batch at 23:02Z by the chief, from earlier in the day | decision-1…11, open-item-1…4 | Writing after the fact works when the session still has the chat; the write is cheap. |
| Daniel's words are quoted in prose; nothing checked them against what he typed | decision-1…11, 14 | A quote must be checked, as `standard` and `handoff` quotes are (§4.6, §16.1). |
| The fields drifted within the hour: "Options shown" and "Options seen", no topics on 12–14, no session on decision-14, rationale written as "Rationale:", "(agent decision, rationale: …)" or "Why:" | decision-3, 7, 12, 13, 14 | A shape kept by a skill alone drifts at once. The fields that `brief` and the checks read must be typed. |
| An answer was appended to the item's body (`ANSWERED <time>: "<words>" (where)`) and closing was a retirement with a `closed:` reason | open-item-6, open-item-4, open-item-3 | `retired` is overloaded: it means both closed and withdrawn. Answered and closed need their own states. |
| Two items had no options: Daniel's own action, not a choice | open-item-3 (restart the dashboard), open-item-4 (type the close line) | An item is either a choice or an action for him. |
| open-item-4 was answered and closed, and decision-14 was written for it, citing the item | open-item-4 → decision-14 | The answer and the lasting decision are two records, linked. |
| open-item-6 was answered with a new standing rule ("don't write new test cases during task execution without explicit approvals or instructions") and closed; no decision was written | open-item-6 | The one-mechanism design lost a standing rule within six minutes. Closing must say whether a decision came of it. |
| Most decisions had no open item before them: grants and rules Daniel gave unasked, and agents' own decisions | decision-1, 3, 10, 12, 13 | A decision is not always an answered item. |
| The answer to open-item-5 has to be typed in a named session's chat, because auto mode there refused a relayed approval | open-item-5, decision-12 | The limit in §18.8 is real and an item must say where to answer. |
| `scribe search 'operator authority'` returned decision-1 and decision-2 first | — | Search and `ask` need no new retrieval; they need to label the record. |
| The session brief showed no open items | every session start | The count Daniel asked to see does not exist yet. |

The trial also found a name collision: the standards plugin's decision
intake ([ORB-25162], plugin 0.11.0) reads a `decision` action tag through the
scribe relay (`operations/jobs/scribe-relay/relay.py`, `TAGS`) and files one
drafting task per entry. No pickup is recorded for any trial entry, so it has
not consumed them; §18.10 resolves it before anything ships.

### 18.2 Two records, linked

- **A decision** records a choice that outlives one task: a standing rule, a
  grant of authority, a policy, or a design choice with no other home
  (§18.9). It says who decided, what, the options when there were any, why,
  and the record.
- **An open item** records that something waits for Daniel: a question with
  its options and the recommended one, or an action that is his to take. It
  has a life (open, answered, closed) and is read by him and the aide.

They are two records because they have different readers and lives. An item
is a queue entry that should leave his view once carried out; a decision is a
reference that `ask` cites for months. An answered choice that settles
something lasting is **closed by naming the decision** written for it
(`--decision`); one that settles nothing lasting is closed with a note saying
why. A completed action item can close without an answer or lasting decision,
with a note recording what was done. An item never turns into a decision in
place, so its id stays valid in every message and handoff that named it.

A choice about one piece of work stays on its Orbit task, with Daniel's words
quoted, as [ORB-25980] decided. Neither record replaces that.

### 18.3 The decision record

`decision` ships as a memory tag (not an action tag; aliases `decisions` and
`dec`). Its entries are agent-written through `entry add`. A `#scribe
decision:` marker is refused, as a `handoff` marker is: a decision is
written by the session that carries it out (§16.1).

```sh
scribe entry add --tag decision --author <model> --project <project> \
  --decided-by user --quote '<his words>' \
  --related session:<where he typed> --related task:<record> \
  [--option '<option>' ... --recommended <n>] [--reason-quote '<his reason>'] \
  [--supersedes decision-<n>] [--settles open-item-<n>] \
  '<what was decided, and its scope>'

scribe entry add --tag decision --author <model> --project <project> \
  --decided-by <session name> --rationale '<why>' \
  --related session:<id> --related task:<record> \
  [--option ... --recommended <n>] [--supersedes ...] [--settles ...] \
  '<what was decided, and its scope>'
```

Stored as an entry with one new object, `decision` (format bump, §18.7):

| Field | Meaning | Check |
|---|---|---|
| `content` | What was decided and its scope, in the writer's words | required |
| `decision.decided_by` | `user`, or the session name of the agent that decided (`0-chief`, `orbit-0-capt`) | required |
| `quote` | Daniel's words that decided it | required when `decided_by` is `user`; verbatim (below) |
| `decision.rationale` | Why the agent decided so | required when `decided_by` is an agent; refused when it is `user` |
| `decision.reason_quote` | Daniel's reason, only when he stated one | `user` only; verbatim (below) |
| `decision.options` | The options shown, each in full | 0, or 2 to 6 |
| `decision.recommended` | The option recommended (1-based) and by whom, as written | only with options |
| `decision.supersedes` | The decision this one reverses | active `decision` entry |
| `decision.settles` | The open item this one answers | `open-item` entry |
| `related` | The record: at least one `task:`, `pr:` or `repo:` reference, and the session Daniel typed in when he decided | required |

- **Verbatim.** `--quote` and `--reason-quote` are checked as `--quote` is
  for `standard` and `handoff` (§4.6, §16.1): a verbatim span of a typed
  turn of Daniel's in one of the entry's `session:` references, found on
  this host. His short answers ("agreed", "yes", "1") are under the
  eight-character minimum, so a quote shorter than eight characters passes
  only when it is a whole typed turn. A captain recording his words typed in
  the chief's chat names the chief's session. A quote that cannot be found
  is refused (`quote_not_found`); the decision is then recorded on its task,
  as before.
- **His reason is never invented.** The store cannot know whether he gave a
  reason, but it can refuse a reason he did not type: a `user` decision
  takes no `--rationale`, only `--reason-quote`, which must be his words.
  That turns the trial's skill rule into a check.
- **An agent's rationale is required.** `decided_by` other than `user`
  without `--rationale` is refused (`rationale_required`).
- **Reversal.** `--supersedes decision-<n>` writes the new entry and, in the
  same transaction, sets the older one `superseded` with `superseded_by`. An
  agent cannot supersede a decision Daniel made: superseding a `user`
  decision requires `decided_by: user` (`supersede_user_decision`). A
  trial decision with no typed decider also requires a user reversal. The
  `entry supersede` command follows the same rule: it refuses an agent
  decision or non-decision replacement for either kind of decision unless
  Daniel's instruction is supplied; a replacement that is itself a user
  decision is compatible. The
  older entry stays readable (`entry show`), and `ask` stops quoting it, as
  for every superseded entry ([4_decisions.md](./4_decisions.md#superseded-and-stale-entries-are-hidden-not-removed)).
- **Size.** At most 3,000 characters across content, options, rationale and
  quotes, so one record fits on one screen (`decision_too_long`), as a
  handoff does (§16.2). The longest trial entry was 910.
- **Corrections.** `entry update` edits content, options and rationale.
  `decided_by`, the quotes and `supersedes` are fixed once written: a wrong
  one is retired and written again.

### 18.4 The open-item record

`open-item` ships as a memory tag (aliases `open-items` and `item`; the trial
alias `ask` is dropped, because it is a verb of scribe's own). Its entries are
agent-written. One open item is written by the chief or a captain the moment
something waits for Daniel.

```sh
scribe entry add --tag open-item --author <model> --project <project> \
  --asked-by <session name> --blocked '<what waits meanwhile>' \
  [--option '<option in full>' ... --recommended <n> --why '<why>'] \
  [--answer-in any|session:<id>|hand] \
  --related session:<id> --related task:<record> \
  '<the question, or the action that is his>'
```

| Field | Meaning | Check |
|---|---|---|
| `content` | The question, or the action that is his to take | required |
| `item.asked_by` | The session name that asks | required |
| `item.options` | Each option in full | 0 (an action for him) or 2 to 6 (a choice) |
| `item.recommended`, `item.why` | The recommended option and why | required with options |
| `item.blocked` | What waits meanwhile; `nothing` is an answer | required |
| `item.answer_in` | `any` (default); `session:<id>` when only that session's chat can carry it (auto mode, §18.8); `hand` when it is his own act (permission settings, credentials, a host) | |
| `item.answer` | `{words, session, at, recorded_by}` | set by `entry answer` |
| `item.closed` | `{at, by, decision?, note}` | set by `entry close` |

**States**, derived from the fields and shown as `state` by `entry list`,
`entry show` and `--json`:

| State | Entry status | Set by |
|---|---|---|
| `open` | active, no answer | `entry add` |
| `answered` | active, with `item.answer` | `entry answer`, by the session he told |
| `closed` | retired, with `item.closed` | `entry close`, by the asker once carried out |
| `withdrawn` | retired, no `item.closed` | `entry retire`: the question went away or was wrong |

**Answering.** The session Daniel answers in records his words:

```sh
scribe entry answer open-item-<n> --author <model> \
  --quote '<his words>' --related session:<where he typed>
```

The quote is checked as in §18.3, short whole turns included, and the
latest typed turn holding it gives the answer's time. It is his
answer, so `ask` and `entry show` attribute it to him. Until the item
closes, a later answer replaces an earlier one (he may change his mind
before the asker acts). A typed turn older than the stored answer changes
nothing, and so does a replay of the stored turn (same words, same session,
same time); a later turn holding the same words moves the answer to its time.
An action item (no options) may be answered too ("done", "not now"), or closed
without an answer once the asker sees it done. An item whose `answer_in` is
`session:<id>` can still be answered elsewhere, and an answer the store keeps
is recorded. The reminder that the answer must also be typed in `session:<id>`
for that session's auto mode to accept the action (§18.8) follows the answer
the item retains after the write, not the session the command names;
`--related` only scopes the search for the quote. So a retained answer from
another session gives the reminder, including on a replay of it, and a
retained answer from `session:<id>` gives none. With a newer retained answer
from `session:<id>`, an older answer from another session is neither recorded
nor warned about: the later answer stands unchanged.

Forgetting the session he typed the answer in erases the answer (`item.answer`
becomes empty) from the live entry and from any archived copy, since it holds
his words and that session's id; an unsettled item then reads as open again,
and every other record is kept. A forgotten session takes no answer: the
check runs again inside the write, so an answer racing the forget cannot
restore what it erased.

**Closing.** The asker closes a choice after answering it and carrying out its
result, or closes an action once the action is complete:

```sh
scribe entry close open-item-<n> --author <model> \
  [--decision decision-<m>] [--note '<why no decision, or what action was done>']
```

- Supply at least one of `--decision` or `--note`. A choice item cannot close
  while unanswered (`not_answered`). If its answer yields no lasting
  decision, `--note` is required and says why; if it yields a decision,
  `--decision` names that decision.
- An action item (zero options) can close without an answer once the asker has
  confirmed the action is complete. When no lasting decision resulted,
  `--note` is required and records what was done. This note is valid for an
  action item even when no answer or decision exists; the skill must not
  restrict it to choices about one task. If the action also yields a lasting
  decision, `--decision` names it and an optional `--note` can record what
  was carried out.
- `--decision` must name an active decision that `--settles` this item, so
  the link is two-way. When `--decision` is given without `--note`, the note
  reads `settled by decision-<m>`.
- Answered is not closed: his words stand on the item until the asker acts,
  and the brief keeps showing it as `answered`.
- `entry answer` and `entry close` refuse any entry not under `open-item`
  (`not_open_item`) and a closed or withdrawn item (`item_settled`). A
  `--decision` that is not an active decision settling the item is
  `invalid_decision`.

Daniel's 2026-11-23 words had scribe "record the decision and mark it
closed" when he checks in. The aide does record both in that turn when it can
carry the answer out itself; when another session must act, it records the
answer and the asker closes. Keeping `answered` apart from `closed` is what
lets him see that his answer has not yet been acted on.

### 18.5 Where they show: `brief`, the hook and `search`

**`scribe brief`** gains a part after `## Last group`:

```text
## Open items
- open-item-1 · open · orbit-0-capt · ORB-27562 · dk-server-1 is unreachable over ssh and is not on Orbit 79250ad4 (dk-…
- open-item-2 · open · 0-chief · ORB-27561 · hand · Allow rules for the formation's operator commands …
- open-item-5 · answered · orbit-0-capt · ORB-27591 · session:789dbe82 · ORB-27591 is held proposed on a pilot warning …
```

| Line | Order | Cap |
|---|---|---|
| `- <id> · <state> · <asked by> · <first task> · [<answer_in> · ]<content cut to 120 chars>` | `open` before `answered`, oldest first in each | 10 lines in all, open and answered together; then `(+<n> more: scribe entry list --tag open-item --state open --state answered [--review-project <project>])`, where `<n>` counts the open and answered items left out |

It lists open and answered items of every project, because what waits for him
does not depend on the session's checkout; there are few. An empty part prints
`(none)`. The overflow command shell-quotes the selected project when needed
and attaches a dash-leading value with `=` so it can be replayed in a POSIX
shell. `--json` adds `open_item_count` for the total and caps `open_items` at
ten; when the total exceeds the array length, expand through the same list
command with `--json` and pass the non-null selected project literally as one
`--review-project=<project>` argument (when shell-quoting, escape each
embedded `'` as `'\''` inside single quotes and keep `=` for dash-leading
labels), then order `open` first, by parsed `created` instant ascending within
each state, and by `EntryId` ascending on equal instants. It adds `open_items: [{id, state, asked_by, task, answer_in,
question, review_proposals}]`; `review_proposals` lists the open proposals
an open question of the selected project links (§15.4, **Claim review at
startup**), `[]` otherwise. Decisions are not on the page: they remain
entries that `search` and `entry show` can return.

**`SessionStart`'s `systemMessage`**, the line for the user beside "N
proposals to review", adds "N open items for you" when there are open items,
and nothing when there are none. This is the count the chief's design asked
for.

**`entry list --tag open-item`** gains `--state open|answered|closed|withdrawn`
(repeatable), and a `state` column. Daniel's periodic check is the aide
running `scribe entry list --tag open-item --state open --state answered`.

**`scribe search`** needs no new retrieval; the trial's search returned the
right entries. Each hit is labelled: `decision-1 (decision, by the user)`,
`decision-12 (decision, by orbit-0-capt)`, `open-item-5 (open-item,
answered)`.

`search` returns matching decision and open-item entries as records; it does
not produce a model answer. Hidden entries remain excluded unless the caller
passes `--include-hidden`. An open item is a question that waits for a
response, not a settled decision.

### 18.6 Who writes what

| Act | Who | How |
|---|---|---|
| Write an open item | the chief or a captain, when something waits for Daniel | `entry add --tag open-item` |
| Tell Daniel | the same session | its message carries the outcome and one line, `open-item-<n>`, not the options again |
| List his items | the aide (or any session he asks) | `entry list --tag open-item --state open --state answered`, beside `orbit attention`'s decision requests (§18.8) |
| Record his answer | the session he typed it in | `entry answer` |
| Carry it out and close | the asker | the work, then `entry close` |
| Write a decision | the session that carries it out, unasked | `entry add --tag decision`, in the same turn as the act |
| Reverse a decision | the session that carries out the reversal | a new decision with `--supersedes` |

The session pass never writes either kind: a decision is written on purpose,
never mined (§15 catchers do not apply). Routines and Orbit runs write
neither: the skill's rule for agent action entries holds, only an
interactive session Daniel is in.

### 18.7 Store format

One format step adds two optional objects to an entry, `decision` and
`item`, as `handoff_mode` was added in format 28 (§16.1), and the matching
SQLite migration. JSON gains fields and renames none (STD-01 R10).

**The trial's entries** stay as they are: entries under the same tag names,
without the new objects. They are listed, searched and shown; their state is
derived from their status (active → `open`, retired → `closed`), and `entry
answer` and `entry close` accept them. The shipped tag definitions replace the
store registrations of the trial (`tags.json`), and `tag list` shows them as
shipped. No entry is rewritten.

### 18.8 Limits

- **Orbit decision requests stay in Orbit.** A decision request is already
  Daniel's queue there, with its own options and answer. No open item copies
  one. `brief` reads scribe's local entries and does not show Orbit decision
  requests. The removed `ask` command used to search Orbit tasks; current `search`
  reads scribe records and does not search Orbit tasks. The aide reads `orbit attention` and lists both, side by
  side, when he checks in. An open item may name a request's id in its text.
- **An answer in scribe is not an approval in another session.** The app's
  auto mode reads only each session's own chat. An answer recorded by the
  aide does not let a captain's session run what its auto mode refused; the
  item's `answer_in` says where he must type it, and a sergeant never passes
  a denied action up to its captain (decision-12). An item about permission
  settings is `hand`: no session edits them on a relayed word.
- **The checks are only as good as the transcript.** A quote is checked on
  the host that holds the session's transcript. A decision Daniel typed on
  another host is recorded on its task.
- **Nothing is mined.** A decision no session wrote is not in scribe. The
  skill makes the write part of carrying a decision out; the trial showed it
  happening, and nothing else in this design catches a miss.

### 18.9 What of [ORB-25980] stands

- A choice about one piece of work is still recorded on its Orbit task, with
  Daniel's words quoted. It is not a `decision` entry.
- A design decision about a repository's code is still recorded in that
  repository's `4_decisions.md`. scribe records only a short pointer
  decision for it, when Daniel or an agent of the formation made it: the
  statement, who decided, and the `4_decisions.md` entry in `related`
  (`doc:<repo>/<path>#<anchor>`, a new `related` kind), so that a `search` across the shared scribe store can find it.
  The context and the alternatives stay in the doc. (decision-8 of the trial
  copied ORB-27633's entry instead.)
- The session pass still proposes no decisions.
- What is reversed: a decision that outlives a task and has no other home
  (a grant, a standing rule for sessions, a provider or policy choice) is a
  shipped scribe record, not a preference and not a line in a skill.

### 18.10 The skill

The scribe skill's [`references/decisions.md`](../../../plugin/claude-code/skills/scribe/references/decisions.md)
now carries §18.2–§18.6 as instructions:

- when an item is written, its fields, and that the message to Daniel then
  names only `open-item-<n>`;
- recording his answer with his exact words and where he typed them;
- closing only after carrying out, and naming the decision or saying none
  lasts;
- writing a decision in the same turn as the act, his words for his, a
  rationale for an agent's, his reason only when he gave one, and a new
  record to reverse;
- the two limits of §18.8.

The [skill router](../../../plugin/claude-code/skills/scribe/SKILL.md)
points agents to this page when managing open items or decisions that
outlive their task. The formation skill in the constellation repository
replaces its trial section with a pointer to that reference, keeping only
formation roles (the aide lists; the chief and captains ask).

**The intake collision.** The standards plugin's decision intake keeps its
purpose under another tag name, `design-decision` (one `TAGS` entry in the
plugin and in the scribe relay, and its `[tags.design-decision]` action
declaration). `decision` then means only this record, and a `decision` entry
never files a drafting task. This must land before the relay runs against a
store with shipped decisions.

### 18.11 Implementation, in order

1. **The intake rename** (constellation, standards plugin and scribe relay):
   `decision` → `design-decision` in both `TAGS` lists, the action-tag
   declaration and the plugin's tests. First, because the trial's entries
   already sit under `decision`.
2. **Records, built** (scribe, [ORB-27655]): ship `decision` and `open-item`; the format step and
   migration; `entry add` flags, the checks of §18.3 and §18.4 (verbatim with
   short whole turns, rationale and reason, options count, supersede rules,
   size), the marker refusal, the `doc:` related kind; goldens.
3. **Settling, built** (scribe, [ORB-27656]): `entry answer`, `entry close`, `entry list
   --state`, the derived `state`; refusals; goldens.
4. **Reading, built** (scribe, [ORB-27657]): the `## Open items` brief part and JSON, the
   `systemMessage` count and `search` labels.
   `ask` attribution was removed with `ask` in [ORB-27911]; `search` returns matching decision and open-item entries (§18.5), with no open-item exclusion.
5. **Skill, built** (scribe): [the decisions reference](../../../skills/scribe/references/decisions.md)
   and its router line in the [skill](../../../skills/scribe/SKILL.md).
6. **Formation** (constellation): the trial section becomes a pointer; the
   aide's check-in lists open items beside `orbit attention`.

## 19. Replacing the five model callers with Orbit jobs and CLI primitives (approved)

Drafted on [ORB-28068] after Daniel answered `open-item-19` with `"let's go with A"` on 2026-11-24 (`23:45Z`): draft the replacement design for his approval first, and delete the five callers only after he approves it. Daniel answered the four questions of [§19.7](#197-decisions-on-the-open-questions) and approved this section on 2026-11-25 in the chief's chat, to "Approve section 19 with your four answers, so the scribe captain can build it?": "Approve" (quoted on [ORB-28109]). The approval carried one condition: the section uses `agent_invoke` activities, as his words on [ORB-27911] say, or states why `agent_loop` is needed. [§19.2](#192-core-split-deterministic-scribe-boundary-vs-orbit-agent_loop-jobs) states it. The five callers are deleted last, once their jobs are in place ([§19.5](#195-deletions-and-configuration-migration-after-approval)).

### 19.1 Scope and starting boundary

Following [ORB-27911] (`ask`, the tmux popup, and the model steps in `Stop` and `consistency scan` removed), the five original callers invoked a model in-process through `crates/scribe-core/src/providers/` (`Models`, `ClaudeCliModels`, `cli/codex.rs`, `models.rs`):

| Caller | App flow | Current trigger | What the model produces |
|---|---|---|---|
| `session pass` | `app/session/pass/run.rs` | `scribe-session-pass` routine (`*/5 * * * *`), `scribe session pass` | `SessionAnswer` (and `SessionHeader` on length retry) per window |
| `session catalog` | `app/session/catalog.rs` -> `run_catalog` | `scribe session catalog <id> --author opus` (note: `/scribe catalog <id>` only writes the switch) | `SessionAnswer` (and `SessionHeader`) for each window of the named session |
| `memory refresh` | `app/memory/refresh.rs`, `app/memory/verb.rs` | `scribe-memory-refresh` routine (`0 5 * * 0`), `scribe memory refresh` | `ProfileAnswer` (`profile.md` + promoted `milestones`) |
| `group close` summary | `app/group/close.rs`, `app/group/verb/close.rs` | `scribe group close <id> [--quote '<span>']` | 1–4,000-character closing summary from `CloseEvidence` |

All other paths (`UserPromptSubmit`, `Stop`, `SessionStart`, `SessionEnd`, `consistency scan`, `search`, `brief`, `entry`, `mark`, `proposal`, `tag`) already call no model.

### 19.2 Core split: deterministic `scribe` boundary vs. Orbit `agent_loop` jobs

Daniel's direction ([ORB-27911]):

> "scribe should just be a cli tool, exposing tools for agents to query/update. Any operations that require agent invocations (e.g. session pass; delete \"ask\" entirely, not needed) should be executed as orbit jobs with agent_invoke activities, passing the transcript data or whatever."

**Why `agent_loop`.** Orbit has no `agent_invoke` activity. The name belonged to the `orbit run agent` command, the `orbit.agent.invoke` tool and the worker behind them, which were removed on Daniel's direction of 2026-11-07 ([ORB-20383], `codebases/orbit/docs/design/operations-as-data/4_decisions.md`, "Agent invocation and explorer removed"). An Orbit activity is `agent_loop` or `deterministic`, and a plugin activity is `agent_loop` or `plugin.tool_call` (`codebases/orbit/docs/design/plugins/1_scope.md`). Despite its name, `agent_loop` is one CLI agent invocation: since [ORB-10801] the provider owns its turn budget, `max_iterations` is inert, and only `wall_clock_timeout_seconds` bounds the call (`crates/orbit-types/src/workflow/activity_job/activity_v2.rs`). With `tools: []` and an output schema, each step below is a single invocation that returns one JSON answer, which is what Daniel's words ask for. The `loop:` in the jobs is the job's own iteration over windows, not the activity's.

Each model activity includes its result JSON Schema and an example in its instruction. Orbit's `output_schema_json` declaration alone is not model input. Contract tests compare the instruction to that declaration and exercise the apply answer types; the Codex package mirrors the canonical activity files.

The [architecture spec](./specs/architecture.md) assigns model execution
to Orbit. Scribe prepares and applies the work and prints the job command
when an operator needs to run it. The [update decision](./4_decisions.md#scribe-update-runs-supervised-children)
documents the supervised children of `scribe update`. Each operation that
previously called `Models` follows this prepare, reason and apply flow:

```text
+-----------------------------------+       +--------------------------------------+
| 1. prepare (deterministic)        |       | 2. reason (Orbit agent_loop)         |
| plugin.tool_call / CLI            | ----> | fsProfile: reviewer, tools: []       |
| - provenance & transcript reads   | JSON  | - receives bounded prepared JSON     |
| - windowing, triggers, exclusions |       | - no direct scribe.db / file access  |
| - captures optimistic basis       |       | - returns structured JSON envelope   |
+-----------------------------------+       +--------------------------------------+
                                                               |
                                                               v  JSON answer
                                            +--------------------------------------+
                                            | 3. apply (deterministic)             |
                                            | plugin.tool_call / CLI               |
                                            | - budgets, headings, verbatim quotes |
                                            | - redactor, finance/sensitive gates  |
                                            | - pass::repair (on final retry)      |
                                            | - checks basis / updated / seals     |
                                            | - atomic scribe.db commit + audit    |
                                            +--------------------------------------+
```

This boundary preserves every security and correctness guarantee of the former in-process callers:

1. **No raw store or transcript writes by the agent.** The `agent_loop` activities run with `fsProfile: reviewer`, `require_response_envelope: true`, `on_denial: terminate`, `output_schema_json` matching the existing contract schema, and no tool grants (`tools: []` plus a `tool_disallow_list` covering all mutating Orbit tools). They never read `scribe.db` directly, never read raw transcripts outside the bounded prepared window, and never bypass provenance checks.
2. **Offline plugin backend (`network: none`).** Once `scribe` stops spawning `claude` and `codex`, `plugin/.orbit-plugin/plugin.yaml` removes `claude` from `requires.programs` (keeping `[scribe]`), narrows `permissions.network` from `any` to `none`, and empties `permissions.env_pass` (no `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY`, or `OPENAI_API_KEY` enters `scribe plugin call`). `permissions.fs` retains `read: ["{{config.root}}", "{{config.transcripts}}", "{{config.codex_home}}", "{{config.antigravity_home}}"]` and `write: ["{{config.root}}", "{{plugin_state}}"]` so the deterministic `plugin.tool_call` steps continue to read transcripts and commit to `scribe.db` on any host.
3. **All verification remains deterministic code.** Verbatim term and candidate quotes, `own_span` and trigger-admission rechecks, `Pinned` body equality apart from trailing whitespace (newline, carriage return, space, tab), `profile::check` entry-link and sensitive gates on the generated sections only, sealed-segment immutability, redaction, memory journals, and admission of audit starts all execute inside `apply` under the `scribe.db` write transaction.
4. **Pure preparation and validation in `scribe-tools`.** Per [specs/architecture.md](./specs/architecture.md#scribe-tools), the pure request-serialization shapes (`SessionRequest` / `SessionHeaderRequest` / `ProfileRequest` payloads) and pure answer-shape / repair helpers live in `scribe-tools`, while store-coupled load/commit flows live in `app/{session,memory,group}/`.

### 19.3 Replacing each of the five callers

#### 19.3.1 Shared session distillation (`session pass`, `session catalog`)

`session pass` and `session catalog` share the same per-window schema and validation pipeline (`pass::request`, `pass::check`, `pass::compression_request`, `pass::repair`, `pass::record`), differing in session selection, segment `origin` (`pass` vs `catalog`), and switch settlement (`Settle` vs `CatalogLive`/`CatalogFinal`); both request claims (including configured write catchers, whose windows can write entries) and memory.

Accordingly, `plugin/.orbit-plugin/` defines two shared `agent_loop` activities:

- `scribe_session_distill`: takes one prepared `SessionWindowInput` (bounded `previous` header + open segment + sealed table of contents, `linked` summaries, `messages` up to the configured `[catalog] window_messages` (default 40) messages / `[catalog] window_chars` (default 15,000) characters, `topics`, `terms`, optional `candidate_turns`/`candidate_rules`/exclusions, optional `memory_now`/`memory_pending`, `budgets`, `final_pass`, `user_noun`, and optional `correction`), with `output_schema_json` set to the `SessionAnswer` schema (making `memory` and `signal` empty/optional when `memory` is `false`).
- `scribe_session_header_compress`: takes `SessionHeaderRequest` (`title`, `summary`, `goals`, `next`, `budgets`, `correction`) and returns `SessionHeader` (`SESSION_HEADER_SCHEMA`) when the only defect is a header budget overrun.

Why window-by-window in a job `loop:`: window $k + 1$ reads the `previous` record, `scribed_through` cursor, open segment, `memory_pending` candidates, and remaining `candidate_slots` / per-tag write allowances (`written_by_tag`) committed by window $k$.

#### 19.3.2 `session pass` (`scribe-session-pass` job and routine)

The `scribe-session-pass` routine (`*/5 * * * *`, seeded `enabled: false`, `policy.overlap: forbid`) targets the multi-step workflow job `scribe-session-pass` (`max_active_runs: 1`).

1. **Iteration (`loop`, `max_iterations: 25`, `break_when: "{{ steps.prepare.output.done }} == true"`):**
   - **`prepare` (`plugin.tool_call`: `scribe.session-pass-prepare`)**:
     - Takes optional `{sessions, resolve, max_sessions: 5, deadline_epoch_s}` (and tracks per-run window/session budget in its input or `remaining` cursor).
     - Starts no session or window once 50 s (`PASS_START_BY_SECONDS`) have passed since selection, or after an earlier `deadline_epoch_s`. The run's first window always starts. Known work left in the run counts in `remaining`.
     - Admits up to `MAX_PER_RUN = 5` distinct switched-on sessions whose retry delay has elapsed. A hook's due flag admits the session as before, including its final pass. For an unmarked session with an open record or no record yet, the first prepare checks for conversation past `scribed_through`. Named sessions keep their explicit selection and bypass retry backoff. A due session that an automatic selection found with no transcript or message waits likewise, for the time §5.3 gives, and counts as remaining.
     - The catch-up scan checks at most 64 unmarked crewed transcripts and 64 unmarked uncrewed transcripts per run (at most 128 total). Uncrewed hits count as remaining but are never scheduled and do not displace crewed probes. It opens each through the provider's provenance checks and reads at most 256 KiB from the tail, plus at most 64 KiB from the opening Codex metadata. It considers complete records and uses the same conversation filters as the pass. A visible cursor uses transcript order. When the cursor is outside the tail, only messages newer than its stored segment endpoint (or the record's last write if it has no segment) supply evidence. A session without a cursor can qualify with any conversation in the tail. The bounded probe can miss turns outside its sample, for example behind an oversized trailing tool record.
     - When either queue has more than 64 candidates, prepare saves its last checked short session number independently and the next run continues after it, wrapping around. A missing or unreadable transcript produces a warning with its session id and code and does not qualify. Each Claude or Codex batch lists the transcripts in one walk: a session id named by several transcripts is skipped as ambiguous without blocking the others, and a listing failure (a read error or the 100,000-entry cap) skips that provider with one warning instead of repeating the walk for each candidate. Across hook-marked and discovered sessions, the least recently recorded goes first, using switch-on time before the first record and the session id to break ties. A growing live session moves back after making progress. The model-free `session pass` CLI previews this selection without advancing the scan position. [Decision](4_decisions.md#session-passes-catch-up-after-hooks-miss-turns).
     - **Model-free short-circuits**: a hook-marked or named session with no transcript or messages yet can still return `waiting`, and one with nothing after `scribed_through` can settle as `unchanged` or finalize. A catch-up hit must still contain new conversation on the normal full read before it starts an `agent_loop`. The probe does not set the due flag.
     - Otherwise returns `{done: false, needs_model: true, basis, window_request, cursor}`. The basis records the session id, control switch, record revision, window endpoint, transcript digest and the stems of the `now` items the request listed (§15.5): apply keeps only those, so a close may name only an item the model was shown, and an item another session added since prepare is not closable by that answer. The cursor carries admission, remaining claim and memory slots, and a catalog run's selection (author and project). Both are sealed: prepare refuses a continuation whose cursor no longer matches its seal, names more sessions than the selection admits, or is paired with a `catalog` selection other than the one the cursor carries (and re-checks a catalog run's author, single named session and catalog switch on every continuation). The failure tool refuses a changed basis. When apply proceeds with a basis, it refuses a changed basis and checks that the basis matches its cursor. When apply reaches basis validation, it and the failure tool refuse a basis an earlier scribe sealed before listing the `now` items as `invalid_input` with `the prepared basis came from an earlier scribe version; run prepare again for this session`; such a basis carries no list a close could be checked against, so it is never accepted. On a final retry with `previous_status` of `retry_header` or `retry_window`, it recomputes the first answer's result and refuses a status mismatch as `invalid_input`. A repair carry with `previous_status` of `idle`, `written` or `failed` returns `idle` with the checked cursor before matching the basis to that cursor; it can carry an advanced cursor and does not require the first answer. The failure tool takes neither a cursor nor a previous status, so it checks the basis alone.
   - **`distill`** dispatches `scribe_session_distill` on prepare's `session_distill_crew` only when `needs_model` is true and collects its `SessionAnswer`. It and the other model steps (`distill_alternate`, `compress`, `distill_retry`) pass prepare's `session_required_provider` as `required_provider`, which Orbit 0.61.0 and later check against the crew's provider ([ORB-37997]). The job uses fan-in to carry structured outputs and to reach the failure tool when a provider step fails. A fan-in holds the activity's step output, which is the answer beside Orbit's own record of the invocation (`provider`, `argv_redacted`, `exit_code`, `final_message` and the like); `response_result_fields` names the keys that are the model's. Every apply tool that takes an activity output (`session-pass-apply`, `memory-refresh-apply`) keeps those keys and parses only them, so `SessionAnswer`, `SessionHeader` and `ProfileAnswer` still refuse a field the model itself adds. An output without the list is the answer as it stands (the CLI's `pass-apply`).
   - **`failover` (`plugin.tool_call`: `scribe.session-pass-failover`, read-only)** always runs and decides from `distill`'s worker errors and prepare's `session_distill_alternate_crew` whether to try the window once more: `{retry: true, crew, error_code: "model_timeout"}` only when the first attempt failed with a wall-clock timeout and the pool named an alternate crew. Any other failure, or no alternate, returns `retry: false`.
   - **`distill_alternate`** dispatches `scribe_session_distill` on that alternate crew with the same window (same `window_request`, same sealed basis) when `failover` says retry. The alternate answer can commit the window only through the same apply and the same basis check, so a late duplicate of either attempt is refused as `record_changed` and a window commits at most once.
   - **`apply` (`plugin.tool_call`: `scribe.session-pass-apply`)**: a model-free iteration carries its cursor forward. It takes `answer`, `alternate_answer`, `crew`, `alternate_crew` and, on the carry, `header_crew` (the configured `session_header_crew`, which the `header` attempt reports), checks the first answer when there is one and the alternate otherwise, and returns `answered_by` (the crew whose answer it checked) and `attempts`: one `{stage, crew, provider, duration_ms, outcome}` per model attempt (`first`, `alternate`, `correction` or `header`), so each crew's latency and completion are separate in the run record. With an answer:
     - Runs `pass::check` against the re-read transcript slice up to `window_end_uuid` and the `window_request`.
     - **Valid**: validates candidates, memory elements, redaction, `current.updated == expected_updated`, and sealed segments; commits `write_pass_window` (and `control::settle` when `last_window` is `true`); admits `session pass` audit items; returns `{status: "written", ...}`. Intermediate catch-up windows advance the cursor without setting `due`. Hook-marked and named passes keep their existing checkpoint behavior.
     - **Header-only budget overrun**: returns `{status: "retry_header", header_request}` without touching `scribe.db`.
     - **Other refusal**: returns `{status: "retry_window", correction, window_request}` without writing to `scribe.db`.
     - **Store or transcript error** (a failed commit, a transcript that fails its provenance check after prepare): records retry backoff and returns `{status: "failed", error_code}` with the error's code, so the next run moves on to the sessions behind it. Prepare does the same for such an error while preparing. Catch-up failures keep the hook flag clear, so the session must qualify on a fresh probe once its backoff expires.
   - **Targeted retry (`when` on `retry_header` / `retry_window`)**:
     - `compress` (`when: "{{ steps.apply.output.status }} == retry_header"`, `agent_loop`: `scribe_session_header_compress`) or `distill_retry` (`when: "{{ steps.apply.output.status }} == retry_window"`, `agent_loop`: `scribe_session_distill` with `correction`).
     - `apply_retry` carries the cursor or checks the targeted retry through `scribe.session-pass-apply` with `repair: true`: validates the retried answer, applies deterministic `pass::repair` if only repairable bounds/start misses remain, and commits. If still invalid, it records backoff, audits the failure code, and returns `{status: "failed", error_code}`.
2. **Failure / interruption handling**: if the window's model attempts all fail (provider timeout or capacity error, including a timed-out alternate), a fallback deterministic step calls `scribe.session-pass-fail` with both fan-ins' worker `errors` and both crews to record backoff against the active basis and report the failure with its code (`model_timeout` for a wall-clock timeout, `model_unavailable` for a provider unavailable, capacity or limit marker, else `model_failed`; the last attempt's error decides). Its output is `{pass, attempts}`: one `{stage, crew, provider, duration_ms, outcome}` per failed model attempt and the pass's `retry_after`; unlike apply it reports no `answered_by`. Every failure (here, in apply or in prepare) also stores the session's last error code and time (`pass_failures`), which the `session list` JSON and the `session show` detail report as `failures`, `last_error`, `last_failed` and `retry_after` (the human `session list` table carries no failure fields). When due sessions wait out their backoff, the model-free `scribe session pass` preview names up to five with their code, failure count and retry time. The job itself still completes so one session's failure never stops the others; a failure is visible in the pass output, the session status and the preview, not as a failed run. `apply` without an answer then moves the cursor to the next session, so one provider failure does not end the run. Interrupted passes retain their committed windows, and future catch-up scans use the advanced cursor. Every deterministic step and activity worker sets `timeout_seconds`.

#### 19.3.3 `session catalog` (`scribe-session-catalog` job and CLI switch)

- **CLI `scribe [--provider <provider>] session catalog <id> --author <name> [--project <slug>]`** runs `catalog::begin` deterministically for Claude Code and Codex. For Antigravity, while its summary switch was never set, the direct CLI refuses and directs the caller to the typed control or the Orbit job; once `scribe --provider antigravity summary off` has set that switch to off, a valid direct CLI `session catalog` is admitted and writes or resumes the due catalog switch (printing `waiting`, `remaining: 1` in JSON, and the off notice), while no windows run because Scribe cannot summarise Antigravity chats yet ([Antigravity guide](../../guide/antigravity.md#orbit-jobs-and-settings)).
  1. Resolves the transcript on this host, refuses forgotten sessions, and refuses already-cataloged sessions (`session_cataloged`) unless their catalog switch is still on and due; that switch resumes even when a partial record exists. It then runs the transcript provenance check.
  2. Writes the control switch (`cataloged_by: {at, by: agent(<name>)}`, `on: true`, `due: true`, `provider`, optional `catalog_project` override) and audits the switch write. Scribe’s worker reads the saved override for the first record. Before the first record exists, resuming with an explicit `--project` updates `catalog_project` and preserves `since` and `cataloged_by`. The job reports `wrote_switch: false` on resume. A changed project adds one audit item for the session. Resuming without `--project`, or after the first record exists, keeps the saved choice.
  3. Prints the switch result. When the provider summary switch was never set, it instructs the caller to run `orbit run job scribe-session-catalog`. Claude Code prints `--input session=<id> --input author=<name>` and adds `--input project=<slug>` after `author` only when the CLI received `--project`. It shell-quotes the project input when needed. Codex appends `--input provider=codex`. The caller can also let the `scribe-session-pass` routine pick up the switch on its next run, since `switch.cataloged_by.is_some()` selects catalog mode. In that Orbit case, a typed `/scribe catalog <id>` prints job inputs with the placeholder `author=<name>`. Claude Code omits `provider`. Codex and Antigravity append `--input provider=codex` and `--input provider=antigravity`, respectively.
- **Orbit job `scribe-session-catalog` (`input: {session, author, project?, provider?}`, `max_active_runs: 1`)**:
  - Starts with `begin` (`plugin.tool_call`: `scribe.session-catalog-begin`), which resumes an on/due switch. Before the first record exists, a different explicit job project updates the existing switch. A job without a project input preserves the switch’s project and reads its current value at prepare, including any change made since the command was printed. With neither an explicit nor a saved project, the pass uses transcript attribution. After the first record exists, later windows use the record’s project. The job runs the same `loop` (`prepare` -> `scribe_session_distill` -> `apply` with optional header/window retry) in catalog mode (`origin: catalog`, no 5-session cap, `ended` from the 24-hour rule -> `CatalogFinal` on the last window).

As built ([ORB-28143]; the later [switch-aware handoff](../../../skills/scribe/references/capture-controls.md#cataloging-sessions) selects Orbit only when summaries were never set): `scribe session catalog` keeps its checks (author, transcript resolution, `session_forgotten`, `session_cataloged`, provenance, redactor) and writes the switch in one audited step, then prints the writer-specific handoff; it starts no model. In the Orbit case it prints the job command. The printed input omits `provider` for Claude Code and includes the selected provider for any other provider the CLI catalogs. The job's `begin` step runs the same `catalog::begin`, so it writes the switch or resumes one a failed or interrupted catalog left, and writes a `session catalog` success line only when it created the switch or changed the saved project. The loop reuses `scribe.session-pass-prepare`, `-failover`, `-apply` and `-fail`, including the alternate-crew retry after a timeout: prepare's `catalog: {author, project?}` selects catalog mode, which takes exactly the one named session, requires its switch to carry `cataloged_by`, applies no 50-second start cutoff, and seals the selection into the basis. Apply uses the catalog selection and switch sealed by prepare to choose the first record’s project. Apply and fail read the mode from the sealed basis and audit under `session catalog` with the author; their lines keep their own targets (the session, and each closure and entry a window persisted). A failed window records `control::fail` as the pass does; running the job again resumes from the switch.

#### 19.3.4 `session rebuild` (`scribe-session-rebuild` job)

*Removed in [ORB-38973].* The `scribe session rebuild` command, `app/session/rebuild.rs`, the `scribe-session-rebuild` job and the `scribe.session-rebuild-{prepare,apply,finish}` tools were removed. See [§5.6](#56-rebuilding-a-record).

#### 19.3.5 `memory refresh` (`scribe-memory-refresh` job and routine)

The `scribe-memory-refresh` routine (`0 5 * * 0`, `trigger.missed_run: catch_up_once`, seeded `enabled: false`, `policy.overlap: forbid`) targets the workflow job `scribe-memory-refresh` (`max_active_runs: 1`). When a Sunday 05:00 run is missed (for example, while the computer is asleep), Orbit runs one catch-up pass on the next clock tick instead of skipping the week, without stacking multiple missed Sundays. An existing routine copy in a user's workspace is theirs and is not changed or replaced by a plugin upgrade; a user with an older copy changes `missed_run: skip` to `missed_run: catch_up_once` in their workspace's routine YAML under `.orbit/routines/` (check with `orbit routine show scribe-memory-refresh`). The job steps are:

1. **`prepare` (`plugin.tool_call`: `scribe.memory-refresh-prepare`)**:
   - Once **any** provider's summary switch has been set (on or off), routine `prepare` returns `{nothing_new: true}` immediately before reading config, redactor or inputs, and `apply` refuses any held result from before the switch with `summaries_changed`. When an eligible provider's summaries are on and the profile writer rule names it, Scribe's own worker (`scribe summary run`, ORB-41072) runs the weekly profile rebuild after its session windows instead.
   - Otherwise it replays any open `memory_journal` first, builds `ProfileInputs` and `Basis` (`latest`, `file_sha256`, `cursor`, `now` stems), and returns `{nothing_new: true}` if `sessions.is_empty() && corrections.is_none() && passed.is_empty()`. When `nothing_new` is `true`, the guarded `rebuild` loop is skipped. The prepare transaction can already have committed recovery of an open journal and store cleanup before returning, so the flag means there is no model rebuild to run, not that prepare wrote nothing.
   - Otherwise returns `{nothing_new: false, basis, cursor_to, session_ids, inputs}` (current `profile.md` bounded to 6,000 characters, `corrections` diff, `hints` each bounded to 8,000 characters, up to 40 session summaries + 3 highest-signal verbatim turn sets, `now`, `passed`, `milestones`, `preferences` (the active ones `entry list --user-backed` keeps), `user_noun`). Every free-text input passes the store's redactor before it is bounded; an unset `[redact] env` name refuses `redact_env_unset` before the inputs are read (§15.6).
2. **`rebuild` (`when: "{{ steps.prepare.output.nothing_new }} == false"`, single-iteration loop, `max_iterations: 1`)**:
   - **`refresh` (`agent_loop`: `scribe_profile_refresh`, `output_schema_json: PROFILE_SCHEMA`, `fsProfile: reviewer`, `tools: []`, unconditional inside the loop)**: produces `ProfileAnswer` (`{profile, milestones}`). Its step output also carries Orbit's record of the invocation; `memory-refresh-apply` reads only the keys `response_result_fields` names (§19.3.1) and still refuses an unknown field among them.
   - **`apply` (`plugin.tool_call`: `scribe.memory-refresh-apply`, unconditional inside the loop, `allow_retry: true`)**:
     - Runs `write_refresh`: verifies `Basis` still matches (`memory_changed`) and no read session was forgotten, and recomputes under the write lock what `prepare` covers rather than trusting the request: every `passed_stems` entry must name a `now` item past its 14 days today or closed, every `session_ids` entry an active session after the cursor (at most 40), and `cursor_to` must match both the ID and current `updated` timestamp of one of those sessions; it must not be in the future or skip an unread active session between the cursor and it. `backlog` is recounted. A request outside that refuses with `memory_changed` and writes nothing. It then validates `profile::check` (7 headings in order and <= 6,000 chars on the whole document including Pinned; `Pinned` body unchanged apart from trailing whitespace, a copy of the masked Pinned `prepare` sent counting as unchanged and keeping the stored body; every `<tag>-<n>` in `known` and redactor/finance/sensitive gates on the generated sections only, Pinned exempt) and milestone bounds (a milestone from a `cancelled` item is refused), and `profile_named` on the generated sections and `memory_named` on promoted milestones (`Pinned` exempt, §15.5 item 7); it commits the new revision, milestones, history rows, cursor, and `memory_journal`, writes `profile.md` / milestone files / removals, closes the journal, and audits `memory refresh`.
     - If profile or milestone validation refuses, the first apply writes nothing and returns `{status: "retry", code, correction}`. The code identifies the refusal and the correction tells the retry activity what to fix; the job passes that correction to one conditional `refresh_retry` (`when: "{{ steps.apply.output.status }} == retry"`, `scribe_profile_refresh`), then applies its answer with `allow_retry: false`. If the corrected answer passes validation, `apply_retry` commits and returns `status: "written"`; if it is refused again, final apply returns an error with the refusal code and fails the run. Other apply errors such as `memory_changed` fail immediately without retry.
   - The two agent steps (`refresh`, `refresh_retry`) have a 360-second `timeout_seconds` around the activity's 300-second wall clock; `prepare` and the apply steps have 60. The `rebuild` loop has 840 seconds and the routine `timeout_minutes: 16`, so neither ends before two attempts at their full limit; a conformance test keeps these budgets nested. The routine's timeout does not reach a workspace's existing copy: a user with one that says `timeout_minutes: 6` changes that line too.
   - Orbit renders a tool step's `default_input` and nothing under `config`; the refresh job templates tool inputs under `default_input.input`, as do the session pass and catalog jobs. A `when:` may read only the output of a step that always runs, so the `rebuild` loop carries the `nothing_new == false` guard while `refresh` and `apply` carry none of their own; the retry steps read `apply`'s status, which always runs inside the loop.

`scribe memory refresh` runs `prepare`'s deterministic part and, when a model rebuild is due, exits with a usage error naming the Orbit job while no provider's summary switch is set, or pointing to `scribe memory prepare` and `scribe memory apply` once any provider's summary switch has been set (on or off). It only counts what is due and builds no model input, so it needs no `[redact] env` value. It is stepwise: the journal replay and format-24 archive commit in their own write, so that error does not roll them back.

#### 19.3.6 `group close` summary (`--summary` flag and `group evidence`)

Resolves the open question in [specs/architecture.md](./specs/architecture.md#not-decided-here): **yes, `scribe group close <id>` takes `--summary`**, paired with a read-only evidence command:

1. **New read-only verb `scribe group evidence <id> [--quote '<span>'] [--json]`**:
   - Checks closer authorization (calling session matches the opener or the session that continued it after a verified clear, or `--quote '<span>'` verifies typed consent naming `g-<n>`), reads bounded `CloseEvidence` (`title`, up to 16 active `handoffs`, up to 32 stored user `turns`, `related`), computes `evidence_sha256` over the canonical group id and snapshot, and prints the snapshot (with `closed: false`) with no lock and no audit line. Without `--quote` it also applies the closer's local transcript guard (**Closing** in [§17](#17-session-groups-and-seats)). An already-closed group prints `{"id", "closed": true}` and ends without error.
2. **Updated `scribe group close <id> [--quote '<span>'] (--summary <text> | --summary - | --no-summary) [--if-evidence <sha256>]`**:
   - Re-checks closer authorization (and `--quote` when provided).
   - With `--summary <text>` (or `-` from stdin): redacts the summary, requires 1–4,000 characters before and after redaction (`invalid_text`), and appends `\n\nFor work missing from the handoffs, see <related>.` when `related` is non-empty.
   - With `--no-summary`: closes the group with `summary: null` (or related-refs note only if present) without calling a model.
   - Omitting both `--summary` and `--no-summary` refuses with a usage error (`exit 2`) pointing to `scribe group evidence <id>` + `--summary` (including `--quote '<span>'` when `--quote` was passed).
   - When `--if-evidence <sha256>` is supplied, the `scribe.db` write transaction verifies that the group's current `CloseEvidence` digest still matches before setting `closed` and `summary` (refusing with `group_evidence_changed` if new handoffs or turns arrived while the summary was drafted).
   - `--formation-handoff <group>@<revision>` takes the place of all three summary options (**Linked close** in [§17](#17-session-groups-and-seats)).
   - Already-closed groups still return the current record unchanged (`changed: false`), unless the call supplies a missing handoff reference.
3. **Interactive callers**:
   - Interactive agents call `scribe group evidence <id> --json`, draft the summary directly, and run `scribe group close <id> --summary ... --if-evidence <sha256>` using the canonical id returned by evidence with no Orbit job dispatch needed.

### 19.4 Surface summary (CLI and Orbit plugin)

Current surfaces:

- **Plugin `plugin/.orbit-plugin/`**:
  - Deterministic `exec` tools (`agent_callable: false`, `mcp_scope: none`):
    - `scribe.session-pass-prepare`, `scribe.session-pass-apply`, `scribe.session-pass-fail`, `scribe.session-pass-failover`
    - `scribe.session-catalog-begin`
    - `scribe.memory-refresh-prepare`, `scribe.memory-refresh-apply`
  - `agent_loop` activities (`fsProfile: reviewer`, `require_response_envelope: true`, `tools: []`):
    - `scribe_session_distill`, `scribe_session_header_compress`, `scribe_profile_refresh`
  - Jobs: `scribe-session-pass`, `scribe-session-catalog`, `scribe-memory-refresh`.
  - The portrait job, `scribe_portrait_read`, `scribe.portrait-prepare` and `scribe.portrait-apply` were removed (2026-12-19). The design history is [archived](../_archived/portrait/1_overview.md).
  - Routines (seeded `enabled: false`): `session-pass`, `memory-refresh`.
- **CLI (`scribe`)**:
  - `group evidence <id> [--quote '<span>'] [--json]` and `group close <id> [--quote '<span>'] ((--summary <text> | --summary - | --no-summary) [--if-evidence <sha256>] | --formation-handoff <group>@<revision>)`
  - `group evidence --json` returns `{id, closed, evidence, related, evidence_sha256, instructions}` while open, or `{id, closed: true}` when closed. `evidence.turns` contains `[session id, provider message id, text]` tuples. `group close --json` prints the updated group record.
  - `session catalog <id> --author <name> [--project <slug>]` writes the catalog switch deterministically and prints a [switch-aware handoff](../../../skills/scribe/references/capture-controls.md#cataloging-sessions). When the provider summary switch was never set, it prints the `orbit run job scribe-session-catalog` command. Claude Code's input omits `provider`. A non-Claude catalog includes it after the optional project (`--input provider=codex` for Codex).
  - `session pass` handles model-free settlements. When new windows need distillation it names whoever writes them by the provider summary switch (the [switch-aware handoff](../../../skills/scribe/references/capture-controls.md#cataloging-sessions)): `orbit run job scribe-session-pass` only while never set, `scribe summary run` when on, and no writer when off, with one `<provider>: ...` notice per ready provider once any switch is set. `session pass-prepare` and `session pass-apply` read JSON on stdin and use the same app flows as the plugin tools.

### 19.5 Deletions and configuration migration (after approval)

[ORB-28144] closes open-item-19 after the replacement jobs landed. Scribe
deleted its model adapters and their process and filesystem exceptions. The
plugin backend requires only `scribe` and declares `network: none` and
`env_pass: []`. The generated Codex package and its generator stay per
[§19.7](#197-decisions-on-the-open-questions).

The approved transition originally accepted retired model tables with a
warning. The later adoption of STD-14@1 §§R1–R2 applies before Scribe's
first release tag, so `[models]` and `[codex.models]` now fail config load.
On each host, move custom names from both tables' `credentials` lists into
`[redact] env`, then remove both tables and any `[instructions] ask` key.
The redactor automatically masks `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY`
and `OPENAI_API_KEY` when present. Explicit redaction names still require a
value in the writing process. `[user] name` and the active instruction
overrides still reach Orbit activities.

### 19.6 Concerns & Honest Limitations

- **No OS lock held across Orbit steps.** Unlike the retired in-process `rebuild-<id>.lock`, Orbit runs separate `plugin.tool_call` -> `agent_loop` -> `plugin.tool_call` steps in distinct subprocesses. Correctness for session pass and memory refresh relies on `max_active_runs: 1` per job and optimistic concurrency inside `scribe.db` (`expected_updated` and sealed-segment equality for passes, `Basis` for memory refresh), which may reject and retry a window if a concurrent writer modifies the same record mid-call. Group close is a CLI command; when supplied, `--if-evidence` checks the group's evidence digest inside the write transaction.
- **Step checkpoint payload size in Orbit.** Orbit's `PipelineState` persists every top-level step output in `job_run_states`. Bounding `scribe-session-pass` to `max_iterations: 25` windows per run (leaving extra windows in `remaining` for the next 5-minute routine run) and keeping `prepare` JSON free of redundant prompt prose bounds checkpoint growth.
- **Standalone hosts without Orbit.** `scribe` starts a model only in `scribe summary run` and `scribe status --check` ([architecture spec, model calls](specs/architecture.md#model-calls)). So `scribe memory refresh` still requires either Orbit (`orbit run job` / routines) or an interactive agent driving the `prepare`/`apply` CLI verbs, and automated `scribe session pass` requires Orbit too, except for Claude Code chats that `scribe summary run` summarises once summaries are on.
- **Job schema validation against installed Orbit.** The exact `loop` + `when` + `plugin.tool_call` + `agent_loop` YAML shapes must be validated with `orbit plugin validate` and `orbit plugin test` against the host Orbit version during implementation.

### 19.7 Decisions on the open questions

Daniel answered the four questions on 2026-11-25 in the chief's chat, each as a reply to the chief's one-line summary of it (quoted on [ORB-28109] by `0-chief`). His words, then what each means for this design:

1. **Crew / model routing for `agent_loop` activities.** Asked: Haiku-tier for `scribe_session_distill` and `scribe_session_header_compress`, Sonnet-tier for `scribe_profile_refresh` and `scribe_group_summarize`, or dedicated scribe crews. Daniel: "configurable. let's go with haiku for both for now. if we see issue, we can revise later". The crew of each `agent_loop` activity is a setting, and all four default to a Haiku-tier crew.
2. **Disposition of `[instructions]` in `config.toml`.** Asked: retire `[instructions]` (`session`, `session_header`, `profile`) once prompts live in `plugin/.orbit-plugin/activities/*.yaml`, or have `prepare` emit them so user overrides in `~/.scribe/config.toml` still customize the `agent_loop` prompt. Daniel: "keep". `[instructions]` stays, and `prepare` carries the overrides to the activity.
3. **Retiring `plugin/orbit-codex/.orbit-plugin/`.** Asked: retire it and `scripts/sync-orbit-package.py` when `providers/` is deleted, since `codex_runtime_tmp` and `codex_installation_id` write grants are then unnecessary. Daniel: "keep for now". Both stay; [§19.5](#195-deletions-and-configuration-migration-after-approval) records the shipped change.
4. **Omitted `--summary` on `scribe group close <id>`.** Asked: fail closed (`exit 2`, pointing to `scribe group evidence <id>` + `--summary` and `orbit run job scribe-group-close`), with `--no-summary` for an explicit close without one. Daniel: "yes". As in [§19.3](#193-replacing-each-of-the-five-callers).

Daniel approved §19 on 2026-11-25 with these four answers ("Approve"); its `agent_loop` condition is answered in [§19.2](#192-core-split-deterministic-scribe-boundary-vs-orbit-agent_loop-jobs).

## Task References

- [ORB-21747] — designed the standalone scribe plugin.
- [ORB-13117] — built the Rust CLI template this project was created from.
- [ORB-13134] — brought the template to STD-01..03 v2 and STD-04/05 v1.
- [ORB-21778] — S3: referents (form 3), the `Models` port and `ClaudeCliModels`.
- [ORB-21784] — S4: `/scribe on|off|status`, session-pass cadence and session records.
- [ORB-21760] — the operator's live checks of each slice.
- [ORB-21787] — S5: the Orbit plugin tree and `ask`.
- [ORB-21795] — S6: the consistency routine, the settling verbs, the
  `SessionStart` hook and the two routines.
- [ORB-23849] — session links (`spawned_from`, `continues`), `session list --tree` and the linked-session pass context.
- [ORB-23892] — designed S8–S14: the header-and-log session record, the
  `active` flag, the CLI agent surface and skill, the tmux popup and
  backfill by name.
- [ORB-23995] — session rebuild replay fixtures: the replay harness, the
  synthetic recording and the redaction tool.
- [ORB-24030] — `/scribe catalog <id>` as Daniel's only catalog channel; agent
  author names as attribution only.
- [ORB-26214] — designed §11: claim statements, per-tag capture rules, the
  tag set without `remind` and `finding`, the retired-tag cleanup and issues.
- [ORB-25987] — the pass captures Daniel's ideas; revised by §11.6.
- [ORB-26504] — built §11.6 (step b2): the pass writes Daniel's ideas
  itself, with their outcome (format 16). It replaced archived [ORB-26265].
- [ORB-26204] — designed §12: an agent Daniel instructs settles claims and deletes records
  through the CLI; sequenced after §11 step (a).
- [ORB-26219] — designed §13: the `memory` record kind with its five sections, the
  pass that writes it, consolidation, the session-start page and correction.
- [ORB-26240] — designed §13.12–§13.16: the personal base and the work layer
  per session, `people`, recurring dates and light catalog entries,
  replacing the presets.
- [ORB-26256] — recorded Daniel's decisions of 2026-11-21: scribe reads
  Claude Code and Codex sessions only, and §13.12–§13.15 (the base pass,
  `people`, recurring dates, light catalog entries) are parked.
- [ORB-26510] — designed §14: `#scribe` as an annotation anywhere in a
  typed turn, cataloged at Stop with a statement and his verbatim quote;
  forms 1–3 fold into it.
- [ORB-26529] — built §14 step 1: markers inside a sentence cataloged at
  Stop, `marks.json` and store format 22.
- [ORB-26530] — built §14 step 2: forms 1–3 folded into the marker, the
  referent call and Stop recovery removed, `models.referent` deprecated.
- [ORB-26349] — extended the duplicate check's negation markers, and made
  Stop recovery decide coverage as of the turn.
- [ORB-26642] — builds `scribe brief` as the session-start page (Recent
  sessions and Open claims) on today's store.
- [ORB-26640] — designed §15: tags as catchers, claims with a context
  paragraph and `scribe brief`, memory as `profile.md`, `now/` and
  `milestones/` with a weekly profile job, generic prompts, and one SQLite
  store, with `issue` a tag rather than a record kind. §15.9 records delivery by phase.
- [ORB-26826] — §16 (phase 1): agent-written session handoffs — shipped
  `handoff` tag (`require_quote`, fixed six headings, 3,000-char limit),
  `session show` handoffs (including off sessions with no record), `brief`
  handoff markers, session-pass isolation and skill updates.
- [ORB-26827] — §16.6 (phase 2): agent-written entries on a spoken
  instruction (`entry add --spoken`, `stated_by: {kind: agent, name}`,
  eligible non-action memory tags, verbatim typed-turn quote check,
  agent-statement/user-quote attribution in `entry show`, `search` and
  `ask`, and skill updates).
- [ORB-27638] — designed §18: the `decision` and `open-item` records, their
  checks and states, `entry answer` and `entry close`, the brief's open
  items, and the intake rename.
- [ORB-27655] — built §18.11 step 2: decision and open-item records, their
  checked fields, and `entry add`.
- [ORB-27656] — §18.11 step 3: `entry answer`, `entry close`, `entry list
  --state` and the derived open-item `state`, with their refusals.
- [ORB-27561] — the 2026-11-23 formation, in which the decision and
  open-item trial ran.
- [ORB-27563] — the scribe captain's assignment that day; Daniel's words on
  decisions and open items are quoted there.
- [ORB-25162] — the standards plugin's decision intake, which reads a
  `decision` action tag.
- [ORB-28068] — drafted §19 (approved 2026-11-25): replace the five remaining model callers
  (`session pass`, `session catalog`, `session rebuild`, `memory refresh`,
  `group close` summary) with deterministic `prepare`/`apply` primitives and
  Orbit `agent_loop` jobs, followed by the adapter deletion and model-config migration ([ORB-28144]).
- [ORB-27911] — deleted `ask`, the tmux popup and the in-process model
  steps that could go without a job; holds Daniel's words that §19 carries out.
- [ORB-28109] — the scribe captain's assignment of 2026-11-25; Daniel's
  answers to §19.7 are quoted there.
- [ORB-33326] — authored the follow-up design distinguishing recurrence on
  later similar tasks from broader applicability to other kinds of work,
  evaluated the recorded `f02` and existing fixture datasets, and set the
  pre-change bounded evaluation protocol without modifying `SHIPPED_CAPTURE`.
- [ORB-37612] — kept Codex rollouts past 64 MiB recorded and passed by
  streaming the records the rollout parser reads, within fixed bounds.
- [ORB-41291] — left Codex subagents that name their parent, and runs without
  a transcript, out of the hooks silently.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.

## Codex integration and portable skill

The provider-neutral source is the [skill directory](../../../skills/scribe/).
The binary embeds its files for `scribe init`, and the sync script mirrors
them into the Claude Code, Codex and Antigravity packages. For Claude Code
and Codex, `scribe init --target <dir>` reconciles digest-owned artifacts,
preserves unrelated hook groups and refuses edits or symlinks. Hook trust
and catalog opt-in are separate user actions. Antigravity uses its native
package. The native Codex marketplace installs `plugin/codex/` independently
of project scaffolding; its launcher handles GUI PATH omissions.

Codex lifecycle handling lives in `scribe-core/src/app/hook/codex.rs`.
Transcript parsing lives in `scribe-tools/src/transcript/codex.rs`. A supported
main user rollout must carry per-content host user provenance and turn ids. Hooks alone are not
identity. Its `session_meta` must be `source: "vscode"` with `thread_source` of
`user` or `agent_created_thread` (a Codex Desktop tab another thread opened
through `create_thread`, such as a Formation seat), or `source: "cli"` with
`thread_source: "user"`. Other or missing `thread_source` values, such as
`security_scan`, and `cli` with `agent_created_thread`, are provenance refusals.
Accepting `agent_created_thread` grants no authority: the agent's own
`create_thread` and `send_message_to_thread` delegations are `function_call_output`
rows, not host-attributed `user.text`, so they yield no typed turns and cannot
trigger `/scribe` or `#scribe`, and no session is enabled or replayed. The exact
synthetic Formation queue wake line
(`Formation: mail is waiting for this seat. Formation queued this line. The operator did not type it.`)
is also excluded at `codex::parse` even when serialized as `user.text` with
`provenance.type == "user"` and no `turn_trigger`. A message marked
`turn_trigger: "composer"` keeps the exact text, because the operator typed or
pasted it into the composer. Exact typed skill controls normalize only after that evidence is read;
ordinary prompt text is preserved. Before persistence, input is deferred to Stop.
Current-turn bootstrap and durable id-only cursors avoid historical settlement
replay. On the Codex ingestion events `UserPromptSubmit`, `Stop` and
`SessionEnd`, an explicit rollout whose single `session_meta` names source
`exec` or `codex_exec`, or a source object carrying a `subagent` key, is
silently excluded without an audit failure — no memory, capture, audit line
or reply — only when its identity fits the hook's `session_id`:

- `exec` and `codex_exec`: the `id` parses and is the hook's `session_id`,
  and any `session_id` alias agrees with it.
- A subagent, when the hook names the subagent: the `id` is the hook's
  `session_id`, and any `session_id` in the metadata is a valid id. Codex
  0.179 and later write the parent's id there ([ORB-41291]).
- A subagent, when the hook names its parent: the file is named for the
  metadata's own `id`, and the metadata's `session_id` is the hook's. The
  file is read under its own id with the same ownership and path checks. Any
  other file not named for the hook's `session_id` is refused.

`SessionStart` is dispatched through the common startup handler before Codex
ingestion and does not run this rollout classifier. Checked transcript reads
refuse these explicit sources even when their identity matches; they do not
apply the hook's silent exclusion. When the identity check fails (a missing,
unparsable or mismatched `id`, or a `session_id` that breaks the rules
above), the ingestion event instead returns a nonblocking, audited
`provenance_failed` refusal; unsupported or missing metadata does the same,
so a user's own chat with a wrong identity is always told.

A run Codex keeps no transcript of (`transcript_path` null or absent) is
silent, with no audit line, for a prompt without a `/scribe` or `#scribe`
line and for a `Stop` or `SessionEnd` of a session that is not switched on
([ORB-41291]). A prompt with such a line, and either end of a session that is
on, gets the audited refusal. A path that names a file not written yet is not
such a run: it is refused as pending, and Stop retries.

Descriptor-rooted no-follow reads validate the opened file before parsing. A
rollout up to 64 MiB is read whole. A longer one, which hooks refused as "Codex transcript
exceeds 64 MiB" before [ORB-37612], is streamed from its start one record at a
time, and only the records the rollout parser reads (`session_meta` and
`response_item` messages) are kept, unchanged and in order. One record and the
kept records are each bounded at 64 MiB, so memory does not grow with the
file. Hooks, checked reads, the catch-up tail probe and the session pass read
such a rollout like a short one, and the id-only ingestion cursor resumes after
its last recorded turn. A complete record that is not JSON, a record past
64 MiB, or kept records past 64 MiB refuse the read with that reason, and the
cursor stays where it was. A final record with no newline that is not yet JSON
is one the host is still writing: the read stops before it, and a later hook
records it. For a rollout read this way, `transcript list` and
`transcript show` count `bytes` and `project_mentions` over the kept records,
not the tool output left out. Antigravity logs keep their 64 MiB bound:
a log past it is refused as `Antigravity transcript exceeds 64 MiB`.
One exception serves the Antigravity lifecycle hooks alone: when the
`transcript_full.jsonl` a hook names is past the bound, at its size
check or by growing during the read, and the `transcript.jsonl` in the
same checked folder is not, the hook reads that plain log instead,
after the same path, owner and link checks on it, and the bound itself
does not move. A plain log that fails a check is refused and is never
read instead. Discovery chooses between the two
logs by the same bound (**Antigravity transcript provider**), and every
checked read of a named Antigravity log past the bound stays refused.
`archived_sessions` remains discoverable for post-archive final passes.

Provider-tagged controls route transcript reads for passes and catalogs.
Orbit picks the activity model from its crew settings. The default Orbit
plugin optionally accepts `codex_home` to read active and archived
transcripts, and `antigravity_home` to read one Antigravity app-data
directory. The generated `plugin/orbit-codex/.orbit-plugin` variant stays
available with its existing narrowly scoped provider paths. Both packages
have the same identity, tools, jobs and disabled routine defaults.
See the [Codex plugin page in the guide](../../guide/codex.md) for
current installation/trust prerequisites and the explicit same-OS-user
accident-guard limitation.

## Antigravity transcript provider

ORB-29933 adds the persisted provider spelling `antigravity`. On the CLI,
`ANTIGRAVITY_CONVERSATION_ID` supplies the current session id. Composition
searches `ANTIGRAVITY_APP_DATA_DIR` and the existing Antigravity CLI, desktop
and IDE roots under `$HOME/.gemini`. Sandbox callers supply their own root
through `Context::with_antigravity_home`. The override replaces discovery
roots, including when the caller supplies `None`. The Orbit plugin's
optional `antigravity_home` (default empty, read-only) is that root for
`scribe-session-pass` and `scribe-session-catalog`.
It names one app-data directory, such as
`~/.gemini/antigravity-cli`, never `~/.gemini` as a whole. A non-empty
value must be an absolute existing directory this process can read and
must not be a symbolic link. With `transcripts` and `codex_home` empty,
that setting alone runs those jobs.

The exact suffix `brain/<conversation-id>/.system_generated/logs/transcript.jsonl`
or `.../transcript_full.jsonl` (the name Antigravity's hooks send in
`transcriptPath`, with the same row schema) binds the checked file to its
session. Discovery names one path per conversation: `transcript_full.jsonl`,
else `transcript.jsonl` where the full log is absent or past 64 MiB
(ORB-42425). A log that fails a check is refused under its own name and the
other is not read instead. Discovery enumerates only the
`brain` directory. The configured root and the components beneath it are
opened without following links, and the transcript's ownership and mode
are verified on the open handle. Duplicate logs across roots are ambiguous.
A malformed JSONL row refuses the entire read. Conversation keeps only
`USER_EXPLICIT`/`USER_INPUT` request bodies and `MODEL`/`PLANNER_RESPONSE`
content. Only a top-level `<USER_REQUEST>` confers human provenance.
Metadata, settings changes and skill wrappers are stripped. Thinking,
tool calls and generic tool output do not enter the conversation.

A step number identifies one row of the log (ORB-41309). A typed input
whose step number stands on more than one row, whatever the other row's
source and type and also where that row holds no text, is kept as the
user's words and is no proof of what the user typed. It is never among the
conversation's messages: no quote, approval, instruction, `/scribe` line,
marker, group capture or session pass reads it, and it is not shown to the
pass's model. This holds for every text of that step, the first included,
from the moment the second row is written. What Scribe did for a text while
it stood alone stays done, and a message saved then keeps its row and id.
The first text of a step has the id `antigravity-<step>` and the n-th has
`antigravity-<step>-<n>`, counted in file order, so an id stays the same
as the log grows. A planner response whose step number comes again is the
agent's in every copy and stays a message under such an id. A session
record whose last summarised message became a text without standing
resumes after that text's row. Every other row counts as before, and the
other refusals of a whole log stay.

`transcript.jsonl` holds a long text with its middle cut out and names
`content` in the row's `truncated_fields`; `transcript_full.jsonl` cuts
nothing (ORB-42425). A typed input whose row says so is not the user's whole
words, so it has no standing either, in the same places as above. Unlike a
repeated step's text it is not saved. An agent's text that was cut stays the
agent's message, and a cut in any other field changes nothing. The row counts as
whole when the field is absent or `null` — the parser reads the two alike —
or when it is a list whose every item is a name without `content` in it, in
any case, an empty list included. A typed input keeps its standing on this
count only under one of those shapes: any item naming `content`, any item
that is not a name, or any other shape is taken for a cut and removes it.

Transcript list/show, group join, and the existing typed
group-add flow can read these logs. The provider has no direct model
transport. The CLI reports the Orbit session jobs when Antigravity needs
model work, and the `[models]` and `[codex.models]` tables are retired and
rejected by config loading. The Orbit jobs use their configured crews and
read `antigravity_home` when it is set, as described above.

### Antigravity lifecycle hooks

ORB-29934 adds the native plugin `plugin/antigravity/` (`plugin.json`, a
root-level `hooks.json` naming one `scribe` hook set, `bin/scribe-hook` and
the mirrored skill). Its `SessionStart`, `PreInvocation` and `Stop` handlers
run `scribe --provider antigravity hook session-start|user-prompt-submit|stop`
with Antigravity's camelCase payload (`conversationId`, `transcriptPath`,
`cwd` or the first of `workspacePaths`, `lastUserInput`, `hookEventName`,
and on `Stop` `continuationActive`). A payload whose `hookEventName` does
not match the verb is refused; `hook session-end` refuses Antigravity, which
has no such event. The adapter is `app/hook/antigravity.rs`; the CLI
renders its reply in Antigravity's hook protocol.

`SessionStart` runs as an interactive start and prints one `injectSteps`
step whose system message is the brief, or prints `{}`; before ORB-33239
the user's lines went into the system message too (§15.4, **Claim review
at startup**). The system message carries no `metadata`: Antigravity
`hub-2.39.0`'s `utils.ScrubInternalFields` panics on its string entries
(`type mismatch: cannot convert string to message`), so a `user_markdown`
channel dropped the whole reply (live-verified on `agy 1.5.28`). The start
lines are therefore not printed on Antigravity until the host accepts
them. `PreInvocation`
never trusts `lastUserInput`: the checked log's last typed turn (a
top-level `<USER_REQUEST>`) must have the same text, and the log's words
are what runs. A prompt with a scribe line that the log does not show yet
is refused and left to `Stop`; one without prints `{}`. A transcript
that cannot be read is passed over in silence by `PreInvocation` and
`Stop` alike, with no failure in the audit log, when the chat is not
recorded and the prompt asks nothing of scribe (no `/scribe` or
`#scribe` line): `PreInvocation` runs at every model step, so a refusal
at every step would bury a real failure. A prompt with such a line, and
any recorded chat, still hears the refusal and is audited for it. This
includes a missing log and a chat whose turns an open group captures
even when the session switch is off, and leaves out a member whose capture
ended.

The session's ingestion cursor, shared with Codex in `codex_cursors` and keyed by session,
holds the last typed turn processed, so a turn applies once however many
invocations it has. On a checked Antigravity `SessionStart`, an absent cursor
is anchored to the last existing typed turn, or an empty sentinel when the
transcript is missing or has no typed turns. Startup uses the same checked
log as both later hooks, including the plain log beside an oversized full
log. A later `Stop` therefore skips commands already present at startup.
The sentinel replays from the
first typed turn. Without a cursor only the last turn is considered. Even
at `Stop` its text must match the current prompt before a command can run,
so a log that becomes readable after a refused start cannot supply a stale
command for a different prompt. A missing non-empty cursor refuses a
rewritten transcript.

The cursor walks every typed input in file order, also a text kept
without standing because its step number was written twice (**Antigravity
transcript provider**), and a start anchors after the last of them. Such
a text runs no `/scribe` line, no settling line and no marker echo, and
the cursor moves past it. The hook that passes the last such text of a
step reports once, naming the step and quoting nothing of the chat: what
Scribe did for a text of that step before
stays done, a text it had not handled by then did nothing, and no text of
the step counts as typed from now on. A blocking `PreInvocation` answer
shows the user the notice. An ordinary non-blocking `PreInvocation`,
including a successful `/scribe continue`, sends it only to the agent as a
system message; `Stop` sends it as the agent's continuation reason.
Where the cursor already stands on or past a typed step when its number
comes again on a row that is no typed input, no hook passes it again and
nobody is told, since nothing was refused. With the chat switched on, the
hook saves every such text with the chat's messages, as it saves a typed
turn; a saved text gives no standing. A group member whose capture last
stored a text that then lost its standing goes on from that text's place.

The cursor also walks a typed input the plain log holds shortened, runs no
line of it and saves nothing of it. In a recorded chat, or where a scribe
line is seen in what is left of it or in the prompt the host passes, the
hook that passes it gives one notice that the step was not recorded and
asks for shorter messages. It uses the same channels as the combined
notice below. Elsewhere it passes the input in silence.
`PreInvocation` takes such an input for the prompt when `lastUserInput` is
longer and starts the same, since the two can never be equal; that match
only decides who is told, never what runs. A shortened input of a repeated
step that has not closed yet gets no notice of its own in that pass; it is
held for the step's closing notice below.

At the last text of a repeated step, the hook checks for a qualifying
shortened input of that step. It remembers cuts encountered during replay.
It also checks the skipped inputs of that step without moving the cursor
back or applying their lines. A skipped cut qualifies in a recorded chat
or if its retained text contains a scribe line. The claimed prompt can
qualify only the current input.

Without a cursor, any qualifying cut of the closing step counts. With a
cursor, the first repeat can include a cut strictly before the cursor.
If the cursor is on the cut itself, startup and a hook that already gave
the advice leave the same ID, so the hook keeps the repeated-step notice
alone. If two texts of the step already lie at or before the cursor, a
later copy does not bring back their advice. The cursor records position
only. After an intervening turn the first repeat can therefore include
advice also given when the cut stood alone.

For a qualifying cut, `repeated_and_shortened_step`
sends one combined notice. It names the step, says no
text of the step counts as typed from now on and the shortened text is not
recorded, and says to send what mattered again in shorter messages.
`antigravity::run` puts the notice in both `HookReply.message` and
`HookReply.context` for an ordinary `PreInvocation`. With no `block`,
`emit_antigravity` ignores `message` and sends only `context` to the agent
as a `systemMessage`, including after a successful `/scribe continue`.
When `PreInvocation` has a `block`, the handler keeps the notice in
`context` and appends it to `block`. The emitter sends only the blocked
answer to the user and terminates before any model turn. For `Stop`, the handler
puts the notice in `context` alone and the emitter sends it to the agent
as the continuation reason.

Typed `@[/scribe]` and `@[/scribe:scribe]` control
invocations are normalized, and the mirrored skill disables slash activation.
A blocking `/scribe` control reply answers as an
`injectSteps` `errorMessage` step (`userMessage`) with
`terminationBehavior: "terminate"`, which `agy` shows before any model
call; markers and settling lines do not terminate, and only their
agent-facing note is injected as a system message. `/scribe continue`
restores its handoff as that system message. Continuation requires any
existing parent or child switch to belong to Antigravity. A child without a
switch inherits the parent's on/off state; an existing child switch keeps
its state. The new continues link retains the Antigravity provider.

`Stop` replays the typed turns after the cursor through the prompt hook,
then runs the Stop hook. Its marker hand-over becomes
`{"decision": "continue", "reason": <hand-over>}`, and the notice of a
step written twice, or the combined repeated-and-shortened notice, is a
reason of the same kind; with `continuationActive: true` nothing is
handed over, so the continuation never asks for another, and the replay
stops before a text whose notice is due and leaves the cursor there, so
the next hook tells it. It also breaks before passing a qualifying
shortened row of a repeated step that is still open, leaving the cursor
there so the next hook sees both rows together and sends the combined
notice when the step closes. `Stop` never prints
`injectSteps`, which its parser rejects
(`unknown field "injectSteps"`): any other Stop message (a refusal such as a
missing transcript, a failed provenance check, a marker echo or a replayed
control answer) is not printed, and the agent is not asked to continue.
Cites, group turns and the pass cadence work as under Claude Code.
