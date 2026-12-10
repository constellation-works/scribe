---
type: guide
summary: Write scribe's skill and hooks into an existing project with scribe init.
created_date: 2026-12-09
updated_date: 2026-12-09
reader: someone who has a project and wants scribe's skill and hooks in it
question: how do I set up scribe in a project with scribe init?
---

# Project init

Run `scribe init --provider codex --target /absolute/path/to/project`, or `--provider claude-code`, to write scribe's skill and hooks into a project that already exists.

The provider-neutral skill is [skills/scribe/SKILL.md](../../skills/scribe/SKILL.md).
It is embedded in the binary, so installing `scribe` is enough to initialize
another project:

```sh
scribe init --provider codex --target /absolute/path/to/project
scribe init --provider claude-code --target /absolute/path/to/project
```

Init requires the selected runtime on `PATH` and an existing project. Codex
receives the skill under `.agents/skills/scribe/` and `.codex/hooks.json`. Claude
receives the skill under `.claude/skills/scribe/` and `.claude/settings.json`.
Both skill directories include `SKILL.md`, its references and evaluation
cases. The hook command names the absolute installed `scribe`. Unrelated hooks and
configuration are preserved. A private `scribe-init.json` receipt in the
provider configuration directory tracks owned skill content and hook
definitions; it is format 2 and also records the bundled skill files. This binary
reads formats 1 and 2 and refuses any other format as an unsupported receipt
format. Repeating init reports unchanged files. An upgrade replaces only
unchanged owned artifacts. Your edits produce a conflict instead of an
overwrite. The persistent `.scribe-init.lock` serializes initialization; do not
remove it while an initializer is running. Created state is owner-only.
Symlinked or foreign-writable targets are refused.

Init does not grant hook trust, turn cataloging on, or enable a scheduler.
Restart the provider after installation. Codex requires review of the hooks in
**Settings > Hooks** (desktop) or `/hooks` (CLI). A changed package needs that
review again. You type `/scribe on`, `/scribe off`, `/scribe status` or `/scribe group <slug>`, or an
exact Codex `$scribe on|off|status` or `$scribe group <slug>` (including a Codex skill mention link `[$scribe](.../scribe/SKILL.md) group <slug>`). Loading the skill changes no recording
state. Do not initialize project hooks and install the native plugin for the
same project unless you want both hook sources.
