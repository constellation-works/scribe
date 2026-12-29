---
title: Design Doc Conventions
type: design
summary: How feature design folders, frontmatter, decision entries, and task links are laid out under docs/design/.
owner: claude
created_date: 2026-11-02
updated_date: 2026-12-28
last_validated: 2026-12-13
status: Accepted
---

# Design Doc Conventions

How design docs under `docs/design/<feature>/` are laid out, condensed from
Orbit's `docs/design/CONVENTIONS.md` (the source this template follows) and bound by
[STD-06](../standards/STD-06-design-docs-and-feature-tracking/STD-06.md). Orbit's copy
is not in this checkout, so a change to its conventions reaches this file only when
someone syncs it by hand. Orbit's sections on rollup decisions and the
not-yet-built lints are not carried over. A feature that is gone for good is
archived under `docs/design/_archived/<feature>/` with `status: Deprecated`
and a one-line reason at the top of its entry doc (STD-06 R14). The feature
board generator skips a directory whose name starts with `_`.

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

Set the copied entry doc's `id` to the next free `DS-nn` and its `stage`. Folder names are
lowercase, hyphenated and singular. The four numbered files are the
only top-level files; no `README.md`, roadmap, changelog or tutorial sits inside a
feature folder. Delete `3_vision.md`, `specs/` or `references/` when the feature has no
use for them. `scripts/generate-feature-board.py` refuses any other top-level
`N_*.md` file in a feature folder.

### The project design

[`docs/design/0-scribe/`](0-scribe/1_overview.md) is the design for scribe as a whole. The `0-`
prefix sorts it first, and its entry doc carries `id: DS-00`. It follows the scaffold
above with these differences:

- `3_vision.md` is required. It gives the high-level picture scribe is striving towards,
  then open questions and references. It does not say how, for whom, by what measure or
  what it leaves out; those belong in the overview and the design (STD-06 R2).
- It holds every mechanism designed before the first feature folder. `1_overview.md`
  maps every feature folder once and links to the design that owns a mechanism
  without restating it.

A feature design adds `3_vision.md` when its shape is not settled, in the same form. No
vision carries a Prior Work or What May Be Distinctive section.

Feature designs carry ids `DS-01` onward, in the order they began. An id is permanent: it
is never reused or changed, and it stays out of the folder name (STD-06 R18).

## 2. Frontmatter and sections

Every numbered doc keeps the frontmatter from `_templates/` and fills its
placeholders:

- `id` is the design's permanent number (STD-06 R18): `DS-00` for the project design and
  `DS-01` onward for a feature, written with at least two digits and no zero padding beyond
  them (`DS-1` and `DS-001` are malformed). The board refuses a missing, malformed or
  duplicate `id`.
- `title` equals the H1.
- `owner` is the accountable agent family.
- `created_date` and `updated_date` are `YYYY-MM-DD`; `updated_date` changes with every
  content edit, and `last_validated` is the date the doc was last checked against the
  code.
- `status` is `Draft` until the feature lead approves the doc, then `Accepted`. It records
  approval only, never delivery. An archived feature's numbered docs are `Deprecated`
  (STD-06 R14).
- `feature` is the folder slug and `doc_role` matches the `1_`–`4_` prefix.
- `summary` is a one-line hook for agent retrieval.
- The entry doc, `1_overview.md`, also carries `stage` (`idea`, `designing`, `building`,
  `shipped` or `parked`) and `next` (one line, about 100 characters at most, naming the
  next step and its task). The feature lead changes them in the same change that moves
  the feature, and body text must not contradict `stage`.

`docs/design/FEATURES.md` is generated from the entry docs by `make feature-board`;
`make feature-board-check` (part of `make ci-fast`) fails when it is stale, or when an
entry doc lacks `id`, `title`, `owner`, `stage` or `next`, has a malformed or duplicate `id`
or an unknown `stage`, or when the project folder `0-<repository>` is misnamed or lacks
`3_vision.md` (STD-06 R18). The board lists every design by id in a view after the stage
tables. Never hand-edit the board. The other fields are reviewed, not checked.

Every numbered doc ends with a **Task References** section listing only the task ids
cited in that doc, each with a verb phrase, then the line the templates carry
(``Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.``).

## 3. What earns a decision entry

A decision enters `4_decisions.md` through one of two doors:

1. **It explains surprising code** — name the file and symbol in
   `**Code anchors:**`.
2. **It governs future decisions** — a standing rule a reader can apply to a
   case nobody has seen yet.

Either way it names a real alternative and a non-trivial `Cost:`. Everything
else is design prose in `2_design.md`. A departure from an adopted
constellation standard is always a decision entry, citing `STD-nn@<version> §Rn`.

Each entry is a unique `## <title>` heading, then **Recorded**
(`YYYY-MM · [ORB-NNNNN]`), **Code anchors** or **Paths** (door 1 only; door 2 has neither
line), **Principles** (STD-06 §R16: the `CP-n` principles that decided it, written
`CP-a over CP-b: <reason>` when one was traded off, or `CP-a: <reason>` when none was),
and `### Context`, `### Decision` and `### Consequences` headings, copied from
`_templates/4_decisions.md`. **Code anchors** gives `path::symbol` where one exists;
**Paths** lists paths where no single symbol fits (STD-06 §R10). A decision is linked
by its title anchor (`./4_decisions.md#decision-title`); supersession is a
`**Superseded by:** [New title](#new-title)` link and the old entry stays in place.
The Principles line binds new and changed entries; older entries are not scrubbed.

## 4. Links and ids

Internal links use relative paths (`./`, `../`); external references may link to their
source. Task ids are plain bracketed text (`[ORB-NNNNN]`), never link labels, and
come with a verb phrase saying what the task did. To point at the decision a task
recorded, leave the task id plain and link the decision by its title:
`[ORB-NNNNN] (decision: [Title](./4_decisions.md#title))`, never
`[ORB-NNNNN](./4_decisions.md#title)`. Design docs may cite tracker ids; keep them
out of built-in help, output labels and error text. Runtime output can contain
user-provided content.

Section links into a sibling doc use a relative target that names the file. Include the
file name in the visible label when the section number alone would be unclear, as in
`[2_design.md §6.3]`.
