---
title: Design Doc Conventions
owner: claude
last_updated: 2026-12-06
status: Accepted
---

# Design Doc Conventions

How design docs under `docs/design/<feature>/` are laid out, condensed from
Orbit's `docs/design/CONVENTIONS.md` (the source this template follows).

## 1. Folder layout

```
docs/design/<feature>/
├── 1_overview.md     what and why
├── 2_design.md       how it works today; ends with Concerns & Honest Limitations
├── 3_vision.md       the outcome the work heads toward, then open questions
├── 4_decisions.md    titled decisions with Context · Decision · Consequences (Cost:)
├── specs/            one prescriptive mechanism contract per file
└── references/       glossary and other lookup docs
```

Start a feature by copying the scaffold:

```sh
cp -r docs/design/_templates docs/design/<feature>
mv docs/design/<feature>/specs/_mechanism.md docs/design/<feature>/specs/<mechanism>.md
```

Folder names are lowercase, hyphenated and singular. No `README.md`,
roadmap, changelog or tutorial inside a feature folder.

### The project design

[`docs/design/0-scribe/`](0-scribe/1_overview.md) is the design for scribe as a whole. The `0-`
prefix sorts it first, and its entry doc carries `id: DS-00`. It follows the scaffold
above with these differences:

- `3_vision.md` is required. It leads with the outcome scribe is building towards (what
  it is, who it is for, what it is not, what done looks like, the smallest version that
  proves it), then open questions and references.
- scribe has no feature folder yet, so this folder holds the mechanisms too. Once one
  is added, `1_overview.md` maps every feature folder once and links to the design
  that owns a mechanism without restating it.

A feature design adds `3_vision.md` when its shape is not settled, in the same form. No
vision carries a Prior Work or What May Be Distinctive section.

Feature designs are to carry ids `DS-01` onward in the order they began. Those ids are
not assigned yet.

## 2. Frontmatter and sections

Every numbered doc keeps the frontmatter from `_templates/` (`title` equals
the H1, `status` is `Draft` until reviewed, then `Accepted`; `doc_role`
matches the `1_`–`4_` prefix) and ends with a **Task References** section
listing only the task ids cited in that doc, each with a verb phrase.

## 3. What earns a decision entry

A decision enters `4_decisions.md` through one of two doors:

1. **It explains surprising code** — name the file and symbol in
   `**Code anchors:**`.
2. **It governs future decisions** — a standing rule a reader can apply to a
   case nobody has seen yet.

Either way it names a real alternative and a non-trivial `Cost:`. Everything
else is design prose in `2_design.md`. A departure from an adopted
constellation standard is always a decision entry, citing `STD-nn@<version> §Rn`.

## 4. Links and ids

Relative links only (`./`, `../`). Task ids are plain bracketed text
(`[ORB-NNNNN]`), never links, and always come with what the task did.
Design docs may cite tracker ids; user-facing text (help, output, errors)
never does.
