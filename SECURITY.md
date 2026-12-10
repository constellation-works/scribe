---
type: policy
summary: How to report a security issue privately, what components are in scope, and the known limits of scribe's local security boundary.
created_date: 2026-12-09
updated_date: 2026-12-09
---

# Security policy

## Reporting a vulnerability

Report suspected vulnerabilities privately instead of opening a public issue or pull request.

- Open a private report through GitHub's Security Advisories page on the [scribe repository](https://github.com/constellation-works/scribe/security/advisories/new).
- Include the affected component or command, reproduction steps or a minimal fixture, the observed impact, and any suggested fix.
- Do not include live credentials, private session transcripts, or real user data from `~/.scribe`.

## Scope

This policy covers:

- the `scribe` workspace crates under `crates/` (`scribe`, `scribe-core`, `scribe-store`, `scribe-tools`), including store privacy checks, redaction, and provenance verification;
- the release installer (`install.sh`) and the `@orbit-tools/scribe` npm download proxy (`npm/`);
- the shipped provider packages and Orbit plugin definitions (`plugin/claude-code/`, `plugin/codex/`, `plugin/antigravity/`, `plugin/.orbit-plugin/`, `plugin/orbit-codex/`).

## Known limits

- **Same-user OS trust boundary:** Scribe enforces owner-only permissions (`0700` directories, `0600` files) and rejects symlinks or foreign-owned state on Unix, but another process running under the same OS user account can read or modify `~/.scribe`, hook cursors, and local transcripts.
- **Redaction scope:** Default redaction masks live values of the default credential environment variables (`CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`) and variables listed in `[redact] env`, plus high-confidence credential shapes regardless of variable name: `Authorization: Bearer …`, `ghp_`/`github_pat_`, `sk-ant-`/`sk-`, `AKIA…`, `xox[bp]-`, and PEM private-key blocks. The minimum is eight characters: a live value shorter than eight characters is not masked as a value, so a shorter secret without a recognized credential shape is stored unmasked. Other arbitrary secrets are not detected automatically.
- **Release checksum verification:** `install.sh` and `@orbit-tools/scribe` verify downloaded binaries against `.sha256` sidecars published on the same GitHub Release, which detects download corruption rather than independently signing against a compromised release host.
- **Unsupported platforms:** Windows hosts are not supported, and Unix owner-only permission checks are a no-op on non-Unix platforms.
