---
type: policy
summary: How to report a security issue privately, what components are in scope, and the known limits of scribe's local security boundary.
created_date: 2026-12-09
updated_date: 2026-12-21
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
- **Release checksum verification:** `install.sh` trusts a binary's SHA-256 only from the release's signed checksum list, `scribe-checksums.txt`. It verifies that list's detached signature, `scribe-checksums.txt.sig`, against the release key compiled into the installer (`scribe-release-key-2`, public half `release-signing.pub`) before it reads any digest. A list whose signature does not verify is refused with `release checksum signature verification failed for scribe-checksums.txt` before the installed binary is replaced. A binary that does not match the verified list is refused too. Signing new content — a list with digests the release key has never signed — needs the private release signing key, and the installer and native updater require exactly one signed release tag matching the requested version. Older lists without that identity are refused. After verifying the signature and tag, remove the tag comment from a separate copy for strict checksum readers (see RELEASING.md). Setting `SCRIBE_RELEASE_PUBLIC_KEY_FILE` with `SCRIBE_RELEASE_PUBLIC_KEY_FILE_ACKNOWLEDGE_TRUST_CHANGE=1` explicitly replaces the compiled-in key; without that acknowledgement the override is refused.
- **Installation trust:** Follow the [bootstrap instructions](README.md) from a trusted checkout and the [npm installation guide](npm/README.md) for the verification steps specific to each channel. A same-release digest alone detects corruption. Independent authentication requires a trusted verification key or an independently authenticated package.
- **Stored agent-written text:** text an agent stores in Scribe, such as a handoff, an open item or a note, can influence a later session of the same user, and Scribe cannot stop a model from following it. That is a known limit, not a vulnerability. A bypass of a permission or approval check is a vulnerability.
- **Provider-bound session windows:** with `session_provider_only` on, Scribe selects the crew configured for the transcript's provider. Only Orbit 0.61.0 and later check that the crew really runs on that provider and refuse the call when it does not. Earlier Orbit releases run the named crew unchecked, so keep each crew on its own provider there. A `scribe` binary older than the setting ignores it, so upgrade the binary before the plugin. See the [plugin README](plugin/.orbit-plugin/README.md).
- **Linked sessions across providers:** a window bound by `session_provider_only` still carries the title and summary of every recorded session linked to it, including one recorded through another provider. Both are model-written; the linked session's transcript text is not sent. This is documented behavior, not a vulnerability. To keep a session's title and summary from another provider, do not link across providers.
- **Inherited macOS access rules on exports:** `scribe export` checks the owner and the mode of an existing target directory, not its access control list. On macOS, files and directories take the inheritable entries of their parent's list, which their mode does not show. Two cases remain: a new target directory created inside a folder that has such entries, and an existing owner-only directory that has them itself. The users named there may then be able to read the exported files. Export to a new directory inside a folder that is not shared.
- **Unsupported platforms:** Windows hosts are not supported, and Unix owner-only permission checks are a no-op on non-Unix platforms.
