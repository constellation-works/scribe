---
type: design
summary: "Spec: the sign-in trials the owner runs before the worker design is approved"
last_validated: 2026-12-22
---

# Spec: Sign-in trial

Two short trials show whether a confined run works with Scribe's own sign-in.
Only the owner runs them, because each creates or uses a sign-in. Nothing here
touches the sign-ins used for ordinary chats. **None of these commands has been
run with a sign-in yet.**

## Keep the token private

Run these in the system's own Terminal app, not in a chat and not in the Claude
app's Terminal panel, which an agent can read. Paste no output from the
the steps marked below into any chat.

| Step | What is on screen |
|---|---|
| `claude setup-token` (trial B) | **The token itself.** Clear the window afterwards |
| Pasting at the hidden prompt | Nothing |
| `codex login` (trial A) | A sign-in link and possibly a code, which are private until used |
| All others | No secret |

Never open or share `~/scribe-trial/codex/auth.json`; it holds the sign-in.

## Why This Exists

Confined runs are proven only for Claude Code on macOS. If a trial below fails,
section 4 of the [design](../2_design.md) changes before anything is built.

## Trial A: Codex on the Mac

Proves that Codex answers with a sign-in kept in a folder of its own. The rules
below are looser than the product's will be, so this proves the sign-in, not the
final confinement.

Create Scribe's trial sign-in. This opens the browser:

```bash
mkdir -p -m 700 ~/scribe-trial/codex ~/scribe-trial/work && CODEX_HOME=~/scribe-trial/codex codex -c cli_auth_credentials_store=file login
```

Check that the sign-in landed there. If the file is missing, stop:

```bash
test -s ~/scribe-trial/codex/auth.json && echo present || echo MISSING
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

**Renewal** does not hold up approval; it must pass before Codex ships. It
cannot be forced safely. Keep the folder, note the time below, and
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
P=$(realpath ~/.local/bin/claude); echo "Reply with the single word OK." | env -u ANTHROPIC_API_KEY -u ANTHROPIC_AUTH_TOKEN bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs "$HOME" --tmpfs /tmp --ro-bind "$P" "$P" --unshare-all --share-net --die-with-parent --chdir /tmp "$P" --print --safe-mode --tools "" --no-session-persistence --model haiku
```

The two variables named there would win over the token, so the command leaves
them out.

Pass: it prints `OK`. Then do the removal step below.

## Check the ordinary sign-ins

After each trial, open an ordinary Codex or Claude chat on the same machine and
send one message. Pass: it answers without asking you to sign in.

## If a step fails

Stop there and skip to the removal steps. Do not retry with the sandbox off or
with an ordinary sign-in. Then report which step failed:

| What happened | What to report | What it means |
|---|---|---|
| A sign-in step failed | The message, without any link, code or token | The trial did not start; nothing is decided |
| "Not logged in" or an expired session | The message | The confined run cannot use the sign-in; section 4 changes |
| "Operation not permitted", or the program does not start | The message | The confinement is too tight; we correct the rules and ask again |
| No answer after two minutes | Press Control-C, and say so | The same |

## Remove everything the trial created

**Trial A.** After the renewal check, sign the trial folder out, then delete it:

```bash
CODEX_HOME=~/scribe-trial/codex codex -c cli_auth_credentials_store=file logout
```

```bash
rm -r ~/scribe-trial
```

That folder holds everything trial A made. The ordinary Codex sign-in is in
`~/.codex` and is not touched.

**Trial B** saves nothing: the run's home folder and `/tmp` exist only in memory.
Forget the token in that shell, also after a failure:

```bash
unset CLAUDE_CODE_OAUTH_TOKEN
```

The token itself stays valid for a year. The documentation we read does not say
how to cancel one early, so keep it in a password manager for Scribe's setup, or
discard it unseen by anyone else.
