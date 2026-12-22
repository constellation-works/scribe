---
title: Worker — Design
owner: claude
created_date: 2026-12-22
updated_date: 2026-12-22
last_validated: 2026-12-22
status: Draft
feature: worker
doc_role: design
type: design
summary: How Scribe saves typed messages by hook, runs a confined provider call on a timer, and reports failures.
tags: [worker]
paths: ["crates/scribe-core/src/app/session/**", "crates/scribe-core/src/app/memory/**", "crates/scribe-core/src/app/hook/**"]
related_features: [0-scribe]
related_artifacts: [ORB-40393, ORB-40381]
---

# Worker — Design

This is a proposal; nothing here is built. It keeps the session pass itself:
`prepare` still chooses and redacts a window, and `apply` still checks every
quote, bound and basis before one transaction writes it. Only what happens
between them changes.

## 1. Typed messages are saved by the hooks

Group chats already work this way: each hook reads the new part of the
transcript and stores the user's typed turns. Recorded chats use the same code
and the same exclusions. A message is stored when the user sends it, or at
the next hook if the transcript is not written yet.

**Catch-up.** Whenever a hook or the worker touches a recorded chat, it compares
the typed turns in the transcript with the stored ones, by message ID, over
the whole chat. It adds what is missing. That covers:

- a hook that did not run, for example after a crash;
- a turn in a part already summarised that an earlier version skipped (one
  such message was found on 2026-12-22);
- chats recorded while passes were failing.

The hook does the comparison only while it can finish within its time limit
and leaves the rest to the worker. A stored message is never rewritten by
catch-up, and a forgotten one never returns. After this, a failed summary can
delay a summary but cannot lose what the user typed.

## 2. The timer starts the worker

`scribe init` installs one user-level job: a launchd agent on macOS, a systemd
user timer on Linux. It runs `scribe work` every five minutes. With nothing due
the worker reads one row and exits.

| Need | launchd | systemd |
|---|---|---|
| Laptop asleep | Missed times become one run on waking | `Persistent=true` does the same |
| Limits enforced from outside | The job's own resource limits | `RuntimeMaxSec`, `MemoryMax`, `TasksMax` |
| Only one at a time | The job itself, and a lease in the store | The same |

The service manager owns the process, so it is not a detached child of a hook
([STD-03 §R16 and §R22](../../standards/STD-03-concurrency-and-process-safety/STD-03.md)).
`scribe update` rewrites the job when the program's path changes, and
`scribe summaries off` removes it. Where there is no service manager, as in
many containers, `scribe init` says so and `scribe summaries run` does the
same work by hand.

## 3. One run

1. `prepare` returns the next window, already redacted, and a sealed basis.
2. The worker starts the provider that wrote the chat, confined (§4), with the
   request on stdin. The model gets no tools.
3. The answer comes back on stdout, with a size cap.
4. `apply` checks it. A refused answer gets one correction attempt, then backs off.

The program and its flags are fixed in code; no shell is involved. Claude runs
with `--print --safe-mode --tools "" --no-session-persistence` and a JSON
schema. Codex runs `exec --ephemeral --ignore-user-config --ignore-rules` in
its read-only mode with an output schema.

**Limits** (settings, with these defaults):

| Limit | Default | Why |
|---|---|---|
| Model | Haiku for Claude Code, `luna` for Codex | Today's defaults |
| One run | 5 minutes | Today's activity limit |
| One worker | 10 windows or 15 minutes | Leaves the computer alone |
| One day | 200 runs | The owner's store averages roughly 36 passes a day, and catch-up days can need well over 100 |

At the daily limit the worker stops until midnight UTC, and `scribe status`
says so.

**Supervision** is `cw-supervise`: its own process group, a time limit, a stop
signal then a kill, and a sweep. Scribe adds no process code.

## 4. Confinement

Each run goes through `cw-sandbox`: Seatbelt on macOS, Bubblewrap on Linux. It
starts from nothing readable in the home folder and adds only:

- the provider's own program and system libraries;
- its sign-in (below);
- one private empty working folder, removed afterwards;
- the network.

Scribe's store, the transcripts and the rest of the home folder stay hidden.
The environment is empty except for a short allowlist. The network cannot be
limited to the provider's address: the sandbox can only allow it or not.

**What the sign-in needs.** Trials on 2026-12-22 with a one-word prompt:

| Case | Result |
|---|---|
| Claude, macOS, keychain | Found its sign-in with only the keychain folder readable, but could not renew it. An unconfined run afterwards failed the same way. The sign-in was last saved on 2026-11-01, so it had probably lapsed already; the trial does not prove that |
| Claude, macOS, token variable | Answered in 0.7 s with the whole home folder hidden |
| Codex, macOS | Started with a private state folder and stopped at "not logged in". Its sign-in was not tried |
| Claude, Linux | Its credentials are a file. Bubblewrap works on the owner's server. No run was tried |

Two consequences:

- **An app started from the desktop does not have the terminal's token
  variable.** The timer will not either. So `scribe init` makes one harmless
  confined run and, if it fails, asks the user to sign in with the provider's
  own command.
- **A sign-in can renew itself during a run.** If the sandbox stops the new one
  from being saved, the user may be logged out. The provider's own credential
  store must therefore stay writable, and only that. Step 3 of the plan starts
  by proving this for each provider and system. A provider that fails the
  test does not ship.

**No sandbox, no runs.** If the machine cannot confine, there are no summaries.
Typed messages are still saved, and `scribe status` gives the reason. Scribe
never runs a provider unconfined.

## 5. Scribe's own runs stay out of its records

Three independent guards, because one missed flag would make Scribe summarise
itself:

1. The provider flags above turn off hooks, plugins and saved sessions.
2. The worker sets a marker variable, and every Scribe hook exits at once when
   it sees it.
3. The sandbox hides the store and the transcripts, so a hook that ran anyway
   could write nothing.

## 6. What the user is told

`scribe init` prints this and waits for an answer:

> Scribe can summarise the chats you record with /scribe on. To do that it
> sends their text to Anthropic through your own Claude sign-in, using a small
> model, up to 200 times a day. It counts toward your plan. Turn it off any
> time with `scribe summaries off`. Summarise recorded chats? [y/N]

The names follow the provider. Only a yes turns summaries on. A script passes
`--summaries` or gets none. Saving typed messages sends nothing anywhere and
needs no answer. A chat's messages are summarised only by the provider that
wrote it. As today, the request can carry the title and summary of a linked
chat, which may come from another provider.

**The weekly profile is one run over all recorded chats**, so it cannot follow
that rule. It sends the current profile, the titles and summaries of up to 40
chats, some of the user's own typed messages from three of them, and their
approved preferences.

- With one provider set up, that provider gets the run. The question above
  gains a sentence: "Once a week it also sends your profile and recent
  summaries, with some of your messages."
- With two, `scribe init` asks separately, and the default is none:

> The weekly profile is written from all your recorded chats, so one company
> sees summaries and some messages from chats you had with the other. Who
> should write it? [claude/codex/none]

With none, chats are still summarised and the profile stays as it is. The
answer is one setting. The run never falls back to the other provider, and
adding a second provider later stops the profile run until the user chooses.

## 7. Failures are visible

One health check reads the store and answers three questions: is work overdue,
did the last runs fail, and is the timer installed and pointing at this
program? It does not depend on the worker, so it notices a worker that never
starts.

- **The brief** shows one line when a recorded chat has waited more than two
  hours of the user's activity, or three runs in a row failed. It names the
  cause and the command that fixes it.
- **`scribe status`** shows the whole picture: hooks, sign-in, sandbox, timer,
  last success, waiting chats, runs used today, and the next step.

Causes have stable codes, such as `signin_expired`, `sandbox_unavailable`,
`timer_missing`, `daily_limit` and `answer_refused`.

## 8. Why the first attempt left, and what differs

Scribe ran models inside its own process until November 2026.

| Then | Now |
|---|---|
| A hook could not own a long process, so Orbit's routine did | The operating system's timer owns it |
| Scribe had its own process supervision. Its tests gave a real child 60 ms and failed on a busy Mac (`issue-5`, `issue-6`) | Supervision is the kit's, tested there. Scribe tests the worker against a fake runner and a fake clock, and has one real confined run that waits for a result, never for a short timer |
| Provider output shapes and flags were checked by hand | `scribe init` and `scribe status` make a harmless run, so a changed provider shows up as a named failure |
| Runs could read the home folder | Runs are confined |

## 9. Moving over

The Orbit plugin goes away in two releases, so that no chat is summarised twice:

1. **First release.** The store records who does the work: `orbit` or `scribe`.
   New stores start with `scribe`; a store the plugin has used stays with
   `orbit`. `prepare` refuses the other one, inside the same transaction that
   reserves a window. `scribe summaries on` switches over and prints the
   command that turns off Orbit's routine.
2. **Next breaking release.** The plugin, its jobs, routines, schemas and the
   generated Codex package are removed, and `orbit` is no longer accepted.

**The owner's Mac:** upgrade, sign in once, `scribe summaries on`, then disable
the routine. Progress lives in the store, so the next window follows the last.
The owner allowed the profile run to read every provider's chats on 2026-12-19;
the switch still asks which provider gets it.
**dk-server-2:** has neither Scribe on its login path nor the plugin, so there
is nothing to move. Check again when the first release is ready.

Cataloging a past chat and closing a group keep their commands; the worker
does the runs that Orbit's catalog job did. Three documents in the umbrella
repository mention the plugin and need an edit when it goes.

## 10. Concerns & honest limitations

- The provider's program could itself send the text elsewhere over the open
  network. That is the trust the user already gives it.
- Summaries use the user's plan, and a run can fail because the plan's own
  limit is reached.
- macOS shows a notice that Scribe added a background item.
- Provider flags and sign-in storage can change without notice. The daily
  check finds that; it cannot prevent it.
- A user who never signs in from a terminal has one extra step.
- Antigravity chats get no summaries from the worker. Today they get them only
  if the user has named an Orbit crew for them. The worker still saves their
  typed messages.
- Catch-up works only while the provider keeps the transcript, by default 30
  days for Claude Code.
- Unproven until built: saving a renewed sign-in from inside the sandbox, all
  of Codex's sign-in, and any confined run on Linux.

## Task References

- [ORB-40393] writes this design under the epic [ORB-40381].
- [ORB-28142] and [ORB-28144] moved the runs to Orbit, which this reverses.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
