# Memory

The brief opens with the memory block: `## Profile (as of <date>)`, the
human's profile in full; `## Now`, the open dated things they plan, attend or
must meet, from two days ago on, oldest first, as `- <id> · due <date> ·
<title>` (`passed <date>` for the last two days); and
`## Milestones`, the last five, as `- <id> · <date> · <title>`. In Codex,
or when the brief is missing, run `scribe memory show --json` to read the
same block. Use the human's preferences for rules.

Run `scribe memory show <id> --json` to read one item and its source sessions.
Older or closed items, milestones and settled history are found with
`scribe search "<words>" --kind memory --json`; each hit's `cite` is the id
for `scribe memory show`.

- **Now.** Raise a `now` item at most once before its date and once after
  it (the two days it shows as `passed`), when the conversation goes near
  it, and each time mark it raised for
  this session: `scribe memory ack <id> --session <this session id>
  --author <name>`.
- **Milestones.** Raise one only when the conversation goes there.
- **The profile.** The weekly `scribe-memory-refresh` Orbit job refuses with
  `not_configured` under the shipped `session_provider_only = true` default,
  because it combines sessions. When binding is disabled, the job uses
  `profile_refresh_crew` (default `haiku`).

  An interactive refresh can use
  `scribe memory prepare --json` and `scribe memory apply` with a supplied
  answer; these CLI steps do not call a model. Treat the prepared mixed-session
  evidence as private and use it only in an authorized context.

  `[instructions] profile` supplies local guidance in the prepared inputs.
  When the human says something in it is wrong,
  tell them to edit `memory/profile.md`: the next refresh takes the edit as
  their correction.
- **The portrait** is `memory/portrait.md`: one model's cold read of a
  random sample of the human's typed messages from the last 180 days. Each
  claim cites its messages as `session:<id> message:<id>`, and it ends in at
  most seven lines on what an agent should do differently for them. It
  describes: a preference entry or an instruction wins over it.
- **Reading it.** `scribe memory show portrait --json`; with none yet it fails
  with `memory_not_found`. The human does not edit it; what they want kept
  goes in the profile's `## Pinned`.
- **Making it.** No routine runs `scribe-portrait`. Its Orbit job refuses with
  `not_configured` under the shipped provider binding because it samples across
  sessions; there is no corresponding portrait prepare/apply CLI path. When
  binding is disabled, `orbit run job scribe-portrait` uses `portrait_crew`
  (default `sonnet`) to read the sample with no tools. With fewer than 200
  messages of 20 to 500 characters it writes nothing.
- **Its checks.** The job replaces the file only when every citation is a
  sampled message and every line cites at least three. It retries a refusal
  once with the reason; a second refusal changes nothing.
- **Pinned.** Lines under `## Pinned` keep their body apart from trailing
  whitespace (newline, carriage return, space, tab): the rebuild may
  normalize that trailing whitespace and ensures a final newline.
- **Direct apply.** `scribe memory apply` reads its request on stdin, capped at
  1 MiB. A larger request exits 2 with `usage_error` and writes nothing;
  resending the same bytes fails the same way.
- **Wrong or forgotten.** When the human asks scribe to forget a `now`
  item or milestone, run `scribe memory forget <id> --author <name>
  --confirm`; it cannot be undone.
- Never write memory yourself: only the session pass writes `now` items
  and milestones, only from sessions switched on with `/scribe on` or named
  with `session catalog`, only the refresh writes the profile, and only the
  portrait job writes the portrait. A session that is off gets no memory
  pass. Memory evidence is the human's own typed
  words; the assistant's turns are context only. `scribe memory rules`
  prints the fixed rules.
