---
type: guide
summary: Bring scribe to the newest published release and rerun init for the projects scribe init recorded.
created_date: 2026-12-09
updated_date: 2026-12-30
reader: someone who has scribe installed and wants the newest release
question: how do I update scribe and the projects I set up with it?
---

# Update

Run `scribe update` to bring the binary to the newest published release and rerun its `init` for the projects `scribe init` recorded, or add `--check` to report the release and projects without changing anything.

**On this page**

- [Update scribe](#update-scribe)
- [Upgrade the Orbit plugin too](#upgrade-the-orbit-plugin-too)
- [How projects are updated](#how-projects-are-updated)
- [How scribe replaces the binary](#how-scribe-replaces-the-binary)
- [Downloads, failures and child processes](#downloads-failures-and-child-processes)

## Update scribe

```sh
scribe update --check                      # report only: the release and the projects found
scribe update                              # the newest release
scribe update --version 0.3.0 --target /absolute/path/to/project
```

With no `--version`, `scribe update` looks up the newest release once on the GitHub API, and every later step uses that exact tag.

`scribe update` with no `--version` never moves the binary to an older release. If the newest published release is older than the running scribe, it stops with `update_downgrade_refused` before downloading anything and changes nothing; `--check` reports the binary as `newer` with the command to run. To install that older release anyway, name it for the same project: `scribe update --version <version> --target <dir>`, after installing it by hand when neither `install.sh` nor npm installed the running binary. An explicit `--version` installs the release you name, older or not.

`scribe update` never runs on its own and never checks for a release unless you run it. Rerunning it changes nothing once everything is current, and finishes a run that stopped part way.

## Upgrade the Orbit plugin too

If Orbit writes your summaries, upgrade Scribe's Orbit plugin whenever you upgrade Scribe. An older plugin can refuse a newer Scribe's answers, and then no chat is summarised.

Run this from the Orbit workspace that hosts Scribe's routines, using a copy of `<checkout>/plugin/.orbit-plugin` from a checkout of the same Scribe release made outside every repository (Orbit refuses a source inside the repository it resolves, and reads only a directory named `.orbit-plugin`):

```sh
PLUGIN_TMP="$(TMPDIR=/tmp mktemp -d)"
if git -C "$PLUGIN_TMP" rev-parse --git-dir >/dev/null 2>&1; then
  echo "$PLUGIN_TMP is inside a repository" >&2
else
  PLUGIN_SRC="$PLUGIN_TMP/.orbit-plugin"
  cp -R <checkout>/plugin/.orbit-plugin "$PLUGIN_SRC" &&
    orbit plugin upgrade scribe "$PLUGIN_SRC" --grant fs
fi
```

See the [plugin README](../../plugin/.orbit-plugin/README.md) for more details on keeping the routines in one workspace per host.

`scribe status` then shows whether summaries work: the last one that succeeded, the chats waiting and what to do next. The brief shows one line when chats have waited through two hours of your activity, or one chat failed three times in a row.

## How projects are updated

After the binary is current, `update` converges (brings up to date) each provider whose `scribe-init.json` [receipt](project-init.md#receipts-locks-and-refusals) sits in the working directory or in `--target` and whose project `scribe init` recorded in the data directory, by running:

```text
<binary> --root <root> --provider <p> --json init --target <dir>
```

`update` converges only the directory it is given, so run `scribe update --target <dir>` once for each other initialized project.

With no project to converge, an `update` that replaced the binary still brings the timer's job up to the new version, by running:

```text
<binary> --root <root> --json summary refresh
```

It loads the job again only where the one installed for this data directory differs and summaries are on, and never installs a job where there is none. A release older than this command, named with `--version`, leaves the job as it is: run the `scribe status` that `update` prints and follow the step it names for `timer_missing`.

### Projects with no record

`scribe init` records each project it sets up in the data directory (`init_targets` in `scribe.db`), keyed by provider and the resolved project directory. `update` acts on that record, not on a receipt alone.

A receipt whose project has no record is listed under `unrecorded` (`--json`) or as an `unrecorded` line, and `update` writes nothing in that project. The report prints the `init` that records it in the data directory this `update` read, whether `--root`, `SCRIBE_ROOT` or the default selected it:

```sh
scribe --root /absolute/path/to/data --provider claude-code init --target /absolute/path/to/project
```

Run it only for a project you set up yourself. An `init` without that `--root` records the project in whichever data directory it resolves, and the one `update` read still lists it as unrecorded. A relative root is printed joined to the working directory.

When the data directory's path cannot be quoted for a POSIX shell, the command leaves `--root` out and the report asks you to add the `--root` or `SCRIBE_ROOT` you gave `update`; it never prints that path. When only the project's path cannot be quoted, the command uses `--target .`, run from the project directory.

A project initialized before scribe kept this record has a receipt and no record, so it needs that `init` once; later updates converge it. Files that are already current are reported as unchanged. That `init` is an ordinary one, though: a binary at another path or a newer bundled skill also updates the files `init` owns (`changed: true`). Review the project's provider hooks afterwards, since they name the binary that ran.

If the record cannot be read, `update` still updates the binary, converges no project, and says why.

Each `init` follows the rules in [project init](project-init.md): your edits stop it with a conflict, and hooks are never trusted for you. A Codex project whose files changed needs its hooks reviewed again.

## How scribe replaces the binary

`scribe update` only replaces a binary whose installer it can prove. Replacing the binary needs Unix; elsewhere `update` reports the commands to install by hand.

| Install channel | How `update` proves ownership | What `update` does |
| --- | --- | --- |
| Checksum installer (`install.sh`) | `.scribe-installed.sha256` beside the binary matches its digest | Downloads the signed checksum list, verifies its signature, checks the binary against it, replaces in place, and rewrites the receipt. |
| npm package (`@orbit-tools/scribe`) | Binary sits inside the package with its manifest | Verifies a versioned release archive, runs npm offline on that file and checks the package and binary changed. |
| Anything else | `make install`, a copy, or a binary modified since install | Never replaces it; prints the manual install commands and changes nothing. |

### Checksum installer and locks

`install.sh` writes `.scribe-installed.sha256` beside the binary. When that receipt matches the binary, `update` downloads the release's `scribe-checksums.txt` and `scribe-checksums.txt.sig`, verifies the detached RSA signature against the release-signing public key compiled into the binary (`release-signing.pub`, key `scribe-release-key-2`) before trusting any digest in the list, checks the binary against the verified list, stages it beside the old binary, renames it over, and rewrites the receipt. A signature that does not verify, or a binary that does not match the verified list, replaces nothing. `install.sh` does the same check with the public key embedded in it, so a release is trusted only when the operator's signing key produced its checksum list.

When the release key is rotated, a binary or installer from before the first release signed with the new key trusts only the old key and refuses that release; nothing is replaced. Reinstall once from that release: with its `install.sh`, as in the [Quick start](../../README.md#quick-start), or, for an npm install, with `npm install -g @orbit-tools/scribe@<version>`, whose package carries the new key. Later updates then verify as before. The cutover is described in [RELEASING.md](../../RELEASING.md#rotate-or-revoke-the-key).

If the binary changed since installation, including while the release downloaded, `update` leaves it untouched and prints the manual install commands.

Both `install.sh` and `update` serialize writes with a persistent `.scribe-install.lock` in the install directory. For the transition from the preceding installer, both also take `.scribe-install.lock` in the install directory's parent first.

Do not remove either lock file while writers may run. The install directory must be writable by you; its parent need not be.

If that parent lock is absent and the parent denies creation (by permission or a read-only filesystem), both proceed with the installation lock alone. An existing inaccessible or unsafe parent lock is an error.

### npm package upgrades

A binary inside `@orbit-tools/scribe` is never written directly: `update` verifies the signed release manifest and the exact `scribe-npm-<version>.tgz` digest, stages those bytes in a private temporary file and runs npm offline on the local archive. Missing archives or failed verification stop the update before npm or project changes. After npm exits, Scribe verifies that this package now names the release and its binary changed.

For manual recovery, obtain the versioned archive, `scribe-checksums.txt` and its detached signature. Verify the list with an independently trusted release public key using the README verification procedure. Require exactly one signed `# scribe-release v<version>` line matching the requested release and one entry for the exact bare archive name. Reject duplicate or path-qualified names. Match the archive SHA-256 to its signed digest before running the printed offline command from that directory. Stop on any missing file or mismatch.

When `npm` on `PATH` belongs to another Node, or a project-local or `npx` copy of scribe ran, npm upgrades another global prefix (install root). `update` reports that with the command and converges nothing.

### When npm skips postinstall (`npm_binary_missing`)

When npm upgrades the package but skips its postinstall script (npm 12 blocks install scripts unless approved, and `--ignore-scripts` skips them), the native binary is missing and `update` reports `npm_binary_missing`.

The diagnostic prints the recovery route for your package, project and data directory paths. When all three paths are UTF-8 and contain no control character, line or paragraph separator or bidirectional mark, relay and run the printed Node command beginning with `env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node <package>/bin/scribe.js --root <root> update ...` exactly as printed, preserving both `env -u` entries and the printed quoting.

A path containing a control character (such as a newline), a line or paragraph separator, or a bidirectional mark (such as U+200F) is never printed inside a command, because scribe prints those characters as escapes. If all three paths are UTF-8 and any of them has one, the diagnostic tells you to change to the project directory and run a command with a `<package-dir>` placeholder and `--target .`. Do not run that text as printed: replace `<package-dir>` with the package's directory, quoted for your shell. When the data directory path has one, the command also leaves out `--root`; add the `--root` or `SCRIBE_ROOT` you gave `update`. The later step for an approved postinstall uses a `<scribe-binary>` placeholder in the same way. If any path is not UTF-8, the [native installer route](#non-utf-8-paths-during-npm-recovery) applies instead.

That package's own `scribe.js` shim (Node wrapper) downloads and verifies the binary, which an earlier `scribe` on `PATH` from another install cannot do, then converges the project.

The `env -u` prefix clears `SCRIBE_BINARY` and `SCRIBE_SKIP_DOWNLOAD` for that command only: a nonempty `SCRIBE_BINARY` would run another binary, and `SCRIBE_SKIP_DOWNLOAD=1` would skip the download and leave the binary missing.

### Non-UTF-8 paths during npm recovery

If the package, project or data directory path is not UTF-8, Node cannot reliably carry those native path bytes, so the diagnostic prints a native installer route instead of a Node command.

Relay and follow that complete recovery as printed: follow the trusted README bootstrap, verify the checksum list signature with an independently trusted release key, require one matching signed release tag and a single bare `install.sh` entry, match the installer to its signed digest, stop on any failure, and install into a chosen UTF-8 directory with `SCRIBE_INSTALL_DIR=<absolute-UTF-8-directory> sh install.sh <release-tag>`.

Then use your shell's native path handling to change to the original project directory and run `<absolute-UTF-8-directory>/scribe --root <root> update --version <version> --target .` (or without `--root`, adding the `--root` or `SCRIBE_ROOT` you gave `update`, when the data directory path cannot be quoted portably).

This changes the project hooks to use the separate installation. The original npm package still needs repair or removal.

## Downloads, failures and child processes

When `curl` or `npm` is missing or fails, `update` stops and prints the exact commands to run instead. When an `init` it runs stops, `update` prints that `init` to rerun. Each printed `scribe update` or `init` carries `--root` with the data directory this run read, under the same quoting rules as the [`init` that records a project](#projects-with-no-record).

Downloads enforce HTTPS on every hop and ignore `.curlrc` (like `install.sh`, without `--retry`), plus a connect timeout and an idle deadline so a stalled transfer ends while a slow one finishes.

Every child `update` runs executes in its own process group with a wall-clock deadline and a cleared environment containing only allowlisted variables ([decision](../design/0-scribe/4_decisions.md#scribe-update-runs-supervised-children)):

| Child | Allowed environment variables |
| --- | --- |
| `init`, `summary refresh` | Base variables (`PATH`, `HOME`, `USER`, `LOGNAME`, locale (`LANG`, `LC_ALL`, `LC_CTYPE`), `TMPDIR`), plus `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS` (for reaching systemd's user manager on Linux when refreshing an installed timer), and `SCRIBE_SERVICE_MANAGER` (so what stops `update` from managing a job stops these too). |
| `curl` | Base variables, plus proxy and trust-store variables. |
| `npm` | Base, proxy and trust-store variables, plus npm prefix, registry and userconfig variables. |
