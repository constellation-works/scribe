---
type: guide
summary: Bring scribe to the newest published release and rerun init for the projects it finds.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who has scribe installed and wants the newest release
question: how do I update scribe and the projects I set up with it?
---

# Update

Run `scribe update` to bring the binary to the newest published release and rerun its `init` for the projects it finds, or add `--check` to report the release and the projects without changing anything.

`scribe update` brings the binary to a published release, then reruns the new
binary's `init` for the projects it finds:

```sh
scribe update --check                      # report only: the release and the projects found
scribe update                              # the newest release
scribe update --version 0.3.0 --target /absolute/path/to/project
```

With no `--version`, the newest release is looked up once on the GitHub API,
and every later step uses that exact tag. `update` only acts on a binary whose
installer it can prove:

- **The checksum installer.** `install.sh` writes `.scribe-installed.sha256`
  beside the binary. When that receipt matches the binary, `update` downloads
  the release, checks it against the release's `.sha256` sidecar, stages it
  beside the old binary, renames it over, and rewrites the receipt.
  Both `install.sh` and `update` serialize those writes with a persistent
  `.scribe-install.lock` in the same directory. For the transition from the
  preceding installer, they also take the persistent lock in its parent first.
  If that lock is absent and the parent denies its creation, by permission or
  because the parent is on a read-only filesystem, they proceed with the
  installation lock alone; an existing inaccessible or unsafe parent lock is an
  error. Do not remove either lock file while writers may run.
  The install directory must be writable by you; its parent need not be.
- **The npm package.** A binary inside the `@orbit-tools/scribe` package is
  never written: `update` runs `npm install -g @orbit-tools/scribe@<version>`,
  then checks that this package now names the release and its binary
  changed. When the `npm` on `PATH` belongs to another Node, or a
  project-local or `npx` copy of scribe ran, npm upgrades another prefix:
  `update` says so with the command and converges nothing. When npm
  upgraded the package but skipped its postinstall (npm 12 blocks install
  scripts by default; `--ignore-scripts` skips them), the binary is missing and
  `update` reports `npm_binary_missing`. The diagnostic prints the recovery
  route for the package and project paths. When both paths are UTF-8, relay and
  run the package-qualified Node command it prints, beginning with
  `env -u SCRIBE_BINARY -u SCRIBE_SKIP_DOWNLOAD node
  <package>/bin/scribe.js update ...`, exactly as printed. That package's own
  `scribe` shim downloads and verifies the binary, which a `scribe` earlier on
  `PATH` from another install cannot do, then converges the project. The
  `env -u` prefix clears the wrapper's `SCRIBE_BINARY` and
  `SCRIBE_SKIP_DOWNLOAD` for this command only: a nonempty `SCRIBE_BINARY`
  would otherwise run another binary, and `SCRIBE_SKIP_DOWNLOAD=1` would
  otherwise skip the download and leave the binary missing. Preserve both
  `env -u` entries and the printed quoting.

  If either path is not UTF-8, the diagnostic prints a separate native
  installer route instead of a Node command. Relay and follow that complete
  recovery as printed: download `install.sh` and `install.sh.sha256` from the
  release, verify the SHA-256, and install the release into a chosen UTF-8
  directory with `SCRIBE_INSTALL_DIR=<absolute-UTF-8-directory> sh install.sh
  <release-tag>`. Then use the shell's native path handling to change to the
  original project directory and run
  `<absolute-UTF-8-directory>/scribe update --version <version> --target .`.
  Node cannot reliably carry those native path bytes. This changes the project
  hooks to use the separate installation; the original npm package still needs
  repair or removal.
- **Anything else** (`make install`, a copy, a binary changed since it was
  installed, including while the release downloaded) is never replaced. `update` reports the commands that install the
  release by hand and changes nothing.

When `curl` or `npm` is missing or fails, `update` stops and prints the exact
commands to run instead. Downloads use the installer's `curl` flags: HTTPS on
every hop and no `.curlrc`, plus a connect timeout and an idle deadline, so a
stalled transfer ends while a slow one finishes. Replacing the binary needs
Unix; elsewhere `update` reports the commands. `update` never runs on its own
and never checks for a release unless you run it.

After the binary is current, `update` runs `<binary> --root <root> --provider <p> init
--target <dir>` for each provider whose `scribe-init.json` receipt is in the
working directory, or in `--target`. `init` keeps no list of projects, so run
`scribe update --target <dir>` once for each other initialized project. Each
`init` converges as described above: your edits stop it with a conflict, and
hooks are never trusted for you. A Codex project whose files changed needs its
hooks reviewed again.

Rerunning `update` changes nothing once everything is current, and finishes a
run that stopped part way. Every child it runs (`curl`, `npm`, `init`) runs in
its own process group with a deadline, and gets only `PATH`, `HOME`, `USER`,
`LOGNAME`, the locale and `TMPDIR`, plus the proxy, trust-store and npm
configuration variables the download needs
([decision](../design/0-scribe/4_decisions.md#scribe-update-runs-supervised-children)).
