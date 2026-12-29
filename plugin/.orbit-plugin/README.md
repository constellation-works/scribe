# scribe — Orbit plugin

The Orbit plugin keeps opted-in session records, proposals and memory current.
It uses `scribe plugin call` as its exec backend. Every tool has
`agent_callable: false` and `mcp_scope: none`.

| Job | Deterministic tools | Seeded routine |
|---|---|---|
| `scribe-session-pass` | `scribe.session-pass-prepare`, `scribe.session-pass-apply`, `scribe.session-pass-fail`, `scribe.session-pass-failover` | Every five minutes, disabled |
| `scribe-session-catalog` | `scribe.session-catalog-begin`, then the session-pass tools in catalog mode | None |
| `scribe-memory-refresh` | `scribe.memory-refresh-prepare`, `scribe.memory-refresh-apply` | Sundays at 05:00, catches up one missed run, disabled |

Settle proposals through typed `#scribe approve|reject` prompts.
[Plugin design](../../docs/design/0-scribe/2_design.md#1-boundary-and-surfaces)

## Install (operator)

From a checkout of this repository, on the host whose `~/.scribe` holds the
store. Orbit refuses a plugin source inside the repository its runtime resolves
(this checkout, or the workspace repository that contains it), so the add and
upgrade commands below install from a copy made outside it. The copy keeps
the `.orbit-plugin` directory name: Orbit reads a plugin only from a directory
named `.orbit-plugin`, and refuses a copy under any other name. Orbit copies
the installed tree into its global root, so the temporary copy can be removed
after the command. The examples set `TMPDIR=/tmp` for `mktemp` because an
inherited `TMPDIR` may point inside a checkout; if `/tmp` is itself inside a
repository, pick another directory, and confirm
`git -C "$(dirname "$PLUGIN_SRC")" rev-parse` fails there.

```sh
make install                      # puts scribe on PATH
scribe brief                      # the CLI works first
orbit plugin validate plugin/.orbit-plugin --render
PLUGIN_SRC="$(TMPDIR=/tmp mktemp -d)/.orbit-plugin"   # outside the repository, same name
cp -R plugin/.orbit-plugin "$PLUGIN_SRC"
orbit plugin add "$PLUGIN_SRC"
orbit plugin enable scribe --grant fs
```

`orbit plugin enable` also seeds the routines into the workspace repository's
`.orbit/routines/`, even when `HOME` is a scratch directory.

**Host the routines in one workspace per host.** The seeds have fixed names
(`scribe-session-pass`, `scribe-memory-refresh`), and
`orbit plugin enable` seeds them into the workspace running the command. An
upgrade seeds them there if the resulting plugin is enabled; an upgrade that
leaves it disabled does not seed routines. If another workspace on the same
host already loads any of those names, Orbit rejects every loaded definition
of each colliding name across the host, including the original and the newly
seeded copy. Only successfully loaded definitions collide: a seeded file that
Orbit skips as inactive in its workspace (plugin disabled, removed, or
switched off there), a retired definition, or a definition that fails to load
(for example an unresolved target) does not collide with a loadable peer.
Routines with unrelated, noncolliding names still load in either
workspace. The routines belong to
the workspace that holds the store's `[plugins.scribe]` config. Run the
install, upgrade and `orbit routine` commands from that workspace only. Do
not run them from a scribe repository checkout that is a separate workspace.
If an upgrade already seeded a duplicate that Orbit reports as a collision
(both copies load), remove the newly seeded
`scribe-*.yaml` files from the workspace that did not host the routines; the
originals keep their enablement and schedule. A duplicate seed that Orbit
skips as inactive needs no removal. Orbit's seeding does not yet
refuse or skip a clashing name, which is Orbit's to fix; scribe renames no
routine, because an installed routine's name is the key of its schedule, its
enablement and its breaker state.

Upgrade this plugin and Scribe together: an older plugin can refuse a newer
Scribe's answers, which stops every summary. `scribe status` shows it.

An install after a plugin change runs:

```sh
claude plugin marketplace update scribe-local
claude plugin update scribe@scribe-local
PLUGIN_SRC="$(TMPDIR=/tmp mktemp -d)/.orbit-plugin"   # a fresh copy of the current tree
cp -R plugin/.orbit-plugin "$PLUGIN_SRC"
orbit plugin upgrade scribe "$PLUGIN_SRC" --grant fs
```

`claude plugin update` applies on the next Claude Code restart.

Then set the store root and the transcripts directory in the workspace's
Orbit config and check one call:

```toml
[plugins.scribe]
root = "/home/<user>/.scribe"     # absolute; every tool but session-pass-failover answers not_configured until set
transcripts = "/home/<user>/.claude/projects"   # optional when codex_home or antigravity_home is set
codex_home = "/home/<user>/.codex"             # optional Codex active and archived transcripts
antigravity_home = "/home/<user>/.gemini/antigravity-cli"  # optional; one app-data directory, read-only
session_provider_only = true    # the default; each window stays with its transcript's provider
session_claude_code_crew = "haiku"
session_codex_crew = "luna"
session_antigravity_crew = ""   # set it before Antigravity windows can run
```

With `session_provider_only` on (the default), every model call for a
session window (distillation, header compression and the one correction)
runs on the crew named for the provider that wrote the window's transcript,
as the store records it. There is no alternate crew and no retry on another
crew, and the window's "already recorded" lists hold only what was recorded
through the same provider, plus eligible `cli` entries. `scribe entry add`
stamps `cli`, so a `cli` entry reaches the bound window only when it names at
least one `session:` related reference and every `session:` reference resolves
to a session of that provider; other related references are ignored. A `cli`
entry naming no session, or any session of another provider (including an
unknown or unparseable session id), stays out. The topics and terms a bound
window offers for reuse come only from that provider's session records, and
the open `now` memory items it lists only from items whose every source
session is that provider's, so an item two providers' sessions share is
listed in neither's window. Forgetting a session removes every memory item it
is a source of, shared or not, so none of its words stay behind. Linked
sessions' titles and summaries are still sent. The automatic pass skips sessions whose provider
has no crew until one is set; a named session or catalog of that provider, a
window naming no provider, and one crew named for two providers are refused
before any model call. The
switch does not affect memory refresh, which prepares exactly as it does with
the switch off, on `profile_refresh_crew`, so the
`scribe-memory-refresh` routine may run either way. Capture and the other
model-free tools are unchanged.

Each of those model calls also names the transcript's provider (`claude`,
`codex` or `antigravity`) as `required_provider`. Orbit 0.61.0 and later
refuse the call before launch when the crew runs on another provider, so a
crew remapped to another provider stops the window instead of running it.
Earlier Orbit releases ignore the key and run the crew by name: on those,
keep each crew on its own provider in Orbit's crew settings.
Upgrade the `scribe` binary before the plugin: an older binary ignores
`session_provider_only` and routes by the crew settings below.

Setting `session_provider_only = false` routes by these settings instead:

```toml
[plugins.scribe]
session_provider_only = false
session_distill_crew = "haiku"
session_distill_crews = []      # optional weighted pool, e.g. ["haiku:50", "luna:50"]
session_header_crew = "haiku"
```

A non-empty `session_distill_crews` pool replaces `session_distill_crew` for
window distillation: each window draws one crew by weight, and a window whose
attempt times out (300 s) is tried once on another crew with a positive weight
when the pool names one. A pool with a single eligible crew (for example
`["haiku:1", "luna:0"]`, whose zero weight is never drawn) names no alternate
and the window backs off. The alternate retry runs in the `scribe-session-pass`
and `scribe-session-catalog` jobs. The `session list` JSON and the `session
show` detail report a failing session's last error and retry time; the human
`session list` table does not carry those fields.

```sh
orbit run job scribe-session-pass
orbit run job scribe-session-pass --input 'sessions=["<id>"]'
```

Orbit keeps one active session-pass run at a time. Enable the five-minute
routine with `orbit routine enable scribe-session-pass` once the store,
transcript roots and activity crews are configured.

The job admits up to five due sessions by default and runs at most 25
iterations. It starts no session or window after 50 seconds (the first
window always starts), and its loop stops after 90 seconds, to leave time
for the in-flight window and its retry. A failed activity or store error
backs that session off and the run moves on to the next one. Passes use consecutive windows of up to 40 messages and 15,000
characters by default. Set `[catalog] window_messages` and `window_chars`
to change those limits. Each valid window checkpoints the record. A failed
window preserves those checkpoints and keeps the session due. Automatic
retries wait 5, 10, 20, 40, then at most 60 minutes. An explicitly named
session bypasses backoff. `[instructions] session` and `session_header`
override activity guidance before the fixed answer contract.

```sh
orbit run job scribe-session-catalog --input session=<id> --input author=<name>
```

The catalog job is the Orbit path: while the provider's summary switch
has never been set, it writes or resumes a past session's catalog
switch, then runs its windows to the end with no five-session cap and
no 50-second cutoff. It keeps one active run at a time, and a failed
run keeps what it wrote: running the job again resumes it. Once that
switch is set, the job prepares no window for the provider, and no
hand-off sends the caller to it: with summaries on, Scribe's own
worker writes the windows (`scribe summary run`); with them off,
nothing writes them until `scribe summary on` where Scribe has a run
of its own (Claude Code), and Scribe cannot summarise a provider
without one yet. A successful Claude Code or Codex `scribe session
catalog` keeps its separate preflight in every switch position: it
makes the same checks, writes or resumes only the switch, runs no
window, and prints the hand-off for that position — this Orbit
command only while the switch was never set. The switch likewise
selects the other catalog replies: a failed catalog resumes through
whoever writes the windows, and a session refused `session_cataloged`
as already recorded names the Orbit session pass only while never
set (Scribe's own worker when on, and no pass when off). See the
[catalog handoff matrix](../../skills/scribe/references/capture-controls.md#cataloging-sessions).

`scribe session pass` settles eligible sessions locally. When new windows
need distillation it names whoever writes them, as the provider summary
switch decides: the Orbit job command only while a provider's switch was
never set, Scribe's own worker (`scribe summary run`) when summaries are
on, and no writer when they are off; once any provider's switch is set
it emits one `<provider>: ...` notice per ready provider. See the
[switch matrix](../../skills/scribe/references/capture-controls.md#cataloging-sessions).
`scribe session pass-prepare`
and `scribe session pass-apply` accept the same JSON as the plugin tools on
stdin and emit their results on stdout.

`scribe-memory-refresh` is seeded disabled with `cron: "0 5 * * 0"` and
`missed_run: catch_up_once`. If the computer is asleep on Sunday at 05:00,
Orbit runs one catch-up pass on the next clock tick instead of skipping the
week, and does not stack multiple missed Sundays. A routine copy already
present under a workspace's `.orbit/routines/` belongs to the user; plugin
upgrades do not change or replace it. To get the same behavior on an older
copy, change `missed_run: skip` to `missed_run: catch_up_once` in that
workspace's routine YAML under `.orbit/routines/` (inspect it with
`orbit routine show scribe-memory-refresh`).

The backend needs the `fs` grant to read transcripts and read and write the
store. The `root` default, `/var/tmp`, means unset. Orbit grants writes only
to an existing directory, and scribe never opens a store at that default.
Orbit's configured crews run the model activities in their own environments.

Scribe's shipped exec backend passes no environment variables through
`env_pass`. Scribe masks the default credential names when it can read their
values and applies built-in credential-pattern redaction. If you explicitly
list a variable in `[redact] env`, a write refuses with `redact_env_unset`
when the writing process cannot read its value. A plugin installation that
needs those exact-value masks must explicitly grant its own `env_pass` for
the named variables.

## Tests

```sh
cargo test -p scribe --test plugin        # envelope behaviour and the manifest contract
PATH="$PWD/target/debug:$PATH" orbit plugin test plugin/.orbit-plugin \
  --grant fs  # the YAML goldens
```

The default package reads opted-in Codex transcripts when `codex_home` is
configured, and opted-in Antigravity transcripts when `antigravity_home` is
set to one app-data directory (for example `~/.gemini/antigravity-cli`, never
`~/.gemini` as a whole). Both default to empty, so a Claude-only install
needs no new setting. The grant is read-only. The
[generated Codex package](../orbit-codex/README.md) remains available with
its additional Codex filesystem grants and the same optional
`antigravity_home`. Session-pass activities use Orbit's crew settings for
these transcript providers.
