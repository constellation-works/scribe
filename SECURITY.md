---
type: policy
summary: How to report a security issue privately, what components are in scope, and the known limits of scribe's local security boundary.
created_date: 2026-12-09
updated_date: 2026-12-14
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
- **Release checksum verification:** `install.sh` trusts a binary's SHA-256 only from the release's signed checksum list, `scribe-checksums.txt`. It verifies that list's detached signature, `scribe-checksums.txt.sig`, against the release key compiled into the installer (`scribe-release-key-1`, public half `release-signing.pub`) before it reads any digest. A list whose signature does not verify is refused with `release checksum signature verification failed for scribe-checksums.txt` before the installed binary is replaced. A binary that does not match the verified list is refused too. Signing new content — a list with digests the release key has never signed — needs the private release signing key, but the signature covers only filenames and digests, not the release tag: the installer builds the download URL from the caller-supplied tag and matches the asset name only, so a previously signed list together with its matching binary still verifies (replay across tags is not detected). Setting `SCRIBE_RELEASE_PUBLIC_KEY_FILE` with `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1` explicitly replaces the compiled-in key; without that acknowledgement the override is refused. By contrast, the `@orbit-tools/scribe` npm package checks each binary against its unsigned `scribe-<target>.sha256` sidecar, and the README bootstrap checks `install.sh` against its unsigned `install.sh.sha256` sidecar. Both sidecars are published on the same GitHub Release, so they detect download corruption rather than independently authenticating a compromised release host.
- **Unsupported platforms:** Windows hosts are not supported, and Unix owner-only permission checks are a no-op on non-Unix platforms.
