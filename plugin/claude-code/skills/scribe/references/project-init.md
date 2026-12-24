# Initialize a project

On the human's request, scaffold the skill and hooks in the explicit project target.

For Codex and Claude Code, run:

```sh
scribe init --provider codex --target <project-directory>
scribe init --provider claude-code --target <project-directory>
```

Antigravity is installed as a native plugin; `scribe init` does not support it.
From the Scribe checkout, validate and install the plugin:

```sh
agy plugin validate ./plugin/antigravity --strict
agy plugin install ./plugin/antigravity
```

For the `scribe init` commands above, the binary writes this skill with its
references beside `SKILL.md` and scaffolds provider hooks. It preserves
unrelated configuration and refuses conflicting edits. Codex hooks require
review and trust in **Settings > Hooks** (desktop) or `/hooks` (CLI), then a
restart/resume. Initialization and loading this skill do not enable recording.

To upgrade on the human's request, run `scribe update --check` first, then
`scribe update --target <project-directory>`. It installs the newest release
(through npm when npm owns the binary) and reruns `init` for that project
when `scribe init` recorded it in the data directory.

A receipt with no record is listed under `unrecorded` and left as it is.
Relay the `init` command `update` prints exactly, including its `--root`,
and run it only when the human confirms they set scribe up in that project;
without that `--root` it records the project in another data directory.
When the printed command has no `--root` and the report asks for one, add
the `--root` or `SCRIBE_ROOT` the human gave `update`.

A project initialized before the record existed needs that `init` once.
It can also update the hooks `init` owns (`changed: true`), so have the
human review the provider hooks afterwards.

If the newest release is older than the running binary, `update` refuses with
`update_downgrade_refused` and `--check` reports the binary as `newer`; relay
that to the human, and run the step it names (`--version <release> --target <dir>`)
only if they ask for it.

If it reports `npm_binary_missing` (npm upgraded the package but skipped its
postinstall), relay and run the recovery it emits. When the package, project
and data directory paths are UTF-8 and hold no control character, line separator
or bidirectional mark, it prints a package-qualified Node command beginning `env
-u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node <package>/bin/scribe.js --root
<root> update ...`; run that command exactly as printed.

The diagnostic also offers an approved-postinstall route, only when
`npm config get ignore-scripts` prints `false`: verify the signed archive, run
`npm install -g --offline --allow-scripts=...` from its directory, then its final
`update` command. Run one route, never both: that final command is no follow-up
to the Node command.

A path with a control character (a newline), line separator or bidirectional mark
is never printed in a command. The diagnostic prints the Node command with a `<package-dir>` placeholder and
`--target .`, and the route's final command with `<scribe-binary>`. `<` and `>`
are shell redirections: do not run that text as printed. Instead:

1. Replace `<package-dir>` and, for the approved route, `<scribe-binary>` with
   the paths named after "upgraded the package at" and "no native binary at".
2. Quote the substituted paths and change to the original project directory
   with the shell's native path handling, then run the Node command, or the
   final command, from there, so `--target .` names that project.
3. When the data directory path holds one of those, both commands leave
   out `--root`: add the `--root` or `SCRIBE_ROOT` the human gave `update` to each.

Preserve the complete command, its quoting and both `env -u` entries, and
replace only a placeholder. The package's shim downloads the binary; a bare
`scribe` may be another install. The prefix clears these settings for this
command only: a nonempty `SCRIBE_BINARY` would otherwise run another binary,
and `SCRIBE_SKIP_DOWNLOAD=1` would otherwise skip the download.

If the package, project or data directory path is not UTF-8, it prints a
separate native installer recovery, not a Node command.

Relay the full emitted instructions: follow the trusted README bootstrap.
Verify the checksum list signature with an independently trusted release key
and require exactly one matching signed release tag. Match the script digest
to a single bare `install.sh` entry. Stop on any failure. Install into a chosen
UTF-8 directory with `SCRIBE_INSTALL_DIR=<absolute-UTF-8-directory> sh
install.sh <release-tag>`.

Use the shell's native path handling to change to the original project
directory, then run `<absolute-UTF-8-directory>/scribe --root <root> update
--version <release> --target .` (or adding the `--root` or `SCRIBE_ROOT` given
to `update` when the data directory path cannot be quoted portably). Node
cannot reliably carry those native path bytes.
This updates the project hooks to use the separate installation; the original
npm package still needs repair or removal.

A binary neither npm nor `install.sh` installed is not replaced: relay the
commands `update` prints.
Its refusals are `init`'s: report a conflict to the human instead of editing
around it.
