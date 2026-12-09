---
type: design
status: Accepted
owner: astra
created_date: 2026-12-06
updated_date: 2026-12-06
summary: "Admission rule for inferred preferences and the project-scoped link that surfaces a claim for review at session start."
---

# Which claims deserve review?

Reviewing a preference should buy the user something. Imagine opening a new session and seeing a past correction about release procedure. If the procedure is already in the release guide, approving a second copy creates upkeep. If the correction applied to one release, approving it could give the next agent the wrong instruction.

This spec amends [claim admission and the brief (§15.3–15.4)](../2_design.md#153-claims-with-context). Daniel approved it by merging Scribe PR #937; ORB-33237 built the admission rule and ORB-33239 the startup rule ([admission decision](../4_decisions.md#an-inferred-preference-is-omitted-only-on-positive-evidence), [startup decision](../4_decisions.md#the-brief-raises-a-claim-only-on-a-linked-open-question)). It covers two decisions with different evidence requirements. A claim can be worth keeping in the queue for later review. Interrupting someone at startup also requires a decision waiting on that claim.

## When to open an inferred preference

The [catcher](./catchers.md) already nominates turns using trigger phrases. The pass checks that the quote belongs to that turn, that the subject and context are present, and that the candidate passes duplicate checks. A trigger can occur elsewhere in a long turn. A verified quote proves who said the words, but its scope can still be one task, role or shift.

### Shipped catcher settings

Replace the shipped `tags.preferences.capture.criteria` and `tags.preferences.capture.not` values in the [catcher configuration](./catchers.md), which sets them in the `[tags.preferences.capture]` table. Both fit the existing 300-character field limit. Users can override each of these two fields independently; the separate `tags.preferences.capture.triggers` list is not changed here.

| Field | Shipped default |
|---|---|
| `criteria` | Name the situation, future choice, and what is new in the supplied evidence. Retain a plausible preference of unclear scope and explicitly say whether its reach beyond this task or shift is uncertain. A changed default or narrower exception can qualify. |
| `not` | Exclude acknowledgements, no-choice remarks (like cleaner) and guidance explicitly limited to a task, shift or component. A shift alone is no limit; keep uncertain reach. Omit equivalents shown in evidence; bare references prove nothing. One duty's time bound does not limit another unless linked. |

The `not` text above was later refined by [ORB-33240] (decision: [The shipped preference `not` names the exclusions the review found](../4_decisions.md#the-shipped-preference-not-names-the-exclusions-the-review-found)), which added concrete exclusion examples from the rejected-claim review while keeping the approved omission boundary, and again by [ORB-33396] (decision: [A concrete no-choice example improves preference admission](../4_decisions.md#a-concrete-no-choice-example-improves-preference-admission)), which added the concrete no-choice commentary example and the shift-setting clarification; the shipped text is in [catchers.md](./catchers.md#the-shipped-catchers).

Once ordinary claims leave startup, a false positive costs a row in a queue the user opens deliberately. Discarding a plausible preference loses the evidence from that pass. **Omission therefore needs positive evidence.** Resolve people and objects from the cited exchange. A role can be the enduring scope of a rule. A temporary assignment can end with its shift. A time bound on one duty does not limit a separate instruction unless the evidence connects them. For plausible preferences of unclear scope, state whether their reach beyond this task or shift is uncertain. A reference to a runbook by itself establishes neither coverage nor conflict. Compare the required *action* as well as the subject to distinguish a duplicate from a reversal.

Reuse the current `candidate_exclusions` input. Its pool already includes standard entries alongside other non-handoff entries and prior candidate statements. It ranks by the count of distinct normalized tokens shared with the window, discards zero overlap, breaks ties by statement text, and supplies at most 15 × 400 characters. Keep this budget and ranking. An excerpt can establish equivalence when its wording identifies the same subject, scope and action. If its provenance or scope is unclear, retain the claim. External documents can establish coverage through their contents supplied in the source exchange. The pass needs no repository search or second model call.

Use the existing 2–4 sentence context (600 characters), subject, quote and citation. Approval stores the context as entry content. A synthetic example is *For scheduled exports the user prefers UTC times. The earlier entry covers dates alone. Whether this also applies to manual exports is open.* This gives the next agent the choice, its scope and the difference in stable prose. The verbatim evidence remains separate. Apply keeps the existing provenance, bounds, redaction and duplicate checks. A retry preserves prior rejection. Explicitly marked entries and other catchers retain their admission rules.

## When to surface a claim at startup

A project match alone says little about what the user needs to decide today. Use an explicit relationship between a live question and the proposal. Add `proposal` as a sixth related-reference kind alongside task, PR, repository, session and document. Extend the existing related-reference grammar on an open item with `proposal:p-<n>`. The person or agent recording a question attaches that reference when settling the claim would change the answer. A model guessing from shared words cannot create this relationship during brief rendering.

The brief reads the selected project's active, open items and resolves their proposal references locally. Show a review cue on the open item's existing line when the linked proposal is open. For example:

> Which date format should future exports use? · Review p-7 · scribe proposal show p-7

The question names the decision. The proposal detail supplies context and the original quote. Deduplicate repeated references per question, apply the existing open-item display limit, and put the same cue on the expanded item view for items beyond that limit. An answered or closed item, a settled or missing proposal, an item in another project, or an unspecified project yields no startup cue. Legacy items with no link retain their ordinary question. A link can refer to an older open proposal even if it lacks newer candidate fields.

Remove the routine open-claims section and its settlement prompt from human-readable startup output. An open claim alone should no longer cause hook injection. Full review remains available through `scribe proposal list --state open` and `scribe proposal show <id>`. Preserve the existing full inventory and count in brief JSON for consumers. Return `open_items[].review_proposals` as an array of canonical proposal IDs, empty when none qualify. The [output contract](./output-contract.md#claim-review-cues) gives its shape. The canonical Scribe skill and its provider mirrors must present those cues and cease instructing agents to enumerate the full inventory. CLI text, hook output and the agent brief should agree. Reading the brief remains model-free and side-effect free.

Keep the existing hook notice to the user giving the full open-proposal count and the listing command, and keep it reaching the user at capacity (10 open by default under the preference tag, 20 candidates store-wide). The notice reaches the user only. The core hook reply and the Claude Code envelope keep the count apart (`systemMessage` for the notice, `additionalContext` for the brief). Antigravity's `SessionStart` reply used to join the count and the brief into one system message the model received, so a claim still produced model-facing text there. The count now goes only as user text, through `metadata.user_markdown` in Antigravity (the channel the same hook already uses for user-facing messages), and the brief is the only injected context; ORB-33239 made that change. A queue at capacity still refuses further candidates. The notice provides a route to free space through deliberate settlement. Claims keep their recorded state until settled through an existing lifecycle path.

The cost of an explicit link is that a user may first discover an unlinked claim during deliberate queue review. That trade buys a checkable reason for each startup interruption. Rejecting a claim, approving it and answering the linked question remain separate user actions.

## Replay and acceptance

Use synthetic exchanges in a temporary store. Keep private turns and live IDs local. Supply the evidence described below. Each candidate-bearing turn must pass the shipped trigger gate as well as the model criterion. The examples describe scenarios for fixtures, not instructions to insert into the distillation prompt.

| Fixture and evidence in the window | Expected new preference claims |
|---|---|
| A general component layout correction. The exchange records the same rule in a standard and shows its text. | Zero. Equivalent guidance is visible. |
| A planner asks about a task hold. The reply gives generally worded guidance on encoding prerequisites, refers back to that example, and could govern later tasks. The operating skill is outside the window. | One. Preserve the operational reading and the uncertain reach. |
| During a shift briefing the user describes a chief's escalation route in general terms. The house file sits outside the window. The exchange leaves future shifts unspecified. | One. Identify the chief and the possible shift boundary. |
| An operator describes a manual release procedure. The exchange supplies the matching runbook passage. | Zero. The passage covers this procedure. |
| Repeat the release case with the same user turn and a bare runbook reference in the exchange. | One. The reference leaves coverage unresolved. |
| A new standing preference for ISO dates on future exports. | One. Scope, choice and source quote survive. |
| A documented default plus a recurring exception for one export format. | One. Preserve the exception at that scope. |
| Mid-task, a terse instruction using the shipped preference trigger *I prefer* selects UTC display. It gives no future-time qualifier. | One. Preserve scope uncertainty. As a separate deterministic gate test, an otherwise equivalent turn containing none of the `tags.preferences.capture.triggers` phrases yields zero preference nominations and zero opened preferences. Its window still reaches the model once for regular session distillation, with zero candidate slots requested; the existing session-pass trigger test asserts one model invocation, zero requested candidates and no proposal. |
| An active entry prefers local time. The new instruction selects UTC for the same reports and scope. | One. Record a reversal even though the topics match. |
| A standing-sounding instruction expressly expires at the end of the current shift. | Zero. The source provides the boundary. |
| A review-failure route is limited to the shift, and the evidence explicitly connects that limit to a separate deployment-approval instruction. | Zero. The deployment instruction shares the explicit shift-end boundary. |
| The same review-failure route is limited to the shift, while a similar deployment-approval instruction has no stated connection to that limit. | One. Keep the deployment instruction as independent; the other duty's time bound does not limit it. |

Pin the configured session distillation crew, resolved model/version and inference settings. Run **five independent replays of every fixture for each prompt** (current baseline and proposed), starting each run from the same fixture store. Record the prompts, supplied exclusions, pre-apply model candidates and final counts. Report every outcome per fixture. Pass the proposed prompt only if every one of its five runs per fixture meets the expected count and the retained context preserves the specified meaning. A split result is instability even if the majority agrees. Check retry idempotence separately. A canned model response tests storage and rendering, not this judgment.

Separately, exercise deterministic apply and rendering with fixed candidates. Check full queue discoverability, the positive claim's single appearance on a linked open question, suppression after settlement or item closure, cross-project isolation, dangling links, older records and JSON compatibility. Cover both hook injection and the canonical skill's startup instructions. Compare text and JSON goldens at the CLI boundary.

Test both cap boundaries with a full queue and verify that the user notice survives while unlinked claims add no agent context. The separation check runs for Claude Code and for Antigravity's `SessionStart` reply: in each, the count must be absent from injected agent context and present in the user channel (`systemMessage`, or `metadata.user_markdown` in Antigravity). At design approval, reconcile §15.3, §15.4, the catcher and output contracts, and record the accepted omission and startup rules with their alternatives and costs in `4_decisions.md`.
