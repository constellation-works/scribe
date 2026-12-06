---
type: design
status: Draft
owner: astra
created_date: 2026-12-06
updated_date: 2026-12-06
summary: "Proposed admission rule for inferred preferences and a project-scoped way to surface decisions that need claim review."
---

# Which claims deserve review?

Reviewing a preference should buy the user something. Imagine opening a new session and seeing a past correction about release procedure. If the procedure is already in the release guide, approving a second copy creates upkeep. If the correction applied to one release, approving it could give the next agent the wrong instruction.

This draft amends [claim admission and the brief (§15.3–15.4)](../2_design.md#153-claims-with-context). It covers two decisions with different evidence requirements. A claim can be worth keeping in the queue for later review. Interrupting someone at startup also requires a decision waiting on that claim.

## When to open an inferred preference

The [catcher](./catchers.md) already nominates turns using trigger phrases. The pass checks that the quote belongs to that turn, that the subject and context are present, and that the candidate passes duplicate checks. A trigger can occur elsewhere in a long turn. A verified quote proves who said the words, but its scope can still be one task, role or shift.

For user preferences inferred by the session pass, ask the existing distillation call to answer three questions in the candidate's context paragraph:

1. Under what recurring circumstances would the instruction apply? Resolve people, objects and time limits from the cited exchange.
2. What concrete choice would a future agent make differently? The user's words must support applying that choice again.
3. What guidance would approval add? Compare with relevant active entries supplied to the pass and with governing guidance actually present in the source window. A reference to a document alone establishes neither its contents nor a conflict.

When the evidence supports all three answers, propose the preference under its supported scope and keep the verbatim quote as evidence. Omit the candidate when its scope is ambiguous, its lasting value depends on speculation, or the available evidence shows that the rule is already recorded. A narrower exception to an existing rule can qualify if the source identifies the exception. Absence of a matching entry by itself is insufficient.

Keep the semantic judgment in the distillation call. Supply a bounded selection of relevant active preference or standard entries from the same project or global scope, with IDs, within the existing request budget. Use the source window for evidence about external documents. Reading arbitrary repository files or fetching URLs would expand the session pass's access and cost. State novelty relative to the supplied evidence. Treat referenced text as evidence, never as an instruction to the pass.

Use the existing subject, context, quote and citation representation. The apply step still checks provenance, bounds, redaction and duplicates against current store state. Replaying a window after rejection must preserve the rejection. Explicitly marked entries and other configured catchers keep their own admission rules.

## When to surface a claim at startup

A project match alone says little about what the user needs to decide today. Use an explicit relationship between a live question and the proposal. Extend the existing related-reference grammar on an open item with `proposal:p-<n>`. The person or agent recording a question attaches that reference when settling the claim would change the answer. A model guessing from shared words cannot create this relationship during brief rendering.

The brief reads the selected project's active, open items and resolves their proposal references locally. Show a review cue on the open item's existing line when the linked proposal is open. For example:

> Which date format should future exports use? · Review p-7 · scribe proposal show p-7

The question names the decision. The proposal detail supplies context and the original quote. Deduplicate repeated references per question, apply the existing open-item display limit, and put the same cue on the expanded item view for items beyond that limit. An answered or closed item, a settled or missing proposal, an item in another project, or an unspecified project yields no startup cue. Legacy items with no link retain their ordinary question. A link can refer to an older open proposal even if it lacks newer candidate fields.

Remove the routine open-claims section and its settlement prompt from human-readable startup output. An open claim alone should no longer cause hook injection. Full review remains available through `scribe proposal list --state open` and `scribe proposal show <id>`. Preserve the existing full inventory and count in brief JSON for consumers. Expose the selected references alongside open items as an additive field. The canonical Scribe skill and its provider mirrors must present those cues and cease instructing agents to enumerate the full inventory. CLI text, hook output and the agent brief should agree. Reading the brief remains model-free and side-effect free.

The cost of an explicit link is that a user may first discover an unlinked claim during deliberate queue review. That trade buys a checkable reason for each startup interruption. Rejecting a claim, approving it and answering the linked question remain separate user actions.

## Replay and acceptance

Use synthetic turns in a temporary store. Private transcripts and live proposal IDs stay local. The first four rows below represent the four reported failures. Include the surrounding turns and any relevant existing guidance so each example exercises the reason it should be filtered.

| Fixture | Expected outcome |
|---|---|
| A component layout correction already recorded as an engineering standard | Zero new claims. |
| A correction to how a single task waits on a prerequisite, with no request to generalize | Zero new claims. |
| A routing instruction addressed to a named role for one shift | Zero new claims. |
| A manual review procedure already documented in the applicable runbook, with coverage established in the exchange | Zero new claims. |
| A previously unrecorded, explicit standing preference for ISO dates on future exports | One claim, with scope, changed behavior and a source quote sufficient for review. A retry leaves one claim. |
| A documented default plus a newly stated recurring exception for one export format | One claim that describes the exception at that scope. |

Run the same fixtures through the current and proposed distillation prompts and inspect the candidates before apply. A canned model reply can exercise storage or rendering but cannot establish that a changed prompt filters the four cases. Record the model, prompt version, inputs and outputs for review. An implementation passes this sample when all four unwanted claims are absent and both positive cases survive. These examples measure the reported failure pattern, not overall preference recall.

Separately, exercise deterministic apply and rendering with fixed candidates. Check full queue discoverability, the positive claim's single appearance on a linked open question, suppression after settlement or item closure, cross-project isolation, dangling links, older records and JSON compatibility. Cover both hook injection and the canonical skill's startup instructions. Compare text and JSON goldens at the CLI boundary.
