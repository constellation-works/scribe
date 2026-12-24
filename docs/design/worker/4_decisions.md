---
title: Worker — Decisions
owner: claude
created_date: 2026-12-22
updated_date: 2026-12-24
last_validated: 2026-12-22
status: Accepted
feature: worker
doc_role: decisions
type: design
summary: The choices behind Scribe running its own confined summaries, each with what was rejected.
tags: [worker]
paths: ["crates/scribe-core/src/app/session/**", "crates/scribe-core/src/app/memory/**", "crates/scribe-core/src/app/hook/**"]
related_features: [0-scribe]
related_artifacts: [ORB-40393, ORB-40381]
---

# Worker — Decisions

The owner approved this design on 2026-12-22. For each provider that moves to the
worker, these decisions replace two project decisions, which stay in force for
Orbit's plugin until it leaves: [Session passes run as an Orbit
job](../0-scribe/4_decisions.md#session-passes-run-as-an-orbit-job-not-an-in-process-model-call)
and [Scribe prepares and verifies model work that Orbit
runs](../0-scribe/4_decisions.md#scribe-prepares-and-verifies-model-work-that-orbit-runs).

## Scribe runs its own agent work, confined with cw-sandbox

**Recorded:** 2026-12-22 · [ORB-40393]
**Principles:** CP-7 over CP-3: one tool does its whole job, at the price of a second way to run a model.

### Context

Scribe needed Orbit for summaries and memory. A person with only Scribe did without, and a version mismatch between the two stopped all passes unnoticed.

### Decision

Scribe runs the user's own provider itself and confines each run with `cw-sandbox`. Decided by the owner on 2026-12-22.

### Alternatives

- **Keep Orbit jobs.** Rejected by the owner: Scribe should outlive Orbit and
  be complete for a new user.

### Consequences

- Cost: Scribe takes on starting, limiting and confining a child process, and waits for a public `cw-sandbox` release.

## The operating system's timer starts the work

**Recorded:** 2026-12-22 · [ORB-40393]
**Principles:** CP-1 over CP-4: work that nothing owns is work that fails unseen.

### Context

A summary takes minutes, longer than a hook may block. The work must survive sleep, and a hook's detached child would have no owner and no outside limits.

### Decision

Turning summaries on installs a launchd agent or a systemd user timer that runs `scribe work` every five minutes.

### Alternatives

- **A hook starts a supervised worker.** Rejected: on macOS nothing outside the
  worker would limit it, it dies with the app that started it, and nobody
  retries while no chat is open.
- **A permanent background service.** Rejected: more to go wrong for work that
  is idle most of the day.

### Consequences

- Cost: one background item on the user's computer, and up to five minutes of delay.

## On macOS the timer's job is limited from outside only in part (STD-03@3 §R22)

**Recorded:** 2026-12-24 · [ORB-41071]
**Principles:** CP-1: say what is not held, rather than claim a limit that nothing enforces.

### Context

[STD-03 §R22](../../standards/STD-03-concurrency-and-process-safety/STD-03.md)
wants a time limit, a process ceiling and a memory ceiling on a timer job,
each enforced outside the process. systemd gives all three for the whole job.
launchd gives a user agent no time limit. macOS refuses to set a limit on a
process's memory. The one process limit launchd can set counts every process
of the user, not those of the job.

### Decision

The launchd agent runs with what macOS offers and no more is claimed:

- **No memory ceiling.** None is set. What stands in for it is the worker's
  own 30-minute deadline with its watchdog and the process ceiling of 2048:
  they bound how long and in how many processes a job can grow, not how far.
- **A coarse process ceiling.** The job starts no process while the user has
  2048 or more. It stops a runaway, and it is not a limit on this job.
- **No outer time limit.** The worker's own 30-minute deadline and its watchdog
  end it ([section 2](2_design.md#2-the-timer-starts-the-worker)), and
  `scribe status` flags a worker that holds its lock longer.

This holds for the launchd agent on macOS only. The systemd units carry
`MemoryMax`, `TasksMax` and `RuntimeMaxSec`, and meet the rule.

### Alternatives

- **A supervisor process of Scribe's own that watches the worker.** Rejected:
  it would be a second unattended process with the same gap, and nothing
  outside would limit it either.
- **No timer on macOS.** Rejected: then nothing starts the work there
  ([above](#the-operating-systems-timer-starts-the-work)).

### Consequences

- Cost: on macOS a worker that ignores its own deadline, or a provider that
  grows without bound, is stopped by nothing but the user. One call has no
  tools and the worker's lock keeps a second worker from starting.

## Typed messages are saved without a model

**Recorded:** 2026-12-22 · [ORB-40393]
**Principles:** CP-1: never lose a record.

### Context

Recorded chats stored typed messages only as part of a summary, so a failed summary also held back the user's words.

### Decision

Hooks save them and remember their place in each chat. Catch-up reads from the start only when the place is missing or the reader changed, in slices bounded by size.

### Alternatives

- **Keep saving with the summary.** Rejected: it ties the record to the least
  reliable step.
- **Compare the whole chat at every hook.** Rejected: chats reach 80 MB.
- **A second saved place for catch-up,** as first approved. Dropped while
  building ([ORB-40708]): a full read of 80 MB takes about 0.3 s. A second place
  that starts mid-file also cannot tell a repeated agent message from a typed one.

### Consequences

- Cost: a database migration, and a store that grows a little faster.

## Summaries need a yes

**Recorded:** 2026-12-22 · [ORB-40393]
**Principles:** CP-1 over CP-4: consent before convenience.

### Context

A summary sends chat text to the provider and uses the user's plan, without the user present.

### Decision

`scribe init` asks once and only a yes turns summaries on.

### Alternatives

- **On by default with a notice.** Rejected: unattended use of someone's
  account should be chosen.

### Consequences

- Cost: some users will press Enter and miss the feature; `scribe status` mentions it.

## One provider writes the profile, chosen by the user

**Recorded:** 2026-12-22 · [ORB-40393]
**Principles:** CP-1 over CP-4: a company should not receive another's chats without the user knowing.

### Context

A chat is summarised by the provider that wrote it. The weekly profile reads
all recorded chats at once. The owner allowed that for the present setup on
2026-12-19, but a new user has not.

### Decision

With chats from one provider, it writes the profile. Once the store holds chats
from two, Scribe says what crosses over and asks which one, with none as the
default. There is no fallback.

### Alternatives

- **One profile run per provider, then a merge.** Rejected: the merge sends one
  provider's results to the other anyway.
- **Pick the provider with the most chats.** Rejected: it decides for the user
  and changes over time.
- **Use only the chosen provider's chats.** Rejected: half a profile looks whole.

### Consequences

- Cost: a second question for people with both providers, and no profile for
  those who press Enter.

## No sandbox means no summaries

**Recorded:** 2026-12-22 · [ORB-40393]
**Principles:** CP-1: refuse rather than degrade silently.

### Context

Some systems cannot confine a process, for example Linux without user namespaces.

### Decision

Nothing runs there. Typed messages are still saved and `scribe status` says why.

### Alternatives

- **Run unconfined with a warning.** Rejected: the warning is read once and the
  exposure stays.

### Consequences

- Cost: those users get no summaries.

## One switch hands the work over from Orbit

**Recorded:** 2026-12-22 · [ORB-40393]
**Principles:** CP-3 over CP-4: one way to do a thing, reached safely.

### Context

While both ways exist, a chat could be paid for twice or, worse, be summarised
by nobody without notice.

### Decision

Each provider has one switch: never set, on or off. The Orbit plugin works only
for a provider whose switch was never set. On means Scribe does the work, and off
means nobody does, a leftover Orbit routine included. The brief says so when the
switch was never set and nobody does the work. The plugin leaves in a breaking
release, only when Scribe's own runs have shipped for both providers on both
platforms, or when the owner decides to drop one.

### Alternatives

- **Record an owner in the store.** Rejected on review: it must guess whether
  the plugin was used, and a wrong guess means no summaries.
- **Only on and not on.** Rejected on review: turning summaries off would hand
  the chats back to Orbit, which would go on sending them.
- **Keep the plugin as an optional extra.** Rejected: it keeps the version
  mismatch that caused the December failure.
- **Remove it at once.** Rejected: it would stop a working setup before its
  replacement is proven.

### Consequences

- Cost: one window may be paid for twice during the switch, and Orbit users lose
  Orbit's run history for summaries.

## Scribe has its own provider sign-in

**Recorded:** 2026-12-22 · [ORB-40393]
**Principles:** CP-1 over CP-4: the user's own sign-in must not be at risk for a summary.

### Context

Providers renew a sign-in while running. A confined run that shares the user's
would need to write to it, and on macOS that means the login keychain.

### Decision

The user creates a separate sign-in for Scribe: a one-year token for Claude
Code, and a private Codex folder.

### Alternatives

- **Share the user's sign-in, read-only.** Rejected: a renewal that cannot be
  saved may sign the user out.
- **Share it, writable.** Rejected: it exposes every saved sign-in to damage.
- **Require an API key.** Rejected as the only way: most users have a plan, not
  a key.

### Consequences

- Cost: an extra step at setup, repeated yearly for Claude Code, and a
  credential that Scribe must protect.

## Task References

- [ORB-40393] writes this design under the epic [ORB-40381].
- [ORB-40708] builds the saved messages.
- [ORB-41071] builds the timer and records the macOS deviation.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
