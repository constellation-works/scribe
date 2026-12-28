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
`scribe search "<words>" --kind memory --json`. For a live `now` item or
milestone, the hit's `cite` is the id for `scribe memory show`; settled
`memory_history` hits (`status: "history"`) have no `memory show` reader.

- **Now.** Raise a `now` item at most once before its date and once after
  it (the two days it shows as `passed`), when the conversation goes near
  it, and each time mark it raised for
  this session: `scribe memory ack <id> --session <this session id>
  --author <name>`.
- **Milestones.** Raise one only when the conversation goes there.
- **The profile.** The weekly `scribe-memory-refresh` Orbit job uses
  `profile_refresh_crew` (default `haiku`) whether `session_provider_only` is
  true or false: provider binding does not apply to it.

  Once any provider's summary switch is set (`on` or `off`), the Orbit
  `scribe-memory-refresh` job has nothing to do: its prepare returns
  `nothing_new`, and its apply refuses a held answer with `summaries_changed`.
  Manual `scribe memory prepare --json` and `scribe memory apply` remain
  available.

  While Claude Code summaries are on, `scribe summary run` can refresh the profile
  weekly. With no writer chosen, it refreshes only when all words the profile
  can hold come from Claude Code; mixed or unknown-provider words pause it
  with `profile_paused` until the human chooses.

  `scribe summary profile` lets the human choose `claude-code`, `codex`, or
  `none`. Claude Code is the only provider with a Scribe worker today:
  choosing `codex` does not start one, so the profile stays as is. Turning
  Claude Code summaries off or choosing `none` stops automatic profile
  refreshes.

  An interactive refresh can use
  `scribe memory prepare --json` and `scribe memory apply` with a supplied
  answer; these CLI steps do not call a model. Treat the prepared mixed-session
  evidence as private and use it only in an authorized context.

  `[instructions] profile` supplies local guidance in the prepared inputs.
  When the human says something in it is wrong,
  tell them to edit `memory/profile.md`: the next refresh takes the edit as
  their correction.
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
  with `session catalog`, and only the refresh writes the profile. A session
  that is off gets no memory pass. Memory evidence is the human's own typed
  words; the assistant's turns are context only. `scribe memory rules`
  prints the fixed rules.
