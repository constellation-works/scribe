---
type: design
summary: "Spec: the sign-in trials the owner runs before the worker design is approved"
last_validated: 2026-12-22
---

# Spec: Sign-in trial

Three short trials show whether a confined run works with Scribe's own sign-in.
Only the owner runs them, because each creates or uses a sign-in. Nothing here
touches the sign-ins used for ordinary chats. **None of these commands has been
run with a sign-in yet.**

## Why This Exists

Confined runs are proven only for Claude Code on macOS. If a trial below fails,
section 4 of the [design](../2_design.md) changes before anything is built.

## Trial A: Codex on the Mac

Proves that Codex answers when it can use only a folder of its own.

Create Scribe's trial sign-in. This opens the browser:

```bash
mkdir -p -m 700 ~/scribe-trial/codex ~/scribe-trial/work && CODEX_HOME=~/scribe-trial/codex codex -c cli_auth_credentials_store=file login
```

Write the confinement rules:

```bash
cat > ~/scribe-trial/codex.sb <<EOF
(version 1)
(allow default)
(deny file-read-data (subpath "$HOME"))
(deny file-write* (subpath "/"))
(allow file-write* (subpath "$HOME/scribe-trial/codex") (subpath "$HOME/scribe-trial/work") (subpath "/dev"))
(allow file-read-data (subpath "$HOME/scribe-trial"))
EOF
```

Ask for one word, confined:

```bash
cd ~/scribe-trial/work && echo "Reply with the single word OK." | env -i HOME="$HOME" CODEX_HOME="$HOME/scribe-trial/codex" TMPDIR="$HOME/scribe-trial/work" PATH=/usr/bin:/bin sandbox-exec -f ../codex.sb "$(realpath "$(whence -p codex)")" exec -c cli_auth_credentials_store=file --ephemeral --ignore-user-config --ignore-rules --skip-git-repo-check --sandbox read-only -
```

Pass: it prints `OK`.

**Renewal** cannot be forced safely. Keep the folder, note the time below, and
repeat the last command after ten days. Pass: it still answers, and the time has
moved.

```bash
stat -f %Sm ~/scribe-trial/codex/auth.json
```

## Trial B: Claude Code on dk-server-2

Proves a confined run on Linux with only the token. Create a token; it is shown
once:

```bash
claude setup-token
```

On dk-server-2, paste it at the hidden prompt. It is not printed or saved:

```bash
read -rs CLAUDE_CODE_OAUTH_TOKEN && export CLAUDE_CODE_OAUTH_TOKEN
```

```bash
P=$(realpath ~/.local/bin/claude); echo "Reply with the single word OK." | bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs "$HOME" --tmpfs /tmp --ro-bind "$P" "$P" --unshare-all --share-net --die-with-parent --chdir /tmp "$P" --print --safe-mode --tools "" --no-session-persistence --model haiku
```

```bash
unset CLAUDE_CODE_OAUTH_TOKEN
```

Pass: it prints `OK`. The token stays valid for a year; keep it for Scribe or
discard it.

## Clean up

Removes the trial's own sign-in and folder, after the renewal check:

```bash
CODEX_HOME=~/scribe-trial/codex codex -c cli_auth_credentials_store=file logout
```

```bash
rm -r ~/scribe-trial
```

## Failure

Record the exact message on ORB-40393, without any token. Do not retry with the
sandbox off or with an ordinary sign-in.
