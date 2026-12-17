# @orbit-tools/scribe

npm proxy for the [Scribe](https://github.com/constellation-works/scribe) CLI.

The package holds no native binary. On install, it downloads the `scribe-<target>` binary from the GitHub Release whose tag is `v` plus this package's version, checks it against the release's `scribe-<target>.sha256` sidecar and exposes it as the `scribe` command. A missing asset, an invalid sidecar, a digest mismatch or an unsupported platform fails the install and installs no binary. The sidecar comes from the same release as the binary: it detects corruption but does not independently authenticate a compromised release.

## Usage

```sh
npm install -g @orbit-tools/scribe
scribe --version
scribe init --provider claude-code --target /absolute/path/to/project
scribe brief
```

`scribe init` scaffolds the skill and hooks into an existing project (`--provider codex` for Codex); it grants no hook trust.

To upgrade, run `scribe update`: it authenticates the versioned release archive against the signed checksum list, installs the verified local file with npm offline and then converges the project's skill and hooks. It never overwrites the binary inside this package.

All arguments, standard streams, the exit status and a terminating signal pass through to the native binary. The package version always equals the Scribe release it installs, so `npm install -g @orbit-tools/scribe@0.3.0` installs Scribe `v0.3.0`.

npm 12 and later block install scripts unless you approve them. If the postinstall does not run, the first `scribe` command downloads and verifies the binary the same way, and npm's script policy stays as it is. To download at install time instead, approve the postinstall, but only when `npm config get ignore-scripts` prints `false`. `ignore-scripts`, set by a flag, the environment or npm config, overrides `allow-scripts`: while it is set, the approval runs nothing and npm reports nothing:

```sh
npm install -g --allow-scripts=@orbit-tools/scribe @orbit-tools/scribe
```

The Claude Code, Codex and Antigravity plugin hooks run `scribe`; the project hooks `scribe init` writes name the native binary inside this package instead. After installing or upgrading, run `scribe --version` once so no hook is the first to need the download. A hook that runs the npm command also needs `node` on its `PATH`. Install the integrations from the [guide](https://github.com/constellation-works/scribe/blob/agent-main/docs/guide.md).

## Supported platforms

macOS and glibc-based Linux, on arm64 or x64. Other platforms fail with `unsupported platform`; native Windows is not supported.

## Environment variables

| Variable | Effect |
|---|---|
| `SCRIBE_BINARY` | Path to a local `scribe` binary. Skips the download, and the command runs that path without verifying it. |
| `SCRIBE_SKIP_DOWNLOAD=1` | Skips the download. Unset it before the first `scribe` command, which then downloads and verifies the binary. |

Scribe's own variables, such as `SCRIBE_ROOT` and `SCRIBE_FORMAT`, reach the binary unchanged.

## License

MIT.
