# scribe — agent guide

scribe is a standalone Rust CLI and Orbit plugin that records explicitly marked preferences, catalogs opted-in sessions, lets agents search and read those records through the CLI, and provides the routines that keep them current. Product behavior is in [the design](docs/design/0-scribe/1_overview.md); code boundaries are in [ARCHITECTURE.md](ARCHITECTURE.md).

## Rules

- Work only within authorized scope. Implementation or a PR request does not authorize merging.
- When filing a task that depends on rollout proof, identify who can supply it and where the worker can verify an accessible record, or name an operator prerequisite that records it before dependent work; keep rollout gated and give the implementing leaf independently verifiable local evidence. Local-only test criteria need no operator prerequisite.
- Update the docs a change makes stale in the same PR as the change; stale docs are a review blocker.
- Edit this file only when a rule, command, or pointer changes; put feature descriptions in the owning design docs.
- Do not edit `CHANGELOG.md` during task work; the authorized release-preparation process compiles it ([`RELEASING.md`](RELEASING.md)).
- Never commit secrets: not in code, docs, records, commit messages or filenames.

## Branching

- `agent-main` is the integration branch; commit directly (gate `direct`, set in [about.md](about.md)). `main` receives only release promotions and hotfixes ([`RELEASING.md`](RELEASING.md)).

## Gates

- Complete the four [test evidence fields](.github/pull_request_template.md) in the PR body or, for direct commits, in the change record. CI checks the fields on ready PRs. Reviewers check the substance.
- Start at the public boundary. Extend an existing table for another input to the same invariant. Justify a unit test under STD-04 §R23. Keep sole security and incident guards under §R25. Compare test times on like runners and use no count ceiling.

- `make ci-fast`, `make ci-lint`, `make check-bin`, and `make goldens` must pass before review.
- After changing help or output, run `make goldens UPDATE=1` and review the diff as a contract change.
- `make ci` runs the full test and doctest suite in CI on Linux and macOS.
- [docs/development.md](docs/development.md) lists each gate target, the optional local tools and the layout of the tree.
- A change to `npm/` or `scripts/smoke-npm-install.sh` also passes `npm test --prefix npm` and `scripts/smoke-npm-install.sh --local-package-check`.

## Code

- Follow [ARCHITECTURE.md](ARCHITECTURE.md) for layer boundaries and ownership.
- Declare coupled files up front using [the footprint companions map](docs/footprint-companions.md).
- Store writes go through `Store::write`, or `Store::transaction` for a whole command, so itemized commands can admit their kit audit starts before committing the effects. Use the corresponding `write_with_cleanup` or `transaction_and_cleanup` variant when a caller must retain the committed result separately from post-commit cleanup errors (all in [store/tx.rs](crates/scribe-store/src/store/tx.rs)).
- Never hold a `Store::transaction` across a model call ([store/tx.rs](crates/scribe-store/src/store/tx.rs)).
- Reads never write or lock.
- Each app's `Command::audit` in `scribe-core` (`crates/scribe-core/src/app/<app>/mod.rs`) decides whether its commands are audited. `hook` declares on its `Event` ([app/hook/stdin.rs](crates/scribe-core/src/app/hook/stdin.rs)) instead, and the read-only `brief`, `mark`, `message` and `search` have no `Command::audit`: they pass no audit to `composition::execute`.
- In an audited app, read commands return `None` from `Command::audit`.
- The binary settles kit outcomes after output.
- Audit lines carry ids and error codes, never argument values, content or model text ([decision](docs/design/0-scribe/4_decisions.md#mutating-commands-are-audited-through-one-guard)).
- `--json` field names and the list envelope are contracts: add fields, never rename or retype them (STD-01 R10). The store's persisted shape is also a contract; preserve compatibility when changing it.
- A change to an exported document's shape bumps `FORMAT` in [codec/mod.rs](crates/scribe-store/src/codec/mod.rs).
- A persisted-shape change appends a database migration step in [driver/sqlite/schema/](crates/scribe-store/src/driver/sqlite/schema/mod.rs).
- Do not bump `FORMAT` unless a change also alters an exported document's shape.
- Product behavior and decisions belong in [scribe design docs](docs/design/0-scribe/); new feature docs start from [the design template](docs/design/_templates/).

## Tests

- Use temporary roots in store tests.
- Set `HOME` and `SCRIBE_*` on child commands; repository fixtures are in [tests/support](crates/scribe/tests/support/mod.rs).

<!-- canon:begin -->
<!-- Managed by canon sync; edits inside this block are overwritten. -->
## Standards from the constellation canon

This repository adopts these standards from the `constellation` canon, vendored read-only in `docs/standards/` (each a directory: `STD-nn.md` holds the rules, `why.md` and `checks.md` the reasons and gates):

- `STD-01@8` — [STD-01.md](docs/standards/STD-01-cli-surface/STD-01.md): CLI surface — command grammar, inputs and effects, output modes, errors, help, and golden-tested public surfaces
- `STD-02@21` — [STD-02.md](docs/standards/STD-02-architecture-and-errors/STD-02.md): Architecture and errors — layering, boundaries, typed errors, failure semantics, idiom and naming, logging, and test…
- `STD-03@3` — [STD-03.md](docs/standards/STD-03-concurrency-and-process-safety/STD-03.md): Concurrency and process safety — locks, channels, durable writes, state evolution, subprocess lifecycles, destructive…
- `STD-04@7` — [STD-04.md](docs/standards/STD-04-testing-and-verification/STD-04.md): Testing and verification — test design, hermetic tests, honest gates, docs as contracts, and evidence-based…
- `STD-05@4` — [STD-05.md](docs/standards/STD-05-security-boundaries/STD-05.md): Security boundaries — authority, filesystem containment, child environments, redaction, local network surfaces, supply…
- `STD-06@8` — [STD-06.md](docs/standards/STD-06-design-docs-and-feature-tracking/STD-06.md): Design docs and feature tracking — one folder per feature, a delivery stage separate from doc approval, a generated…
- `STD-09@9` — [STD-09.md](docs/standards/STD-09-project-docs/STD-09.md): Project docs — a shared structure for the README and common repository documentation
- `STD-11@7` — [STD-11.md](docs/standards/STD-11-agent-context/STD-11.md): Agent context — skills, instruction files, and any context an agent rereads
- `STD-12@13` — [STD-12.md](docs/standards/STD-12-source-style/STD-12.md): Language and source style — names, layout and idiom, as a common core with one subgroup per language
- `STD-16@3` — [STD-16.md](docs/standards/STD-16-release-engineering/STD-16.md): Release engineering

Follow them; they are normative. To deviate from a rule, record a decision in this repository's design docs citing `STD-nn@<version> §Rn` and list it under `[[adopt.deviation]]` in `canon.toml`; never edit `docs/standards/` (`sh docs/standards/check.sh` enforces this).
Reviewers check every change against the adopted standards and report violations as `STD-nn §Rn` with file:line evidence.
If a vendored standards file is wrong, attach a patch for the canon to the task and stop; never sync from a local canon clone.
Profile: [cli, rust, service, stateful]
Principles v1: [principles/principles.md](docs/standards/principles/principles.md)
<!-- canon:end -->
