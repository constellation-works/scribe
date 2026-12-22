---
type: design
summary: "Spec: the sign-in trials the owner runs before the worker design is approved"
last_validated: 2026-12-22
---

# Spec: Sign-in trial

Two short trials show whether a confined run works with Scribe's own sign-in.
Only the owner runs them, because each creates a sign-in. They do not use or
change the sign-ins of ordinary chats. **The confinement was checked with
harmless programs; no command here has been run with a sign-in yet.**

They do not show that Codex can renew its sign-in while confined. That stays
unproven, and Codex does not ship before it is proven
([design, section 4](../2_design.md#4-confinement-and-sign-in)).

## Why This Exists

Confined runs are proven only for Claude Code on macOS. If a trial below fails,
section 4 of the design changes before anything is built.

## Keep the token private

Run these in the system's own Terminal app, not in a chat and not in the Claude
app's Terminal panel, which an agent can read. Paste no output from the
steps marked below into any chat.

| Step | What is on screen |
|---|---|
| `claude setup-token` (trial B) | **The token itself.** Clear the window afterwards |
| Pasting at the hidden prompt | Nothing |
| `codex login` (trial A) | A sign-in link and possibly a code, which are private until used |
| All others | No secret |

Never open or share the `auth.json` that trial A creates; it holds the sign-in.

## Trial A: Codex on the Mac

Proves that Codex answers with a sign-in kept in a folder of its own. The rules
below are looser than the product's will be, so this proves the sign-in, not the
final confinement. Use one Terminal window for all steps.

Create a new private folder. `mktemp` always makes a fresh one, so nothing that
already exists is used or, later, deleted:

```bash
T=$(mktemp -d "$HOME/scribe-trial.XXXXXX") && mkdir "$T/codex" "$T/work" && echo "$T"
```

Sign in. This opens the browser:

```bash
CODEX_HOME="${T:?}/codex" codex -c cli_auth_credentials_store=file login
```

Check that the sign-in landed there. If it says MISSING, stop:

```bash
test -s "${T:?}/codex/auth.json" && echo present || echo MISSING
```

Write the confinement rules:

```bash
cat > "${T:?}/codex.sb" <<EOF
(version 1)
(allow default)
(deny file-read-data (subpath "$HOME"))
(deny file-write* (subpath "/"))
(allow file-write* (subpath "$T/codex") (subpath "$T/work") (subpath "/dev"))
(allow file-read-data (subpath "$T"))
EOF
```

Ask for one word, confined:

```bash
(cd "${T:?}/work" && echo "Reply with the single word OK." | env -i HOME="$HOME" CODEX_HOME="$T/codex" TMPDIR="$T/work" PATH=/usr/bin:/bin sandbox-exec -f "$T/codex.sb" "$(realpath "$(whence -p codex)")" exec -c cli_auth_credentials_store=file --ephemeral --ignore-user-config --ignore-rules --skip-git-repo-check --sandbox read-only -)
```

Pass: it prints `OK`.

## Trial B: Claude Code on dk-server-2

Proves a confined run on Linux with only the token. As in trial A, the rules are
looser than the product's will be. Create a token in the Mac's
Terminal; it is shown once:

```bash
claude setup-token
```

Then, on dk-server-2, run this and paste the token when asked. The command
starts from an empty environment, so no other sign-in on that machine can answer
instead. The token is not shown or saved, and is never part of a command line.
The confined program receives it as an environment variable, which your own
programs and an administrator on that machine could read while it runs:

```bash
env -i HOME="$HOME" PATH=/usr/bin:/bin bash --noprofile --norc -c '
  read -rsp "Token: " CLAUDE_CODE_OAUTH_TOKEN; echo; export CLAUDE_CODE_OAUTH_TOKEN
  P=$(realpath "$HOME/.local/bin/claude")
  echo "Reply with the single word OK." | bwrap --ro-bind / / --dev /dev --proc /proc \
    --tmpfs "$HOME" --tmpfs /tmp --ro-bind "$P" "$P" --unshare-all --share-net \
    --die-with-parent --chdir /tmp "$P" --print --safe-mode --tools "" \
    --no-session-persistence --model haiku'
```

Pass: it prints `OK`.

## Check the ordinary sign-ins

Open an ordinary chat and send one message:

- after trial A, in Codex on the Mac;
- after trial B, in Claude on the Mac, where the token was made, and on
  dk-server-2.

Pass: each answers without asking you to sign in.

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

**Trial A.** In the same window, sign the trial folder out, then delete it. Both
commands act only on the folder made in the first step, and refuse if the window
no longer knows it:

```bash
CODEX_HOME="${T:?}/codex" codex -c cli_auth_credentials_store=file logout
```

```bash
rm -r "${T:?}" && unset T
```

If the window was closed, find the folder with the command below. Set `T` to the
exact path that the first step printed, then run the two commands above:

```bash
/bin/ls -ld "$HOME"/scribe-trial.*
```

**Trial B** leaves nothing on the server: its home folder and `/tmp` exist only
in memory, and the token ends with the command.

The token itself stays valid for a year. The documentation we read does not say
how to cancel one early, so keep it in a password manager for Scribe's setup, or
discard it unseen by anyone else.
