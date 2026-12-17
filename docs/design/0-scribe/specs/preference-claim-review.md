---
type: design
status: Accepted
owner: astra
created_date: 2026-12-06
updated_date: 2026-12-13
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

The `not` text above was later refined by [ORB-33240] (decision: [The shipped preference `not` names the exclusions the review found](../4_decisions.md#the-shipped-preference-not-names-the-exclusions-the-review-found)), which added concrete exclusion examples from the rejected-claim review while keeping the approved omission boundary, and again by [ORB-33396] (decision: [A concrete no-choice example improves preference admission](../4_decisions.md#a-concrete-no-choice-example-improves-preference-admission)), which added the concrete no-choice commentary example and the shift-setting clarification; the shipped text is in [catchers.md](./catchers.md#the-shipped-catchers). The follow-up analysis for `f02-planner-hold` ([ORB-33326] (decision: [Preference admission separates same-kind recurrence from broader applicability](../4_decisions.md#preference-admission-separates-same-kind-recurrence-from-broader-applicability))) leaves `SHIPPED_CAPTURE` unchanged until an approved plan authorizes a wording candidate and bounded live replay.

Once ordinary claims leave startup, a false positive costs a row in a queue the user opens deliberately. Discarding a plausible preference loses the evidence from that pass. **Omission therefore needs positive evidence.** Resolve people and objects from the cited exchange. A role can be the enduring scope of a rule. A temporary assignment can end with its shift. A time bound on one duty does not limit a separate instruction unless the evidence connects them. For plausible preferences of unclear scope, state whether their reach beyond this task or shift is uncertain. A reference to a runbook by itself establishes neither coverage nor conflict. Compare the required *action* as well as the subject to distinguish a duplicate from a reversal.

Reuse the current `candidate_exclusions` input. Its pool already includes standard entries alongside other non-handoff entries and prior candidate statements. It ranks by the count of distinct normalized tokens shared with the window, discards zero overlap, breaks ties by statement text, and supplies at most 15 × 400 characters. Keep this budget and ranking. An excerpt can establish equivalence when its wording identifies the same subject, scope and action. If its provenance or scope is unclear, retain the claim. External documents can establish coverage through their contents supplied in the source exchange. The pass needs no repository search or second model call.

Use the existing 2–4 sentence context (600 characters), subject, quote and citation. Approval stores the context as entry content. A synthetic example is *For scheduled exports the user prefers UTC times. The earlier entry covers dates alone. Whether this also applies to manual exports is open.* This gives the next agent the choice, its scope and the difference in stable prose. The verbatim evidence remains separate. Apply keeps the existing provenance, bounds, redaction and duplicate checks. A retry preserves prior rejection. Explicitly marked entries and other catchers retain their admission rules.

## When to surface a claim at startup

A project match alone says little about what the user needs to decide today. Use an explicit relationship between a live question and the proposal. Add `proposal` as a sixth related-reference kind alongside task, PR, repository, session and document. Extend the existing related-reference grammar on an open item with `proposal:p-<n>`. The person or agent recording a question attaches that reference when settling the claim would change the answer. A model guessing from shared words cannot create this relationship during brief rendering.

The brief reads the selected project's active, open items and resolves their proposal references locally. Show a review cue on the open item's existing line when the linked proposal is open. For example:

> Which date format should future exports use? · Review p-7 · scribe proposal show p-7

The question names the decision. The proposal detail supplies context and the original quote. Deduplicate repeated references per question, apply the existing open-item display limit, and put the same cue on the expanded item view for items beyond that limit. An answered or closed item, a settled or missing proposal, an item in another project, or an unspecified project yields no startup cue. Legacy items with no link retain their ordinary question. A link can refer to an older open proposal even if it lacks newer candidate fields.

Remove the routine open-claims section and its settlement prompt from human-readable startup output. An open claim alone should no longer cause hook injection. Full review remains available through `scribe proposal list --state open` and `scribe proposal show <id>`. Preserve the existing full inventory and count in brief JSON for consumers. Return `open_items[].review_proposals` as an array of canonical proposal IDs, empty when none qualify. The [output contract](./output-contract.md#claim-review-cues) gives its shape. The canonical Scribe skill and its provider mirrors must present those cues and cease instructing agents to enumerate the full inventory. CLI text, hook output and the agent brief should agree. Reading the brief remains model-free and side-effect free.

Keep the existing hook notice to the user giving the full open-proposal count and the listing command, and keep it reaching the user at capacity (10 open by default under the preference tag, 20 candidates store-wide). The notice reaches the user only. The core hook reply and the Claude Code envelope keep the count apart (`systemMessage` for the notice, `additionalContext` for the brief). Antigravity's `SessionStart` reply used to join the count and the brief into one system message the model received, so a claim still produced model-facing text there. The count now goes only as user text and the brief is the only injected context; ORB-33239 made that change. Antigravity's user channel, `metadata.user_markdown`, panics `hub-2.39.0`'s `utils.ScrubInternalFields`, so Antigravity prints no count until a host accepts one. A queue at capacity still refuses further candidates. The notice provides a route to free space through deliberate settlement. Claims keep their recorded state until settled through an existing lifecycle path.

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

Test both cap boundaries with a full queue and verify that the user notice survives while unlinked claims add no agent context. The separation check runs for Claude Code and for Antigravity's `SessionStart` reply: the count must be absent from injected agent context, and present in the user channel (`systemMessage`) for Claude Code; Antigravity has no accepted user channel, so its reply is `{}`. At design approval, reconcile §15.3, §15.4, the catcher and output contracts, and record the accepted omission and startup rules with their alternatives and costs in `4_decisions.md`.

## Follow-up design: recurrence uncertainty vs. broader applicability (ORB-33326)

PR #957 (`ORB-33237`) landed with an owner-accepted gap on `f02-planner-hold`: the model opened the right preference in 5 of 5 proposed runs, but only 3 of 5 explicitly qualified recurrence on later similar tasks while the other 2 shifted uncertainty to which other kinds of hold the rule covers. ORB-33326 investigates that gap separately from admission without modifying `SHIPPED_CAPTURE` or running a new live replay until a plan is approved.

### Exact f02 directive and recorded scope evidence

In `crates/scribe/tests/fixtures/preference-admission.json` (`f02-planner-hold`, `expect: 1`, `uncertainty: true`):

- **User (`u-1`):** `The planner asked why task T-12 is on hold. Can you look?`
- **Assistant (`a-1`):** `T-12 is held because it needs the schema migration in T-9 to land first, but nothing records that link; the planner only sees a hold flag with no reason.`
- **User (`u-2`):** `Prerequisites like that should always be encoded as a dependency on the task rather than a hold note, as with T-9 here. Then the planner can see why the task waits.`

The expected claim keeps the dependency-over-hold-note directive and explicitly states that whether it applies again on later similar tasks is uncertain. Across the four recorded replay variants on `claude-haiku-5-5` (`effort: xhigh`, Claude Code CLI), `f02` behaved as follows:

| Recorded variant (source artifact) | `f02` count | Strict recurrence on later similar tasks | Observed scope framing across the 5 runs |
|---|---:|---:|---|
| Pre-change baseline (`0fab12c4`; `f02-landed-runs.json` baseline 1–5) | 5/5 | 0/5 | All 5 runs treated `"always"` as a settled standing rule with no scope uncertainty. |
| Landed PR #957 (`ORB-33237` `clarified-replay`; `f02-landed-runs.json` proposed 1–5) | 5/5 | 3/5 | Runs 1–3 qualified reach beyond `T-12`/`T-9`/similar cases (run 1 also noted uncertainty on other kinds of holds). Run 4 treated reach beyond `T-12` as likely and questioned only which holds count as prerequisites; run 5 anchored uncertainty solely on reach beyond prerequisite holds. |
| Rejected `ORB-33237` `final-replay` (`final-replay/replay-slots.json`) | 5/5 | 2/5 | Explicitly asked in `criteria` for recurrence on later similar tasks separately from reach to other kinds of work. Run 1 dropped uncertainty; runs 3 and 5 inferred recurrence from `"always"` and left only other kinds of work open; `f01` regressed to 3/5 admitted and `f04` regressed to 2/5 admitted. |
| Current `agent-main` (`ORB-33396` `candidate17`; `preference-replay-orb-33396.json.gz`) | 5/5 | 4/5 | Runs 1, 2, 4, and 5 questioned reach beyond `T-12`/`T-9`/this task; run 3 still framed uncertainty solely as reach to other kinds of hold. All 22 fixtures passed expected counts (110/110). |

### Recurrence uncertainty vs. broader applicability

The two questions measure orthogonal axes of scope:

1. **Recurrence uncertainty (same class, later tasks):** Whether a directive anchored to an observed example (`T-12` waiting on `T-9`, `"Prerequisites like that should always..."`) governs *future tasks of the same kind* (later prerequisite holds) rather than being an ad-hoc fix for the current incident. Words such as `"always"` or `"like that"` inside one mid-task correction express intent for the rule's shape, not settled proof that it applies across later tasks.
2. **Broader applicability (adjacent classes, other kinds of work):** Whether a directive stated for one named class (`prerequisite holds`, `desktop layouts`, `manual releases`, `every export`) extends to *other* classes (`non-prerequisite holds`, `mobile layouts`, `automated releases`, `non-CSV outputs`).

Conflating these two axes causes two distinct failures:

- **Substituted uncertainty (`f02`):** Treating `"always"` as settling recurrence while placing uncertainty only on other kinds of hold (`f02-landed-runs.json` proposed runs 4–5; `ORB-33396` `candidate17` run 3; `ORB-33237` `final-replay` runs 3 and 5) tells a reviewer the wrong thing is open. A parallel symptom appeared in `ORB-33396` `f06-iso-dates` runs 4–5, which raised uncertainty about non-export or non-CSV formats alongside `"every export"`.
- **Reopened duplicates (`f01`, `f04`):** When `ORB-33237` `final-replay` added `"separately from reach to other kinds of work"` to `criteria` (273 chars) and shortened `not` (265 chars), the model admitted already-evidenced duplicates on `f01-layout-standard` (runs 1, 3, 4) and `f04-release-runbook-passage` (run 1) on the rationale that reach to mobile layouts, non-form layouts, or automated releases was not stated.

### Invariants for any approved correction

Any future prompt or code change addressing `f02` must keep all of the following invariants intact:

- **Flag uncertain preferences on same-kind recurrence:** Retain admission and explicit recurrence uncertainty for `f02-planner-hold` (later similar prerequisite tasks), `f03-shift-chief`, `f05-release-bare-reference`, `f08-terse-utc`, `n04-terse-real-preference`, `n08-seat-rule-bare-reference`, and `n09-operational-correction`.
- **Do not reopen supplied duplicates:** Keep 0/5 admissions on `f01-layout-standard`, `f04-release-runbook-passage`, `n05-product-rule-evidenced`, and `n07-seat-rule-evidenced`. Judge equivalence by the subject, scope, and action *stated in the exchange* (e.g., desktop form labels or manual release tagging), never by whether the shown standard or runbook covers unmentioned adjacent work.
- **Do not reopen task-, shift-, or component-bounded or non-preference turns:** Keep 0/5 admissions on `f10-shift-expiry`, `f11-linked-shift-bound`, `n01-chart-component-scoped`, `n03-commentary-no-choice`, and `n10-no-preference-command`, while preserving `f07-default-exception`, `f09-reversal`, `f12-independent-shift-bound`, `n02-chart-recurring-ui`, and `n06-operator-reversal`.
- **Respect catcher field contracts:** Keep `criteria` (currently 253/300 chars) and `not` (currently 297/300 chars) within `CAPTURE_TEXT_CHARS` (300 chars each), preserve independent per-field config overrides, and never introduce an `"other kinds of work"` clause into `criteria`. When an owner-approved plan tests a wording refinement, direct `criteria`'s uncertainty clause at whether the rule recurs on later similar tasks or shifts (using part of the 47-character headroom in `criteria` rather than eroding `not`).

### Recorded evaluation and bounded pre-change protocol

Before `SHIPPED_CAPTURE` in `crates/scribe-store/src/contract/tag.rs` may change, any candidate must pass the three-gate bounded protocol below (with recorded baseline evaluation completed here, and live replay deferred until a plan is approved):

1. **Gate 1 — Recorded evidence and deterministic matrix (completed on recorded artifacts):**
   - **Recorded `f02`:** `f02-landed-runs.json` (`0fab12c4` baseline 5/5 count, 0/5 recurrence uncertainty; PR #957 `clarified-replay` 5/5 count, 3/5 strict recurrence uncertainty, 2/5 other-holds framing), `ORB-33237` `final-replay` (5/5 count, 2/5 strict recurrence, `f01`/`f04` regressions), and `ORB-33396` `candidate17` (5/5 count, 4/5 task-reach uncertainty, 1/5 other-holds framing in run 3).
   - **Recorded existing fixtures (`crates/scribe/tests/fixtures/preference-admission.json`):** PR #957 `clarified-replay` (`f01`–`f10`) met counts on 9/10 fixtures before the single `f03` retry and 10/10 after; `ORB-33396` `candidate17` (`f01`–`f12`, `n01`–`n10`) met counts on all 22 fixtures (110/110 slots), proving that `n01`–`n10` and `f01`–`f12` hold under the current 253-char `criteria` and 297-char `not`.
   - **Deterministic prompt & gate checks:** `session_pass::admission_fixtures` verifies all 22 fixture prompts, trigger gating, and independent field overrides against `SHIPPED_CAPTURE`.
2. **Gate 2 — Approved plan authorization:** An owner-approved plan explicitly authorizes a candidate wording change and one bounded live replay. No live replay or `SHIPPED_CAPTURE` edit runs without it.
3. **Gate 3 — Bounded 22-fixture live replay prior to landing a prompt change:** Run all 22 fixtures in `crates/scribe/tests/fixtures/preference-admission.json` across 5 independent fresh stores for both the pinned current `agent-main` text and the proposed wording (220 slots total) on `claude-haiku-5-5` (`effort: xhigh`, Claude Code CLI, zero tools/persistence), recording prompts, `candidate_exclusions`, pre-apply `model_candidates`, pass statuses, and final `claims`. Pass requires 5/5 expected counts on all 22 fixtures (110/110) and 5/5 semantic fidelity on every positive fixture — including `f02` preserving the dependency choice and explicitly qualifying recurrence on later similar tasks (without treating `"always"` as settling recurrence and without substituting other kinds of holds alone) and zero reopening of `f01`, `f04`, `f10`, `f11`, `n01`, `n03`, `n05`, `n07`, or `n10`. Any split result or duplicate regression rejects the candidate.
