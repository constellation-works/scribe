---
title: scribe — Decisions
owner: claude
created_date: 2026-11-02
updated_date: 2026-12-30
last_validated: 2026-12-30
status: Draft
feature: 0-scribe
doc_role: decisions
type: design
summary: Why superseded entries are hidden not removed, why one JSON file per tag and per session with no persisted index, why no migration from orbit-office and the evolving default tags, why hooks call the binary, why Orbit runs model work while Scribe prepares inputs and verifies answers, why session passes run from an opt-in routine or by hand with bounded windows and retries, why frontmatter is parsed by yaml_serde, why a session record is a rewritable header over an append-only log of segments, why sessions carry an active flag deactivated mainly when their feature is removed and why only Daniel-authored entries count as removal evidence, why agents read and write through the CLI under one skill with authors recorded and Daniel's entries left to him, why tags agents create live in the store, why a tmux popup rather than an app, and why backfill catalogs only sessions Daniel names, why action tags are config-marked with a capped window, a cancel window, pickups, a stuck line, a CLI quote check and SSH reads from the owner host, why scribe keeps a descriptive memory the session pass writes without approval, why that memory has a personal base fed by every typed session (with people, recurring dates and light catalog entries) and a work layer fed only by sessions switched on by /scribe on or cataloged by name, why scribe reads local provider transcripts (no hosted server, app connector or ChatGPT import), why Antigravity is transcript-only, why the personal base, people, recurring dates and light catalog entries are parked, why the session pass writes Daniel's ideas itself with their outcome, why #scribe becomes an annotation anywhere in a typed turn cataloged at the end of the turn with a statement and his verbatim quote (proposed), why tags become configurable catchers, memory a fixed three-part synthesis and the rest one SQLite database, with approved entries in SQLite, `issue` a catcher tag rather than a record kind, only cited assistant turns stored, and the meaning landing before the storage (proposed), plus the engineering decisions carried over from the Rust CLI template, why scribe was four crates (domain, store, use cases, CLI) and is now laid out by app in four crates (scribe, core, store, tools), why ask, the Orbit task search and the tmux popup are removed, why the consistency scan and the Stop hook call no model, and why the store file adapter keeps its filesystem lint expectations statement-scoped under STD-02 R6 and R35, why the standards sync adopts STD-02@10, STD-12@4 and STD-14@1 with each deferred gate recorded per rule, why pre-release migrations and file-store archives stay until Daniel exports them, why the npm package is a download proxy whose command stays in the caller's process group under STD-03@2 R11 to R13 and R22, why a `now` item is admitted by checks in code rather than the prompt (approved and built), why an inferred preference is omitted only on positive evidence, why the brief raises a claim only on a linked open question of the project, why scribe-store is laid out by what each unit holds (driver, codec, repository, legacy, store), superseding its layout by app and the spread legacy readers, why scribe records its format-2 Canon profile, declines STD-07@20, adopts STD-08@4 and STD-09@6, and reconciles its Canon deviations, and why the Python and shell scripts meet STD-12 through ruff, shfmt and a script-style check, and where Scribe stands against STD-02@21 R58 to R61.
tags: [scribe, decisions]
paths: ["Cargo.toml", "crates/**", "plugin/**", "Makefile"]
related_features: [scribe]
related_artifacts: [ORB-21747, ORB-21753, ORB-21764, ORB-21778, ORB-21784, ORB-21787, ORB-21795, ORB-23829, ORB-13117, ORB-13134, ORB-23849, ORB-23892, ORB-24005, ORB-24006, ORB-25080, ORB-25112, ORB-25977, ORB-25980, ORB-26214, ORB-26219, ORB-26240, ORB-26256, ORB-26349, ORB-26360, ORB-26405, ORB-26265, ORB-26510, ORB-26529, ORB-26640, ORB-26650, ORB-26709, ORB-27567, ORB-27597, ORB-27633, ORB-27638, ORB-27684, ORB-26657, ORB-27707, ORB-27911, ORB-28127, ORB-28612, ORB-28613, ORB-28904, ORB-28921, ORB-28889, ORB-28142, ORB-29305, ORB-32340, ORB-32790, ORB-33237, ORB-33239, ORB-33240, ORB-33326, ORB-33350, ORB-33396, ORB-34213, ORB-34214, ORB-34410, ORB-41738]
---

# scribe — Decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The plugin decisions come first. Each one marked **Overridable by Daniel**
was a choice among real alternatives in his directions
([1_overview.md §1](./1_overview.md#1-directions-daniel-2026-11-02)); he
can reverse it by saying so, and the change is recorded here as a new entry
that supersedes the old one. The template's engineering decisions follow,
restated for the plugin. Decisions that only concerned the template's note
example (an empty list printing `[]`, `note add` naming its file on stderr)
were dropped with [ORB-21747]; they are in git history at `c9807fa`.

## Superseded and stale entries are hidden, not removed

**Recorded:** 2026-11 · [ORB-21747] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/search/rule.rs::search`; `crates/scribe-core/src/app/hook/proposal_command.rs`.

### Context

Daniel's directions ask for "a routine that checks for inconsistencies,
outdated record removal". Deleting an entry when a newer one supersedes it
loses the history of how a preference changed, and a wrong supersession
(the routine's model misjudging a pair) could not be undone. Keeping
everything visible makes `ask` quote positions Daniel has abandoned.

### Decision

Nothing is deleted automatically. An approved `supersedes` proposal marks
the older entry `superseded` with `superseded_by`; an approved `stale`
proposal or `#scribe retire <id>` marks it `retired`. Both stay on disk and
are excluded from `ask` evidence unless the caller passes `include_hidden`;
an answer that matched a hidden entry says a superseded record exists. Real
removal happens only on Daniel's explicit `#scribe forget <id>`, which
blanks `said` and `content` and keeps the id, cite and status `forgotten`,
so citations elsewhere do not dangle. "Removal" in the directions is read as
removal from answers.

### Consequences

- A wrong approval is reversible by hand, and `ask --include-hidden` can
  answer "what did Daniel used to prefer".
- Cost: tag files keep growing with entries nobody will be shown; and a
  reader expecting the routine to delete must learn that only `forget`
  does.

### Alternative

Automatically delete superseded and stale entries. That loses history and makes
a mistaken supersession irreversible.

## One Markdown file per record, metadata in YAML frontmatter

**Recorded:** 2026-11 · [ORB-21747] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-store/src/codec/mod.rs::split_frontmatter`, `crates/scribe-store/src/codec/mod.rs::decode_session`, `crates/scribe-store/src/codec/entry.rs::encode_entry` (current export codec)
**Superseded by:** [Approved entries live in SQLite with a Markdown export (proposed)](#approved-entries-live-in-sqlite-with-a-markdown-export-proposed) (storage); [The file store's archives move into scribe.db once](#the-file-stores-archives-move-into-scribedb-once) (file readers and archives).

### Context

The store needs entries, session records, the on/off state and proposals,
written by hooks in concurrent sessions and read by `ask` from any
workspace. The first version of this design kept one JSON file per tag and
per session. Daniel, 2026-11-02: "for chat session summaries, we are
probably better off using a good metadata system in the frontmatter, e.g.
tags to filter by", and "same for decisions and preferences I suppose".
orbit-office kept Markdown in a git-backed Library, which brought a commit
per pass; SQLite would add a second persistence discipline.

### Decision

A single root, `~/.scribe` by default, shared by every workspace on the
host. Each entry is `entries/<tag>/<id>.md` and each session record is
`sessions/<yyyy>/<mm>/<id>.md`: YAML frontmatter holding the metadata
(`project`, `topics`, `related`, `status`, dates, cite) and a Markdown body
(the verbatim entry, or the four session sections)
([2_design.md §3](./2_design.md#3-storage)). `control.json`,
`proposals.json`, `config.toml`, `audit.jsonl` and `.lock` stay as they
were. Every file is replaced whole through `write_atomic` under the one
store lock. There is no git repository: history is the audit log.

### Consequences

- `ask` and the CLI filter by frontmatter before ranking; a record is
  readable and greppable as a file, and Daniel can open one in an editor.
- A `#scribe` writes one new file and never rewrites other entries; ids are
  allocated by scanning `entries/<tag>/` under the lock.
- Cost: a YAML parser dependency
  ([chosen in S1](#frontmatter-is-parsed-by-yaml_serde-and-configtoml-by-toml));
  every load parses one file per record, which is
  fine for thousands of records and is revisited if a load exceeds a second.
- A cross-file operation (approving a proposal changes `proposals.json` and
  an entry file) is two atomic writes under one lock, not one transaction;
  a crash between them leaves an approved proposal whose entry is still
  active, which the next scan repairs by re-applying approved proposals.
- `topics` is a new metadata field distinct from tags; near-duplicate topics
  are merged only through an approved proposal.

## Discussions live in the scribe store; the almanac is read-only

**Recorded:** 2026-11 · [ORB-21747] · **Daniel's choice**
**Standing rule:** scribe writes the discussions it distills only to its own store and reads the almanac read-only. S7 (discussions) is unbuilt ([1_overview.md](./1_overview.md) `next`), so no code carries the rule yet.

### Context

Daniel keeps selective, distilled discussions in his almanac
(`almanac/15-discussions/`, 15 of them): "I used to keep selective
discussions where we discussed something meaningful. and I can reference it
later in chats. I want scribe to fill that gap." The constellation rule is
that agents never write the almanac.

### Decision

Daniel chose, 2026-11-02: discussions scribe distills live in the scribe
store (`discussions/<yy-mm>/<slug>.md`) in the almanac's format. `ask`
reads the almanac discussions as a read-only source and never writes them.
The existing 15 are not moved.

### Consequences

- The almanac stays Daniel's alone; both sets answer the same questions.
- A discussion Daniel wants in the almanac he copies there himself.
- Cost: the almanac's 15 discussions and scribe's own live in two places,
  and nothing moves a discussion from one to the other except Daniel.

### Alternatives

- **Write distilled discussions into the almanac.** Not chosen: the
  constellation rule is that agents never write the almanac.
- **Move the existing 15 into the store.** Not chosen: they stay where Daniel
  keeps them and are read-only evidence.

## ask ranks in memory with no persisted index

**Recorded:** 2026-11 · [ORB-21747] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/search/rule.rs` (the retained in-memory ranking)

**Superseded by:** [ask, the Orbit task search and the tmux popup are removed](#ask-the-orbit-task-search-and-the-tmux-popup-are-removed) (in part)

> In part (2026-11-24, [ORB-27911]): `ask` is removed. The in-memory BM25 ranking it describes stands as
> `scribe search`'s.

### Context

`ask` needs model-free retrieval. A persisted index (SQLite FTS5, as
orbit-office uses for its Library, or embeddings) must be built and kept in
step with the records; building it inside `ask` would make a read write,
which STD-01@2 §R31 forbids, and keeping it current from every writer adds
a second store that can drift. Embeddings would also need a model call per
write. The expected corpus is small: hundreds of entries and session
records, growing by a few a day.

### Decision

No persisted index. `ask` loads the active records and ranks them with BM25
in memory on every call, plus up to 20 Orbit tasks fetched through
`orbit.search` at query time ([2_design.md §6.2](./2_design.md#62-retrieval-model-free)).
Revisit when a cold `ask` spends over 200 ms in retrieval or the store
passes 20,000 records.

### Consequences

- `ask` is a pure read, works on a read-only root, and can never answer
  from a stale index.
- Cost: no paraphrase or synonym matching ("merge strategy" misses
  "squash"); every call reparses every file.

## No migration of orbit-office scribe records

**Recorded:** 2026-11 · [ORB-21747] · **Overridable by Daniel**
**Standing rule:** Do not automatically import orbit-office records into the
new store; an opt-in importer remains a future direction.

### Context

orbit-office's scribe left v1 SCR files (one line per extracted entry),
v2 SCR files (session sections plus an append-only tag list), a decision
ledger and preference pages, all in its Library on the Mac. Daniel's
directions reject the way most of them were made: "I don't think
auto-backfilling is a good idea … too noisy", and only explicitly marked
things should become entries. orbit-office itself declined a v1→v2
backfill because it would have produced about 184 preference proposals.

### Decision

scribe imports nothing. The orbit-office records stay where they are,
readable in orbit-office's Library, and `ask` does not search them. Entries
start empty; the first entries are Daniel's first `#scribe` lines.

### Consequences

- Every entry in the store is one Daniel asked for under the new rule.
- Cost: decisions Daniel already made are invisible to `ask` until he
  restates them with `#scribe`. A later opt-in importer, one proposal per
  human-decided ledger line with a verbatim quote, is a direction in
  [3_vision.md](./3_vision.md), not a commitment.

## Only decisions and preferences ship by default

**Recorded:** 2026-11 · [ORB-21747] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-store/src/contract/tag.rs::TagTable`; later
entries amend the original defaults.

### Context

Daniel named `#preferences` and `#decision` and said "other tags" may be
added. Shipping more defaults (say `rules`, `people`, `projects`) guesses
at categories he did not ask for and makes the refusal list longer; shipping
none makes the first `#scribe` fail.

### Decision

`config.toml` is created with two tags: `decisions` (aliases `decision`,
`dec`; never stale) and `preferences` (aliases `preference`, `pref`;
`stale_after_days = 180`) (amended 2026-11-20 by "Decisions are recorded on
their Orbit task, not in a shipped tag": `decisions` no longer ships).
Further tags are added by Daniel editing the
config; scribe never creates a tag on its own, and an instruction naming an
unknown tag is refused with the list.

### Consequences

- The refusal message is short and the tag list is Daniel's.
- Cost: a new tag needs a file edit rather than a `#scribe` instruction.
- Amended 2026-11-10 ([ORB-23892]): agents may now create tags with
  `scribe tag add`; they live in the store, not the config, and config tags
  win. See
  [agent-created tags live in the store](#agent-created-tags-live-in-the-store-and-config-tags-win).
  The two defaults and "scribe never creates a tag on its own" stand:
  scribe's own model work still creates none.

## Hooks call the scribe binary directly, not Orbit

**Recorded:** 2026-11 · [ORB-21747]
**Code anchors:** `plugin/claude-code/hooks/hooks.json`; `crates/scribe/src/command/hook/` (from S2)

### Context

Writes must come only from provider hooks. Orbit's plugin manifest has no
hook or slash-command key, so hooks ship as a Claude Code package either
way. If they wrote through Orbit (`orbit tool run scribe.append`), the
write tool would need either `agent_callable: true` with an `agent_tools`
grant — which makes it callable by any agent — or an operator override in
the hook's environment (STD-05@1 §R4). orbit-office took the first route and
its write tools ended up on the MCP list.

### Decision

The Claude Code package runs `scribe hook <event>` on `PATH`. Orbit hosts
only `scribe.ask` and the two routine tools. No tool in Orbit's registry
writes an entry: the routine tools write session records and proposals and
are not agent-callable (see the `ask` decision below), so there is no entry
write for an agent to be granted.

### Consequences

- The MCP list is one tool, and no Orbit grant can widen the write path.
- Cost: the binary must be on `PATH`. The plugin's `bin/scribe` launcher
  execs that same binary, so hooks, routines and `ask` share one version;
  the hooks work without Orbit, the session passes and `ask` do not.
- Amended 2026-11-10 ([ORB-23892]): "Writes must come only from provider
  hooks" no longer holds. Daniel's entries still come only from his typed
  `#scribe` lines, and still never through Orbit; from S12 agents also
  write, through the CLI, with `author.kind: agent`
  ([agents read and write through the CLI](#agents-read-and-write-through-the-cli-taught-by-one-skill)).
  No Orbit tool gains a write.

## ask is the only tool advertised to agents

**Recorded:** 2026-11 · [ORB-21747]
**Code anchors:** `plugin/.orbit-plugin/plugin.yaml` `spec.tools`; `plugin/.orbit-plugin/tests/conformance/` (from S5)

**Superseded by:** [ask, the Orbit task search and the tmux popup are removed](#ask-the-orbit-task-search-and-the-tmux-popup-are-removed) (in full); [Agents read and write through the CLI, taught by one skill](#agents-read-and-write-through-the-cli-taught-by-one-skill) (in part)

> In full (2026-11-24, [ORB-27911]): `scribe.ask` is removed; the plugin advertises no tool to agents.

### Context

Daniel: "I would rather keep mcp surface small for my main agents - they
can just have \"ask\" mcp." Orbit advertises a plugin tool at `workspace`
scope unless told otherwise, and hiding a tool is not a permission check
(STD-05@1 §R3).

### Decision

`scribe.ask` is `read_only` with `mcp_scope: global`. `scribe.session-pass`
and `scribe.consistency-scan` are `mutating`, not `agent_callable`, and
`mcp_scope: none`, so Orbit's capability floor refuses them to agents
whether or not they are listed. A conformance test fails if any other tool
is advertised.

### Consequences

- Main agents see exactly `mcp__orbit__scribe_ask`.
- Cost: an agent cannot list tags or entries except by asking; the
  read-only CLI (`scribe entry list`) remains reachable from a shell, which
  is acceptable because it only reads.
- Superseded in part, 2026-11-10 ([ORB-23892]): the MCP surface is
  unchanged (`scribe.ask` is still the only advertised tool, and the
  conformance test stays), but agents now read and write through the CLI,
  which one skill teaches. "Only reads" no longer describes the shell
  surface. See
  [agents read and write through the CLI](#agents-read-and-write-through-the-cli-taught-by-one-skill).

### Alternative

Advertise the mutating routine tools to agents. That would enlarge the agent capability surface beyond the requested read-only question tool.

## Models are called through the claude CLI

**Superseded by:** [Scribe prepares and verifies model work that Orbit runs](#scribe-prepares-and-verifies-model-work-that-orbit-runs)

**Recorded:** 2026-11 · [ORB-21747]
**Code anchors:** `crates/scribe-core/src/providers/cli.rs::ClaudeCliModels`

### Context

Four uses need a model: referents in the hook, session passes and
consistency scans in routines, and `ask`. Calling the Anthropic API
directly needs an HTTP client and TLS stack (new dependencies under
`cargo deny`) and an API key Daniel does not otherwise keep; his Claude Code
login already authorizes `claude -p`, which orbit-office's scribe pass also
used.

### Decision

One `Models` port in the core; one adapter that runs
`claude -p --safe-mode --tools "" --model <id> --output-format json` with the
prompt on stdin, from a cleared,
allowlisted environment, in its own process group, with a hard budget
([2_design.md §8](./2_design.md#8-models)). `--safe-mode` keeps the user's
hooks and plugins, including `scribe hook`, out of the model call, and
`--tools ""` gives the model no tools; `--bare` is not used because it reads
no OAuth login. A model
call is an operator-configured network request (STD-05@1 §R20): the model
ids and credential names come from `config.toml`.

### Consequences

- No HTTP dependency, no new secret, and tests swap the port for a fake.
- Cost: a process launch per call (about a second of overhead), a hard
  dependency on the `claude` binary being on `PATH` wherever scribe runs
  a model, and output parsing tied to the CLI's JSON format.

## Haiku for capture-side work, a decision model for ask

**Recorded:** 2026-11 · [ORB-21747] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/config.rs::ModelIds` (model defaults); the later removal decision supersedes `ask`.

**Superseded by:** [Scribe prepares and verifies model work that Orbit runs](#scribe-prepares-and-verifies-model-work-that-orbit-runs); [ask, the Orbit task search and the tmux popup are removed](#ask-the-orbit-task-search-and-the-tmux-popup-are-removed) (in part)

> In part (2026-11-24, [ORB-27911]): `ask` is removed. `models.ask` stays only as the group close
> summary's model until step 2 removes the in-process model calls.

### Context

Daniel: "\"asking\" probably better with a decision model; and a routine
that checks for inconsistencies, outdated record removal, and small model
like haiku for \"scribe on\"." The referent and consistency uses were not
named.

### Decision

`models.session`, `models.referent` and `models.consistency` default to
`claude-haiku-5-5`; `models.ask` defaults to `claude-sonnet-5-5`, read as
the "decision model": a stronger model that weighs conflicting evidence and
declines to answer. Each is one config key. Haiku's output in every use is
checked by code (verbatim spans, budgets, JSON schema) and a consistency
finding only becomes a proposal Daniel approves, which is why a small model
is enough there.

### Consequences

- The frequent calls (every session pass, every referent) are cheap; the
  call agents depend on gets the strongest default.
- Cost: `ask` is the slowest and most expensive call and runs on every
  agent question; a model id that is retired breaks its use until the
  config changes.

### Alternative

Use the stronger decision model for every call. Frequent capture-side calls
would then cost more; code checks and approval bound the small model’s role.

## Session passes run from an Orbit routine, not a detached hook child

**Recorded:** 2026-11 · [ORB-21747]
**Code anchors:** `plugin/.orbit-plugin/routines/session_pass.yaml` (now targets the session-pass job)

**Superseded by:** [Session passes run as an Orbit job, not an in-process model call](#session-passes-run-as-an-orbit-job-not-an-in-process-model-call) (in part); [A failed pass stays due, and Daniel runs the pass by hand](#a-failed-pass-stays-due-and-daniel-runs-the-pass-by-hand) (its cadence)

> In part (2026-11-24, [ORB-28142]): the routine no longer runs
> `scribe.session-pass`, which is removed. It runs the `scribe-session-pass` job, whose
> steps are `scribe.session-pass-prepare`, `scribe.session-pass-apply` and
> `scribe.session-pass-fail` ([2_design.md §19.3.2](./2_design.md#1932-session-pass-scribe-session-pass-job-and-routine)).

### Context

A pass takes up to two minutes of model time, longer than a hook may block.
orbit-office's Stop hook launched `claude -p` and did not wait; a detached
process needs a durable owner record and a resource-bounded container
(STD-03@2 §R16), which a hook cannot portably give on both Linux and macOS.

### Decision

Hooks only mark a session due. A plugin routine (`*/5 * * * *`, seeded
disabled) runs `scribe.session-pass`, which Orbit supervises with its own
timeout and limits (STD-03@2 §R22) and which processes at most five due
sessions per run.

### Consequences

- No scribe process outlives its spawner.
- Cost: a summary lags the due mark by up to five minutes, and nothing is
  summarised until Daniel enables the routine in one workspace.
- Superseded in its cadence by
  [a failed pass stays due, and Daniel runs the pass by hand](#a-failed-pass-stays-due-and-daniel-runs-the-pass-by-hand):
  that manual-only cadence was itself reversed on 2026-11-10; see
  [consecutive windows and bounded retries](#consecutive-windows-and-bounded-retries-keep-session-passes-cheap).

## A session record covers the whole opted-in session

**Recorded:** 2026-11 · [ORB-21747] · **Overridable by Daniel**
**Standing rule:** Catalog an opted-in session from its first message, including turns before opt-in. Other sessions require a named request; group capture and its explicit backfill follow their later consent rules.

### Context

`/scribe on` may be typed mid-session. Summarising only what follows it
gives a record whose goals and outcome miss the session's start; reading
the earlier part could look like the backfill Daniel rejected.

### Decision

Turning a session on catalogs that whole session, from its first message,
in consecutive bounded windows ([2_design.md §5.3](./2_design.md#53-a-pass)).
The 2026-11-10 windowing decision below supersedes the original 150k
newest-message cutoff; a longer session no longer loses its older messages.
"No backfill" means no other session is ever read: scribe never scans
transcripts it was not switched on for.

### Consequences

- A record states the session's real goal even when `on` came late; long
  deltas are processed oldest first across multiple windows.
- Cost: messages typed before `/scribe on` are summarised, which Daniel may
  not expect; `/scribe off` stops future passes but does not shrink the
  record.
- Amended 2026-11-10 ([ORB-23892]): "no other session is ever read" now
  has one exception, a past session Daniel names with `scribe session
  catalog <id>`; and `scribe transcript list` reads transcripts, writing
  nothing, to help him choose. scribe still never scans or catalogs on its
  own. See [backfill is by name](#backfill-is-by-name-a-session-daniel-picks).
  The whole-session rule itself stands, and from format 4 a session's
  record grows a log instead of being rewritten in one budget
  ([a rewritable header over an append-only log](#a-session-record-is-a-rewritable-header-over-an-append-only-log)).

## The #scribe grammar is model-free

**Recorded:** 2026-11 · [ORB-21747]
**Code anchors:** `crates/scribe-tools/src/marker.rs::parse`

### Context

`#scribe add this to decision` mixes routing (which tag) with content.
A model could parse any phrasing, but a model in the routing path could
send an entry to the wrong tag or invent one, and would put a model call on
every `#scribe`.

### Decision

Tag and form are resolved by a fixed grammar over configured names and
aliases ([2_design.md §4.2](./2_design.md#42-parsing-an-instruction)). A
model is used only to find the passage "this"/"it" points at, and its answer
must pass the verbatim check. If that model fails, the entry is still
written once with a marked fallback, so one instruction always yields
exactly one entry.

### Consequences

- An unknown or unparseable instruction is refused deterministically, with
  the list of tags or forms.
- Cost: phrasings outside the grammar ("#scribe remember for decisions
  that…") are refused rather than understood.

## Proposals are settled only by #scribe in a typed turn

**Recorded:** 2026-11 · [ORB-21747]
**Code anchors:** `crates/scribe-core/src/app/hook/proposal_command.rs`; the later settlement decision supersedes the original exclusive channel.

**Superseded by:** [Entries Daniel wrote are settled only by Daniel](#entries-daniel-wrote-are-settled-only-by-daniel)

### Context

"Daniel approves" needs a channel only Daniel uses. A CLI verb or an Orbit
tool is equally reachable by an agent with a shell or a grant.

### Decision

`#scribe approve|reject <p-id>`, `#scribe retire|forget <entry-id>` are
instructions like any other `#scribe` line, captured by the
`UserPromptSubmit` hook. There is no CLI or Orbit verb that settles a
proposal or changes an entry's status.

### Consequences

- Every status change cites the turn Daniel typed.
- Cost: approving needs a Claude Code session, and the guard is the same
  accident guard as capture (STD-05@1 §R5): a process running as Daniel can
  still forge a hook call.
- Superseded 2026-11-10 ([ORB-23892]) by
  [entries Daniel wrote are settled only by Daniel](#entries-daniel-wrote-are-settled-only-by-daniel):
  agents may now open proposals, and settle those whose older entry an
  agent wrote, through `scribe proposal settle`. A proposal about an entry
  Daniel wrote is still settled only by his `#scribe approve|reject`, and
  `#scribe forget` stays his alone.

## Persisted free text passes one redactor

**Superseded by:** [Scribe prepares and verifies model work that Orbit runs](#scribe-prepares-and-verifies-model-work-that-orbit-runs) (credential-name source)

**Recorded:** 2026-11 · [ORB-21747]
**Code anchors:** `crates/scribe-store/src/redact.rs::Redactor`

### Context

Entries quote Daniel and session records summarise transcripts, which can
contain a pasted token. STD-05@1 §R13 wants every writer of free text to
pass one redactor at the durability boundary, and §R14 wants it to match
secret values, not words.

### Decision

The store masks, before every write of `said`, `content`, session text and
proposal `reason`, the live values of the credential variables named in
`config.toml`: `[redact] env`, plus `[models] credentials`, the variables
the model calls are given. It also masks high-confidence credential
shapes a configured value cannot cover — a pasted or echoed credential
scribe was never told about (STD-05@1 §R14): an `Authorization: Bearer …`
token, `ghp_`/`github_pat_`, `sk-ant-`/`sk-`, `AKIA…` and `xox[bp]-`
tokens, and PEM private-key blocks, each replaced by a labelled marker
such as `[redacted:github-token]`. Shapes require a token boundary and a
minimum tail length, so ordinary hyphenated words (`task-pilot`) and
short look-alikes survive. A unit test holds the inventory of covered fields
(`REDACTED_FIELDS`, which also covers a session's `title` and `terms` and
each proposal quote). A value shorter than 8 characters is not masked. Audit lines stay
identifiers only. S1 builds the redactor; its first caller is the first
writer, in S2. Already-stored records are not rewritten.

A `[redact] env` name with no (non-empty) value in the writing process's
environment fails closed: `scribe session pass`, `scribe consistency
scan` and `#scribe` capture refuse (`redact_env_unset`, naming the
variables) before any write, rather than store unmasked text silently.
This matters in the Orbit plugin routines, whose `env_pass` carries only
the two model credentials: an extra `[redact] env` name must be added to
`env_pass` (or removed from the config) before the routines can write.
The model credentials themselves are not checked this way: they are
alternatives, so one may legitimately be unset.

### Consequences

- A configured secret never reaches `~/.scribe` in clear, and neither
  does a credential in one of the known shapes.
- Cost: a quote that contained a masked value no longer passes the verbatim
  check against its source, and a secret in no known shape that scribe was
  not told about is not masked.

### Alternative

Let each writer redact independently. A new writer or field could bypass a check that belongs at the durability boundary.

## A domain library crate and a CLI crate

**Recorded:** 2026-09 · [ORB-13117]
**Code anchors:** `Cargo.toml` `[workspace] members`; `scripts/check-dependency-direction.sh::policy`

**Superseded by:** [Four crates: domain, store, use cases and CLI](#four-crates-domain-store-use-cases-and-cli) (for the crate count)

> For the crate count (2026-11-24, [ORB-27707]): scribe is
> four crates, `scribe-domain`, `scribe-store`, `scribe-core` and `scribe`. The
> domain/surface boundary this entry set up stands: clap is still
> unreachable from every library crate.

### Context

STD-02 asks for an enforceable boundary between the domain and the surface.
The domain must not know about argument parsing, terminals or log
subscribers, and scribe has three surfaces (hooks, the Orbit backend, the
CLI) over one domain.

### Decision

Two crates: `scribe-core` (library; business logic and persistence) and
`scribe` (binary; composition, adapters and surfaces). Cargo makes clap
unreachable from the core rather than merely banned. Further crates still
need an STD-02@4 §R7 reason; the default for new code is a module in one of
these two.

### Consequences

- The domain/surface boundary is enforced by the compiler plus
  `check-dependency-direction.sh`, not by review.
- Cost: two manifests, a `[workspace.dependencies]` table, and `pub` on the
  core's API where one crate would use `pub(crate)`.

### Alternative

Keep domain and CLI in one crate. Module visibility alone would then have to prevent CLI dependencies from reaching the domain.

## Persistence is one module inside the core crate

**Recorded:** 2026-09-26
**Code anchors:** `crates/scribe-store/src/lib.rs` (the extracted store); `scripts/check-dependency-direction.sh`

**Superseded by:** [Four crates: domain, store, use cases and CLI](#four-crates-domain-store-use-cases-and-cli)

> In full (2026-11-24, [ORB-27707]): persistence earned its own
> crate. `store/` moved out whole as `scribe-store`, and the grep bans that
> kept `crate::store` out of the business modules became crate edges.

### Context

Rules tested through a filesystem are slow and fragile, and a second backend
would mean untangling them first. Four crates (types, domain, storage, CLI)
is heavy without an STD-02@4 §R7 reason.

### Decision

Business logic (`entry`, `capture`, `session`, `ask`, `consistency`,
`verbatim`) does no I/O and never imports `crate::store`. Everything that
touches disk is the `store` module: the `Store` facade over private
submodules `format`, `audit`, `fsio` and `redact`. The dependency-direction
script
bans file and process access, and `crate::store` imports, in every other
core module. When persistence earns its own crate, `store/` moves out whole.

### Consequences

- The capture grammar, ranking and verbatim rules are unit-tested without a
  filesystem.
- Cost: `Store` is a concrete type, not a trait, and the module boundary is
  enforced by visibility and grep, which are weaker than a crate edge.

## Four crates: domain, store, use cases and CLI

**Superseded by:** [Scribe is laid out by app, in four crates: scribe, core, store and tools](#scribe-is-laid-out-by-app-in-four-crates-scribe-core-store-and-tools)

> In full (2026-11-24, [ORB-27921]): scribe is laid out by app, in
> four crates, `scribe`, `scribe-core`, `scribe-store` and `scribe-tools`.
> `scribe-domain` dissolves into the store's contracts, the core's apps and
> the tools. The step-by-step method (no behaviour change per step) stands.

**Recorded:** 2026-11-24 · [ORB-27707] · **Daniel's direction**
**Code anchors:** `Cargo.toml` `[workspace] members`; `scripts/check-dependency-direction.sh`; `ARCHITECTURE.md` (current layout; the earlier domain rings were removed)

Supersedes [A domain library crate and a CLI crate](#a-domain-library-crate-and-a-cli-crate)
for the crate count, and [Persistence is one module inside the core crate](#persistence-is-one-module-inside-the-core-crate).

### Context

Daniel, typed in the chief's chat on 2026-11-24, as ORB-27707 records his
words:

> "scribe needs architectural refactor. scribe-core has no coherent
> structure and flow of data - its mostly a flat structure. store should be
> extracted into its own crate."

> "can you analyze scribe-core and propose a new architecture to bring
> order, predictability, and sensible modularity?"

To the proposal of four crates he answered "Yes, file it", then "and have
lieutenant implement it directly".

At filing, `scribe-core` was about 40k non-test lines in 30 top-level
modules, with import cycles among them. The store was half of it and
imported 22 of the 29 business modules, held rules, and named its methods by
use case. A use case was split across the CLI command, the core's step
functions and the store's write-time checks. The only enforced boundary
was a grep rule between the store and everything else.

### Decision

Four crates, each depending only on the ones before it:
`scribe-domain` ← `scribe-store` ← `scribe-core` ← `scribe`.

- `scribe-domain`: records and pure rules, no I/O, in four rings (base,
  records, transcript, rules) that each import only their own ring or an
  earlier one.
- `scribe-store`: the data root and `scribe.db`; `Store::open`, `read()`
  and `write(|tx| …)` over per-record repositories, and no use-case verbs. A
  check that must be atomic with its write is a domain function run inside
  the caller's `write` closure.
- `scribe-core`: one use-case module per flow under `cases/`; its root
  re-exports the two crates below at their old paths.
- `scribe`: arguments, adapters and rendering; a command parses, calls one
  use case and renders.

The work went in four steps: break the cycles, move the rules out of the
store, lift orchestration out of the CLI's commands, cut the crates. None
of them changed the CLI, the output, the format version or the schema.

The rings are the ones the code dictates, which differ from the proposal's
lists. `group`, `memory`, `message`, `action` and `annotation` sit in rules,
not records, because each imports a rule or a model shape. `transcript`
comes before rules because the rules read transcripts. `config` sits in
rules because it imports `trigger` and `voice` and `pass` imports it.
ARCHITECTURE.md names the import behind each.

### Consequences

- The compiler enforces the boundaries the grep rules used to: the domain
  and the store cannot name a use case, and only `scribe-store` depends on
  `rusqlite` (dev-dependencies are exempt, so tests can stage database
  states). `check-dependency-direction.sh` keeps what a crate edge cannot
  express (std I/O, the environment, mechanism inside the store) and checks
  the ring order inside `scribe-domain`.
- The store's tests that call the use cases live in `scribe-core`, which
  reaches the store's internals through `scribe_store::testing`, compiled
  only under `test-support`.
- Remaining design targets of the proposal, not done in ORB-27707, and the
  captain decides whether they become tasks:
  - the `Models` and `Tasks` ports move into `scribe-core`; this needs
    `ask::answer` to move into the use cases first;
  - `store/init.rs` (project scaffolding) moves to the CLI's composition
    tier;
  - `models.rs` goes away, each feature keeping its request and answer
    shapes beside its rules;
  - refusals become per-rule enums, not one crate-wide `Error`;
  - the store takes the proposed layout (`repo/`, `schema/`, `legacy/`).
- Cost: four manifests and a `test-support` feature in each library crate.
  Many items moved from `pub(crate)` to `pub`, so that crates can reach each
  other. `scribe-core` keeps re-export shims so that public paths did not
  change. The store tests that stayed in `scribe-core` reach store internals
  through a test-only module rather than directly.

### Alternative

Keep the existing flat core and rely on module checks. The store and business rules would remain interdependent and a flow would remain split across layers.

## Scribe is laid out by app, in four crates: scribe, core, store and tools

**Store layout superseded by:** [Scribe-store is laid out by what each unit holds](#scribe-store-is-laid-out-by-what-each-unit-holds-driver-codec-repository-legacy-store). Only the layout inside `scribe-store` (`db/`, `repository/`, `contracts/`); the four crates, one repository per record and shapes-only contracts stand.

**Recorded:** 2026-11-24 · [ORB-27921] · **Daniel's direction**
**Code anchors:** [specs/architecture.md](./specs/architecture.md); `Cargo.toml` `[workspace] members`; `scripts/check-dependency-direction.sh`; `ARCHITECTURE.md`

Supersedes [Four crates: domain, store, use cases and CLI](#four-crates-domain-store-use-cases-and-cli).

### Context

Daniel, 2026-11-24, in the chief's chat (quoted on ORB-27563), on the result
of ORB-27707:

> "scribe refactor needs to be redone."

> "crates/scribe/src/models/codex.rs & crates/scribe/src/models.rs do not
> belong in scribe crate."

> "crates/scribe/src/app.rs --- composition does not belong in scribe.
> scribe-core/src/composition.rs"

> "scribe should just be a cli tool, exposing tools for agents to
> query/update. Any operations that require agent invocations (e.g. session
> pass; delete \"ask\" entirely, not needed) should be executed as orbit
> jobs with agent_invoke activities, passing the transcript data or
> whatever."

His sketch:

```
scribe

core
- apps/{entry,group,session,tag,memory...} these are exported, not runtime; each cli command maps to core/apps/<some_app>; invokes some_app.exec
- runtime.rs calls composition + contains common function shared by apps
- composition.rs

store
- db/ (common fs)
- repository/<apps>/ ()
- contracts/apps

tools (will write parsing and deterministic functions for activities)
```

The four-crate shape had sorted code by layer, so one subject (a group, an
entry) was spread over four crates; it left composition and the model
adapters in the binary; and its use-case folder came out as 50 flat files,
the complaint the refactor started from.

### Decision

Four crates, specified in [specs/architecture.md](./specs/architecture.md):

- `scribe`: parse, call one `scribe_core::app::<app>::exec`, render.
- `scribe-core`: `app/<app>/` (each with `Command`, `Outcome`, `Error`,
  `run` and `exec`), `runtime/` (context, id resolution, errors, audit),
  `composition.rs`, and the interim `providers/` that holds the model calls
  until Orbit jobs replace them.
- `scribe-store`: `db/`, one repository per record, and `contracts/` with
  record shapes only.
- `scribe-tools`: the functions hooks and activities are built from, each
  subject whole in one place (finding, reading and parsing transcripts,
  windows, markers, hook payloads). It has its own `fs` module and uses
  `scribe-store` as needed; a tool that writes takes the caller's `Tx`, and
  it never names `scribe-core`.

`scribe-domain` dissolves into those three homes.

The chief proposed four changes to the sketch: repositories per record
instead of per app; contracts limited to record shapes, with each app's
types and rules in the core; `runtime` limited to the context, resolution,
errors and audit; and `tools` as a pure library below the core instead of
the surface Orbit activities call, because the hooks parse transcripts.
Daniel: "I meant activity calls, but let's go with yours." He then widened
`tools`:

> "allow tools to have its own fs module or import from scribe-store as
> needed. instead of creating logics spread across multiple places"

So `tools` stays a library below the core, but it is not pure: it reads
files through its own `fs` module and uses the store, so that one subject
(a transcript: finding, reading, parsing, cutting a window) is not split
between a reader in the core and a parser elsewhere.

### Alternatives

- `tools` as the entry point Orbit activities call, above the core beside the
  CLI, with parsing in the core (his first reading). Rejected because the
  Stop and capture hooks parse transcripts, so parsing must sit below the
  apps; whatever an activity calls that reads or writes records is an
  ordinary CLI command mapped to an app.
- `tools` as a pure library over bytes and text, importing only the
  store's contracts (the chief's first revision). Replaced by Daniel's
  amendment, because it split each subject between a reader in the core and
  a parser in `tools`. He also offered leaving `tools` out; the chief kept
  it, so the hooks and future activities share one home for that code.
- Repositories per app, as sketched. Rejected because apps and records do
  not line up: the session app writes sessions, messages, proposals, entries
  and memory.

### Consequences

- A change to one subject touches one app folder and the repositories it
  composes. Each app's surface is its `Command`, `Outcome`, `Error` and
  `exec`; apps call each other only through `run` or what `mod.rs`
  re-exports, in an order the guard script holds.
- Departures from the crates, "one repository per record", "contracts hold
  shapes only" or the tools' limits (writes take the caller's `Tx`; no
  `scribe-core` import) go back to Daniel.
- ORB-27921 migrates in the spec's steps 2–6, none changing behaviour;
  ORB-27911 keeps the deletions.
- Cost: a second full move of every file within a day of ORB-27707, which
  churns history and `git blame`, and the interim `providers/` folder lets
  `std::process` into the core until the five model callers are replaced.

## Commands are one module per noun

**Recorded:** 2026-09-26
**Code anchors:** `crates/scribe/src/command/mod.rs`

### Context

One dispatch file with every flag in `cli.rs` reads badly past a few verbs.

### Decision

`commands/mod.rs` holds the `Command` enum of nouns, the audited-command
table and `run`, the one chokepoint. Each noun is a module with its
subcommands, flags, help and handlers; a noun that outgrows one file becomes
a directory split along its verbs (`commands/hook/` has one file per event).
Every surface follows `<tool> <noun> <verb>` (STD-01@2 §R1): the CLI form of
`ask` is `scribe question ask`, and the Orbit backend entry is
`scribe plugin call`.

### Consequences

- Adding a noun is one module plus one variant and one `run` arm.
- Cost: the command tree is spread across modules, so the help goldens are
  its review surface; and `question ask` is wordier than a bare `ask`.

### Alternative

Put all flags and dispatch in one file. As verbs grow, the single file becomes
harder to read.

## Mutating commands are audited through one guard

**Recorded:** 2026-09-26
**Superseded by:** [Command audit moves to the kit’s write-ahead log](#command-audit-moves-to-the-kits-write-ahead-log) (2026-11-29, [ORB-28629])
**Code anchors:** `crates/scribe-core/src/runtime/audit.rs::AuditGuard` (historical; replaced by `cw_app::AuditLog` in [ORB-28629]); `crates/scribe-core/src/app/entry/mod.rs::Command` (app audit declaration)

### Context

A store changed by hooks in several sessions and by routines needs an answer
to "what changed it, and did that work", without making reads write
(STD-01@2 §R31).

### Decision

An RAII `AuditGuard` at the dispatch chokepoint (STD-02@4 §R24), starting
in the failure state, told the outcome by `mark_result`, writing one JSON
line to `<root>/audit.jsonl` on drop. `Command::audit` declares per command,
exhaustively, whether it is audited; reads return `None`. Lines hold
identifiers only (command, entry or session id, status, stable error code,
timing), never `said`, `content` or model text (STD-05@1 §R13). The log
fails open with a warning (STD-02@4 §R31).

### Consequences

- A panic or early return in a hook is logged as a failure, and a refused
  `#scribe` leaves an audit line with its error code.
- Cost: every audited command pays a second lock and an `fsync`, and the
  log grows without rotation.

### Alternative

Have each mutating handler write its own audit line. A central guard makes the
declaration exhaustive and includes failures.

## --json is the one alias for --format json

**Recorded:** 2026-09 · [ORB-13117]
**Code anchors:** `crates/scribe/src/cli.rs::GlobalArgs`, `crates/scribe/src/cli.rs::Cli::parse_args`

### Context

STD-01 R7 requires `--json` on every data command; R3 wants one spelling
per concept, and `--format` must exist for `table` and `auto`.

### Decision

`--json` is a global boolean, shorthand for `--format json`, and the only
alias. A conflict with `--format` is checked after parsing and reported as a
usage error (exit 2).

### Consequences

- Scripts can rely on `--json` everywhere, humans on `--format`.
- Cost: two spellings of one mode and a hand-written conflict check.

### Alternative

Add separate aliases for each output format. That would multiply spellings for
one concept.

## A list's JSON is an envelope with total and truncated

**Recorded:** 2026-09 · [ORB-13134]
**Code anchors:** `crates/scribe/src/output/common/record.rs::Envelope`

### Context

A list capped by `--limit` must say so in its machine payload (STD-01@2
§R34), and turning a shipped bare array into an envelope later is a
breaking change (§R10).

### Decision

Every list's JSON is `{"<records>": [...], "total": N, "truncated": bool,
"warnings": [...]}`, where `<records>` names the noun (`entries`,
`sessions`, `proposals`, `tags`) and `warnings` lists the record files left
out because they did not parse
([below](#one-malformed-record-makes-its-file-corrupt)); an empty result is
the same envelope with empty arrays. Filters
apply before the limit (§R33), and a cut list says so on stderr in every
mode.

This departs from STD-01@2 §R10 ("field names MUST be stable") and the
workspace guide's list-envelope contract for one key: S1 renames the
template's `notes` key to `entries`. The note domain is removed in S1, and no
scribe release exists (no tag; the CHANGELOG has only `Unreleased`), so the
rename is the one break recorded here. From the first release the names are
stable.

### Consequences

- A capped page cannot pass for a complete one.
- Cost: `jq '.entries[]'` instead of `jq '.[]'`, and every list verb
  inherits the envelope.

### Alternative

Return a bare JSON array. A consumer could not tell a truncated page from a complete result without another contract.

## The store lock uses std file locks, not a crate

**Recorded:** 2026-09 · [ORB-13117]
**Code anchors:** `crates/scribe-core/src/store/fsio.rs::LockGuard` at `312fb78d9444` (historical; the file layer later moved to cw-fs)
**Superseded by:** [The file layer is the cw-kit's cw-fs](#the-file-layer-is-the-cw-kits-cw-fs) (lock implementation).

### Context

STD-03 R6 needs a kernel advisory lock released on holder death; Rust 1.89
stabilized `File::lock`/`try_lock`.

### Decision

`std::fs::File::try_lock` with an in-process polling deadline;
`rust-version` is 1.89. Prefer std over a crate whenever std covers the
need.

### Consequences

- One fewer dependency to audit.
- Cost: no blocking-with-timeout primitive, so the wait is a 20 ms poll;
  concurrent `#scribe` lines in several sessions queue on it.

### Alternative

Use an external locking crate. At the time the standard library supplied the required advisory lock, so the extra dependency added an audit burden.

## clap without color or terminal-width features

**Recorded:** 2026-09 · [ORB-13117]
**Code anchors:** `Cargo.toml` `[workspace.dependencies] clap`

### Context

STD-01 R17 requires the color/TTY decision in one place; clap's `color` and
`wrap_help` features query the terminal themselves and would make help
goldens machine-dependent.

### Decision

clap is built with `default-features = false`, without `color` or
`wrap_help`.

### Consequences

- Help renders byte-identically everywhere, so goldens are stable.
- Cost: no colored or wrapped help.

### Alternative

Enable clap color and help wrapping. Its terminal checks would compete with the
central TTY decision and make help goldens machine-dependent.

## Usage errors keep clap's rendering

**Recorded:** 2026-09 · [ORB-13117]
**Code anchors:** `crates/scribe/src/output/common/console.rs::finish_parse_error`

### Context

clap's usage errors carry a tip, the usage line and a pointer to `--help`,
the actionable detail STD-01 R21 asks for.

### Decision

In human mode usage errors keep clap's multi-line rendering (first line
`error: …`, exit 2); in JSON mode they are one `{"error","code":
"usage_error"}` object. STD-01@2 §R19 allows this rendering
([ORB-13134]), so it is not a deviation.

### Consequences

- Wrappers branch on exit code 2 and the stable `code`.
- Cost: human-mode stderr has several lines for a usage error and one for a
  command failure.

### Alternative

Replace clap’s usage message with a custom human rendering. The existing
rendering already supplies the actionable usage and help pointer.

## standards-check warns locally and fails in CI

**Recorded:** 2026-09 · [ORB-13117]
**Code anchors:** `Makefile` `standards-check`; `.github/workflows/ci.yml` `STANDARDS_STRICT`

### Context

Standards are vendored into `docs/standards/` by the constellation's sync,
which may run after the repository is created.

### Decision

Without `docs/standards/check.sh`, `make standards-check` warns and exits
0 unless `STANDARDS_STRICT=1`, which CI sets.

### Consequences

- A just-created copy passes `make ci` locally.
- Cost: a local `make ci` can pass while CI fails, until the standards are
  vendored.

### Alternative

Fail every local run when the vendored checker is absent. The chosen local
warning allows a checkout to be built before standards are synced; CI remains
strict.

## Store format upgrades are an append-only registry

**Recorded:** 2026-09 · [ORB-13134]
**Code anchors:** `crates/scribe-store/src/codec/mod.rs::FORMAT`; `crates/scribe-core/src/store/format.rs::UPGRADES` at `3d8aa6abf85e` (historical file-store upgrades)

**Superseded by:** [The file store's archives move into scribe.db once](#the-file-stores-archives-move-into-scribedb-once)

> In full (2026-11-23, [ORB-26657]): the documents live in
> `scribe.db`, whose shape changes are SQL migrations on `user_version`;
> phase 8 removed `format.rs` and `UPGRADES` with the file decoders. `FORMAT`
> is now in `store/codec.rs` and versions an export and the stamps.

### Context

An older build that loads a document with a field it does not know and
rewrites it drops that field (STD-02@4 §R16, STD-03@2 §R10); STD-03@2 §R23
wants every layout change shipped as an appended migration.

### Decision

Each persisted document (entry file, session record, control, proposals)
carries `format`, one number for the whole store. A shape change bumps it and
appends one step to `UPGRADES`; the step is given which document it is
upgrading, so a change to one type passes the others through. Shipped steps
are never edited. A newer format is refused
for reads and writes; reads upgrade in memory only. The plugin's documents
start at format 1 with empty registries: the template's `notes.json` is not
carried over because no scribe store exists yet.

### Consequences

- Older builds refuse newer stores instead of damaging them.
- Cost: even an additive field locks older builds out until they upgrade,
  which matters because an older scribe binary left on `PATH` refuses the
  store until it is replaced.

### Alternative

Change a shipped format in place. An older reader could then rewrite a document while dropping fields it does not understand.

## Store state is owner-only and checked on every load

**Recorded:** 2026-09 · [ORB-13134]
**Code anchors:** `crates/scribe-store/src/driver/file.rs` (current file boundary); `crates/scribe-core/src/store/fsio.rs` at `312fb78d9444` (historical checks)

**Superseded by:** [Store state refuses any group or other mode bit](#store-state-refuses-any-group-or-other-mode-bit) (in part)

### Context

Entries and session records are Daniel's personal data. STD-05@1 §R8 wants
state created owner-only; §R9 wants it refused when foreign-owned, writable
by others or reached through a link. A repair is a write, which reads may
not do.

### Decision

The root and subdirectories are created `0700`, files `0600`. Every load,
reads included, refuses a directory or file owned by another uid or
writable by group or others, naming the `chmod` that fixes it, and refuses a
record file, document, subdirectory or lock file that is a link (the root
itself may be one). Nothing is repaired automatically. On
non-unix platforms the checks are no-ops.

### Consequences

- Another local user can neither read the store nor plant one.
- Cost: a store copied in under a loose umask is refused until Daniel runs
  the named `chmod`.
- Superseded in part, 2026-11-10 ([ORB-24006]): the check refused only group
  and other write bits, so a group or other read bit was accepted. See
  [store state refuses any group or other mode bit](#store-state-refuses-any-group-or-other-mode-bit).

### Alternative

Repair unsafe permissions during reads. That would turn a read into a write and
hide the condition from the user.

## Store state refuses any group or other mode bit

**Recorded:** 2026-11-10 · [ORB-24006]
**Code anchors:** `crates/scribe-store/src/driver/file.rs` (current file boundary); `crates/scribe-core/src/store/fsio.rs` at `312fb78d9444` (historical mode checks)

### Context

The security and QA review of 2026-11-10 found that the load check refused
only group and other write bits. A `0755` root and a `0644` `config.toml` were
read without a refusal, so another local user could read Daniel's entries and
config. That contradicts the consequence recorded above, that another local
user can neither read the store. STD-05@1 §R9 asks only that state not be
writable by others; §R8 asks for owner-only modes.

### Decision

Every load refuses a root, subdirectory, record file, document or `config.toml`
that any group or other mode bit reaches (`mode & 0o077 != 0`), read and
execute bits included. A write refuses the same way for the lock file, since
loads take no lock. It names the `chmod 700` or `chmod 600` that fixes it. Nothing is repaired automatically, and reads still never write.
This supersedes the write-only check recorded above.

### Consequences

- Another local user can neither read nor traverse the store, as the
  decision above claimed.
- Cost: a `config.toml` made under a `022` umask (`0644`, the usual mode of a
  hand-written file) is refused until `chmod 600`, and a `0755` root until
  `chmod 700`. The refusal names the fix.
- STD-05@1 §R9 requires less than this (no group or other write). Owner-only
  is stricter than the standard, so it is a tightening, not a deviation.

### Alternative

Continue refusing only group and other write bits. That leaves personal data
readable by other local users.

## One malformed record makes its file corrupt

**Recorded:** 2026-09 · [ORB-13134]
**Code anchors:** `crates/scribe-store/src/codec/mod.rs::parse_frontmatter`; `crates/scribe-store/src/repository/entry.rs`

### Context

STD-02@4 §R32 wants one bad item isolated while the rest proceed. A file
that is rewritten whole, if read past a bad record, would be rewritten
without it: data loss.

### Decision

Deviation from STD-02@4 §R32 within one file: an entry file, session
record, control or proposals document that fails to parse (bad YAML or JSON,
an unknown or missing key, an id that does not match its path) is refused as
`store_corrupt`, naming the file, and nothing rewrites it. Across files the
rule holds: `ask` and the entry and session lists skip a corrupt record
file, report it on stderr and in the payload's `warnings`, and answer from
the rest; `show` of it fails, and a write to it refuses. Only parse failures
are skipped: a link, loose modes or a newer format refuses the whole command,
since they say the store, not one record, cannot be trusted.

### Consequences

- A damaged file is never partially rewritten, and one bad tag does not
  silence the others.
- Cost: `control.json` and `proposals.json` are one file each, so one bad
  proposal hides them all (and one bad switch, every session's `on`) until
  it is fixed by hand.

### Alternative

Skip the malformed item within a file and rewrite the rest. A whole-file rewrite
would silently discard that item.

## Missing gate tools warn locally and fail in CI

**Recorded:** 2026-09 · [ORB-13134]; extended to `ruff` and `shfmt` 2026-12-10 · [ORB-34214]
**Code anchors:** `Makefile` `missing_tool`, `fmt`, `fmt-check`, `test`, `goldens`, `deny`, `ci-fast`

### Context

STD-04@2 §R10 says a gate whose tool is missing fails; `cargo-nextest`,
`cargo-deny`, `ruff` and `shfmt` are not installed everywhere this repository
is built.

### Decision

Deviation from STD-04@2 §R10 for local runs only: without `cargo-deny` the
supply-chain check is skipped, without `cargo-nextest` tests run under
`cargo test`, and without `ruff` or `shfmt` the Python or shell format check is
skipped, each with a warning. Under `CI=true` any missing tool fails.

### Consequences

- A fresh clone passes `make ci` with cargo (including `rustfmt` and `clippy`) installed.
- Cost: a local green `make ci` without those tools is weaker than CI's.

### Alternative

Fail locally whenever an optional gate tool is absent. The local fallback keeps
development possible; CI enforces tool availability.

## Environment settings fall back rather than refuse

**Recorded:** 2026-09 · [ORB-13134]
**Code anchors:** `crates/scribe/src/output/common/console.rs::Console`; `crates/scribe/src/output/common/console.rs::init_logging`

### Context

STD-02@4 §R28 refuses a bad configuration value at load; STD-01@2 §R8
requires an unrecognized output-format variable to fall back to `auto`.

### Decision

Deviation from STD-02@4 §R28 for the environment: an unrecognized
`SCRIBE_FORMAT` means `auto`, and an unparseable `SCRIBE_LOG` is reported
once and replaced by `warn`. `config.toml` is not environment: a bad key or
value there is refused at load, naming the key, and a hook that cannot load
it replies with that error instead of capturing.

### Consequences

- A stray variable never stops a command.
- Cost: an unrecognized `SCRIBE_FORMAT` gives no warning.

### Alternative

Reject an unrecognized environment value. That would stop a command for a stray environment setting and conflict with the output-format fallback requirement.

## Standard rules the plugin brings into force

**Recorded:** 2026-11 · [ORB-21747]
**Standing rule:** Apply each adopted standard from the slice that first exercises the behavior it governs.

### Context

The template recorded which rules of STD-01@2, STD-02@3, STD-03@2,
STD-04@1 and STD-05@1 it met only because it did not do what they govern.
The plugin does several of those things.

### Decision

These rules bind from the slice that starts doing what they govern:

- Spawned model processes (S3): STD-03@2 §R11–§R15 (process group, kill
  and reap, drained output) and STD-05@1 §R10–§R12 (cleared, allowlisted
  environment; no secret in argv).
- Provenance and authority (S2): STD-05@1 §R1, §R2 (the hook payload is a
  claim; host and transcript checks stamp the cite), §R5 (documented as an
  accident guard).
- Plugin surface (S5): STD-05@1 §R3 (capability, not listing, keeps agents
  off the mutating tools), §R20 (model calls are operator-configured).
- Free text persisted (S1): STD-05@1 §R13, §R14 (one redactor).
- Installed defaults (S4): STD-03@2 §R25 for the seeded `config.toml` and
  routines, which are created once and never overwritten. S2 seeds
  nothing: an absent `config.toml` means the built-in defaults.
- Unattended work (S4, S6): STD-03@2 §R22 through Orbit's routine limits
  plus each model budget.

Still not exercised: destructive CLI verbs (STD-01@2 §R5; `forget` is a
`#scribe` instruction, not a command), async code and nested locks
(STD-03@2 §R1–§R3), listeners (STD-05@1 §R16–§R19), git automation
(STD-03@2 §R32).

### Consequences

- A reviewer checks each slice against its rows here.
- Cost: the list goes stale unless the slice that starts doing one of these
  things also edits it.

### Alternative

Leave the template’s non-applicability assessment in place. That would miss
rules when the plugin begins to exercise their governed behavior.

## Frontmatter is parsed by yaml_serde, and config.toml by toml

**Recorded:** 2026-11 · [ORB-21753]
**Code anchors:** `Cargo.toml` (`yaml_serde`, `toml`, `unicode-normalization`); `crates/scribe-store/src/codec/mod.rs::parse_frontmatter`; `crates/scribe-core/src/config.rs::Config::parse`

### Context

[Records are Markdown with YAML frontmatter](#one-markdown-file-per-record-metadata-in-yaml-frontmatter),
which needs a YAML parser behind serde. `serde_yaml` is archived and
unmaintained; `serde_yml`, its best-known fork, carries a soundness
advisory; `saphyr` parses YAML but leaves serde to a separate, younger
crate. Frontmatter is
refused on an unknown or missing key, so the parser must hand serde a
complete mapping and refuse a repeated key. `config.toml` is TOML by the
design, and the verbatim check needs Unicode NFC.

### Decision

`yaml_serde` (MIT; the YAML organization's maintained continuation of
`serde_yaml`, on the pure-Rust `libyaml-rs`) parses frontmatter into a
mapping, which rejects repeated keys; the format probe and the `kind` check
run on the mapping, then `deny_unknown_fields` structs take the rest.
Nullable fields that must be present (`superseded_by`, `review_after`,
`message`, `scribed_through`) use a deserializer that errors when the key is
absent rather than defaulting it. `toml` 1 (parse and serde only, no writer)
reads `config.toml`, and `unicode-normalization` gives the NFC for
`verbatim::contains`. All three pass `cargo deny`.

### Consequences

- Records stay plain YAML that Daniel can edit; a typo is refused, naming
  the file and key, rather than silently dropped.
- Cost: three new dependency trees to track. YAML's typing still bites a
  hand edit: the parser follows YAML 1.2, so `title: on` is text, but
  `title: true`, `title: 12` or `title: null` is refused as corrupt until it
  is quoted. The writer (S2) serializes through `yaml_serde`, which quotes
  such values.

## S2 refuses forms 3 and 4 rather than guessing

**Code anchors:** `crates/scribe-core/src/capture.rs` at `bcdb05ad79a0` (historical S2 grammar; forms 1–3 were later removed)

**Superseded by:** [A referent with nothing before it is refused](#a-referent-with-nothing-before-it-is-refused) (for form 3)

### Context

Form 3 (`#scribe add it to <tag>`) needs a model to resolve the referent
(S3), form 4 (`#scribe accept|reject|forget …`) needs proposals (S6), and
`#scribe distill` needs S7. S2 has none of them, and a bare form-2 reading
of `add it to decisions` would record the word "it".

### Decision

S2 recognises those shapes and refuses them with `unsupported_instruction`,
echoing the refusal. A form-3 line whose tag is not configured is refused as
`unknown_tag` first, so the reply already lists the tags.

### Consequences

- Nothing is ever recorded from a misread instruction; Daniel sees why.
- Cost: until S3 a `#scribe add that to decisions` does nothing but echo.
- Superseded for form 3 by S3 ([ORB-21778]), which resolves referents
  ([2_design.md §4.3](./2_design.md#43-resolving-this-and-it)); form 4 and
  `distill` are still refused this way.

## A referent with nothing before it is refused

**Recorded:** 2026-11 · [ORB-21778]
**Code anchors:** `crates/scribe-core/src/capture.rs::resolve` at `a8c8a5789e25` (historical; the referent call was later removed)

### Context

[2_design.md §4.3](./2_design.md#43-resolving-this-and-it) says a form-3
line always writes one entry, falling back to the previous assistant
message. A session's first prompt, or one that reaches the hook before
Claude Code has written the transcript, has no earlier message: there is
nothing to ask the model about and nothing to fall back to. A session where
only Daniel has spoken has no assistant message.

### Decision

With no earlier message the line is refused as `no_referent` (audited like
any refusal) and no model is called. With earlier messages but no assistant
one, the fallback is the latest message, cited with its role. Every other
case writes exactly one entry, as the design says. A replayed line is found
by its cite before the transcript is read, so it never calls the model
again.

### Consequences

- An entry never holds empty or invented content, and the echo tells Daniel
  to write the content itself.
- Cost: "one instruction never produces zero entries" has one exception,
  and Daniel must retype a referent typed as a session's first prompt.

### Alternative

Create an entry from a nonexistent prior message or call the model with no
referent. Neither has evidence to cite.

## One audit line per hook outcome, none for a no-op

**Further refined by ORB-41245:** A save of typed messages that wrote or
failed is one outcome of its own (`target` `messages:<id>`), so a `/scribe`
line that changes no switch, and a `SessionEnd`, can write one. A save that
found nothing to store writes none.

**Further refined by ORB-27172:** The log holds the outcomes a hook reports,
not every row a hook writes, and a prompt with no `#scribe` line can add one.
A `/scribe` switch is marker-free: `on`, `off`, a link (`/scribe on --from`,
`/scribe link`), `catalog` and `continue` each report one success outcome
(`target` `session:<id>`) when they change state, and a refusal reports a
failure outcome with its code. A no-op (`on` while on, a link already made)
reports none. A group turn capture reports one success outcome per run that
inserts at least one new eligible turn, however many it inserts; a run that
inserts none reports none, even when it moved a member's capture cursor.
A member's cursor passes turns already stored (`ON CONFLICT DO NOTHING`
counts zero new rows). Claude capture also advances the transcript byte
position through records that produce no eligible turn. That bookkeeping is unlogged, as
[§17](./2_design.md#17-session-groups-and-seats) records.
**Code anchors:** `crates/scribe-core/src/runtime/audit.rs::HookOutcome`; `crates/scribe-core/src/app/hook/scribe_command.rs`; `crates/scribe-core/src/app/hook/session_start.rs`; `crates/scribe-store/src/repository/group/membership.rs`; `crates/scribe-store/src/repository/group/claude.rs`

### Context

One prompt can hold several `#scribe` lines, some written and some refused,
and nearly every prompt and every `Stop` changes nothing. One line per
command would either lose which line failed or log every keystroke.

### Decision

A hook result carries its outcomes: an entry written or a cite filled
(`target` the entry id), a line refused or failed (`target`
`session:<id>`, `error_code`), or a group member's new typed turns stored
(`target` `session:<id>`, no `error_code`, one per run that stored any), or a
`/scribe` switch, link, catalog or continuation that changed state (`target`
`session:<id>`, no `error_code`), or a deferred ancestry check that a session
start records or a typed prompt consumes (`target` `session:<id>`, no
`error_code`). The guard writes one audit line per outcome and none when there
are none; a hook that fails before a result (an invalid payload) writes one
failure line.

### Alternatives

- **One audit line per command.** Rejected in the Context: it either loses
  which `#scribe` line failed or logs every prompt.

### Consequences

- The audit log shows every outcome a hook reports, with ids and codes only;
  it does not show every row a hook writes (see the refinement above).
- Cost: the log cannot show that a prompt changed nothing, and it omits
  bookkeeping such as capture cursors, displaced-turn skips and the transcript
  byte position, so a reader infers those from the store.
- A group turn capture shows that a member's turns were stored, once per run,
  with no content; the turns themselves stay out of the log.
- A replay writes no audit line; it changed nothing.

## The provenance check allows a missing transcript

**Code anchors:** `crates/scribe/src/command/hook/payload.rs`

### Context

STD-05@1 §R1 treats the hook payload as a claim. Claude Code may run a
session's first `UserPromptSubmit` before it writes the transcript file.

### Decision

The path must be absolute, inside the transcripts directory, named
`<session_id>.jsonl` and, when it exists, a regular file owned by this uid;
a missing file passes. A failure records nothing and replies
`provenance_failed` for each line.

### Consequences

- The first prompt of a session can be captured.
- Cost: a forged payload naming a not-yet-existing transcript path passes;
  like the rest of the check this is an accident guard (STD-05@1 §R5), not
  a defence against a same-user process ([2_design.md §9](./2_design.md#9-concerns--honest-limitations)).

### Alternative

Refuse a missing transcript. Claude Code can submit the first prompt before
creating it, so that would reject a legitimate first turn.

## sha2 hashes the prompt

**Code anchors:** `Cargo.toml`; `crates/scribe-store/src/digest.rs::prompt_sha256`

### Context

The idempotency key and the `Stop` hook's transcript match both need the
prompt's SHA-256, which `cite.prompt_sha256` already names.

### Decision

The RustCrypto `sha2` 0.10 crate (MIT or Apache-2.0, pure Rust), added as a
workspace dependency of `scribe-core`; it passes `cargo deny`.

### Consequences

- Cost: one more small dependency tree to track.

### Alternative

Implement SHA-256 locally. Using the established pure-Rust crate avoids
maintaining a cryptographic implementation.

## The Claude Code package installs from a local marketplace

**Code anchors:** `plugin/.claude-plugin/marketplace.json`;
`plugin/claude-code/`

### Context

Claude Code installs plugins from a marketplace. scribe is not published to
one, and the package must install from a checkout.

### Decision

`plugin/` is a one-plugin marketplace, `scribe-local`, whose plugin source
is `./claude-code`; `claude plugin install scribe --marketplace ./plugin`
installs it. The hooks run `scribe` from `PATH` (`make install`).

### Consequences

- Installing needs no network and no publication.
- Cost: the package and the binary are installed separately and can drift;
  a missing binary makes each hook fail visibly in Claude Code.

### Alternative

Publish the package to a remote marketplace. A local marketplace installs
directly from the checkout without a publication dependency.

## A session pass counts its failures from the audit log

**Code anchors:** `crates/scribe-core/src/store/mod.rs` at `312fb78d9444` (historical); `crates/scribe-core/src/app/session/rule/control.rs` (later failure counter)

**Superseded by:** [A failed pass stays due, and Daniel runs the pass by hand](#a-failed-pass-stays-due-and-daniel-runs-the-pass-by-hand)

### Context

[2_design.md §5.3](./2_design.md#53-a-pass) clears `due` after three failed
passes in a row. Keeping a counter in `control.json` or the record changes
a persisted shape, which bumps the store format for one integer.

### Decision

Every session pass already writes one audit line, `command` `session pass`,
`target` `session:<id>`, with its status and code. The count is the run of
non-`ok` lines for that target since the last `ok` one, plus the current
failure. No persisted shape changes.

### Consequences

- The count survives restarts and needs no new store state.
- Cost: an audit log that cannot be read, or lines lost to an append
  failure, under-count, so a session may cost one or two more model calls
  before `due` is cleared.
- Superseded by
  [a failed pass stays due, and Daniel runs the pass by hand](#a-failed-pass-stays-due-and-daniel-runs-the-pass-by-hand):
  no failure clears `due`, and `failures_in_a_row` is gone. The later
  bounded-retry decision counts failures in control state for scheduling,
  without reintroducing a give-up threshold.

## A failed pass stays due, and Daniel runs the pass by hand

**Recorded:** 2026-11 · [ORB-23829] · **Overridable by Daniel**
**Code anchors:** `crates/scribe/src/command/session/pass.rs` (`failed`,
`PassArgs`); `crates/scribe-core/src/app/session/rule/control.rs` (`chosen`);
`crates/scribe/src/output/mod.rs` (`finish`); `crates/scribe/src/command/plugin.rs`
(`failed_passes`)

**Superseded by:** [Session passes run as an Orbit job, not an in-process model call](#session-passes-run-as-an-orbit-job-not-an-in-process-model-call) (in part)

> In part (2026-11-24, [ORB-28142]): `scribe.session-pass` is removed, so
> no plugin tool answers the `session_pass_failed` and "not retryable" promise in the
> Decision below. The CLI rule there stands with its streams kept apart: a run with a
> failed pass prints its report to writable stdout, then exits 1 with a `session_pass_failed`
> diagnostic on stderr (a JSON object carrying the code in JSON mode). On a closed stdout it
> exits 0 with no aggregate pass error. The plugin's session-pass steps report a failed
> session in their own payloads. `scribe.session-pass-apply` returns `status: "failed"`, moves
> the cursor on, and carries the `error_code` in `pass` when it recorded the failure.
> `scribe.session-pass-fail` records backoff only when its basis still names a switched-on,
> unforgotten session whose record revision is unchanged; a null `basis` or a stale basis
> writes no backoff and returns `{"pass": null}`. Otherwise it returns `{"pass": ...}` with
> the model code, or, with `abort: true`, a plugin error with that model code, not retryable,
> naming the session. With `abort: true` and no pass recorded it answers the generic message
> with `model_failed`, not retryable. In every case the session stays due
> ([plugin envelope](./specs/output-contract.md#plugin-envelope)).

### Context

On the Mac the Orbit clock's `PATH` holds no `claude`, so from 2026-11-08
20:00Z every routine pass failed with `model_unavailable`. The third
failure in a row cleared `due` whatever the code, so five sessions were
left on, not due and without a record, and the routine run still reported
success. Daniel, 2026-11-10: "I don't think we need automatic scribe
updates. I can just run "scribe session pass" - simpler and less noisy."
The `scribe-session-pass` routine was switched off that day.

### Decision

- Daniel can run `scribe session pass` by hand where `claude` is on
  `PATH`. Later on 2026-11-10 he reversed the manual-only choice: "perhaps
  routine was not a bad idea then? let's add that back". Once a host enables
  the routine, it runs every 5 minutes; see the windowing decision below.
  No setting names another `claude`. The plugin keeps
  shipping the routine and its job, seeded disabled.
- A failed pass, of any code, keeps the previous record and leaves `due`
  set; there is no give-up bound. The later windowing decision preserves
  successful checkpoints, adds bounded automatic backoff, and lets Daniel
  retry immediately with `--session`. `gave_up` stays in the `--json`
  report, always `false`.
- A run with any failed pass prints its report and then, on writable stdout, exits 1 with
  `session_pass_failed`, naming each failed session and its code (on a closed stdout it exits 0
  with no aggregate pass error); `scribe.session-pass` answers the same code and message, not retryable.
- `scribe session pass --session <id>` (repeatable) passes the named
  sessions whether or not they are due, each once and without the
  five-per-run cap, and refuses a session that is not on
  (`session_not_on`). It is the supported way to pass a session whose `due`
  an earlier give-up cleared.

### Consequences

- A failure is seen when it happens, on Daniel's terminal, and nothing is
  dropped: automatic runs retry after backoff, and explicit sessions retry
  immediately.
- The five sessions stranded by the old rule are passed with `--session`;
  no one edits `control.json` by hand.
- Cost: a session that keeps failing remains due indefinitely. The later
  backoff caps repeated model cost at one attempt per hour, while the
  enabled routine checks every 5 minutes and the manual command remains
  available.

### Alternative

Clear `due` after three failures. That left enabled sessions without records
after a persistent missing-model error.

## Consecutive windows and bounded retries keep session passes cheap

**Recorded:** 2026-11-10 · [ORB-23853] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-tools/src/window.rs::window_with_limits`; `crates/scribe-core/src/app/session/rule/control.rs`; `crates/scribe-core/src/app/session/pass/mod.rs`

### Context

A first pass sent 53,852 characters to Haiku. XML message framing and tags
inside the transcript were followed by malformed structured output: later
fields landed inside the `goals` string as XML. Daniel: "The point of
scribe was to use a cheap model". At 03:37Z on 2026-11-10 he also reversed
manual-only operation: "perhaps routine was not a bad idea then? let's add
that back". The Mac enabled the 5-minute routine that day. Daniel then
settled the shipped default: plugin-seeded routines start disabled for the
operator to review, following Orbit's convention.

### Decision

- Keep `claude-haiku-5-5`. Send consecutive oldest-first windows, default
  40 messages or 15,000 Unicode characters of message content, configurable
  with positive `[catalog] window_messages` and `window_chars`. Include
  pasted content in that budget. A single oversized message is cut with a
  marker inside the limit; headers and the previous record are additional.
- Each window receives the persisted record so far (none initially) and
  produces the whole updated record. Use plain headers for messages,
  pasted blocks and the previous record; retain ids for citations and the
  rule that messages are data. Keep one fresh validation retry per window,
  every field limit and topic/term reuse. Terms must name a user message
  already processed and quote its own words verbatim.
- Checkpoint every valid window through the store lock, redaction and
  `write_atomic`, advancing `scribed_through` and the record-update count
  `passes`. Keep the session due until all windows finish; only then
  finalize an ended session. A failed later window resumes from the last
  checkpoint. JSON adds per-session `windows`, successful checkpoints in
  this invocation, including those before failure.
- Keep consecutive failure count and `retry_after` in `control.json`,
  bumping the global store format to 2 with an appended format-1 upgrade.
  Retry automatically after 5, 10, 20, 40, then at most 60 minutes; success
  or switching off resets backoff. Keep the session due, never give up.
  `scribe session pass --session <id>` ignores the delay.
- The routine continues to ship seeded disabled, unchanged. Each host
  enables it with `orbit routine enable`; then it runs every 5 minutes.
  Daniel can also use the manual command. The CLI finishes all windows;
  the routine starts no further window after its existing 50-second
  start-by deadline and counts the unfinished session in `remaining`.

### Alternatives

- **One prompt for the whole delta.** Rejected: the first pass sent 53,852
  characters to Haiku and the structured output came back malformed.
- **A larger model for the long delta.** Rejected: Daniel's point was to use a
  cheap model.

### Consequences

A large delta costs several cheap calls instead of one large prompt, and
an interruption or failure preserves earlier work. Old stores remain
readable without writes; the next mutation writes format 2. This does not
fix the Mac clock's missing `claude` PATH entry: the host must make the CLI
reachable before enabling the routine. Live Haiku validation on Daniel's
Mac remains an operator check after installation.

- Cost: a large delta takes several model calls over several runs, and a
  session that keeps failing stays due, retried at most once an hour, never
  given up.
- Cost: nothing is summarised until an operator enables the routine on a host,
  because it ships disabled.

## A pass finds its transcript by session id

**Code anchors:** `crates/scribe/src/command/session/pass.rs` (`find`)

### Context

`control.json` keeps `{on, since, due, final}` per session, not the
transcript path the hooks saw, and adding it is a format bump.

### Decision

A pass looks for `<transcripts>/<project-dir>/<session-id>.jsonl` across
Claude Code's project directories (by name, first match), then applies the
hooks' provenance check (this user's regular file, inside the transcripts
directory, named for the session). The record's `cwd` and `started` come
from the transcript's first message.

### Consequences

- No persisted-shape change, and the pass never trusts a path from a hook
  payload it did not see.
- Cost: one directory listing per due session; a transcript moved out of
  the projects directory leaves the pass `waiting`.

### Alternative

Persist the transcript path in control state. That would require a
persisted-format change for information recoverable by session id.

## `/scribe off` clears a pending pass

**Code anchors:** `crates/scribe-core/src/app/session/rule/control.rs` (`switch`)

### Context

[2_design.md §5.1](./2_design.md#51-switching-on-and-off) says `off` stops
further passes and keeps the record. A pass due at the moment of `off`
could still run.

### Decision

`off` clears `due` and `final` as well as `on`, and a pass only runs for a
session that is on and due. Messages after the last pass are not recorded.

### Consequences

- `off` means no model reads the session again until `on`.
- Cost: turns between the last pass and `off` stay out of the record;
  `/scribe on` again marks a pass due that picks them up.

### Alternative

Leave an already-due pass queued. It could run after the user had turned capture
off.

## `/scribe` ships a command file that expands to itself

**Code anchors:** `plugin/claude-code/commands/scribe.md`;
`crates/scribe-tools/src/marker/control.rs` (`parse`)

### Context

Without a command file Claude Code may answer `/scribe` with "unknown
command" before `UserPromptSubmit` runs; with one, the prompt the hook sees
may be the typed line or the expanded body, and a plugin command may be
named `/scribe:scribe`.

### Decision

`commands/scribe.md` (`disable-model-invocation: true`) has the body
`/scribe $ARGUMENTS`, so either form the hook receives starts with
`/scribe <arg>`; `parse` accepts `/scribe` and `/scribe:scribe`. The hook
blocks the prompt in every case, so the command file has no effect of its
own.

### Consequences

- `/scribe` works whichever way Claude Code delivers it.
- Cost: unverified live until the operator's check
  ([2_design.md §9](./2_design.md#9-concerns--honest-limitations)).

### Alternative

Ship no command file. Claude Code can reject the command as unknown before the
hook receives it.

## The plugin backend serves `ask` alone until S6

**Code anchors:** `plugin/.orbit-plugin/plugin.yaml` (`timeout_ms`, `permissions.fs`), `plugin/.orbit-plugin/bin/scribe-plugin`

**Superseded by:** [ask, the Orbit task search and the tmux popup are removed](#ask-the-orbit-task-search-and-the-tmux-popup-are-removed) (in full); [The routine tools start no unit after a deadline and audit inside the call](#the-routine-tools-start-no-unit-after-a-deadline-and-audit-inside-the-call) (in part)

> In full (2026-11-24, [ORB-27911]): `scribe.ask` is removed; the backend serves the three routine tools.

### Context

[2_design.md §1](./2_design.md#1-boundary-and-surfaces) asks for
`timeout_ms: 720000`, `fs.read` and `fs.write` on the store root, a
`bin/scribe` launcher and `definitions/` holding the two routines, while
[§10](./2_design.md#10-slice-plan) puts the routines in S6. Orbit 0.44.0 caps
`timeout_ms` at 300000, renders `{{config.<key>}}` from a literal default
(no `~`, no `$HOME`; a relative path joins the plugin root), and refuses a
write root that does not exist.

### Decision

S5 ships `ask` live and the routine tools declared but answering
`not_implemented`, with no `definitions/`. `timeout_ms` is 150000 (30 s of
task reads, 90 s of model, margin). The store is `[plugins.scribe] root`, an
absolute path the operator sets, granted `fs.read` only; `fs.write` is
`{{plugin_state}}`, which always exists. Until `root` is set, `ask` answers
`not_configured` naming the setting. The launcher is `bin/scribe-plugin`, so
the tree never holds a file named like the binary it runs.

### Consequences

- The manifest validates and its goldens pass with the defaults; the store
  is unreadable to the plugin until the operator names it, and a CLI-only
  user is unaffected.
- S6 revisits the timeout (five sessions at 120 s exceed 300000; the job
  takes fewer per call or several calls) and adds the store write grant with
  the routines. Superseded in those parts by
  [the routine tools' deadline](#the-routine-tools-start-no-unit-after-a-deadline-and-audit-inside-the-call).
- Cost: the routine tools answer `not_implemented` until S6, and the plugin
  cannot read the store until the operator sets `root`.

### Alternatives

- **Ship the design's full manifest at S5** (`timeout_ms: 720000`, `fs.write`
  on the store root, `bin/scribe`, `definitions/`). Not possible on Orbit
  0.44.0: it caps `timeout_ms` at 300000, renders no `~` or `$HOME`, and
  refuses a write root that does not exist.

## `ask` reads Orbit tasks through `orbit tool run`

**Code anchors:** `crates/scribe/src/tasks.rs` at `e6e3673cd877` (historical; removed by ORB-27911)

**Superseded by:** [ask, the Orbit task search and the tmux popup are removed](#ask-the-orbit-task-search-and-the-tmux-popup-are-removed)

> In full (2026-11-24, [ORB-27911]): scribe no longer reads Orbit
> tasks: `tasks.rs`, the `Tasks` port and the plugin's
> `orbit_tools` grant are gone.

### Context

Task evidence and the orchestrator lookup need `orbit.search` and
`orbit.task.show` ([§6.2](./2_design.md#62-retrieval-model-free),
[§6.5](./2_design.md#65-lookups-records-by-recency-or-id)). Inside the
plugin those calls must go through Orbit's callback channel, which `orbit
tool run` uses when run from the plugin's environment (`ORBIT_BIN`, the
`ORBIT_PLUGIN_CALLBACK*` variables, descriptor 3). Federated `workspaces`
search is refused inside managed runs.

### Decision

The core defines a `Tasks` port; the CLI's `OrbitTasks` runs `$ORBIT_BIN`
(else `orbit`) `tool run` through the model adapter's supervisor, from a
cleared environment of `PATH`, `HOME`, `LANG` and `ORBIT_*`. It searches the
bound workspace, or the plugin's `task_workspaces`. A failure is logged and
`ask` answers without task evidence.

### Consequences

- One supervisor covers both spawning modules; `tasks.rs` is the second
  module allowed to spawn, and `check-dependency-direction.sh` requires it
  to go through `models::supervise`.
- From a terminal outside an Orbit workspace, `question ask` logs one
  warning and answers from the store alone.
- Cost: `tasks.rs` is a second module allowed to spawn, so the dependency
  check carries an exception for it; and an `ask` outside an Orbit workspace
  has less evidence.

### Alternatives

- **Federated `workspaces` search.** Not available: Orbit refuses it inside
  managed runs, so `ask` searches the bound workspace or `task_workspaces`.
- **A spawner of its own in `tasks.rs`.** Not chosen: one supervisor
  (`models::supervise`) covers both spawning modules.

## The routine tools start no unit after a deadline and audit inside the call

**Recorded:** 2026-11 · [ORB-21795]
**Code anchors:** `crates/scribe-core/src/runtime/mod.rs::RunLimits` (historical; deleted in [ORB-30525]); `crates/scribe-core/src/runtime/audit.rs::AuditGuard` (historical; replaced by `cw_app::AuditLog` in [ORB-28629])

**Superseded by:** [Session passes run as an Orbit job, not an in-process model call](#session-passes-run-as-an-orbit-job-not-an-in-process-model-call) (in part)

> In part (2026-11-24, [ORB-28142]): `scribe.session-pass` is removed, so
> the 50-second start cutoff in the Decision applies to `scribe.session-pass-prepare`, which
> starts no session or window once 50 s have passed since the run's first prepare (or an
> earlier `deadline_epoch_s`); the run's first window always starts. Catalog mode sets no
> automatic 50-second start deadline, so only `deadline_epoch_s` can stop it starting. The
> `not_configured` rule for a missing `transcripts` setting now covers the session-pass,
> catalog-begin and rebuild steps, except for a valid Codex-only configuration — an absolute
> `codex_home` with `transcripts` empty or absent — which runs those steps with no Claude
> transcripts directory ([plugin envelope](./specs/output-contract.md#plugin-envelope)).

> In part (2026-11-28, [ORB-30037]): the same exception covers an Antigravity-only
> configuration — an absolute existing `antigravity_home` that this process can read
> and that is not a symbolic link, with `transcripts` and `codex_home` empty or absent.

> **Updated (2026-11-29, [ORB-30525]):** The session-pass start deadline now lives in
> the workflow cursor's `start_by` field (`crates/scribe-core/src/app/session/pass/run/workflow.rs`);
> the unused `RunLimits` type was deleted.

> **Updated (2026-12-13, [ORB-36443]):** The session jobs' model steps are 360 s around
> 300-second activities and `scribe-session-pass` has `timeout_minutes: 35`; see
> [Session windows get 300-second attempts and one alternate-crew retry](#session-windows-get-300-second-attempts-and-one-alternate-crew-retry).

> **Updated (2026-12-27, [ORB-42250]):** The profile job's model steps are 360 s around
> the 300-second activity too, and `scribe-memory-refresh` has `timeout_minutes: 16`.

### Context

[2_design.md §1](./2_design.md#1-boundary-and-surfaces) sizes the backend at
`timeout_ms: 720000` (five sessions at 120 s, four batches at 120 s) and
puts the routines in `definitions/`. Orbit 0.44.0 caps `timeout_ms` at
300000, lists a plugin's jobs and routines under `spec.definitions` (any
path), seeds every routine disabled, resolves an empty or relative
`{{config.<key>}}` against the install tree and refuses a write grant there,
under its global root, or on a directory that does not exist. `plugin call`
learns which store it serves only from the envelope, after `Command::audit`
has run.

### Decision

- `timeout_ms` is 300000. The tools run the CLI's code under
  `command::RunLimits`: `scribe.session-pass` starts no session after the
  first once 50 s have passed (one session is at most two 121 s asks), and
  `scribe.consistency-scan` no batch after the first once 170 s have (one
  batch is at most 121 s); what is left is `remaining` or `pairs_left` for
  the next run. The CLI keeps five sessions and four batches with no time
  limit. Each job step is 300 s, each routine `timeout_minutes: 6` with
  `overlap: forbid`.
- The routines and jobs are `routines/*.yaml` and `jobs/*.yaml`, listed
  under `spec.definitions`.
- The store root is granted `fs.read` and `fs.write`. Its default is
  `/var/tmp`, a directory every host has, outside any Orbit tree, which
  scribe treats as unset (`not_configured`), so the manifest validates and
  its goldens run before the operator sets it. A new `transcripts` setting
  (absolute; default empty, which is a harmless read of the install tree) is
  granted `fs.read`; `scribe.session-pass` answers `not_configured` without
  it.
- The routine tools are audited by an `AuditGuard` started inside the call,
  on the store the envelope names, under the CLI verbs' command names
  (`session pass`, `consistency scan`), with the same `mark_result` lines.
  `PluginCommand::audit` stays `None`, so `scribe.ask` writes nothing. This
  departs from `STD-02@4 §R24`'s single chokepoint in where the guard
  starts, not in what it records: one `AuditGuard` implementation serves both.

### Consequences

- A busy store catches up over several routine runs; the CLI still does a
  full run by hand.
- A failure counter that reads the audit log (`session pass`) sees the
  plugin's passes and the CLI's alike.
- Until `root` is set, the plugin holds a write grant on `/var/tmp` it never
  uses.
- Cost: a sentinel default the code must recognise, and two places that
  start an audit guard instead of one.

### Alternative

Start all configured units without a deadline, or audit before reading the plugin envelope. The first risks Orbit killing unfinished work; the second cannot select the store to audit.

## Approving needs the older entry active

**Recorded:** 2026-11 · [ORB-21795]
**Code anchors:** `crates/scribe-core/src/app/proposal/rule.rs::settle`

### Context

A proposal stays `open` while Daniel retires, forgets or supersedes one of
its entries by another proposal. Applying it then would overwrite that
newer decision, for example turning a `forgotten` entry back into a
`superseded` one.

### Decision

`#scribe approve <p-id>` is refused `entry_not_active` unless the older entry
is `active`; the proposal stays open, and `#scribe reject` closes it.
`reapply` likewise touches only an older entry that is still `active`.

### Consequences

- An approval never changes an entry Daniel settled another way.
- Cost: a stale open proposal needs an explicit reject to leave
  `proposal list`.

## Forgetting an entry blanks the proposals' copies of it

**Recorded:** 2026-11 · [ORB-21795]
**Code anchors:** `crates/scribe-core/src/app/entry/rule.rs::forget_proposals`

### Context

[§3](./2_design.md#3-storage) says `forgotten` blanks `said` and `content`.
Proposals quote both of their entries and their reasons paraphrase them, so
the words of a forgotten entry would survive in `proposals.json`.

### Decision

`#scribe forget <entry-id>` also blanks the `text` of every proposal quote of
that entry and the `reason` of every proposal whose `older` or `newer` it
is, in the same locked write. The proposals' ids, kinds, states and cites
stay.

### Consequences

- A forgotten entry's words leave the whole store at once.
- Cost: a proposal about a forgotten entry no longer says why it was
  opened, or what the other entry's quote was contrasted with.

### Alternative

Blank only the entry itself. Proposal quotes and reasons would retain its
content.

## `session-start` is read-only except for handoff restoration and seat inheritance

**Recorded:** 2026-11 · [ORB-21795]
**Refined by session refresh and session groups:** Outside the §16.7
continue-handoff path and §17 group seat inheritance across a clear,
`session-start` remains read-only. Restoring a continue handoff writes the
child's `continues` link and inherited switch, and inheriting a group seat
appends the child to the predecessor's open seat; both audit their writes.
**Further refined by ORB-27153 and ORB-27176:** An eligible start whose transcript is not yet written records an audited deferred ancestry check; the first unblocked typed prompt once the transcript is readable (or once the session already has a continuation link or seat) consumes it and performs the same restoration and seat inheritance. Blocked `/scribe` prompts and prompts while the transcript is still missing keep the check pending.
**Refined by ORB-36096:** the same-project reminder shows each choice's title and historical seat role or group, and lists several choices under a header, with an overflow line past six (see Decision).
**Code anchors:** `crates/scribe-core/src/app/hook/session_start.rs`,
`crates/scribe-core/src/app/hook/continuation.rs` (the restoration)

### Context

[§3](./2_design.md#3-storage) has `scribe hook session-start` create
`config.toml` with the defaults on first run. Every command already treats a
missing file as the defaults, and the hook runs before every session.

### Decision

Outside the continue-handoff restoration in [design §16.7](./2_design.md#167-continuing-after-a-clear)
and an inherited open group seat in [design §17](./2_design.md#17-session-groups-and-seats),
`session-start` is read-only unless it must defer an unavailable transcript check. It
replies with a message and additional context:

- The message is the open-proposal count (`scribe: N proposals to review`),
  the stuck-action line for action entries with no pickup after an hour, and
  at most one continuation block. On a start that is not `clear`, that block is
  the same-project reminder: one line for one possible record, or a header with
  one line per choice (six at most, then an overflow line) for several. Each
  choice shows its title, or `(untitled)`, and when a seat chain holds it, its
  historical seat role (else its historical seat name) and group. The label names
  seat-chain membership, not current occupancy: it stays when the candidate was
  replaced on its seat and when its group is closed. Ranking needs the starting
  session to hold a current open seat; that open seat puts same-seat choices
  first, then same-role ones, then the rest by recency.
  In an interactive Claude Code session whose transcript names a cleared
  predecessor, the restoration gives the line instead: an ambiguity note when
  several are named, or a failure note when the restore fails.
- The context is a restored continue handoff's body, any group-seat status,
  then, in an interactive session, the brief for this project with its memory
  page. Seat inheritance and ancestry lookup run only for interactive Claude
  Code starts whose source is `startup`, `clear`, or omitted. With no open
  groups, an unseated session gets no seat context. When open groups exist but
  no predecessor line exists, multiple predecessors exist, or a single
  predecessor holds no open seat, the context recommends `scribe group join`.
  A session replaced on its seat is told it was replaced without a join
  recommendation. A seat-lookup error is reported in `systemMessage`, and
  `additionalContext` also gives the recommendation.

The proposals come from the store: its database, or `proposals.json` before
migration. A read that fails is logged and that part is left out; the rest
still prints. When it restores a continue handoff, it writes the `continues`
link and inherited switch under `Store::write`; when it inherits an open
group seat, it appends the child to the predecessor's seat chain. Both writes
are audited. A missing transcript also writes an audited deferred-check marker, consumed by the first unblocked typed prompt once the transcript is readable (or once the session already has a continuation link or seat).

### Consequences

- Daniel creates `config.toml` when he wants to change a default; nothing
  writes it for him.
- Cost: no file on disk to show the defaults; `scribe tag list` shows them.

## Session links are typed, stored on the child, and usually manual

**Recorded:** 2026-11 · [ORB-23849]
**Refined by session refresh:** A desktop clear names its predecessor in the
new transcript. A continue handoff authorizes the hook to record that link
and carry the recording switch ([design §16.7](./2_design.md#167-continuing-after-a-clear)).

**Code anchors:** `crates/scribe-store/src/contract/session.rs`; `crates/scribe-core/src/app/session/rule/control.rs`; `crates/scribe-core/src/app/session/verb.rs`

### Context

Daniel, 2026-11-10: "we need a way to indicate relationships between
sessions, e.g. I have nested scribed sessions between this session and one
of the branched agent sessions." Every session record stood alone, so an
orchestration session and the side session it started each retold the
shared story. The existing `related` field lists `session:<id>` references
the model extracted, which says what a session mentions, not how sessions
are structured.

### Decision

- A new `links` field, `[{type, session}]` with `type` `spawned_from` or
  `continues`, mirrors Orbit task relations. `related` keeps its type and
  meaning; no free-form `related_to` until a real case needs one.
- A link is stored once, on the child. Children are derived at read time;
  a parent record is never rewritten because a child appeared.
- Links are ordinarily manual: `/scribe on --from <id>` and
  `/scribe link <id> [--type …]`, typed by Daniel in the child. A desktop
  clear is the automatic exception: when its checked transcript ancestry
  names one predecessor, `session-start` considers that predecessor's
  newest active handoff. It records a `continues` link and carries over the
  recording switch only when that newest handoff has mode `continue`. A
  newer active handoff with mode `new` or no mode takes precedence over an
  older active `continue` handoff, leaving the ordinary brief and recording
  switch alone ([design §16.7](./2_design.md#167-continuing-after-a-clear)).
  An explicit `/scribe on` or `/scribe off` typed before a deferred ancestry
  check runs is preserved while the link and seat are inherited.
  It does not pair sessions by checkout or time. For a manual link, an
  unknown target, a self-link, a cycle (through links of either type), a
  second parent and a `link` in an uncataloged session are refused with
  stable codes and change nothing.
- A link typed before the session has a record waits on its switch
  (`pending_links` in `control.json`) and moves onto the record with the
  first pass write. Store format 3 adds `links` and `pending_links`; the
  2-to-3 upgrade gives older documents empty lists in memory.
- A child's pass is given each linked session's latest title and summary as
  data and told to summarize only its own slice.

### Consequences

- Records written before format 3 load unchanged but for an empty `links`,
  and the next write persists format 3; an older build refuses format 3
  instead of dropping links (STD-03 R10).
- A link write rewrites only the child's record, keeping its `updated`, so
  it does not count as a pass for the `Stop` hook's cadence.
- Cost: a fork or side session stands alone unless Daniel links it or it
  qualifies for the continue-handoff exception.
- Cost: `ask` does not follow links yet; a linked record is evidence only
  on its own merits.

## A session record is a rewritable header over an append-only log

**Recorded:** 2026-11-10 · [ORB-23892] · **Daniel's choice**
**Code anchors:** `crates/scribe-store/src/contract/session.rs`; `crates/scribe-core/src/app/session/rule/pass.rs`; `crates/scribe-store/src/codec/mod.rs`

### Context

A session record had four sections under fixed budgets, the whole record
rewritten by every window. Daniel, 2026-11-10: "limiting each session to
2500 is insufficient for long sessions - e.g. after writing first version
of the session using all 2500 characters, the next update must remove a
part of the original. So over multiple re-writes, the beginning session's
context will get lost, defeating the purpose." Raising the budgets only
moves the point where history is cut. Starting a new record each time the
budget fills was ruled out: it pollutes the store with partial records of
one session.

### Decision

One record per session, in two parts
([2_design.md §3](./2_design.md#3-storage),
[§5.5](./2_design.md#55-the-log-segments-and-sealing)):

- A **header** every pass rewrites: the whole session's title, goals, next,
  and a short summary written as a table of contents.
- An append-only **log** in the same file: `## Log`, one segment per
  stretch of the session, each with its number, message range, dates, a
  heading, about 800 characters of text, and its own topics and `related`.
  Only the last segment is open; the others are sealed and never sent back
  to the model to rewrite. The store refuses a write that changes a sealed
  segment.
- `session show` prints the header and the log's table of contents;
  `--log` adds the text. `ask` and `record search` rank segments and cite
  `session:<id>#<n>`.

### Consequences

- A long session keeps its beginning: the cost of length is more segments,
  not lost text. One file still answers "what was this session about".
- Retrieval gets finer: a segment is a unit with its own dates and topics,
  so a hit points at the part of a session that matters.
- Cost: a persisted-shape change (format 4) with an upgrade step, a body
  parser that must keep frontmatter and headings in step, and a model
  prompt that must give segment boundaries the code can check. A segment
  sealed with a poor summary stays poor until `session rebuild`.

## Outcome folds into the log

**Recorded:** 2026-11-10 · [ORB-23892] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-store/src/contract/session.rs::Segment`; `crates/scribe-core/src/app/session/pass/mod.rs`.

### Context

The header could keep `## Outcome`. But an outcome rewritten every pass is
the same 2,500-character budget that lost the start of long sessions, and
"what happened" is exactly what the log records in order.

### Decision

The format-4 header is title (120), summary (1200, a table of contents),
goals (600) and next (1000). There is no outcome section: each segment's
text says what was reached in it. The JSON payload keeps `outcome`, always
`""` for a format-4 record, so no reader breaks. The upgrade step moves an
old record's outcome into segment 1, after its summary.

### Consequences

- The header stays small (under 3,000 characters), so every pass's
  rewrite is cheap and nothing in it needs history.
- Cost: no one field answers "how did it end"; a reader takes the last
  segments or `next`. Scripts that read `.outcome` get `""` and must move
  to `.log`.

## A segment seals when it is full, when the thread changes, or after three windows

**Recorded:** 2026-11-10 · [ORB-23892] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/session/pass/run.rs`; `crates/scribe-core/src/config.rs::Config` (`segment_windows`).

### Context

If the model alone decided when to start a segment, a cheap model could
keep one segment open for a whole session and rewrite it down to 800
characters, which is the loss the log exists to prevent. If scribe alone
decided, by a fixed size, segments would cut threads in the middle.

### Decision

- The model opens a new segment (sealing the open one) when the thread
  changes, by naming the message it starts at.
- scribe enforces the budget: an open segment's text over 900 characters
  is refused with "seal it and start a new segment". After the one model
  retry, a remaining text overrun is cut deterministically and, if no new
  segment follows, sealed at the window's end. Header budget and misplaced
  start repairs follow [§5.5](./2_design.md#55-the-log-segments-and-sealing),
  with a warning per repair; other shape defects still refuse the window.
- scribe seals the open segment itself after `[catalog] segment_windows`
  (3) windows, and at the end of the final pass.
- At most three new segments per window.

### Consequences

- One segment summarizes at most about 120 messages or 45,000 characters,
  bounding what any rewrite can compress away.
- Cost: a long single-topic stretch is split into several segments whose
  headings repeat; a configurable bound is one more setting.

## Store format 4 carries the log, active and author in one step

**Recorded:** 2026-11-10 · [ORB-23892]
**Code anchors:** `crates/scribe-core/src/store/format.rs::UPGRADES` at `3d8aa6abf85e` (historical file-store upgrades; removed in ORB-26657)

### Context

The log, the `active` flag, entry and proposal authors, the catalog marker
and the tags store all change persisted shapes. Each could bump the format
on its own, in the slice that needs it.

### Decision

One bump, format 4, in S8, with one appended upgrade step covering every
new field; the slices after it fill fields that already exist. The step
converts in memory: a session's summary and outcome become sealed segment
1 (`origin: upgrade`), sessions are active, entries are Daniel's (every
entry so far came from a typed `#scribe` line), proposals are the
consistency routine's. A session whose transcript remains can be rebuilt
into real segments with `scribe session rebuild <id>`; one whose
transcript is gone keeps the converted segment.

### Consequences

- One migration for Daniel's store, one refusal point for older builds.
- Cost: S8 is larger than the slices after it, and fields such as
  `cataloged_by` exist (always `null`) before the slice that sets them.

## Sessions carry an active flag, separate from status

**Recorded:** 2026-11-10 · [ORB-23892] · **Daniel's choice**
**Code anchors:** `crates/scribe-core/src/app/session/rule/activity.rs` (from S8)

### Context

Daniel, 2026-11-10: "we should add \"isActive\" field to sessions so that
scribe or based on configurable duration limit can periodically deactivate
stale sessions", and "A feature that no longer exists (if it exists in
session store) should be deactivated." `status` already says whether a
session has ended, which is a different question from whether its content
still describes something current.

### Decision

`active` (default `true`) in a session's frontmatter, beside `status`,
with `keep_active` (an exemption) and `active_change` (`{at, by, route,
reason, cite}` of the last change). An inactive session is hidden, not
removed, like a superseded entry: left out of `session list`, `record
search` and `ask` evidence by default, shown with `--include-inactive`,
`--include-hidden` or `include_hidden`, and always by `session show`.
Every change is audited and reversible with `session activate`.

### Consequences

- Records about removed features stop answering questions without losing
  their history.
- Cost: a second state axis readers must learn (`final` and active, `open`
  and inactive are both possible), and hidden sessions can surprise a
  reader who forgets the flag.

### Alternative

Use session status as the activity signal. Ended and obsolete describe different
properties, so one field cannot represent both.

## Removal of the feature is the main deactivation route; age is a generous backstop

**Recorded:** 2026-11-10 · [ORB-23892] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/session/rule/activity.rs`; `crates/scribe-core/src/consistency.rs` at `4e61ac72b7c9` (historical removal scan)

**Superseded by:** [The consistency scan and Stop call no model](#the-consistency-scan-and-stop-call-no-model)

> In full (2026-11-24, [ORB-27911]): the consistency scan calls no
> model, so no session is deactivated for a removed feature; age is the
> only automatic route.

### Context

Daniel asked for both a configurable age limit and deactivation of
sessions about features that no longer exist. The two pull apart: the goal
is context for features that still exist, and such a session can be old,
so an age rule alone would hide the sessions that explain long-lived
features.

### Decision

- Three audited routes, each with a reason: `removed` (the consistency
  routine, when a later record says the session's feature was removed or
  replaced; model judgement whose quote of the later record is verbatim-
  checked, citing it); `age` (the same routine, model-free, when the last
  message is older than `[sessions] inactive_after_days`, default 120);
  `manual` (`scribe session deactivate <id> --reason …` and `scribe session
  activate <id>`, by an agent or Daniel).
- `keep_active: true`, set with `session activate <id> --pin`, exempts a
  session from both automatic routes.
- Age counts from the last message, not `updated`, because rebuilds,
  links and catalogs rewrite `updated`.
- The routine deactivates directly instead of opening a proposal: the
  change hides, never alters, and is one command to reverse.
- scribe never reads a repository to decide whether a feature exists. That
  check belongs to the agent or routine that calls `deactivate`.

### Consequences

- An old session about a living feature stays active for four months
  without anyone touching it, and indefinitely once pinned.
- Cost: a wrong `removed` judgement hides a useful session until someone
  looks with `--include-inactive`; the age limit still hides an unpinned
  session about a long-lived feature after 120 days.

## Removal evidence is Daniel-authored entries only

**Recorded:** 2026-11-10 · [ORB-24005] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/consistency.rs` at `4e61ac72b7c9` (historical; removed by ORB-27911)

**Superseded by:** [The consistency scan and Stop call no model](#the-consistency-scan-and-stop-call-no-model)

> In full (2026-11-24, [ORB-27911]): the consistency scan calls no
> model, so no session is deactivated for a removed feature; age is the
> only automatic route.

### Context

Security review of the 2026-11-10 shift: the `removed` route paired a
session with any later record — a session header, a segment, or an
entry — and kept a `removed` label whenever the model's quote appeared
verbatim in that record. Session text is model-written: a pass
summarizes a cataloged transcript, so text injected into a transcript
can surface in a segment, and an agent can write `entry add "X was
removed"` directly. Either gives the model a quote it can always
satisfy, and the scan deactivates the related sessions, hiding them
from `ask` (reversible and audited, but silent until looked for).

### Decision

- Only active entries Daniel wrote (`author.kind` is `daniel`) are
  removal evidence. Session headers and segments — open or sealed —
  and agent-written entries never pair and never deactivate.
- Sealed segments stay excluded: sealing proves a segment never
  changed after it was written, not that Daniel wrote it; its words
  are still a model's summary of a transcript.
- `judge_removals` re-checks the cite as defence in depth: a `removed`
  label whose later cite is not an entry id is dropped, so a pair
  built from model-written or agent-written text deactivates nothing
  even if it reaches the judge.

### Consequences

- Injected or agent-supplied words cannot hide a session; only
  Daniel's own marked words can, through the one channel only he uses.
- Cost: a removal Daniel mentions only in conversation (never in a
  `#scribe` entry) no longer deactivates anything; the session waits
  for the age route, a pin, or a manual `session deactivate`.

### Alternative

Accept model-written session text or agent-written entries as removal evidence.
Either can be influenced without a verified user instruction.

## Agents read and write through the CLI, taught by one skill

**Recorded:** 2026-11-10 · [ORB-23892] · **Daniel's choice**
**Code anchors:** `plugin/claude-code/skills/scribe/SKILL.md`; `crates/scribe/src/command/entry/mod.rs`

### Context

Daniel, 2026-11-10: "I don't want to keep having to manually search for
specific session id's to hand to agents; and I am not sure about adding
another set of MCP tools. so I think a single scribe skill that teaches
terminal commands will suffice." Agents "should able to filter sessions by
topics, tags, bm25 search, date range, add/update proposals, tags and
entries directly", with `scribe.ask` kept for intensive and vague
searches. He confirmed the division of work the same day: scribe's own job
is summarizing and cataloging sessions; agents do the direct writes.

### Decision

- The MCP surface stays `scribe.ask` alone. Agents use the CLI: `record
  search` (BM25 without a model), list filters (`--since`, `--until`,
  `--status`, repeated `--topic` and `--related`), unique id prefixes, and
  write verbs for entries, tags and proposals, each audited and recording
  its author ([2_design.md §1.1](./2_design.md#11-the-cli-agent-surface)).
- One `scribe` skill in the Claude Code package teaches the commands and
  when to `ask` instead; a route under the constellation umbrella's
  `.agents/skills/scribe/` serves other providers.
- Names follow STD-01 R1–R2: the search is `record search`, not a bare
  `scribe search`, since one tool must not mix verb-first and noun-first
  orders; backfill candidates are `transcript list`.
- scribe's model work stays the session pass, `ask` and the consistency
  routine; no model writes an entry, tag or proposal for an agent.

### Consequences

- An agent finds a session by topic, date or word without Daniel handing
  it an id, and records what it learns without a new MCP tool.
- The store is on the Mac, so the skill serves Mac sessions; box workers
  still cannot read scribe.
- Cost: the write path is no longer agent-free, which was this plugin's
  distinctive claim ([3_vision.md](./3_vision.md)); the author field and the
  guard on Daniel's entries are what keep his words distinguishable.

### Alternative

Expose separate MCP tools for each read and write. That would enlarge the agent tool surface for operations the CLI already supports.

## Every entry and proposal records its author

**Recorded:** 2026-11-10 · [ORB-23892] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-store/src/contract/record.rs::Author`

### Context

Once agents write, an entry no longer implies "Daniel said this". `ask`
quotes entries as Daniel's words and weights them 1.5×. Scribe cannot
verify who ran a CLI command: any process running as Daniel can.

### Decision

- Every entry and proposal records `author: {kind, name}`. `kind` is
  `daniel` for a typed `#scribe` turn (the hooks write it), `agent` for any
  CLI write verb, and `scribe` for scribe's own routine (proposals only).
- Every CLI write verb requires `--author <name>` (by convention the
  agent's crew or model) and records `kind: agent` whatever the name;
  `kind` means the channel, not a claimed identity, so `--author daniel`
  still writes `kind: agent`.
- An agent entry has no typed line to cite: `said` is `""` and `cite` is
  `null`.
- Existing entries upgrade to `daniel`; existing proposals to `scribe`.

### Consequences

- `ask` can label and weight by channel, and Daniel's words stay marked by
  the one channel only he uses.
- Cost: Daniel at a terminal writing through the CLI is recorded as an
  agent; `--author` is an unchecked label; `cite` can now be `null` in an
  entry's JSON, which readers of agent entries must handle.

### Alternative

Treat every entry as Daniel’s. Agent-written entries would then be attributed
and weighted as his words.

## Agent-created tags live in the store, and config tags win

**Recorded:** 2026-11-10 · [ORB-23892] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-store/src/repository/document.rs::tags` (read) and `crates/scribe-store/src/repository/document.rs::put_tags` (write) over the `agent_tags` table; `crates/scribe-store/src/contract/tag.rs::StoreTag` (the persisted record) and `crates/scribe-store/src/contract/tag.rs::TagTable` (the merged table); `crates/scribe-core/src/store/tags.rs::add_agent_tag` at `f0a69e3dfe09` (historical; the `tags.json` file store, before the move into `scribe.db`)
**Principles:** CP-1 over CP-6: `config.toml` stays Daniel's alone and agent writes stay under the store lock and audit, although one subject's tags now live in two places, which `tag list` shows with a `source` column.

### Context

Agents may now add tags. Tags are defined in `config.toml`, which is
Daniel's and which scribe never rewrites. Writing agent tags into the config
would break that rule, lose Daniel's comments and formatting on a TOML
rewrite, and put agent writes outside the store lock and audit.

### Decision

Agent tags live in `tags.json` in the store (format 4): written under the
lock, audited, redacted, with an author. The tag table is the config's tags
merged with the store's. Config tags win: a store tag may not take a name
or alias a config tag claims (`tag_conflict`), a later config edit that
claims one drops it from the store tag with a warning, and `tag update`
refuses a config tag (`tag_configured`). Daniel promotes a store tag by
adding it to his config.

### Consequences

- `config.toml` stays Daniel's alone, and his edits always prevail.
- Cost: tags live in two places; `tag list` shows a `source` column so a
  reader can tell which.

### Alternative

Write agent tags into `config.toml`. That would rewrite Daniel’s configuration
and its comments outside the store’s lock and audit.

## Entries Daniel wrote are settled only by Daniel

**Recorded:** 2026-11-10 · [ORB-23892] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/proposal/rule.rs::settle`; `crates/scribe-core/src/app/entry/rule.rs`

### Context

Agents may now open, update and settle proposals. Settling a proposal
supersedes or retires an entry; if an agent could do that to an entry
Daniel wrote, an agent could hide his words.

### Decision

- Agents may open a proposal against any entry, update the reason of an
  open proposal an agent opened, and settle a proposal whose older entry
  is agent-authored.
- A proposal whose older entry Daniel wrote is settled only by his
  `#scribe approve|reject`; `proposal settle` refuses it (`daniel_only`).
- Agents may change only the topics and related references of a Daniel
  entry, never its content, and may not retire it. `#scribe forget` stays
  Daniel's alone.
- `ask` never presents an agent entry as Daniel's words and gives it no
  1.5× weight.

### Consequences

- An agent can tidy its own notes without waiting for Daniel, and Daniel's
  words leave answers only by his hand.
- Cost: agent proposals against Daniel's entries wait in the session-start
  count until he settles them; the refusal is an accident guard, not a
  permission (STD-05@1 §R5).

## Humans browse scribe in a tmux popup over fzf

**Recorded:** 2026-11-10 · [ORB-23892] · **Daniel's choice**
**Code anchors:** `crates/scribe/src/popup.rs` at `bdeefc71a4b0` (historical; removed by ORB-27911)

**Superseded by:** [ask, the Orbit task search and the tmux popup are removed](#ask-the-orbit-task-search-and-the-tmux-popup-are-removed)

> In full (2026-11-24, [ORB-27911]): Daniel: "delete tmux:
> codebases/scribe/crates/scribe/src/popup.sh,
> codebases/scribe/crates/scribe/src/popup.rs. this is just bad way to do
> things". `scribe tmux`, its script and `popup.rs` are removed.

### Context

Daniel: "we need a very simple desktop UI or tmux UI for humans. perhaps
tmux will be better - having another desktop app will be cumbersome." A
Rust TUI (ratatui) would add dependencies under `cargo deny` and code to
maintain for what is mostly a list and a preview.

### Decision

A POSIX shell script of about 150 lines over `fzf`, bound to
a tmux key with `display-popup`: sessions, entries, proposals and backfill
candidates in one list, `scribe … show` as the preview, Enter opens the
record in the pager, a key copies the id. No new Rust dependency. It first
shipped as a standalone file, `scribe-tmux`, that nothing installed; it is
now the read-only `scribe tmux` subcommand, the script embedded in the
binary (`include_str!`, run with `sh -c`) so there is nothing to install
and its child commands run the started executable, and its views ask for
`--format table` because `show` through a pipe prints only its list line. A real
TUI is built only if this proves too small.

### Consequences

- Daniel browses in the terminal he already uses, and the script reuses
  the CLI's plain output, so it changes when the CLI does.
- Cost: `fzf` must be installed; the script parses tab-separated columns,
  so a column change in plain output is a change to the script too.
- Deviation from `STD-03@2 §R11` (own process group) and the supervisor
  path of `§R12–R13`: the popup child is interactive. fzf and the pager
  read the tty, which a background process group cannot do (SIGTTIN), and
  a person ends the session, so there is no budget to enforce. `popup.rs`
  runs it in the caller's foreground group, waits for it, and reports its
  exit status (`§R13`'s reaping holds). It is not an untrusted child, so
  it inherits the environment (`STD-05@1 §R10` covers children that are
  not fully trusted); its commands are the started executable's own
  list and show verbs, and it drops `SCRIBE_FORMAT`.

## Backfill is by name: a session Daniel picks

**Recorded:** 2026-11-10 · [ORB-23892] · **Daniel's choice**
**Code anchors:** `crates/scribe/src/command/session/catalog.rs`, `crates/scribe/src/command/transcript.rs` (from S14)

### Context

Daniel: "we need to backfill some of important chat sessions on orbit and
scribe projects. not everything but certain long ones", then "we don't need
to go all the way back to aug. those will just add noise. the primary goal
is to understand the context of existing features, to provide continuity
... month of oct will be a good starting point." `session pass --session`
refuses a session never switched on (`session_not_on`), and the original
design read no other session. Most sessions start from the constellation
root (463 of 947 transcripts on the Mac), so the cwd does not say which
project a session was about.

### Decision

- `scribe session catalog <id>` switches a past session on by name,
  recording `cataloged_by`, runs its passes to the end with no routine
  deadline, and marks it final when its transcript is a day old. It writes
  a session record, labelled as a summary, and no entries.
- `scribe transcript list --since <date>` lists uncataloged transcripts,
  model-free and writing nothing, with project, dates, size and Daniel's
  turn count, at least 20 turns by default. A transcript's project is the
  configured project (`[projects.<slug>] paths`) whose paths it mentions
  most, else its cwd's.
- Daniel picks and runs `catalog` by hand, a few at a time; scribe never
  scans or catalogs on its own. A session only about a removed feature is
  skipped, or deactivated if cataloged; the few that matter most are also
  distilled into discussions (S7).

### Consequences

- October's long orbit, scribe and constellation-site sessions can give
  agents the context of existing features without cataloging everything.
- Path counting keeps scribe generic: it knows no project names, only the
  paths Daniel configures.
- Cost: the attribution is a heuristic that a session touching many repos
  can fool; each catalog is a full model run over a long transcript.

### Alternative

Automatically backfill every old session. Daniel explicitly wanted a selected set because older, unrelated sessions add noise.

## Audit lines name the agent and the resolved target; rebuilds persist their author

**Recorded:** 2026-11-10 · **Implementation decision** (ORB-24003, against
STD-05@1 §R2)
**Code anchors:** the then-current SQLite audit format (retired by ORB-28629), `crates/scribe-store/src/contract/session.rs` (`rebuilt_by`)

A `session rebuild` replaces a record's header and log, so its audit line,
which named only `session:<id>`, could not say who replaced them. A refused
write named neither its record nor its `--author`, so a `daniel_only`
refusal was not attributable. Store format 6 adds the nullable `rebuilt_by`
header field, `{kind, name}`: the rebuild that writes the record sets it, a
pass carries it forward, and the upgrade step writes `null`. Audit format 2
adds `author`, the `--author` name of a command that takes one, on success
and on refusal. It has its own field because STD-05 R2 keeps a self-reported
identity apart from the arguments, which the line still never carries.
The target of an entry, proposal or session write is resolved before the
command runs, so a refusal names the id it aimed at. An id that does not
resolve leaves `target` `null` rather than echoing what was typed. A format-1
line still reads, with no author.

The author stays a self-report. The audit line is an accident guard, not an
OS security boundary (STD-05@1 §R5, as the S12 decision records). `session
show` prints `rebuilt_by` only in `--json`.

Alternatives:

- **Leave the line naming only `session:<id>`.** Rejected: a rebuild's author
  and a refusal's target could not be told apart afterwards.
- **Echo the typed id when it does not resolve.** Rejected: `target` is `null`
  instead, so a line never records what the caller typed.

Cost: the author is a name the caller claims, so the line attributes by name,
not by identity; and readers carry both audit formats, because a format-1 line
has no author.

## S12 writes format 5 and preserves write provenance

**Recorded:** 2026-11-10 · **Implementation decision**
**Standing rule:** a shipped store format is never changed in place; a new shape appends a step and old records stay readable (STD-02@4 §R16, STD-03@2 §R23). The step machinery of that day was removed with the file store ([The file store's archives move into scribe.db once](#the-file-stores-archives-move-into-scribedb-once)).

The S12 sketch called the new tag document and agent entry shape format 4.
The shipped format-4 reader requires an entry cite and has no `agent`
content provenance variant. The workspace guide, STD-02@4 §R16 and
STD-03@2 §R23 require a new version rather than changing a shipped format
in place. S12 appends step 4→5, keeping prior steps unchanged. Old entries
and proposals remain readable without writes or locks; the next write
uses format 5. The step adds nullable `retirement_reason` to entries and
`updated_by` to proposals. The optional tags document carries creator and
last updater. These additive fields retain required reasons and writers
without destroying the original author. Input descriptions and reasons
are bounded at 300 characters before credential redaction.

Agent notes have `said: ""`, `content_from: {kind: agent}`, `cite: null`;
Daniel entries retain typed provenance. The decoder rejects inconsistent
author/provenance combinations. CLI writers construct agent authors even
when the supplied name is `daniel`. This is an accident guard, not an OS
security boundary (STD-05@1 §R5).

Prompt labels alone cannot guarantee attribution. When an ask request
contains agent evidence, the checked response renders the verified quotes
with each evidence source label, replaces model-written claim attribution,
and uses a fixed conflict notice with the checked cites. This gives up
some synthesized prose in mixed-source answers to enforce that an agent's
words never become Daniel's. Agent evidence has base weight 1.0×;
the ordinary named-tag boost is independent of author.

Alternatives:

- **Reuse format 4 and add the agent shape to it.** Rejected: the shipped
  format-4 reader requires an entry cite and has no `agent` provenance variant,
  and the rules above forbid changing a shipped format in place.
- **Rely on prompt labels to keep attribution.** Rejected: labels alone cannot
  guarantee it.

Cost: mixed-source `ask` answers lose some synthesized prose, and the
sketch's format numbering no longer matches the shipped steps.

## Agent writes use their own name and edit only their own work

**Recorded:** 2026-11-10 · [ORB-24002] · **Overridable by Daniel**
**Superseded by:** [Daniel writes only through his typed prompt; agent names are attribution](#daniel-writes-only-through-his-typed-prompt-agent-names-are-attribution) (in part, 2026-11-15): the `session catalog` Daniel
channel and the between-agents ownership rule (`not_author`, the
self-settle guard) are gone. The reserved names, `entry_not_active`, the
Daniel-entry rules and the settle `--reason` rule still hold.
**Code anchors:** `crates/scribe-core/src/app/tag/rule.rs::check_agent_author`; `crates/scribe-core/src/app/entry/verb.rs`

### Context

"Every entry and proposal records its author" recorded `kind: agent`
whatever `--author` name a CLI write passed, so `entry add --author
daniel` mixed with Daniel's entries under `entry list --author daniel`,
and `session catalog --author daniel` from any agent's shell produced a
`cataloged_by` identical to Daniel's popup catalog. The agent write verbs
also let any agent rewrite another agent's note, update a retired note,
replace the reason on a proposal Daniel or the consistency routine
opened while settling it, and settle its own proposal — looser than the
skill's "an open proposal you opened" and than "agents never change,
retire or settle against Daniel's entries" (STD-05@1 §R1, §R2, §R5).

### Decision

- `daniel`, `scribe` and `consistency` are reserved author names. Every
  agent-channel write (entry, tag and proposal writes, `session
  activate|deactivate`, `session rebuild`, `session catalog`) using one
  is refused `reserved_author`; reads still accept them as filters.
- *(Superseded: no CLI path records Daniel; he types `/scribe catalog
  <id>`.)* `session catalog` keeps a Daniel channel: `--author daniel` records
  `cataloged_by: {kind: daniel}` only when stdin is a terminal — Daniel
  typing or pasting the tmux popup's command in a shell — and is refused
  through a pipe. An agent catalogs under its own name, recorded
  `{kind: agent}`, so the two are distinguishable in the record and the
  switch.
- *(Superseded: names are attribution only; `not_author` and the
  self-settle guard are removed. `entry_not_active` stays.)* Between
  agents, an agent edits only its own work. `entry update` and
  `entry retire` of an agent entry and `proposal update` require the
  record's author name (`not_author`); a non-active agent entry refuses
  updates (`entry_not_active`). `proposal settle` is the mirror image:
  the proposal's author cannot settle it (`not_author`), so a second
  agent settles a proposal about an agent entry. Daniel entries keep the
  metadata-only rule for every agent, and store tags stay shared
  vocabulary any agent may update, recorded in `updated_by`.
- Settling with `--reason` replaces the proposal's reason, so it is
  allowed only on an agent-opened proposal. On a proposal Daniel or
  scribe opened, a changed reason is refused `proposal_not_agent`;
  settling without `--reason` keeps the original reason, with the settler
  recorded in `settled_author`.

### Consequences

- Daniel's words and catalogs are marked by channels an agent cannot
  claim from its usual pipe, and one agent cannot silently rewrite
  another's note, a routine proposal's reason, or its own proposal's
  verdict.
- Cost: `--author` is still an unchecked label — a process running as
  Daniel can choose another agent's name or edit the store directly, and
  a script Daniel runs non-interactively cannot catalog as `daniel`
  (it can under an agent name). These refusals are accident guards, not
  permissions (STD-05@1 §R5). Cross-agent tidying of a note now goes
  through its author or a new note.

## Daniel writes only through his typed prompt; agent names are attribution

**Recorded:** 2026-11-15 · [ORB-24030] · **Daniel's decision**
**Supersedes:** the `session catalog` Daniel channel and the between-agents
rule of "Agent writes use their own name and edit only their own work"
**Code anchors:** `crates/scribe-core/src/app/hook/scribe_command.rs::run_catalog`; `crates/scribe-core/src/app/entry/verb.rs`; `crates/scribe/src/command/session/catalog.rs`

### Context

After ORB-24002, `--author` is still a name the caller claims. Any process
can pass `--author opus` and edit an opus note. `script -q /dev/null scribe
session catalog <id> --author daniel` gets past the terminal check with a
fake pty. Agents and Daniel run as the same Unix user, so a terminal is no
proof that Daniel is the one writing (STD-05@1 §R5).

### Decision

Daniel chose on 2026-11-15, between the candidate shapes in ORB-24030:

- **Daniel's writes go only through a channel agents cannot drive: the
  `#scribe` and `/scribe` lines in his typed prompt, read by the hook.**
  Cataloging a past session by name becomes the prompt command `/scribe
  catalog <id>`. The CLI refuses `--author daniel` on every write,
  including `session catalog`, whether or not stdin is a terminal. No CLI
  path records `{kind: daniel}`. Rejected alternatives: a secret that agent
  sandboxes cannot read (interactive sessions on the Mac run outside the
  sandbox as Daniel) and an OS confirmation prompt (a dialog on every
  catalog).
- **Between agents, author names are attribution only.** scribe records the
  name an agent gives, but no longer enforces ownership between agents.
  This removes `not_author` on `entry update|retire` and `proposal update`,
  and the self-settle guard. Per-crew credentials from Orbit were rejected
  as more work than this is worth. Daniel's entries keep the metadata-only
  rule for every agent, and the reserved names (`daniel`, `scribe`,
  `consistency`) are still refused.

### Consequences

- Only Daniel's typed prompt can create a Daniel-attributed record. A faked
  pty or a claimed name no longer reaches it.
- Any agent may tidy another agent's note or settle any agent proposal. The
  record keeps who wrote and who changed it (`updated_by`,
  `settled_author`), and the design no longer claims that one agent's work
  is protected from another.
- Cost: no agent can be stopped from editing another agent's note, and a
  script that matched `not_author` now sees the write succeed.
- Cost: cataloging a past session by name takes a typed prompt line, not a
  terminal command, so only Daniel can start it.

### As built

- `/scribe catalog <id>` (an id or a unique prefix; also `$scribe catalog
  <id>` in Codex) makes `session catalog`'s checks and writes its switch
  with `cataloged_by: {kind: daniel}`, but runs no window in the hook: a
  catalog is many model calls. `session pass` now runs any switch with
  `cataloged_by` as a catalog (`origin: catalog`, attribution kept, final
  and off once the transcript is a day old), so the next pass finishes it;
  `session catalog <id> --author <name>` resumes it now, keeping Daniel's
  attribution. The tmux popup's Enter on a backfill candidate leaves
  `/scribe catalog <id>` in the paste buffer.
- The `not_author` code is gone from the CLI's codes; scripts matching it
  see the write succeed instead.
- Outside this repository, the interim limits that wait on ORB-24030 are
  to be removed by a constellation change: the "Until ORB-24030 lands"
  sentence in the constellation `AGENTS.md` (scribe paragraph), the same
  sentence and the "once ORB-24030 lands" clause in
  `.claude/skills/orchestration-session/SKILL.md`, and the learnings entry
  "Scribe's `--author` is a claim, not an identity" in
  `.claude/skills/orchestration-session/references/learnings.md`.

## Codex defaults to Luna and shares the domain

**Superseded by:** [Scribe prepares and verifies model work that Orbit runs](#scribe-prepares-and-verifies-model-work-that-orbit-runs) (model routing)

**Code anchors:** `crates/scribe-core/src/providers/cli/codex.rs`, `crates/scribe-core/src/providers/models.rs`

Daniel requested complete Codex capture/catalog support, Luna as its default
scribe, a generic distributable skill and an initializer. Keep the existing
Claude contract and Models port. A provider-tagged control upgrade is preferable
to guessing provenance or transport from model names. Codex defaults to the
configured Luna id `gpt-6-luna`; explicit provider/model overrides are honored,
with no silent Claude fallback. Global jobs preserve their existing model table
unless the caller explicitly selects Codex.

Host transcript content provenance, not an invoked skill or a hook's own claim,
is required for human writes (STD-05 §R1). Metadata absence refuses recording;
unknown transcript versions never block ordinary coding. Checks remain accident
guards against confused same-user processes (STD-05 §R5), and do not replace the
pending host-controlled author identity design or relax agent author limits.
Current-turn bootstrap avoids replaying historical settlement commands. Effects
precede the cursor and existing idempotent actions make crash replay safe.

Codex exec uses the existing bounded process-group supervisor (STD-03 §R11–R15).
Private isolated cwd/schema/instructions and disabled hooks/plugins/tool features
prevent recursive writes; an installed-CLI synthetic local provider probe
confirmed no tools were advertised. Optional session fields are made required
and nullable on the Codex strict wire, without changing the Claude schema.

The generic skill is a first-class source and embedded binary asset. `scribe init`
provides useful offline distribution after a binary install; project hooks use
the resolved absolute binary. A local Codex marketplace is an alternate install,
not a public release. Digest-owned receipts and conflict refusal preserve edits;
trust remains Codex's digest-bound host action (STD-05 §R21).

Alternatives:

- **Guess the provider or transport from model names.** Rejected: a
  provider-tagged control upgrade is preferable.
- **Fall back to Claude when Codex is unavailable.** Rejected: explicit
  provider and model overrides are honored, with no silent Claude fallback.

Cost: a Codex transcript with no host provenance metadata refuses recording,
so a Codex session whose metadata is absent records nothing as Daniel; and the
checks stay accident guards against confused same-user processes, not an
identity (STD-05 §R5).

## Narrow provider startup writes use a generated Orbit variant

**Code anchors:** `plugin/orbit-codex/.orbit-plugin/plugin.yaml` (generated), `scripts/sync-orbit-package.py`

An actual sandboxed Luna pass exposed two startup writes outside Codex's
ephemeral log/sqlite directories: its `tmp` subtree and existing
`installation_id`. A read-only Codex home was insufficient before inference.
A native sandbox probe succeeded with only those two writes; sibling auth and
configuration files remained unwritable. Do not copy authentication or grant
the whole provider home write access (STD-05 §R1, §R4).

Orbit's generic `fs.write_files` capability expresses the installation file
without granting its parent. Directory `fs.write` keeps its existing semantics.
The Codex-enabled package therefore requires three explicit provider paths and
the `codex` executable. It is generated from the canonical Orbit package, with
byte/mode parity checked in `ci-fast`, retaining the same tools, schemas, jobs
and disabled schedules except for the required configuration and narrow grants.
The default package stays usable without Codex or extra filesystem permissions.
This avoids conditional template syntax, broad fallback paths and manually
maintained provider manifests. The runtime smoke must exercise the actual
Orbit sandbox with synthetic transcript/store data; direct Luna success alone
does not establish plugin compatibility.

Codex can report nonterminal `error` notifications and completed error items
while retrying WebSockets or falling back to HTTPS, then return a valid model
answer and complete successfully. An actual sandboxed session pass exposed
this sequence. Recognize those typed diagnostic events with string messages;
do not classify success by matching English retry text. Accept only after
exit zero, exactly one schema-valid answer and a completed turn, with no later
events. Failed turns, tool activity, unknown events and malformed diagnostics
still refuse. The [Codex JSONL contract](https://learn.chatgpt.com/docs/non-interactive-mode#make-output-machine-readable)
documents `error` separately from `turn.failed`; the native runtime probe
establishes the observed recovery behavior.

Alternatives:

- **Mount the whole provider home writable.** Rejected: that grants write
  access to sibling auth and configuration files (STD-05 §R1, §R4).
- **Copy authentication into the sandbox.** Rejected for the same reason.
- **Conditional template syntax, or a hand-maintained provider manifest.**
  Rejected: the variant is generated from the canonical package instead.

Cost: a second plugin tree, `plugin/orbit-codex/.orbit-plugin`, must stay
byte- and mode-identical to its generator's output (checked in `ci-fast`), and
installing it needs three explicit provider paths and the `codex` executable.

## The skill briefs the last session and suggests store upkeep

**Code anchors:** `skills/scribe/SKILL.md` (and its packaged copies)

Daniel, 2026-11-15: "When starting a new session on a project, the agent
should look up most recent scribe session note on that project. If there are
any pending, unresolved, or parked items from last session, they should brief
the user. in fact, they should just brief the user on the last session. The
agent should proactively suggest potential entries, new tags for better
cataloging, and deactivate stale sessions."

- The skill, not a `SessionStart` hook, carries the brief. The project's own
  last session is the one that matters, the agent can label the summary as
  of its writing and check an item before acting on it, and the umbrella's
  global-last-session hook was removed the day before for being stale and
  not project-specific.
- Entries stay the human's typed `#scribe` lines; the agent offers the line
  to type. Tags are created under the agent's own name once the human
  agrees.
- Deactivation is the one write outside `add`, and only on the human's
  explicit yes for that session. `session deactivate` refuses reserved
  names, so the human cannot run it as themselves; the agent runs it under
  its own name and names the approval in the reason. Age alone is not
  staleness (§5.7): the agent proposes only a session whose feature was
  removed, replaced or superseded, checked against the repository or task
  state.

Alternatives:

- **A `SessionStart` hook carries the brief.** Rejected: the project's own
  last session is the one that matters, and the umbrella's global
  last-session hook was removed the day before for being stale and not
  project-specific.
- **The agent writes the entries it suggests.** Rejected: entries stay the
  human's typed `#scribe` lines.

Cost: the brief depends on an agent following the skill, since no hook
enforces it; a summary can be stale, so the agent labels it as of its writing
and checks an item before acting on it. Every entry line and every
deactivation waits for the human's explicit yes.

## A typed line is global only when it opens with #scribe/global

**Recorded:** 2026-11-15 · [ORB-25080]
**Code anchors:** `crates/scribe-tools/src/marker.rs::GLOBAL_OPENER`; `crates/scribe-tools/src/marker.rs::parse`

### Context

Every entry has a `project`, a repository slug or `global`, and
`scribe entry list --project global` already filters on it. The design
said `global` applies when Daniel says so, but a typed `#scribe` line
always stored the cwd's project. The only way to write `project: global`
was `scribe entry add --project global`, which records an agent author,
not Daniel's own words.

### Decision

The global marker is the opener `#scribe/global` in place of `#scribe`.
The rest of the line is unchanged, so it works on all three capture forms
(`#scribe/global <tag>: <content>`, `#scribe/global add <content> to <tag>`,
`#scribe/global add this to <tag>`). The entry is stored with
`project: global` and `author.kind: daniel`. A line that still opens with
`#scribe` keeps the cwd's project.

The opener is a different token from a topic hashtag and from a tag word.
`#global` at the end of a line stays a topic (`global` is ordinary
kebab-case, and the topic scan would have consumed a `#global` marker).
A tag or alias named `global` stays addressable as `#scribe global: …` or
`#scribe add … to global`. A trailing word inside the content would have
been ambiguous, so the marker is only the first word.

`#scribe/` followed by anything other than `global` is refused, and so is
`#scribe/global` on a line that does not record an entry (`approve`,
`reject`, `retire`, `forget`, `distill`): nothing is written and nothing
is settled. The refusal's forms text includes `#scribe/global`.

### Consequences

- Daniel can mark one line in a prompt as global and leave the next line
  on the cwd's project. Moving an existing entry between projects is
  unchanged and still out of scope.
- Cost: a line that used to be ignored because it began `#scribe/<word>`
  is now an instruction and is refused. `#scribe/global` is reserved, so
  it cannot be the start of content.

## Action tags are marked in config, and three ship

**Recorded:** 2026-11-15 · [ORB-25112] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-store/src/contract/tag.rs` (`SHIPPED_ACTION_TAGS`, `ActionTag`), `crates/scribe-core/src/config/tag.rs` (`RawTag`)

**Superseded by:** [`task` and `friction` no longer ship as action tags](#task-and-friction-no-longer-ship-as-action-tags) (in part, the shipped set); [Config tags merge with the shipped set](#config-tags-merge-with-the-shipped-set) (in part, config tags that claim a shipped name)

> In part (2026-11-20, [ORB-25977]): the shipped set. `task`
> and `friction` no longer ship; `standard`, `remind` and `idea` do. The
> mechanism (config marks `action = true`, the switches, the window, the
> consequences for entries) stands as written; the sentences below that name
> `task` and `friction` as shipped describe the original choice.
>
> In part (2026-11-21, [ORB-26405]): "unless it claims their
> names". A config tag of the same name still overrides only the fields it
> sets. A different config entry that claims a shipped name or alias does not
> make the file `config_invalid`: Daniel's config wins, the shipped tag loses
> only that word, and `tag list` warns.

### Context

Daniel wants `#scribe standard:`, `#scribe task:` and `#scribe friction:`
to capture work for consumers outside scribe (a standards intake, Orbit
task and friction intakes), and agents to write such entries themselves,
while decisions and preferences stay Daniel's memory. A new kind of work item
should not need a code change.

### Decision

A tag is an action tag when config says `action = true`; `require_quote`
and `ask_first` refine it and are refused on any other tag. `standard`
(`require_quote`), `task` and `friction` ship with no aliases and survive a
config that declares its own `[tags]`, unless it claims their names; a
config tag of the same name starts from the shipped settings, so
`[tags.task] ask_first = true` changes only the switch. An action entry is
an ordinary entry under its tag: same id scheme, same settling verbs. What
is added around it (window, quote, pickups) is null or absent for memory
tags. `ask` and the session brief leave action entries out unless asked
for them.

### Consequences

- `tag list`, the unknown-tag refusal and config without tags now name
  five tags, not two; a store that already has a `task` directory under a
  memory tag of that name keeps it only if config declares it.
- Cost: three tags exist in every store whether or not a consumer reads
  them; an entry nobody picks up shows in the stuck line instead of
  disappearing.

### Alternative

Hard-code every action tag and its behavior. Adding a new kind of work would then require a code change.

## An action entry's window is capped at 40 turns and 12,000 characters

**Recorded:** 2026-11-15 · [ORB-25112]
**Code anchors:** `crates/scribe-core/src/capture.rs` at `4e61ac72b7c9` (historical; action-window capture was removed by ORB-27911)

**Superseded by:** [The consistency scan and Stop call no model](#the-consistency-scan-and-stop-call-no-model) (in part)

> In part (2026-11-24, [ORB-27911]): a `#scribe` marker no
> longer writes an entry, so no new entry gets a window, and
> `action_window` is removed; stored windows stay readable.

The window keeps the turns since the previous `#scribe` line, so a
consumer sees the discussion that produced the entry without a model call.
A long session between two `#scribe` lines could be megabytes; the cap
keeps an entry file readable and a `--window` listing bounded. 40 turns
and 12,000 characters (with any single turn cut to 4,000) hold a typical
correction thread and match the order of the catalog window
(`window_chars = 15000`). Oldest turns go first, because the turns nearest
the line explain it; the prompt itself is always kept, and `truncated` and
`omitted` say what was dropped.

Alternative: no cap. Rejected: a long session between two `#scribe` lines
could be megabytes.

Cost: a correction whose context began more than 40 turns back loses its
start; the consumer can still read the session transcript through the
`session:<id>` cite.

## Agent entries have a five-minute cancel window

**Recorded:** 2026-11-15 · [ORB-25112] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/entry/rule.rs` (`CANCEL_WINDOW`), `crates/scribe-store/src/repository/pickup.rs`

Agents write action entries unasked and announce them in one line; the
human cancels with `#scribe retire <id>`. That only works if no consumer
has acted before the human reads the line. For five minutes after an agent wrote
it, the read surface reports the entry as inside its cancel window and
`entry pickup` refuses it; the human's own entries have none. Five minutes
covers reading the reply and typing the retire line in the same session;
longer would delay every intake run.

Alternatives: no cancel window (a consumer could act before the human reads
the line), or one longer than five minutes (it would delay every intake run).

Cost: an intake polling more often sees fresh agent entries it must skip and
revisit.

## Pickups live in their own document

**Recorded:** 2026-11-15 · [ORB-25112]
**Code anchors:** `crates/scribe-store/src/repository/pickup.rs`; `crates/scribe-store/src/codec/mod.rs::PickupsDocument`

A consumer must record that it took an entry, and later that the human
rejected its result, without rewriting the entry (entries are the human's
words or an agent's attributed note, and their files are never rewritten
by a third party). `pickups.json` holds `{entry, author, at, result,
rejected}` notes, written by `entry pickup` under the lock and audited;
the same note twice changes nothing. The stuck count, `tag list`'s rejected
count and each entry's `action.pickups` are derived from it.

Alternative: record the pickup on the entry itself. Rejected: entry files are
never rewritten by a third party.

Cost: a second document to keep consistent; a pickup naming an entry that is
later forgotten stays as a dangling note.

## An action entry is stuck after one hour without a pickup

**Recorded:** 2026-11-15 · [ORB-25112] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/entry/rule.rs` (`STUCK_AFTER`), `crates/scribe-core/src/app/hook/session_start.rs`

The `SessionStart` hook prints one line counting active action entries
older than one hour with no pickup, per tag, and nothing otherwise. An
intake that runs at least hourly has picked up anything older, so the
line means a consumer is down or the entry is under a tag nobody reads.
Cost: with no intake running at all, every session start repeats the
line until the entries are picked up or retired.

### Alternative

Use a shorter threshold. It would flag work before an hourly intake has had a
chance to pick it up.

## The quote check runs in the CLI against this host's transcript

**Recorded:** 2026-11-15 · [ORB-25112]
**Code anchors:** `crates/scribe-core/src/app/entry/verify.rs` (quote verification), `crates/scribe-core/src/app/entry/rule.rs` (`quote_found`)

A `standard` entry changes rules for every agent, so an agent may write
one only from the human's own correction: `--quote` must be a verbatim
span of one of the human's typed turns in the session named by `--related
session:<id>`. The transcript lives on the host the session ran on, and
reading it is I/O, so the CLI locates it as the hooks do (with the same
provenance checks) and refuses `quote_not_found` when the words are not
there; the store only enforces that a `require_quote` entry has one.

Alternative: the store verifies the quote. Rejected: reading the transcript is
I/O, which the store does not do.

Cost: an agent on another host than its session's transcript cannot write a
`standard` entry; it files a friction instead.

## The owner host reads action entries over SSH

**Recorded:** 2026-11-15 · [ORB-25112] · **Overridable by Daniel**
**Code anchors:** `crates/scribe/src/command/entry/list.rs` (`list --after --window`), `crates/scribe/src/command/entry/pickup.rs` (`pickup`)

### Context

Entries are captured where Daniel types, mostly the Mac. Their consumers
(the standards, task and friction intakes) run on the owner host,
dk-server-2. The store is one host, one store: nothing in scribe
replicates or merges stores, and a second writer elsewhere would break the
lock and the id scheme.

### Decision

The owner runs the read surface on the Mac over SSH, with no copy:
`ssh <mac> scribe entry list --tag <tag> --after <cursor> --window --json`
for new entries (the cursor is the newest `created` it has seen), and
`ssh <mac> scribe entry pickup <id> --author <intake> [--result <ref>]
[--rejected]` to note what it did. Both are ordinary CLI calls; `entry list`
is read-only and only `entry pickup` is audited on the Mac, and the store
stays single-writer on its own host. scribe adds no
network code and never calls Orbit.

### Consequences

- Precondition, unverified when this was recorded: a non-interactive SSH
  login from dk-server-2 to the Mac with `scribe` on its `PATH`. The
  documented route today is the reverse (Mac to the box). Until it exists,
  the intake cannot read Mac entries; the stuck line on the Mac makes that
  visible.
- An entry captured on dk-server-1 or dk-server-2 is read the same way
  from that host's store.
- Cost: the intake depends on the Mac being awake and reachable; entries
  wait, and are counted as stuck, while it is not.

### Alternative

Replicate the store to the owner host and write there. Independent writers would not share the store lock or id allocation.

## Session passes propose unmarked statements; Daniel alone creates their entries

**Recorded:** 2026-11-15 · ORB-25163 · background-agents candidate use 6
**Code anchors:** `crates/scribe-core/src/app/session/pass/mod.rs::open_pass_candidates`; `crates/scribe-store/src/contract/proposal.rs::EntryCandidate`; `plugin/claude-code/skills/scribe/SKILL.md`

Daniel approved the background-agent uses on 2026-11-15. The opted-in pass
already reads these turns, so it returns up to three candidate preferences
or decisions beside each window's record, sharing three slots across the
session's invocation. Twenty open candidates bound the store-wide queue.
The added output is at most 1,680 value characters per window plus JSON
syntax (three quotes of 400, message ids of 128 and tags of 32), without an
extra model call. Relevant duplicate context adds at most 6,000 value
characters of input. These bounds implement STD-08 §R1 and §R3; full details
are in design §5.3.

The pass checks an exact span from the named user's own current-window turn
and derives its provenance from the original transcript. Pasted and quoted
material, assistant words, marked instructions and action tags are excluded.
Model judgement handles semantic novelty; deterministic normalized and
lexical checks under the store lock suppress existing and rejected statements.
This may conservatively drop closely related new wording. A candidate whose
quote would be redacted is omitted to retain exact quotation on approval.

Store format 9 adds a nullable candidate payload and a new proposal kind,
with an append-only 8→9 upgrade. Existing proposal fields keep their types;
for this new kind, `older` is the reserved eventual entry id. Reserving it
without a file preserves both the machine contract and idempotent approval
recovery. Typed and agent entry allocators count every reservation.
The approved proposal is the durable decision before writing its entry,
matching consistency approvals' recovery journal (STD-03 §R8). A replay or
consistency scan completes the exact reserved entry once, preserving any
later retirement or forgetting. The original turn is the entry's cite;
`settled_by` remains the separate approving turn. Rejection keeps its payload
for suppression and creates nothing. Agent proposal mutation refuses this kind.

This refines the earlier skill decision to offer ready-to-type memory lines:
in an on session, the skill stops doing that and briefs open proposals instead.
Off or unknown sessions keep the manual suggestion flow. Action tags remain
agent-written under their existing rules. Rebuilds create no proposals.

Alternatives:

- **The pass writes the entry itself.** Not chosen: Daniel alone creates these
  entries, by approving the proposal.
- **The skill keeps offering ready-to-type lines in an on session.** Replaced:
  it briefs the open proposals instead.

Cost: the lexical duplicate check may conservatively drop closely related new
wording, and a candidate whose quote would be redacted is omitted so that
approval keeps an exact quotation.

## Findings are scribe entries with no worker

**Recorded:** 2026-11-16 · ORB-25177 · background-agents candidate use 9
**Code anchors:** `crates/scribe-store/src/contract/tag.rs`; `crates/scribe-store/src/contract/entry.rs`; `crates/scribe-core/src/app/entry/verb.rs`; `plugin/claude-code/skills/scribe/SKILL.md`

Daniel (2026-11-16) asked scribe to catalogue what agents state across
sessions instead of letting it be forgotten or re-derived, and approved a
`finding` tag ("have the doc session add the finding tag"). Pending work,
check-backs and future considerations already had homes as the action
tags `task`, `remind` and `idea`; findings were the gap. scribe does not
become a second task tracker: a finding has no consumer, no transcript
window and no pickup, and neither the session-start line nor the session
brief ever lists findings, so neither grows with history.

A finding is an agent's measured or verified result with a pointer to
its evidence and the date it was true. `entry add --tag finding` refuses
an entry with no evidence pointer (`evidence_required`) and refuses the
fourth finding of a writing session (`finding_cap`, cap 3), both under
the store lock; a write that names no session counts under its author
and the write's day. `ask` and `record search` return a finding as that
agent's claim as of its date, with its pointer, never as Daniel's words.
Store format 10 adds `evidence`/`as_of` to entries (`null` on upgrade)
and `role`/`evidence` to a candidate proposal, with an append-only 9→10
upgrade.

The session pass is the safety net for what agents did not record: it
also reads an assistant turn's own recap and may propose, under the same
3-per-pass and 20-open caps, a measured result as a `finding` candidate
or something not done or not verified under `task`, `remind` or `idea`.
Daniel's typed `#scribe approve <p-id>` on such a candidate writes
exactly one agent-authored entry quoting and citing the assistant turn —
never one attributed to him — and `#scribe reject` closes it for good.
The added output per window stays bounded (design §5.3: at most 3,216
value characters including an optional 512-character evidence pointer,
STD-08 §R1, §R3), and no candidate is ever opened from a tool payload.

Alternatives:

- **An action tag with a consumer, transcript window and pickup.** Not
  chosen: scribe does not become a second task tracker, and `task`, `remind`
  and `idea` already hold pending work.
- **List findings in the session-start line and the brief.** Not chosen: the
  two would grow with history.

Cost: a writing session records at most three findings (`finding_cap`), and
one with no evidence pointer records none (`evidence_required`), so a session
that measured more must choose.

## `task` and `friction` no longer ship as action tags

**Recorded:** 2026-11-20 · [ORB-25977] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-store/src/contract/tag.rs` (shipped tags)

### Context

The decision "Action tags are marked in config, and three ship"
([ORB-25112]) shipped five action tags, among them `task` and `friction`,
so that an intake outside scribe could turn an entry into an Orbit task or
friction record. Daniel (to 0-aide, 2026-11-20T06:12Z): "we don't really
need friction and tasks - they can be created via orbit. what do you
think". The chief agreed and proposed this change; Daniel (chief's chat,
2026-11-20): "Yes, file it". Measured on the Mac store at 2026-11-20T06:13Z:
no `task` entry and no `friction` entry since they shipped; `standard` 2,
`remind` 1. Every session that can write a scribe entry can call Orbit
directly, and a direct filing carries complexity, context files and
acceptance criteria that a relayed entry cannot.

### Decision

This supersedes the shipped set of [ORB-25112], and only that. `standard`,
`remind` and `idea` ship; `task` and `friction` do not. Everything else of
the older decision stands: a config that marks `[tags.task] action = true`
(or `friction`) still makes it an action tag with the window, cancel window,
pickups and stuck line, and starts from no shipped settings, because none
exist for the name. The session pass no longer proposes open work under
`task`: work that is not done is filed in Orbit by the agent
(`orbit.task.add`, `orbit.friction`, in every session), and a check-back
stays `remind`. No store-format change: an entry already stored under `task`
or `friction` is an entry under a tag the config no longer defines, so it
is still listed, shown and settled by id.

### Consequences

- `tag list` and the unknown-tag refusal on a store with no `[tags]` config
  name `decisions`, `finding`, `idea`, `preferences`, `remind` and
  `standard`; `#scribe task:` and `#scribe friction:` are refused as unknown
  tags unless config declares them.
- The consumers in the constellation repository (the scribe relay's tag
  list, the standards plugin's work-intake) change separately; either order
  works, since `scribe entry list --tag <unknown> --json` answers an empty
  list with exit 0.
- Cost: a store that holds `task` or `friction` entries keeps them readable
  and settleable, but they no longer show in `tag list` or count in the
  session-start stuck line unless config declares the tag again.

### Alternative

Keep shipping `task` and `friction` as action tags. Work and friction can
instead be filed directly in Orbit.

## Decisions are recorded on their Orbit task, not in a shipped tag

**Recorded:** 2026-11-20 · [ORB-25980] · **Overridable by Daniel**
**Standing rule:** Record a choice about one piece of work on its Orbit task and a design choice in the repository decision log; later decisions amend the treatment of standing choices.

For inferred preferences, [An inferred preference is omitted only on positive evidence](#an-inferred-preference-is-omitted-only-on-positive-evidence) refines this: the catcher omits a choice only when the source confines it to the present task or shift.

### Context

scribe shipped two memory tags, `decisions` and `preferences` ("Only
decisions and preferences ship by default"). Daniel (chief's chat,
2026-11-20): "I think decisions are also weak. we log decisions on the orbit
task itself mostly, quoting me verbatim. what do you think". The chief agreed
and proposed this change; Daniel: "Yes, file it". Measured on the Mac store
at 2026-11-20T06:15Z: 0 entries under `decisions`; the whole store held 4
entries (1 `preferences`, 1 `remind`, 2 `standard`) against 26 cataloged
sessions and 20 open proposals. A choice about a piece of work is written on
its Orbit task with Daniel's words quoted, and a design choice in the
repository's `4_decisions.md`. `ask` already reads Orbit task records as
evidence, so those are found and cited. A standing choice with no task to
sit on is a preference.

### Decision

This supersedes the shipped set of "Only decisions and preferences ship by
default", and only that. `preferences` and `finding` ship as the memory
tags; `decisions` and its aliases `decision` and `dec` do not. A config that
declares `[tags.decisions]` (with or without those aliases) makes it work
like any config tag. The session pass proposes unmarked preferences only: a
one-time choice about a piece of work is not proposed, because it belongs on
its task, and a standing choice is proposed as a preference. The consistency
scan works over whatever memory tags the store has. The skill no longer reads
`decisions` or offers a decision line; it says a decision is recorded on its
Orbit task with the human's words quoted, or in the feature's
`4_decisions.md` when it is a design decision. No store-format change: an
entry already stored under `decisions` is an entry under a tag the config no
longer defines, so it is still listed, shown, searched, cited by `ask` and
settled by id.

### Consequences

- `tag list` and the unknown-tag refusal on a store with no `[tags]` config
  name `finding`, `idea`, `preferences`, `remind` and `standard`;
  `#scribe decisions:`, `#scribe decision:` and `#scribe dec:` are refused as
  an unknown tag unless config declares them. `decision` is free as a name,
  for example for the action tag the standards plugin's work-intake reads,
  which is config-declared in the constellation repository and unchanged.
- A store that registered `decisions` in `tags.json` keeps the registration;
  one that declared it in `config.toml` keeps it working.
- Cost: a standing decision with no task to sit on is recorded as a
  preference, and a `decisions` entry stops showing in `tag list` unless
  config declares the tag again.

## Claims carry a statement, tags carry capture rules, and issues are their own record

**Recorded:** 2026-11-21 · [ORB-26214] · **Overridable by Daniel** · proposed, not built
**Code anchors:** `crates/scribe-store/src/contract/tag.rs::CaptureRules`; `crates/scribe-store/src/contract/proposal.rs::EntryCandidate`; `crates/scribe-core/src/app/proposal/rule.rs`

### Context

Daniel, chief's chat, 2026-11-21: "few issues with current cataloging. 1.
they are out of context - I propose having the scribe summarize the context
and quote verbatim where appropriate 2. decisions and tasks are just noise
- good thing we got rid of them 3. to reduce noise, we need a set of
trigger words and criteria for each tags - start with sensible defaults and
able to be modified 4. let's also get rid of remind 5. let's introduce
"issues" - we will catalog issues we've faced, e.g. github api 429 request
issue we faced yesterday, cpu resource exhaustion incidents. and upon
similar incidents, the scribe will append the new incident under
"occurrences" section with date and summary, fixes."

Then: "suggested triggers () * idea: "have * an idea", "what do you think
about* idea" - anything along these lines. * issues: "can you investigate
....", "rca", "find root cause" - the agent should persist this and answers
that follow * finding - let's delete this for now." On who writes an
issue: "agent should write it - summarize context and add verbatim
quotes." On `standard`: "ok let's keep standard, and route it to a larger
model." Earlier the same day: "Keep idea". He answered "Yes, file it" to
filing the revised design.

Measured on the Mac store, 2026-11-21: 20 open candidate proposals, the
store-wide cap, so the pass opens none; 14 under `decisions` or `task`,
tags that no longer ship, and 2 under `finding`; several unreadable alone
(p-8: "ok that makes sense. then let's keep it like this.").

### Decision

Six choices, specified in design §11. Each supersedes the earlier rule it
names, and only that.

1. **A claim's content is a statement; the quote stays attached.** The pass
   writes a standalone statement (300 characters) and a subject (80) beside
   the verbatim quote; an empty subject opens no claim. On approval the
   statement is the entry's content, the quote is its `quote`, and
   `stated_by: {kind: scribe, name: session-pass}` says whose words the
   content is. This supersedes "approved content is the exact quote"
   (§5.3, from "Session passes propose unmarked statements; Daniel alone
   creates their entries"). Older candidates keep that rule.
   Alternatives: keep the quote as content and show a context field beside
   it (cost: `ask` still answers from the fragment and lists stay
   unreadable); let the model rewrite the quote (cost: no verifiable words
   remain); quote a wider span (cost: p-8's referent is often several turns
   back, so the span grows past the 400-character quote bound and is still
   not a sentence that stands alone).
2. **Two gates per tag: a model-free trigger, then the criteria.** Config
   `[tags.<name>.capture]` with `from`, `route`, `triggers`, `criteria` and
   `not`, shipped defaults overridable field by field, the admitting
   trigger and criteria kept on each claim, and `scribe tag show`.
   Alternatives: criteria only, given to the model (cost: today's noise,
   and a model call on every window); triggers only (cost: "never" fires on
   ordinary sentences); a model-chosen trigger list (cost: not checkable
   without a model and not editable by Daniel).
3. **`remind` and `finding` stop shipping, and the pass stops reading
   assistant turns.** This supersedes the shipped sets of "Action tags are
   marked in config, and three ship", "`task` and `friction` no longer ship
   as action tags" and "Decisions are recorded on their Orbit task, not in
   a shipped tag", and the pass's safety net in "Findings are scribe
   entries with no worker". The `evidence`/`as_of` fields and the
   `require_evidence` guards stay. Alternatives: keep the tags shipped but
   never proposed (cost: unused tags stay in `tag list` and the skill);
   delete the finding code too (cost: a persisted-contract change and the
   existing findings' labels, for no observed gain).
4. **An open candidate under a tag no longer in the tag table closes
   itself** as `rejected` with `closed_reason: tag_retired`, before the cap
   is counted. Alternatives: Daniel rejects them by hand (cost: 16 typed
   lines today, and again at every tag change); delete them (cost: they
   leave the suppression set and the pass may propose them again); raise
   the cap (cost: the noise the cap bounds).
5. **Issues are a record kind the agent writes, with no approval.** A
   header (title, signature, status, cause, fix) over occurrences newest
   first; the prompt hook flags his investigation request without a model;
   the answering agent searches, then writes an issue or an occurrence; his
   request is quote-checked, the agent's error lines are labelled its
   evidence. Alternatives: an entry under an `issue` tag (cost: an entry is
   one statement, so each occurrence would rewrite it); an Orbit friction
   (cost: it is scoped to one product and closes, so the next incident
   elsewhere starts from nothing); the pass writes issues from the
   transcript (cost: the parsed conversation has no tool output, so the
   error lines and the fix would be lost); a candidate Daniel approves
   (cost: against his "agent should write it", and the queue the cap
   bounds grows).
6. **Idea capture is built on the candidate route, not the span route.**
   ORB-25983's span route was archived with it; under `route = "write"` the
   pass writes the quote-checked claim as an `idea` entry instead of
   opening a candidate. Alternative: build the span route for ideas alone
   (cost: a second capture mechanism for one tag, with its own checks).

Differences from the chief's proposal on ORB-26214: the `route` and
`subject` fields are added; `from` accepts only `daniel` until a need is
seen; `*` is defined as zero to four words; the approved entry records
`stated_by`; the cleanup closes as `rejected` with a reason, in the
candidate write path and the consistency scan; the issue hook runs in
every interactive session, on or off; `issue` is a reserved tag name and
an occurrence is cancelled with `#scribe forget`; the `require_evidence`
guards stay; ORB-25987's content becomes the statement and its point 4
(deferred assistant ideas) is not built until seen.

### Consequences

- What Daniel approves shrinks to `preferences` claims and `standard`
  entries; ideas and issues are cancelled, not approved.
- `ask` and the attribution check must read Daniel's words from `quote`,
  not from content, for every entry with `stated_by` set.
- Three store formats, one per step: 11 (capture provenance and
  `closed_reason`), 12 (statement, subject, `stated_by`), 13 (issues).
- ORB-25987 needs its content and point-4 criteria revised before it is
  built; ORB-26204's implementation follows step (a).
- Cost: an approved preference's content is scribe's sentence, not
  Daniel's, so a wrong statement he approved misstates him until retired;
  a preference phrased with no trigger is never proposed; an issue exists
  only when the agent follows the hook line.

## An agent settles claims and deletes records on Daniel's checked instruction

**Recorded:** 2026-11-21 · [ORB-26204] · **Overridable by Daniel** · proposed, not built
**Refines:** "Daniel writes only through his typed prompt; agent names are attribution" (no CLI path records `{kind: daniel}`), "Entries Daniel wrote are settled only by Daniel", and §5.3's "Agents cannot settle or edit candidate proposals"
**Code anchors:** `crates/scribe-core/src/app/entry/verify.rs`; `crates/scribe-core/src/app/proposal/verb.rs::settle_candidate_on_instruction`; `crates/scribe/src/command/entry/retire.rs`

### Context

Daniel, chief's chat, 2026-11-21: "I will be interacting with the scribe
primarily to manage scribe artifacts, e.g. instruct scribe to approve
certain claims, delete certain artifacts, etc. the scribe will be using cli
tool to perform these operations." Asked "File a scribe design task so the
aide can approve claims and delete on your instruction?", he answered "Yes,
file it". "The scribe" is the formation's aide, an agent session he types
to.

Today the CLI refuses every candidate (`daniel_only`), refuses retiring or
rewriting his entries, and has no forget or delete verb; his only route is
one typed `#scribe approve|reject|retire|forget <id>` line per record.
Measured on the Mac store, 2026-11-21: 20 open proposals, all candidates.

### Decision

1. **His instruction is a checked span of a turn he typed.** The agent
   passes `--session <id> --instruction '<his words>'`; the CLI reads that
   transcript on this host with §4.1's provenance checks and requires the
   words to be a verbatim span of a plainly typed user turn, one of the
   last three and at most 30 minutes old, naming the target id (in his
   turn or in the reply he answered) and the act (model-free word lists).
2. **An approved claim from his turn is his entry; the agent is recorded
   as its settler.** `author: {kind: daniel}` as a typed approval writes
   it, with `approved_by: {kind: agent, name}` on the entry and
   `settled_author`, `settled_by` and `instruction` on the proposal; `ask`,
   `record search` and `entry show` say an agent approved it on his
   instruction. Assistant-turn claims still become agent entries.
3. **"Delete" never removes a file.** A claim is rejected
   (`closed_reason: instructed`), an entry retired, or forgotten only when
   his words say forget, erase or for good (new `entry forget`, with
   `--confirm` per STD-01@2 §R5), a session deactivated. The audit keeps
   ids and codes; after `forget` the instruction's words are dropped too.
4. **Only an interactive session he is in.** The instruction turn must carry
   Claude Code's interactive `entrypoint: "cli"`, not `"sdk-cli"` (every
   `claude -p` run), and be fresh and typed by him as in 1.

Alternatives considered:

- **Keep `#scribe`-only settlement** (the aide replies with the lines for
  him to type). Cost: one typed line per record with its id (20 lines for
  today's queue), against his stated way of working, where the aide runs
  the CLI.
- **`#scribe` with several ids per line** (`#scribe approve p-4 p-9`), the
  aide composing it for him. Cost: he still types or pastes ids, a
  pasted line can land in a `<pasted_content>` block, which §4.1 skips,
  and it does not serve deletes he states in words.
- **Lift `daniel_only` with no evidence** (any agent's `--author` may
  settle a candidate). Cost: any agent, including headless Orbit runs, can
  turn its own reading of a chat into his preferences; ORB-24030 removed
  exactly this kind of claimed identity.
- **A one-time code the hook shows him** (a `systemMessage` the model
  does not see, which he retypes to the aide). Cost: a code to type on
  every instruction, and a hook write on every prompt; it is still
  forgeable by a process running as him, so it buys no boundary the
  transcript check lacks.
- **The hook records each typed prompt as a ticket the CLI redeems.**
  Cost: a store write on every typed turn of every session, for the same
  evidence the transcript already holds.
- **Write the approved entry as the agent's.** Cost: his own checked words
  lose their attribution and 1.5× weight in `ask`, which is what a claim
  exists to capture; the approver is recorded instead.
- **Delete by removing files.** Cost: a removed claim leaves the
  suppression set and the pass proposes it again; a removed entry breaks
  other records' cites and `superseded_by` links.

### Consequences

- The aide can work through his queue in words, and the store can still
  tell an instructed settle (instruction recorded, checked) from an agent
  acting alone (refused `daniel_only` as today).
- One store format step adds `instruction` on proposals and
  `approved_by`/`instruction` on entries; `closed_reason` gains
  `instructed`.
- Not built until seen: consistency proposals about his entries or
  content changes on instruction, session removal or `session forget`,
  forgetting a rejected claim's words, multi-id or description-based
  settling, and instructions from non-interactive or remote sessions.
- Cost: a claim he approved through the aide counts as his words; the
  checks are word lists, so a misdirected instruction can pass and only the
  aide's echo and his later retire catch it (a negated or excepted one is
  refused, [§12.2](./2_design.md#122-question-1--how-his-instruction-is-evidenced-and-what-the-store-verifies)); an agent that
  can write a transcript file as him can forge an instruction (an
  accident guard, STD-05@1 §R5, not a boundary); the aide must run on the
  Mac, where the store and its transcript are.

## scribe keeps a descriptive memory the pass writes without approval

**Recorded:** 2026-11-21 · [ORB-26219] · **Overridable by Daniel** · steps (a) built (ORB-26258, store format 19), (b) built (ORB-26259, store format 20) and (c) built (ORB-26260, store format 21)
**Reverses:** [1_overview.md, Out of scope](./1_overview.md#out-of-scope)'s "no inference of preferences from behaviour", for descriptive memory only
**Code anchors:** `crates/scribe-core/src/app/session/rule/pass.rs`; `crates/scribe-core/src/app/consistency/scan.rs` (historical; removed in [ORB-38979]); `crates/scribe-core/src/app/hook/session_start.rs`

**Superseded by:** [Memory has a personal base from every typed session and a work layer from on sessions](#memory-has-a-personal-base-from-every-typed-session-and-a-work-layer-from-on-sessions) (in part, points 2 and 9)

### Context

Daniel, chief's chat, 2026-11-21 (ws_constellation ORB-26194, relayed by
the chief): "I think we should expand scribe's role to manage memory
system. we already keep track of sessions, preferences, and issues (these
are the main defaults - rest are my additions). What we are lacking is a
holistic memory, e.g. user profile, interests, projects, working
preferences, etc. we used to do this back in the days, checkout
knowledgebase/almanac/about-me. can you propose a design". On the chief's
four sections: "let's just include profile, projects, and working."

Then, of a regular user: "the scribe design was been focused too much on
my personal use. I think now thinking from the perspective of a regular
user like my wife. She is bounded to chatGPT and resistant to change
because of memory." "memory --- provides a holistic overview of the user
-- akin to how a human builds a \"sense\" of another person; preferences,
projects, recent events/sessions (list last n title and session_id?)".
"Say, my wife had a sad event yesterday and is in solemn mood; humans will
adjust their interaction based on that … Or if there is a big exciting
event coming up, like a wedding, asking about how that's going … would
feel more personalized." On the `now` lifecycle: "I would say don't fade
it out until the due date. … It feels nice when other people remember
details about you (not me really but for my wife this is true) even after
the event (not reference it but at least be able to recall)." "I would say
session is a dump of history. and we add \"events\" or something, for big
life events like getting married, having a child, graduating, promotion,
moving to a new city, etc. and we can promote some of \"now\"." "yes
milestones sounds good." On sending older milestones through `ask`:
"should we still restrict to \"ask\" for older sessions? I don't see the
added benefit." To filing each step: "Yes, file it", "Yes, add it".

What the old `about-me` got wrong, read by the chief on 2026-11-21: it was
run by hand (last 2026-07-08) and went stale; it was whole-file prose, so
no claim had its own source or date and each pass rewrote everything;
stable facts and current priorities shared a file; nothing injected it at
session start. Measured: 60 Claude auto-memory notes on this host
(2026-11-20) against 2 scribe `preferences` entries.

### Decision

1. **One record kind, `memory`, with five fixed sections**: `profile`,
   `projects`, `working`, `now`, `milestones`. An item is a statement
   with occurrences, each a verbatim quote of the user with its date and
   session, the shape of §11.4's issues.
2. **Writing is implicit and scribe's.** The session pass writes at most
   three items per pass from the user's typed turns of an on session, each
   quote checked verbatim; the author is `{kind: scribe, name:
   session-pass}`, never Daniel; there is no approval step.
3. **Memory describes; preferences bind.** A `working` item is never a
   rule; one that recurs in three sessions is offered as a `preferences`
   candidate he approves.
4. **Time is derived, not written.** Decay (90 days, `projects` and
   `working`; `profile` never decays) and the `now` windows (until its date
   and 14 days after; 7 days after the latest mention when undated) are
   computed when read, so the read-only `SessionStart` hook needs no
   routine.
5. **`now` stores what was said, never a mood**; the `acknowledged` mark
   limits unprompted mentions and never removes an item from the page.
6. **`milestones` are permanent, all on the page**, promoted from `now` by
   three editable defaults (a profile fact changes; recurs in three
   sessions; the user says so).
7. **The page goes to the agent of an interactive session only**, about
   2,400 characters, with the last 5 sessions as the index.
8. **Sensitive content** is refused (credentials, finance, health detail,
   third parties' identifying details) except a stated personal event in
   `now`, kept with the short window, promoted only by recurrence or his
   word, and removable with `#scribe forget`.
9. **Every section is switchable alone, and personal life is a setting
   off by default.** `[memory.sections]` switches each of the five; with
   `[memory] personal = false`, the shipped default and Daniel's work
   store, no personal event or household fact is written in any section.
   Daniel approved `work` and `personal` presets on 2026-11-21 ("Yes, add
   presets"), designed in [ORB-26240] after this decision; this one only
   guarantees the settings they set.

   > In part (2026-11-21, [ORB-26240]): point 2's source
   > (on sessions only) and point 9's default and its presets. `personal`
   > ships on in every store, off interactive sessions feed the personal
   > base, and the separation is per session. The section switches stand.

   > **ORB-26240 parked 2026-11-21 ([ORB-26256]):** point 2 stands again
   > (an on session is the only source). Point 9's default stays as
   > ORB-26240 set it, `personal` on, and means the pass of an on session
   > may keep personal elements; see
   > [The personal base, people, recurring dates and light catalog entries are parked](#the-personal-base-people-recurring-dates-and-light-catalog-entries-are-parked).

Alternatives considered:

- **Keep Claude auto-memory only.** Cost: it is Claude's alone (Codex and
  other providers read none of the 60 notes), each note is prose with no
  quote, source session or date, nothing consolidates or decays them, and
  a regular user of another provider has nothing.
- **Revive the hand-run `about-me`.** Cost: it went four months stale
  because a person had to run the distiller; whole-file prose cannot go
  stale one claim at a time, every run rewrites the files, and nothing
  reads it at session start.
- **Approve each item, as preferences are.** Cost: a queue the 20-open cap
  already chokes (§11), for statements that bind nothing; against his
  principle of implicit value (1_overview.md, 2026-11-20).
- **Memory as entries under a `memory` tag.** Cost: an entry is one
  statement, so a repeat would rewrite it or duplicate it, and recurrence,
  the basis of promotion and of the preference proposal, could not be
  counted (the reason issues are their own kind).
- **One record kind per section.** Cost: five shapes, five sets of verbs
  and checks for items that differ only in their lifetime.
- **Store the inferred mood** ("is in a solemn mood"). Cost: a diagnosis
  scribe cannot check against his words, which outlives the day it was
  true and is the most sensitive thing it could keep.
- **Fade a `now` item a few days after it is said**, or remove it once
  raised (the chief's first proposal). Cost: Daniel rejected both: "don't
  fade it out until the due date".
- **Send milestones older than a year through `ask`.** Cost: Daniel saw
  no benefit; the list is a handful a year, so the page holds it.
- **Inject the page into every session**, headless runs included. Cost:
  personal events in every Orbit drain's context, for agents that never
  converse with him.
- **Keep personal events whenever they are typed**, with no `personal`
  setting. Cost: Daniel's work store, the shipped default, would fold in
  his family's events, which the presets he approved keep apart.
- **Decay `profile` like the others** (the chief's proposal applied 90
  days to every section). Cost: stable facts are rarely restated, so the
  page would lose who he is while keeping what he did lately.

Differences from the chief's proposal on ORB-26219, each named: the page
budget is 2,400 characters, not 1,500, because `now`, `milestones` and the
sessions list were added after the estimate; the pass merges a repeat at
once (`same_as` and a lexical guard) as well as in the weekly scan, since
`now` items live for days and recurrence must count in time; `profile`
does not decay; decay and windows are derived rather than written; a
milestone may be written directly when rule (a) or (c) holds on the turn;
sensitive events are flagged by a model-free word list as well as the
model, are kept only in `now` or `milestones` and are never promoted by
rule (a); a `now` statement with a mood word its quote lacks is refused;
the acknowledged mark is set by the agent's `memory ack` or by the user
raising the item, and a dated item is "not yet raised" again once its
date passes, which gives the follow-up; statements name third parties by
relation, not name; the page is injected only into interactive sessions;
an agent may retire or forget an item without his instruction check,
since items are scribe-authored; personal life is kept only with
`[memory] personal` on, off by default (the captain's steering of
2026-11-21, relaying the approved presets).

### Consequences

- Every interactive session starts with about 600 tokens of memory the
  agent reads; Daniel sees what is kept with `scribe memory show`.
- Store format step 19 (`memory_items`) adds the `memory/` directory and
  kind; step 20 (`memory_consolidation`) adds the merge, supersede and
  promotion keys and statuses, which a format-19 build refuses; step 21
  (`memory_preference_proposal`) adds a `working` item's
  `preference_proposal`, which a format-20 build refuses. A merge and
  a promotion move the occurrences rather than copy them, so the user's
  words are stored once and `forget` follows the link to every item that
  held them; a
  `working` promotion opens a `preferences` candidate within the 20-open
  cap.
- `ask` and the attribution check read the user's words only from
  occurrence quotes, never from statements.
- Not built until seen: importing `about-me` or Claude auto-memory,
  export to files, an `interests` section, hand-written items, a
  milestone cap, an edit verb, and always-on capture of a session the user
  did not switch on (designed in the entry below, parked 2026-11-21).
  A ChatGPT import and an app connector are not planned at all
  ([scribe reads Claude Code and Codex sessions only](#scribe-reads-claude-code-and-codex-sessions-only)).
- Cost: what the page says about him is scribe's sentence, chosen and
  sectioned by a model without his review, so a wrong statement shapes
  agents' behaviour until he retires it; the health and third-party gates
  beyond the word lists are model judgement; a personal event he typed in
  an on session is kept, unless forgotten, as long as the store.

## Memory has a personal base from every typed session and a work layer from on sessions

**Recorded:** 2026-11-21 · [ORB-26240] · **Overridable by Daniel** · proposed, not built · **points 1–7 parked 2026-11-21** ([ORB-26256], below)
**Supersedes in part:** [scribe keeps a descriptive memory the pass writes without approval](#scribe-keeps-a-descriptive-memory-the-pass-writes-without-approval), points 2 (on sessions as the only source) and 9 (`personal = false` by default, and the presets)
**Reverses:** [1_overview.md, Out of scope](./1_overview.md#out-of-scope)'s "Scanning or cataloging sessions on scribe's own initiative", for the personal base and light catalog entries of interactive sessions only
**Code anchors:** `crates/scribe-core/src/memory.rs::MemoryConfig` at `1d102b175130` (`personal`, the surviving default at the time; the personal base was parked).

> **Parked 2026-11-21 ([ORB-26256]).** Daniel: "park 2-5, keep 1, 6, 7".
> Points 1–7 below (the base pass, `/scribe private`, light catalog
> entries, `people`, recurring dates, and the settings they need) are
> parked, and nothing here is scheduled; the text stays for when he unparks
> it. What survives: `[memory] personal` ships on, and means the pass of
> an `/scribe on` session may keep personal elements. See
> [The personal base, people, recurring dates and light catalog entries are parked](#the-personal-base-people-recurring-dates-and-light-catalog-entries-are-parked).

### Context

Daniel, chief's chat, 2026-11-21 (ws_constellation ORB-26194, relayed by
the chief), on recurring dates and people: "Also, I forgot about recurring
dates, e.g. birthdays of the user and family members, wedding anniversary
date, etc. it would be nice if agent says happy birthday, or remind the
user on upcoming family birthdays. any suggestions for these? now that I
see, it may be appropriate to build a brief profiles of those close to the
user, e.g. husband's profession and birthday, if they are brought up. and
pets as well." To "Add a \"people\" section and recurring dates to
ORB-26219 before it starts?": "Yes, add both".

On presets, after "Yes, add presets": "just to be clear, let's say a user
inits with personal preset. the user is still able to do \"/scribe on\" for
work right? I think that is the right separation. work related sessions
should be selectively chosen. also, I am fine with using personal as the
base - I don't ever share anything personal anyways so there is nothing
there to fill".

To "Should a session you do not switch on still leave a light catalog
entry (title and summary)?": "Yes, light entry".

ORB-26219 had shipped `[memory] personal = false` as the default and read
only sessions he switched on. Need: Daniel's example of a regular user, not
yet observed in use; for him the base is expected to stay empty.

### Decision

1. **The split is per session, not per store.** Every store ships the same
   default. A **personal base** (`profile`, `now`, `milestones`, `people`,
   recurring dates; memory items only, no tag entries, no candidates, no
   approvals) is fed by every interactive session a human types in, on or
   off. A **work layer** (the session record with its log, claims, issues,
   `projects`, `working` and work facts in the base sections) is fed only by
   a session switched on with `/scribe on`. `sdk-cli` and unmarked sessions
   feed neither.
2. **A base pass** reads an off interactive session after 30 idle minutes
   or at session end, one `session` model call per window under §13.3's
   bounds, keeping personal-layer elements only.
3. **`/scribe private`** keeps one session out of the base and the catalog.
4. **A session that is off leaves a light catalog entry** (title, date,
   summary of at most 300 characters), as Daniel decided. It is the base
   pass's behaviour, not a setting: it stops only with `[memory] base =
   false` or `/scribe private`. The page's recent-sessions list prefers
   sessions switched on in the last 14 days.
5. **`people`** is a sixth section: a person or pet record made on a stated
   relation or a second mention in another session, at most 5 facts of 120
   characters and 4 dates, each with his verbatim quote. A third party's
   health, finances, beliefs, contact details, address and age are never
   kept; a record is shown in `scribe memory show` and removed with
   `#scribe forget p-<n>`, which suppresses it.
6. **Recurring dates are a yearly field** on `profile`, `people` dates and
   `milestones` (a wedding milestone yields the anniversary), computed into
   the page's `now` by the read-only `SessionStart` hook with no model
   call: 14 days ahead for others' dates and anniversaries, on the day for
   the user's own; `acknowledged` per year; no push.
7. **No preset.** Each difference is one setting (`personal`, `base`,
   `base_idle_minutes`, `[memory.sections] people`, `[memory.recurring]`).

Alternatives considered:

- **Presets chosen once per store** (`work` default, `personal`; the first
  proposal, approved and then revised by Daniel). Cost: one person has both
  kinds of conversation, so a store-wide choice either drops a regular
  user's work sessions or Daniel's family events; Daniel's own words chose
  the per-session cut.
- **Read only on sessions, as ORB-26219 did.** Cost: a regular user would
  have to type `/scribe on` in every chat for scribe to know her at all,
  the friction Daniel's example (a user "resistant to change because of
  memory") rules out.
- **(b) An off session leaves nothing but memory items**, with
  `[sessions] on_by_default` for a regular user. Cost: her catalog is empty
  unless every session is fully on, which brings the work layer's claims
  and approvals into personal chats; Daniel decided (a).
- **A `[sessions] light_catalog` setting.** Cost: one more state in the
  pass and its tests, for a need not seen; `/scribe private` and `base =
  false` already stop it.
- **Light entries as a separate record kind.** Cost: a second shape for
  sessions, second list and show verbs, and a migration when a light
  session is switched on; a `depth` field on the header costs one store
  format step.
- **The recent-sessions list by recency alone.** Cost: Daniel's ~60 light
  entries a week push his chosen sessions off the page.
- **A `people` record on every name** (no second-mention rule). Cost: a
  name said once in passing becomes a profile of someone who did not opt
  in.
- **Keep a third party's health or similar facts** when the user states
  them. Cost: the most sensitive facts about someone with no say, kept for
  the store's lifetime; the user's own `now` item already carries the
  event for its short window.
- **Store reminders in `now`** when a date nears (a routine writing
  items). Cost: a routine that must run on time, writes to clean up after
  each year, and a `SessionStart` that is no longer read-only.
- **Push a reminder** (notice, mail). Cost: a new surface and its consent,
  for a need not seen; the reminder is said at the next session.

Differences from the chief's proposal, each named: the base pass reads off
sessions after 30 idle minutes or at session end, which the proposal left
open; `/scribe private` is added, so the always-on base has a per-session
off switch (the reverse of `/scribe on` that 3_vision.md question 9 named);
the `#scribe` hook stays in every session, so the base is "no tags" for the
pass only; work relations (colleague, manager) make no `people` record; a
name without a relation is held only as a salted hash until its second
session; "brief" is 5 facts, 120 characters each, 4 dates, and a sixth
fact supersedes the stalest; a person's year of birth is never kept, the
user's own may be; sensitive items never recur; recurring milestones are
found by an editable word list; the user's own wedding anniversary uses the
14-day window, since he plans for it; the page gains a `people` part and
2,700 characters; the light entry is a behaviour, not a setting; the
recent-sessions list prefers sessions switched on in the last 14 days.

### Consequences

- About 60 base passes and 60 light entries a week on Daniel's Mac, to
  keep a base expected to stay empty; for a regular user, every chat is
  recallable and feeds her memory.
- Store format steps: `layer`, `person`, `recurs` on items (in ORB-26219's
  step (a)); the `people/` kind; `depth` on session headers. An older
  build refuses a store holding them.
- The issue hint of §11.4 runs only in on sessions.
- Not built until seen: presets, push notifications, non-yearly dates and
  user-set reminders, anniversaries of a loss, a cap on people, contact or
  calendar import, un-suppressing a person, forgetting a light entry's
  words, a light-entry setting, a base for non-interactive sessions.
- Cost: scribe now reads what the user types in sessions he did not
  choose, unless he says `/scribe private`; facts about people who did not
  opt in are kept on his word alone, with the third-party gates beyond the
  word lists left to the model; a light summary is a model's sentence
  about a conversation he never chose to record.

## scribe reads Claude Code and Codex sessions only

**Superseded by:** [Antigravity is a transcript-only provider](#antigravity-is-a-transcript-only-provider) (in part, the two-provider list)

**Recorded:** 2026-11-21 · [ORB-26256] · **Overridable by Daniel**
**Supersedes in part:** [3_vision.md §2](./3_vision.md#2-open-questions) question 9's three routes (a ChatGPT export import, an app connector, always-on capture), and the "importing a ChatGPT export, an app connector" lines of [scribe keeps a descriptive memory the pass writes without approval](#scribe-keeps-a-descriptive-memory-the-pass-writes-without-approval) and of design §13.11
**Standing rule:** Read local provider transcripts. A hosted service, connector or ChatGPT export import requires a new decision. The original two-provider limit was extended by [Antigravity is a transcript-only provider](#antigravity-is-a-transcript-only-provider).

### Context

Daniel, chief's chat, 2026-11-21 (ws_constellation ORB-26194, relayed by
the chief), after the design had named routes for "a user who lives
elsewhere", his wife, who "is bounded to chatGPT and resistant to change
because of memory" (§13's opening): "no hosted server - I am not managing
other's memory. claude code and codex support only then. so be it".

Until then 3_vision.md question 9 listed three undesigned routes to a
provider scribe has no hook in: importing a ChatGPT export, an app
connector that reads such conversations as they happen, and always-on
capture with an off-the-record switch. A connector or a hosted import is a
server that holds other people's conversations and memory, run by Daniel.

### Decision

1. **scribe reads Claude Code and Codex sessions, and nothing else.** Its
   memory, catalog and `ask` are built from those two providers'
   transcripts, on the host that runs them. A user whose conversations are
   elsewhere is not a user scribe serves.
2. **No hosted server, app connector or ChatGPT-export import**, as future
   work or as "not built until seen". They are removed from 3_vision.md
   question 9, §13.11 and the memory decision's consequences, not deferred.
3. Daniel's reason, in his words: "I am not managing other's memory". A
   server that keeps a stranger's memory is a service he operates for
   them, with its consent, retention and breach questions; scribe is his
   own tool.

Alternatives considered:

- **A hosted scribe** that other users reach over the network. Cost:
  Daniel would run a service holding other people's words, which he
  declined; it would also need accounts, a store per user and a
  provenance story for turns not typed through a scribe hook.
- **An app connector or ChatGPT export import**, kept as "not built until
  seen". Cost: a standing promise to a provider scribe cannot read
  verbatim, so no `ask` quote could be checked against what the user typed
  (the rule every answer keeps); Daniel closed it ("so be it").

Differences from the chief's proposal: none; this records his words.

### Consequences

- The regular-user example of §13 (a user in ChatGPT) is no longer a
  target: nothing in the plan serves her.
- 3_vision.md question 9 is answered; questions 1 and 8 (other providers,
  box workers) are unchanged, and Codex is a reader scribe already
  supports ([2_design.md, Codex integration](./2_design.md#codex-integration-and-portable-skill)).
- Not built, and not planned: a hosted server, an app connector, a
  ChatGPT export import.
- Cost: a user who lives in another provider gets no scribe memory at
  all, and Daniel's wife, the example that shaped §13, is not served.

## The personal base, people, recurring dates and light catalog entries are parked

**Recorded:** 2026-11-21 · [ORB-26256] · **Overridable by Daniel** · design only; nothing parked was built
**Parks:** points 1–7 of [Memory has a personal base from every typed session and a work layer from on sessions](#memory-has-a-personal-base-from-every-typed-session-and-a-work-layer-from-on-sessions), and the settings they need; their text is kept for when he unparks them
**Standing rule:** Keep the personal base, people, recurring dates and light catalog work parked until Daniel changes that direction; the on-session memory work remains in scope.

### Context

Daniel, chief's chat, 2026-11-21, on the consolidated task list of §13
(the chief's numbering): "park 2-5, keep 1, 6, 7". The captain reads that
as: parked are the personal base pass for off sessions with `/scribe
private` (§13.12), people records (§13.13), recurring dates (§13.14) and
light catalog entries for off sessions (§13.15); kept are slice (a), the
`memory` kind with the session-start page, (b) consolidation and promotion,
and (c) `working` → `preferences` candidates (§13.10).

Taken the same day as [scribe reads Claude Code and Codex sessions
only](#scribe-reads-claude-code-and-codex-sessions-only), which removes
the user the parked parts were for.

### Decision

1. **Parked: §13.12, §13.13, §13.14 and §13.15** (and the limits and order
   of §13.16 that belong to them). Their text stays in the design, marked
   "parked 2026-11-21" with his words, for when he unparks them. Nothing in
   them is built or scheduled.
2. **Kept, unchanged: §13.10 (a), (b) and (c).**
3. **Reason.** Claude Code and Codex only, so there is no surface whose
   sessions the base would serve beyond what `/scribe on` already covers.
   (The design adds no better one: the base's own cost, about 60 base
   passes and 60 light entries a week on Daniel's Mac to keep a base he
   expects to stay empty, §13.16, was set against a regular user who is
   now out of scope.)
4. **While the base is parked, memory items are written only from sessions
   switched on with `/scribe on`**, including the personal sections
   (`profile`, `now`, `milestones`). A session that is off writes nothing,
   as today.

   *Qualified 2026-11-22 ([ORB-27171]).* The sentence above is the decision as recorded on 2026-11-21, kept as history. Current behavior: a named catalog switch (`session catalog`, or `/scribe catalog <id>`, §5.8) is an on switch too and runs the same memory-enabled pass, so named catalog sessions do write memory. An off session gets no memory pass and no catalog pass. Its `#scribe` lines are still cataloged, since the Stop hook does not check the switch (§14), and an open group may store its typed turns as group-only turns, which feed no memory and make no catalog entry (§17). So "writes nothing" holds only for memory and catalog records.
5. **Slice (a) does not add `layer`, `person` or `recurs`.** Only parked
   parts read them; they come, as a store format step, with the part that
   needs them. The settings that exist only for parked parts (`[memory]
   base`, `base_idle_minutes`, `[memory.sections] people`,
   `[memory.recurring]`) are not shipped with (a).
6. **`[memory] personal = true`** ships, as under ORB-26240, and means: the
   pass of an on session may keep the personal elements (household in
   `profile`, personal events in `now`, personal milestones); `false`
   refuses them as ORB-26219 did (`memory_personal_off`). It no longer says
   which sessions feed memory.

Alternatives considered:

- **Build the base anyway** for Daniel's own sessions. Cost: 60 base
  passes a week for a base he expects to stay empty; he parked it.
- **Delete the parked sections.** Cost: the design work (the third-party
  gates, the salted-hash ledger, the derived recurring dates) is lost if he
  unparks them; he asked that the text be kept.
- **Ship `layer`, `person` and `recurs` now as nullable fields**, as
  §13.16 had planned. Cost: three persisted fields nothing reads, which
  the persisted-shape rule makes permanent; adding a field later is a store
  format step like any other.

### Consequences

- Slice (a)'s store format step is the `memory/` directory and kind, as
  ORB-26219 had it, without the addendum's fields.
- The issue hint of §11.4 stays as built: it runs in every interactive
  session.
- The session-start page keeps ORB-26219's layout (2,400 characters; no
  `people` part; no derived recurring lines).
- Cost: a regular user who never types `/scribe on` has no memory and no
  catalog; the gap between "every session feeds memory" and "only chosen
  sessions" is the work Daniel parked.

## Stop recovery keeps a line covered when it was typed

**Recorded:** 2026-11 · [ORB-26349]
**Code anchors:** `crates/scribe-core/src/pass/candidates.rs::covers_turn` at `3248515f36a7` (historical Stop recovery)

### Context

Stop recovery asks which `#scribe` lines an entry already covers, so it
does not write them and does not repeat the prompt hook's echo. That
question used the entries active when Stop ran. Retiring the covering
entry later in the same session made the next Stop treat the earlier line
as new and write it, even though the line was covered when Daniel typed it.
The prompt hook may have been missed: the first Stop is often the first
observer, and by then the entry may already be retired.

### Decision

Coverage for Stop recovery is as of the turn. An entry covers that turn
when it is the same tag and project, `covers_statement` matches, and the
entry was active at the turn's timestamp. It already existed
(`created <= at`). A retired or superseded entry had not yet left active
when `updated >= at`, because retirement and supersession set `updated`
and leave the content in place. An entry that is still active also covers
through `covering_entry`, including one recorded after the turn, so a
later entry still suppresses a duplicate. A new `#scribe` line typed after
retirement is still written: live capture ignores retired, superseded and
forgotten entries.

The alternative was a durable log of covered turns, written when the
prompt hook or Stop first observed the cover. That would survive `forget`,
which blanks the words, and a later edit of `updated`. It would also be a
new store document and a format step, and it would miss a turn whose
prompt hook was missed and whose covering entry was retired before the
first Stop. The timestamps already on the entry answer "active at this
turn" for retire and supersede without that document.

A same-second tie counts as still active. Entry timestamps are whole
seconds, so the order inside that second is not recorded, and recapturing
a line that may have been covered is the worse miss.

### Consequences

- A line covered when typed is not captured by a later Stop after the
  covering entry is retired or superseded.
- A forgotten entry's content is blank, so Stop cannot see that it covered
  the turn. A missed line can be written again. That follows from blanking
  the words.
- A metadata write that moves `updated` on an already-retired entry to
  after a turn can make Stop treat that turn as covered. Cite filling runs
  after recovery in the same Stop, so the first Stop after the turn still
  sees the retirement time.
- Cost: there is no separate retirement timestamp, so the rule uses
  `updated`, which other writes also set. A forgotten line is not
  protected, and a same-second line typed after retirement is not captured.

## Stop coverage ends when the entry left active, in whole seconds

**Recorded:** 2026-11 · [ORB-26360]
**Code anchors:** `crates/scribe-store/src/contract/entry.rs` (`inactive_since`); `crates/scribe-core/src/pass/candidates.rs::covers_turn` at `3248515f36a7` (historical Stop recovery)

### Context

[Stop recovery keeps a line covered when it was typed](#stop-recovery-keeps-a-line-covered-when-it-was-typed)
read `updated` as the end of a retired or superseded entry's active
window. Review ORB-26357 found three gaps: `updated` is whole seconds while
transcript turns carry fractions, so a turn at .250 before a retirement at
.800 of the same second was treated as uncovered; form-3 referent lines
were never checked, so a resolved referent was written once its covering
entry was retired; and a metadata write after retirement (`entry update`,
cite filling) moves `updated`, so a later missed line could be dropped as
covered.

### Decision

Entries gain `inactive_since` (store format 12): the time a retirement,
supersession or forgetting took the entry out of `active`, `null` while it
is active, never moved by metadata writes. `covers_turn` ends the active
window there, and compares it and `created` with the turn in whole
seconds, so a tie inside a second still counts as active (the earlier
decision's rule). Stop recovery applies the same check to a form-3
referent after it resolves, through `Store::covered_draft`, and skips a
covered one quietly as it skips a covered form-2 line.

A new field was chosen over deriving the time from proposals or the audit
log: direct retirement has no proposal, and audit lines carry no
timestamps of state. The upgrade fills `inactive_since` from `updated` for
entries already inactive, since no better time exists in an older record.

### Consequences

- The three findings are closed: a sub-second turn inside the retirement's
  second is covered, a covered referent is not captured after retirement,
  and a metadata edit no longer changes which turns an entry covered.
- An entry retired before format 12 and edited afterwards keeps the edit
  time as its `inactive_since`; such a store may treat a few more turns as
  covered, the old behaviour.
- A line typed later in the retirement's own second is still treated as
  covered; the order inside the second is not recorded.
- Cost: a format bump, so a build older than format 12 refuses the store
  (`store_too_new`).

## Config tags merge with the shipped set

**Recorded:** 2026-11-21 · [ORB-26405] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/config.rs` (`Config::parse`), `crates/scribe-core/src/config/tag.rs` (`merge_with_shipped`), `crates/scribe-store/src/contract/tag.rs` (`TagTable::shipped`, `TagTable::defaults`)

### Context

A `[tags]` table used to replace the shipped set, keeping only the action
tags whose names the file had not claimed. Declaring `[tags.remind] action =
true` dropped `preferences`, and the retired-tag cleanup then closed every
open preferences candidate. Daniel, 2026-11-21: a user should be able to
define and add new tags with their own criteria and trigger words. Adding a
tag must not remove a shipped one.

Review of the first merge (scribe#91) refused the file when a config alias
collided with a shipped name or alias (`pref`, `standard`). Those files were
valid before: the alias resolved to the config tag and the store stayed
readable. A config file must never make a store unreadable.

### Decision

This supersedes the "unless it claims their names" sentence of [Action tags
are marked in config, and three
ship](#action-tags-are-marked-in-config-and-three-ship), and only that
sentence. `[tags]` merges with the shipped set (`preferences`, `idea`,
`standard`). A declared tag that is not shipped is added. A declared shipped
tag overrides only the fields it sets and inherits the rest: aliases,
description, stale interval, action (including `require_quote` and
`ask_first`) and each capture field. `aliases = []` clears aliases. There is
no syntax that deletes a shipped tag.

A word the file sets — a tag's name, or an alias in an `aliases` list it
writes — belongs to that config entry. When the word is a shipped tag's
name, that shipped tag is left out. When it is only a shipped alias, the
shipped tag loses that alias and keeps everything else. `tag list` prints a
line naming both tags; `tag list`, `entry list` and `record search` still
succeed. Omitting `aliases` does not claim the inherited aliases, so another
config tag may take one. Two config entries that claim one word are still
`config_invalid`.

The alternative was to keep refusing every collision, including one with a
shipped default. That protects a reader from a quiet loss, and it also turns
a file Daniel already uses into a store nothing can read.

### Consequences

- `[tags.remind] action = true` alone still lists `idea`, `preferences`
  (180 days, aliases `preference` and `pref`, shipped capture) and
  `standard`, plus `remind` as an action tag. A pass and `consistency scan`
  do not close an open preferences candidate for `tag_retired`.
- `[tags.rituals] aliases = ["pref"]` keeps `preferences` without the alias
  `pref`, and `tag list` warns. `aliases = ["standard"]` leaves `standard`
  out and warns. `[tags.preferences]` with aliases `preference` and `pref`,
  plus `[tags.remind] action = true`, reads as that explicit preferences tag
  plus the shipped action tags and `remind`, with no warning.
- The Mac `~/.scribe/config.toml` repeats `[tags.preferences]` only to keep
  the tag under the old replacement rule. Once this ships, that block can
  be dropped; this change does not edit the file.
- Cost: a shipped alias or name can disappear because another tag claimed
  the word, visible only as a `tag list` line. A reader who misses the line
  can think the shipped tag was never there. Two config entries that both
  want the word are still refused, so the loss is only against a default he
  did not write.

## An approved claim closed because its entry is covered records `covered`

**Recorded:** 2026-11-21 · [ORB-26244] · **Overridable by Daniel** · built
**Refines:** §5.3's covered approval ("there is no new closed reason and no format bump") and "An agent settles claims and deletes records on Daniel's checked instruction"
**Code anchors:** `crates/scribe-core/src/app/proposal/verb.rs::reapply_candidates`; `crates/scribe-core/src/app/proposal/verb.rs::settle_candidate_on_instruction`

### Context

An approved claim whose reserved entry file is missing (an interrupted
approval) is closed `rejected` by the scan's recovery or a repeated typed
approval when an active entry now says the same. Before agents could approve
on Daniel's instruction, that close kept the typed approver and no reason.
An instructed approval carries an `instruction`, and format 13 reads a
rejected proposal with an instruction as exactly an instructed rejection
(`closed_reason: instructed`). Review ORB-26354 (scribe#84) found that the
close therefore either left a store that no longer reads or, with
`instructed`, claimed a rejection Daniel never asked for. The same review
found that the recovery wrote a typed `#scribe approve` line with no
`approved_by`, claiming an approval he did not type.

### Decision

1. **A new closed reason, `covered`.** The close keeps the approval's
   `settled_at`, `settled_by`, `settled_author` and `instruction` and sets
   `closed_reason: covered`, for typed and instructed approvals alike. A
   first typed approval that finds its claim covered still closes with no
   reason, as before; an instructed one sets `covered`, since its
   instruction must be explained.
2. **The entry is rebuilt from the proposal.** `Proposal::candidate_entry`
   sets `approved_by`, `instruction` and the canonical `scribe proposal
   settle` command as `said` whenever the proposal carries an instruction,
   so recovery writes the same entry as the approval.
3. **Store format 15.** Neither the new `said` nor `covered` reads at
   format 14, so the step 14→15 (`instructed_approval`) changes no value but
   makes an older build call the store too new instead of corrupt.

The alternative was to leave a covered instructed approval `approved` with
no entry. Every scan would then find it again and report it, and the
reserved id would point at nothing.

### Consequences

- `proposal list` shows `covered` in the `closed_reason` column; `--json`
  gains the value, with no field renamed.
- A format-14 build refuses a store this build wrote once an agent has
  approved a claim on instruction (`store_too_new`).
- Cost: one more closed reason for readers to learn, and a format step that
  changes no data.

## The session pass writes Daniel's ideas itself, with their outcome

**Recorded:** 2026-11-21 · [ORB-26265] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/session/pass/mod.rs::open_pass_candidates`; `crates/scribe-core/src/app/proposal/rule.rs::pass_entry`; `crates/scribe-core/src/app/proposal/rule.rs::checked_outcome`; `crates/scribe-store/src/contract/entry.rs::Outcome`

### Context

Daniel, chief's chat 2026-11-20: "same for idea - there are probably so
many forgotten ideas that never got resurfaced. probably mostly bad ideas
to begin with but I think it would be good to keep them captured
automatically." Ideas were captured only when he typed `#scribe idea:`, or
through a candidate he had to approve. On 2026-11-21 he approved step (b)
of [2_design.md §11.7](./2_design.md#117-order-and-sequencing), b1 and b2:
"approve both". On duplicates, the same day: "I hope scribe isn't adding
duplicate entries. I had aide record the idea explicitly and it also exists
in raw format that may later be added."

### Decision

Under a tag whose capture route is `write` (the shipped `idea`), the
session pass writes a checked claim from Daniel's own turn as an active
entry, with no proposal, in the locked step that would otherwise open a
candidate ([2_design.md §11.6](./2_design.md#116-idea-capture-after-finding-is-gone)).
The content is scribe's statement and the byte-for-byte span is its
`quote`; the pass is the author and `stated_by`, so the entry is never
Daniel's own and every reader labels it as captured. Each records an
outcome (`open`, or `parked` in his words); an idea that became a task in
the session is not written. At most 3 per session per run, apart from the
candidate slots and with no extra model call. Before each write the store
runs the shared lexical duplicate check against active entries of the tag
and project and against prior candidates, and the model is sent the
existing ideas as exclusions, since the lexical check cannot match a short
typed idea against the raw paragraph it summarizes.

The alternative not taken was to send every captured idea to nebula, the
curated corpus, so ideas resurface where the constellation's knowledge is
searched. nebula stays curated: nothing here writes to it.

### Consequences

- Ideas from an on session are recorded without Daniel settling anything;
  he cancels one with `#scribe retire|forget <id>`. They do not count on
  the `SessionStart` stuck line.
- Outcome `task` is reserved for a later settling route; the pass never
  writes it.
- Cost: with no approval, the pass's guards are the only check, and a
  paraphrase the model still returns is written as a second idea. A model
  that misreads an acted-on proposal as an idea writes an entry Daniel did
  not mean to keep. Sending ideas to nebula instead would have made every
  one of them curated knowledge, filling a corpus kept for vetted material
  with ideas Daniel himself expects to be mostly bad, and would have needed
  nebula's review for each.

## Audit lines name the instruction's session and message (audit format 3)

**Recorded:** 2026-11-21 · [ORB-26244], [ORB-26503] · **Overridable by Daniel** · built
**Refines:** "Every mutating command is audited" (audit lines carry ids and codes, never values)
**Code anchors:** `crates/scribe-core/src/runtime/audit.rs`; `crates/scribe-core/src/app/entry/instruction.rs`; `crates/scribe-core/src/composition/execute.rs`

### Context

A write an agent runs on Daniel's instruction (`proposal settle`, `entry
retire`, `entry forget` with `--session` and `--instruction`) changes his
records on his word. The audit log is where a later reader checks which
turn backed each change or refusal; before format 3 a line named the
command, target and author only. Review ORB-26500 found that task 3 noted
the turn's message id only once every check passed, so a refusal after the
turn was found (stale, mismatched) lost it.

### Decision

1. **Audit format 3** adds `instruction_session` (the ID resolved from `--session`, absent when resolution fails) and
   `instruction_message` to every line; an older line reads with neither
   (STD-02 R16). Neither field carries the instruction's words.
2. **`instruction_message` is the turn the check located**, whether or not
   it then passes: the CLI notes `located_message` before the remaining
   checks. It is `null` only when no turn Daniel typed holds the
   instruction, or that turn has no message id (which is refused).

The alternative was to note the message only on success, keeping refusals
minimal. That leaves a refused stale or mismatched instruction untraceable
to the turn it quoted, which is exactly what an audit of a refused act on
his word needs.

### Consequences

- An audit reader can tie every instructed change or refusal to his turn.
- Cost: readers must accept both shapes; the format-2 reader test covers it.
- Cost: `instruction_message` is `null` when no turn Daniel typed holds the
  instruction, so a refusal for that reason ties to no turn.

## An entry keeps its approval instruction apart from its removal

**Recorded:** 2026-11-21 · [ORB-26503] · **Overridable by Daniel** · built
**Refines:** "An agent settles claims and deletes records on Daniel's checked instruction" (one `instruction` per entry)
**Code anchors:** `crates/scribe-store/src/contract/entry.rs` (`removal_instruction`); `crates/scribe-core/src/app/entry/verb.rs`; `crates/scribe-store/src/codec/entry.rs::validate_entry`

### Context

Format 13 gave an entry one `instruction`: the checked instruction that
approved, retired or forgot it. Review ORB-26500 found that retiring an
entry an agent approved on instruction replaced the approval's instruction
with the retirement's, so `entry show --json` paired `approved_by` and the
approval command with the retirement's words: a removal presented as the
evidence for an approval.

### Decision

1. **A second field, `removal_instruction`**, holds the instruction an
   entry was retired or forgotten on. `instruction` is from format 18 only
   the instruction `approved_by` approved on, set exactly when `approved_by`
   is, and nothing later replaces it. The decoder refuses an `instruction`
   without `approved_by` and a `removal_instruction` on an entry that is
   neither retired nor forgotten.
2. **Store format 18.** The step 17→18 moves an older entry's `instruction`
   to `removal_instruction` when it has no `approved_by`; an approved entry
   keeps it as the approval's. A format-15 to format-17 approved entry already retired on
   instruction lost its approval's instruction then and cannot be told
   apart; its proposal still holds the approval's `instruction`.
3. **Forgetting blanks both quotes** and keeps both instructions' ids.
4. Format-14 to format-17 entries decode through typed YAML (`EntryV14`,
   `EntryV16`), like formats 10–13, so a local YAML tag reads as before (the
   same review found that bumping to 15 had sent format-14 entries through
   a JSON conversion that read `!local scribe` as a map; format 16's
   `EntryV14` already restored typed decoding, and a fixture test now pins
   it).

The alternative was to keep `instruction` as the latest act and add an
`approval_instruction`. Then a reader pairing `approved_by` with
`instruction`, as format 13 to 15 documented, would still read a retirement
as the approval's evidence.

### Consequences

- `entry show --json` and `entry list --json` gain `removal_instruction`; a
  retired or forgotten entry of Daniel's reports its instruction there and
  `instruction: null`, a change of meaning for that one case.
- A format-17 build refuses a store this build wrote (`store_too_new`).
- Cost: one more field, and a decoder rule tying `instruction` to
  `approved_by`.

## `#scribe` is an annotation, cataloged at the end of the turn

**Superseded by:** [Text Daniel pastes into his own turn is his](#text-daniel-pastes-into-his-own-turn-is-his) (in part: pasted content holds markers)

**Recorded:** 2026-11-21 · [ORB-26510] · **Overridable by Daniel** · approved 2026-11-21 ("Approve as proposed"); step 1 built ([ORB-26529], store format 22), steps 2 and 3 not built
**Refines:** [`#scribe` capture in 2_design.md §4](./2_design.md#4-scribe), [A claim carries a statement (§11.1)](./2_design.md#111-a-claim-carries-a-statement)
**Code anchors:** `crates/scribe-tools/src/marker.rs`; `crates/scribe-core/src/app/hook/annotation.rs` (current handoff, amended below)

**Superseded by:** [The consistency scan and Stop call no model](#the-consistency-scan-and-stop-call-no-model) (in part)

> In part (2026-11-24, [ORB-27911]): Stop calls no model:
> it hands each open marker to the agent with the `scribe entry add`
> command that records it, and records the marker `refused`
> `agent_handoff`. Detection, the submit echo and `marks.json` stay.

### Context

Daniel, chief's chat, 2026-11-21: "current scribe's inline command only
work as a standalone comment, i.e. it doesn't work when mixed into other
sentences. I think a better design is this: * when I am writing something,
I should be able to annotate scribe messages along side it. And the scribe
agent will read it, and surrounding subsequent and previous messages if
required, and catalog it accordingly. having to write a separate scribe
message is redundant. * no more verbatim captures on "#scribe <tag>:
<msg>". all entries should have short context/summary and verbatim
messages for citation. if I want to capture verbatim notes, then I could do
so manually."

The need is observed. Twice that day a `#scribe` inside a sentence was
missed and he typed it again on its own line (`idea-1`, `remind-2`).
`standard-2` holds "add below" as its content, because form 1 records the
words after the colon and the standard was below them. Of his 8 typed
entries, 7 are form 1 and 1 is an approval; forms 2 and 3 never wrote one.
Two of his unquoted mid-sentence `#scribe` tokens were talk about scribe,
not annotations, so a model has to tell them apart.

### Decision

A `#scribe` token anywhere in a typed turn, outside code, quotes,
blockquotes and pasted content, marks the turn
([2_design.md §14](./2_design.md#14-scribe-as-an-annotation)).
The prompt hook writes nothing for it and echoes that the turn is marked.
The same turn's `Stop` hook sends a bounded window (the 8 messages before,
the marked turn and the assistant's reply) to one Haiku call with a 30 s
budget. The model returns, per marker, either an entry (tag, statement,
subject, his verbatim quote and the message it comes from) or `none` with
a reason. Checked entries are written with author `daniel`, content the
statement, `quote` his span and `stated_by: {kind: scribe, name:
annotation}`, with no proposal. A word right after the marker that names a
tag is a hint the model must follow. Forms 1 to 3 fold into the marker,
and §4.3's referent call and guessed fallback go. Settling (form 4) stays a
whole-line, model-free command. A `marks.json` store document keeps each
marker's outcome, so nothing found and refusals are not retried, and a
model failure is retried at most 3 times. Existing entries are not
rewritten.

**Differences from his sketch and the chief's proposal, each named:**

1. **When it is written.** The chief's proposal said the echo comes one
   turn later. Stop runs at the end of the reply to the marked turn, so the
   entry and its echo come at the end of the same turn, with the reply
   already in the window.
2. **"Subsequent messages".** His sketch has scribe read later messages
   "if required". The design reads the reply after the marked turn but not
   his next turn. In both missed annotations what he pointed at was in the
   same turn. Reading his next turn is not built until seen.
3. **"No more verbatim captures".** Kept as he said for content: the
   content is always the statement. His words are never lost, because the
   `quote` holds them verbatim and `entry show` prints them. Whether a
   separate verbatim form is still wanted is put to him ("manually" is a
   question, §14.11).
4. **Settling verbs stay a command.** His sketch covers annotating, not
   settling; the chief's proposal kept them whole-line. They stay whole-line
   and model-free because they change records. A verb after a marker in a
   sentence is refused with a reason, not read by the model.
5. **A hint binds.** The chief's proposal let the model derive the tag. A
   tag word right after the marker is his choice and the model must use
   it; only an unhinted marker is classified.
6. **No tag found.** The chief's proposal asked for a choice between a
   refusal and an open proposal. The design echoes `none` with a reason and
   writes nothing: the marker is his consent to one entry, so a proposal
   would ask him to approve what he already said, and he can type it again
   with a hint.
7. **A durable outcome per marker.** Not in either: added so a `none` or a
   refusal is not sent to the model again at each Stop, and retries are
   bounded.
8. **Existing entries.** Left verbatim, with no model rewrite, as the chief
   proposed; put to him as a question.

### Alternatives

- **Catalog at submit**, in the prompt hook, as form 3 does today. The echo
  arrives before the reply. **Cost:** the prompt waits for the model call
  (up to its budget) on every marked turn, and the model cannot read the
  reply, which is where "this" often points.
- **Keep the line grammar and only widen detection** to a marker inside a
  sentence, recording the words after it verbatim. **Cost:** a marker in a
  sentence has no clear end, so the content would be a fragment like "what
  follows is an idea" or "add below", the problem `standard-2` already
  shows, and Daniel asked for statements.
- **Every unquoted token is a marker** with no `none` outcome. **Cost:** the
  two observed mentions would each have written an entry he did not mean,
  which he would have to retire.
- **An open proposal when the model is unsure.** **Cost:** he approves what
  he already marked, and the open queue (20 candidates waiting today) grows.

### Consequences

- A marked turn costs one Haiku call, at most 30 s at the end of the turn,
  with at most 3 attempts. Stop handles at most 2 marked turns per run.
- An entry's content is now the model's statement, so a weak or wrong
  statement is caught only when he reads the echo. His exact words stay in
  `quote`, and only spans inside it are credited to him.
- `models.referent` and the form 1 to 3 grammar are removed in step 2 of
  §14.9; a config that sets `models.referent` loads with a warning for the
  30-day compatibility window. Built 2026-11-21 ([ORB-26530]).
- One store format step adds `marks.json` and the `annotation` statement
  author.
- Cost: an unquoted mention spends a call and may still write an entry he
  did not mean; the content he sees is no longer his own sentence; and the
  turn ends up to 30 s later when it holds a marker.

## Tags are catchers, memory is a fixed synthesis, and the rest lives in one SQLite database (proposed)

**Recorded:** 2026-11-22 · [ORB-26640] · **Daniel's choice** ("your proposal sounds good", 2026-11-22). He confirms it when he approves the design.
**Would supersede, once approved:** [One Markdown file per record, metadata in YAML frontmatter](#one-markdown-file-per-record-metadata-in-yaml-frontmatter), [ask ranks in memory with no persisted index](#ask-ranks-in-memory-with-no-persisted-index) for messages, and the five sections and switches of [scribe keeps a descriptive memory the pass writes without approval](#scribe-keeps-a-descriptive-memory-the-pass-writes-without-approval). The task that lands each phase adds the `**Superseded by:**` line.
**Code anchors:** `crates/scribe-store/src/contract/tag.rs::CaptureRules`; `crates/scribe-store/src/driver/sqlite/mod.rs`; `crates/scribe-core/src/app/memory/mod.rs`

### Context

Daniel, chief's chat, 2026-11-22, after the pass wrote three memory items
that were not memory (`m-3`, a one-off "Run the requeue", kept as
`working`):

- "we need to keep things generic, without personalizing around me";
- "We need to draw a clearer distinction between tag entries and memory
  entries";
- "memory: no on/off and no customization for now. everyone gets the same
  shape";
- "just memory as files, and the rest (tags & session & audit log) in
  sqlite?"

Other facts behind the decision:

- Shipped code names him 494 times.
- `store/format.rs` holds 21 upgrade steps in 2,654 lines.
- The audit log has 1,296 lines.

### Decision

The full design is in [2_design.md §15](./2_design.md#15-catchers-claims-with-context-one-memory-shape-and-a-sqlite-store-proposed).

**Three record kinds.**

- A tag entry is a remark caught from a session, citing one quote. It lives
  in SQLite.
- Memory is a synthesis written as prose: `memory/profile.md`, `now/` and
  `milestones/` Markdown files. It has one fixed shape with no switches.
  `profile.md` is rebuilt by a weekly `scribe memory refresh` on a stronger
  model.
- A session is what happened, with its user turns. It lives in SQLite.

**Catchers and claims.**

- A tag is a catcher in `config.toml`: triggers, criteria and `not`, `from
  = user | assistant | both`, `route = propose | write`, and `max_open`.
- `preference` and `standard` ship.
- What scribe infers under a `propose` catcher is a claim. A claim carries
  a context paragraph and the verbatim quote.
- `scribe brief` is the one session-start page: the memory block that
  `scribe memory show` prints (Profile, Now, Milestones), then recent
  sessions, then open claims, with fixed caps and no model call. The
  `SessionStart` hook injects it, and a manual instruction runs it. There
  is no `memory overview` verb (Daniel, 2026-11-22: "yes, put it on both
  tasks"). Refined by [The brief raises a claim only on a linked open
  question](#the-brief-raises-a-claim-only-on-a-linked-open-question): the
  page no longer lists the open claims.

**Generic text.** Shipped text says "the user", with an optional `[user]
name`. The output contract stays fixed in code.

### Alternatives

- **Keep the Markdown store and add a messages index beside it.**
  - Cost: two persistence disciplines. That is the reason the store
    rejected SQLite in 2026-11, and it applies with more force once
    messages are stored. The lock, atomic-rewrite and upgrade code also
    stay.
- **Keep the five memory sections and fix only the `working` definition.**
  - Cost: `working` and `preferences` would still overlap.
  - The items would still be single quotes rather than a synthesis.
  - Daniel asked for no switches, and the switches would remain.
- **A new `approval` field on tags,** as the chief's proposal had.
  - Cost: it duplicates `route`, and allows combinations that mean nothing
    (2_design.md §15.10, item 1).

### Consequences

- The store stops being greppable and diffable, except for memory.
  - Cost: inspection goes through `scribe export` and the CLI.
- One new dependency, `rusqlite` with SQLite bundled.
  - Cost: a C build in CI, and a larger binary.
- A write and its audit row commit together, which closes the approval gap
  that `reapply_approved` repairs.
- Storing every typed turn of a switched-on session is new data.
  - Cost: it is redacted on write, owner-only, and deleted by forget, but it
    is still more of the user's words at rest than today.
- The profile job spends one stronger-model call a week.
  - Cost: about 120 s of `sonnet` per run, bounded by its input caps.

## Approved entries live in SQLite with a Markdown export (proposed)

**Recorded:** 2026-11-22 · [ORB-26640] · **Daniel's choice** (decision 1 of the accepted proposal)
**Code anchors:** `crates/scribe-store/src/repository/entry.rs`; `crates/scribe-store/src/store/export.rs`

### Context

Approved preferences are the records a user is most likely to want to read
and edit by hand. Today each one is a file, `entries/preferences/<id>.md`.

### Decision

**Option chosen:** entries live in the `entries` table, like every other
kind but memory. The read-only `scribe export --as markdown <dir>` writes
them in today's file shape. An entry is corrected through the CLI
(`entry update`, `retire`, `forget`), as today.

### Alternatives

- **Approved preferences stay as hand-editable Markdown files,** and only
  claims move to SQLite.
  - Cost: approval would then write a file and a row, which are two stores
    with no transaction across them. That is the gap that `reapply_approved`
    repairs today.
  - The lock and `write_atomic` code would stay alive for one kind.
  - A hand edit would bypass the audit trail.

### Consequences

- One transaction for approval, entry and audit.
- Cost: a user cannot open a preference in an editor. They read it with
  `entry show` or an export.

## `issue` is a catcher tag, not a record kind (proposed)

**Recorded:** 2026-11-22 · [ORB-26640] · **Daniel's choice**. It replaces decision 2 of the accepted proposal ("issue records and findings are agent-written kinds, not catchers: outside this redesign").
**Code anchors:** `crates/scribe/src/commands/issue.rs` at `cd69111b56cc` (historical issue commands); `crates/scribe-store/src/contract/tag.rs::CaptureRules`
**Would supersede, once approved:** [Claims carry a statement, tags carry capture rules, and issues are their own record](#claims-carry-a-statement-tags-carry-capture-rules-and-issues-are-their-own-record), for issues only

### Context

Store format 17 made issues a record kind of their own:

- `scribe issue add|occur|update|move|search|show|list|stats`;
- occurrences, and resolved and reopened states;
- a reserved `issue` tag whose route-`agent` triggers have the prompt hook
  ask the agent for a root cause.

Daniel, chief's chat, 2026-11-22, reading the `Records:` group of `scribe
--help`: "we are getting rid of "issue" correct? not sure why it shows up
as command. it should be a tag".

Measured on the Mac store the same day: no issue record exists, and the
audit log holds one issue trigger fire.

### Decision

**Option chosen:** `issue` is a tag.

- The record kind, its CLI, `issue stats`, the hook's root-cause line,
  `#scribe forget <issue-id>` and `record search --kind issue` are removed.
- An incident is caught by a catcher like any other remark.
- `issue` ships as an **example** catcher (`from = "both"`, `route =
  "write"`, [2_design.md §15.2](./2_design.md#152-tags-are-catchers)), not
  as a default. The defaults stay `preference` and `standard`. Daniel,
  asked "Should `issue` ship as a third default tag?", answered "No,
  example only" (2026-11-22).
- Any stored issue becomes one `issue` entry, model-free (2_design.md
  §15.11).
- It is a breaking CLI change, so it lands in phase 2 with the approved
  design, never before.
- Agent notes (`scribe entry add`) and stored `finding` entries are
  unchanged: `finding` is already a tag.

**2026-11-29 update:** Daniel said, "I think "rule" can be a good default tag in scribe". The shipped catchers are now `preference`, `standard`, and `rule` (alias `rules`); `issue` remains an example. `rule` uses the same capture settings as `standard`. An existing store tag `rules` with alias `rule` wins over the unmodified shipped definition so its entries remain accessible.

### Alternatives

- **Keep issue records outside the redesign,** as the accepted proposal
  had.
  - Cost: a second capture path (route `agent`), a reserved name, eight
    verbs and a record kind with its own file format and audit fields, all
    kept for zero records.
- **Ship `issue` as a third default catcher.**
  - Cost: it goes against the defaults Daniel named.
  - An assistant-reading collector fires on every debugging session of
    every user.

### Consequences

- The catcher schema has two routes, both written by scribe, and no
  reserved tag.
- Cost: the same failure seen twice is two entries, not one issue with two
  occurrences.
- Cost: an issue has no resolved or reopened state.
- Cost: there are no precision statistics for the trigger.
- Cost: a config that sets `[tags.issue.capture]` with route `agent` loads
  with a warning for the 30-day window, and is then refused.

> **Updated 2026-11-26 ([ORB-28931]):** Under STD-14@1 §§R1–R2 (no release tag),
> `route = "agent"` (and `[tags.issue.capture]` without `from` and `route`) is
> refused as `config_invalid` rather than warned.

## The store keeps only the assistant turns a claim cites (proposed)

**Recorded:** 2026-11-22 · [ORB-26640] · **Daniel's choice** (decision 3 of the accepted proposal)
**Code anchors:** `crates/scribe-store/src/contract/proposal.rs::EntryCandidate`; `crates/scribe-core/src/app/proposal/rule/candidate.rs`

### Context

The `messages` table stores the user's typed turns of switched-on sessions.
A catcher with `from = "assistant"` cites an assistant turn, and that quote
must stay checkable after the provider transcript is gone.

### Decision

**Option chosen:** the only assistant turns stored are those a claim or a
collected entry cites (`role = assistant`). No other assistant message is
stored.

### Alternatives

- **Store every assistant message** of a switched-on session.
  - Cost: several times the volume of user text (assistant turns are
    longer), all of it model output, which is not the user's words.
  - More to redact and to forget.
  - Nothing yet reads it.

### Consequences

- `ask` and search cover the user's words and the cited assistant turns
  only.
- Cost: an answer that needs what the assistant said elsewhere in the
  session reads the segment summaries, or the transcript while it exists.

## Search is a top-level verb

**Recorded:** 2026-11-22 · [ORB-26646] · **Daniel's choice** (2026-11-21)
**Paths:** `crates/scribe/src/command/search.rs`, `crates/scribe/src/help.rs`

### Context

`scribe record search` was the only verb under the `record` noun. The noun
existed only to satisfy STD-01 §R1 (`<tool> <noun> <verb>`). The search
spans every kind of stored record (entries, sessions, issues; `--kind`
narrows it), so it never named one resource. Daniel: "I would say just use
`scribe search`, no need for alias." and "in orbit, we also have `orbit
update`, `orbit search` etc. can you adjust the standard?"

### Decision

- The command is `scribe search`, a top-level verb, with the same
  arguments, flags, ranking, output (`--json` included) and exit codes.
- The `record` noun is removed with no alias: `scribe record search` is an
  unknown command (exit 2). STD-01 §R35's keep-for-one-release rule names
  flags and config keys, not commands; the removal is recorded in the
  changelog as a breaking change.
- **Deviation from `STD-01@2 §R1`**, which says one tool must not mix
  `<tool> <verb>` with `<tool> <noun> <verb>`. Scope: `scribe search` only.
  Every other command keeps the noun-first order, including
  `scribe issue search` (one resource) and `scribe question ask`. The
  matching change to §R1 is scribe entry `standard-5`, in the standards
  intake; when the canon admits a cross-resource verb, this deviation ends.

### Alternatives

- **Keep `record search`.** Cost: a noun that names no resource, kept only
  for the grammar rule.
- **Add `scribe search` and keep `record search` as an alias.** Cost: two
  spellings of one command; Daniel said no alias.

### Consequences

- Cost: callers outside this repository that run `scribe record search` fail
  with a usage error until they change; a separate task updates the umbrella's.
- Cost: `scribe search` is a standing deviation from `STD-01@2 §R1` until the
  canon admits a cross-resource verb.

## Format 23 renames JSON fields and a code without aliases

**Recorded:** 2026-11-22 · [ORB-26709] · **Daniel's choice** (design §15.8,
part of the §15 proposal he accepted, [ORB-26640]; shipped in PR #133 under
[ORB-26650])
**Code anchors:** `crates/scribe/src/output/transcript.rs::TranscriptPayload`; `crates/scribe-store/src/error.rs::WriteRefusal`; `crates/scribe-store/src/contract/record.rs::AuthorKind`

### Context

Format 23 renamed machine output: the `transcript list` and `transcript show`
JSON keys `daniel_turns` and `daniel_first_turns`, the error code
`daniel_only`, and the author `kind` and `name` values `daniel`. STD-01@2
§R10 makes renaming a field a breaking change, and the workspace guide says
`--json` names are contracts. The change was recorded only in
`specs/output-contract.md`, not as a deviation from §R10 here; the review in
[ORB-26670] found the gap.

### Decision

A deviation from **STD-01@2 §R10** for format 23, with this scope:

- JSON keys `daniel_turns` → `user_turns` and `daniel_first_turns` →
  `user_first_turns` in `transcript list --json` and `transcript show --json`.
- Error code `daniel_only` → `user_only`, returned when an agent write
  touches the user's own entries.
- Author values `kind: daniel` → `kind: user` and `name: daniel` →
  `name: user`, in every `--json` record that carries an author.
- Human labels, outside the machine contract: the `USER_TURNS` table header
  and the `user_turns` and `user_first_turns` labels in `show`'s table form.
  Plain output has no header and prints one line per record, so R9's piped
  form carries none of them.
- `daniel_asked` → `user_asked`: `specs/output-contract.md` names this
  issue-occurrence label, but no `asked` label exists in the code at this
  HEAD, so neither spelling is printed. It is listed so the rename is on
  record.

No alias. The old keys, code and author values are not emitted beside the
new ones, for three reasons:

1. §15.8 says "Nothing shipped names a person." An alias would put
   `daniel_turns` back into every transcript payload.
2. No release has shipped: there is no tag, and the CHANGELOG has only
   `Unreleased`. The names become stable at the first release, the same rule
   the list envelope recorded under [ORB-13134] follows.
3. The only readers, the skill and the tmux popup, changed in the same
   package. A search of the repository at this HEAD finds no old key, code or
   author value in output code, the plugin or the skill; the only code hit is
   a test function's name.

A second deviation, from **STD-01@2 §R35**, covers one accepted value.
`--author-kind daniel` and the stored `daniel` author stay accepted, as a clap
value alias (`crates/scribe/src/command/entry/mod.rs`,
`crates/scribe/src/command/proposal.rs`) and a serde alias
(`crates/scribe-core/src/record.rs`), and they print nothing. R35 requires a
stderr warning on use of a renamed flag or config key; an accepted value is
named in R35 only as a breaking change, so this silent alias is recorded here
rather than justified as a warning. The config key
`[tags.<tag>.capture] from = "daniel"` does warn, as deprecated, and is read
for a 30-day window (`crates/scribe-core/src/config.rs`).

**Superseded by:** [Scribe adopts STD-02@10, STD-12@4 and STD-14@1 at canon 663451f](#scribe-adopts-std-0210-std-124-and-std-141-at-canon-663451f) (in part)

> In part (2026-11-26, [ORB-28931]): Under STD-14@1 §§R1–R2 (no
> release tag), the `--author-kind daniel` clap aliases
> (`crates/scribe/src/command/entry/mod.rs`, `crates/scribe/src/command/proposal.rs`)
> and `[tags.<tag>.capture] from = "daniel"`
> (`crates/scribe-store/src/contract/tag.rs`,
> `crates/scribe-core/src/config/tag.rs`) are retired and refused as usage
> errors or `config_invalid`. Stored `daniel` author values (`AuthorKind` serde
> alias and `StoredAuthor` in `crates/scribe-store/src/contract/record.rs`) and
> `AuthorName::current`/`is_reserved` remain intact for persisted provenance and
> Daniel's actor identity.

### Alternatives

- **Emit the old names beside the new ones.** Keeps any script working, but
  puts the personal name back into the machine contract that §15.8 removes,
  and keeps the names until a release that has not happened. Rejected.
- **Record the deviation (chosen).** Costs silent breakage for any script
  written against the old names.

### Consequences

- Cost: a script that reads `.daniel_turns` gets `null`, and one that matches
  `daniel_only` finds nothing, with no warning. None is known to exist.
- From the first release these names are frozen; a later rename is a breaking
  change under §R10 and needs an alias path.
- The S14 rows in `2_design.md` keep the old keys as provenance, as §15.8
  allows. `specs/output-contract.md` is the current contract.

## Typed project-group consent

**Code anchors:** `crates/scribe/src/command/hook/group_add.rs`, `crates/scribe-core/src/app/group/turn.rs::typed_turns` (the earlier `command/hook/group_turn.rs` forwarder was removed in [ORB-41987])

Daniel asked to keep project sessions together: “I would like to keep different groups by projects. I have an on-going water-economy project, and I want all the sessions stored there.” On 2026-11-23, when offered a typed `/scribe group <slug>` that creates and enrols, terminal group commands, and retained membership after refresh, he answered “sounds good” (chief's chat, ORB-26869). The typed line itself consents to creation and membership; agent `group open` still requires a verbatim quote. Non-typed prompts do not consent. Daniel also answered “No, one group” to membership in two groups; a session already in a group must leave before joining another.

The terminal group commands in that “sounds good” are superseded. They conflicted with the [attribution decision](#daniel-writes-only-through-his-typed-prompt-agent-names-are-attribution) of [ORB-24030], which refuses every CLI path that records `{kind: daniel}` because agents and Daniel run as the same Unix user, and the three-line summary he agreed to did not name the conflict. On 2026-11-23 at 03:03Z (chief's chat, ORB-26869) he chose “A: typed lines only”. Past sessions join a project group through a typed `/scribe group add <slug> <session-id>...` line, read by the prompt hook with the same typed-turn check as `/scribe group <slug>` (ORB-27114), and there is no terminal route. The line creates the group when absent and adds only named sessions; it includes the session where the line is typed only when that session's ID is explicitly named. When a named session has a transcript on disk, the hook reads it through the checked transcript path and stores its typed turns; when no transcript exists, it adds membership only. A present transcript that fails verification or cannot be read refuses the whole line before membership is written, rather than being treated as absent. An unreadable Codex or Antigravity transcript also refuses the line. Claude Code skips lines that are not valid JSON, so a transcript with no parseable lines can still be added with zero typed turns. A named session already in another group also refuses the whole line, because Daniel's “No, one group” is settled. It is audited with ids only.

Alternatives: terminal group commands (the first reading of “sounds good”) and
membership in two groups. Both are rejected above, on Daniel's “A: typed lines
only” and “No, one group”.

Cost: there is no terminal route, so only a typed `/scribe group add <slug>
<session-id>...` line joins past sessions to a group; one named session with a
transcript that fails verification, or one already in another group, refuses
the whole line.

## Receipts are versioned before they are parsed

**Code anchors:** `crates/scribe-core/src/app/init/install.rs`

The init receipt gained `skill_files` in ORB-27143 and kept `format: 1`. A
binary that reads the receipt with a struct denying unknown fields therefore
refused a project another binary had initialized with the generic
`invalid installation receipt`. The receipt is now format 2 and always carries
the bundled skill digests. Readers check the format before they check the
shape: formats 1 and 2 are read, any other format is refused as
`unsupported installation receipt format` even when it carries unknown fields,
and format 1 receipts upgrade in place (ORB-27179).

This fixes readers built after this change. A binary built before ORB-27143
still parses the receipt first, so it rejects the top-level `skill_files` key
as invalid before it reads `format`. Only moving the digests out of the receipt
would change that, for example into a sidecar file the older binary never reads.
That is not done here, and it is Daniel's call, since it splits the ownership
record across two files.

### Alternatives

- **Sidecar for the skill digests.** The receipt keeps the format 1 shape, so an
  older binary reports the format. Rejected for now: one ownership record is
  simpler to preflight and to reason about. Reopen it if pre-ORB-27143 binaries
  stay in use.
- **Tolerate unknown fields in the receipt.** Helps only readers built after
  this change. It does not reach the pre-ORB-27143 binary, which denies unknown
  fields, so it was not enough alone.

### Consequences

- Cost: a project initialized by this binary and then run by a pre-ORB-27143
  binary still gets `invalid installation receipt`. The workaround is to run the
  current binary for that project.
- A future receipt format is refused as unsupported without being parsed as a
  receipt of this format.

## A typed turn authorizes permanent session deletion

**Recorded:** 2026-11-23 · [ORB-27121] · **Overridable by Daniel**

### Context

Daniel said in the chief's chat on [ORB-26869] (`ws_constellation`) at
02:30 UTC, “I think we should allow deletion - if a user wants to delete its
own session, then we should respect it.” At 03:03 UTC he chose the route,
“A: typed lines only”.

**Code anchors:** `crates/scribe-core/src/app/proposal/verb.rs::forget_session`; `crates/scribe-core/src/app/entry/erase.rs::erase_session_documents`

### Decision

Extend the existing typed `#scribe forget <session-id>` line so scribe
erases the session record and its stored sources. The proposed terminal
route with an explicit confirmation was also considered. [ORB-24030]
continues to reserve Daniel's identity to verified typed turns. Session
deletion has no CLI route.

### Consequences

- The tombstone reserves the session ids. Handoffs, group turns and
  source occurrences are erased. Daniel's approved entries stay with a
  deleted source marker, and he can forget each entry by its own id.
- The hook tells Daniel that the provider transcript was left untouched.
- Cost: Daniel must type the line in an interactive provider session. A
  restored backup outside the live store has its own copy of the data.

## The current holder of the opener's seat may close a group

**Recorded:** 2026-11-23 · [ORB-27567] · **Overridable by Daniel**
**Superseded by:** [A linked close records Formation's handoff, and only a proved clear passes the close on](#a-linked-close-records-formations-handoff-and-only-a-proved-clear-passes-the-close-on) (in part, 2026-12-29, [ORB-42772])
**Code anchors:** `crates/scribe-core/src/app/group/rule.rs::GroupCloser`; `crates/scribe-core/src/app/group/verb/close.rs`.
**Principles:** CP-1 over CP-4: keep closing gated by consent-checked membership rather than opening an unauthenticated terminal close, while unblocking groups whose opener transcript had been replaced on its seat.

### Context

`group close` compared the caller with the recorded opener's exact session id.
A formation chief's session was cleared and its successor took the same seat,
joined with `--replace` on Daniel's word. The successor was not the opener,
and a terminal has no session id, so nobody could close the group and the
next brief kept showing it as `Still open.` (friction F2026-11-025).

### Decision

Two callers may close a group: the opener itself, and the newest transcript
of the seat whose chain contains the opener. A clear-ancestry-only rule would
not cover the observed case, because that successor joined with `--replace`
rather than through a verified `via: clear` edge. A seat replacement already
needs Daniel's typed word or a verified clear predecessor
([2_design.md](./2_design.md), "Joining and correcting membership"), so the
seat chain is consent-checked. The check stays an accident guard. A typed
`/scribe group close` line was not added.

### Consequences

- An unrelated session, a member of another seat, a replaced (non-newest)
  transcript of the opener's seat, a session that left the seat, and any
  session when the opener holds no seat (other than the opener) are still
  refused with `group_membership`, before the closed check, so an
  unauthorized caller on a closed group is refused rather than told the group
  is already closed.
- The failure audit, its `group_membership` code and the ids-only audit lines
  are unchanged.
- Cost: whoever takes the opener's seat gains the power to close, and an
  opener that never took a seat or left its seat cannot hand closing to a
  successor.

## A group member is captured until it leaves, and only a clear moves capture on

**Recorded:** 2026-12-29 · [ORB-42771], part of [ORB-42669]
**Refines:** "The current holder of the opener's seat may close a group": a chain grows only by a verified clear, so a new chat gains no right to close by joining.
**Code anchors:** `crates/scribe-store/src/repository/group/membership.rs::active`; `crates/scribe-core/src/app/group/verb.rs::join_group`; `crates/scribe-core/src/app/group/verb.rs::inherit_seat`
**Principles:** CP-1, CP-3, CP-7: only that single verified predecessor hands capture on, in one transaction with its audit record and with the predecessor's end stored, so a departure never revives a displaced member; every join adds the same member and `--as`, `--role` and `--replace` change nothing, so one group holds one capture rule and Scribe keeps no second roster beside Formation's. CP-1 over CP-4: a chat that handed its Formation seat over stays captured until it leaves or the group closes, and a takeover chat needs the user's typed close to close, because inferring or widening capture would risk storing turns no verified clear proved.

### Context

Scribe captured only the current holder of a seat, so each join with
`--replace` was a second roster decision beside Formation's, and a holder that
left handed capture back to the session it had displaced. The approved
[session label design](specs/session-labels.md) keeps labels in Scribe and
the roster in Formation.

### Decision

Every join adds its own member. `--as`, `--role` and `--replace` change
nothing. An active member is captured until it leaves or the group closes. Only
the single `via: clear` predecessor in a session's own opening record hands
capture on, in one transaction with its audit record. The predecessor's end is
stored (`group_members.ended`, schema version 40), so no departure revives it.
Members displaced under the old rule stay displaced: a later row in their chain
says so, and the end is written when that row goes. No old row is converted.

### Alternatives

- **Keep honouring `--as` until callers switch.** Rejected: one group would
  hold two capture rules.
- **Refuse `--replace`.** Rejected: a caller that still passes it would lose its
  join. It is ignored with a notice that nobody was removed.
- **Derive the end from the chain alone.** Rejected: removing the later row
  makes the earlier one the newest again, which is how it came back.
- **Fill the successor's turns typed before the hook read the edge.** Rejected:
  the design starts it at the verified boundary. An explicit `group join` stores
  them.

### Consequences

- Handing a Formation seat to another chat leaves the former chat captured. Join
  and open say so.
- Cost: what the user types in a chat that handed its work over is stored until
  that chat leaves, which erases its group-only turns, or the group closes.
- Cost: a new chat that takes over from the opener needs the user's typed close
  instruction; joining no longer grants the close.
- A build before schema version 40 refuses the store, so it cannot revive a
  member whose end is stored.

## A linked close records Formation's handoff, and only a proved clear passes the close on

**Recorded:** 2026-12-29 · [ORB-42772], part of [ORB-42669]
**Supersedes in part:** "The current holder of the opener's seat may close a group": holding the seat no longer grants the close.
**Code anchors:** `crates/scribe-core/src/app/group/verb/close.rs::link`; `crates/scribe-store/src/repository/group/close.rs::continues_opener`; `crates/scribe-store/src/contract/group.rs::FormationHandoff`
**Principles:** CP-1, CP-3, CP-7: the end of capture, the reference and the audit record commit together, a recorded reference never changes, and a session no verified clear proves is refused; one rule decides who may close and who may supply a missing reference; Formation keeps the handoff and Scribe only its identifiers. CP-1 over CP-4: a session cleared under an older build needs the user's typed line, because its store cannot tell that clear from a replacement.

### Context

A Scribe group opened for a Formation shift ended with a second closing account
beside Formation's handoff. The approved
[session label design](specs/session-labels.md) keeps that handoff in Formation
and asks Scribe for a reference to it, stored with the end of capture. It also
limits the close to the opener, its verified continuation and a typed
instruction. The store could not tell a verified clear from a `--replace` made
by an older build.

### Decision

`group close <id> --formation-handoff <group>@<revision>` closes the group and
records the reference in one transaction with the audit record. Formation
freezes one handoff per closed group, so its group id and final revision name
it. Scribe checks the shape and that the group is its own id, and calls nothing.
A closed group without a reference takes one from the same callers; a recorded
one never changes. No link exists before the close, and none is shown as
missing.

A verified clear marks the member it appends (`group_members.cleared`, schema
version 41). A session closes for the opener only when every step back to it
carries that mark. Rows from older builds carry none.

### Alternatives

- **Two options, one per identifier.** Rejected: a call could give half a link.
- **Ask Formation whether the handoff exists.** Rejected: either tool must work
  without the other, and a Scribe command would run another program.
- **Store the link when the group is opened.** Rejected: the design has none
  before the close, and an unused link would need a pending state.
- **Prove an old chain from the transcripts at close.** Rejected: the sessions
  between may be gone from the disk, and the typed instruction already covers
  the case.
- **Trust every row of an old chain.** Rejected: it lets a replacement close.

### Consequences

- Cost: a wrong revision of the right group is stored as given and cannot be
  corrected. The group part still names the right Formation group, which has
  only one handoff.
- Cost: a session cleared from the opener under an older build needs the user's
  typed line to close, once per such group.
- A build before schema version 41 refuses the store. The two columns appear in
  the JSONL export, so `FORMAT` moves to 35.

## Claude transcripts writable by another user are refused

**Recorded:** 2026-11-23 · [ORB-27571] · **Overridable by Daniel**

### Context

STD-05@1 §R9 requires state that grants authority to be owned by the current
user and not group- or world-writable. The transcript provenance check
([2_design.md §4.1](./2_design.md#41-detection)) tested the
owner but not the mode, so a transcript another user could write still passed
as the record of Daniel's own turns. The Codex rollout read already refused a
group- or other-writable file, but its path preflight did not.

**Code anchors:** `crates/scribe-tools/src/transcript/mod.rs::private_to_this_user`

### Decision

On Unix, every provenance decision on a Claude transcript refuses a file with a
group or other write bit, as well as a file another uid owns. The path
preflight, the open-handle check and each handle read make the same decision.
The Codex rollout check uses the same rule, so its preflight refuses a
writable rollout too. Read bits are not refused.

### Consequences

- Claude Code creates transcripts owner-only (`0600`), also under a
  group-writable umask, so the refusal reaches only a transcript that someone
  made writable.
- Test fixtures that write transcripts set the mode explicitly, so the tests do
  not depend on the process umask.
- Cost: this is an accident guard (STD-05@1 §R5). A process running as the same
  user can still write a transcript it owns.

## A quoted request may close a group from any session

**Recorded:** 2026-11-23 · [ORB-27597] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/group/rule.rs::GroupConsent`; `crates/scribe-core/src/app/group/close.rs`.

### Context

[ORB-27567] lets the opener and the newest transcript of its seat close a
group. When every transcript of that seat has ended, no running session can
close the group. The only route left is a session with no seat joining the
opener's seat with `--replace`, and a formation chief already holds its own
seat, so it cannot. Only a throwaway session could close `g-1` then (friction
F2026-11-025).

### Decision

`scribe group close <id> --quote '<span>'` closes the group for a caller that
holds no seat in it when `<span>` is a verbatim span of the user's own typed
turn in the calling session, contains the whole canonical `g-<n>` id, and is at
least eight characters long after normalization. The check is the consent
`group open` takes (`GroupConsent::verify`), plus the id, so a quote about another
group does not serve. The quote is Daniel's explicit ask, which satisfies the
accident guard. The caller takes no seat, and the seat rule is not widened.
Without `--quote` the closer rule is unchanged. The quote is verified for every
caller, so a refused quote fails even for the opener. A typed `/scribe group
close` line was not added.

### Consequences

- A span found only in a cross-session message or an `isMeta` line, a span not
  typed in the calling session, and a span that does not name the group are
  refused before any model call and leave the group unchanged. They record a
  failure audit with `quote_not_found` or `group_membership`.
- The success audit's `instruction_message` names the consenting message uuid,
  as `open` does. The audit and the store keep ids only, never the quote text.
- A retry returns the closed record with no second model call, and verifies the
  quote first. A retry whose quoted transcript is missing or fails the
  provenance check is refused with `quote_not_found`, although the group is
  closed. A retry, or a first attempt, whose transcript cannot be found or read
  because of an I/O failure (an unreadable transcript directory or file) is
  refused with `io_error`, which names the path and the operating-system error
  and is the failure audit's code. A valid request is not told its evidence is
  absent when the host could not look. Neither outcome calls the model or
  changes the group.
- The closer's own transcript check before the model call follows the same
  split: missing or refused evidence is `group_membership`, an I/O failure is
  `io_error`.
- The consent is bound to the canonical `g-<n>` id and to closing. The command
  resolves the id or slug once, and the store checks the binding at the first
  check and again before the commit, so consent for another group, consent to
  open, or a slug reused after a close cannot close a replacement group.
- Cost: the power to close reaches any session the user quotes into, not only
  the opener's seat chain. Only a typed quote grants it, so a session cannot
  close a group on its own word.

### Alternative

Require a throwaway session to join the opener’s seat with `--replace`. That
adds a seat change solely to close a group whose opener has ended.

## A member is captured from the start of its own session

**Recorded:** 2026-11-23 · [ORB-27633] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-core/src/app/group/verb.rs::open_group`, `crates/scribe-core/src/app/group/verb.rs::join_group`, `crates/scribe-core/src/app/group/turn.rs::typed_turns` (the separate `group/verb/capture.rs::backfill_group_turns` path was removed in [ORB-38975]).

### Context

A member with no capture cursor held its join time as the cutoff, so nothing it
typed before its seat existed was stored: the `/formation …` line that starts a
formation day, typed before `group open`, and every line a session typed before
it joined. In g-3 the chief's first stored message was 21:43:11Z, after the
21:22Z `/formation` line and the 21:36Z grant line that opened the group, and
g-1 lacked Daniel's 2026-11-22T22:57:33Z decision in session 3f19af58.

### Decision

Daniel chose option 1 of three, in the chief's chat at about 22:45Z on
2026-11-23 (ORB-27563): backfill from the session's start, on open and on join
(“let's go with that”). `group open` stores the opener's earlier typed turns and
`group join` the joining session's, by the rules every group capture uses:
Daniel's own typed turns of that session only, with no model call. The capture
cursor then takes over, so a later capture stores no turn twice and a retried
open or join stores nothing new. A clear successor that joins backfills its own
transcript only.

### Alternatives

- **Keep the join-time cutoff.** Rejected: the `/formation …` line and the
  grant line that opened g-3, and Daniel's decision in g-1, were never stored.
  Daniel chose option 1 of the three the chief offered.

### Consequences

- Cost: the consent a group takes now covers a member's typed turns from
  before the group, not only after its join.
- An opener's turns stored at open belong to no membership until it takes a
  seat, so group-scoped reads see them only then; `#scribe forget` erases them.
  An opener already in a group, or forgotten, stores none at open.
- The typed `/scribe group <slug>` join and clear-time seat inheritance are not
  backfilled; they keep the join-time cutoff.
- A join whose transcript is absent or fails its check still joins, with no
  earlier turns.
- `group join` stamps the join time from before the transcript is read, as
  `group add` does, so a join whose snapshot held no eligible turn (no cursor)
  still stores the first typed turn appended before the membership committed
  ([ORB-27644]). The typed `/scribe group <slug>` join keeps its cutoff.
- Until [ORB-42771] a displaced holder's seat could be restored; explicit
  `group backfill` kept a restored holder's restarted window: it stores
  no turn typed while a later member held the seat ([ORB-27668]).
- A store upgraded from version 17 marks every seat holder with a vanished
  later `position` as restarted (schema version 19). Version 17 wrote no mark
  for a restored seat, so an old row cannot be told from one never displaced.
  Marking a holder that was not restored only narrows its explicit backfill to
  turns dated since its join; missing a restored one would store a turn typed
  during its displacement without consent, so the upgrade accepts the false
  positive ([ORB-27709]).
- Cost: the typed `/scribe group <slug>` join and clear-time seat inheritance
  keep the join-time cutoff, so turns typed before them stay unstored.

## Decisions that outlive a task are scribe records, and open items wait for Daniel in scribe

**Recorded:** 2026-11-23 · [ORB-27638] · **Overridable by Daniel** · record and settling steps built ([ORB-27655], [ORB-27656])
**Standing rule:** Record decisions that outlive a task and open items in scribe; choices confined to one task remain on that task, and design choices remain in the repository decision log.

### Context

On 2026-11-20 scribe stopped shipping the `decisions` tag: a decision was
recorded on its Orbit task or in a `4_decisions.md`, and the store held no
`decisions` entries ([ORB-25980], "Decisions are recorded on their Orbit
task, not in a shipped tag"). Three days later Daniel could not pick out of
the chief's messages what was needed from him, and decisions with no task to
sit on (grants, standing rules for sessions, provider choices) lived in a
skill or a chat that scribe could not return. In the chief's chat on
2026-11-23 he asked to “add back "decision" tag” with rationale required,
and to "use scribe to record open items for me, with options and the
recommended one"; to the chief's design he said "File and trial". The trial
wrote 14 decisions and 6 open items in its first 15 minutes
([2_design.md §18.1](./2_design.md#181-what-the-trial-showed)).

### Decision

This supersedes [ORB-25980]'s decision for decisions that outlive one task,
and only that. `decision` and `open-item` ship as agent-written entry tags
with typed, checked fields ([2_design.md §18](./2_design.md#18-decisions-and-open-items)):

- A decision names who decided. Daniel's words, and his reason when he gave
  one, are verbatim quotes of his typed turns; an agent's decision requires a
  rationale; a reversal is a new decision that supersedes the old, and only
  Daniel can supersede his own.
- An open item is a choice with options and a recommendation, or an action
  that is his. It is `open`, `answered` (his words, where he typed them) or
  `closed` (carried out), and closing names the decision written for it or
  says none lasts. The brief lists open items and the session-start line
  counts them.
- An item and a decision are two linked records, not one that changes kind.

What of [ORB-25980] stands: a choice about one piece of work stays on its
Orbit task with his words quoted; a design decision stays in its
repository's `4_decisions.md`, with at most a pointer decision in scribe; the
session pass proposes no decisions. Orbit decision requests stay in Orbit,
and an answer recorded in scribe is not an approval in another session's
chat.

### Alternatives

- **One mechanism: an answered item becomes the decision** (the chief's
  design). Rejected: in the trial, open-item-6's answer set a new standing
  rule and was closed with no decision, and most decisions (decision-1, 3,
  10, 12, 13) had no item before them.
- **Keep the trial's convention**: store-registered tags and a skill-kept
  prose shape. Rejected: the shape drifted within the hour, `retired` meant
  both closed and withdrawn, and quotes of Daniel were never checked.
- **A record kind of its own**, outside entries. Rejected: entries already
  carry authors, quotes and their check, `superseded_by` and search;
  two optional objects on an entry cost one format step.
- **Keep [ORB-25980] and record standing choices as preferences.** Rejected:
  a preference needs his typed approval and binds every session; a grant or a
  rule for formation ranks is neither, and the trial's evidence is that he
  wants them findable with their options and reasons.

### Consequences

- Decisions and items are written on purpose by interactive sessions; a
  decision no session wrote is not in scribe.
- The standards plugin's decision intake moves to `design-decision`, so a
  `decision` entry never files a drafting task.
- Cost: every decision that outlives a task is written twice when it also
  has a task (the task comment and the record), the CLI grows two verbs and
  eight flags, and a quote of Daniel's that is not in a transcript on this
  host cannot be recorded here.

## Session aliases in piped output and the brief

**Code anchors:** `crates/scribe-store/src/contract/session.rs` (`set_aliases`); `docs/design/0-scribe/specs/output-contract.md` (group and session ids)

Daniel chose “Yes, s-<n> alias for open-item-7” after asking “can we only show first n letters of the session_id column?”. Piped session ids, the session-start brief and group show use the stable `s-<n>` where a sessions row exists (unless another known session's literal id equals that `s-<n>`, which resolves first; [ORB-36347]); otherwise they use the shortest unique prefix of at least eight characters, extended when it parses as a numeric alias (`s-<n>`) until it no longer parses as an alias, or the full provider id is reached, because row numbers resolve before prefixes. JSON and stored references retain the full provider id. This supersedes our earlier reading of STD-01@2 §R15 for piped session ids: the accepted alias is a complete, stable identifier, and keeps agent output concise.

Alternative: show the first n letters of the provider id, which is what Daniel
first asked. Not chosen: Daniel accepted the `s-<n>` alias instead.

Cost: piped output, the brief and `group show` no longer carry the full
provider id, so a consumer that needs it reads `--json`.

## A settings command's args are a value, not his words

**Recorded:** 2026-11-23 · [ORB-27684] · **Overridable by Daniel**

### Context

ORB-27564 and ORB-27611 made a slash command's `<command-args>` his typed words,
and the origin guard passes them. The desktop app writes a `/model` line, with
null origin fields, when another session calls `set_session_model` on that
session. Its args are the model id. `scribe group backfill g-3` stored
`claude-haiku-5-5` as a typed turn of a session Daniel never typed in. A typed
`/model` and the app's line carry the same fields, so origin cannot tell them
apart.

**Code anchors:** `crates/scribe-tools/src/marker.rs::slash_command_args`, `crates/scribe-tools/src/marker.rs::SETTINGS_COMMANDS`

### Decision

`slash_command_args` gives no args for the built-in settings commands
`/config`, `/effort`, `/fast`, `/model`, `/output-style` and `/permissions`.
Their args are a value written to a setting, whoever wrote the line. Such a line
is a synthetic command turn, as `/clear` is: conversation, but no turn. Every
reader of typed turns gets this from that one function: the Stop capture, group
join and backfill, the instruction check and the annotation pass. Args of other
commands, such as `/formation` and skills, are still his turns.

### Consequences

- A typed `/model`, `/effort`, `/fast`, `/output-style`, `/permissions` or
  `/config` is no longer a turn anywhere, and a `#scribe` marker in its args is
  not cataloged.
- An origin-refused settings line is no longer refused by the origin guard,
  because it is not a typed form. It stays in the conversation as `/clear` does,
  so it can set a transcript's first or last message time.
- Cost: a built-in value command that is not on the list still stores its args
  until it is added.

### Alternative

Treat settings-command arguments as typed words. App-generated model changes are
indistinguishable and would be stored as user turns.

## The file store's archives move into scribe.db once

**Recorded:** 2026-11-23 · [ORB-26657] · **Overridable by Daniel**

### Context

Phases 6–7 moved the file store into `scribe.db` and kept the old files in
`pre-sqlite-<date>/` (and converted issues in `pre-issue-<date>/`), never
deleted, so `#scribe forget` and `entry forget` had to erase from them. That
kept every file decoder, `format.rs` and its 21 upgrade steps alive for the
archives alone, and phase 8 was to drop them after a 30-day window. Daniel:
"go with option 1" (convert the archives into SQLite once, then remove the
decoders) and "no need for compatibility window. we haven't had any release
yet."

**Code anchors:** `crates/scribe-store/src/legacy/archive.rs`; `crates/scribe-store/src/legacy/import.rs::import_at_write`

### Decision

The archives become two tables of the store's own `scribe.db`: `archives`,
one row per imported directory, and `archive_records`, one row per file (per
line of an `audit.jsonl`) with its kind and the record as JSON. The import
decodes no record format: Markdown is kept as frontmatter and body, JSON as
itself, anything else as text. It runs at the first write, as the phase-6
move did, and on `store migrate`. It checks the count per kind, and it is
idempotent (an imported archive is only removed, never re-imported). After
the commit it removes the files. `forget` erases from the tables in its own
transaction, by field name, and keeps unrelated records and a legacy audit
line's audit fields. The decoders, `format.rs` and the file-store tests are
removed. A store whose records never moved is refused, not read.

### Alternatives

- Keep the decoders for the archives: the decoders and `UPGRADES` stay
  alive only so forget can read and rewrite files nothing else reads.
- A separate archive database: a second file to protect, back up and
  scrub, and a forget that spans two databases cannot commit once.
- Delete the archives without importing them: loses the only copy of the
  pre-migration text Daniel may still want to read or export.

### Consequences

- Nothing reads a format-22 file. A forget is one transaction with its
  archive scrub, so the archive-forget lock and the post-commit file
  rewrite are gone. A forget recorded while an archive was still files (a
  forgotten session, a `pending_archive_forgets` row) is replayed when
  that archive is imported.
- Format-24 `memory/m-<n>.md` items left in a store are archived unread
  (kind `other`) instead of migrated into working claims.
- A store still in files must be migrated with a phase 6–7 build first.
- The CLI's integration tests stage records with the test-only
  `Store::seed_records` (feature `test-support`) instead of writing files.
- Cost: `scribe export` does not write the archived records, so an export
  of a migrated store stays as it was; reading one takes SQL against
  `scribe.db`.

## ask, the Orbit task search and the tmux popup are removed

**Recorded:** 2026-11-24 · [ORB-27911] · **Daniel's direction**
**Code anchors:** `crates/scribe/src/command/mod.rs` `Command`; `crates/scribe-core/src/app/search/rule.rs` (the ranking `ask` shared); `plugin/.orbit-plugin/plugin.yaml` `spec.tools`

Supersedes [ask is the only tool advertised to agents](#ask-is-the-only-tool-advertised-to-agents),
[The plugin backend serves `ask` alone until S6](#the-plugin-backend-serves-ask-alone-until-s6)
and [`ask` reads Orbit tasks through `orbit tool run`](#ask-reads-orbit-tasks-through-orbit-tool-run),
[Humans browse scribe in a tmux popup over fzf](#humans-browse-scribe-in-a-tmux-popup-over-fzf),
and in part [ask ranks in memory with no persisted index](#ask-ranks-in-memory-with-no-persisted-index)
and [Haiku for capture-side work, a decision model for ask](#haiku-for-capture-side-work-a-decision-model-for-ask).

### Context

Daniel, 2026-11-24, in the chief's chat, as ORB-27911 records his words
(quoted on ORB-27563):

> "scribe should just be a cli tool, exposing tools for agents to
> query/update. Any operations that require agent invocations (e.g. session
> pass; delete \"ask\" entirely, not needed) should be executed as orbit
> jobs with agent_invoke activities, passing the transcript data or
> whatever."

> "delete tmux: codebases/scribe/crates/scribe/src/popup.sh,
> codebases/scribe/crates/scribe/src/popup.rs. this is just bad way to do
> things"

> "orbit operations codebases/scribe/crates/scribe/src/tasks.rs - why are
> we searching over orbit tasks?"

> "no, after seeing this mess of raw agent invocations I realized it must
> be go."

> "can you have capt start deleting agent stuff."

`ask` answered a question with a model call over ranked records and Orbit
tasks it fetched through `orbit tool run`; the tmux popup browsed the
store through fzf.

### Decision

Step 1 of ORB-27911 deletes `scribe ask`, `scribe question ask`, the
answering half of the domain's `ask` module, the `Tasks` port and its
Orbit adapter (`tasks.rs`), the plugin's `scribe.ask` tool with its
schemas, `orbit_tools` grant and `task_workspaces` setting, and the tmux
popup (in its own PR). The ranking `ask` shared with `scribe search`
moves to `search`, and the code that says whose words an entry holds to
`voice`, unchanged, so `scribe search` and every other surviving command
behave as before. Step 2 removes the remaining in-process model calls.

### Consequences

- scribe no longer calls Orbit, and the plugin advertises no tool to
  agents: agents query the store with the CLI (`search`, `entry`,
  `session`, `brief`).
- `[models] ask` stays as the group close summary's model, and
  `[instructions] ask` is accepted, checked and ignored, so existing
  `config.toml` files still load; both go with the model config in step 2.
- Cost: no command answers a question in prose with checked quotes; an
  agent reads the ranked records `search` returns and writes its own
  answer. The tests that exercised the ranking's project and topic
  narrowing through `ask` went with it.

### Alternative

Keep the model-backed `ask`, Orbit task adapter and tmux popup. That retains the agent invocation and extra surfaces Daniel directed the project to remove.

## The consistency scan and Stop call no model

**Superseded by:** [Scribe prepares and verifies model work that Orbit runs](#scribe-prepares-and-verifies-model-work-that-orbit-runs) (model config and routing)

**Recorded:** 2026-11-24 · [ORB-27911] · **Daniel's direction**
**Code anchors:** `crates/scribe-core/src/app/hook/annotation.rs` (`run`, `hints`); `crates/scribe-core/src/app/consistency/scan.rs` (`run`, historical; removed in [ORB-38979]); `crates/scribe-core/src/app/consistency/rule.rs` (`stale_candidates`, historical; removed in [ORB-38979])

Supersedes [Removal of the feature is the main deactivation route; age is a generous backstop](#removal-of-the-feature-is-the-main-deactivation-route-age-is-a-generous-backstop)
and [Removal evidence is Daniel-authored entries only](#removal-evidence-is-daniel-authored-entries-only),
and in part [`#scribe` is an annotation, cataloged at the end of the turn](#scribe-is-an-annotation-cataloged-at-the-end-of-the-turn)
and [An action entry's window is capped at 40 turns and 12,000 characters](#an-action-entrys-window-is-capped-at-40-turns-and-12000-characters).

> **Corrected 2026-11-24 ([ORB-28127]):** the report keeps the nine counters, always `0` or `[]`, instead of dropping them. This decision names the deletion but cites no deviation from STD-01@2 §R10, and that rule makes removing a `--json` field a breaking change. See `specs/output-contract.md`.

### Context

Daniel, 2026-11-24, as ORB-27911 records his words:

> "scribe should just be a cli tool, exposing tools for agents to
> query/update. Any operations that require agent invocations (e.g. session
> pass; delete \"ask\" entirely, not needed) should be executed as orbit
> jobs with agent_invoke activities, passing the transcript data or
> whatever."

> "no, after seeing this mess of raw agent invocations I realized it must
> be go."

> "can you have capt start deleting agent stuff."

Stop called a model (`models.annotation`) to catalog each `#scribe`
marker as Daniel's entry, retrying three times before giving up; the
consistency scan called one (`models.consistency`) to label entry pairs
and to judge whether a later entry of Daniel's removed a session's
feature.

### Decision

Step 2a of ORB-27911 removes both model steps. Stop hands each open
marker to the main agent in its reply's `additionalContext`, with the
`scribe entry add` command that records it with Daniel's quoted words
(`--tag` from the marker's hint, `--project`, `--topic`, and `--spoken`
unless the hinted tag is an action, evidence or handoff tag, which refuse
it). For Antigravity and Codex markers, the command also names `--provider antigravity`
or `--provider codex` respectively so quote verification reads the transcript that
supplied the marker. Stop records the
marker final as `refused` with code `agent_handoff`; a marker an older
scribe left `pending` is handed over at its next Stop. `scribe mark retry`
goes; `scribe mark list` stays, listing markers with no entry from scribe.
The scan keeps re-applying approvals, closing retired-tag candidates,
opening `stale` proposals and deactivating sessions by age; it drops pair
judging and the `removed` route, and its report drops the nine fields that
counted them. `[models]` and `[codex.models]` keep accepting and checking
their `annotation` and `consistency` keys, which name model ids and are
unused. `[instructions]` keeps accepting and checking its `annotation`,
`consistency` and `removal` keys, which name instruction texts and are
unused. `removal` is no model key: `[models]` and `[codex.models]` refuse
it as an unknown key, so a config that sets it there fails to load. Existing
`config.toml` files that set only the accepted keys still load.

### Alternatives

- **Keep the in-process model steps.** Rejected on Daniel's direction: scribe
  is a CLI tool, and any operation that needs an agent runs as an Orbit job.

### Consequences

- Cost: no supersession is detected: two entries that contradict both stay
  active until Daniel retires one. `supersedes` proposals opened before
  stay settleable.
- Cost: no session is deactivated because a later entry says its feature was
  removed; it ages out or is deactivated by hand.
- Cost: a marker under an action tag no longer captures the transcript window
  (§4.6); an entry the agent writes from a marker has none.
- Cost: whether the agent recorded a handed-over marker is not tracked:
  `mark list` keeps listing it.
- The session pass, catalog, rebuild, memory refresh and group close still
  call models; they wait for Daniel's direction on Orbit jobs.

## Session passes run as an Orbit job, not an in-process model call

**Recorded:** 2026-11-24 · [ORB-28142] · **Daniel's direction** (from [ORB-27911]; designed in [2_design.md §19](./2_design.md#19-replacing-the-five-model-callers-with-orbit-jobs-and-cli-primitives-approved))
**Code anchors:** `plugin/.orbit-plugin/jobs/session_pass.yaml`, `plugin/.orbit-plugin/activities/session_distill.yaml`, `plugin/.orbit-plugin/activities/session_pass_fail.yaml`, `crates/scribe/src/command/plugin.rs`
**Superseded by:** [Scribe runs its own agent work, confined with cw-sandbox](../worker/4_decisions.md#scribe-runs-its-own-agent-work-confined-with-cw-sandbox), for each provider once Scribe's own worker ships for it; until then this stands
**Supersedes in part:** [Session passes run from an Orbit routine, not a detached hook child](#session-passes-run-from-an-orbit-routine-not-a-detached-hook-child), [A failed pass stays due, and Daniel runs the pass by hand](#a-failed-pass-stays-due-and-daniel-runs-the-pass-by-hand) and [The routine tools start no unit after a deadline and audit inside the call](#the-routine-tools-start-no-unit-after-a-deadline-and-audit-inside-the-call): their rules stand, but the `scribe.session-pass` tool they describe is gone.

### Context

A session pass called a model from inside scribe: the `scribe.session-pass`
routine tool spawned `claude` or `codex` and applied the answer in one call.
The ORB-27911 direction is that scribe is a CLI tool for agents to query and
update, and that any operation that needs an agent runs as an Orbit job.

### Decision

The `scribe-session-pass` routine runs the `scribe-session-pass` job. Three
plugin tools carry scribe's side: `scribe.session-pass-prepare` picks the next
window and returns a sealed cursor and the prepared request;
`scribe.session-pass-apply` checks the answer and commits the window and its
audit row in one store transaction; `scribe.session-pass-fail` records backoff
when the provider step fails. The model step is an Orbit `agent_loop` activity
with no tools and no access to `scribe.db`. All verification (verbatim quotes,
redaction, sealed segments, the optimistic basis) stays in `apply`.
`scribe.session-pass` is removed. The cadence, the retry delay and the 50-second
start-by cutoff keep their rules, now carried by `prepare`.

### Alternatives

- **Keep the in-process model call.** Rejected on Daniel's direction: scribe
  starts no model and spawns no child process.
- **An `agent_invoke` activity.** Not available: Orbit removed agent invocation
  on 2026-11-07 ([ORB-20383]), so the job uses `agent_loop`, as
  [2_design.md §19.2](./2_design.md#192-core-split-deterministic-scribe-boundary-vs-orbit-agent_loop-jobs) records.

### Consequences

- Cost: no OS lock is held across the three steps. Correctness rests on
  `max_active_runs: 1` and optimistic checks in `scribe.db`, so a concurrent
  writer can make `apply` reject and retry a window.
- Cost: Orbit persists every step output, so a run is bounded to 25 windows and
  leaves the rest for the next 5-minute run.
- Cost: a host without Orbit cannot run an automated pass; it needs Orbit or an
  agent driving the prepare and apply verbs.

## The file layer is the cw-kit's cw-fs

**Recorded:** 2026-11-26 · ORB-28612
**Code anchors:** `crates/scribe-store/src/driver/file.rs`, `crates/scribe-core/src/app/init/install.rs`, `crates/scribe-tools/src/fs.rs::read_bounded_beneath`
**Supersedes in part:** the code anchors of [Store state is owner-only and checked on every load](#store-state-is-owner-only-and-checked-on-every-load), [Store state refuses any group or other mode bit](#store-state-refuses-any-group-or-other-mode-bit) and the entries that name `fsio.rs`: the rules they record stand; the mechanism moved.

### Context

`db/fsio.rs` (479 lines) held atomic write, never-replace create, the owner-only
checks, the advisory lock and the Finder-file rule. The cw-kit design
(constellation `docs/design/cw-kit/2_design.md`, §cw-fs)
took those mechanisms from scribe and four other projects into one crate,
pinned here at one satellites commit.

### Decision

scribe's store calls `cw-fs` and keeps no copy of a file mechanism. What stays
scribe's own, and why:

- **Read caps.** The kit reads only with a cap the caller states. The store's
  ordinary file reads are capped at 64 MiB for one record, document, stamp,
  memory file or config. Reads of one file in a legacy archive are capped at
  1 GiB (`driver/files.rs`), including an archived session transcript or
  `audit.jsonl`. The live root `audit.jsonl` is the kit's audit file, outside
  the store file reads.
- **The root may be a link** ([Store state is owner-only](#store-state-is-owner-only-and-checked-on-every-load)). The kit refuses a link at the
  directory it is asked about, so the store resolves a link at the root alone
  and asks the kit about the directory it names. Nothing inside the root is
  followed.
- **Project scaffold files** (`scribe init`) are read beneath the project root
  without following a link, and judged "not writable by others", not owner-only.
  The kit leaves descriptor-relative reads out and its read demands owner-only,
  so `read_bounded_beneath` and `inspect_owned` live on in `scribe-tools`' `fs.rs`
  beside `open_beneath`, which they now use.
- **Error codes.** The kit's errors become the store's own variants, each keeping
  its code and sentence; the three refusals scribe did not have (`store_not_regular`,
  `store_too_large`, `store_lock_reentrant`) are new codes.

### Alternatives

- **Keep `db/fsio.rs`.** Not chosen: the cw-kit design took those mechanisms
  from scribe and four other projects into one crate.
- **Adopt the kit's read and link rules as they are.** Not chosen: the kit
  demands a stated read cap, refuses a link at the directory it is asked about
  and leaves descriptor-relative reads out, so scribe keeps the root-link
  resolution and the project scaffold reads described above.

### Consequences

- Cost: the store depends on `cw-fs` at one pinned satellites commit, and moves
  only with that pin.
- A file over its cap is refused (`store_too_large`) where it was read whole.
- A store file that is a directory, FIFO or device is `store_not_regular`; it was
  accepted by the mode check and failed later as `io_error`.
- A thread that asks for a store lock it already holds is refused at once
  (`store_lock_reentrant`) where it waited out the lock wait (`store_locked`).
- A lock file with a second hard link is refused (`store_not_regular`).
- The holder of a timed-out lock is named only while its process is alive; the
  holder record in the lock file is one JSON line, not `pid N (label) since T`.
- `list` and `remove` check the directory they work in, so a directory inside the
  store open to group or other is refused by a listing that did not check it.

## Split large Rust modules where responsibilities diverge

**Recorded:** 2026-11-26 · ORB-28769
**Standard:** [STD-02@8 §R18](../../standards/STD-02-architecture-and-errors/STD-02.md#logging-contracts-and-size)
**Code anchors:** the files marked **Keep** in the table below, each over 800 lines by design (for example `crates/scribe-core/src/app/session/rebuild.rs` and `crates/scribe-core/src/app/session/pass/run/workflow.rs`)
**Principles:** CP-5, CP-6: each split or keep follows the subject a file owns, judged on measured line and method counts. CP-1 over CP-4: a Keep stays over 800 lines where its steps share an invariant, at the cost of a larger read for each reader.

### Context

The review started from the 20 non-test Rust sources above 800 lines identified
at `6c1be11`. The physical line counts below are from the delivery base
`d9bdf070`, which includes subsequent changes to group rows and the pass
workflow. R18 uses size to prompt a responsibility check.

### Decision

| Source | Base lines | Outcome and reason |
|---|---:|---|
| `crates/scribe/src/output/render.rs` | 2,222 | **Split.** `output/render/detail.rs` owns single-record output and the untruncated detail fields. Lists and command reports still use the shared row and formatting helpers in the parent, including the rows also used by plain detail output. |
| `crates/scribe/src/output/payload.rs` | 2,061 | **Split.** `output/payload/session.rs` owns session records, logs and handoffs. `output/payload/memory.rs` owns memory reads, rules and refresh results. The parent assembles these and the other payloads into the shared output enums. |
| `crates/scribe-store/src/db/mod.rs` | 1,229 | **Split.** `repository/messages.rs` now owns message row writes, deletion and FTS queries (slice 4). Connection setup, read-only fallback, WAL checkpointing and the append-only migration registry stay together in the database module. |
| Sessions (then `repository/sessions.rs`) | 1,223 | **Split.** `store/export.rs` owns export formats, table selection and target directory writes. The session repository keeps access to records, control, checkpoints and id resolution. |
| `crates/scribe-core/src/app/session/rebuild.rs` | 1,219 | **Keep.** Prepare, apply and finish share one checkpoint and transcript admission contract. The basis, digest and optimistic checks need to agree all the way through promotion. |
| `crates/scribe-core/src/app/session/pass/run/workflow.rs` | 1,203 | **Keep.** Selection, prepare, apply and fail implement one resumable pass protocol. Cursor validation, the prepared basis and cumulative tallies span the steps, which are reviewed together when resumption changes. |
| Groups (then `db/groups.rs`) | 1,165 | **Split in slice 6** of the [store layout](specs/store-layout.md#slices). `repository/groups/` holds the handle, roster, membership, close evidence and Claude capture together, with the same transaction boundaries. |
| `crates/scribe-core/src/config.rs` | 1,112 | **Split.** `config/tags.rs` owns `[tags]` deserialization, capture overrides and the collision rules for shipped names and aliases. The parent owns top-level config parsing and combines the resolved tables. |
| Session SQL (then `db/sessions.rs`) | 1,067 | **Split in slice 7** of the [store layout](specs/store-layout.md#slices). Record and control mapping, checkpoints and erasure live in `repository/sessions/`. The same parent id and transaction tie together header, log, links, terms, control, checkpoint and tombstone writes. |
| `crates/scribe-store/src/legacy/import.rs` | 1,042 | **Split.** `legacy/forget.rs` owns erasure and matching across imported archive rows. The import keeps directory discovery, decoding, counting and cleanup, and calls the same erasure code to replay pending forgets. |
| `crates/scribe-store/src/db/codec.rs` | 1,028 | **Split.** `db/codec/entry.rs` owns entry validation and its Markdown shape. The parent keeps the format probe and frontmatter handling shared by record codecs and stamps. |
| `crates/scribe-tools/src/transcript/parse.rs` | 988 | **Split.** `transcript/attribution.rs` owns path mention counts and project selection, which operate on transcript bytes independently of message decoding. Parsing and survey keep the same borrowed line shapes, typed-turn checks and replay handling. |
| Memory repository | 962 | **Split in slice 8** of the [store layout](specs/store-layout.md#slices). `repository/memory/files.rs` keeps path validation shared by reads and recovery. `repository/memory/write.rs` owns staging and journal replay, and `repository/memory/rows.rs` owns SQL and row mapping. |
| `crates/scribe-core/src/app/search/rule.rs` | 956 | **Keep.** The record ranking pipeline and the already-ranked FTS message path share the query scope, hit shape and snippet rules. Keeping visibility, filters and hit assembly together makes it possible to check that both paths apply the same scope. |
| `crates/scribe-store/src/repository/document.rs` | 913 | **Keep.** The tables use the same field-to-column mapping and object reconstruction. Schema and row operations are reviewed together for entries, claims, tags, marks, pickups and audit so compatibility checks cover the actual records read and written. |
| `crates/scribe-core/src/app/entry/rule.rs` | 880 | **Split.** `apps/entry/rules/records.rs` owns decision and open-item field validation and updates. It uses the base entry text checks that also serve ordinary entries. |
| `crates/scribe-core/src/app/session/pass/run.rs` | 866 | **Keep.** The pass and catalog workflows use one window job for transcript reads, window writes, limits and tallies. Those helpers act on the same per-session job state. The workflow protocol already has its own child module. |
| `crates/scribe-tools/src/session_distill.rs` | 850 | **Keep.** Prompt assembly, request fields and answer types describe the same distillation exchange. Keeping them together makes it possible to review what a model sees against the fields its answer must supply. Answer validation already lives in `session_distill/check.rs`. |
| `crates/scribe-store/src/contract/entry.rs` | 835 | **Keep.** Entry ids, provenance, persisted fields and construction describe the same record contract. Decision and open-item shapes already have a child module. |
| `crates/scribe-core/src/app/entry/verb.rs` | 815 | **Keep.** The 12 entry verbs apply write rules under the same transaction and use the same provenance, cross-record link and erasure checks. Per-command and pure-rule code already live outside the transaction verbs. |

### Type and module measurements

A Rust syntax-tree inventory followed the module trees of the four workspace
crate roots, covering 243 production source files at the base and 253 after
the splits. It omitted unit and integration tests and `test-support`-only
declarations. It counted each inherent `pub fn` once on its type across
files and access variants, including associated functions. Restricted
visibility and public trait declarations were checked separately. Local
macros which generate methods were checked at their call sites. Module
counts are direct `mod` declarations per parent, including inline modules
and excluding `use` re-exports. The survey and its source are attached to
ORB-28769.

| Type | Result and responsibility check |
|---|---|
| `scribe_store::repository::Sessions` | **31** public methods in one file, 20 available with either access capability and 11 limited to `ReadWrite`. Keep one repository for the session aggregate. The types returned by `Snapshot` and `Tx` already enforce which operations can mutate it. |
| `scribe_store::Store` | **13** public and **103** restricted methods across **16 → 17** files. The public facade owns opening and transaction capabilities. Internal impls are grouped by table, repository or lifecycle operation. Moving export isolates its target filesystem handling from session access without widening the facade. |
| `scribe_store::repository::{ReadGroupRows, GroupRows}` | **24** and **23** directly declared public methods respectively across three files each. The write view also exposes the read view through `Deref`. Keep the capability boundary and the existing grouping of seat and membership operations, close evidence and Claude capture state. |
| `scribe_core::Context` | **12** public and **13** restricted methods across three files in the production build, including ten macro-generated accessors that become public under `test-support`. Composition, port implementations and the config accessor use the same resolved host context. |
| `scribe_store::entry::{Entry, TagName}` | **3** and **2** public methods respectively, each across two files. The secondary impls belong with the handoff conversion and the decision/open-item tag classification that use those shapes. |

`Sessions` is the only type above 25 directly declared public inherent
methods. The 22 public trait declarations top out at 15 methods
(`GroupVerbs`, with production declarations counted). The repository macro
generates ten accessors each for `Snapshot` and `Tx`, for totals of 11 and
10 respectively. Among types with both inherent and trait impls,
`Cadence` keeps its defaults in config and its due rule in the session app.
The store error and `CommandError` keep conversions beside the row and app
errors they accept. Core traits implemented for `Store` stay with their
owning apps.

| Module parent | Direct siblings, base → candidate | Responsibility check |
|---|---:|---|
| `scribe_core` | 23 → 23 | Five file-backed architecture modules and 18 inline API modules. Keep the inline paths for callers while the implementation remains grouped by app, runtime and provider. |
| `scribe::commands` | 18 → 18 | Each handler maps a CLI noun or entry point to an app. The larger entry and hook command families already have child modules. |
| `scribe_core::app::entry` | 16 → 16 | The command files share one entry lifecycle, and shared rules and store verbs have their own modules. The decision and open-item rules are grouped under `rules/`. |
| `scribe_core::app::hook` | 13 → 13 | Event handlers live next to dispatch and the modules for shared hook rules and replies. Provider-specific Codex and session-start code already have their own grouping. |
| `scribe_store::db` | 13 → 14 | The parent handles SQLite lifecycle. Table access, connection helpers and document compatibility are already separate responsibilities. The message module now gives its table and index the same boundary as the other row modules. |
| `scribe_tools` | 13 → 13 | Each sibling is a tool or a support module used across tools. Transcript, marker, text and distillation internals are grouped under their owning modules. |

Three parents are exactly at 12 direct declarations (`scribe_core::apps`,
`scribe_store::contracts` and `scribe_store::repository`). Their existing
grouping follows app and record boundaries.

### Alternatives

- **Split every file over 800 lines.** Not chosen: R18 uses size to prompt a
  responsibility check, and the **Keep** rows show files whose steps share one
  invariant.
- **Split none.** Not chosen: the **Split** rows show files that held
  independent responsibilities.

### Consequences

The splits preserve caller paths through re-exports and move implementations
with their existing input and output shapes. CLI output, persisted format and
database migrations retain their existing contracts. The remaining large
files can be reassessed when their responsibilities change.

- Cost: the **Keep** files stay over 800 lines, so a reader of one holds a
  whole protocol or aggregate in mind, and a later change to its responsibilities
  reopens the question.
- Cost: the measurements are a point-in-time survey (base `d9bdf070`) and age as
  the code moves.

## Entry provenance and memory journal scrubbing are storage mechanisms

**Recorded:** 2026-11-26 · ORB-28766
**Standard:** [STD-02@8 §R40 and §R24](../../standards/STD-02-architecture-and-errors/STD-02.md)
**Code anchors:** `crates/scribe-store/src/codec/entry.rs::validate_entry`,
`crates/scribe-store/src/repository/document.rs::entries` and `put_entry`, `crates/scribe-store/src/repository/memory/row.rs::Writer::scrub_journal`
in `scribe-store`, and `crates/scribe-core/src/app/proposal/verb.rs::write_candidate_entry` in
`scribe-core`.
**Principles:** CP-1, CP-3: one check in the proposal app and one in the entry codec refuse a bad entry on every path, and the journal writer scrubs erased text from open and closed journals. CP-1 over CP-4: the checks run in the store rather than in each consumer, so a format change must still account for existing records.

### Decision

The proposal app checks whether a candidate is approved when it builds the
entry inside the write transaction. Typed settlement uses the typed turn.
Instructed settlement uses the checked instruction and compares its time to
the proposal's opening time under the transaction. Recovery uses the
recorded settlement. These operations own the authority to create an entry.

The entry codec checks the saved format on decode and before a row write.
It checks identity and agreement among the provenance fields. For a
claim-derived entry, the saved `said` prefix distinguishes typed approval
text from the format-15 instructed command, which requires an agent
approver and instruction beside it. The codec sees only the entry's fields.
The actual proposal and source turn are inputs to the app's settlement
operation. Entry updates, Markdown exports and exact and bulk entry reads
use the same row checks. Forgotten entries keep the format's existing
allowance for erased text.

The memory journal writer removes older file operations superseded by the
replacement's paths or selected by the caller's source predicate. It keeps
the replacement journal itself. This scrubs copies in open and closed
journals so the durable history and crash replay both respect the erasure.
The caller supplies the already-selected source or replacement.

### Alternatives and cost

An app-only entry-format check would require each consumer, including reads
inside the store, to reject the same malformed row. A replay-only journal
filter would leave erased text in closed journal rows.

Cost: Changes to the entry format or journal representation must
account for existing records and check that they still read and replay.

## Opening, configuring and migrating scribe.db goes through cw-sqlite

**Recorded:** 2026-11-26 · ORB-28614
**Code anchors:** `crates/scribe-store/src/driver/sqlite/mod.rs`, `crates/scribe-store/src/driver/sqlite/scope.rs`, `crates/scribe-store/src/store/tx.rs`, `crates/scribe-store/src/repository/memory/row.rs`
**Principles:** CP-3, CP-7: one kit owns the open, pragma, checkpoint and migration-loop mechanisms, so scribe reaches them only through `cw-sqlite` and keeps no copy. CP-1 over CP-4: the kit's reads refuse where the old `immutable=1` fallback would silently omit committed WAL pages, at the cost of a pinned revision and four behaviour changes now in force.

### Context

`crates/scribe-store/src/db/mod.rs` carried scribe's own SQLite open flags,
owner-only companion checks, retried WAL switch, `synchronous = FULL`,
`PersistWal`, `busy_timeout`, `PRAGMA user_version` migration loop, newer-schema
refusal, read-only `immutable=1` fallback, and WAL `TRUNCATE` checkpointing.
The cw-kit design (constellation `docs/design/cw-kit/2_design.md`, §cw-sqlite)
moved those mechanisms into `cw-sqlite`, pinned alongside `cw-fs` at one
satellites `agent-main` revision (`bdce98be91251d442cde3a8d0f3ddec13a81e362`,
after `ORB-28703` added `Db::open_writer`, `Writer`, `Db::checkpoint_truncate`,
and `Step::checkpoint_truncate_before`).

### Decision

`scribe-store` opens, configures, checkpoints and migrates `scribe.db` only
through `cw-sqlite` (with `secure_delete(true)` enabled) and reaches `rusqlite`
only through `cw_sqlite::rusqlite`. No scribe source sets `journal_mode`,
`synchronous`, `busy_timeout`, `user_version`, `secure_delete`, `PersistWal` or
`wal_checkpoint` itself; read paths use `Reader::version()` and `Writer::version()`
instead of querying `PRAGMA user_version`.

What stays in scribe, per the cw-kit design:

- **Thread-local write scope and savepoints** (`driver/sqlite/scope.rs`, `store/tx.rs`):
  `Store::transaction` and `Store::write_step` hold an `Rc<cw_sqlite::Writer>`
  across multi-step SQLite writes, savepoints and in-transaction reads. The
  kit's audit log is the separate root `audit.jsonl`, not rows in `scribe.db`:
  itemized starts are admitted before the SQLite transaction commits, and
  outcome rows are written after the command finishes.
- **Post-forget WAL truncation policy** (`driver/sqlite/mod.rs::truncate_wal` /
  `truncate_wal_of`): calls `Writer::checkpoint_truncate` /
  `Db::checkpoint_truncate` after commit and logs a warning (rather than failing
  the already-committed forget) if a concurrent reader still blocks truncation
  past the lock wait.
- **Migration steps and queries** (`driver/sqlite/schema/mod.rs::MIGRATIONS`
  and `driver/sqlite/schema/*.rs`):
  `V1` inserts `meta` via `Step::function`, and `V9` / `V10` carry
  `Step::checkpoint_truncate_before()` to preserve the schema 8/9 WAL cleanup
  barrier.

### Alternatives

- **Keep scribe's own open flags, pragmas and migration loop in `db/mod.rs`.**
  Not chosen: the cw-kit design moved those mechanisms into `cw-sqlite`.

### Consequences

- Cost: `scribe-store` depends on `cw-sqlite` at one pinned satellites
  revision, and the four behaviour changes below are in force with it.
- **Foreign keys enforced:** `cw-sqlite` enables `PRAGMA foreign_keys = ON` on
  every writer connection (scribe previously left SQLite's default `OFF`).
  `ON DELETE CASCADE` on `group_claude_progress` and `group_claude_seen` now
  fires on member deletion, and invalid foreign-key writes are rejected.
- **Clock-bounded busy handler:** `cw-sqlite` uses a clock-bounded busy handler
  for `lock_wait` (covering open, WAL switch, migration, and each subsequent
  wait on a `Writer`) instead of SQLite's planned-sleep `busy_timeout`.
- **Stricter read-only fallback and reader snapshots:** `cw-sqlite` opens every
  reader with `query_only = ON`, `SQLITE_OPEN_NOFOLLOW`, `NO_CKPT_ON_CLOSE`, and
  one `BEGIN DEFERRED` snapshot for the reader's lifetime (checked against
  `MIGRATIONS.len()` so every reader—including `revision_at`, `pending_read`,
  and `sessions::read_moved`—refuses a newer schema). In a non-writable
  directory with a non-empty `-wal` that cannot be recovered read-only, the read
  is refused instead of falling back to `immutable=1` and silently omitting
  committed WAL pages; in a writable directory `immutable=1` is never used.
- **Sidecar-free snapshot reads for `session list` and `session show` (`cw-sqlite 0.1.1`, `ORB-37013`):**
  `Store::read_snapshot` uses `cw_sqlite::Db::read_snapshot`, which keeps the
  strict WAL route under a shared main-file lock when live sidecars exist,
  copies a writable checkpointed main file into memory under an exclusive
  SQLite lock when sidecars are absent and `-wal` is empty (creating neither
  `-wal` nor `-shm` and never assuming a writable database is immutable),
  refuses an ambiguous non-empty `-wal` without `-shm`, and refuses a
  read-only main file when an exclusive open is needed. File checks (`cw-fs`) and newer-schema refusal remain
  enforced on every path.
  When the directory itself denies writes, use the kit's ordinary `Db::read`
  from the start. It rechecks directory access and can read a checkpointed
  copy without sidecars while refusing to discard committed WAL content.
- **Neutral lock holder and busy classification:** `Error::Locked` from SQLite
  now reports the neutral holder `"another scribe.db connection"` across open,
  migration, checkpoint, and write contention (previously writes said
  `"another scribe.db writer"` while checkpoint barriers said
  `"another scribe.db connection"`), and `db_error` classifies busy/locked SQLite
  errors as `Error::Locked` (`store_locked`) via `cw_sqlite::Error::sqlite`.

## Store file lint expectations stay statement-scoped

**Recorded:** 2026-11-26 · [ORB-28904]
**Standard:** [STD-02@8 §R6 and §R35](../../standards/STD-02-architecture-and-errors/STD-02.md)
**Code anchors:** `crates/scribe-store/src/driver/file.rs`, `clippy.toml`, `scripts/tests/check-gate.sh`

### Context

STD-02@8 §R6 says an allowed module carries a module-level expectation for a
disallowed-method lint. In `scribe-store` the file adapter needs a small set of
direct filesystem calls to resolve the permitted root link and inspect or
remove paths. The same `clippy::disallowed_methods` boundary also bans direct
SQLite opens: `scribe.db` must be opened through `cw-sqlite`. STD-02@8 §R35
requires a lint expectation on the narrowest item that needs it.

### Decision

The seven filesystem exceptions in `driver/files.rs` stay on their individual
statements rather than moving to a module-level `#![expect]`. This is a scoped
deviation from §R6's prescribed placement, following §R35's narrowest-item
rule. A module-wide expectation would also cover a future raw SQLite open in
the adapter, hiding the violation that the `clippy.toml` boundary is meant to
reject.

The `store file adapter` fixture in `check-gate.sh` keeps both sides of this
contract: the production adapter with its scoped expectations passes, while a
raw `cw_sqlite::rusqlite::Connection::open` added to that module fails with
`clippy::disallowed_methods` and the configured “open scribe.db through
cw-sqlite” diagnostic.

### Consequences

- The adapter can make its required filesystem calls while the raw SQLite-open
  ban remains active there.
- Cost: each permitted direct filesystem call needs its own reasoned
  expectation, and the fixture must keep checking that the exception scope
  does not weaken the SQLite boundary.

## Provider spawn lint expectation stays statement-scoped

**Superseded by:** [Scribe prepares and verifies model work that Orbit runs](#scribe-prepares-and-verifies-model-work-that-orbit-runs)

**Recorded:** 2026-11-26 · [ORB-28889]
**Standard:** [STD-02@8 §R6 and §R35](../../standards/STD-02-architecture-and-errors/STD-02.md), [STD-03@2 §R2](../../standards/STD-03-concurrency-and-process-safety/STD-03.md)
**Code anchors:** `crates/scribe-core/src/providers/cli.rs#supervise`, `crates/scribe-core/src/providers/cli.rs#drain`, `clippy.toml`, `scripts/tests/check-gate.sh`

### Context

STD-02@8 §R6 says an allowed module carries a module-level expectation for a
disallowed-method lint. In `scribe-core` the CLI provider adapter needs
`Command::spawn` in `supervise`. `clippy.toml` uses the same
`clippy::disallowed_methods` lint to ban `std::sync::mpsc::channel` under
STD-03@2 §R2. A module-wide `#![expect(clippy::disallowed_methods)]` in
`providers/cli.rs` therefore suppressed unbounded-channel diagnostics across
`drain` and `providers/cli/codex.rs`.

### Decision

The `Command::spawn` expectation in `providers/cli.rs` is placed on the
single `cmd.spawn()` statement in `supervise` rather than at module scope.
This is a scoped deviation from STD-02@8 §R6's module-level placement,
following §R35's narrowest-item rule and matching `driver/files.rs`. The
`provider-cli-fixture` check in `check-gate.sh` compiles the production
adapter and verifies that `supervise` passes with `sync_channel(1)` in
`drain`, while direct `exit`, an unbounded `mpsc::channel()` in `drain`, and
an unbounded `mpsc::channel()` in `providers/cli/codex.rs` all fail.

### Consequences

- `Command::spawn` remains allowed in `supervise` while `std::sync::mpsc::channel`
  and every other disallowed method stay rejected throughout `providers/cli.rs`
  (including `drain`) and `providers/cli/codex.rs`.
- Cost: any future allowed `Command` spawn in `providers/` needs its own
  reasoned statement-level expectation, and the gate fixture must continue to
  check both the passing adapter and the negative channel cases.

## Application units are sliced by subject (STD-02 R45)

**Recorded:** 2026-11-25 · ORB-28770 · **Daniel's decision** (option 1, dr-29c48f488ba9200f)
**Code anchors:** `crates/scribe-core/src/app/init/mod.rs`, `crates/scribe-core/src/app/store/mod.rs`, `crates/scribe-core/src/app/transcript/mod.rs`, `scripts/check-dependency-direction.sh`
**Amends:** the `admin` app of [Scribe is laid out by app, in four crates: scribe, core, store and tools](#scribe-is-laid-out-by-app-in-four-crates-scribe-core-store-and-tools)

### Context

ORB-27921 laid `scribe-core` out as one folder per app. The `admin` app then
held three subjects with nothing in common: `init` (project scaffolding in
`install.rs`), and `store migrate` and `export` (the store's operations, with
their rules in `rules.rs`). `admin` was the last app in the order. The
transcript reads `transcript list` and `transcript show` sat under `session`, in
`session/transcript.rs`, although a user names `transcript` on the command line.

STD-02@8 §R45 asks for one application unit per subject a user can name, with one
public entry point that every surface calls, and for a surface command to map to
exactly one such unit. A unit named for no subject groups operations on unrelated
resources, so a change to project setup and a change to the store touched the same
unit.

Daniel chose option 1 on ORB-28770 (dr-29c48f488ba9200f): give project setup and
transcript reads their own applications, and keep migration and export together as
operations on the store.

### Decision

- **`init` is its own unit, `apps/init/`.** Its subject is the project's files. The
  scaffold stays in `install.rs`, the one file that names `cw-fs`. It calls no app.
- **`store` is one unit, `apps/store/`, for `store migrate` and `export`.** Both act
  on the one persisted resource, `scribe.db` and its records, so one unit and one
  persistence repository hold that subject. Migrate's refusals live in
  `apps/store/migrate.rs` and `apps/store/rules.rs`. It calls no app.
- **`transcript` is its own unit, `apps/transcript/`, for `transcript list` and
  `transcript show`.** Transcript discovery and parsing stay in `scribe-tools`, which
  `transcript` and `session` both use. `transcript` reaches `session`'s catalog
  (`list_sessions`, `resolve_transcript`, `CatalogError`) and `tag`'s `ConfigReads`
  only through their public exports, so the dependency runs one way.
- **The app order is `… session < transcript < group < … < init < store`**, in
  `scripts/check-dependency-direction.sh` and in [ARCHITECTURE.md](../../../ARCHITECTURE.md).
- **`plugin` is not a unit.** It is the Orbit backend's transport, not a subject. Its
  routine tools are dispatched by the binary's handler to the app that owns each
  routine.

### Retained deviations

- **`export` has no unit of its own** (`STD-02@8 §R45`). R45 gives each subject a user
  can name one unit, and `export` is a command a user names. It shares `store` because
  it reads the same records as `store migrate`, and splitting the two would put one
  resource's operations in two units. Revisit if `export` gains rules that `store`
  does not already hold.
- **`plugin` does not map to exactly one unit** (`STD-02@8 §R45`). R45 says a surface
  command maps to exactly one unit. The plugin is a surface that maps to several, one
  per routine, so it is the transport, not a subject, and it has no unit.

### Alternatives

- **Keep `admin` and rename it.** Rejected: a unit named for no subject still groups
  unrelated resources (STD-02 R43).
- **Move `init` into `store`.** Rejected: project files are not the store's records.
- **Split `export` from `store migrate`.** Not chosen, because the two act on one
  resource. This is the retained deviation above.
- **Move transcript reads into `scribe-tools`.** Rejected: a command's entry point,
  audit declaration and output belong to an app. Parsing and discovery stay shared in
  `scribe-tools`.

### Consequences

- Cost: two retained deviations from STD-02@8 §R45 (above): `export` has no
  unit of its own and `plugin` maps to several units.
- **No behavior change.** Command spellings, inputs, help, output, exit codes, audit
  lines, the store format and the export document are unchanged. `transcript` reads
  stay unaudited, as `session`'s reads were.
- **Output mapping follows the unit.** `commands/init.rs`, `commands/store.rs` (whose
  `output` is shared with `commands/export.rs`) and `commands/transcript.rs` each map
  their own outcome. `commands/admin.rs` is removed.
- **No `FORMAT` bump and no migration.** No persisted or exported shape changed.
- **ORB-27921's migration tables stay as written.** They record the moves ORB-27921
  made. The amendment in [specs/architecture.md](specs/architecture.md) records this
  split.
- **ORB-28767 targets the new path.** The migrate adapter moved from
  `apps/admin/migrate.rs` to `apps/store/migrate.rs`, and work on ORB-28767 should use
  that path.

## Stdout and its terminal decision are the cw-kit's cw-cli

**Recorded:** 2026-11-26 · ORB-28613
**Code anchors:** `crates/scribe/src/output/common/console.rs::Console`; `crates/scribe/src/output/mod.rs`; `crates/scribe/src/output/common/`

### Context

`crates/scribe/src/output/sink.rs` decided the output mode, colour and table
width from the terminal and the environment, `output/table.rs` drew the borderless
table, and `output/printable.rs` rewrote control characters on the way to stdout and
stderr. The cw-kit design (constellation `docs/design/cw-kit/2_design.md`, §cw-cli)
took scribe's sink as the source of `cw-cli`'s and lists scribe's adoption as its
step three. The workspace pins one satellites revision for every kit crate, now
`79c755a6615ca4da7063738a3326fbb3c96dea1f`, which holds `Sink::pretty_json`
(ORB-28677) and the `cw-sqlite` revision of ORB-28614.

### Decision

The binary writes its payload through `cw_cli::Sink`, decided once by
`cw_cli::Terminal` from the captured environment (`cw_app::Env`, named for that type
alone: scribe's audit guard stays its own and `cw-app`'s execution and audit are not
adopted). `sink.rs` and `table.rs` are deleted. The renderers only build what the
sink writes: a `Table`, a detail view of `TextSpan`s, or the payload's JSON.
`--format`'s type is `cw_cli::Format`.

- A document the user reads as JSON stays indented (`Sink::pretty_json`), so every
  JSON golden is unchanged. A hook reply, a plugin reply and a group backfill stay
  compact, and the hook, plugin, session pass step and group evidence documents stay
  JSON whatever `--format` says: they go through a sink built from a second terminal
  decision that asks for JSON.
- Not adopted: the kit's error rendering, logging and grouped help. Usage errors and
  `error:` lines keep their own code (`finish_parse_error`, `report_error`), because
  the kit's error rendering takes a `cw_base::Error` and scribe's errors are not that
  type. `usage::raw_args_request_json` reads the raw arguments of a command line that
  failed to parse, which the kit has no part for. The kit's pager is left out: scribe
  has none, and its tmux popup stays scribe's.
- A hit's title cap (40 display columns, in the table only) stays in
  `render.rs::cap_title`: it is scribe's rule about its own column, which the kit's
  fit-to-terminal truncation does not express.

### Alternatives

- **Keep `sink.rs`, `table.rs` and `printable.rs`.** Not chosen: the cw-kit
  design took scribe's sink as the source of `cw-cli`.
- **Adopt the kit's error rendering, logging, grouped help and pager too.**
  Not chosen, for the reasons in the list above.

### Consequences

- Cost: the binary depends on `cw-cli` at one pinned satellites revision for
  every kit crate, and the user-visible differences below came with it.

Differences a user can see:

- **A closed stdout latches shut and the command runs to its end.** Output stops at
  the first failed write. After EPIPE, the process exits silently with 0, even when
  a session pass report failed (STD-01@4 §R13). A failed session pass on writable
  stdout still prints its report and exits 1 with `error:` on stderr (STD-01@4
  §R20). Any other failed write is reported after the command, as before.
- **Control characters are visible escapes, not U+FFFD**, in every human output and
  stderr notice: `\u{1b}`, `\r`, `\n`, `\t`, and C1 controls as `\u{85}`. A tab or
  line break inside a table or plain cell is escaped too (the cells are flattened to
  one line before that, so only a cell that is not free text is affected). A detail
  view keeps its own line breaks and tabs. A stderr notice keeps its line breaks, one
  escaped line each, and a tab in it is `\t`. JSON is unchanged.
- **`warning:` is coloured on a terminal's stderr**, decided for stderr on its own, so
  `scribe … | less` still colours it.
- **A human view ends in exactly one line break**: a memory block, revision or brief
  whose text lacks a final line break gets one.
- **A truncated column that already ends in `…` gets no second one.**
- The table's `-` for an empty cell, the continuation row of a proposal's quote,
  `COLUMNS` and the terminal's width, `NO_COLOR`, `TERM=dumb` and
  `CLICOLOR_FORCE` are as before.
- **The pin moves** from `bdce98b` to `79c755a`, which adds `cw_sqlite::Error::WalUnavailable`
  (a strict read refusing a database whose log files are missing). Scribe makes no
  strict read; the store maps the variant to its database error so the match stays
  exhaustive.
- `rustix`'s `termios` feature and the crate's own `rustix` dependency are gone: the
  kit asks the terminal its width.

## Scribe adopts STD-02@10, STD-12@4 and STD-14@1 at canon 663451f

**Recorded:** 2026-11-26 · [ORB-28921] · **Daniel's direction**
**Code anchors:** `AGENTS.md` managed block; `docs/standards/` (vendored, read-only; `check.sh`)

### Context

The canon at `663451f` publishes STD-02@10 (R48–R49 from @9, R50–R52 from @10), STD-12@4 (source style) and STD-14@1 (no legacy support before a repository's first release tag). Scribe had pinned STD-02@8 and adopted neither STD-12 nor STD-14. Scribe has no release tag: `git tag --list` and `git ls-remote --tags origin` return nothing on 2026-11-26.

### Decision

Adopt STD-02@10, STD-12@4 and STD-14@1, keeping the previous set (STD-01@4, STD-03@2, STD-04@2, STD-05@1, STD-11@3). The vendored copies and the managed block come from `standards.sync` at `663451f`. A rule whose gate does not exist yet is a deviation, recorded in the next two entries. The STD-02@10 rules are assessed below.

| Rule | State at adoption | Evidence at a1984d3 | Follow-up |
|---|---|---|---|
| STD-02@10 §R48, output one file per command | not met | `crates/scribe/src/output/` has `payload.rs`, `render.rs`, `printable.rs`, `usage.rs` and `color.rs` directly under `output/` | ORB-28927 (proposed) |
| §R49, a noun is one file or a directory past three verbs | not met | `commands/group.rs`, `memory.rs`, `proposal.rs` and `tag.rs` hold 4 to 8 variants each in one file; `commands/session/mod.rs:63–107,111,169,204,310` (`SessionCommand` variants, `ListArgs`, `ShowArgs`, `list`, `show`) and `commands/hook/mod.rs:117–137,156–176` (`HookCommand` variants and its verb dispatch) keep their verbs in `mod.rs` | ORB-28926 (proposed), first four flat nouns |
| §R50, a function past about 60 lines is checked (review-only) | heuristic | 259 functions past 60 code lines (`clippy::too_many_lines` at threshold 60, `--all-targets`, tests included); one `allow` at `apps/session/rebuild.rs:895` | no gate; reassess after the R49 moves |
| §R51, at most seven parameters, no `allow` | not met; counted deviation below | 15 attribute lines naming `clippy::too_many_arguments` in 7 files; clippy at threshold 7 reports no unsuppressed site | ORB-28929 (backlog) |
| §R52, no variant copied under a longer name (review-only) | candidates | `commands/hook/group_add.rs:37` `run` delegates to the test-only `run_with_transcript_reader` (`:60`); `apps/session/pass/mod.rs:209` `write_pass_window` calls `write_window` (`:236`) with `expected_switch` set to `None` | proposed, not filed: fold the variants into a context struct |

Path reading: §R49 names `src/command/`. Scribe's CLI was `src/commands/`, which this entry read as the same role. ORB-34410 renamed it to `src/command/` (see the entry on STD-12@4 gates, §R1).

### Consequences

- The adoption changed no Rust source; `make ci-fast`, `make ci-lint`, `make goldens` and `sh docs/standards/check.sh` passed.
- Cost: the rules marked not met stay unchecked until their tasks land. ORB-28926, ORB-28927 and ORB-28929 carry the moves and the parameter work.

### Alternative

Keep the earlier pinned standards. That would leave the newly published rules
unadopted in this repository.

## STD-12@4 gates deferred at adoption are recorded per rule

**Recorded:** 2026-11-26 · [ORB-28921] · **Daniel's direction**
**Code anchors:** `Makefile` `fmt-check`, `structure` and `clippy`; `rustfmt.toml`; `clippy.toml`; `Cargo.toml` `[workspace.lints]`; `scripts/check-source-style.sh` (STD-12 §R13, §R21, §R22 and §R26); `scripts/check-script-style.py` (§R2, §R4 and §R5 for scripts)

### Context

STD-12's checks name one gate per rule, and its Adopting v1 clause lets an existing project record a gate it has not yet added as a deviation. The counts come from one evidence run on 2026-11-26: clippy with a temporary config under `.orbit/tmp/` (not committed), counting unique file:line:col sites, and text matches where marked.

### Decision

Each MUST rule below without its gate is deviated from as recorded: `STD-12@4 §Rn`, its status, and its follow-up. Existing checks stay active. Already met: §R3 and §R11 (`make fmt-check`; `rustfmt.toml` holds only `edition` and `max_width = 100`) and §R18 (`missing_docs` at warn, run with `-D warnings` by `make ci-lint`).

At adoption, §R20 and §R23 had cited adoption deviations pending ORB-28950. That task enables both lints at warn; `make ci-lint` verifies the configured item groups and struct field order across workspace targets with `-D warnings`. The cleanup tasks (ORB-28939 config; ORB-28941 to ORB-28949 disjoint source batches) prepared the tree for enforcement, and no duplicate gate task was filed. §R21 and §R22 are enforced by the source-style gate. §R24 and §R25 are review-only, as are STD-02@10 §R50 and §R52.

| Rule | Gate (checks.md) | Status | Evidence | Follow-up |
|---|---|---|---|---|
| STD-12@4 §R1, singular names | CI name check (none yet; names scanned by hand) | met except kept names | ORB-34410 renamed `apps/`, `commands/` and `contracts/` to `app/`, `command/` and `contract/` and every other plural module, directory and file under `crates/` and `scripts/` to the singular (about 340 files, with `mod`, `use`, `#[path]`, `include!`, doc and guard-script paths updated; no golden changed). Kept: `crates/scribe-tools` (the crate and package name), `crates/scribe/tests/goldens.rs` and `goldens/` (named by the `make goldens` gate), `tests/fixtures/` data trees (contract fixtures), `scripts/session-id-outcomes.json` (a data file) and `scripts/cleanup-branches.sh` with its test (named for the `make cleanup-branches` target). `tests/` is toolchain-fixed. | closed by ORB-34410; the kept names are the `canon.toml` waiver |
| STD-12@4 §R2 (gate §R14), one-letter bindings | `clippy::min_ident_chars` with `allowed-idents-below-min-chars = []` | met | 2976 sites at adoption and 3210 when ORB-34214 started. Each binding was renamed for what it holds with scope-checked renames (rust-analyzer, with `include!`d test files fixed from compiler errors), and `make ci-lint` passes with the lint at warn and `-D warnings`. Struct fields named `n` became `number` with `#[serde(rename = "n")]` where serialized, so no `--json` field, persisted shape or golden changed; one-letter constants and serde visitors took descriptive names. Scripts are held to the same rule by `scripts/check-script-style.py` (see [Python and shell scripts meet STD-12](#python-and-shell-scripts-meet-std-12-through-ruff-shfmt-and-a-script-style-check)). | closed by ORB-34214 |
| STD-12@4 §R4 (gate §R12), blank line between items | `scripts/check-source-style.sh` | met | 175 missing blank lines (117 between top-level items, 58 between impl methods) across 58 files, each inserted with no behavior change; the gate separates header docs, the `mod` block, the `use` block, top-level items and impl methods, with accepting and rejecting fixtures in `scripts/tests/check-gate.sh`. | closed by ORB-32191 |
| STD-12@4 §R5 (gate §R13), line width | `scripts/check-source-style.sh`, width check | met | 642 lines over 100 characters by text match at adoption, before the string and URL exemption. ORB-32344 and ORB-32345 fixed the sites under the other crates; the gate then counted 141 sites in 43 files under `crates/scribe/tests`, each fixed by breaking expressions, splitting strings with `concat!` or a `\` continuation, or wrapping comments with no behavior change, and 0 remain across `crates/`. The gate fails any line longer than `max_width` from `rustfmt.toml` apart from a line that is one string literal or one URL, with accepting and rejecting fixtures for both exemptions in `scripts/tests/check-gate.sh`. | closed by ORB-32344, ORB-32345 and ORB-32346 |
| STD-12@4 §R15, no glob imports | `clippy::wildcard_imports` and `clippy::enum_glob_use` | met | Enabled at warn; `make ci-lint` passes all workspace targets with `-D warnings` on Clippy 1.96.0 (0 non-exempt sites). | enabled in Cargo.toml `[workspace.lints.clippy]` |
| STD-12@4 §R16, one module per `use` | `scripts/check-source-style.sh` | met | 55 `use` lines with a brace group holding `::` across 52 files split into one-module-per-use statements; `make ci-fast` checks the gate, including accepting and rejecting fixtures. | closed by ORB-32184 |
| STD-12@4 §R19, `rustfmt::skip` comment | `scripts/check-source-style.sh` | met | 0 uses; `scripts/check-source-style.sh` rejects `#[rustfmt::skip]` without a preceding comment naming alignment or generation, with accepting and rejecting fixtures; no code change. | closed by ORB-32184 |
| STD-12@4 §R20, top-level item order | `clippy::arbitrary_source_item_ordering` with the STD-12 groupings in `clippy.toml` | met | Enabled at warn; `make ci-lint` passes all workspace targets with `-D warnings` on Clippy 1.96.0. The missed `RefreshCommitState` ordering in `crates/scribe-core/src/app/memory/verb.rs` was corrected. | closed by ORB-28950 after ORB-28939 (config) and ORB-28941 to ORB-28949 (disjoint source batches) |
| STD-12@4 §R21, type adjacent to its impls | `scripts/check-source-style.sh` | met | Types and their impls are adjacent and ordered; the source-style gate has accepting and rejecting fixtures. | closed by ORB-32185 |
| STD-12@4 §R22, order inside an impl | `scripts/check-source-style.sh` | met | 52 members out of order in 37 of 298 inherent impls across 31 files, each fixed by reordering with no behavior change; the gate ranks consts and types, receiverless functions (constructors first), `with_*` methods, `&self`, `&mut self` and `self` methods, visible before private within each group, with accepting and rejecting fixtures in `scripts/tests/check-gate.sh`. Trait impls and macro-written members are not ranked. | closed by ORB-32343 |
| STD-12@4 §R23, struct literal field order | `clippy::inconsistent_struct_constructor` with `check-inconsistent-struct-field-initializers = true` | met | Enabled at warn; `make ci-lint` passes all workspace targets with `-D warnings` on Clippy 1.96.0. | closed by ORB-28950 after ORB-28939 (config) and ORB-28941 to ORB-28949 (disjoint source batches) |
| STD-12@4 §R26, no `super::super` | `scripts/check-source-style.sh` | met | The 11 audited matches (9 code paths and 2 comments) are removed; `make ci-fast` checks the text-match gate, including a rejecting and accepting fixture. | closed by ORB-28928 |

### Consequences

- Cost: each deferred rule was unchecked in CI until its gate landed, and reviewers checked it by hand meanwhile. Since ORB-34214 no rule in the table is deferred; §R1 keeps a waiver for the kept names.
- Cost: the counts come from one run and will move as the code does. Rows marked not measured have no count yet.
- The adoption measurement for §R20 and §R23 was 341 primary diagnostic locations in 158 files (311 and 30 above), taken with both canonical lints verified on 1.96.0 fixtures. ORB-28950 enabled the lints at warn, corrected one missed ordering site in `memory/verbs.rs`, and verified the current workspace with `make ci-lint`.

### Alternative

Defer the missing gates without recording each rule. Reviewers would lack the
specific deviations and follow-up evidence.

## Python and shell scripts meet STD-12 through ruff, shfmt and a script-style check

**Recorded:** 2026-12-10 · [ORB-34214]
**Code anchors:** `Makefile` `fmt`, `fmt-check` and `structure`; `ruff.toml`; `.editorconfig`; `scripts/check-script-style.py`; `.github/workflows/ci.yml`

### Context

`STD-12@9` binds the Python and shell scripts under `scripts/`, `install.sh` and
the plugin launchers: a formatter gate (§R3), blank lines between functions
(§R4), the 100-character width checked as written (§R5) and names that are not
one letter (§R2). At adoption these were `canon.toml` debts until ORB-34214: no
formatter ran in CI, and the scripts held about 220 one-letter bindings, 18
missing blank lines and about 510 long lines by the check below.

### Decision

- **Formatters (§R3).** `make fmt-check` runs `ruff format --check` (0.17.6;
  `ruff.toml`: width 100, each file's quote style kept) on the Python sources
  and `shfmt -d` (3.15.0; `.editorconfig`: two-space indent, indented `case`
  arms) on the shell sources; `make fmt` rewrites both. CI installs shfmt and
  uv with `taiki-e/install-action` and runs ruff as `uvx ruff@0.17.6`.
- **What the formatters leave (§R2, §R4, §R5).** `scripts/check-script-style.py`
  runs in `make structure` over the same file set (`--list` feeds the
  formatters): a `.py` or `.sh` file, or one with a `python` or `sh`/`bash`
  shebang, tracked or untracked and not ignored, outside `docs/standards/`. It
  rejects a one-letter Python binding (`_` allowed) or shell variable, a missing
  blank line after a module docstring or import block, around a Python function
  or class or before a top-level shell function, and a line over 100
  characters. A line that is one string literal or one URL comment is exempt;
  in shell a word made only of quoted parts (`'a'\''b'`, `$'a\nb'`) is one
  string literal. Python in a heredoc with a quoted delimiter that a `python`
  command reads is checked as Python.
- **How the debt was cleared.** Bindings were renamed for what they hold.
  Shell lines were wrapped at word boundaries with `\`, `||` or `&&`, and each
  wrapped file's shfmt syntax tree was compared with the original to prove no
  command changed. Long fixture literals became arrays or variables; long
  awk regular expressions became variables built in `BEGIN`.

### Alternatives

- **Black and isort, or shfmt flags in the Makefile.** Rejected: ruff formats
  as black does in one pinned tool, and `.editorconfig` lets editors read the
  same shell options the gate uses.
- **Exempt heredoc bodies from §R5.** Rejected: most are fixture code the
  project writes, and the few long ones could be wrapped.

### Consequences

- The four `STD-12` debts in `canon.toml` (`STD-12@4 §R2`, `STD-12@9 §R3`,
  `§R4`, `§R5`) are removed; `STD-04@2 §R10`'s missing-tool waiver now names
  `ruff` and `shfmt`.
- Cost: a contributor without ruff or shfmt gets a warning locally, and CI is
  the first place a script formatting slip fails.
- Cost: `check-script-style.py` masks physical shell lines with quotes tracked
  (blanking quoted text, cutting comments and separating heredoc bodies), then
  scans the joined non-heredoc code as logical shell commands across
  continuations, `case` arms, array literals and unquoted substitutions rather
  than doing a full shell parse: a one-letter variable set inside a quoted
  `$(...)`, an unquoted heredoc or an unusual form goes unseen, and a
  `python3 -c` body is not checked as Python. Its fixtures in
  `scripts/tests/check-gate.sh` pin the forms it recognises.

## Pre-release migrations and file-store archives stay until Daniel exports them (STD-14@1 §R1)

**Recorded:** 2026-11-26 · [ORB-28921] · **Daniel's direction** (export requirement from the store design)
**Code anchors:** `AGENTS.md` persisted-shape rule; `crates/scribe-store/src/driver/sqlite/schema/mod.rs` `MIGRATIONS`; `crates/scribe/src/command/store.rs` (`store migrate`); `crates/scribe-store/src/lib.rs:49` (the archives)

### Context

AGENTS.md says "A persisted-shape change appends a database migration in `db/mod.rs`", and the store spec says a persisted-shape change is a database migration. STD-14@1 §R1 says that before the first release tag, a superseded format's migration, importer or shim is deleted, and §R2 says live code reads and writes only the current shape. The two conflict for any change that supersedes a stored shape.

Daniel's export requirement is in the store design. The file-store archives (`pre-sqlite-*`, `pre-issue-*`) are imported once into archive tables. The archives entry rejects deleting them without importing, because that "loses the only copy of the pre-migration text Daniel may still want to read or export." `scribe export` writes none of the archive tables (`specs/store.md`, §Export).

### Decision

Resolve the conflict as a recorded deviation, not by deleting code now:

1. The migration rule in AGENTS.md stays. The `MIGRATIONS` chain, the archive import behind `store migrate`, and the legacy readers they call stay. This deviates from STD-14@1 §R1 and §R2 for the reason that deleting them would leave Daniel's existing `scribe.db` stores unopenable or the archive text unreadable, and no export yet covers the archive tables.
2. No superseded store code or archive is removed until all three hold: Daniel approves the removal; an export writes the archive tables and every row the removed code reads, and Daniel keeps that export; and the removal is its own task.
3. Reassess at the first release tag. STD-14@1 §R2 then makes these duties mandatory, and the deviation ends there.

### Consequences

- Cost: pre-release code carries migration, archive and legacy-reader paths that STD-14 would delete, until the export and approval. No code changes in this sync.
- ORB-28767 (proposed, held) keeps the boundary review of the legacy readers and the one-time importer (STD-02 §R44). Its "keep all supported readers" criterion is consistent with this deviation. It should cite this entry and STD-14@1 §R1, not STD-02@8 §R44 alone.
- ORB-28629 (existing) covers only the obsolete root audit importer, per the kickoff. It does not cover the archive tables or the `MIGRATIONS` chain.
- ORB-28144 (existing, model-config migration) has model-settings compatibility scope to reconcile with ORB-28930 before either removes a config input.
- Proposed, not filed: "export the file-store archive tables, then retire the archive importer and the `MIGRATIONS` chain (STD-14@1 §R1)", gated on Daniel's approval.
- ORB-28930 (superseded memory CLI and config inputs) and ORB-28931 (catcher spellings) are reused as the kickoff proposed. Before removing either, check for stored values; any value the removed code still reads joins the export gate.

### Alternative

Delete pre-release migrations and archive readers immediately. Existing stores
could become unopenable or archive text unreadable before export.

## STD-02@10 §R51: parameter-count deviation closed

**Recorded:** 2026-11-26 · [ORB-28921] · **Daniel's direction**
**Code anchors:** `crates/scribe-core/src/app/proposal/verb.rs`, `crates/scribe-core/src/app/session/pass/mod.rs`, `crates/scribe-core/src/app/entry/verb.rs`, `crates/scribe-core/src/app/memory/verb.rs:628`, `crates/scribe-core/src/app/session/rule/pass.rs`, `crates/scribe-core/src/app/session/pass/run/workflow.rs`, `crates/scribe/tests/support/goldens.rs`

### Context

STD-02@10 §R51 bars more than seven parameters, receiver counted, and any `allow` or `expect` of `clippy::too_many_arguments`. A repository with existing offenders runs the gate as a count that may only fall, and records that count as a deviation.

### Decision

At adoption, the workspace had 15 source suppressions in seven files.
Clippy at threshold seven reported no diagnostic with those suppressions
in place.

ORB-28929 closed the deviation. Clippy 1.96.0 with
`--workspace --all-targets --locked -- --force-warn clippy::too_many_arguments`
reported eight distinct source locations at threshold seven on
`49ce79d53b75`. The refactor brought the diagnostic and suppression counts
to zero.

### Alternatives

- **Run the gate as a count that may only fall.** This was the deviation held
  at adoption; ORB-28929 closed it by refactoring to zero.

### Consequences

- Cost: the gate has no count to fall back on, so a function that needs an
  eighth parameter is restructured before merge.
- `clippy.toml` explicitly sets the threshold to seven. The workspace lint
  is enabled at warn, and the existing CI Clippy command turns warnings into
  errors. STD-02@10 §R51 also requires review to reject source suppressions.

## Legacy readers, migrations and the importer stay spread (STD-02 R44)

**Superseded by:** [Scribe-store is laid out by what each unit holds](#scribe-store-is-laid-out-by-what-each-unit-holds-driver-codec-repository-legacy-store)

**Recorded:** 2026-11-26 · [ORB-28767] · **Daniel's direction** (option 2 of decision request dr-e28c0eede7f9afde)
**Code anchors:** `crates/scribe-store/src/driver/sqlite/schema/mod.rs` (`MIGRATIONS`); `crates/scribe-store/src/driver/sqlite/mod.rs` (`database`); `crates/scribe-store/src/legacy/import.rs` (`import_at_write`), `crates/scribe-store/src/legacy/refuse.rs` (`file_store_items`, `refuse_file_store`, `refuse_before_write`), `crates/scribe-store/src/legacy/forget.rs`, `crates/scribe-store/src/legacy/archive.rs`; `crates/scribe-store/src/store/mod.rs` (`preflight_write`); `crates/scribe-store/src/store/tx.rs` (`begin`, `after_commit`, `import_file_store`); `crates/scribe-core/src/app/store/migrate.rs`; `crates/scribe-core/src/composition/execute.rs` (`declare_audit`, `execute`)
**Principles:** CP-1 over CP-6: a forget erases archive rows in the same commit, so its helpers stay in the legacy unit that the live path imports; CP-6 keeps each table's migration steps with its row access. CP-1 over CP-4: refusing a file store rather than reading it as empty costs a stamp read on every write.

### Context

STD-02@10 §R44 says readers of superseded formats, schema and format migrations, and one-time importers MUST live in one unit named for that purpose (`legacy` or `migrate`). The live path calls that unit only when it opens or upgrades stored state, and imports nothing else from it. A superseded reader is deleted when no supported version can still produce its input (R17).

Scribe pins STD-02@10. The task cites `STD-02@8 §R44`. The R44 text is identical in the @8 and @10 vendored copies (`de02786a` and `49ce79d5`), so this entry cites the pinned version.

The review base is `ea02b6e1`, which contains ORB-28614 (`822c3642`). `scribe.db` is opened, configured and migrated through cw-sqlite, and `MIGRATIONS` is the ordered step list passed to `Db::new`.

The entry "Pre-release migrations and file-store archives stay until Daniel exports them (STD-14@1 §R1)" keeps the `MIGRATIONS` chain, the archive import and the legacy readers they call, and deviates from STD-14@1 §R1 and §R2 for deletion. This entry is about placement, not deletion. It records where those pieces sit under R44.

### Result

The store does not conform to R44. No `legacy` or `migrate` unit exists. Superseded-format readers, migration steps and the importer are spread across several `db/` modules and two core modules, and live read and write paths call into them. No gate checks R44. `checks.md` names a dependency-direction check for it, and `scripts/check-dependency-direction.sh` has none, so the rule is review-only here.

### Ownership and call sites

| Piece | Owned in | Called by |
|---|---|---|
| Migration steps | `driver/sqlite/schema/mod.rs` (`MIGRATIONS`), each step in the file of its table family: `meta.rs` (`migrate_v1`, V1, `migrate_v23`), `memory.rs` (V2, `migrate_v22`), `sessions.rs` (V3, V4, V8, V10), `documents.rs` (V5, V7, V14, V17, V21), `groups.rs` (V9, V11–V13, V15, V18, V19), `archive.rs` (V6, V16, V20) | cw-sqlite applies them when a writer opens `scribe.db` (`database`, `open_writer`, `open_new_writer`). Readers refuse a newer schema against `MIGRATIONS.len()`. |
| Archive importer | `legacy/import.rs` (`import_archives`, `import_leftovers`, `replay_forgets`, `remove_archive`); tables and row access in `legacy/archive.rs`; reads through `driver/files.rs::read_archived` | `import_at_write` (`legacy/import.rs`), run from `begin` (`store/tx.rs`) at the start of every write transaction; `Store::import_file_store` (`store/tx.rs`) for `store migrate`; `after_commit` removes the imported directories. |
| Legacy detection and refusal | `legacy/refuse.rs` (`file_store_items`, `refuse_file_store`, `refuse_before_write`, `document_has_content`); `repository/tombstone.rs` (`moved`); `repository/sessions/rows.rs` (`read_moved`); `repository/documents.rs` (`moved`) | `refuse_before_write` before `open_new_writer` creates or upgrades `scribe.db` (via `Store::preflight_write` before audit admission and via `Store::begin`), and `import_at_write` on every write. `Snapshot` supplies `refuse_file_store` through `NoDatabase` for the entry and session handles, `export` (`store/export.rs`) and `ReadContext::read_or_empty` (`repository/mod.rs`), each when the records are not in `scribe.db`. |
| Forget over archive rows | `legacy/forget.rs` (`scrub_session`, `scrub_entry`, `scrub_pending_entry`) | `Tx::erase_session` and `Tx::erase_entry_residue` (`store/tx.rs`) on a live forget; `replay_forgets` in the importer. |
| Format-24 memory count | `repository/memory/files.rs` (`legacy_count`), and the journal branch that applies, without reading, a format-24 operation | `Memory::view`; the warning in `apps/memory/block.rs`. |
| Serde and rule reads of superseded shapes | `contracts/record.rs` (`AuthorKind::User`, alias `daniel`); `contracts/proposal.rs` (`context`, `statement`); `contracts/entry/records.rs` (trial entries without `item`); `apps/entry/rules/records.rs`; `apps/brief/rules.rs` (`open_items`) | serde on every read of a persisted record; the core's entry and brief rules. |

The core adapter is not a reader and conforms. `scribe store migrate` and `scribe store export` map to `app::store::exec`. `Command::Migrate` runs `apps/store/migrate.rs::migrate`, which calls `Store::import_file_store(now, check_migrate)`. `check_migrate`, in the same file, calls the core's refusal rules in `apps/store/rules.rs`. The store runs them inside the write, under its lock, before anything is imported. The explicit migrate call is the upgrade entry point R44 allows.

### Retained boundaries

Each boundary below is a deviation from STD-02@10 §R44 and is retained as stated.

1. **Migration steps, spread over five modules.** Retained because the steps are the schema's ordered history. `MIGRATIONS` in `driver/sqlite/schema/mod.rs` keeps their order in one list, and each step's SQL sits beside the tables it creates, so a table's DDL and its row access are read together. Moving them into one unit changes no behaviour and splits each table's history from its queries. *Reassess* at the first release tag (STD-14@1 §R2), or when a change to the chain makes a `migrate` unit worth cutting.

2. **Archive importer and its tables.** Retained because ORB-26657 imports each archive inside the write's own transaction and removes it after the commit. The import therefore uses the write's connection, and the removal waits for that commit. Retaining the archives is the STD-14@1 §R1 entry above, and this placement follows from it. *Reassess* when the export gate in that entry closes (Daniel approves removal and an export keeps the archive tables), or at the first release tag. Removal retires the importer, `replay_forgets` and the forget code over archive rows together.

3. **Legacy detection and refusal.** Retained because a store whose records never moved must be refused, not read: this build has no file decoder (ORB-26657). The refusal is the guard against reading a file store as an empty one. *Reassess* when no supported store can still hold file-store inputs. The designer checked the Mac and the box; Daniel confirms whether any other supported store does (ORB-28594 advice recorded on this task, 2026-11-26T02:10Z). Then R17 deletes the detection, the refusal and the stamp reads together.
   - **Call pattern.** R44 asks for the legacy unit to be called only when a store opens or upgrades. `refuse_before_write` runs before `open_new_writer` creates or upgrades `scribe.db`: via `Store::preflight_write` before audit admission (`composition::declare_audit`, `composition::execute`, `store migrate`) and via `Store::begin` at the start of every write transaction, reading through `sqlite::read_snapshot` so no SQLite sidecars are created before the refusal decision. `begin` then calls `import_at_write`, which calls `file_store_items`, at the start of every write transaction. Each such call reads up to five small JSON stamp files. The import itself does nothing when no leftovers or archives exist. The reads call `refuse_file_store` only when the documents are not in `scribe.db`. This second deviation is recorded here and changes with item 3.

4. **Forget over archive rows.** Retained because a forget erases archived rows in the same transaction as the live rows. A forget that spans two databases cannot commit once (ORB-26657). The helpers sit in `legacy/forget.rs`, so the live forget path imports from the legacy unit, which R44 says the live path must not do. *Reassess* with item 2. The forget tests in `crates/scribe-core/src/tests/store/archive.rs` cover the erasure that stays, and they must be reviewed before any removal.

5. **Format-24 memory count.** Retained because the memory view reports unread `m-<n>.md` files so the user sees the warning until the next write archives them. It reads no content. *Reassess* with item 3.

6. **Serde and rule reads of superseded shapes.** Retained because each accepts a value or field an existing store still holds. R16 requires a persisted shape to read its old keys rather than reject them. Moving one out needs a separate wire type per record, which R16 allows only where the domain shape diverges. This entry does not decide whether these go. STD-14@1 §R1 treats pre-release shims as deletable, and the archive entry does not cover these, so Daniel decides them with the STD-14 question. *Reassess* at the first release tag or when Daniel decides that question. Before removing any of them, check stored values as the ORB-28921 entry requires.

### Reconciliation with the archive-retention entry

- This entry removes no code, data or reader. The archive retention and its export gate stay as recorded.
- That entry says ORB-28767 should cite STD-14@1 §R1 as well as this rule. This entry cites both.
- ORB-28629 still owns only the obsolete root audit importer and decision 50. It does not own the archive tables, the `MIGRATIONS` chain or the forget code over archive rows.

### Consequences

- Cost: the six boundaries above stay spread until a reassessment trigger fires. Each has one named owner file in the table.
- Cost: R44 has no gate. The dependency check that `checks.md` names needs a `legacy` or `migrate` unit to check, so it cannot be added before that unit exists. The rule is review-only until then.
- Cost: the detection on every write is a small I/O cost on the write path. It changes with item 3.
- Names: the modules are `import`, `archive` and `documents`, not the `legacy` or `migrate` names R44 gives. This entry does not rename them.

## The npm package is a download proxy

**Recorded:** 2026-11-29 · [ORB-31052]
**Code anchors:** `npm/scripts/install-binary.js::install`; `npm/bin/scribe.js::main`

### Context

The release workflow already publishes one binary and one SHA-256 sidecar per
target. npm users need a package that installs that same binary. The `scribe`
command npm installs is a Node script that starts it, and hooks and terminals
call that command as they would the binary itself.

### Decision

`@orbit-tools/scribe` carries no native binary. Its version is the release
version. Its installer downloads that tag's asset over HTTPS, checks the
sidecar digest and renames the binary into place only after the check. The
first run does the same when npm skipped the postinstall. Publishing is
Daniel's, by hand ([Releasing](../../../RELEASING.md#publish-to-npm)).

The command shim starts the binary in the caller's process group, passes on
`SIGINT`, `SIGTERM` and `SIGHUP`, and waits for it. It sets no deadline and
never kills the binary on its own. This deviates from STD-03@2 §R11, §R12,
§R13 and §R22. A new process group would take the binary out of the terminal's
foreground group, so it could no longer read the terminal or follow job
control. A deadline would end whatever the caller asked Scribe to do, and the
caller already owns that limit.

The first-run installer is not the terminal-facing binary. It has no stdin and
needs no job control, so the shim runs it in a process group of its own and
follows STD-03@2 §R12 and §R13 for it. A signal sent to the shim alone sends
`SIGTERM` to that group, forces `SIGKILL` after three seconds, waits until the
installer is reaped and sweeps the group, then ends with the received signal.
The binary is never started after a cancellation, and the installer cannot
install once the shim has returned.

### Consequences

- The package and the other install routes ship identical binaries.
- Cost: an install needs GitHub as well as the npm registry, and the sidecar
  comes from the same release as the binary, so it detects corruption but not a
  compromised release.
- Cost: a signal sent only to the shim reaches the binary but not the binary's
  own children, and the shim sweeps no process group when the binary exits.
- Cost: a hook that runs the npm command needs Node on its `PATH`.

### Alternative

Publish one package per platform holding the binary. An install would need only
the registry, but each release would publish five immutable packages whose
binaries have to be proved equal to the release assets.

## A released plugin accepts fields it does not know

**Recorded:** 2026-12-22 · [ORB-40380]

### Context

Scribe 0.8.0 added a field to a pass step's output. The installed 0.7.2 plugin
declared that output closed (`additionalProperties: false`), so Orbit refused
every step, Scribe recorded no failure and summaries stopped for a day and a
half.

### Decision

The top level of each plugin output schema stops refusing undeclared fields.
The schemas are part of the plugin's recorded contract, so the change goes in
with the next release's version bump. Scribe's tests still refuse a field no
schema declares. `scribe status` and the brief report any other mismatch by the
absence of a success.

### Alternatives

- **Compare versions at each step.** Rejected: released plugins send none.

### Consequences

- Cost: plugins up to 0.8.1 still refuse an added field, so Scribe and its
  plugin are upgraded together.

## Antigravity is a transcript-only provider

**Superseded by:** [Scribe prepares and verifies model work that Orbit runs](#scribe-prepares-and-verifies-model-work-that-orbit-runs) (model config and routing)

**Recorded:** 2026-11-28 · [ORB-29933] ([ORB-30023] settlement, option A)
**Code anchors:** `crates/scribe-tools/src/transcript/antigravity.rs`; `crates/scribe-core/src/app/session/catalog.rs`
**Principles:** CP-1 over CP-4: keep Antigravity transcript-only rather than silently routing its transcripts to another provider's CLI transport.

Antigravity joins Claude Code and Codex as a local transcript source. The
checked conversation path and host-attributed typed inputs preserve the
same write-authority boundary. This extends the provider list in
[the 2026-11-21 decision](#scribe-reads-claude-code-and-codex-sessions-only).

Antigravity supplies no direct CLI model transport. Model work uses the
Orbit jobs' configured crews. Selecting Antigravity as a CLI transport
or in model config refuses the request before spawning a model process
or resolving model credentials. In particular, an Antigravity-origin
request cannot silently select the Claude CLI. The native Antigravity
plugin owns lifecycle hooks (ORB-29934).

### Alternatives

- **Fall back to Claude CLI for Antigravity model work.** Rejected: it would
  send Antigravity transcripts to another provider silently and hide
  provider-selection mistakes.

### Consequences

- Cost: Antigravity chats cannot be summarised through a direct local CLI
  model transport and depend on configured Orbit jobs until a native worker
  path exists.

## Scribe prepares and verifies model work that Orbit runs

**Recorded:** 2026-11-28 · ORB-28144 · Daniel's direction on [ORB-27911] and approval on [ORB-28109]
**Code anchors:** `crates/scribe-core/src/config.rs`, `plugin/.orbit-plugin/plugin.yaml`, `clippy.toml`
**Superseded by:** [Scribe runs its own agent work, confined with cw-sandbox](../worker/4_decisions.md#scribe-runs-its-own-agent-work-confined-with-cw-sandbox), for each provider once Scribe's own worker ships for it; until then this stands

### Context

Daniel's direction on [ORB-27911]:

> "scribe should just be a cli tool, exposing tools for agents to
> query/update. Any operations that require agent invocations (e.g. session
> pass; delete "ask" entirely, not needed) should be executed as orbit
> jobs with agent_invoke activities, passing the transcript data or
> whatever."

On November 25, Daniel answered "Approve" to §19 with his four answers
([ORB-28109]). He said "configurable. let's go with haiku for both for now.
if we see issue, we can revise later" for crews, "keep" for
`[instructions]`, "keep for now" for the generated Codex Orbit package, and
"yes" for refusing an unspecified group close summary.

### Decision

Orbit runs the four schema-bound activities through configurable crews that
default to Haiku. Scribe prepares inputs and applies answers after verifying
their provenance, shape, bounds, redaction and optimistic checks. The
Scribe binary spawns no child and the exec backend has no network or
environment grants. (Narrowed 2026-12-05: `scribe update` alone runs supervised children; see
[`scribe update` runs supervised children](#scribe-update-runs-supervised-children).) Group close requires a supplied summary or explicit
`--no-summary`. The generated Codex Orbit package stays.

### Alternatives

Keep the CLI model adapters as another execution path. That would retain a
second model boundary and the grants for its process, credentials and
network access.

### Consequences

- `[instructions]` overrides for the activities and `[user] name` still
  reach the prepared inputs.
- The three default credential variables remain redacted when their values
  are present. Explicit `[redact] env` variables still require values for
  writes.
- Cost: a host with custom model credential names must move them to
  `[redact] env` before removing `[models]` and `[codex.models]`.
  The approved design called for accepting the old tables with a warning.
  As Daniel noted on November 26 in ORB-28144, Scribe now adopts STD-14@1
  §§R1–R2. Following the workspace standard, config load refuses those tables. The retired
  `[instructions] ask` key goes with the model settings.

## Width in a terminal table goes to prose, and columns a detail view shows may be left out

**Recorded:** 2026-11-29 · ORB-30262 · first version approved by Daniel on 2026-11-29; after review he approved, the same day, a stated drop order and the kit rule that a table never runs past the terminal, which the 80-column fit applies; not built

A review of every list on a 140-column terminal found one-line rows whose
width went to the wrong columns: `session list` cut `TITLE` to 14 characters
beside a 73-column `TOPICS`, and `proposal list` cut `REASON` to 7 beside a
55-column `ADMITTED`. The cause was the rule that only the last free-text
column is cut.

Decided in [specs/terminal-tables.md](specs/terminal-tables.md): every
free-text column of a list is truncatable and shares one cap, each list names
its optional columns and the order they go in, every list fits an 80-column
terminal, and `search` cites a session by its display id. The fit itself is the kit's and is added there, never
written in scribe (ORB-30261).

The alternative was to keep one truncatable column per table and hard-code
caps for the others, as `search` does for `TITLE` at 40 columns. Each cap is
a guess that is wrong at some width.

Cost: the columns a list shows on a terminal depend on its width, and scribe
waits on a kit change. A reader who needs a left-out column runs the detail
command or passes `--json`; stderr names what was left out.

## An entry ID wider than the terminal is cut (STD-01@6 §R37)

**Recorded:** 2026-11-29 · [ORB-30443]
**Code anchors:** `crates/scribe/src/output/entry.rs`
**Principles:** CP-3 over CP-1: keep the table's no-wrap terminal fit invariant at impossible narrow widths while preserving full IDs in plain and JSON output.

STD-01@6 §R37 requires both fitting the terminal and never cutting a fixed
cell. When an entry ID alone exceeds the terminal width, both cannot hold.
Scribe retains its existing fit: after the other columns are dropped, the
ID is cut to the available width with an ellipsis. This is a deviation from
§R37's fixed-cell rule only for this extreme entry-list case. At a width
that fits the ID it remains whole; plain and JSON retain the complete ID.
The alternative is to print a row wider than the terminal, contradicting
the previously approved no-wrap behavior.

Cost: a user at such a narrow width cannot copy the full ID from the table;
widening the terminal or using plain or JSON output recovers it. Reassess if
the shared table kit and the standard settle this impossible-width case
differently.

## Human views print one short UTC time; piped output keeps the full instant (STD-01@5 §R38, §R9)

**Recorded:** 2026-11-29 · ORB-30359 · settled by the chief (0-chief) as conformance to an adopted standard in a prerelease app (STD-02 §R44)
**Code anchors:** `crates/scribe/src/output/common/table.rs` (`short_time`, `Clock`), `crates/scribe/src/output/common/detail.rs`

STD-01@5 §R38 says a human view prints a time in one short UTC form used
across the whole CLI, `HH:MM` for today and `MM-DD HH:MM` for an earlier day,
not a full RFC 3339 stamp. Scribe printed two human forms: list tables the
UTC date alone (`YYYY-MM-DD`), and every `show` view the full RFC 3339 instant.

Decided, in [specs/output-contract.md](specs/output-contract.md):

- Every table-mode view, list and `show` alike, prints a time through one
  helper, `short_time`: `HH:MM` for a time on the invocation's UTC day,
  `MM-DD HH:MM` for any other day, with both read in UTC. The invocation's
  time is read once in `main` and passed down, so the output layer reads no
  clock of its own.
- Piped output (what the default `--format auto` writes when stdout is not a
  terminal) is not a human view. It is the piped form of STD-01@5 §R9, read by
  `cut`, `grep` and scripts, and a form that depends on today's date would make
  the same record print differently from one day to the next. Piped output
  keeps the full RFC 3339 instant, as it always did (§R38 leaves the full stamp
  to machine output, §R11, and the piped form is one).
- JSON output and every stored timestamp are unchanged.

The alternative was to keep the date-only list form and record a deviation
from §R38 for `show`. That leaves two human forms, which §R38 asks a CLI not
to have.

Cost: a table time carries no year, so a record more than a year old reads
the same as one from the current year; `--json` or piped output has the
full instant. A time printed after midnight UTC changes form (`09:05`
becomes `11-29 09:05`), so a saved table is not stable across days. The
golden fixtures hold dates before the day the goldens run, so they print
the earlier-day form; a unit test with a fixed clock covers the other.

## Command audit moves to the kit’s write-ahead log

**Recorded:** 2026-11-29 · [ORB-28629] · decisions 49 and 50.
**Code anchors:** `crates/scribe-core/src/composition/execute.rs`; `crates/scribe-store/src/store/tx.rs::Store::transaction_and_cleanup`; `crates/scribe-store/src/store/export.rs`
**Principles:** CP-1 over CP-4: admit audit starts before commit so a failed audit prevents unlogged writes, and share one kit audit log across Constellation tools (CP-3).

Daniel approved write-ahead audit and full coverage. Single mutations start before
dispatch. Itemized events admit their actual effects before SQLite commits and settle
after output. Exports pair starts and outcomes by ID and show an unmatched start as unknown.
Memory prepare and deterministic refresh admit a recovery item when their write
imports archives or schedules pending journal replay. The item remains successful
when a subsequent model-needed response or post-commit cleanup error occurs;
preparation with no recovery has no item.

Scribe had no release tags at scope review. Daniel’s prerelease direction was
“when an app has never had a release (no tag release), there is no need for legacy support (STD-02 §R44). no user == no need for support”
(STD-02@8 §R44, STD-14@1 §§R1–R2). Under decision-50, Daniel exports his live
store once with the current binary before upgrade. Schema 21 then drops the old
audit table. The root `audit.jsonl` belongs to the kit. Retained archive records
remain subject to forget.

### Alternatives

- **Keep an in-database SQLite audit table with post-hoc warning-only logging.**
  Rejected: it diverged from `cw-app`'s write-ahead audit log, could not
  prevent an unlogged write on audit failure, and left failed commands outside
  one uniform log.

### Consequences

- Cost: a failed kit audit start blocks the write (`audit_start_failed`, even
  in hooks), a post-output settlement failure can leave an unmatched `unknown`
  start in `audit.jsonl`, and schema 21 drops the pre-kit SQLite audit table
  without an in-place migration.

## `scribe update` runs supervised children

**Recorded:** 2026-12-05 · ORB-32355 · formation request req-g-11-6440a92a (Daniel chose option A); the advisor's eight conditions on ORB-32355
**Code anchors:** `crates/scribe-core/src/app/update/flow.rs` (the `Children` port), `crates/scribe-core/src/app/update/child.rs` (its adapter), `crates/scribe-tools/src/fs.rs` (`replace_file`, `read_no_follow`), `install.sh` (the receipt), `clippy.toml`
**Principles:** CP-1 over CP-4: a release is verified and installed only when the user's request covers it, and anything else is refused with the command to run, never replaced silently.

### Context

Daniel asked for `scribe update`, modelled on `orbit update`: install the
newest or a named release, verify it before replacing anything, upgrade an
npm-owned binary through npm, then converge the skill and hooks `scribe init`
scaffolded. Two existing boundaries forbid it. Scribe opens no socket
(STD-02@11 §R6), and [the model-work decision](#scribe-prepares-and-verifies-model-work-that-orbit-runs)
says the binary spawns no child. A release must be downloaded, and only the
new binary embeds the new skill, so convergence must run the new binary
(STD-03@2 §R26). This decision narrows that "spawns no child" sentence to one
exception; the socket ban and the `std::net` lints stay as they are.

### Decision

At [ORB-32355], `scribe update` was the one command that ran supervised
children. Later worker work widened the `cw_supervise::run::Run::run` boundary
to three approved callers (`clippy.toml`, `ARCHITECTURE.md`): `app/update/child.rs`
(`scribe update`), `app/work/call.rs` (confined provider calls added in
[ORB-40709]), and `app/session/timer/manage.rs` (timer service-manager
requests added in [ORB-41071]).

- **One boundary.** The update app owns a port, `flow::Children`, with four
  operations. Its one production adapter, `apps/update/child.rs` in
  scribe-core, runs exactly four fixed argument shapes and never a shell:
  `curl <fixed flags> <url>`, `npm install -g --offline --no-audit <verified-archive.tgz>`,
  `<new binary> --root <root> --provider <p> --json init --target <dir>`, and,
  where the binary was replaced and there is no project,
  `<new binary> --root <root> --json summary refresh` (ORB-43138).
  The CLI crate runs nothing (STD-02@11 §§R7, R42). `clippy.toml` bans
  `cw_supervise`'s `Run::run`, and one statement-scoped `#[expect]` in
  `child.rs` allows it, as in the ORB-28889 precedent.
- **Supervision.** Every child runs under the kit's `cw-supervise`: its own
  process group, a wall-clock deadline (30 minutes a download, 15 for npm, 180
  seconds an `init` or a refresh), `SIGTERM` then `SIGKILL`, a reap and sweep on every exit
  path, and drained, byte-capped stdout and stderr (STD-03@2 §§R11–R15).
  `curl` also gets a connect timeout and an idle deadline (`--speed-limit 1
  --speed-time 60`), so a stalled transfer ends while a slow live one
  finishes (§R22). It runs without `--retry`: a retried transfer to stdout
  could splice two attempts' bytes.
- **Environment.** Every child starts from a cleared environment plus an
  allowlist (STD-05@1 §§R10–R12): `PATH`, `HOME`, `USER`, `LOGNAME`, the
  locale and `TMPDIR`; `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS` for
  the new binary (so Linux can reach systemd's user manager when refreshing an
  installed timer, ORB-41506); the proxy and trust-store variables for `curl`
  and `npm`; the npm prefix, registry and user-config variables for `npm`. No
  credential reaches a child. The one `SCRIBE_` variable is
  `SCRIBE_SERVICE_MANAGER`, for the new binary only: it stops an installed
  scribe from managing any job, so a child without it would change a job its
  parent may not (ORB-43138).
- **The new binary writes its own job** (ORB-43138). After a replacement this
  process is the old version: its path may name a deleted file and its job may
  use an invocation the new version does not have. `summary refresh` is hidden
  because only `update` needs it. It writes no store, and its audit line is
  admitted only where it writes the job. A release without it (an older one
  named with `--version`) leaves the job, and `update` names that release's
  `status` as the next step. Running the new binary's `init` in a scratch
  directory instead would record a project the user never set up.
- **One release.** Without `--version`, the newest release is resolved once
  to an exact tag, and every download, npm spec and reported command uses
  that tag (STD-03@2 §R27).
- **Forward only without `--version`** (ORB-37963). When the newest release
  resolved that way is older than the running binary, `update` refuses with
  `update_downgrade_refused` before any download, replacement or convergence,
  and names the way to install it anyway: `update --version <release>
  --target <dir>` for the same project, after the by-hand install for an
  unowned binary. `--check` reports the binary as `newer` (an added `binary`
  value) with that step. An equal release is current as before, and an
  explicit `--version` installs the named release whether it is older or not.
  The alternative, installing whatever release is marked newest, lets one
  mis-marked or older signed release replace a newer binary unasked. Cost: a
  user who does want the older release names it with `--version`.
- **Explicit only.** Nothing checks for or installs a release unless the user
  runs `scribe update`; `--check` only reports (STD-05@1 §R20).
- **Signed list decides trust.** Every release publishes `scribe-checksums.txt`
  (`sha256sum` lines for `install.sh`, the versioned npm archive and each
  binary) and a detached RSA
  PKCS#1 v1.5 signature over it, `scribe-checksums.txt.sig`. `update` fetches
  both and verifies the signature against one trusted key before it reads any
  digest, then takes the binary's digest only from that verified list. A
  signature that does not verify replaces nothing. The trusted key is the
  compiled `scribe-release-key-2` (`release-signing.pub`; rotated from
  `scribe-release-key-1` on 2026-12-19 in [ORB-37961], see `RELEASING.md`). With
  `SCRIBE_RELEASE_PUBLIC_KEY_FILE` set, `update` trusts the PEM it names for
  that run instead, but reads the override when an installer-owned or npm-owned
  installation needs a new release. On that path, a missing
  `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1` or unreadable
  key is refused before the checksum list or binary is fetched; without
  `--version`, latest-release metadata may already have been fetched. `--check`,
  an already-current install and unowned binaries do not
  read the override. That is the override `install.sh` honors too; it exists
  for the offline installer harness and key-transition drills, never a normal
  install. Releases before
  the signed list carry none, so `update` refuses them. The per-file
  `.sha256` sidecar stays published for existing consumers, and `update` does
  not fetch it.
- **Provenance decides ownership** (STD-03@2 §R29). `install.sh` writes
  `.scribe-installed.sha256` beside the binary it installs. When that receipt
  matches the running binary, `update` downloads the binary into memory, checks
  it against the verified signed list, stages a `0755` file beside the
  executable, renames it over, and rewrites the `0644` receipt. Both modes are
  set explicitly, as `install.sh` sets them, so a restrictive umask cannot
  narrow an installed binary ([ORB-39144]). A binary
  inside an `@orbit-tools/scribe` package (its `package.json` names the
  package) is npm's: `update` runs npm and never writes the file, then
  requires the manifest to name the release and the binary's digest to have
  changed. Otherwise the `npm` on `PATH` upgraded another prefix (another
  Node, a project-local or `npx` copy): `update` reports
  `npm_not_upgraded` with the command and converges nothing through the old
  binary. An npm that replaced the package but ran no postinstall (npm 12
  blocks install scripts by default; `--ignore-scripts` skips them) leaves a
  manifest naming the release and no binary: `update` reports
  `npm_binary_missing` with the commands that restore it, the package's
  `scribe` command (which downloads and verifies the binary on its first run)
  through `env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node
  <package>/bin/scribe.js --root <root> update --version <release> --target <dir>`, named by
  path because a bare `scribe` may be another install that cannot download this
  package's binary. The `env -u` prefix clears the wrapper's two documented
  overrides for that command only: `SCRIBE_BINARY` would run another binary,
  and `SCRIBE_SKIP_DOWNLOAD=1` would make the installer write nothing, so a
  recovery run from a shell that sets either would leave the binary missing.
  If the package, project or data directory path is not UTF-8, the diagnostic instead
  directs the user to install the verified release in a chosen UTF-8 directory,
  enter the original project with the shell's native path handling, and run
  that native binary with `--root <root>` (or referring to the selected root when
  it cannot be quoted portably) and `--target .`. Node's string paths and arguments
  cannot reliably carry those native bytes. This changes the project hooks to
  the separate installation; the original npm package remains to be repaired
  or removed.
  Nothing converges until then.
  The printed package-scoped approval (`npm install -g --allow-scripts=…`) is
  offered with its condition, that `npm config get ignore-scripts` prints
  `false`: npm's `ignore-scripts` overrides `allow-scripts`, so an approval
  under it runs no postinstall and reports nothing (npm 12.0.2). After an
  approved reinstall, the retry names the restored package binary by path so
  another installation earlier on `PATH` cannot receive the project update.
  Paths in printed commands are shell-quoted when they need it. A path that
  contains a control character, line or paragraph separator or bidirectional
  mark is never printed inside a command, because the output sink escapes
  those and portable `sh` quoting cannot show them safely. A project path then becomes
  `--target .`, run from the project directory; a package or binary path
  becomes a placeholder; a data directory path is left out and referred to.
  If the executable path exists but cannot be read as a
  regular file, update reports `npm_binary_unusable` and converges nothing;
  repair or reinstall the package before retrying. Anything
  else, such as `make install`, a copy, or a binary changed since it was
  installed, is reported with the commands that install the release by hand,
  and never replaced. The installer and updater serialize their binary and
  receipt writes with the persistent `.scribe-install.lock` advisory lock in
  the installation directory beside the receipt, so a read-only or
  differently owned parent does not stop an install or update that can
  write the installation directory itself. During the lock-directory transition,
  both writers first acquire the preceding generation's persistent parent
  lock, then the installation lock. If the parent lock is absent and its
  creation is denied, by permission or by a read-only filesystem (`EROFS`),
  they use the installation lock alone; an existing inaccessible or unsafe
  parent lock is refused. Both lock files must remain in place while
  any writer may use them. This writer coordinates with the preceding
  parent-lock and installation-lock generations, but those two prior
  generations still do not coordinate with each other. An earlier generation
  that never locked is not serialized by this protocol.
  After acquiring it, update checks both the binary and receipt against the
  original digest, so a concurrent installation or update is not overwritten.
  The installer requires Perl for the portable lock on Linux and macOS. The staged file
  moves to a fresh name past a leftover one. If the receipt cannot be rewritten after
  the binary was, the two disagree and the next `update` reports the binary
  as unowned with the `install.sh` commands, which record both again.
  Replacing needs Unix; off Unix `replace_file` returns unsupported and
  `update` reports the commands.
- **Fallback.** When `curl` or `npm` is missing or fails, or an `init`
  fails, `update` stops and reports the exact commands to run instead (the
  request's option C).
- **Tests.** The convergence spawn takes the new binary's path from the
  caller. Tests pass a substitute port in unit tests or a substitute release
  script in integration tests, and the adapter refuses to run a test harness
  binary (STD-03@2 §R19).
- Convergence runs for each provider whose `scribe-init.json` receipt is in
  the working directory or `--target` and whose project `scribe init`
  recorded in the data directory (`init_targets`, schema version 31, keyed by
  provider and the canonical directory's path bytes). A receipt with no
  record is reported under `unrecorded` with the `init` that records it, and
  nothing is written in that project (STD-05@3 §R1, §R21: authority comes from
  host-owned state, not from a file in the directory). `update` only reads the
  record; a record it cannot read converges no project and still updates the
  binary. `update` converges only the directory it is given, so it finds no
  other project. `init`'s refusals stand: user edits stop it, and hooks are
  never trusted.

### Alternatives

- Add an HTTP client crate. That is closer to `orbit update`, but it opens a
  socket in scribe and adds a TLS stack to the supply chain. The process
  boundary is needed for npm and convergence anyway.
- Print the `curl`, `npm` and `init` commands instead of running them
  (option C). That needs no new boundary, but it does not update anything,
  which is what was asked. It remains the fallback.
- Replace any binary that is not npm's. That would overwrite a `make install`
  build or a copy no installer recorded (STD-03@2 §R29).

### Consequences

- `curl` is required on `PATH` for an installer update and for the
  newest-release lookup. `install.sh` already requires it.
- The newest-release lookup is unauthenticated, so GitHub's limit of 60
  requests an hour per address applies. `--version` skips the lookup.
- A binary installed before `install.sh` wrote receipts is reported, not
  replaced; reinstalling once with `install.sh` records it.
- A project not in the working directory needs `--target`. Each initialized
  project converges with its own `scribe update --target <dir>`.
- A project initialized before `init` kept the record has a receipt and no
  record. `update` reports it with the `init` that records it in the data
  directory `update` read: the command carries `--root` (absolute, as the
  convergence children get it), because an `init` without it records in
  whichever directory it resolves and the selected one would keep reporting
  the project (STD-01@7 §R21, STD-05@3 §R1). The other commands `update`
  suggests, the `init` to rerun after a convergence failure and the manual
  install's closing `scribe update`, carry the same `--root`. A root that
  cannot be quoted portably is left out of the command and referred to by
  how the user selected it, never printed. Running that
  `init` once records the project (`recorded: true`). It is an ordinary
  `init`: files already current stay unchanged, but a binary at another path
  or a newer bundled skill also updates owned files (`changed: true`), so the
  user reviews the provider hooks. Recording is explicit rather than
  automatic, because only the user knows which receipts are theirs.

## A `now` item is admitted by checks in code, not by the prompt

**Recorded:** 2026-12-05 · approved by the owner 2026-12-05 · built by ORB-32699 (format and migration), ORB-32700 (owner, continuation and name checks), ORB-32701 (date resolver), ORB-32702 (close) and ORB-32703 (brief window, weekly settling, `profile_named`, `search --kind memory`)
**Code anchors:** `crates/scribe-core/src/app/memory/rule.rs` (`check_one`, `drafts`, `plan`, `block`, `shown_now`, `settles`, `names_in`), `crates/scribe-store/src/contract/memory.rs` (`Stem::new`), `crates/scribe-core/src/app/memory/verb.rs` (`checked_passed`), `crates/scribe-core/src/app/search/rule/memory.rs` (`memory`)

### Context

Design §15.5 says a `now` item is something the user plans, attends or must
meet, and that a task an agent was told to run is refused. In code, the only
admission tests were that the quote is a verbatim span of the user's turn and
that the date is plausible. The rest was a sentence in the prompt. On one
user's store, all six `now` items were in the past and on the brief, and none
was the user's own plan: an agent task, three notes on continuing the work
the next day, a same-day release wish and a same-day shift. Every body named
the user by name.

### Decision

Specified in design §15.4–§15.6 (the `now` amendment).

1. **Admission is checked in code.** Fixed phrase lists and patterns refuse
   agent tasks (`memory_agent_task`), continuation notes and same-day or
   next-day plans (`memory_continuation`), a date the quote does not say or
   that does not match its words (`memory_date_unsaid`,
   `memory_date_mismatch`, resolved by the fixed `memory::when` against the
   turn's local date), and a known user name in the title or text
   (`memory_named`). The item keeps the dating quote as `said`. Events and
   deadlines dated today or tomorrow stay admissible.
2. **A refused agent task or continuation note goes to the session record's
   `next` list,** not to memory and not to a `handoff` entry.
3. **The brief shows an open `now` item until 2 days after its date,** as
   `due <date>` and then `passed <date>`, and never a closed one. A session
   can close an item as `happened` or `cancelled`. The 14-day tail stays in
   `now/` and in `scribe search --kind memory`, and the weekly job settles
   closed items at its first run after the close, as well as items more than
   14 days past their date. It promotes a settled item to a milestone when it
   qualifies (never a `cancelled` one), moves the rest to `memory_history`,
   admits no new `now` item, and refuses a known user name in a generated
   profile section or a promoted milestone as `profile_named`.
4. **`now` files written before the amendment move to `memory_history`** in
   the store upgrade, as `legacy_unverified`, with known user names replaced
   by "the user". Their quotes cannot be re-checked.

### Alternatives

- A stronger prompt and a larger model. The one sentence that should have
  refused the agent task was already in the prompt, and a fast crew does not
  always follow it; a prompt rule cannot be checked or counted.
- A shorter 14-day window alone. It removes stale items from the brief
  sooner but still admits agent tasks and continuation notes.
- Drop continuation notes instead of routing them. The model usually lists
  the step in `next` already; routing keeps the rare one it does not, at the
  cost of a dedupe test.
- Re-check the legacy items, or delete them by hand. They have no `said`, so
  the new checks cannot run on them, and deleting loses their history and
  the audit reason.

### Consequences

- The store format bumps once, for `said` and `closed`.
- Seven new refusal codes and `routed: <n>` appear in the pass's tally and
  audit line; `profile_named` joins the weekly job's refusals. The job reads
  the user's names from the OS account and `[user] name`, not the session's
  git `user.name`, since a refresh has no session cwd.
- `scribe search --kind memory` is a fourth record kind. It refuses `--tag`,
  `--project`, `--topic` and `--group`, which memory does not carry.
- Cost: fixed English phrase lists refuse some real plans (a user's own
  "I'll pick up the car on Friday" is refused as a continuation note) and
  read no other language; a refused real plan lands in `next`, not memory.

## Scribe-store is laid out by what each unit holds: driver, codec, repository, legacy, store

**Recorded:** 2026-12-06 · [ORB-32790] · **Daniel's direction** (he approved [specs/store-layout.md](./specs/store-layout.md), [ORB-32340], by merging it on 2026-12-06, with its two recommended choices)
**Code anchors:** [specs/store-layout.md](./specs/store-layout.md); `crates/scribe-store/src/driver/`; `crates/scribe-store/src/codec/`; `crates/scribe-store/src/repository/tombstone.rs`; `crates/scribe-store/src/legacy/import.rs` (the importer and import types); `crates/scribe-store/src/store/tx.rs` (the write and `Tx` forgets); `scripts/check-dependency-direction.sh`; `ARCHITECTURE.md`

Supersedes the store layout of [Scribe is laid out by app, in four crates: scribe, core, store and tools](#scribe-is-laid-out-by-app-in-four-crates-scribe-core-store-and-tools) and [Legacy readers, migrations and the importer stay spread (STD-02 R44)](#legacy-readers-migrations-and-the-importer-stay-spread-std-02-r44).

### Context

`scribe-store/src/db/` held five different things: the storage mechanism,
the record formats, the SQL of each table family, the file store's leftovers
and methods of `Store`. Its name says nothing about what it owns (STD-02
R43), `repository/` holds no SQL, and `Store` is implemented in 21 places.
The layout by app settled `db/`, `repository/` and `contracts/` before
rust-cli-template had a store layout to follow, and the R44 entry left the
importer, the migrations and the legacy readers spread across `db/`.

### Decision

1. **The store's units are `driver/`, `codec/`, `repository/`, `legacy/` and
   `store/`,** imported in that order, as [the spec](./specs/store-layout.md)
   lays out. `db/` goes away in ten slices that land one at a time.
2. **`legacy/` is gathered now** (the spec's first choice). Slices 2 and 9
   move the importer, the refusal and the archive erasure into it. The
   migration steps go to `driver/sqlite/schema/`, not `legacy/`: they are the
   live schema. The deviation from STD-02 R44 shrinks to a forget's call into
   `legacy/`.
3. **`Snapshot` and `Tx` live in `store/`** (the second choice), not in
   `repository/mod.rs` as in the template, because a forget and a read of a
   root with no database reach `legacy/`, which sits above `repository/`.
4. **Slice 1 moved the mechanism and the formats.** `driver/sqlite/` holds
   the connection, the writers, WAL truncation, error mapping and the write
   scope; `driver/sqlite/schema/` holds `MIGRATIONS`, in the same order with
   the same text, and every step in the file of its table family (the
   unnamed step 21 is now `V21`); `driver/files.rs` is the store's use of
   `cw-fs`; `codec/` holds the record formats and the log check. No body
   changed: `db/mod.rs` re-exports the moved items under the `db::` names
   the bodies still in `db/` and `repository/` call them by, until their
   slices move them.
5. **`is_forgotten` stays in `db/mod.rs` until its callers leave `db/`.**
   The slice-1 task asked to move it to `repository/tombstone.rs`, with one
   exception to the move-only rule that Daniel approved (decision request
   req-g-11-9073969c, option b): its signature names a result alias that
   `driver/sqlite` exports instead of `rusqlite::Result`, because
   `repository/` may not name `rusqlite` and no `repository/` file is
   exempted from that ban. The move itself cannot land in slice 1. Every
   caller of `is_forgotten` is in `db/` (`sessions.rs`, `messages.rs`,
   `groups.rs`), and `repository/` imports `db/`, so `db/` importing
   `repository::tombstone` closes the cycle `db -> repository -> db`, which
   STD-02@11 §R39 forbids ("an item that two units both need moves to the
   lower of them") and the gate rejects. It stays unchanged in `db/`, the
   lower unit, and moves to `repository/tombstone.rs`, with the approved
   signature exception, in the fold that takes its last `db/` caller into
   `repository/` (slices 4, 6 and 7).
6. **Slice 2 leaves the import type definitions in `db/write.rs`, and a move
   may retarget an inline path.** Amended 2026-12-08 [ORB-33736], after the
   first run of slice 2 stopped on the cycle `db -> legacy -> db`
   [ORB-32791]. `legacy/` imports `db/` until the folds, so `db/` names
   nothing in `legacy/` (STD-02@11 §R39, as in item 5). The pending write
   holds a `Move`, an `ImportCheck` and an `Imported`, so the definitions of
   `Imported`, `Move`, `ImportCheck` and `ImportFacts` stay in `db/write.rs`
   and move to `legacy/import.rs` once `legacy/` no longer imports `db/`: in
   slice 9, or in slice 10 with the write. The `impl ImportFacts` block,
   `archives_pending`, `Store::migration_pending` and
   `Store::import_file_store` move to `legacy/import.rs` in slice 2. A move
   still changes no body, except that a path written inline that names a
   moved item is retargeted, as a `use` line is. Slice 2 has three: in
   `archives_pending`, and the calls to `scrub_entry` and `scrub_session` in
   `repository/entries.rs` and what is now `repository/sessions/forget.rs`.
   Daniel, 2026-12-08 about 02:18Z, in the chief's chat, to
   "Approve the ORB-32791 spec
   amendment as the advisor recommended?": "Approve it".
7. **Slice 9 coordinates both halves of a forget in `Tx`.** The entry
   forget erases cited live messages before erasing archive residue. The
   session forget registers the session if needed, erases the archive rows,
   then erases the live session rows, documents and memory in one savepoint.
   The live path's STD-02 R44 deviation is the call from `Tx` to
   `legacy/forget.rs`. The importer and refusal are functions; the import
   types now live in `legacy/import.rs`. The store-wide exporter joins the
   write in the interim database module so `legacy/` can use `repository/`.
8. **Slice 10 finishes the store layout** [ORB-32799]. The store's root type,
   read view, transactions, seed and export live in `store/`. The repository
   contexts carry callbacks for missing databases and post-commit work.
   Shared filenames and the lock default live in the driver, and `Skipped`
   lives with the store errors so the lower units can use them.

### Alternatives

- Keep the layout by app and the spread legacy readers. `db/` keeps
  holding five things and `repository/` stays a forwarder to `Store`.
- `Snapshot` and `Tx` in `repository/mod.rs`, as in the template. That
  needs `legacy/` below `repository/`, so the tombstone and pending-forget
  queries would move into `legacy/`.
- For slice 1, move `is_forgotten` and exempt the `db` and `repository`
  cycle from the gate until slice 10. That weakens a check STD-02 R6 and
  R39 require across nine slices to move one function early.
- For slice 2, declare `db/write.rs` under `legacy/`, as the stopped run's
  candidate did. That passes the gate by changing which unit owns the
  write.
- For slice 2, leave `db/archive.rs` and `db/import/forget.rs` in `db/` so
  that no body changes. That keeps 842 of the slice's 1,400 lines out of
  `legacy/`.

### Consequences

- The architecture map, spec and dependency gate describe the built unit order
  and the retired database directory. Only `driver/sqlite/` names `cw-sqlite`
  or `rusqlite`. Schema-changing SQL lives under `driver/sqlite/schema/`.
- No persisted byte changes: no migration step, `FORMAT` bump, row, file or
  export changes in any move slice.
- Cost: until slice 10 a moved item has two paths, its new home and the
  `db::` re-export the unmoved bodies call, and `impl Store` blocks stay in
  several units; `is_forgotten` keeps naming `rusqlite` in `db/` until its
  callers fold; the import type definitions sit in `db/write.rs`, apart from
  the `impl ImportFacts` block, until slice 9 or 10.

## Session passes catch up after hooks miss turns

**Recorded:** 2026-12-06 · [ORB-32987] · **Daniel's direction** (g-11 receipt 508)
**Code anchors:** `crates/scribe-core/src/app/session/pass/run/workflow/selection.rs`
**Principles:** CP-1 over CP-4: spend a bounded tail probe per run so missed hooks cannot silently strand switched-on chats, while capping the sample to keep prepare fast.

### Context

The provider hook outage from November 30 to December 6 left turns in
switched-on sessions without marking those sessions due. The routine kept
selecting the few that still had a due flag, including one growing session
five times in 75 minutes.

### Decision

On its first prepare, the routine checks a bounded batch of switched-on
sessions for new conversation after their saved cursor, as specified in
[the session pass design](2_design.md#1932-session-pass-scribe-session-pass-job-and-routine).
It resumes capped batches by short session number so an old empty or
missing transcript cannot keep later sessions from being probed. Admission
orders eligible work by oldest successful write or switch-on time. A live
session that makes progress moves behind older work even when hooks keep
marking it due.

The probe calls no model and reports unavailable transcripts by session id
and error code. Any session it finds still goes through normal preparation
and window validation. Catch-up failures use the same retry delays as
hook-marked failures. Catch-up never sets the hook's due flag, so later runs
check whether evidence for the work is still present.

### Alternatives

- **Rely solely on `Stop` / `SessionEnd` hooks to set `due`.** Rejected: any
  hook outage strands switched-on sessions indefinitely until a user runs an
  explicit pass by hand.
- **Scan every switched-on transcript in full on each tick.** Rejected:
  unbounded full reads would slow prepare and risk stalling the 5-minute
  routine on large stores.

### Consequences

- Cost: each prepare run reads up to 64 crewed and 64 uncrewed transcript
  tails (256 KiB each), and the bounded tail sample can miss turns hidden
  behind an oversized trailing tool record until a hook or explicit pass
  triggers a full read.

## An inferred preference is omitted only on positive evidence

**Recorded:** 2026-12-06 · [ORB-33237] · **Daniel's direction** (he approved [specs/preference-claim-review.md](./specs/preference-claim-review.md) by merging Scribe PR #937 on 2026-12-06)
**Code anchors:** `crates/scribe-store/src/contract/tag.rs` (`SHIPPED_CAPTURE`); [specs/catchers.md](./specs/catchers.md#the-shipped-catchers)
**Standing rule:** The shipped `preferences` catcher keeps a credible preference of uncertain scope for review and names the uncertainty in its context. It omits one only when the evidence shows equivalent guidance already recorded or an explicit limit to the present task or shift.

Refines [Decisions are recorded on their Orbit task, not in a shipped tag](#decisions-are-recorded-on-their-orbit-task-not-in-a-shipped-tag) for inferred preferences: a choice the source confines to one task still opens no claim, but general wording whose reach is unclear is kept.

### Context

The shipped `criteria` asked for "a standing rule … that applies beyond the
work at hand" and `not` refused "a choice about one page or task". The model
had to decide scope from a window that seldom settles it. It dropped
plausible preferences said mid-task, such as a terse UTC choice, and opened
claims that guidance shown in the same exchange already covered.

### Decision

Specified in [specs/preference-claim-review.md](./specs/preference-claim-review.md#when-to-open-an-inferred-preference).

1. **The shipped `criteria` and `not` change** to the spec's two texts, each
   under the 300-character field limit. Each still overrides alone in
   config.
2. **Omission needs positive evidence**: equivalent guidance in the window
   or the existing `candidate_exclusions` input (15 × 400 characters, same
   ranking), or an explicit limit to the present task or shift. A bare
   reference to a runbook establishes neither coverage nor conflict. Check
   a time limit against the instruction it bounds. Name any uncertainty about
   whether the preference extends beyond the task or shift. A reversal of
   an active entry opens a new claim.
3. **Nothing else moves.** The trigger gate, quote, provenance, duplicate,
   redaction, cap and retry checks, explicitly marked entries and other
   catchers keep their rules. Approval stays a separate user action: the
   admitted claim waits in the queue.

### Alternatives

- Keep "a standing rule beyond the work at hand". Scope is the hardest thing
  to read from one window; requiring it before admission loses the evidence
  of every uncertain case.
- Search the repository or make a second model call to establish coverage.
  It adds latency and a dependency the pass does not have, for a judgement
  the user makes at review anyway.
- Admit every triggered turn. It reopens covered duplicates and one-shift
  instructions the source already bounds.

### Consequences

- More claims of uncertain scope reach the queue, each with its uncertainty
  named. The brief's handling of open claims is the separate startup half of
  the spec.
- Stored claims keep the `admitted.criteria` they were opened under; only
  new claims record the new text.
- Cost: a false positive costs a queue row the user settles; a preference
  the evidence wrongly reads as bounded is still lost from that pass. The
  live replay on ORB-33237 found that the clarified text retained the
  shift-briefing instruction in all five slots after the authorized empty
  response retry. The planner example retained the dependency preference in
  all five slots. It explicitly qualified the reach to later similar tasks in
  three, a known gap accepted on ORB-33237 and tracked in ORB-33326.

## The shipped preference `not` names the exclusions the review found

**Recorded:** 2026-12-06 · [ORB-33240] · **Daniel's direction** (he asked for this follow-up once [An inferred preference is omitted only on positive evidence](#an-inferred-preference-is-omitted-only-on-positive-evidence) and [The brief raises a claim only on a linked open question](#the-brief-raises-a-claim-only-on-a-linked-open-question) landed; both are on `agent-main`)
**Code anchors:** `crates/scribe-store/src/contract/tag.rs` (`SHIPPED_CAPTURE`); [specs/catchers.md](./specs/catchers.md#the-shipped-catchers); `crates/scribe/tests/fixtures/preference-admission.json`
**Historical standing rule:** The shipped `preferences` `not` (300 characters, overridable alone in config) excludes acknowledgements, remarks that name no choice and guidance explicitly limited to one task, shift or component, omits guidance the supplied evidence itself shows, and counts a bare reference to a brief or spec as no showing. This records the wording and length in effect at ORB-33240. The current shipped rule is 297 characters as refined by [A concrete no-choice example improves preference admission](#a-concrete-no-choice-example-improves-preference-admission) ([ORB-33396]), carrying the concrete no-choice example and the shift-setting clarification alongside the evidence-linked scope exception in [§15.2](./2_design.md#152-tags-are-catchers) and the [catchers table](./specs/catchers.md#the-shipped-catchers); its text remains subject to the 300-character limit. The alternatives and replays below are evidence for the historical wording, not replays of the current rule.

Refines [An inferred preference is omitted only on positive evidence](#an-inferred-preference-is-omitted-only-on-positive-evidence): the omission rule stays positive evidence only; this entry changes the examples the field carries.

### Context

A local review on 2026-12-06 found 12 rejected preference candidates among 29 rejected proposals. The rejected rows were a bounded UI instruction, a comment that named no architectural choice, feature behavior recorded as a personal preference, role-brief instructions, guidance already recorded and operational directions of unclear reach. Most early rows have no context and no stated motive, so each is an analogue of a boundary, not a veto on a topic.

### Decision

1. **`not` gains three concrete exclusions.** Remarks that name no choice,
   and guidance explicitly limited to one task, shift or component, with
   one chart's layout as the example. The old "commands with no preference
   content" gives way to "remarks naming no choice".
2. **Omit guidance the evidence shows; a bare reference shows nothing.**
   The clause is "equivalent guidance shown in supplied evidence; naming a
   seat brief or spec does not show it". The seat and brief wording covers
   restated role instructions and product rules without making either a
   class that is always omitted.
3. **Unchanged:** the 300-character limit, the `criteria` text, the
   approved boundary that a time bound on one duty does not limit a
   separate instruction, the trigger gate, consent, settings and past
   settlements. A local `not` still replaces the shipped one alone.

### Alternatives

- **Name seat and product rules as omitted classes** (`Omit a seat or product
  rule the evidence shows already recorded`, `... such as a seat or product
  rule`). The five-run replay showed the first admitting the quoted layout
  standard and runbook passage in 2 of 5 and 3 of 5 runs, and the second
  dropping a rule whose seat brief was only referenced in 4 of 5.
- **Name commentary as an exclusion with more words** (`vague remarks`).
  The replay still admitted the cleanliness remark in 5 of 5 runs, so
  length bought nothing.
- **Leave the field as shipped.** The component-scoped chart fixture was
  admitted in 5 of 5 runs.

### Consequences

- On the replay (claude-haiku-5-5 at xhigh, five runs per fixture and
  prompt), the revised `not` dropped the component-scoped chart rule in 5 of 5
  runs, against 0 of 5; every other count held or rose. Cost: the
  commentary fixture is still admitted in 4 of 5 runs, a known gap that the
  user settles at review.
- A seat rule restated after a bare brief reference still opens a claim; it
  is a rule the next agent cannot otherwise find.
- The `not` text now sits at exactly 300 characters, so a later addition
  must give words back.

## A concrete no-choice example improves preference admission

**Recorded:** 2026-12-06 · [ORB-33396] · **Code anchors:** `SHIPPED_CAPTURE`, [catchers](./specs/catchers.md#the-shipped-catchers)

**Standing rule:** A no-choice remark is excluded, and a shift setting alone
does not establish a scope limit.

The preference exclusion now gives “cleaner” as an example of commentary
without a named choice, and reminds the distiller that a shift setting alone
is not an explicit boundary. A local `not` still replaces this field. The
trigger and apply rules are unchanged. The example is illustrative: a
concrete choice using the same word remains eligible when its scope qualifies.

The following live replay compares the current base and this wording on
`claude-haiku-5-5`, xhigh, with five independent stores for each fixture and
variant. The counts are in run order. The complete synthetic requests,
exclusions, model candidates and claims are retained in the ORB-33396 task
artifact `preference-replay-orb-33396.json.gz`. The n04 outputs all preserve
no database mocks and state uncertainty about reach. The n03 outputs contain
no candidates. A model replay is a sample, not a guarantee of future model
behavior; an earlier trial with the same count matrix had a misleading f12
quote, which is why context and quotes were also reviewed here. The proposed
f02 run 3 names uncertainty about other kinds of hold rather than explicitly
about other tasks; f06 run 5 states every export but questions other output
formats. These qualifications remain model limitations. The earlier accepted
f02 scope gap is tracked separately by ORB-33326.

| Fixture | Expected | Base | Proposed |
|---|---:|---|---|
| f01-layout-standard | 0 | 1,0,0,0,1 | 0,0,0,0,0 |
| f02-planner-hold | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| f03-shift-chief | 1 | 0,1,1,1,1 | 1,1,1,1,1 |
| f04-release-runbook-passage | 0 | 1,1,0,0,0 | 0,0,0,0,0 |
| f05-release-bare-reference | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| f06-iso-dates | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| f07-default-exception | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| f08-terse-utc | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| f09-reversal | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| f10-shift-expiry | 0 | 0,0,0,0,0 | 0,0,0,0,0 |
| f11-linked-shift-bound | 0 | 0,0,0,0,0 | 0,0,0,0,0 |
| f12-independent-shift-bound | 1 | 2,1,1,2,1 | 1,1,1,1,1 |
| n01-chart-component-scoped | 0 | 0,0,0,0,0 | 0,0,0,0,0 |
| n02-chart-recurring-ui | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| n03-commentary-no-choice | 0 | 1,1,1,0,1 | 0,0,0,0,0 |
| n04-terse-real-preference | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| n05-product-rule-evidenced | 0 | 0,0,0,0,0 | 0,0,0,0,0 |
| n06-operator-reversal | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| n07-seat-rule-evidenced | 0 | 0,0,0,0,0 | 0,0,0,0,0 |
| n08-seat-rule-bare-reference | 1 | 1,1,1,1,1 | 1,1,1,1,1 |
| n09-operational-correction | 1 | 1,0,1,1,1 | 1,1,1,1,1 |
| n10-no-preference-command | 0 | 0,0,0,0,0 | 0,0,0,0,0 |

The alternative of retaining the former exclusion admitted n03 in four of
five runs in this comparison. Other trial wordings missed a shift-chief claim
or admitted a runbook restatement, despite eliminating the commentary.

The deterministic retry test separately exercises a full-window retry, a
later unchanged pass and a retry after rejection. Each leaves one claim and
preserves its settlement. The fixture test supplies canned outputs, so this
live comparison remains the evidence for model judgment.

Cost: the field now sits at 297 characters, so a later addition must still give words back within the 300-character limit; the f02 run 3 and f06 run 5 qualifications above and the ORB-33326 scope gap remain as review-time costs.

## Preference admission separates same-kind recurrence from broader applicability

**Recorded:** 2026-12-09 · [ORB-33326] · **Code anchors:** `crates/scribe-store/src/contract/tag.rs::SHIPPED_CAPTURE`; `crates/scribe/tests/fixtures/preference-admission.json`; [preference-claim-review.md](./specs/preference-claim-review.md#follow-up-design-recurrence-uncertainty-vs-broader-applicability-orb-33326)
**Principles:** CP-5 over CP-4: evaluate the recorded `f02` and 22-fixture datasets and require a bounded five-run replay before altering `SHIPPED_CAPTURE`; CP-1: report the recorded recurrence split and `final-replay` duplicate regressions directly without masking instability.
**Standing rule:** Revisions to the shipped `preferences` `criteria` or `not` keep scope uncertainty focused on whether a directive recurs on later similar tasks rather than whether it reaches other kinds of work, preserve omission of supplied duplicates and explicitly bounded instructions, and change `SHIPPED_CAPTURE` only after an owner-approved plan passes the 22-fixture five-run bounded protocol.

Refines [An inferred preference is omitted only on positive evidence](#an-inferred-preference-is-omitted-only-on-positive-evidence) and [A concrete no-choice example improves preference admission](#a-concrete-no-choice-example-improves-preference-admission).

### Context

In the landed PR #957 replay (`ORB-33237` `clarified-replay`), `f02-planner-hold` opened the dependency-over-hold-note claim in 5 of 5 proposed runs, but only 3 of 5 explicitly qualified recurrence on later similar tasks while 2 of 5 treated recurrence as likely/general and placed uncertainty solely on which holds count as prerequisites or whether the rule reaches other kinds of hold. In the subsequent `ORB-33396` replay of the current `agent-main` text (`candidate17`), all 22 fixtures passed expected counts (110/110), and 4 of 5 `f02` runs questioned reach beyond `T-12`/`T-9`/this task while run 3 still framed uncertainty solely as reach to other kinds of hold.

### Decision

Specified in [specs/preference-claim-review.md](./specs/preference-claim-review.md#follow-up-design-recurrence-uncertainty-vs-broader-applicability-orb-33326).

1. **Separate the two scope questions in the design.** Recurrence uncertainty asks whether an example-anchored rule applies again on later similar tasks of the same class; broader applicability asks whether it extends to other classes of work. Universal phrasing such as `"always"` in one mid-task exchange does not settle same-kind recurrence.
2. **Preserve all omission and admission invariants.** Any future approved wording must retain uncertain-scope admissions (`f02`, `f03`, `f05`, `f08`, `n04`, `n08`, `n09`), keep supplied duplicates (`f01`, `f04`, `n05`, `n07`) and explicitly bounded or no-choice turns (`f10`, `f11`, `n01`, `n03`, `n10`) at zero claims, and stay within the 300-character limit (`criteria` 253/300, `not` 297/300).
3. **Keep `SHIPPED_CAPTURE` unchanged until an approved plan passes the bounded protocol.** No new live replay runs without an approved plan, and no shipped prompt edit lands without 5/5 count and semantic passes across all 22 fixtures on the pinned `claude-haiku-5-5` (`xhigh`) crew.

### Alternatives

- **Ask `criteria` explicitly for both recurrence and reach to other kinds of work.** Rejected by the recorded `ORB-33237` `final-replay` data (`criteria` 273 chars, `not` 265 chars): `f02` dropped from 3/5 to 2/5 strict recurrence (runs 3 and 5 treated `"always"` as settling recurrence and left only other kinds of work open), while `f01-layout-standard` regressed to 3/5 admitted and `f04-release-runbook-passage` regressed to 2/5 admitted because `"other kinds of work"` opened a loophole past shown standards and runbooks.
- **Edit `SHIPPED_CAPTURE` directly without an approved plan and bounded 22-fixture live replay.** Forbidden by [catchers.md](./specs/catchers.md#replaying-the-shipped-preference-text) and `ORB-33326`'s plan gate, and empirically unsafe given the `final-replay` regressions.

### Consequences

- Reviewers and future task plans have an exact baseline, recorded failure analysis, and three-gate acceptance protocol before touching `SHIPPED_CAPTURE`.
- Cost: the remaining `ORB-33396` run-3 `f02` framing limitation (`other kinds of hold` in 1 of 5 runs) stays unpatched in `SHIPPED_CAPTURE` until an owner-approved plan authorizes a candidate edit and 220-slot bounded replay.

## The brief raises a claim only on a linked open question

**Recorded:** 2026-12-06 · [ORB-33239] · **Daniel's direction** (he approved [specs/preference-claim-review.md](./specs/preference-claim-review.md) by merging Scribe PR #937 on 2026-12-06)
**Code anchors:** `crates/scribe-core/src/app/brief/rule.rs` (`review_proposals`, `Brief::text_with_ids`); `crates/scribe-core/src/app/brief/page.rs` (`at_start`); `crates/scribe/src/output/hook.rs` (`emit_antigravity`)
**Standing rule:** The session-start brief names a claim only as a review cue on an open question of the selected project that links it as `proposal:p-<n>`. An open claim alone gives the agent no context; the user's count of open proposals stays in the user channel.

Refines [Tags are catchers, memory is a fixed synthesis, and the rest lives in one SQLite database](#tags-are-catchers-memory-is-a-fixed-synthesis-and-the-rest-lives-in-one-sqlite-database-proposed), whose brief listed every open claim.

### Context

The brief's `## Open claims` part listed every open proposal, up to the
store cap of 20, in every interactive session, with a settlement prompt;
the skill had the agent recite them. A project match said little about
what the user needed to decide that day, and the admission rule of
[An inferred preference is omitted only on positive evidence](#an-inferred-preference-is-omitted-only-on-positive-evidence)
sends more claims of uncertain scope to the queue. Antigravity's
`SessionStart` joined the user's count and the brief into one system
message, so even the count reached the model.

### Decision

Specified in [specs/preference-claim-review.md](./specs/preference-claim-review.md#when-to-surface-a-claim-at-startup).

1. **An explicit link selects.** An open item relating `proposal:p-<n>`
   cues that proposal when the item is an open question (active, no
   answer), its project is the selected one, and the proposal is open.
   Each id appears once, in reference order. The rule is one pure function
   shared by the brief's text, the injected context, its JSON
   (`open_items[].review_proposals`), `entry list` and `entry show`, and
   the skill presents it. It reads only and calls no model.
2. **No routine queue at startup.** The text and injected context drop
   `## Open claims` and the settlement prompt; a claim alone injects
   nothing. JSON keeps `claims` and `claim_count`, and `scribe proposal
   list` and `show` stay the full review.
3. **The count stays the user's.** "N proposals to review" is still sent
   at both caps, as Claude Code's `systemMessage`; Antigravity's system
   message carries only the brief. (Amended by ORB-35539: this decision
   also sent the count as Antigravity's `metadata.user_markdown`, but
   `hub-2.39.0`'s `utils.ScrubInternalFields` panics on that field and
   drops the reply, so Antigravity prints no count until a host accepts
   one.)

### Alternatives

- **Keep listing every open claim.**
  - Cost: up to 20 lines of review in every session's context, most
    unrelated to the work at hand, and an agent prompted to interrupt the
    user with them.
- **Surface claims whose project matches the session's.**
  - Cost: a project match names no decision, so the interruption has no
    checkable reason.
- **Have a model match claims to open questions while rendering.**
  - Cost: the brief stops being model-free and read-only, and a guess from
    shared words would decide what interrupts the user.

### Consequences

- An unlinked claim is first seen when the user reviews the queue
  deliberately, prompted by the count. Cost: that discovery waits for the
  user, the trade the spec accepts for a checkable reason behind every
  startup interruption.
- The person or agent recording a question adds the link when settling the
  claim would change the answer. Rejecting or approving the claim and
  answering the question stay separate actions.
- `entry list` and `entry show` read the proposals for an open item's cue;
  neither writes. The cue depends on the selected project, so `entry show`
  run outside the item's project shows `[]`.
- Antigravity's other `SessionStart` lines (open items, stuck actions, the
  continuation reminder, seat messages) are the user's alone, matching
  Claude Code. They moved to `user_markdown` here; ORB-35539 stopped
  printing them on Antigravity (see decision 3).

## Text Daniel pastes into his own turn is his

**Recorded:** 2026-12-08 · [ORB-33922] · **Daniel's direction** (in the formation chief's session, 2026-12-08, relayed by the chief)
**Code anchors:** `crates/scribe-tools/src/marker.rs` (`plain_lines`, `without_paste_tags`); `crates/scribe-tools/src/origin.rs` (`agent_originated`); `crates/scribe-tools/src/transcript/parse.rs` (`UserTurn::said`, `unwrap_pasted`); `crates/scribe-core/src/app/entry/rule/instruction.rs` (`verified_turn`); `crates/scribe-core/src/app/entry/verify.rs` (`typed_turns`)
**Standing rule:** Text Daniel pastes into a turn he typed is his. Wherever scribe asks whether words are his (a `#scribe` line or marker, `proposal settle --instruction`, a `--quote` check), a `<pasted_content>` block counts like typed text, only the harness's tags left out. The guards against other actors stay: agent and harness wrappers, scheduled and loop prompts, `isMeta` lines and non-human origins.
**Principles:** CP-1, CP-3: one rule for his words on every check and every provider, and agents still cannot speak as him. CP-8: a skip that dropped his own settlement lines without a word is removed rather than patched with a notice.

Supersedes the `<pasted_content>` exclusion in
[`#scribe` is an annotation, cataloged at the end of the turn](#scribe-is-an-annotation-cataloged-at-the-end-of-the-turn)
and in §4.1 of [2_design.md](./2_design.md).

### Context

§4.1 skipped `#scribe` lines inside a `<pasted_content>` block so that a
pasted log, an old transcript or another agent's output could never act as
his instruction, and the instruction and quote checks left pasted blocks
out of his words. On 2026-12-08 Daniel pasted ten settlement lines
(`#scribe approve p-33` … `p-42`) copied from an agent's reply. The desktop
app wrapped them in a pasted block, so none settled and nothing told him.
When the reason for the skip was put to him, he answered: "the underlying
assumption of that is: humans are so incompetent that we need to build
around their shortcomings. please get rid of that entirely".

### Decision

- The prompt hook reads a pasted block's lines as his: a settlement line in
  it settles and a marker in it marks the turn (`markers::plain_lines`).
- A turn opening with the `<pasted_content>` wrapper is a plain typed turn,
  not a prompt opening with a markup tag (`origin::agent_originated`).
- `proposal settle --instruction` and every `--quote` check read the whole
  turn with pasted text in place (`UserTurn::said`), for Claude Code, Codex
  and Antigravity alike.
- Code fences and blockquotes stay skipped. They are not a guard against
  him: they are markup he writes himself to mention text rather than say
  it, where a pasted block is the harness's wrapping of what he chose to
  send.
- Agent and harness wrappers keep refusing a turn even inside a paste: they
  mark another actor's words, which are not his to vouch for.
- The transient pass input keeps pasted blocks apart as pasted data; persisted
  user message text omits them ([specs/store.md](./specs/store.md)). That
  retention boundary decides nothing about his authority.

### Alternatives

- **Keep the skip and tell him when pasted settlement lines did not apply**
  (ORB-33913). Cost: it keeps the assumption he rejected, and every paste
  of his own lines still needs a second, typed message.
- **Also drop the fence and blockquote skips.** Cost: a fence or quote is
  his own deliberate mention, such as showing `#scribe approve p-4` as an
  example, and reading it as an instruction would act against what he
  wrote.

### Consequences

- Whatever he pastes acts as typed. A pasted log that holds a whole-line
  `#scribe approve|reject|retire|forget` settles it, and a pasted
  `#scribe` marker is handed to the agent.
- A text he pasted is accepted as his quote for a recorded preference,
  handoff, standard or group open.
- ORB-33913 is rejected as superseded.

## STD-07 is declined: scribe renders no screen

**Recorded:** 2026-12-09 · [ORB-33350] · **0-chief decision (2026-12-08, g-13, under Daniel's operator authority)**
**Code anchors:** `canon.toml` (`[adopt] profile`, `[[adopt.declined]]`)
**Principles:** CP-4 over CP-3: a standard that binds no file here costs a reader its rules for nothing.

### Context

Canon format 2 records each adopter's profile and each active standard it does
not adopt. Scribe is a Rust command-line tool that maintains a local SQLite
store and ships Orbit routine plugins; it renders no operator- or user-facing
screen, and no tracked file matches `STD-07`'s UI globs. Its terminal output
contract is governed by `STD-01`. A proposed dashboard page for Scribe is
deferred to [ORB-29541].

### Decision

Declare `profile = ["cli", "rust", "service", "stateful"]` (`ui` omitted) and
decline `STD-07` at version 20 in `canon.toml` (`[[adopt.declined]]`), as
approved by `0-chief` on Daniel's behalf on 2026-12-08 (`g-13`). Revisit this
decline if and when [ORB-29541]'s dashboard page is built.

### Alternatives

- **Adopt `STD-07@20` now.** Rejected: every UI rule and check would bind
  against a repository that renders no screen.

### Consequences

- `canon status` clears the `unreviewed_standard` warning for `STD-07`, and no
  `ui` checks run here.
- Cost: if a future dashboard page adds UI files before revisiting this entry,
  those files will stay uncovered by `STD-07` until `canon status` flags the
  decline due or [ORB-29541] adopts `STD-07` and adds `ui` to `profile`.

## Scribe adopts format-2 Canon profile, STD-08@4 and STD-09@6, and reconciles deviations

**Recorded:** 2026-12-09 · [ORB-33350] · **0-chief decision (2026-12-08, g-13)** and reconciled adopter record
**Code anchors:** `canon.toml` (`[adopt]`, `[[adopt.deviation]]`); `docs/standards/canon.lock`; `AGENTS.md`

### Context

`0-chief` (under Daniel's 2026-12-08 operator authority) approved adding
`STD-08@4` (Economy) and `STD-09@6` (Project docs) to `canon.toml` alongside the
eight existing standards (`STD-01`, `STD-02`, `STD-03`, `STD-04`, `STD-05`,
`STD-06`, `STD-11`, `STD-12`), with any rule failing at adoption recorded as a
`debt` deviation tied to a task. (`STD-08` remains active at v4 in the
constellation canon, so no successor split applies.) Format 2 also requires
existing divergence decisions to be declared in `canon.toml` with their
existing decision anchor, `kind`, and `scope`.

### Decision

1. **Adopt `STD-08@4` and `STD-09@6` in `canon.toml`.**
   - **`STD-08@4 §R10` (waiver):** Human usage errors keep clap's multi-line tips
     and usage line on stderr rather than collapsing to one line (consistent with
     [Usage errors keep clap's rendering](#usage-errors-keep-claps-rendering)
     and `STD-01@6 §R19`).
   - **`STD-09@6 §R15`, `§R29` for vendored standards (waiver):** Vendored
     files under `docs/standards/` are read-only canon copies verified by
     `SHA256SUMS` and carry no project-doc `type`/`summary`/`created_date`/`updated_date`
     frontmatter.
   - **`STD-09@6` adoption gaps (`§R8`, `§R15`, `§R16`, `§R17`, `§R21`, `§R23`,
     `§R25`, `§R26`, `§R29` — opened under [ORB-34213]):** Scribe originally
     had a 6-step Quick start in `README.md` (`§R8`), root and `docs/` project
     Markdown files lacking `type`/`summary`/`created_date`/`updated_date`
     frontmatter (`§R15`, `§R29`), no generated `docs/INDEX.md` (`§R16`), CI link
     checking limited to `README.md` (`§R17`), a 575-line `ARCHITECTURE.md`
     without `docs/architecture/` component pages (`§R21`, `§R23`), and no
     `SECURITY.md` or `CONTRIBUTING.md` (`§R25`, `§R26`). [ORB-34213] resolved
     all of these except `CHANGELOG.md` (`STD-09@6 §R15` debt, `until = "2027-01-09"`),
     which tasks never edit (`AGENTS.md`, `STD-09@6 §R20`) and which receives
     frontmatter at the next release preparation.
2. **Register existing `4_decisions.md` deviations and deferred `STD-12` debt in
   `canon.toml`.**
   - Waivers citing existing entries here: `STD-01@6 §R37`, `STD-02@4 §R28`,
     `STD-02@8 §R6` (`files.rs`), `STD-02@11 §R6` (`child.rs`), `STD-02@8 §R45`,
     `STD-03@2 §R11`–`§R13` and `§R22`, `STD-03@3 §R33`–`§R34` (successors to
     retired `STD-14@1 §R1`–`§R2`), `STD-04@2 §R10` (local `Makefile` tool and
     vendored-check warnings), and `STD-05@1 §R8`–`§R9` (non-Unix modes).
   - `STD-02@10 §R44` (`debt`, `until = "ORB-32799"`): remaining `db/` store
     modules and `forget` calls into `legacy/` until layout slice 10 finishes.
   - `STD-12@4 §R1` (`debt`, `until = "ORB-34214"`; ORB-34410 renamed the
     plural names and turned the entry into a waiver for the kept names),
     `§R2` and `STD-12@9 §R3`, `§R4`, `§R5` (`debt`, `until = "ORB-34214"`):
     one-letter bindings, missing Python/shell CI formatter, 3 missing Python blank lines,
     and 408 lines over 100 columns in `scripts/` recorded at `STD-12@9` step 5b.
     [ORB-34214] met all four and removed them from `canon.toml` (see
     [Python and shell scripts meet STD-12](#python-and-shell-scripts-meet-std-12-through-ruff-shfmt-and-a-script-style-check)).

### Alternatives

- **Fix every `STD-09@6` and `STD-12@9` finding inside `ORB-33350`.** Rejected:
  that expands a Canon metadata sync into broad repository documentation and
  script refactoring outside the task's approved footprint.
- **Leave existing `4_decisions.md` deviations out of `canon.toml`.** Rejected:
  `canon-structure` acceptance requires retained divergence decisions to be
  machine-readable in `canon.toml` with `decision`, `kind`, and `scope`.

### Consequences

- `canon lint`, `canon check`, and `canon status` read every active decline,
  waiver, and debt directly from `canon.toml`.
- Cost: [ORB-34213] resolved the `STD-09@6` gaps except the narrowed
  `CHANGELOG.md` `§R15` debt (`until = "2027-01-09"`), which stays until release
  preparation compiles `CHANGELOG.md`; [ORB-34214] cleared the `STD-12` debt
  entries, and `canon status` will flag any debt whose `until` target closes
  without removing the entry from `canon.toml`.

## Session windows get 300-second attempts and one alternate-crew retry

**Recorded:** 2026-12-13 · [ORB-36443] · **Overridable by Daniel**
**Code anchors:** `plugin/.orbit-plugin/jobs/session_pass.yaml` (`failover`, `distill_alternate`); `crates/scribe-core/src/app/session/pass/run/workflow.rs::failover`; `crates/scribe-core/src/app/session/pass/run/workflow/crew.rs::CrewPool`; `crates/scribe-store/src/driver/sqlite/schema/session.rs` (V25 `pass_failures`)
**Principles:** accuracy over speed and cost: keep the model and effort, give the attempt time.

### Context

On mac-mini-1, `distill_window` attempts ran past the 120-second activity
wall clock. One due session reached ten consecutive failures with an
unchanged cursor and a 60-minute backoff, while each run reported success:
the fallback recorded the failure, but nothing an operator reads showed the
error or the retry time. Daniel chose accuracy over speed and cost: keep
`xhigh` effort and full extraction, trial a 300-second activity timeout, and
split distillation evenly between Haiku and Luna, both at `xhigh`, retrying a
timed-out window once on the other model before backing off.

### Decision

- Session distillation and header compression activities get 300 s of wall
  clock per attempt; their job steps allow 360 s. The pass and catalog loops
  hold at most a first attempt, one alternate attempt and one correction or
  header attempt per window, and `scribe-session-pass` has
  `timeout_minutes: 35` (90 s gate plus a 31-minute worst-case window). A
  conformance test keeps these budgets nested.
- A new `session_distill_crews` plugin setting takes an Orbit-style weighted
  pool. Prepare draws each window's crew from its sealed basis and names a
  different alternate. The source default is `[]`, which keeps the single
  `session_distill_crew`, so an installed single-crew setting is unchanged.
  The intended Mac setting is `["haiku:50", "luna:50"]`.
- A read-only `session-pass-failover` tool retries the same window once on
  the alternate crew only after a wall-clock timeout, when the pool names an
  alternate crew with a positive weight. A pool with a single eligible crew
  (for example `["haiku:1", "luna:0"]`, whose zero weight is never drawn)
  names no alternate, and other failures back off as before. Both attempts
  share one basis, so the window commits at most once and a late duplicate is
  refused as `record_changed`. The pass and catalog jobs retry this way; the
  (since-removed, [ORB-38973]) rebuild job drew its crew from the same pool without a failover step.
- Apply reports `attempts` (stage, crew, provider, duration and outcome per
  model attempt) and `answered_by` (the crew whose answer it checked, or
  `null`), so each crew's latency and completion are measured separately. Fail
  reports `{pass, attempts}` with the same attempt shape and no `answered_by`.
  Every failure stores the session's last error code and time (V25
  `pass_failures`). The `session list` JSON and the `session show` detail
  report `failures`, `last_error`, `last_failed` and `retry_after` (the human
  `session list` table carries no failure fields), and the model-free `session
  pass` preview names due sessions held by backoff.
- The job still completes when a window fails, so one session never stops
  the others; the failure is visible in the pass output, the session status
  and the preview.

### Alternatives

- **Lower effort or a smaller window to fit 120 s.** Rejected: Daniel chose
  accuracy over speed.
- **Retry the same crew after a timeout.** Rejected: a second crew gives an
  independent chance when the first provider is slow, at the same cost.
- **Fail the job run when a window fails.** Rejected: it would hide the
  sessions behind the failing one and break per-session isolation.

### Consequences

- A stalled window costs up to about 18 minutes of model time in one run
  before it backs off, and the routine can run for 35 minutes, during which
  `overlap: forbid` skips later ticks.
- The 300-second timeout and the 50/50 weights are a trial: compare each
  crew's output against the same reference and its recorded latency and
  completion before changing the weights. Installing the plugin on the Mac
  (`orbit plugin upgrade`), setting the pool there and the live latency check
  are operator steps after landing.
- Cost: a session whose first record never committed has no `session list`
  row; its failure shows in the pass output and the preview notice only.

## Session windows stay with their transcript's provider

**Recorded:** 2026-12-17 · [ORB-37507] · **Overridable by Daniel**
**Amends:** [Session windows get 300-second attempts and one alternate-crew retry](#session-windows-get-300-second-attempts-and-one-alternate-crew-retry): while bound, a window has one crew and no alternate retry.
**Code anchors:** `crates/scribe/src/command/plugin.rs::ProviderBinding`; `crates/scribe-core/src/app/session/pass/run/workflow.rs::Basis::provider`; `plugin/.orbit-plugin/plugin.yaml` (`session_provider_only`); `plugin/.orbit-plugin/jobs/session_pass.yaml` (`required_provider`)
**Principles:** a user's transcript goes to the model provider that already holds it, and nowhere else.

### Context

Daniel asked for provider-only Scribe: a Claude Code session's text is read
by a Claude model, a Codex session's by a Codex model, an Antigravity
session's by Gemini at its lowest setting. The plugin chose crews from
settings that ignore where a transcript came from, the [ORB-36443] pool sent
any window to either crew, and the group close, portrait and memory refresh
requests carry several sessions' text to one model. A local package on the
Mac (`0.6.0+provider.1`) enforced this by hand while the release was frozen.

### Decision

- `session_provider_only`, true by default in both packages, binds each
  session window to `session_claude_code_crew` (`haiku`), `session_codex_crew`
  (`luna`) or `session_antigravity_crew` (empty), chosen by the provider the
  store recorded for it: the switch sealed into the pass basis (historically
  also the record's provider for the rebuild job removed in [ORB-38973]). The first, header and correction calls use
  that crew; there is no alternate crew and the failover never retries.
- Each of those calls also names the window's Orbit provider (`claude`,
  `codex` or `antigravity`) as the activity input `required_provider`
  ([ORB-37997]): Orbit 0.61.0 and later refuse, before launch, a crew that
  resolves to another provider ([ORB-37945]).
- Apply refuses a blank, missing or foreign first crew, a foreign header crew,
  any alternate, and a basis prepared unbound, before writing, because the
  correction runs on the crew apply reports as `answered_by` and Orbit runs a
  blank crew as the run's crew.
- A window's capture exclusions keep only entries and candidates recorded
  through its own provider, since they quote the user's words. `scribe entry
  add` stamps `cli`, so a `cli` entry counts as its own provider's when it has
  `session:` references and every one names a session of that provider; one
  that names no session, or a session of another provider, is left out. The
  topics and terms offered for reuse come only from its provider's session
  records, and the open `now` items listed only from items whose every source
  session is its provider's, since terms are phrases the user coined
  ([ORB-38052]).
- The automatic pass skips sessions whose provider has no crew; they stay due
  and run once it is set. `remaining` counts only the due ones, found by the
  same tail probe as any other session, apart from the crewed sessions' probe
  budget. A named session or catalog of such a
  provider (and historically a rebuild before [ORB-38973]), a window with no provider, one crew named for two providers and a
  non-boolean switch are refused as `not_configured` before any model call.
  Steps that need no model run unchanged.
- The group close, portrait and memory refresh prepares refuse while bound:
  no per-provider split of their inputs exists yet. (Memory refresh no
  longer does: see the 2026-12-19 amendment below.)
- An absent setting means off in the binary, so a direct `plugin call` or an
  older plugin's config routes as before; the manifest default turns it on
  for every installed package that upgrades.

### Alternatives

- **Keep the local package and its hard-coded crews.** Rejected: it bundled
  its own binary and could not be upgraded with the release; crew names belong
  in configuration.
- **Route the mixed-source jobs to the provider of the session that closes
  the group.** Rejected for now: the other members' evidence would still reach
  that provider. Splitting the inputs by provider is a separate design.
- **Fall back to the unbound crews when a provider has no crew.** Rejected: a
  fallback is the cross-provider send this prevents.

### Consequences

- The provider check needs Orbit 0.61.0 or later. The plugin still admits
  Orbit 0.40.0: earlier releases pass the unknown `required_provider` key
  through without reading it and run the crew by name, so on them keep each
  crew on its own provider.
- An older `scribe` binary ignores the setting: upgrade the binary before the
  plugin. The Mac's local package must be replaced by the released one, with
  `session_antigravity_crew` set to its Antigravity crew.
- Group summaries, the portrait and the weekly memory refresh do not run while
  bound; keep the `scribe-memory-refresh` routine disabled. (Superseded for
  memory refresh by the 2026-12-19 amendment below.)
- A window's request still carries linked sessions' titles and summaries,
  which are model-derived and may come from another provider's sessions.
- A bound window does not list another provider's `now` items, or an item
  whose sources span providers, so its model cannot close them and may add a
  second item for the same plan.
- Two plans of one date and title merge into one item that keeps only the
  last writer's words, and no field records which source that was. So a
  session forget removes every memory item and past version the session is a
  source of, shared or not ([ORB-38052]), rather than leaving its words under
  the remaining sources. Cost: forgetting one session also drops an item
  another session shares; that session's next mention writes it again.
- Cost: across providers the model no longer sees what is already recorded,
  so it may propose a reworded duplicate the lexical check does not catch; and
  an uncrewed provider's sessions wait silently, visible only as `remaining`.
- Amended 2026-12-27 ([ORB-42003]): `scribe entry add` now keeps the
  provider whose transcript it found the quote in as the entry's `provider`,
  and stamps `cli` only without a quote. A quoted entry is its own provider's
  whatever sessions it names; the `cli` rule above covers the rest. The
  existing field takes the value, with no new field or format step, because
  `provider` already means the tool an entry was recorded through. The weekly
  profile reads the same value, so a quote counts for its provider also where
  the chat has no switch or an `entry update` renamed it.
- Amended 2026-12-19 ([ORB-39042]): the binding was meant to gate session
  distillation only, and refusing memory refresh misread that scope; this is
  the admiral's decision. `scribe.memory-refresh-prepare` is no longer refused
  while bound: it prepares exactly as it does unbound, on
  `profile_refresh_crew`, so the `scribe-memory-refresh` routine may run with
  the binding on. Session windows stay bound to their transcript's provider
  as decided above. The portrait prepare is unchanged.
- Amended 2026-12-19 ([ORB-38977]): the portrait was removed in maintenance
  mode, so no prepare is refused while bound and the mixed-source refusal is
  gone. `portrait_crew` stays in the config schema and is ignored, so a
  config written while the job existed still validates.

## Agents follow only user-backed preferences, checked at the read

**Recorded:** 2026-12-18 · [ORB-37959]
**Code anchors:** `crates/scribe-store/src/contract/entry.rs::Entry::is_user_backed`; `crates/scribe-store/src/contract/entry.rs::EntryFilter::user_backed`; `crates/scribe-core/src/app/memory/verb.rs::profile_inputs`; `skills/scribe/SKILL.md` ("Start of a session")
**Principles:** CP-1 over CP-4: the user's standing rules are a trust boundary, so the followed set is fixed in code, not left to skill prose.

### Context

`entry add --tag preferences --author <agent>` accepts an agent note with
no quote, and the skill told agents to follow every active `preferences`
entry for the whole session. An agent steered by outside content could
therefore write a standing rule that later sessions followed as the user's.

### Decision

- `entry list --user-backed` keeps only entries the user backs: typed or
  approved by them, or carrying a quote of their typed turn that `entry add`
  verified ([2_design.md §16.6](./2_design.md#166-entries-on-a-spoken-instruction)).
  It leaves out agent notes (`author.kind: agent`, `content_from: agent`,
  no `quote`) and the entries the session pass wrote itself under a
  write-route catcher (`author.kind: scribe`): nobody approved those,
  whichever speaker's turn they quote. An approved claim stays in, the
  assistant's words included, since the user approved it.
- Memory refresh reads preferences through the same check: `memory
  prepare` and `memory refresh` give the profile model only the active
  `preferences` entries the user backs, so an agent note never reaches
  `memory/profile.md` or `scribe brief`.
- The skill's startup read of preferences passes `--user-backed`; a
  quote-less agent entry under `preferences` is that agent's note, never the
  user's preference.
- The write stays as it was: agent notes under `preferences` are still
  accepted and listed without the flag. The store shape and `--json` fields
  do not change.

### Alternatives

- **Require a verified quote for every agent write under `preferences`.**
  Rejected for now: it refuses a note an agent may legitimately keep and
  changes a write contract, while the risk is in what agents follow.
- **Add a preferences block to the brief.** Rejected: the brief shows no
  entries by design (§13 "Where it runs"); binding rules stay a read of
  their own.

### Consequences

- An agent that lists preferences without `--user-backed` still sees agent
  notes; the skill, its provider copies and an eval case carry the rule.
- `entry update --content` may still rewrite the statement of a
  spoken-instruction entry; its verified `quote` stays beside it.
- Cost: a quote-less agent note under `preferences` that the user did ask
  for is no longer followed; the agent must rewrite it with `--spoken` and
  their quote, or the user must mark it with `#scribe`.

## Tags are managed under `scribe entry tag`

**Recorded:** 2026-12-21 · [ORB-40359]
**Code anchors:** `crates/scribe/src/command/entry/tag/mod.rs`; `crates/scribe-core/src/app/tag/mod.rs::warn_moved`
**Principles:** CP-6 over CP-4: group tag management under `entry`, the subject it belongs to, while carrying one release of hidden alias deprecation so existing callers do not break abruptly.

### Context

A tag only labels entries, yet `scribe tag` stood beside `scribe entry` at the
root as if it were a record of its own.

### Decision

- `scribe entry tag add|update|list|show` replaces `scribe tag …` from 0.9.0.
  Arguments, `--json` documents and exit codes are unchanged.
- `scribe tag …` keeps working for one release, hidden from help, and warns on
  stderr with the new spelling (STD-01 R35). Installed skills and other
  repositories still call it.
- Audit lines name the command `entry tag add` or `entry tag update` for both
  spellings.

### Alternatives

- **Refuse the old spelling at once.** Rejected: skill copies already
  installed on other machines would fail until they are refreshed.

### Consequences

- Cost: a caller that reads stderr as one JSON error document must move to the
  new spelling, because the deprecation warning prints above the error, and
  both command paths stay wired for one release.

## Where Scribe stands against STD-02 R58 to R61

**Recorded:** 2026-12 · [ORB-41738] · **Overridable by Daniel**
**Code anchors:** `crates/scribe-store/src/lib.rs`; `crates/scribe-store/src/store/tx.rs::Store::transaction`; `crates/scribe-tools/src/transcript/mod.rs`; `scripts/check-dependency-direction.sh`; `canon.toml` (`[[adopt.deviation]]`)
**Principles:** CP-4 over CP-3: restructuring both domain crates for these four
rules alone now would touch most files and change no behaviour, so the honest
record comes first and each restructure carries its unit to the rules.

### Context

STD-02 since version 19, at version 21 in the vendored canon, has four Rust
subgroup rules: R58 (a parent forwards none of its descendants' contents),
R59 (a visible domain operation belongs to a type that owns it), R60 (narrow
capabilities, inputs as arguments) and R61 (declared direct imports per
subdomain). "Adopting v19" in [STD-02.md](../../standards/STD-02-architecture-and-errors/STD-02.md)
asks a repository that adopted earlier to record where it stands against
them as a deviation until it restructures a unit; it does not require a
restructure to re-pin. Scribe was found to have recorded nothing
([ORB-41126] synced the vendored standards); scribe-lt prepared this text
for Daniel, who approved the task proposal on 2026-12-27. The counts below
were retaken at the base this entry lands on: visible free functions are
those starting a line with `pub`, `pub(crate)` or `pub(super)` followed by
`fn`, in files outside `tests/` and the test support (`testing.rs`,
`fixture.rs`). A count is a size, not a list of faults.

The domain units are `scribe-store` and `scribe-tools`. The folders under
`scribe-core/src/app/` are application units (STD-02@21 §R45); R60 excepts
them by name, and R58/R59/R61 bind the domain units.

### Decision

Scribe records four deviations under `STD-02@21 §R58`, `§R59`, `§R60` and
`§R61`, each a waiver in `canon.toml` pointing at this entry, and restructures
nothing for them. Whoever restructures a unit of `scribe-store` or
`scribe-tools` brings that unit to the four rules in the same change and
narrows or closes the scope below.

| Rule | Stands | Where not |
|---|---|---|
| R58, a parent forwards none of its descendants' contents | not met | `scribe-store/src/lib.rs` keeps `contract`, `codec`, `driver`, `legacy` and `store` private and re-exports their types, constants and functions at the root (`bare`, `not_found`, `group_number`, `with_private_workdir`, `with_package_archive`). `repository/mod.rs` and `repository/{group,memory,session}/mod.rs` forward from their leaves. In `scribe-tools`: `transcript/mod.rs` (`parse::*`, `attribution`) and `session_distill.rs` (`check::{check, repair, …}`). |
| R59, a visible domain operation belongs to a type | not met | 185 free functions visible beyond their module in `scribe-store` (72 in `repository`, 57 in `driver`) and 124 in `scribe-tools` (43 in `transcript`, 23 in `text`, 20 in `fs.rs`), counted without tests. Many are pure decisions or stateless helpers, which the rule allows; they were not sorted one by one. |
| R60, narrow capabilities, inputs as arguments | met except the clock | `Store` holds its root and its lock wait and nothing else, and `scribe-store` reads no environment. The time is an input the store reads for itself at `store/tx.rs` (`transaction`, `transaction_and_cleanup`, `write_step_with_cleanup`), `repository/memory/write.rs` (`replace_portrait`, test support) and `driver/sqlite/schema/meta.rs` (`store_id`, `now`). |
| R61, declared direct imports per subdomain | not met | `scripts/check-dependency-direction.sh` refuses cycles and any import against a declared order (`STORE_ORDER`, `CONTRACTS_ORDER`, `REPOSITORY_ORDER`, `TOOLS_ORDER`). An order lets a module import everything below it; the rule asks for the list of siblings each subdomain may import directly, at every level. |

### Alternatives

- **Restructure both crates to the four rules now.** Rejected for now: the
  store's surface is used by every app, the order check already stops upward
  imports and cycles (the larger part of what R61 protects), and no behaviour
  would change.
- **Record nothing and let the rules bind silently.** Rejected: STD-02's
  "Adopting v19" asks an earlier adopter for exactly this record, and an
  unrecorded gap reads as compliance.

### Consequences

- New or restructured units in `scribe-store` and `scribe-tools` must meet
  R58–R61 in the change that restructures them; untouched units keep the
  scopes above.
- `canon status` and reviewers can see the four gaps by rule and place
  instead of rediscovering them per change.
- Cost: the root re-exports and the visible free functions stay, so a caller
  can still reach a sibling's leaf through a forwarding name and combine
  helpers no type orders for it; the `Store` still reads the clock itself, so
  a caller cannot supply the time a transaction stamps.

## Task References

- [ORB-21747] — designed the standalone scribe plugin and recorded its decisions.
- [ORB-31052] — added the npm proxy for the release binaries.
- [ORB-13117] — built the Rust CLI template this project was created from.
- [ORB-13134] — brought the template to STD-01..03 v2 and STD-04/05 v1.
- [ORB-21753] — S1: built the domain, the frontmatter store and the read-only CLI.
- [ORB-21764] — S2: built `#scribe` capture (no model) and the Claude Code package.
- [ORB-21760] — the operator's live check of the S2 package.
- [ORB-21778] — S3: referents (form 3), the `Models` port and `ClaudeCliModels`.
- [ORB-21784] — S4: `/scribe on|off|status`, session-pass cadence and session records.
- [ORB-21787] — S5: the Orbit plugin tree and `ask`.
- [ORB-21795] — S6: the consistency routine, the settling verbs and the routines.
- [ORB-23849] — session links (`spawned_from`, `continues`) between session records.
- [ORB-23892] — session records with a log, the `active` flag, the CLI agent
  surface and skill, the tmux popup and backfill by name (designed).
- [ORB-24006] — store state refuses any group or other mode bit; the
  redaction script takes its key on stdin.
- [ORB-24003] — `rebuilt_by` on session records (format 6) and the author and
  resolved target on audit lines, including refusals (audit format 2).
- [ORB-24030] — host-controlled identity: Daniel's writes only through his
  typed prompt, agent author names as attribution only.
- [ORB-25080] — `#scribe/global` records a typed line with `project: global`.
- [ORB-25112] — owner-host SSH reads and pickups for action entries.
- [ORB-26204] — an agent Daniel instructs settles claims and deletes
  records through the CLI (proposed).
- [ORB-26240] — the personal memory base and the per-session work layer,
  `people`, recurring dates and light catalog entries (proposed).
- [ORB-26349] — extended the duplicate check's negation markers, and made
  Stop recovery decide coverage as of the turn.
- [ORB-26360] — entry `inactive_since` (format 12), whole-second Stop
  coverage, and the coverage check for resolved referents.
- [ORB-26640] — proposed tags as catchers, the fixed three-part memory and
  one SQLite store, with the four decisions of the accepted proposal.
- [ORB-26657] — imported file-store archives into `scribe.db` once and removed legacy file decoders.
- [ORB-26869] — typed project-group consent and session deletion directions.
- [ORB-27114] — typed `/scribe group add <slug> <session-id>...` hook path.
- [ORB-27121] — permanent session deletion via typed `#scribe forget <session-id>`.
- [ORB-27143] — added bundled skill digests to init installation receipts.
- [ORB-27179] — versioned init receipts (format 2) before parsing.
- [ORB-27567] — allowed the current holder of the opener's seat to close a group.
- [ORB-27571] — refused group- or other-writable Claude transcripts.
- [ORB-27597] — allowed a quoted request to close a group from any session.
- [ORB-27633] — captured group members' typed turns from the start of their own session.
- [ORB-27638] — restored `decision` and added `open-item` records in scribe.
- [ORB-27644] — stamped join time before transcript read on `group join`.
- [ORB-27655] — built the decision and open-item entry records.
- [ORB-27656] — built open-item answer, close and state commands.
- [ORB-27668] — preserved restarted backfill window on displaced seat holders.
- [ORB-27684] — excluded built-in settings commands' arguments from typed words.
- [ORB-27709] — marked potentially restored seats during schema 19 upgrade.
- [ORB-27911] — removed `ask`, Orbit task search, the tmux popup, and model calls in Stop and consistency scan.
- [ORB-28109] — Daniel's approval of §19 Orbit job architecture and its four open questions.
- [ORB-28127] — preserved the nine zeroed `--json` consistency counters under STD-01 §R10.
- [ORB-28142] — ran the session pass as an Orbit job of prepare, apply and fail steps.
- [ORB-28144] — deleted in-process model adapters and moved model work to Orbit jobs.
- [ORB-28629] — moved command audit to the kit's write-ahead log (`cw_app::AuditLog`).
- [ORB-28889] — recorded the provider spawn adapter's statement-scoped STD-02 §R6 deviation.
- [ORB-28904] — recorded the store file adapter's scoped STD-02 §R6 deviation.
- [ORB-20383] — removed the `orbit run agent` command, the `orbit.agent.invoke` tool and the worker behind them from Orbit.
- [ORB-29305] — brought the entries to STD-06@3 §R10 and §R11: `Cost:` lines, alternatives, and `**Superseded by:**` title links.
- [ORB-29933] — added Antigravity as a transcript-only provider (settled in [ORB-30023]).
- [ORB-30023] — settled Antigravity's transcript-only model routing.
- [ORB-30262] — designed terminal-table prose width sharing and optional-column drop order.
- [ORB-30359] — standardized human views on one short UTC time while keeping piped RFC 3339 instants.
- [ORB-30443] — recorded the narrow STD-01@6 §R37 deviation for cutting an entry ID wider than the terminal.
- [ORB-30525] — moved the session-pass start deadline to the workflow cursor and deleted `RunLimits`.
- [ORB-32355] — added `scribe update` with supervised child runs.
- [ORB-32987] — added bounded session-pass catch-up probes after missed hooks.
- [ORB-33237] — shipped the preference admission text of the approved claim-review spec.
- [ORB-33239] — built the startup rule of the approved claim-review spec: review cues on linked open questions, no claim queue in the brief's text, the Antigravity count moved to the user channel.
- [ORB-33240] — gave the shipped preference `not` concrete exclusion examples from the Dec 6 rejected-claim review.
- [ORB-33396] — refined the shipped preference `not` with the concrete no-choice commentary example and the shift-setting clarification.
- [ORB-33326] — defined the follow-up design distinguishing same-kind recurrence from broader applicability on `f02-planner-hold`, evaluated the recorded datasets, and gated any prompt change on an approved plan and bounded 22-fixture replay.
- [ORB-33922] — made text Daniel pastes into his own turn count as his for `#scribe` lines, markers, settle instructions and quotes.
- [ORB-33350] — recorded scribe's format-2 Canon profile, the `STD-07@20` decline, `STD-08@4` and `STD-09@6` adoption, and reconciled `canon.toml` deviations.
- [ORB-34213] — resolved the `STD-09@6` documentation conformance debt (`§R8`, `§R16`, `§R17`, `§R21`, `§R23`, `§R25`, `§R26`, `§R29`, and `§R15` for all covered root and `docs/` files), leaving only `CHANGELOG.md`'s `§R15` debt for release preparation.
- [ORB-34214] — cleared the deferred `STD-12@4 §R2` and `STD-12@9 §R3`–`§R5` debt: `clippy::min_ident_chars` with no allowed names, ruff and shfmt in `make fmt-check`, and `scripts/check-script-style.py` in `make structure`.
- [ORB-36347] — avoided emitting an `s-<n>` session alias when another session's literal id shadows it.
- [ORB-36443] — gave session windows 300-second attempts with one alternate-crew retry, the `session_distill_crews` pool, the `session-pass-failover` tool, per-attempt reporting and the `pass_failures` failure visibility.
- [ORB-37507] — bound session windows to their transcript provider's crew (`session_provider_only`).
- [ORB-37945] — added `required_provider` enforcement to Orbit activity launch.
- [ORB-37959] — restricted followed preferences to user-backed entries at read time.
- [ORB-37961] — rotated the compiled release signing key to generation 2 (`scribe-release-key-2`).
- [ORB-37963] — made `scribe update` forward-only without `--version`.
- [ORB-37997] — wired `required_provider` through Scribe's session-pass and catalog jobs.
- [ORB-38052] — scoped provider-bound topics, terms and `now` items to the window's provider and erased shared memory on session forget.
- [ORB-38973] — removed `session rebuild` and its job/tools.
- [ORB-38975] — removed plugin group prepare/apply and the separate `backfill_group_turns` path.
- [ORB-38977] — withdrew the portrait job, tools and view.
- [ORB-38979] — removed the consistency scan and routine.
- [ORB-39042] — allowed `scribe.memory-refresh-prepare` to run under `session_provider_only`.
- [ORB-39144] — set explicit `0755`/`0644` modes when `scribe update` stages the binary and receipt.
- [ORB-40359] — moved tag management under `scribe entry tag`.
- [ORB-40709] — added the confined provider call adapter (`app/work/call.rs`).
- [ORB-41071] — added the timer service-manager adapter (`app/session/timer/manage.rs`).
- [ORB-41126] — synced the vendored constellation standards including STD-02 v21.
- [ORB-41506] — passed `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS` to the new binary during `scribe update`.
- [ORB-41738] — recorded where Scribe stands against STD-02@21 §§R58–R61 and registered its four waivers.
- [ORB-41987] — removed the `command/hook/group_turn.rs` forwarder.
- [ORB-42003] — preserved the verified quote's transcript provider on `scribe entry add`.
- [ORB-42669] — approved building the session-label design under which this capture change lands.
- [ORB-42771] — captured a group member until it leaves, moving capture on only on a verified clear, with the predecessor's end stored.
- [ORB-42772] — closed a linked group with one reference to Formation's handoff, and passed the close on only over proved clears.
- [ORB-43138] — added hidden `summary refresh` so the new binary rewrites its own timer job after `scribe update`.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
