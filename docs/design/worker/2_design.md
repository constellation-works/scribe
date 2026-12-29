---
title: Worker — Design
owner: claude
created_date: 2026-12-22
updated_date: 2026-12-29
last_validated: 2026-12-22
status: Accepted
feature: worker
doc_role: design
type: design
summary: How Scribe saves typed messages by hook, runs a confined provider call on a timer, and reports failures.
tags: [worker]
paths: ["crates/scribe-core/src/app/session/**", "crates/scribe-core/src/app/memory/**", "crates/scribe-core/src/app/hook/**", "crates/scribe-core/src/app/work/**"]
related_features: [0-scribe]
related_artifacts: [ORB-40393, ORB-40381]
---

# Worker — Design

Built so far: section 1; section 2, the timer, whose real load by launchd and
systemd runs on hosted CI;
section 3 for Claude Code; section 4's confinement, sign-in file and pause;
section 5; section 6 for Claude Code: `scribe init`'s question and
`--summaries`, `scribe summary on`, `off` and `profile`, and the weekly
profile run; section 7; and section 9's switch. Of
section 4's setup steps: the hidden prompt for the token at `scribe
summary on`, `--forget-sign-in`, the refusal of an API key, and what
whoever sets up or removes the sign-in is told about cancelling the token.
Not built: a run of Scribe's own for Codex and Antigravity; of section 1, the
profile's reading of typed messages from a chat that has no summary; of section
4, the notice before a token ends; and of section 7, the fixing command in every
line of the brief.
The design keeps the session pass itself:
`prepare` still chooses and redacts a window, and `apply` still checks every
quote, bound and basis before one transaction writes it. What changes is mostly
what happens between them. The two also learned the summary switch and to refuse
with `summaries_changed` once it has moved (§9), and, for the worker, to take
into a request only what chats of the chat's own provider wrote, a linked chat
included (§6).

## 1. Typed messages are saved by the hooks

When the user sends a message in a recorded chat, the hook saves it, with
today's exclusions: pasted blocks and code are left out of it, and a message
that holds a finance word or a sensitive word is not saved at all. If the
transcript is not written yet, the next hook saves it. They are ordinary
recorded messages, so the profile and `scribe message` see them. Built so far:
`scribe message` sees each at once, and the profile reads a chat's messages only
once the chat has a summary, so without summaries typed messages do not reach
it. Group-only messages stay as they are.

The hooks that save are those of a prompt, of a turn's end and of a chat's end,
so a chat closed before its turn ended keeps its last message. The hook at a
chat's end makes the same save as the one at a turn's end. A prompt that is a
`/scribe` line makes it too, unless the line switches the chat off. Claude Code
gives a plugin's `SessionEnd` hook 1.5 seconds when a chat ends; a save cut off
there writes nothing and is left to catch-up.

**A saved place per chat.** Recorded Claude chats on the owner's Mac have a
median size of 16 MB and reach 80 MB, so a hook must not read a whole file each
time. The store keeps, for each chat, how far its transcript has been read,
which message IDs were seen (transcripts repeat earlier records), and which
version of the reader did it. A hook reads only what follows. This applies to
Claude Code. Codex and Antigravity have no partial reader yet, so their hooks
read the whole file, as today.

**Catch-up** starts again from the beginning when there is no saved place, the
file was replaced, or the reader's version changed. This also finds a typed
message that an earlier version skipped inside a part already summarised (one
was found on 2026-12-22). It is the same read from an earlier place, so there is
one place for each chat:

- a prompt reads at most 32 MB and the end of a turn at most 256 MB, saves its
  place, and leaves the rest to the next hook;
- the worker, or `scribe session catch-up`, finishes in one go.

These limits are the save's. The same hooks can read more: the end of a turn
parses the whole transcript for its cataloging, a chat in an open group is read
without a limit, and a record longer than the limit is read whole.

A full read of an 80 MB chat takes about 0.3 s, so nearly every chat is caught
up by its first hook. A longer one saves new messages when the turn ends, not
at the prompt.

A chat still in use therefore finishes even when summaries are off. A chat that
has ended gets no more hooks: `scribe status` counts the unfinished ones, those
not written to for an hour that were never read or hold an unsaved typed message
after their saved place, and names the command. It counts Claude Code chats that
are still switched on and have a transcript listed. One whose transcript cannot
be read counts as finished; `scribe session catch-up` says why it was not read.
With summaries on, the worker finishes them within the hour (§2).

`status` checks a saved place by the file's device and inode, its size and
samples of its start and of the text before the place. When one does not fit, as
after the file was replaced or shortened, it checks the whole file for such a
message. When only the modification time differs it takes the chat as read and
does not read it again: Claude Code only appends to a transcript, and the Claude
app appears to change the times of old ones, which would make every `status` read
them in full. `status` so leaves an edit in place to the same size, away from the
samples, to catch-up, which reads such a file again from the start and saves the
new place. The hooks do the same. One chat that cannot be read does not stop the
others. Catch-up never rewrites a stored message and never brings back a
forgotten one.

**The same words as a summary keeps.** Both take a message from the transcript
through one function. The text a summary sends may be cut to fit; the stored
message is not. A hook is stricter about whose words they are: it leaves out
messages of a chat a script started, such as `claude -p`, and lines copied from
another chat. It cannot ask the user, so it keeps only what is plainly theirs. A
summary still adds those messages; without summaries they stay out.

**A failed save** is written to the audit log and left to the next hook. It never
stops the prompt. A save's audit target is `messages:<id>`: the health check
takes `session:<id>` from a hook as a summary that became due. The line holds a
code and no text of the chat: `transcript_changed` when every attempt found the
transcript or its saved place changed, `provenance_failed` when the transcript
is refused (a hook that already reports that refusal adds no second line),
`redact_env_unset`, a store code, or `message_save_failed`.

This needs a database migration, and an older Scribe refuses a newer store. By
our release rules that is a breaking change, so it ships in one.

## 2. The timer starts the worker

Turning summaries on installs one user-level job that runs `scribe summary run` every
five minutes: a launchd agent on macOS, a systemd user timer on Linux. The
worker checks which chats are due and usually exits at once. A wider look at
transcripts that hooks may have missed happens hourly: the first worker of an
hour runs what `scribe session catch-up` runs (§1), audited as that command,
before its windows, and the store keeps when. The other workers of that hour
read no transcript on. A reading that could not be made is left to the next
worker and never ends this one.

| Need | macOS (launchd) | Linux (systemd) |
|---|---|---|
| Missed while asleep | `StartCalendarInterval` combines them into one run on waking | `OnCalendar` with `Persistent=true` |
| Memory and process limits | No memory limit: macOS refuses one. A process limit that counts all of the user's processes | `MemoryMax`, `TasksMax` for the whole job |
| Time limit | None from launchd: the worker stops itself | `RuntimeMaxSec`, and the worker stops itself |
| Logged out | Does not run | Runs only with lingering on; setup says so on a server |

The agent is `works.constellation.scribe.work` in `~/Library/LaunchAgents`. The
units are `scribe-work.service` and `scribe-work.timer` in
`~/.config/systemd/user`. Both run this scribe by its full path as `work`, with
`--root` and the store's root, at every fifth minute. Neither runs because
it is loaded, with one case on Linux: a timer that missed a fifth minute while
its job was removed starts a worker at once when it is loaded again (below,
what systemd keeps). systemd's limits are `MemoryMax=2G`, `TasksMax=256` and
`RuntimeMaxSec=2100` with `Type=exec`; launchd's process limit is 2048.

A hung worker would block launchd's next starts, so the worker has its own
30-minute deadline. A watchdog thread stops the provider's process group first
and then ends the worker, since nothing else on macOS would stop that child. It
does both with one stop signal to the worker's own process, and to no group: the
kit's supervision holds the signal while it stops the provider, then lets it end
the worker. The signal reaches no parent and no shell, and the worker says why
in one line on stderr before it. A parent that started the worker with the stop
signal ignored takes this away: an ignored signal stays ignored in the worker
and in the kit. The call in flight then runs to its own 5-minute limit, `apply`
still refuses its answer when the switch changed, and the worker ends at its
next check. Step 4's timers must therefore start the worker with the signal at
its default. A
file lock keeps two workers apart (below) and records when the worker began;
`scribe status` flags one held longer than that. macOS therefore meets
[STD-03 §R22](../../standards/STD-03-concurrency-and-process-safety/STD-03.md)
only in part, which is recorded as [a
deviation](4_decisions.md#on-macos-the-timers-job-is-limited-from-outside-only-in-part-std-033-r22).

**One worker at a time, and after a crash.** A worker, started by the timer or
by hand, holds the kit's file lock on one permanent file per store, from start
to end and through every `apply`. The file is never deleted. The operating system releases it when the process ends for
any reason, so the next worker starts without guessing whether the old one is
dead. While the first is alive, asleep or hung, no second one can start, so
there is never an old worker to shut out. The lock is not passed on to the
provider's process. The 30-minute deadline counts wall-clock time, so a laptop
that slept past it stops its worker on waking, before another call or a write.

If a worker is killed outright on macOS, its last provider call may run on
without it. That is one call with no tools, and its answer has no way to reach
`apply`. It may still use quota or, for Codex, touch Scribe's sign-in folder.
This limit is accepted. On Linux systemd ends it with the job.

Tests with a fake clock cover an orderly timeout and waking past the deadline.
One test lets a real watchdog fire by time during a confined call: once the
provider is running in its working folder, the worker's deadline passes, and
the worker ends by the signal with its provider stopped.
One test kills a real worker during a call and shows that the next one starts,
runs the same window, and still counts the lost call.

**What the job is written from.** Setup records the full path of the
provider's launcher, such as `~/.local/bin/claude`, because a background job
has a shorter `PATH`. Each run resolves it again, since the program behind it
moves with every update. `scribe summary on` records it in the store as it
finds it on the `PATH` of the shell it is run from, with the home folder and
those of `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `ANTIGRAVITY_APP_DATA_DIR`,
`SSL_CERT_FILE`, `SSL_CERT_DIR` and `NODE_EXTRA_CA_CERTS` that the shell names,
and says each by name and path. The job is written from that record and this
scribe's own path, with `PATH=/usr/bin:/bin`, and from nothing else: no proxy,
no locale, no `SCRIBE_LOG`, no token and no variable that `[redact] env`
names. The service manager is never asked what it has. A worker started by
hand runs the recorded launcher too. A store whose summaries were turned on
before the record existed has none: its worker finds the provider on `PATH`
as before, and `scribe status` reports `timer_missing` until `scribe summary
on` is run again.

The timer's worker therefore has none of the variables that `[redact] env`
names, and a worker stores nothing while one of them is unset: it ends with
`redact_env_unset`. `scribe summary on` says so and names three ways, the
one without a price first: run `scribe summary run` from a shell that has the name;
give the name to the service manager, where every program of the user's
session can read it; or take the name out of `[redact] env`, and Scribe no
longer masks that value. `scribe status` names the same three.

**Installing and removing.** `scribe summary on` writes the switch, then
writes the job's files and has the service manager load them. `scribe
summary off` writes the switch, then removes the job when no provider's
summaries are on, then removes what a run left (§4). The service manager is
asked only after the switch's write is committed, so one that hangs or fails
holds no switch back, and a worker sees an off from then on.

- **A load that fails** leaves summaries on and none of the job's files that
  the command wrote, and the command exits 1 with `timer_not_loaded`, what
  the service manager said and the step: run `scribe summary on` again,
  which loads the timer, fix what the service manager said where it says the
  same again, and run `scribe summary run` by hand until then. `--json` carries the
  timer's state. A link that lies where one of the job's files belongs is
  refused before a byte is written. The answer names it, and it stays as it
  is with what it leads to: it is the user's, and it may lead to another
  store's job. On Linux, once systemd was asked to start the timer at every
  login, it is asked to take that back before the unit files are deleted, so
  that no link of systemd's own is left for a unit that is gone. Where that
  fails as well, the answer is the same; a link left then leads to no file
  and starts nothing.
- **No service manager that Scribe may use**: `scribe summary on` exits 0,
  says that no timer starts the worker and why, and that `scribe summary run` can be
  run by hand or from a scheduler of the user's own.
- **One job for an account.** The job's name is fixed. Where the job
  installed names another root whose store still exists, `summary on`
  leaves it, sets the switch and says that this store gets no timer.
  `summary off` and `scribe update` touch only a job that names their own
  root.
- **Lingering.** On Linux, `summary on` reads whether systemd keeps the
  account's lingering file, never asks `loginctl`, and says when the timer
  stops at logout.

**Who may ask the service manager.** A scribe that sits in a build folder asks
only the program that `SCRIBE_SERVICE_MANAGER` names by its full path. Without
one, `summary on` is refused and changes nothing. An installed scribe that
finds that variable set, or whose `HOME` is not its account's own home folder,
manages no job and says so. No test, and no build that a test runs, can
therefore reach the real `launchctl` or `systemctl`. None of this stops
`summary off`: the switch is set first. Where Scribe may not ask the service
manager, it still removes this store's own job files, says with
`timer_not_unloaded` that the job was not unloaded, and exits 0: the job that
is still loaded finds summaries off, does nothing, and ends at logout. Where
the unloading was asked for and failed, the files go all the same and the code
is the same, and the exit is 1.

**Whose job it is.** The installed job is this scribe's own when the program
it runs and the root it names lead to this scribe's file and this store's
folder, whatever they are called in the job's file, and everything else in the
file is, byte for byte, what this scribe writes from the record. macOS names a
running program as it was started, so a scribe found through a link writes the
link, and the same scribe started by its real path, as a hook or an init may
start it, takes that job as its own. A file that is written again keeps those
names: the link is what still leads to scribe once an update has moved the
file behind it. A name that leads to another file, or to nothing, or that is
not a full path, makes it another program's job.

**After an update.** `scribe update` runs the new binary's `scribe init` in
each project it converges. That init writes and loads the job again only when
the job installed for this store is not the new binary's own, as above, and
only while a provider's summaries are on.
It installs no job where there is none and never fails init: a load that
fails is one notice with its step, and `scribe status` then reports
`timer_missing`. With no project to initialize, the updater that replaced the
binary runs the new binary's hidden `scribe summary refresh`, which applies the
same rule and the same conditions. The old process writes no job then: on Linux
its own path names a deleted file, and its invocation is the old version's
(STD-03@3 §R26). A release named with `--version` that has no `summary refresh`
leaves the job as it is, and where this store has one, `update` says to run that
release's `scribe status`. At the version already installed, `update` applies the
rule itself. A previous `work` invocation is another job by that rule and is
written as `summary run` under the same label for this store. Older updaters may
leave the old job in place until another update or init. The hidden `work`
command continues to run the same worker in the meantime.

A worker may be in a run when the job is loaded again, by `scribe summary
on` run once more or by an update's init. On macOS launchd ends
the old job with the stop signal, the one the worker's watchdog sends itself,
so the provider's call is stopped first and the worker ends by the signal
(above). The call was counted, nothing of it is stored, a later worker
removes its working folder (§4), and the chat is taken again. On Linux the
worker in its run finishes, and the new unit holds from the next start. This
is why init never loads a job that is the same. `scribe summary on` loads
the job whenever it is run: it is the user's own word, the service manager is
never asked what it has, and on macOS a worker that is in a run then ends as
above.

**What a real service manager does.** The tests check the written files and
what a stand-in is asked. One run on hosted CI (`timer real load`), on each
platform, loads the job with the real launchd and systemd, from an installed
release build with the account's own home folder, a store made for the run
and a stand-in for the provider. It shows what follows. It fails when one of
the first three points does not hold, apart from what a point says is only
printed. The fourth, what systemd keeps, is printed as it is seen, and the run
does not fail on it.

- The files are accepted and the job is loaded. No worker runs before the
  next fifth minute; then the service manager starts one, with the home
  folder and the paths of the record, `PATH=/usr/bin:/bin`, and the stop
  signal at its default. What `plutil -lint` and `systemd-analyze verify`
  say of the files is only printed.
- **A load right after an unloading.** launchd answers an unloading before
  the old job is gone, and until then refuses a job of the same name: with
  `5: Input/output error`, as one real load on hosted macOS saw when
  `summary on` ran again during a call. So on macOS a job that launchd
  refuses is offered again every quarter second, for at most 25 seconds.
  launchd gives a job 20 seconds to end before it kills it, which the job's
  file leaves so; the wait covers those and the removal. Nothing tells this
  refusal from another, and the old job may have been unloaded by another
  command, as `scribe summary off` right before: so every refusal is
  offered again, whoever unloaded the job, and an unloading that launchd
  refuses does not end the load either. A load that launchd refuses for
  good therefore takes those 25 seconds once and then fails as above, with
  launchd's last answer and that it was asked for that long. A `launchctl`
  that cannot run or does not answer is not asked again. systemd takes a
  changed unit in one request and needs no wait.
- **A load during a call.** On macOS launchd ends the worker, within a second in
  what was seen (the script allows 15), and no process of its provider is left.
  The call stays counted, no end is kept, and the working folder stays on record
  until a later worker or `scribe summary off` removes it. On Linux the worker
  and its provider go on through the load, with the same call and the same
  working folder. That no end is kept, and that the folder on Linux is the same
  one, is only printed. On both the load succeeds and the job is loaded
  afterwards, for `summary on` and for an init that finds another version's
  job. That is what one run saw, four loads on each platform. A later run on
  macOS lost the timer at such a load, before the wait above was built. The real
  load now repeats the load during a call ten times on macOS and three times on
  Linux, and then turns summaries off and at once on again during a call. It
  does not show that such a load cannot fail, and a load that fails is reported
  as above.
- **Off during a call.** The worker and its provider end at once, the job is
  unloaded, its files and the working folder's record are gone, and the exit
  is 0.
- **What systemd keeps.** After `scribe summary off`, systemd keeps one
  file of its own, `~/.local/share/systemd/timers/stamp-scribe-work.timer`.
  It is empty; its date is the time the timer last ran out. Scribe leaves it
  and asks the service manager nothing about it. When a fifth minute has
  passed with the job removed, the next `scribe summary on` starts a
  worker at once, as `Persistent=true` does after a time the machine was
  off. With no fifth minute missed, or with no such file, the first worker
  starts at the next fifth minute. launchd keeps nothing of the kind.

## 3. One run

1. `prepare` returns the next window, already redacted, and a sealed basis.
2. The worker starts the provider that wrote the chat, confined (§4), with the
   request on stdin. The model gets no tools.
3. The answer comes back on stdout, with a size cap.
4. `apply` checks it and refuses if the chat's record changed meanwhile. A
   refused answer gets one correction, then the chat backs off.

The program and flags are fixed in code; no shell is involved. Claude runs with
`--print --safe-mode --tools "" --no-session-persistence`, and with
`--output-format json --json-schema` and the schema of the answer, so the answer
comes back as one record. The instructions are fixed text in the program; the
window follows them as data.
Codex runs `exec --ephemeral --ignore-user-config --ignore-rules` in its
read-only mode with an output schema.

| Fixed | Value |
|---|---|
| Claude Code model | `claude-haiku-5-5` at `xhigh` effort, as today |
| Codex model | `gpt-6-luna` at `xhigh` effort, as today |
| One call | 5 minutes |
| One worker | 10 windows, starting none after 12 minutes; a window makes at most two calls; stopped at 30 |

The one setting is the **daily limit: 200 calls** by default, `[summaries]
daily_limit` in `config.toml`. A value that is not a whole number of at least 1
is refused when the config is read, as any bad value there is. Every text that
names the limit shows the one in force: the notice of `scribe summary on`,
`scribe status`, and the worker's end at the limit. The help of `scribe summary run`
names the default and the key. A worker reads the limit when it is about to
count a call, so a config that is refused ends a worker that has a window to
summarise as any failed step does, with the end on record, and leaves a worker
whose summaries are off to say so. `scribe status` and the brief read the limit
once the worker's switch was set, and a refused config stops neither: no limit
is in force then, so none is shown, and with summaries on the config is the
problem they name (`config_invalid`), with its line and the step. `scribe
summary off` reads no config. Once the config is readable again, a recorded
`config_invalid` worker end stops being a problem immediately; status does not
wait for another worker run. A window takes one
or two calls: the summary, then a correction or a shorter header when `apply`
asks for one. The owner's store averages
roughly 36 windows a day; a large catch-up continues the next day. A call is counted before it is sent, so a crash cannot hide
one. At the limit
a worker ends with `daily_limit`, `scribe status` says so, and a later worker
goes on after midnight UTC.

Supervision is `cw-supervise`: its own process group, a time limit, a stop
signal then a kill, and a sweep. Scribe supervises no process itself: the one
signal it sends is its watchdog's, to its own process (§2).

**`scribe summary run`** is one worker. It prints what it did: the windows it wrote
and those that failed, the calls it counted and the day's count, the chats
still waiting, what its hourly reading of typed messages came to (§2), and a
code when it ended before it ran out of work. It exits 0 whatever it found, as
the check does, so a timer does not report a worker that stopped for a reason
it names. One end is not such an exit: a worker that its own stop signal ends
(§2), because the switch changed or the 30 minutes passed while a call was
waiting, says why in one line on stderr, prints no report and ends by the
signal, which a shell shows as status 143. No code means that a selection found
nothing more to take. Selections repeat while one moves a chat, and take every
due chat that is not backing off. Of the chats that are on and not marked due,
one selection reads the end of only 64, in turn: where none of those has new
text the worker ends, and new text in another is found by a later run. A due
chat with no transcript, or none with a message yet, is not one that can be
summarised: the pass makes it wait ([pass](../0-scribe/2_design.md#53-a-pass)),
the worker goes on to the chats behind it, and it is counted among the chats
still waiting. That holds for a chat that has ended as well: it stays due and
waits, and is final only once its transcript was read. An ended chat that a pass
still finds unread seven days or more after the first pass that did stops
waiting: its switch is settled with nothing written, no record is changed or
marked complete, and `scribe status` says for seven days how many chats ended
this way, on a line that is no problem and no step. That time does not run while
the provider's transcripts as a whole cannot be found. A later hook in the chat
makes it due as any other.

| Code | The worker ended because |
|---|---|
| `window_limit` | it had started 10 windows |
| `start_limit` | 12 minutes had passed, and work was left |
| `step_limit` | it had taken 64 steps, each a chat settled, made to wait, given a window, or the end of a five-chat selection before a new one was made, and had not seen the end of its work |
| `worker_deadline` | 30 minutes had passed; no further call is made and no summary or failure is stored; the worker still keeps its end, and a refused sign-in that a call in flight returns |
| `daily_limit` | the day's calls are used up |
| `summaries_changed` | the switch changed since it began; turned off before the first `prepare`, or between an `apply` and the next `prepare`, the worker ends as done with no code |
| `signin_expired` | the provider refused the sign-in, or is paused because it refused it before (§4) |
| `provider_failing` | the provider ended two calls in a row without an answer; the first chat backed off, the second did not |
| a code of the check (§7) | the sign-in, the sandbox or the provider's program is not in order |

**The last end.** A worker that found summaries on keeps how it ended: its
code, or none, the time since when workers have ended so, and the switch's
counter. An end with an error keeps the error's code. A worker whose end is
the one already kept writes nothing, so the timer's idle workers write once
and not 288 times a day. A worker that its own signal ends keeps none: the
end before it stays, and the next worker keeps its own. `scribe status` shows
the kept end (§7), and takes one from before summaries were last turned on as
none.

A window whose call fails backs off as under Orbit, with the codes the pass
already records (`model_timeout`, `model_malformed`, `model_failed`), and the
worker goes on to the next. A cause that every window would meet ends the
worker instead, and no chat backs off for it: a refused sign-in, a missing
sandbox, a switch that changed. A provider that ends a call without an
answer may be busy, out of its plan or refusing a flag, and a worker cannot
tell that from a failure of the one window. The first such call backs its
chat off under `model_failed`. The second in a row ends the worker with
`provider_failing`, and its chat does not back off. A call the provider
answers starts the count again, whatever becomes of the answer; a call
stopped at its time or size limit is its chat's own and changes nothing in
the count. So an outage costs a worker two calls and one chat's back-off, not
ten of each. Nothing the provider wrote is printed or
stored by a worker; only the check shows it. A problem found before the
provider starts uses up none of the day's count: a missing sign-in, and also
a working folder that cannot be made or that the confinement refuses (§4),
such as a `TMPDIR` inside the home folder. The worker sets a run up once
without starting it before it counts the call. `windows` counts the windows a
call was made for. With summaries not on it says so, and makes no call and no
summary. It takes the lock first, which creates the root and the lock file where
there are none, and removes the folder a stopped worker left (§4). With another
worker running it says so and does nothing. It tells never set from off, as
`scribe summary on` does when the answer is no: where the switch was never set,
Orbit's plugin may still be summarising, and saying "off" there would tell the
user that nobody is.

## 4. Confinement and sign-in

Each run goes through `cw-sandbox` 0.2.0: Seatbelt on macOS, Bubblewrap on
Linux. It can read the provider's program and system libraries, and use one
private empty working folder and the network. The rest of the home folder,
Scribe's store and the transcripts are hidden: a run can neither read nor
list a path there, nor learn its size, owner and times. On macOS a run that
already knows a path's exact name can still tell whether it exists; on Linux
the path is not in its view. The environment is empty except for the list in
the table below.
The network is all or nothing: the sandbox cannot allow only the provider.
On macOS "the network" is outbound connections to an address. A run binds and
accepts nothing, and reaches no Unix socket by its path, such as an ssh agent's
or Docker's in the home folder, except the system resolver's
(`/private/var/run/mDNSResponder`), through which a name is looked up. On Linux
a socket file outside the run's folder is not in its view at all.

Three things of the machine itself stay reachable, and the worker does not
claim otherwise. A run can connect to the machine's own loopback addresses on
both systems, so to any local service that listens there. On Linux it shares
the network namespace, so it can also connect to an abstract Unix socket, one
that has a name and no file. Closing either needs a filter of connections by
destination, which neither sandbox offers. And on macOS a run can look at a
path outside the hidden trees, which is to learn its size, owner and times,
though it can neither read nor list it: the profile's start allows that for
every path, and the worker closes it for what it hides. The one folder it can
list there is `/` itself, whose names the start also allows, and it can ask
the directory service who an account is. Where the provider
is installed under the home folder, the run can also look at the folders on
the way to it, the home folder among them, and still not list them. On Linux
the folders on the way to the program and to the working folder are in the
run's view as folders made for the bind: a run can list each, and finds in it
the next name on the way and nothing else.

**What a run can read,** besides its working folder, is this and no more. On
macOS: `/usr`, `/bin`, `/sbin`, `/System`, `/Library/Apple`, `/private/etc`,
`/private/var/db/dyld` and `/private/var/db/timezone`; the devices
`/dev/null`, `/dev/urandom` and `/dev/random`; and the provider's program,
with its application bundle where it is inside one. `/dev/null` it can also
write to, the one thing outside its folder that it can. On Linux: `/usr`,
`/bin`, `/sbin`, `/lib`, `/lib32` and `/lib64`; the files `/etc/resolv.conf`,
`/etc/hosts`, `/etc/nsswitch.conf`, `/etc/passwd`, `/etc/group`,
`/etc/localtime` and `/etc/ld.so.cache`; the certificate stores `/etc/ssl`,
`/etc/ca-certificates` and `/etc/pki` where they exist; `/proc` and `/dev` as
Bubblewrap makes them for the run; and the provider's program. So a run can read
the machine's account names and its hosts file on both systems.

The confinement starts from nothing and adds an allow-list. On Linux that is
an empty Bubblewrap root, with no deny rule to get wrong. On macOS it is a
deny-by-default Seatbelt profile, the allows, and after them one group of
denies: the crate's read boundary around the hidden trees. It closes each to
every read, a look included, and opens again only what the run may read where
that lies inside one. It is the last thing in the profile, and each of its
clauses names the operations it decides, so the answer is the same on
macOS 27, where a clause that names an operation wins over a general one, and
before, where the last clause wins. The provider's program is named by its
real path, behind every link, and is readable with its application bundle and
no more of the folder it sits in. The working folder is created for the run,
outside the home folder and the store, for its owner alone whatever the umask
is, and removed after it. A worker that is stopped or killed may end before it
removes its own, so each folder is on record under the store's root while it
exists. A later worker removes a recorded folder once it is older than the 30-minute
limit, and only when what lies at its path is still the folder that was made.
`scribe summary off` that leaves no provider's summaries on waits a few
seconds for a worker that is ending and removes the recorded folders itself,
whatever their age, because no later worker would. Where it cannot, it turns
summaries off all the same and says that a folder is left.

`cw-sandbox` writes each allow as the caller gives it, so the worker checks
four things itself before it writes one, and starts nothing when a check
fails. The home folder must be known: with `HOME` unset, empty or relative
the worker does not guess what to hide, and says to set it. The program and
the working folder must be physical paths. Nothing that is hidden may lie
under a tree the run can read: a store kept under `/usr`, or inside the
provider's application bundle, is refused. And the working folder may not
lie inside the home folder, the store or a transcripts folder; setting
`TMPDIR` elsewhere fixes that. Every path in a Seatbelt rule
goes through the crate's own escaping. The only denies are the boundary's, and
no allow follows them but the boundary's own. On Linux the working folder is
the last bind and the only writable one.

| A run's variable | Value |
|---|---|
| `CLAUDE_CODE_OAUTH_TOKEN` | Scribe's own sign-in |
| `HOME`, `TMPDIR`, `CLAUDE_CODE_TMPDIR` | The working folder. Without the last, Claude Code makes its own folder under `/tmp`, which a run cannot write |
| `PATH` | `/usr/bin:/bin:/usr/sbin:/sbin` |
| `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` | `1`: Claude Code sends the request and nothing else, no telemetry, error report or update check |
| `SCRIBE_WORKER_RUN` | `1` (§5) |
| `LANG`, `LC_ALL`, `LC_CTYPE` | The caller's, when set |
| `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY`, `NO_PROXY`, each also in lower case | The caller's, when set |
| `SSL_CERT_FILE`, `SSL_CERT_DIR`, `NODE_EXTRA_CA_CERTS` | The caller's, when set |

Those 14 names are all that is passed on. Nothing else of the caller's
environment reaches a run: not an API key, not the user's own sign-in, not an
agent socket. A certificate variable passes on a name and opens nothing: a
file or folder it names outside what a run can read is still out of the run's
reach, so a trust store kept there does not reach the provider.

On macOS the keychain is out of reach as well: a run can neither ask the
keychain service nor read a keychain file. Claude Code falls back on the
user's keychain sign-in when its token does not work, and a run must never
use that one.

**Scribe gets its own sign-in; it does not share the user's.** The user's own
sign-in renews itself, sometimes during a run. Sharing it would mean letting a
confined run write to it, which on macOS means the keychain folder that holds
all their saved passwords. A failed or simultaneous renewal could also sign the
user out of their own chats.

| | Claude Code | Codex |
|---|---|---|
| What the user does | Runs `claude setup-token`, then pastes the token once at a hidden prompt | Signs in once in the browser, started by Scribe |
| How long it lasts | One year | Until it is revoked; Codex is documented to renew it |
| Where it is kept | One private file in Scribe's folder | Scribe's own Codex folder, set by `CODEX_HOME` |
| What a run may do with it | Receives it as one variable; nothing is writable | Reads and writes that folder only |
| Who can read it | The user's own programs, as with any private file | The same |
| Renewing | The brief says so 30 days before it ends | Nothing to do, once proven (below) |
| Removing | `scribe summary off --forget-sign-in` deletes Scribe's copy | The same, after `codex logout` for that folder |

Deleting Scribe's copy of the Claude token does not cancel the token. The
documentation we read gives a token a year and does not say how to cancel one
early; setup says that.
Setup is `scribe summary on` at a terminal, and its prompt carries the
sentence; `--forget-sign-in` says it as well.
The token needs a paid Claude plan. An API key is not supported at first, and
setup says so instead of failing later. A line beginning with `sk-ant-api`
or `sk-ant-admin`, in the file or at the prompt, is refused under
`signin_api_key`. No call is made with it. The worker ends with the code, the
check and `scribe status` name it with its step, and nothing of the line is
printed or stored.

**The prompt.** `scribe summary on` asks for the token after the yes, where
the store has no sign-in: no file, or a file that gives none by what it holds
(empty, an API key, a line that is no token). Everything that can refuse the
command by reading is checked first, the provider, the configuration and the
timer's plan, so nobody pastes a token into a command that then refuses. It
asks for nothing where a usable sign-in exists, and that file is not touched.
It asks for nothing where the place holds something that is not the user's own
private file, a link or a file open to others: that stays as it is, the switch
is set, and a notice gives the sign-in's code and the step. Without a terminal
nothing is asked and stdin is not read. `--yes` answers the notice about what
is sent and nothing else; the answer then names `signin_missing` and the step
by hand, which stays valid: save the token in the file, mode 600, in a folder
of mode 700.

The prompt names `claude setup-token`, says that what is pasted is not shown,
that the token is valid for a year with no documented way to cancel it early,
that it needs a paid Claude plan, that an API key is not accepted, where the
token is saved or which file it replaces, and that Ctrl-C stops there and
changes nothing. The terminal's echo is off for that one line. So are the keys
that stop a program, Ctrl-Z and, where the system has it, Ctrl-Y: a stopped
program would leave the terminal without its echo. The echo is on again when
the line is read, at the end of input, and when an interrupt, a hang-up or a
request to end stops the command, which then ends by that signal as it would
have without the prompt. The echo is back before the prompt lets go of those
signals, so one that arrives as the prompt ends finds it on. Two things cannot
be restored: a kill that no program can catch, and a stop sent from outside
(SIGTSTP, SIGSTOP). `stty echo` brings the echo back after either. The prompt
ends whatever signals were ignored when it began, and a signal the command
ignores does not hold up the line being read.

One line is read, and nothing is asked twice. The end of input is an error and
never an empty token. After the line Scribe waits a fifth of a second with the
echo still off: a token copied from a wrapped line arrives as two lines, and
its first half can have a token's form. Anything more than one line is refused
whole under `signin_malformed`, and what is left of it is discarded before the
echo returns, so it reaches neither the terminal nor the shell. Spaces around
the paste are dropped. What is left goes through the classifier the file's
reader uses, so what the prompt saves is what the reader accepts, and a
refusal carries the reader's code:
`signin_empty`, `signin_malformed`, `signin_api_key`. A refused paste saves
nothing and leaves the switch where it stood.

**The save.** The token is saved before the switch is set. Scribe writes a new
private file in the sign-in folder and renames it into place, so the file is
whole or absent, then reads it back through the reader. The place is checked
again at that moment and no link is followed: a link at the file or at the
folder, a folder open to others, a file with a second name, or something that
is no file is refused with the reader's code for it, and nothing is written. A
write that fails is `signin_not_saved`, and what was there stays whole. An
existing file is replaced in one case only: it gives no sign-in by what it
holds. The save looks at that once more, right before it writes: a usable
sign-in that appeared while the prompt waited stays, the pasted token is not
saved, and the command ends with `signin_not_saved`. To replace a token, run
`scribe summary off --forget-sign-in`, then `scribe summary on`; the step
of `signin_expired` names the two. A switch or a timer that fails after the
save leaves the token saved, and the output says so. A switch that fails so has
no audit line of its own for the save: the line is the failed `summary on`
with its code. A saved sign-in is a change: it is audited with the provider's
name, as its removal is, also where the switch was on already.

A command killed during the save can leave its temporary file, with the token,
in the private folder. The next save and `--forget-sign-in` remove such files:
only the user's own regular files whose name has the exact form the write
gives them, never through a link. Two commands that save at the same moment,
or one that saves and one that forgets, leave one whole file or none, never a
mix, and no token under another name: a save whose temporary file was removed
under it fails with `signin_not_saved`.

`scribe summary off --forget-sign-in` sets the switch off first and then
deletes Scribe's own sign-in file and what an interrupted save left of one,
and nothing else: the folder stays, with whatever else lies in it. It succeeds
where there is no file, and says so. What a save left is never passed over:
where it cannot be removed, as in a folder or with a mode open to others, the
command names it and exits 1 with `signin_not_removed`. A
link at the file's place or at the folder's is neither followed nor removed:
the command says what it found and the step, and exits 1 with
`signin_not_removed` after it said that summaries are off. If the service
manager also failed to unload the timer, the command reports both reasons
and both steps. The final error is `timer_not_unloaded` and the exit is 1.
The JSON keeps each failure under its own `timer` or `sign_in` field.
When Scribe keeps no sign-in for a provider, the notice says so.

The token is never an argument, and never appears in output, logs, audit lines,
exports or the brief. Scribe's redactor knows its value and masks it anywhere.
Everything that saves text masks it so: the worker, the hooks that save a typed
message, the pass of Orbit's plugin, in the request it prepares and in the
record it writes, and every command that adds or changes a record by hand.
Each reads the file once, through the one reader described next, and keeps the
value for that command alone. Where there is no file, nothing is read. A file
that gives no sign-in neither stops nor delays any of them: they save with the
masks they have, and `scribe status` names the file, its code and the step.

The Claude Code file is `<root>/sign-in/claude-code`: one line, mode 600, in a
folder of mode 700, both the user's own. Scribe reads it only then. A link,
another user's file, one open to a group or others, or a file with a second
hard link is refused unread, with a code and the step that fixes it. An export never includes the folder.

**When a sign-in stops working,** that provider pauses at the first failure,
without retries. The brief shows `signin_expired` and the step that fixes it.
The other provider and typed messages carry on.

The design left open what ends the pause. This rule was settled while
building [ORB-41070].

The pause belongs to the sign-in file that was refused. At a refusal the
worker records the provider, the time, and which file it was: its device and
inode numbers and its change and modification times, as they were when the
worker began, before anything read the token. The provider is paused while
that row exists, its summaries are on, and the file at the path is still that
file. Finding that it is still that file is the store's identity check
(`Store::claude_sign_in_file`): it checks the sign-in folder and the file
without opening the file, and gives no identity when either fails those
checks or is missing. No later worker starts a window for it, and none
counts a call.

Two things end the pause, and nothing else does: no clock and no retry.
Making the path unusable is not a third way to end it. While the sign-in
folder gives no identity — open to a group or others, or a link in its
place — the pause is not found, even though the file underneath is
unchanged: the brief and `scribe status` do not show it, and a worker does
not stop for it. The row is still there, because reads remove nothing: it
is removed by the next worker that comes to start a window for the
provider, or by `scribe summary on` (below). Until one of those,
putting the folder right again with the same file shows the pause again.
That worker instead ends under the sign-in's own code (§7) —
`signin_permissions` for a folder open to others, `signin_link` for a
link in the folder's place — and counts no call, as it does for any
sign-in that gives none.

1. **Replacing or rewriting the file.** That is the step the refused sign-in
   already names: run `scribe summary off --forget-sign-in`, then
   `scribe summary on` at a terminal, which asks for a new token of
   `claude setup-token`; or replace the file by hand. A file that is missing,
   empty, malformed or holds an API key needs only `scribe summary on`, which
   asks for the token and saves it. The brief and `scribe status` find a
   pause by comparing the row with the identity check above, so they still
   only read, and they stop showing it as soon as the file is another one.
   The next worker removes the row and calls.
2. **`scribe summary on`,** run while summaries are on or after an off. A
   refusal can be the provider's mistake: `scribe status --check` then finds
   every part in order while the worker stays paused, and without this the
   user would have to replace a good token. It is the user's own word to try
   again, so it is no retry of Scribe's. It asks as it always does, or needs
   `--yes`, and does nothing else that it did not do before.

Either way a sign-in that is still refused costs one call, and the pause is
back.

- Nothing of the token is kept: no hash, no part of it and not the file's
  size, which is the token's length. Where and when a file was written says
  nothing about what it holds.
- Anything that changes the file ends the pause, a `touch` or a `chmod` as
  well. That costs one refused call, and the pause is back.
- `scribe summary off` stops every run and leaves the row as it is. Only
  turning summaries on ends a pause by command.
- The file's identity is taken before the token is read. A file that replaced
  it while a call was out is therefore never the one paused: the row names the
  old file, and the next worker calls with the new one.
- With summaries off or never set there is no warning and no call.
- A file that is missing or unusable, and a sign-in folder that is
  unusable, are not a pause while the path gives no identity (above). Each
  has its own code (§7), and no call is made with it either.
- `scribe status --check` opens no database, so it neither sees a pause nor
  ends one. It stays the one call the user asks for.
- The pause is checked when a window is about to start, so a worker's steps
  that need no call go on during it.

**What is proven, and when the rest is.** Scribe ran its own model calls before
Orbit did, so part of this was tried then. These runs show that the providers
answer this way. Only the Claude Code calls of 2026-12-23 went through
`cw-sandbox` and the worker's own confinement; step 5 tests Codex there.

| Run | Evidence | Still to prove |
|---|---|---|
| Claude Code on macOS, token only | Answered on 2026-11-03 from a cleared environment, with the home folder visible ([ORB-21778], `bf2a98db`). Answered once on 2026-12-22 with the whole home folder hidden by hand-written Seatbelt rules (the author's run, recorded on [ORB-40393]). On 2026-12-23 the real program was started twice under the worker's own Seatbelt rules with no token, the network denied and the keychain out of reach: it reached its sign-in check and said it was not signed in, so it does not fall back on the user's keychain there ([ORB-40709]). The same day `scribe status --check` made two calls through `cw-sandbox` 0.1.0 with the home folder hidden and an invented sentence: the provider refused an invented token, and answered in the form asked for with Scribe's own sign-in ([ORB-40709]) | A whole run with the real provider, from preparing a chat to the stored summary, and an answer through `cw-sandbox` 0.2.0. [ORB-40709] records neither |
| Claude Code on Linux, token only | Orbit runs it there under Bubblewrap with the token passed in, but with the home folder visible. On 2026-12-23 `scribe status --check` made the same two calls as on macOS, through `cw-sandbox` 0.1.0 and Bubblewrap with the home folder hidden, with the same two results ([ORB-40709]) | The same as on macOS, on Linux itself |
| Codex on macOS, confined | A real model answered on 2026-11-12 inside Orbit's sandbox ([ORB-24197]). It read the user's own sign-in, which could not be written | An answer with a sign-in in Scribe's own folder, together with its renewal, in step 5 |
| Codex on Linux, confined | None | The same as on macOS, on Linux itself, in step 5 |

If the Linux run fails, the worker does not ship there and this section changes.

**Codex ships on a platform only when its own sign-in and its renewal are proven
on that platform.** macOS and Linux each need their own proof. The first part is
one confined answer with only Scribe's folder. The renewal needs evidence of
three things: Codex issued a renewed sign-in during a confined run, saved it in
Scribe's folder, and a later run used it. A later answer or a changed file date
shows neither. On Linux, Bubblewrap kills a stopped run at once, so the proof
there also stops a run and shows that the sign-in still works afterwards. Finding a non-secret sign the provider supports is the
first part of step 5. If there is none, we examine a sign-in that does not
renew, such as an access token or an API key, and the choice returns to the
owner. Until then a user with only Codex has saved messages but no summaries.

**No sandbox, no runs.** If the machine cannot confine, there are no summaries.
Typed messages are still saved, and `scribe status` gives the reason.

## 5. Scribe's own runs stay out of its records

Three independent guards, because one missed flag would make Scribe summarise
itself:

1. The provider flags above turn off hooks, plugins and saved sessions.
2. Every run carries the marker variable `SCRIBE_WORKER_RUN`, and every Scribe
   hook exits at once when it sees it: before it reads its input, and without
   output or an audit line.
3. The sandbox hides the store and the transcripts, so a hook that ran anyway
   could write nothing.

## 6. What the user is told

`scribe init` does its own work and prints its report. Then it prints this and
waits for an answer:

> Scribe can summarise the chats you record with /scribe on. It sends their
> text to Anthropic with a sign-in you create for Scribe, using a small model,
> up to 200 times a day. It counts toward your plan. Once a week it also sends
> your profile, saved preferences and recent summaries, with some of your
> messages. A timer that Scribe installs for your account starts `scribe summary run`
> every five minutes. Turn it off any time with `scribe summary off`.
> Summarise recorded chats? [y/N]

The names follow the provider, and the number of calls is the daily limit in
force (§3). Only `y` or `yes` turns summaries on. A script passes
`--summaries` or gets none. A user with only Codex is told that summaries are
not available yet, until step 5 of the plan. Saving typed messages sends
nothing anywhere and needs no answer.

*Once.* Init asks once for each provider of a store. Enter, any other word and
the end of input are answers that are not a yes: the switch stays as it was,
the store keeps that init asked, and later inits name `scribe summary on`
and ask nothing. Ctrl-C is no answer: init's own work is done and on record by
then, and the next init asks. `--summaries` says yes whatever was answered
before. Init also asks nothing where the switch was set before or where the
store holds summaries already (§9).

*After a yes* the switch is set as `scribe summary on` sets it: the timer is
installed, and a missing sign-in is asked for at the hidden prompt (§4). A
timer that cannot be loaded is init's error, after its report.

*Without a person to ask,* with no terminal or with `--json`, init asks
nothing, neither this nor the token, and says how summaries are turned on.
With `--json` there is one report at the end, and it says what init did about
summaries. `scribe update` starts init that way in every project, so an update
asks nobody. Everything that would refuse `scribe summary on` refuses
`--summaries` before anything is installed, also for a provider that has no
run of Scribe's own. Without the flag it is no reason for init to fail.

**`scribe summary on`** asks the same question outside `scribe init`. On a
terminal it prints the notice and waits, and only `y` or `yes` turns summaries
on. With no terminal to ask on it changes nothing and exits 2, naming `--yes`:
the flag by which a caller states that the user has read the notice and agreed.
An agent passes it only when the user's own turn says to turn summaries on.
Its notice is the one above, from one place in the code. After a yes it says
where the timer stands and what it recorded for it (§2). `scribe summary
off` asks nothing; with `--forget-sign-in` it also deletes Scribe's copy of
the sign-in (§4). Both take
`--provider`; `on` refuses a provider that has no run of Scribe's own yet.

Where the store holds a summary of one of the provider's chats, `scribe
summary on` adds, before the question and again among its notices, so also
with `--yes`:

> Summaries that Orbit's plugin wrote earlier are sent on with their chat. If
> the plugin was ever set to another provider's crew for these chats, they may
> hold words of other providers' chats.

On a store without such a summary it says nothing of this. The store does not
say who wrote a summary, so the sentence also appears where only Scribe's own
worker wrote them; the reason for it is below.

A chat goes only to the provider that wrote it. Beside the chat's own window, a
request reuses what other chats left in the store, and the worker takes each of
these only from chats of its own provider: the topics and terms offered for
reuse, the entries and candidates listed to be left out (settled candidates
among them), the open `now` items, and the title and summary of a linked chat. A
`now` item that a chat of another provider also stated is left out whole. This
goes by the chat a text is recorded under. A record that Orbit's plugin wrote
earlier may hold words of another provider's chat, taken from a linked chat or a
reused topic. As the plugin is shipped, that sends nothing new: in every release
it has summarised a Claude Code chat with a Claude crew, so Anthropic had those
words then. It is different where the plugin was set to another provider's crew
for Claude Code chats: `session_distill_crew`, `session_distill_crews` or
`session_header_crew`, which count while `session_provider_only` is off, and
always counted before 0.7.0. A record written so can hold words Anthropic has
not had, and the worker sends it on. The store does not say which crew wrote a
record, so the worker cannot leave out only those. All but the linked chat is
the binding Orbit's plugin has under `session_provider_only`
([decision](../0-scribe/4_decisions.md#session-windows-stay-with-their-transcripts-provider));
the worker always has it, whatever the plugin is set to, and it alone also
leaves out the linked chat.

**The weekly profile** is one run over the whole store. It sends the current
profile, approved preferences, open and passed `now` items, milestones, the
titles and summaries of up to 40 chats, and some of the user's typed messages
from three of them. A provider's worker makes it after its windows, with one
call and one more for an answer that was refused, through the same `prepare`
and `apply` as the plugin's routine, audited as `memory refresh`.

*Whose words.* The run goes by every provider that a text the request can hold
came from: the provider kept with each recorded chat, active or not, and with
each preference the user backs. A preference that an agent recorded with
`scribe entry add` and a quote is kept with the provider whose transcript the
quote was found in. It counts for that provider, whether or not the chat was
ever recorded or switched, and no `entry update` changes it: taking off or
replacing the chat it names, or forgetting that chat, leaves it as it was. A
chat need not be recorded for its words to be in a preference, so a store with
only Claude Code chats on record can still hold words said to Codex. A
preference stored as `cli`, which `entry add` writes without a quote and wrote
for every entry before it kept the provider of a quote, counts for the
provider of each chat it names, by that chat's switch. From a chat that Scribe
holds no switch for, it counts as one that is not the worker's. Forgetting a
chat leaves such a preference in place without the chat's name, and it then
counts the same. The profile is rebuilt from the one before it and may hold
what an earlier request held, so what was forgotten since a profile has been
there counts too: a preference for the provider it counted for before, since
forgetting erases its words and keeps its provider and the chats it names, and
a chat as one that is not the worker's, since it no longer says which provider
it came from. A chat that was forgotten before the first profile was written
is in no request and counts for nothing: its record, messages and memory are
gone. A `cli` preference that names no chat was typed at the command line: it
came from no provider and counts for none. One that quotes the user and names
no chat is different: the quote is of a chat whose name `scribe entry update
--remove-related` took off, and it counts as one that is not the worker's. So
does one that names no chat and was forgotten since a profile has been there:
forgetting erased the quote. So does a line that an old store kept of the
profile it wrote then, which a request carries only while no profile has been
written here. When the texts come from more than one provider, or from one
that is not the worker's, the run pauses until the user has chosen. That can
happen long after setup, so the brief says `profile_paused` and names `scribe
summary profile`, which asks, with none as the default:

> Your profile is written from all your recorded chats. Whoever writes it sees
> your current profile, saved preferences, and summaries and some messages from
> chats you had with the other company. Who should write it?
> [claude/codex/none]

With none, chats are still summarised and the profile stays as it is. The run
never falls back to the other provider. An answer that is none of the three
words changes nothing and exits 2. With no terminal to ask on the command
changes nothing and exits 2, naming `--writer`, which takes `claude-code`,
`codex` or `none` (and `claude`, as the question says it) and is the flag by
which a caller states that the user has chosen. `--provider` has no meaning
for this command and does not choose the writer. `codex` is recorded although
Codex has no run of Scribe's own yet: the answer says at once that nothing
writes the profile until it has one, and the profile stays as it is. The same
is said of a provider whose summaries are not on. The choice is one row of the
store with a counter, and it is audited as `summaries profile` with the
writer's name. `summaries profile` is the stable command identifier stored
in audit records, distinct from the `scribe summary profile` CLI spelling.

*One read.* Whose words the store holds, the user's choice, the provider's
switch and the request itself are read inside one write of the store, so a
chat of another provider that is recorded while a request is prepared either
is in neither or pauses the run. The same is read again inside the write that
stores the answer: an answer is stored only while the provider's summaries
are on with the same counter, the choice has the same counter, and the rule
above still lets this provider write. Otherwise nothing is written and the
worker ends with `summaries_changed`. A run that failed, or that found nothing
new, keeps its end in a write that reads the switch and the choice again, and
after a change keeps nothing, not even the failure. The choice and the switch
are also read again before each call, the correction's call too, last in the
write that counts the call against the day, so a `none` or an off between
`prepare` and the call sends nothing and counts nothing.

*Once a week.* A run is due when neither a worker's finished run nor the
newest revision of the profile is younger than seven days, whoever wrote that
revision: a profile written yesterday by the plugin's routine or by hand is
not followed by another today. A run that finds nothing new to send counts as
finished. On a store that has no profile yet, or an old one, the first worker
after summaries were turned on makes the run.

*Behind and failing.* The profile's call comes after the worker's windows,
also where the worker stopped at its ten windows, and counts toward the same
daily limit. A worker that used up the day, that ended for any other reason,
or that is past the time by which a call may start makes no profile call. A
day used up by chats therefore makes none, and that lasts as long as the
backlog does: the profile waits for it. A run that fails, by a
call the provider ended or an answer that was refused twice, is kept with its
code and time and tried again a day later, once a day. `scribe status` shows
who writes the profile, when a worker's run last finished, and the code and
time of the last run that failed since. None of this is in the brief.

## 7. Failures are visible

One health check, which only reads, asks: is work overdue, did the last runs
fail, is a worker stuck, and is the timer installed and pointing at this
program? It does not depend on the worker, so it notices one that never starts.

- **The brief** shows one line when a chat has waited more than two hours of the
  user's activity, or one waiting chat's passes failed three times in a row. It
  names the cause and the command that fixes it. Built so far: the two pauses,
  of the sign-in and of the profile, name their fix. Another line gives the
  cause's code, or for `no_pass_ran` says that chats wait, and ends by naming
  `scribe status`, which gives the cause and the fix.
- **`scribe status`** shows hooks, sign-in, sandbox, timer, last success,
  waiting chats, calls used today and the next step. It starts nothing. For
  the worker it shows where the switch stands and since when, the timer's
  job, a worker that is running, the last end with its code and time, and
  the day's calls against the limit. One word sums it up: `working`, `off`,
  `on` where nothing has been summarised yet, `never_ran`, `paused`, `stuck`,
  `no_timer`, `failing` or `stopped`. With summaries off it says `off`,
  whatever worked before.
- **`scribe status --check`** makes one small confined run instead, when
  asked. It sends one invented sentence and reports four parts in order: the
  sign-in, the sandbox, the provider's program and the answer. Each is in
  order or has a code, what was found and, where Scribe knows one, the step
  that fixes it. No run is
  made unless the first three are in order (`not_run`). The sandbox part
  holds everything that keeps this run from being confined: a machine that
  cannot confine, a home folder that is not known, and the folder checks of
  §4, which the check makes with the program it found and a working folder of
  its own, starting nothing. It reads the sign-in
  file and nothing else of the store: the database is never opened, so the
  check works on a store of any schema and leaves the root byte for byte as
  it was. It succeeds whatever it finds: what it found is in the parts.

It warns only where summaries should work: when they are on, or when a pass
succeeded before. So a user who never turned them on is warned only where a pass
succeeded before, as under Orbit's plugin, and chats from Antigravity or a
provider that is not set up never cause a warning.

Causes have stable codes, such as `signin_expired`, `sandbox_unavailable`,
`timer_missing`, `worker_stuck`, `config_invalid`, `daily_limit`, `provider_failing`,
`no_pass_ran`, `passes_failing` and `profile_paused`. `no_pass_ran` is chats
that wait where no pass ran, and `passes_failing` passes that failed three
times in a row. `profile_paused` is told only while some provider's summaries
are on and the user has not chosen a writer, where the texts a profile request
can hold are not all of one provider whose summaries are on. It is the last
cause: it stops the profile and nothing else, so `scribe status` names it as
the problem only where nothing else is wrong, and gives its step
(`scribe summary profile`) either way. A refused answer has no code of its own among them: it fails
its chat's pass under the pass's code, `session_answer_invalid`, and is told
with `passes_failing`.

**The worker's own state** is a problem only while its summaries are on, and
is found by reading:

- `worker_stuck`: a worker holds the lock for longer than its 30 minutes.
  The lock file names its holder's process and when it took the lock; the
  check reads that line without taking the lock and counts it only while a
  process has that id. The step names the process.
- `timer_missing`: no job is installed for this store; or the one installed
  is not this scribe's own, as "Whose job it is" in
  [section 2](#2-the-timer-starts-the-worker) says, so it runs another
  program, or another version or other folders wrote it; or the job is
  installed and, 35 minutes after summaries were turned on or the worker's
  setup was recorded (whichever is later), no worker has ended a run and
  none is running. The last is all that reading can tell of
  a job the service manager never started. Where Scribe may manage no job,
  or the account's job is another store's, there is no `timer_missing`: the
  step is to run `scribe summary run` by hand.
- **The last end.** An end whose code says that a later worker would meet
  the same is the problem, under its own code: `daily_limit` while the day's
  count is at the limit, a sign-in code of the check, `sandbox_unavailable`,
  `provider_missing`, `call_not_started`, `provider_failing` and
  `redact_env_unset`. A code
  Scribe does not know is `worker_failed`. An end by a limit of the worker's
  own, by a changed switch or with no code is none. A recorded
  `config_invalid` end stops being a problem once status can read the config
  again. The step leads to what shows or mends the cause. For a sign-in code
  and `sandbox_unavailable` it is `scribe status --check`, which reads the
  same file and tries the same confinement. For `provider_failing` it is the
  check as well, and the step says that it makes one call: the check shows
  what the provider says, which no worker prints or stores.
  For `provider_missing` it is `scribe summary on` from a
  shell that finds `claude`: a worker runs the recorded launcher, and the
  check, which looks on the shell's `PATH`, would find every part in order.
  For `call_not_started` and `worker_failed` it is `scribe summary run`, whose
  report says what happened. The brief names such an
  end once chats have waited through two hours of the user's activity.
- **Waiting chats.** With summaries on, chats that wait through more than two
  hours of the user's activity are a problem also where no pass of the
  provider ever succeeded: the wait then counts from when summaries were
  turned on.

| Part of the check | Codes |
|---|---|
| Sign-in | `signin_missing`, `signin_empty`, `signin_malformed`, `signin_api_key`, `signin_permissions`, `signin_link`, `signin_owner`, `signin_not_regular`, `signin_unreadable` |
| Saving the sign-in (`scribe summary on`) | the codes above for what was pasted or for the place, and `signin_not_saved` |
| Sandbox | `sandbox_unavailable` |
| Provider | `provider_missing` |
| Answer | `not_run`, `call_not_started`, `call_timed_out`, `answer_too_large`, `signin_expired`, `call_stopped`, `call_failed` |

A part has a step where the step is the user's and Scribe knows it: every
sign-in code, `signin_unreadable` only for a file over the 16 KiB that are read;
`provider_missing`; `sandbox_unavailable` where `HOME` is unset, empty or
relative, or where the folder for temporary files lies inside what a run must
not see; and `signin_expired`, whose step is the one a pause names (§4). The
others have none, and what was found is all there is: any other
`signin_unreadable` and a sandbox the system refuses carry the system's own
error, a hidden folder under a tree every run reads has no setting that moves
it, `not_run` points at the part above it, and `call_not_started`,
`call_timed_out`, `answer_too_large`, `call_stopped` and `call_failed` are the
provider's or the machine's at that moment.

Where the sign-in folder itself is a link, another owner's or no folder, the
step names the folder: replacing the file would leave it so. A sign-in folder
path that is not a directory is reported under `signin_not_regular`.

`signin_malformed` is a file that is not one line of printable ASCII without
spaces, and also a line that Scribe could not mask everywhere: shorter than 8
characters, or with a quote or a backslash, which a JSON text writes
differently. What a provider writes is masked whole, and only then cut to the
part a failure quotes; the user and password in a proxy's address are masked
with the sign-in. The fix printed for `signin_permissions` depends on the path.
For a path that is valid UTF-8 and holds no character printed as an escape, it
is `chmod --` with the mode and the path as one quoted word, safe to paste. Any
other path gets no command: the step says which mode to set by hand, and why no
command is printed: the name is not valid UTF-8, or it holds a character printed
as an escape.

`signin_expired` is read from the provider's own record, in two exact forms and
no other. An error whose `api_error` is `no_credential` is what Claude Code
answers when it is given no sign-in. An error whose `api_error_status` is 401
and whose `api_error_type` is `authentication_error` is what it answers when the
provider refuses the sign-in it was given, as an expired or withdrawn token is;
the first real calls showed that form, with an invented token. Any other error,
a refused permission or a busy provider among them, has a name for each place
it is met: in the check it is `call_failed`, with the provider's words; in a
worker it fails the chat's window under the pass's stored code `model_failed`,
without them, and the second in a row ends the worker with `provider_failing`
(§3). `call_stopped` is a call that was stopped with its
worker. A refused sign-in pauses the provider (§4): the worker that met it ends
at once, and every later one that has a window to start ends with
`signin_expired` before it counts a call, whether a timer or a hand started it.
`scribe status` then shows `signin_expired` as its problem, ahead of any other,
with two steps: replace the sign-in, or, if `scribe status --check` finds every
part in order, run `scribe summary on`. The brief names the first in one line.
Where the sign-in folder is unusable, the identity check (§4) gives no file, so
neither status nor a later worker finds this pause: that worker removes the
stale row when it comes to start a window and ends under the sign-in's own code
for the folder instead, with no call counted.

The next step follows the provider's switch (§9). With summaries on, a
provider whose chats wait and are not summarised gets two steps, run `scribe
summary run` and read what it reports, then `scribe status --check`; a provider
whose passes fail gets `scribe status --check` first. Where chats of more than
one provider fail, the steps are those of the one chat that failed most. Neither
names Orbit, whose plugin has no work for that provider. With the switch never
set the steps name Orbit's routine and its runs, as before. With summaries off
the provider's chats do not count as waiting, so they cause no problem in
`scribe status` and no line in the brief, however long the user is active.

## 8. Why the first attempt left, and what differs

Scribe ran models inside its own process until November 2026.

| Then | Now |
|---|---|
| A hook could not own a long process, so Orbit's routine did | The operating system's timer owns it |
| Scribe had its own process supervision. Its tests gave a real child 60 ms and failed on a busy Mac (`issue-5`, `issue-6`) | Supervision is the kit's, tested there. Scribe tests the worker with a fake runner and a fake clock, and has one real confined run that waits for a result, never for a short timer |
| Runs used whatever sign-in the app had | Scribe has its own |
| Runs could read the home folder | Runs are confined |

## 9. Moving over

Summaries have one switch for each provider, with three positions:

| Position | Who summarises | How a store gets there |
|---|---|---|
| Never set | Orbit's plugin, as today, until it is removed | An existing store after the upgrade |
| On | Scribe only | The user says yes |
| Off | Nobody | The user runs `scribe summary off` |

A no at the question leaves the switch as it was. An off names its provider and
says what goes on: other providers, as their own switches say, and the weekly
profile where the user chose another provider to write it and that one is on. It
is written from all recorded chats, so it still sends some text of these, and the
notice names `scribe summary profile`, which stops it (§6).

**Off means off.** The plugin's `prepare` skips every provider that is on or
off, so a routine still installed cannot start sending chats again. With nothing
left it answers "nothing to do" in the form old plugins already accept. While
the switch was never set, Codex chats keep their Orbit summaries until step 5.

When the switch changes:

- **A request prepared but not sent** is not sent: the worker reads the switch
  again just before each call. Orbit's step cannot do that, so one request that
  Orbit already holds may still go out. `scribe summary off` says so.
- **A call in progress** by Scribe is stopped: while it waits, the worker looks at
  the switch every two seconds. Text already sent cannot be recalled.
- **A late answer from the plugin** is refused: `apply` accepts one only while the
  switch was never set, checked inside its write. A switch that has been set
  never returns to that position. Nothing is added to the plugin's requests,
  because released plugins refuse unknown fields in the profile request, and
  that would repeat December's failure.
- **A late answer from Scribe's own run** is refused too, even after an
  off-and-on. Every change of the switch adds one to a counter that only
  Scribe's own runs carry.
- **The profile** is written by the plugin only while no provider's switch has
  been set. After that only Scribe writes it: with the provider chosen for it,
  or without a choice where every text it can hold is that provider's own
  (§6). It stops when that provider is off. Otherwise it is paused until one
  is chosen. The yes to `scribe summary on` covers the profile from the
  release that first holds the worker: its notice names the weekly profile.
  The plugin's profile `prepare` then answers "nothing to do" as above, and
  its `apply` refuses an answer it still holds, checked inside its write.
  `scribe memory prepare` and `memory apply` run by hand are unchanged: they
  send nothing themselves, and Orbit's routine reaches Scribe only through
  `scribe plugin call`, which this rule covers.
- **Cataloging a past chat** follows the chat's provider.
- **Warnings** stop for a provider that is off.
- **Hand-offs** name whoever writes the windows of each chat, following the chat's provider even when the command names another provider. With the switch never set,
  `scribe session pass`, `scribe session catalog`, `/scribe catalog` in a chat
  and `scribe memory refresh` name Orbit's job, as before. With summaries on the
  first three name `scribe summary run`; with summaries off they say that
  nothing writes them and name `scribe summary on`. For a provider that has no
  run of Scribe's own yet, which is every provider but Claude Code, the off
  texts name no command: `scribe summary on` is refused for it, and without
  `--provider` it would turn on Claude Code's summaries, which the user did not
  ask for. They say that Scribe cannot summarise that provider's chats yet. Once
  any provider's switch is set, `scribe memory refresh` names
  `scribe memory prepare` and `memory apply` only. None of them names an Orbit
  job that would answer that there is nothing to do.

A late answer is refused with the code `summaries_changed`. Nothing is stored
for it, not even a failure, so a chat does not back off because its provider
was switched. For a chat's window the check is made twice: when `apply` starts,
and again inside its write, under the store lock. The profile's `apply` makes it
once, inside its write.

`scribe init` does not ask on a store where Orbit has summarised chats: pressing
Enter there must not change what works. It names `scribe summary on` instead.
Nor does it ask where the switch was set before: off, it names `scribe
summary on`; on, it says nothing of it.

The tests turn a provider on and then off with the old routine still installed,
and check that nothing is prepared, sent or stored for it afterwards.

Two workers cannot store one window twice, because `apply` refuses when the
record has changed. During the switch one window may be paid for twice.

**When nobody does the work** and the switch was never set, the brief says so,
in one line of every brief until it is fixed: chats are waiting and no pass has
succeeded lately. That covers a disabled routine, a removed plugin and an old
plugin with a new Scribe, which is what failed in December. ORB-40380 is settled
in the same release or before.

The plugin leaves in a breaking release, with its jobs, routines, schemas and the
generated Codex package, once step 6 of the
[order of work](./1_overview.md#5-order-of-work) allows it.

**The owner's Mac:** upgrade, create the sign-ins, turn summaries on for each
provider as it ships, choose who writes the profile, and disable the routine once
both are on. The owner allowed one provider to read all chats for the profile on
2026-12-19. Progress lives in the store, so the next window follows the last. **dk-server-2:** has neither Scribe on its
login path nor the plugin, so there is nothing to move today.

Three documents in the umbrella repository mention the plugin and need an edit
when it goes.

## 10. Concerns & honest limitations

- The provider's program could itself send the text elsewhere over the open
  network. That is the trust the user already gives it.
- Scribe now keeps a credential. Any program running as the user can read it, as
  it can read the provider's own on Linux.
- One extra step at setup, repeated yearly for Claude Code.
- Turning summaries off cannot recall text already sent, or a request Orbit
  already holds.
- Summaries use the user's plan and can fail when the plan's limit is reached.
- macOS shows a notice that Scribe added a background item.
- Provider flags can change without notice. The next real run then fails and the
  brief says so; nothing predicts it.
- Antigravity chats get no summaries from the worker. Today they get them only
  if the user named an Orbit crew for them. Their typed messages are saved.
- Catch-up works only while the provider keeps the transcript, by default 30
  days for Claude Code.
- We found no provider statement about another tool using such a token; the
  documentation offers it for scripts.
- Unproven: Codex with a sign-in of its own and that sign-in's renewal, on either
  platform, and Claude Code on Linux with the home folder hidden. Section 4 says
  when each is proven.

## Task References

- [ORB-40393] writes this design under the epic [ORB-40381].
- [ORB-28142] and [ORB-28144] moved the runs to Orbit, which this reverses.
- [ORB-21778] and [ORB-24197] hold the earlier evidence that section 4 cites.
- [ORB-40709] builds the confined call of sections 3 to 5 and `scribe status --check`, and counts its starts and real calls.
- [ORB-40711] builds `scribe summary run`, the switch of section 9, and `scribe summary on` and `off` with the `--yes` flag of section 6.
- [ORB-41070] builds the pause after a refused sign-in of section 4, and the rule that ends it.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
