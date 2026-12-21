---
type: design
status: Draft
owner: neon
created_date: 2026-12-18
updated_date: 2026-12-21
summary: "Proposed explicit, confined model ranking for Scribe search, with local citation verification, a fixed evaluation suite, and the earlier embedding alternative."
---

# Spec: Paraphrase recall for `scribe search`

> **Status: Draft.** Daniel approved adding tool-free paraphrase lookup and suggested considering `cw-sandbox`. The [current approval checklist](#approval-checklist) records the remaining decisions. [ORB-39978] tracks the design review and [ORB-39977] tracks implementation. The earlier [ORB-38135] draft supplies the lexical evidence and the benchmark.

- [Tool-free model lookup](#tool-free-model-lookup)
- [Approval checklist](#approval-checklist)
- [Search contract](#search-contract)
- [Entry selection and coverage](#entry-selection-and-coverage)
- [Local execution boundary](#local-execution-boundary)
- [Evidence before rollout](#evidence-before-rollout)
- [Delivery sequence](#delivery-sequence)
- [Earlier embedding proposal and shared benchmark](#earlier-embedding-proposal)

## Tool-free model lookup

The original option in open-item-71 used a direct hosted API and a cheap model to rank cached active entries, estimated at roughly 340 entries and 85,000 tokens at that point. It also proposed a BM25 shortlist of at most 50 session candidates, local ID and quotation checks, and model-free startup. Daniel’s 2026-12-20 answer approved adding the tool-free lookup and suggested `cw-sandbox`. The chief proposed local isolation in the handoff. The transport still needs an explicit decision.

### Approval checklist

| Decision | Options and recommendation |
| --- | --- |
| Transport | **Recommend local first.** A confined CPU model keeps queries and excerpts on the machine. It requires an installed runner and model, uses local CPU and memory, and may rank less well or start more slowly. A direct hosted API as proposed in open-item-71 can use a cheap, tool-free model without a local installation. It sends query and excerpts to a provider, requires consent and a provider data-handling decision, and depends on credentials, network availability and per-call charges. Configurable local or hosted transport adds a second boundary, testing matrix and data-routing choice. Defer dual transport until there is evidence it is needed. No automatic transport switch. |
| Invocation | **Recommend explicit `--paraphrase`.** Default interactive search could make paraphrases easier to find, but would incur model calls and latency on ordinary queries. Keep startup, brief, hooks and plugin readers model-free under either choice. |
| Cost and latency | **Recommend cold end-to-end p50 ≤ 2 s, p95 ≤ 5 s, with a 6 s deadline** on the reference Mac and Linux hosts. Local inference may consume up to 4 GiB peak RSS and have zero provider fees. If hosted transport is chosen, cap estimated charges at US$0.01 per call under the approved rate and abort before sending if the request exceeds it. Calibration may tighten these ceilings. A candidate that misses any approved ceiling fails. |
| Model ownership | **Recommend operator-managed installation.** The operator or a designated administrator installs the runner and weights out of band and controls the pins. Scribe opens the installed model on demand and never downloads one. A Scribe-managed installer would add a supply-chain and update surface that needs separate review. |

These are the decisions for the tool-free path. The current design delivery uses synthetic inputs, with no live private corpus transfer. The transport choice and any later hosted data policy require their own approval.

### Search contract

Under the recommended invocation, `scribe search --paraphrase` opts in for entries and sessions. The unflagged command uses existing lexical search. Explicit scope and visibility filtering happen in Scribe before inference. Session headers and segments enter from the existing BM25 shortlist, capped at 50 session units. Measure session candidate recall separately because reranking can improve the position of a retrieved unit only.

Only record text needed for ranking enters the request. It goes with an invocation-local opaque ID and the query, after the current redaction boundary. Preserve the existing tag, project, topic, date, group and kind checks. The first version confines model input to active, visible entries and sessions. `--include-hidden`, raw messages and memory use the existing lexical path, with an explicit lexical-fallback notice when paraphrase was requested.

Scribe opens a read snapshot, builds the request and closes the snapshot before inference. The fixed output schema contains a bounded ordered list of opaque IDs and nonempty verbatim excerpts, or an abstention. Treat every returned field as data. Reject unknown IDs, duplicates, ambiguous quotes, quotes missing from the supplied excerpt, malformed or oversized output and unsupported states. Re-open the store read-only before rendering and verify each accepted ID, eligible source revision, and exact quote against current scope. A forget, retirement, content change or access change during inference invalidates the affected response. Scribe constructs citations and renders trusted text from the store. It never displays arbitrary prose from the model. A valid quote proves the source text, and relevance still needs evaluation. Transport, sandbox, protocol and recheck failures fall back to lexical search with a bounded reason. Scribe records no prompt or result in audit, cache, history, model logs or the store.

### Entry selection and coverage

1. Enumerate active entries visible within the explicit request scope in the read snapshot. Order by durable creation time descending, with the canonical entry ID in ascending byte order as the tie-breaker. Query tokens, snippet matches and model scores play no part in admission. Identical eligible snapshots yield the same selected IDs and order for any query in that scope.
2. Keep the longest prefix that fits both 384 entries and a 96 KiB entry array. Each entry contributes its existing redacted search text, beginning at the first byte and ending at the last whole UTF-8 character within 512 bytes, plus its opaque ID. Serialize compact UTF-8 JSON with exact escaping and count the complete array, including brackets, delimiters and keys. Stop at the first record that would overflow. Session candidates have a separate 24 KiB array, the same excerpt limit, and the existing BM25 order and limit of 50. The session shortlist cannot consume entry capacity.
3. Bound the query to 1 KiB of UTF-8 before serialization, the complete request to 128 KiB, and output to 4 KiB and 512 model tokens. Validate the chosen runner’s real tokenizer with its framing and output reserve before inference. Overlong queries or requests that do not fit intact use lexical fallback. The request assembly must return the same admission decisions independent of store iteration order.
4. Report eligible, submitted and omitted entry counts, excerpt truncation count, and a separate session-shortlist coverage indicator. Use a readable notice and additive structured fields. A response with omissions or clipped excerpts has partial coverage even when it finds useful matches. Older entries may fall outside the cap, so the notice should make narrowing the explicit scope discoverable. If the model abstains under partial coverage, say it found no match in the submitted excerpts and offer the ordinary lexical results. A full-entry coverage indicator means every eligible entry was examined in full. Session coverage remains bounded to the shortlist.

### Local execution boundary

Use a separately installed, pinned local inference executable and model assets. Scribe’s search application prepares and verifies the request. A narrow composition adapter launches one child with `cw-sandbox`, supervises deadline, output limits and process cleanup with `cw-supervise`, and exchanges data over stdin and stdout. Keep shell and agent executors out of the transport. The child gets no tool definitions, credentials, broker or arbitrary file paths, and request data never becomes arguments or policy. Verify a small local model and its assets before invocation. Capture no child diagnostics containing query or corpus text.

- **Linux.** Use Bubblewrap’s empty-root plan with a private network namespace and sealed root. Bind the executable, loader assets, and model weights read-only. A host-read-only plan exposes too much read access for this boundary. Landlock’s TCP restriction alone is insufficient for the requested network isolation.
- **macOS.** Use a deny-default Seatbelt profile, allow precisely the executable and required read-only runtime/model paths, preserve an empty environment and apply `Network::None`. Use CPU-only inference initially, with the existing deny-default device and service allowances. A host that cannot apply the policy uses lexical fallback.
- **Both.** Only the operator or designated administrator may change the installed assets and pins. Verify the opened executable and model bytes bound or launched by the adapter. Where launch is path-only, require an OS-enforced immutable install tree, including its ancestors and loader assets, for the lifetime of validation and execution. If the adapter cannot establish that identity on a host, use lexical fallback. Give the child no writable filesystem or inherited descriptors beyond the documented standard I/O pipes, disable core dumps and runtime caches, and supervise its lifetime. A timeout aborts inference, and an unavailable sandbox prevents launch.

The reviewed Satellites source `017aae726370374928e4ba907498a960319e591e` exposes both profiles. Its existing macOS enforcement suite passed all 16 tests with `CW_SANDBOX_REQUIRE_SEATBELT=1`, including denied network, selected environment and path rules. This verifies that the library can apply Seatbelt on the test host. Linux native validation of the Scribe profile and cross-platform tests of the actual adapter remain implementation gates. Pin a supported `cw-sandbox` revision and verify dependency availability before integrating it.

For a local prototype, evaluate a CPU build of `llama.cpp` with a pinned, quantized Qwen2.5-1.5B-Instruct candidate. Qualify it on the reference hosts with at least 8 GiB RAM and verify its exact usable context length with the shipped tokenizer and prompt framing. Drop the candidate if it cannot fit the scale cases with output reserve, honor the approved resource ceiling, or clear the recall and safety gates.

Before a runtime change lands, record the selected transport and approved invocation in §6.2/§6.8, the overview and the model-boundary decision in `4_decisions.md`. Keep the approved exception in the composition adapter and preserve the existing guards elsewhere.

### Evidence before rollout

Reuse the fixture, exact source IDs, lexical baselines and independent calibration and acceptance sets from [§7](#7-evaluation-specification). Recompute the model-free baseline at the pinned candidate revision. The four positive calibration queries provide limited coverage. Expand them with disjoint synthetic queries before prompt selection. Tune the prompt and any tighter limits on calibration only. Freeze the executable, model, framing, cap settings and shortlist rules before the held-out run. Report Recall@1 and Recall@5, MRR@5, absent-topic results, candidate recall before reranking, exact citation rate, fallback results, bytes, tokens, latency and cost. Apply the recall and lexical-control bars in §7.4 and require abstention or lexical weak match on all six absent-topic cases. Measure cold invocation alongside lexical search against the approved ceilings in the checklist.

Use generated synthetic catalogs for the scale acceptance below. Pin the generator, seed, query texts and labeled IDs before running the model. Use new zero-overlap request–target pairs disjoint from both the small fixture and all calibration sets. In each case permute the store input order and rerun selection with zero-overlap and unrelated query text. Candidate IDs and order must match.

| Scale case | Required result |
| --- | --- |
| 340 short eligible entries | All 340 enter the request, including zero-overlap targets at the newest, middle and oldest positions. Report full entry coverage. Rank and verify the admitted synthetic targets against the same zero-overlap recall bars as §7.4. |
| 430 short eligible entries | Admit exactly 384 entries and report 46 omitted. Put independently labeled zero-overlap targets on both sides of the boundary. Record the admitted target in candidate recall and classify the omitted target as a selection miss. An omitted target cannot appear in a model citation. Test the boundary’s equal-timestamp ordering. |
| 340 long eligible entries | Use 512-byte excerpts with JSON escapes and multibyte characters. The byte budget must bind before the count cap. Check the exact encoded size and next-record overflow, UTF-8 validity, excerpt truncation count, selected and omitted counts, and a zero-overlap target on each side of the boundary. |
| Abstention with incomplete coverage | Under either cap, the structured result and human notice disclose partial coverage and omitted entries. Verify that lexical fallback remains available and that an abstention makes no claim about omitted entries. |

Report candidate recall over the full labeled set and ranking recall conditional on admission. The first measures coverage loss, including the deliberately omitted targets. The second measures ranking quality. Require each admission and disclosure check above, including scope exclusion before the cap is applied.

Require zero leaked or invalid citations, read-only and revocation coverage, deterministic fail-closed fixtures and clean native Scribe gates. Return any live-store acceptance to the operator or a separately authorized local run, with aggregates only. A paraphrase result is a candidate for a reader. It cannot identify two catalog subjects, create an assertion, widen scope, or pass the context catalog’s [§6 evidence gates](../../context-catalog/2_design.md#6-prove-each-layer-before-building-the-next), tracked separately by [ORB-39979].

### Delivery sequence

1. Approve the checklist and prove the selected transport with synthetic data. For local execution, require native macOS and Linux isolation checks.
2. Build a bounded read-only path with a fake ranker first. Verify scope, byte-exact citations, candidate caps and fallback, then connect the approved model. Run the frozen benchmark and record the decision.
3. Route the exact runtime revision and test evidence to an independent security advisor before landing. Rollout, deployment and release follow separate operator authorization.

## Earlier embedding proposal

The remaining sections preserve the embedding alternative and the reproducible evaluation specification. The original draft would fuse BM25 with locally computed, persisted embeddings of entries and session units using weighted Reciprocal Rank Fusion (RRF). Sections 2–6 and 8–9 are historical design material. Section 7 supplies the shared fixture and retrieval metrics. The current checklist supplies the transport, invocation and runtime limits.

**Contents**

- [1. Why This Exists](#1-why-this-exists)
- [2. Recommended Approach](#2-recommended-approach)
- [3. Alternatives Considered](#3-alternatives-considered)
- [4. Reconciling with §6's No-Model-Call Rule and Prior Decisions](#4-reconciling-with-6s-no-model-call-rule-and-prior-decisions)
- [5. Storage in `scribe.db`, Build, Refresh, and Privacy](#5-storage-in-scribedb-build-refresh-and-privacy)
- [6. Latency Budget](#6-latency-budget)
- [7. Evaluation Specification](#7-evaluation-specification)
- [8. Staged Delivery Plan](#8-staged-delivery-plan)
- [9. Historical Embedding Choices](#9-historical-embedding-choices)
- [10. Task References](#10-task-references)

## 1. Why This Exists

`scribe search` ([2_design.md §6.2](../2_design.md#62-retrieval-model-free), [§6.8](../2_design.md#68-scribe-search)) tokenizes queries and records by lowercasing, splitting on non-alphanumerics, dropping stopwords and words under three characters, and stripping light suffixes (`-ing`, `-ed`, `-es`, `-s`, final `-e`). It ranks records with in-memory BM25 over that vocabulary.

In the 2026-12-17 live-store search-quality evaluation (29 queries over 238 active entries and 1,950 session segments; median latency 60 ms), lexical search surfaced four defects. Three are already fixed:

- Query words matching a project or topic now boost rather than silently filter ([ORB-38132]).
- The `scribe` skill defaults lookups to `--limit 5` to cut token overhead ([ORB-38134]).
- Search reports per-hit `term_coverage` and a top-level `weak_match` verdict ([ORB-38136]).
- Each session collapses to its highest-scoring unit, and session units weigh `0.5×` against `1.0×` agent entries and `1.5×` user entries ([ORB-38137]).

The fourth defect remains: **zero-overlap paraphrase failure**. In the 2026-12-17 evaluation, paraphrased queries placed the target record in the top 5 in **1 of 9 cases**, and the lone hit shared stems with the record. True zero-overlap paraphrases scored **0 of 8**:

- `"keep secret files off the screen"` misses a preference prohibiting printing `~/.zprofile` (zero shared stems).
- `"which cheap model watches the squad"` misses a decision pinning the sentry role to Haiku (zero shared stems).

Neither a human operator typing from memory nor an agent asking in the problem's phrasing reliably reuses the exact words stored months earlier. [2_design.md §15.12](../2_design.md#1512-limits-and-what-is-not-built-until-seen) and [3_vision.md §2](../3_vision.md#2-open-questions) (item 3) deferred retrieval beyond BM25 until real paraphrase misses appeared; the 2026-12-17 evaluation supplies that evidence.

## 2. Recommended Approach

**Recommendation:** Persist local dense embeddings for entries, session headers, and session segments in `scribe.db`, and fuse cosine similarity with existing BM25 rankings using weighted Reciprocal Rank Fusion (RRF), behind a model-agnostic `Embedder` port gated by an offline Stage 0 benchmark.

### 2.1 Why this architecture

Under the [Constellation principles](../../../standards/principles/principles.md):

- **CP-1 (Integrity and privacy):** The proposed embedding and search path runs locally and offline over already-redacted text; `scribe search` adds no external API call or model transmission. The separate, opted-in session-pass workflow can send a bounded, redacted request, including relevant existing statements, to its configured Orbit activity. The encoder returns only ranking vectors, so it cannot generate or misquote displayed text. SQLite triggers delete forgotten records' vectors inside the `Store::write` transaction; `PRAGMA secure_delete = ON` scrubs the committed page image, which WAL mode writes to `scribe.db-wal`. Commit makes the deletion visible to new readers, while a successful post-commit `WAL TRUNCATE` checkpoint physically removes older page images from the main file and WAL once concurrent readers release (§5.3).
- **CP-2 (Explore, then shape):** Separating a narrow `Embedder` trait (`text -> Vec<f32>`) from generation-tagged `unit_embeddings` and fusion (`weighted_rrf`) fixes the durable boundaries while letting Stage 0 measure which concrete model best clears the recall and latency bars.
- **CP-3 (One way to do a thing):** Human terminal queries and agent shell queries run one deterministic search path with one set of flags and filters.
- **CP-4 (Frugal, never cheap):** Zero marginal API cost per query or write; no multi-turn agent search loops that burn thousands of reasoning tokens per miss.
- **CP-5 (Evidence over expectation):** No production runtime is merged until a concrete local model clears both the fixed synthetic eval and the live-store shadow eval within the latency ceiling.

### 2.2 Candidate local embedding runtimes (selected in Stage 0)

Every candidate MUST be MIT/Apache-2.0 licensed (`deny.toml`), run in-process on Linux (`x86_64`/`aarch64`) and macOS (`arm64`) with no C++ shared-library drift, and load pinned, SHA-256-verified weights from disk without network access during search:

| Candidate family | Concrete models to benchmark | Weights on disk | Expected cold query embed | Expected paraphrase strength | Main risk |
|---|---|---|---|---|---|
| **Static distilled token encoder (`model2vec`)** | `potion-base-32M` (512-d, `f16` mmap) or `potion-base-8M` (256-d) | ~16–64 MB (`mmap`, zero transformer layers) | 2–10 ms (pure Rust lookup + mean-pool; ~150 LoC, zero ML framework deps) | Strong on lexical/near synonyms; weaker on compositional or world-knowledge paraphrases (`~/.zprofile`, `Haiku`) | May miss the zero-overlap Recall@5 bar on terse records |
| **Compact quantized bi-encoder (pure-Rust `candle`)** | `snowflake-arctic-embed-xs` (22M params, 384-d) or `bge-small-en-v1.5` (33M params, 384-d), quantized (`q8_0`/INT8) | ~23–34 MB | 50–160 ms cold load + 10–25 ms query forward pass on CPU | Strong contextual/compositional recall across paraphrases | Cold process startup may push p50 near or above 150 ms; adds `candle` crate tree to `Cargo.lock` |

Weights are **never embedded in the `scribe` release binary**. They live as operator-installed files verified by pinned SHA-256 (configured via `[search.embeddings]` or under `<root>/models/<model-id>/`), keeping release binaries small and honoring `STD-01 §R28` root containment.

Stage 0 benchmarks both families against the fixed eval suite (§7). **Selection rule:** choose the fastest promising candidate using only the calibration split and latency budget (§7.4), then freeze its model, ranking and thresholds before one acceptance evaluation. The held-out bars decide whether that frozen candidate may ship; they do not choose between candidates. If it fails, a changed candidate requires a newly fixed, independent acceptance set. Surface a recall/latency trade-off to the operator before Stage 1.

### 2.3 Indexed unit scope (Phase 1)

Phase 1 embeds the exact units ranked by default `scribe search` (`crates/scribe-core/src/app/search/rule.rs`):

| Unit kind | Canonical text embedded | Rationale |
|---|---|---|
| `entry` | `"{tag}: {content}"` + optional `"\n{quote}"` (never `forgotten`) | Core target of paraphrase recall; short, high-signal records. |
| `session_header` | `"{title}\n{summary}\n{goals}\n{next}"` | Covers high-level session intent and outcomes. |
| `session_segment` | `"{heading}\n{text}"` | Captures mid-session decisions and discussions. |

**Deferred out of Phase 1:**

- `--kind message` (stored transcript turns): orders of magnitude larger, already served by `messages_fts` and `messages_fts_stemmed` (Porter stemmer), and explicitly deferred in [2_design.md §15.12](../2_design.md#1512-limits-and-what-is-not-built-until-seen).
- `--kind memory` (`now/`, `milestones/`, `memory_history`): small, separately filtered corpus; can reuse the same `Embedder` later if paraphrase misses appear there.
- `scribe context` ([context-catalog/2_design.md](../../context-catalog/2_design.md#32-anchor-by-rule)): remains independent; anchor linking stays exact and rule-based.

### 2.4 Ranking and weighted RRF fusion

Hybrid and forced/fallback lexical ranking share one structural pre-filter and visibility model, and apply Scribe's weighting multipliers in exactly one phase per mode:

1. **Structural pre-filter and forgotten exclusion (`STD-01 §R33`):** Build the filtered unit corpus $U_{\text{filt}}$ by applying explicit filters (`--kind`, `--tag`, `--project`, `--topic`, `--since`, `--until`, `--group`) and excluding all **forgotten** records (`EntryStatus::Forgotten` entries and sessions with `forgotten IS NOT NULL`) before either scorer runs. Forgotten records never enter BM25 corpus statistics, never enter semantic scoring, never count toward `hidden_matches` (even with `--include-hidden`), and never appear in results.
2. **Hidden entries, inactive sessions, BM25 statistics, and `hidden_matches`:** Hidden entries (`superseded`, `retired`) and inactive sessions (`!active`) that match the explicit filters **remain in $U_{\text{filt}}$ during scoring** in both hybrid and forced/fallback lexical search, matching pinned `app/search/rule.rs::search`:
   - **BM25 statistics ($N$, $\text{df}$, $\text{avgdl}$):** Computed over all units in $U_{\text{filt}}$ (visible and hidden/inactive alike, never forgotten), so `--include-hidden` never alters BM25 statistics or per-unit lexical scores.
   - **Visibility gating and `hidden_matches` notice:** After scoring $U_{\text{filt}}$, when `--include-hidden` is false, `hidden_matches` counts distinct hidden records (`superseded`/`retired` entries and inactive sessions) that matched in the lexical scorer ($\text{BM25} > 0$) in `lexical` mode, or in **at least one** modality ($\text{BM25} > 0$ or $s_{\text{sem}}(u) \ge \tau_{\min}$) in `hybrid` mode; stderr emits `<n> hidden record(s) also match: superseded or retired entries, or inactive sessions; --include-hidden shows them` when `hidden_matches > 0`. When `--include-hidden` is true, `hidden_matches = 0` and no notice is emitted. Hidden/inactive units are then removed when `!include_hidden` **before** per-modality session collapse, the semantic top-$M$ cap, 1-based rank assignment, fusion, and `--limit` truncation—so hidden records never leak into hits, shift visible ranks, or consume top-$M$ slots.

**Per-query mode selection and visibility-eligible candidates:** Define $U_{\text{vis}} = \{u \in U_{\text{filt}} : \texttt{include\_hidden} \lor \neg u.\texttt{hidden}\}$ after the structural filters and forgotten exclusion above. A current embedding is a row that passes the active-generation, source-text hash, and vector validation checks in §5.1. After the forced, unsupported-corpus, unconfigured-model, and unavailable-weights cases below, select `hybrid` only when at least one unit in this query's $U_{\text{vis}}$ has a current embedding; otherwise select `lexical`. This decision is per filtered query corpus, never based on rows elsewhere in the active generation. Use the same $U_{\text{vis}}$ for semantic coverage. Thus hybrid mode always has a non-empty coverage denominator; an empty or hidden-only set with `--include-hidden` false falls back to lexical mode with null coverage. Hidden units still participate in BM25 corpus statistics and lexical hidden-match notices as described above.

3. **Lexical rank list ($L_{\text{lex}}$, unweighted in hybrid mode):** Compute raw unweighted BM25 over $U_{\text{filt}}$ (no `w_unit` multipliers). Keep units with raw $\text{BM25} > 0$, apply visibility retention (`include_hidden || !hidden`), collapse each session to its highest raw-BM25 unit, and assign 1-based rank $r_{\text{lex}}(u)$.
4. **Semantic rank list ($L_{\text{sem}}$, unweighted):** Compute exact unweighted cosine similarity $s_{\text{sem}}(u) = \mathbf{q} \cdot \mathbf{d}_u$ over units in $U_{\text{filt}}$ that have a current embedding in the active generation (§5.1–5.4; both vectors L2-normalized). Keep units with $s_{\text{sem}}(u) \ge \tau_{\min}$ (model-calibrated noise floor; §7.4), apply visibility retention (`include_hidden || !hidden`), collapse each session to its highest cosine-similarity unit, cap at top $M = 100$ semantic units, and assign 1-based rank $r_{\text{sem}}(u)$.
5. **Weighted RRF score and single-phase weighting rule:** For every visible/included unit $u \in L_{\text{lex}} \cup L_{\text{sem}}$ (merging session winners by keeping the higher fused unit and counting all other matching segments across both modalities in `other_matching_segments`):

   $$\text{score}(u) = w_{\text{unit}}(u) \cdot \left(\frac{\alpha_{\text{lex}}}{k + r_{\text{lex}}(u)} + \frac{\alpha_{\text{sem}}}{k + r_{\text{sem}}(u)}\right)$$

   with $k = 60$, initial defaults $\alpha_{\text{lex}} = 1.0$, $\alpha_{\text{sem}} = 1.0$ (validated in Stage 0), missing rank contributing $0$, and $w_{\text{unit}}(u) = w_{\text{author}}(u) \cdot w_{\text{tag}}(u) \cdot w_{\text{named}}(u)$, where:
   - $w_{\text{author}}(u)$: `1.5×` user entry, `1.0×` agent entry, `0.5×` session unit (header or segment);
   - $w_{\text{tag}}(u)$: `1.5×` when query words resolve to the entry's tag, else `1.0×` (sessions carry no tag);
   - $w_{\text{named}}(u)$: `1.5×` once when query words name the unit's project or any of its topics, else `1.0×`.

   **Per-phase multiplier assignment (zero double influence):**
   - **Hybrid mode (`search_mode == "hybrid"`):** Phase 1 ($L_{\text{lex}}$ and $L_{\text{sem}}$ scoring, visibility retention, and per-modality session collapse) uses **none** of $w_{\text{author}}$, $w_{\text{tag}}$, or $w_{\text{named}}$ (`1.0×` everywhere so both modalities rank symmetrically on raw relevance). Phase 2 (RRF fusion above) applies all three multipliers **once** via $w_{\text{unit}}(u)$.
   - **Forced/fallback lexical mode (`search_mode == "lexical"`):** Has no RRF fusion phase; pinned `app/search/rule.rs::search` applies $w_{\text{unit}}(u)$ (`w_author * w_tag * w_named`) **once** directly to raw BM25 (`raw_bm25(u) * w_unit(u)`), then collapses sessions and truncates identically to today.
6. **Tie-breaking:** Score descending → entries before sessions → newest `updated` descending → identifier ascending.

**Why per-modality session collapse + $w_{\text{unit}}$ matter:** Without collapsing sessions inside $L_{\text{sem}}$, a 15-segment session can occupy ranks 1–15 and push a 1-sentence preference out of the top 5. Applying $w_{\text{unit}}(u)$ once in RRF fusion (rather than inside $L_{\text{lex}}$ and again in RRF) avoids double-boosting lexical matches while preserving the [ORB-38137] invariant: an active entry matching as well as a session segment still outranks it (`1.5 / 61` vs `0.5 / 61`), and a dual lexical+semantic match outranks a single-modality match.

**Graceful degradation and `--lexical`:** If `--lexical` is passed, `--kind message` or `--kind memory` is used, no embedding model is configured, weights are absent, or no unit in the query's visibility-eligible filtered candidate set $U_{\text{vis}}$ has a current embedding for the active generation, `scribe search` runs in `lexical` mode using the pinned lexical/FTS5 ranking pipeline (`app/search/rule.rs::search`, `messages`, or `memory`) with identical ranking, scores, `term_coverage`, `weak_match`, `hidden_matches` counts, and plain/table formatting. The current-row check includes active generation, source-text hash, and vector validity (§5.1); rows for other filtered-out units do not prevent fallback. Once Stage 2 lands, `--json` emits the additive `lexical`-mode fields specified in §2.5.

### 2.5 Output contract, `weak_match`, and readers (`STD-01 §R10`, `STD-06 §R17`)

All Stage 2 JSON changes are strictly **additive** (`STD-01 §R10`) and emitted on every `scribe search --json` response once Stage 2 lands—including `hybrid`, `--lexical`, unindexed/unconfigured fallback `lexical`, and `--kind message` / `--kind memory` (`STD-01 §R11`: absent values are `null`, never omitted). Existing field names, types, and plain/table column layouts stay intact. *(At this Draft revision before Stage 2 lands, the pinned JSON envelope and hits emit none of these four Stage 2 fields, and `--lexical` does not exist yet.)*

- **On each `Hit`:**
  - Keep `score`, `term_coverage`, `other_matching_segments`, and all existing fields.
  - Add `semantic_score` (`number | null`, cosine similarity rounded to three decimals in `hybrid` mode when the unit was embedded and scored, else `null` in `lexical` mode or for un-embedded lexical-only hits).
  - Add `match_kind` (`"lexical" | "semantic" | "hybrid"`, always `"lexical"` in `lexical` mode).
- **On the search envelope:**
  - Keep `hits`, `total`, `truncated`, `warnings`, `weak_match`, and conditional `message_matches`.
  - Add `search_mode` (`"hybrid" | "lexical"`).
  - Add `semantic_coverage` (`number | null`, fraction of visibility-eligible candidate units $U_{\text{vis}}$ with a current embedding in `hybrid` mode; `null` in `lexical` mode). The mode-selection rule in §2.4 guarantees $|U_{\text{vis}}| > 0$ whenever coverage is numeric, so the fraction is never divided by zero.
- **Updated `weak_match` verdict:**
  - In `lexical` mode: unchanged (`true` iff no returned hit has `term_coverage >= 0.5`).
  - In `hybrid` mode: `true` iff no returned hit has `term_coverage >= 0.5` **and** no returned hit has `semantic_score >= τ_strong`, where `τ_strong > τ_min` is calibrated only on the calibration negative queries (§7.4). This stops true zero-overlap paraphrase hits (`term_coverage == 0.0`) from firing spurious `weak match` notices while preserving the guard against absent topics ([ORB-38136]).
- **Stale/partial index transparency (`CP-1`):** When `search_mode == "hybrid"` and `semantic_coverage < 1.0`, emit one stderr notice naming the count of visibility-eligible candidate units in $U_{\text{vis}}$ without current embeddings and `scribe index rebuild`. Hybrid mode guarantees a non-empty $U_{\text{vis}}$; lexical mode reports null coverage and emits no stale/partial-index notice.
- **Snippets:** When a hit matched purely semantically (`term_coverage == 0.0`), `snippet()` keeps its existing fallback (`start = 0`, opening `SNIPPET_CHARS` of the unit).
- **Reader and size accounting (`STD-06 §R17`):**
  - *Who reads the new `scribe search` fields:* Calling agents (via `--json --limit 5`) and human CLI operators (via stderr notices and `--json`).
  - *What each reads them for:* Agents inspect `match_kind`, `semantic_score`, and `weak_match` to distinguish a strong paraphrase match from an absent-topic miss; operators inspect `search_mode` and `semantic_coverage` to tell whether the vector index is active and complete.
  - *Size at steady state and after repetition:* ~45 bytes per hit (`"semantic_score":0.612,"match_kind":"semantic"`) plus ~55 bytes per envelope (`"search_mode":"hybrid","semantic_coverage":1.0`) — roughly +280 bytes (~70 tokens) per `--limit 5` lookup, constant regardless of store age or repetition. `scribe index rebuild --json` emits one fixed summary object (~250 bytes: `{model_id, scanned, embedded, skipped, removed, duration_ms}`) and never accumulates across runs.

## 3. Alternatives Considered

| Approach | Paraphrase recall (zero overlap) | Query latency (median) | Reconciles with §6 / `ORB-27911` | Storage & build cost | Key failure mode |
|---|---|---|---|---|---|
| **A. Local embeddings + BM25 weighted RRF *(Recommended)*** | High (continuous vector space) | ~70–150 ms (model-dependent; gated in Stage 0) | Amends §6.8 narrowly for local read-only encoder; keeps zero network/LLM/subprocess | ~2.1 MB in `scribe.db` (`f16`, 2.3k units); 1–60 s one-time build | Cold model load latency; small encoders can still miss obscure private jargon |
| **B.1 Caller / skill-guided query expansion (plus optional multi-query flag)** | Low–Medium (depends on caller guessing exact words) | 60 ms × N calls + 3–10 s agent turns | Zero change to §6.8 or store | Zero | Fails completely for human CLI users; burns agent round-trips/tokens; still misses blind-spot nouns (`~/.zprofile`, `sentry`) |
| **B.2 Scribe-internal LLM query expansion** | Medium–High (strong world knowledge) | 600–2,000+ ms | Directly violates §6.8 and `ORB-27911` (network, credentials, generative LLM in CLI) | Zero index; per-query API cost | Latency 10×–35× worse; offline failure; non-deterministic; misses private jargon not in prompt |
| **C. Index-time LLM enrichment (Doc2Query via Orbit job, pure BM25 at query time)** | Medium–High (bridges `~/.zprofile`, `Haiku` well) | ~62 ms (pure BM25 unchanged) | Fully obeys §6.8 and `ORB-27911` (all model work in Orbit jobs) | ~0.5 MB text table; LLM tokens per record + backfill | Still lexical at query time (misses unanticipated phrasings); requires Orbit routine and sends the entry text selected for enrichment to a cloud model; stale until job runs |
| **D. Static lexical expansion (Porter2, thesaurus, `[search.synonyms]`, trigrams)** | Very low (0–20%) | ~62 ms | Fully obeys §6.8 | Negligible | Cannot map `"secret files"` ↔ `"~/.zprofile"` or `"cheap model"` ↔ `"Haiku"`; thesaurus polysemy destroys precision |
| **E. External local embedding daemon (Ollama / HTTP server)** | High | ~75–100 ms (warm daemon) | Violates `clippy.toml` `std::net` ban; adds external service dependency | ~2.1 MB in `scribe.db` | Breaks standalone CLI reliability; requires running/monitoring a daemon on every host |
| **F. Status quo (BM25 + `weak_match` only)** | 0/8 zero-overlap | 60 ms | Unchanged | Zero | Leaves the core memory-retrieval gap unaddressed |

### Detailed trade-offs of the runner-up alternatives

- **Why not B.1 (caller-side query expansion)?** Agents already have an LLM and can retry after `weak_match: true`, so teaching the skill to retry with 2–3 alternate phrasings is a cheap, zero-risk complement — **not** a complete solution. It does nothing for human CLI users, adds 3–10 seconds and thousands of tokens per missed lookup (working against [ORB-38134] and `CP-4`), and fails whenever the record uses a concrete proper noun or domain term (`~/.zprofile`, `sentry`) that the caller cannot guess blindly.
- **Why not B.2 (query-time LLM expansion)?** Re-introducing a generative LLM inside `scribe search` undoes the entire architectural cleanup of [ORB-27911] and [ORB-28144]: it requires network access, credentials, subprocess/HTTP boundaries, per-query API cost, 10×–35× higher latency, and breaks offline determinism.
- **Why not C (index-time Doc2Query via Orbit)?** This is the strongest non-embedding alternative and is worth noting carefully. It keeps `scribe search` 100% lexical (~62 ms) and uses an LLM's world knowledge at index time to bridge proper nouns like `~/.zprofile` → `"secret shell profile"` and `Haiku` → `"cheap model"`. It is not recommended as the primary mechanism for three reasons:
  1. **Privacy & capture boundary:** Local search itself remains model-free, but an opted-in session pass already sends a bounded, redacted request to its configured Orbit distillation activity. That request carries two separate persisted-statement inputs, both redacted with the rest of the request and both honored as do-not-repeat data by `session_distill.yaml`: `candidate_exclusions` holds up to 15 relevant persisted-entry or proposal statements, selected by token overlap with the session window (only statements sharing at least one token), each truncated to 400 characters; `write_exclusions` (2_design.md §11.6) holds up to 10 active entries of the firing write tags in the window's project, each capped at 400 characters and, for a stated entry, pairing its content with the verbatim quote, ranked by window overlap with no positive-overlap requirement (empty when no write tag fires or no write slot remains). Doc2Query would add an index-time model path over the entries selected for keyword generation, extending the information sent beyond those two per-window exclusion lists.
  2. **Standalone CLI & Orbit coupling:** Users without enabled Orbit routines (or immediately after `scribe entry add`) get zero paraphrase recall until an external job runs.
  3. **Lexical brittleness:** Any user phrasing that picks a valid word omitted from the pre-generated keyword list still scores zero.
  *(Note: If Stage 0 proves local embedding models still miss terse proper-noun records like `~/.zprofile` or `Haiku` below the recall bar, Doc2Query over entries only — opt-in, Orbit-run — is the cleanest fallback or Stage 4 complement.)*
- **Why not D (static stemmer/thesaurus)?** Better stemming (Porter2) helps inflections (`policies`/`policy`), not zero-overlap conceptual paraphrases. Static synonym dictionaries expand ambiguous words (`watch`, `screen`, `model`) into false positives that flood small corpora.

## 4. Reconciling with §6's No-Model-Call Rule and Prior Decisions

Local embeddings create a real tension with two standing design rules. Rather than pretending an embedding encoder is "not a model", this spec draws an explicit boundary and names the exact decisions the operator must amend before implementation begins.

### 4.1 What prior rules exist and why they were written

1. **`2_design.md §6.2` & `§6.8` ("no model and no Orbit call") and `1_overview.md §2`:** Written to keep `scribe search` fast, cheap, offline, deterministic, and free of the generative `ask` command's latency, API cost, and quote-hallucination risk ([ORB-27911]).
2. **`4_decisions.md` — [ask ranks in memory with no persisted index](../4_decisions.md#ask-ranks-in-memory-with-no-persisted-index) (overridable by the operator, [ORB-21747]):** Rejected a persisted index for three reasons: (a) building an index on read violates `STD-01 §R31`, (b) keeping a second store in sync risks drift, and (c) embeddings would add a model call per write. It noted the explicit cost: *"no paraphrase or synonym matching"*, and set a revisit threshold of 200 ms cold retrieval or 20,000 records.
3. **`4_decisions.md` — [Scribe prepares and verifies model work that Orbit runs](../4_decisions.md#scribe-prepares-and-verifies-model-work-that-orbit-runs) ([ORB-27911], [ORB-28144]):** Removed all in-process `claude -p` calls so the `scribe` binary spawns no model child process, holds no network grants, and touches no credentials (`clippy.toml` bans `std::net` and `std::process::Command`).
4. **`STD-01 §R31` & `AGENTS.md` ("Reads never write or lock"):** `scribe search` must work on a read-only data directory and never take a write lock or mutate `scribe.db`.

### 4.2 The reconciled boundary

| Property | Generative / external model call (STILL FORBIDDEN in `scribe search`) | Local deterministic embedding encoder (PROPOSED ADMISSION) |
|---|---|---|
| Network / credentials / API cost | Required (`network`, API keys, per-call billing) | **None** — local read-only weights file, verified by SHA-256 |
| Subprocess / Orbit dependency | Spawns CLI or calls Orbit job | **None** — in-process pure-Rust arithmetic |
| Output | Free-form generated text; can hallucinate or misquote | **Fixed-length float vector** used solely as a ranking signal; never alters displayed text or quotes |
| Determinism | Non-deterministic across runs | **Deterministic** for a pinned `(model_id, model_sha256)` |
| Read-only store (`STD-01 §R31`) | N/A | **Strictly preserved** — `scribe search` only reads `unit_embeddings` and never writes, locks, or downloads |
| Sync & drift risk | N/A | **Bounded inside `scribe.db`** — same database file, same transaction invalidation triggers as `messages_fts` and `anchors` ([store.md](./store.md#tables-version-31)) |

### 4.3 Amendments proposed for the historical embedding alternative

The earlier embedding proposal called for two documentation updates after Stage 1:

1. **Amend [2_design.md §6.2 & §6.8](../2_design.md#68-scribe-search) and [1_overview.md §2](../1_overview.md#2-shape):** Replace *"no model and no Orbit call"* with *"no generative model, network, or Orbit call; optional local deterministic embeddings over entries and session units when indexed"*.
2. **Supersede in part [ask ranks in memory with no persisted index](../4_decisions.md#ask-ranks-in-memory-with-no-persisted-index) in `4_decisions.md`:** Record the new decision with `**Principles:** CP-5 over CP-4: the 2026-12-17 eval measured 0/8 zero-overlap paraphrase recall, justifying a bounded derived vector table in scribe.db while keeping reads lock-free and offline.`, naming the `Cost:` (local model weights on disk, +2–20 MB in `scribe.db`, explicit index build/refresh, added cold query latency). Update [3_vision.md §2](../3_vision.md#2-open-questions) item 3 as answered.

## 5. Storage in `scribe.db`, Build, Refresh, and Privacy

### 5.1 SQLite schema (`V31`, derived, no `FORMAT` bump)

Embeddings are a derived index inside `scribe.db`, following the same pattern as `messages_fts_stemmed` (`V26`) and `anchors` (`V27`) in [specs/store.md](./store.md#tables-version-31) and [specs/store-layout.md](./store-layout.md#schema-steps):

- Append one migration step (`V31` in `crates/scribe-store/src/driver/sqlite/schema/embedding.rs`, registered in `schema/mod.rs::MIGRATIONS`).
- **Do not bump `FORMAT`** in `crates/scribe-store/src/codec/mod.rs`: no exported document shape changes, and `scribe export` omits both embedding tables.
- Both tables are `STRICT`:

```sql
CREATE TABLE embedding_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    generation_id INTEGER NOT NULL CHECK (generation_id > 0),
    model_id TEXT NOT NULL CHECK (length(model_id) BETWEEN 1 AND 128),
    model_sha256 TEXT NOT NULL CHECK (length(model_sha256) = 64),
    dims INTEGER NOT NULL CHECK (dims > 0 AND dims <= 4096),
    dtype TEXT NOT NULL CHECK (dtype IN ('f16', 'f32')),
    encoding_id TEXT NOT NULL CHECK (length(encoding_id) BETWEEN 1 AND 128),
    built_at TEXT NOT NULL
) STRICT;

CREATE TABLE unit_embeddings (
    unit_kind TEXT NOT NULL CHECK (unit_kind IN ('entry', 'session_header', 'session_segment')),
    record_id TEXT NOT NULL CHECK (length(record_id) BETWEEN 1 AND 128),
    segment_n INTEGER NOT NULL CHECK (segment_n >= 0),
    generation_id INTEGER NOT NULL CHECK (generation_id > 0),
    text_sha256 TEXT NOT NULL CHECK (length(text_sha256) = 64),
    vector BLOB NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (unit_kind, record_id, segment_n)
) STRICT;
```

- `segment_n` is `0` for `entry` and `session_header`, and `segment.n` (`>= 1`) for `session_segment`.
- `generation_id` fences each vector to the active metadata at the time it was written. The singleton is initialized at 1 and incremented atomically on each model switch; it is never deleted, reset, or reused, even when switching back to an earlier model. Refuse a switch on integer exhaustion. Rows from prior generations may remain, but are never searchable or considered current. The unit primary key permits at most one vector per unit, so a new-generation upsert replaces its old vector.
- A generation's immutable identity is `(model_id, model_sha256, dims, dtype, encoding_id)`. `model_sha256` pins the weights; `encoding_id` versions all other embedding-space inputs, including tokenizer, preprocessing, canonical text construction and encoder behavior. Changes to any component require a new generation. `built_at` records activation, not completion.
- `vector` stores packed little-endian `f16` (default, 2 bytes/dim, L2-normalized; cosine similarity error `< 1e-3` vs `f32`) or `f32` according to the generation. Validate dimension, byte length, finite values and normalization before storing or scoring; invalid vectors are not scored.
- `text_sha256` is the SHA-256 of the exact canonical input string embedded (§2.3). A row is current only if it passes vector validation and both its generation and text hash match; a matching text hash alone never permits an incremental skip.

Search reads source units, active metadata and vectors from one consistent SQLite read snapshot without an application or write lock. It uses only current rows whose `generation_id` equals that snapshot's active generation and embeds the query with verified local weights and encoder settings matching the entire active identity. A mismatch or unavailable encoder falls back to lexical search. Search may consume a partially populated active generation immediately; missing or stale rows contribute only lexical matches, and coverage counts only current active-generation rows. It never compares vectors across generations, even if their dimensions happen to match.

### 5.2 Storage footprint

| Store size | Ranked units (entries + headers + segments) | `f16` 384-d (`~900 B/row` incl. B-tree) | `f16` 512-d (`~1,150 B/row`) |
|---|---|---|---|
| **Current live store (2026-12-17)** | ~2,300 (238 entries + ~110 headers + 1,950 segments) | **~2.1 MB** | **~2.6 MB** |
| **4× growth** | ~10,000 | **~9.0 MB** | **~11.5 MB** |
| **10× growth (original revisit cap)** | ~23,000 | **~20.7 MB** | **~26.5 MB** |

Vectors are small enough that `scribe.db` stays a single compact file with no external vector store or SQLite extension (`sqlite-vec` is unnecessary; brute-force dot product in Rust scans 20,000 × 384 `f16` vectors in ~3–5 ms). A switch replaces rows in place, so these are single-vector-per-unit estimates; stale old-generation rows still occupy space until replaced or removed.

### 5.3 Transactional invalidation, post-commit WAL cleanup, and privacy erasure

Vector erasure has two distinct phases across the SQLite transaction boundary. Trigger invalidation deletes rows regardless of generation, including stale rows:

1. **Transactional invalidation (inside `Store::write` / `Store::transaction`):**
   SQLite triggers run inside the existing `Store::write` transaction on every source mutation — matching `catalog.rs` (`V27`):

   - `AFTER UPDATE` / `AFTER DELETE` on `entries`: `DELETE FROM unit_embeddings WHERE unit_kind = 'entry' AND record_id = old.id;` whenever `content`, `quote`, `tag`, or `status` changes (and unconditionally when `new.status = 'forgotten'`).
   - `AFTER UPDATE` / `AFTER DELETE` on `sessions`: delete `session_header` (and `session_segment` when `forgotten IS NOT NULL` or deleted) for `old.provider_session`.
   - `AFTER UPDATE` / `AFTER DELETE` on `segments`: delete `('session_segment', provider_session, old.n)` for that session row.

   Because `scribe.db` sets `PRAGMA secure_delete = ON` (`crates/scribe-store/src/driver/sqlite/mod.rs::database`), deleting `unit_embeddings` rows clears their contents in the SQLite page image written by the transaction. In WAL mode, commit writes that secured page image to `scribe.db-wal`; it does not necessarily overwrite the older page image in `scribe.db` yet. Commit makes the deletion logical: new readers and `scribe search` no longer see a forgotten vector (`scribe index rebuild` Phase C also re-checks that each unit still exists and is not forgotten before upserting). Physical cleanup of the old main-file page and prior WAL frames requires a successful `WAL TRUNCATE` checkpoint. Embeddings are computed only from already-redacted text stored in `scribe.db`.

   **What the transaction does *not* complete:** In SQLite WAL mode (`PersistWal`), deleting or overwriting rows inside a transaction appends secured replacement pages to `scribe.db-wal`. Until a later `WAL TRUNCATE` checkpoint succeeds, older page images can still carry pre-forget vector bytes and prose in both the main database file and earlier WAL frames. A pinned reader can keep the old main-file image in place by preventing that checkpoint. A `TRUNCATE` checkpoint cannot execute inside an open SQLite transaction (`crates/scribe-store/src/driver/sqlite/scope.rs`).

2. **Post-commit physical cleanup path to preserve (entry and session forget):**
   Stage 1 MUST preserve Scribe's existing deferred WAL-truncation pipeline rather than checkpointing inside a transaction or adding a separate vector-only cleanup path:

   - **Entry forget** (`crates/scribe-core/src/app/entry/verb.rs::forget_entry` and `crates/scribe-core/src/app/proposal/verb.rs::settle` → `Tx::erase_entry_residue` + `tx.entries().put(&entry, false)`): updating the forgotten entry (`updated > 0`) in `crates/scribe-store/src/repository/document.rs::put_entry` calls `leave_no_old_page(db)` → `Scope::truncate_later(root)`. `put_claims` and `repository/message.rs::delete_messages` (`truncate_wal`) likewise mark the active thread-local `Scope` for post-commit truncation. Any future path that deletes `unit_embeddings` for a forget without passing through `put_entry` or `Tx::erase_session` must also call `Scope::truncate_later(root)` / `truncate_wal`.
   - **Session forget** (`crates/scribe-core/src/app/proposal/verb.rs::forget_session` → `Tx::erase_session` in `crates/scribe-store/src/store/tx.rs`): runs `erase_session_documents` (`put_entry`, `delete_handoff`) and `Sessions::erase_rows` (deleting `segments`, `messages`, etc. and clearing `sessions` columns while retaining the tombstone), then calls `write.truncate_wal()` (`sqlite::truncate_wal_of` → `Scope::truncate_later(root)` inside the active `Scope`) whenever `erased.changed || files > 0`.
   - **Outermost commit → `Store::after_commit`:** When `Store::transaction_with_cleanup` (`crates/scribe-store/src/store/tx.rs`) commits the outermost transaction (`scope::commit_outer`), `open.scope.leave()` returns `truncate = true`, `open.conn` is dropped, and `Store::after_commit` invokes `sqlite::truncate_wal_of(&self.root, self.lock_wait)` (`crates/scribe-store/src/driver/sqlite/mod.rs`), which calls `database(root, wait).checkpoint_truncate()` (`PRAGMA wal_checkpoint(TRUNCATE)` bounded by `lock_wait`, default 10 s).

3. **Error behavior to preserve:**
   - **Pinned reader / lock contention (`cw_sqlite::Error::Locked`):** If a concurrent reader still holds an older WAL snapshot past `lock_wait`, `checkpoint_truncate()` returns `cw_sqlite::Error::Locked`. Both `truncate_wal` and `truncate_wal_of` (`crates/scribe-store/src/driver/sqlite/mod.rs`) catch `cw_sqlite::Error::Locked`, emit a `tracing::warn!`, and return `Ok(())` ([4_decisions.md](../4_decisions.md#opening-configuring-and-migrating-scribedb-goes-through-cw-sqlite)). The already-committed forget MUST NOT fail or roll back: logical deletion and `unit_embeddings` invalidation remain durable and visible to all new readers and searches, while physical removal of the pre-forget WAL frames is postponed until a subsequent checkpoint after the reader releases its snapshot.
   - **Missing database (`cw_sqlite::Error::Missing`):** Treated as `Ok(())` by `truncate_wal_of`.
   - **Other post-commit checkpoint errors:** Non-`Locked` errors from `checkpoint_truncate()` return `Err(...)` via `from_sqlite_error` from `Store::after_commit`. Through `composition::execute` (`Store::transaction_and_cleanup`, `crates/scribe-core/src/composition/execute.rs`), the committed forget and its itemized audit outcome are preserved and the pending audit is queued before `completed.cleanup?` propagates the post-commit error to the caller. In the CLI, `main` wraps `run` in `after_output`; it settles that queued audit after the command output, including the cleanup error, has been rendered (`crates/scribe/src/main.rs`). `Store::write` / `Store::transaction` likewise surface `cleanup?` without rolling back the committed transaction.

4. **Deterministic regression coverage:**
   - **Existing forget & WAL-cleanup baseline (`crates/scribe/tests/erasure.rs`):** `public_forgets_leave_no_copy_of_erased_text_in_the_store` covers entry, session, memory, and imported-issue forget erasure across `scribe.db`, `scribe.db-wal`, and exports; `pinned_reader_postpones_entry_forget_wal_cleanup_until_release` and `pinned_reader_postpones_session_forget_wal_cleanup_until_release` open a `BEGIN` + `SELECT` snapshot reader to obstruct `WAL TRUNCATE` during entry and session forget, verify while the reader is pinned that the forget succeeds, that `show` and `search` already treat the record as erased and that fresh exports omit it, then verify durable physical cleanup by sweeping `scribe.db`, `scribe.db-wal` and fresh exports once the reader releases and a subsequent WAL-truncating write runs. The two differ in where they assert the postponed bytes: the entry test asserts the pre-forget entry text remains in the main `scribe.db` file, and the session test asserts the forgotten turn and its rebuild checkpoint remain in `scribe.db-wal`.
   - **Stage 1 vector-erasure coverage (`crates/scribe-store` tests and `crates/scribe/tests/erasure.rs`):** Verify triggers delete `unit_embeddings` on entry forget, session forget, and source edits; `secure_delete = ON` scrubs the page image written to the WAL; a pinned `BEGIN` + `SELECT` reader obstructing `truncate_wal_of` (`cw_sqlite::Error::Locked`) does not fail or roll back the forget while forgotten vectors stay invisible to `unit_embeddings` reads and hybrid search and pre-forget bytes remain in the main database file; and once the reader releases and a subsequent checkpoint/write runs, no pre-forget vector bytes survive in `scribe.db` or `scribe.db-wal`.

### 5.4 Index build and refresh lifecycle

Per `AGENTS.md` and `STD-01 §R31`, **never hold a `Store::transaction` across inference, and never write during `scribe search`**:

1. **Explicit build / rebuild (`scribe index rebuild [--full]`):**
   - Audited mutating command (follows `scribe context rebuild --layer anchors`).
   - Only an explicit rebuild may activate a different identity. In a short `Store::write`, compare the observed active generation (or absence on first build) with the current singleton; if it changed, abort the rebuild and require a fresh invocation. Otherwise, if the requested identity differs, atomically increment the generation and install its metadata before inference. First build installs generation 1. An unchanged identity keeps its generation; `--full` re-embeds all units without changing identity. A competing switch cannot silently undo the winner.
   - Phase A (read snapshot, no write lock): capture the active generation and identity, eligible entries, sessions, segments and existing `(unit_kind, record_id, segment_n, generation_id, text_sha256, vector)` rows. Verify the generation still equals the activation or observed token and its identity equals the requested encoder; otherwise abort. Apply the same §5.1 vector validity criteria as search (dimensions, byte length, finite values, and normalization against the active identity's `dims`/`dtype`) to the captured `vector` bytes during the dirty check: a current-generation row whose `text_sha256` matches but whose `vector` fails validation is dirty and must be re-embedded, never skipped. Only a row that passes vector validation with matching generation and hash is clean; `--full` forces all units dirty.
   - Phase B (outside any transaction): embed missing/changed units in batches of 64 using the captured identity.
   - Phase C (short `Store::write` transaction per batch): first compare the captured generation and identity with the current singleton. If either differs, discard the entire batch and stop that invocation; do not update metadata or retry under a different identity. Otherwise re-check each unit still exists, is eligible, is not forgotten, and matches its captured `text_sha256`, then upsert validated vectors tagged with the captured generation. Stale concurrent edits are skipped and picked up on the next refresh. Check and upserts occur in the same transaction, serializing them with switches and source invalidations.
   - Activation is immediate, not contingent on a complete backfill. If interrupted after the first B batch, only committed current B rows are searchable; untouched A rows are ignored, and a later B refresh treats them as dirty even when text hashes match. Before B has any current rows, search is lexical. A search already holding an A snapshot finishes against A; a later snapshot observes B. A batch captured under A that reaches Phase C after B activates is discarded; one committed before activation is valid only for A and becomes ineligible at activation.
2. **Expected build & refresh cost (CPU, single machine):**
   - **One-time full build (~2,300 units):** `< 1 s` for static `potion-base-32M`; `~20–90 s` for quantized 384-d transformer (comfortably under Orbit's 300 s exec cap; resumable per batch if interrupted).
   - **Incremental refresh (1–10 changed units after a session pass or `entry add`):** `< 5 ms` for static; `~50–400 ms` for quantized transformer.
3. **Keeping the index fresh between manual rebuilds:**
   - **Routine refresh:** Add a bounded incremental step (e.g. up to 50 dirty units per run) to `scribe-session-pass` (5-minute cadence when enabled) and `scribe-consistency`, so newly distilled segments and `#scribe` entries are embedded automatically within minutes. Routine and optional post-commit refreshes use the same generation fence and may not activate a model; if their configured identity differs from the active one, they stop and require an explicit rebuild.
   - **Hook paths (`UserPromptSubmit`, `Stop`):** Never load embedding weights or compute embeddings during hooks (keeps hook latency unchanged and preserves hook timeouts).
   - **Non-hook CLI writes (`scribe entry add`, `entry update`):** Do not embed inside the write transaction. Only if Stage 0 selects a sub-15 ms static encoder may a non-hook write run an optional post-commit single-unit upsert; otherwise writes stay fast and rely on the incremental routine or `scribe index rebuild`.
4. **Architecture placement ([ARCHITECTURE.md](../../../../ARCHITECTURE.md)):**
   - `scribe-store`: `driver/sqlite/schema/embedding.rs` (`V31`), `repository/embedding.rs` (read/upsert/meta). Zero ML crates in `scribe-store`.
   - `scribe-core`: `runtime/embed.rs` (`Embedder` trait + local weights loader at the approved file-read boundary), `app/index/` (`rebuild` command), `app/search/rule.rs` (pure `weighted_rrf` fusion, no I/O).
   - `scribe`: `command/index.rs` (`scribe index rebuild`) and `--lexical` flag on `command/search.rs`.

**Hermetic regression cases for Stage 1/2:** Use temporary stores, deterministic fake encoders A (512 dimensions) and B (384 dimensions), and barriers at the transaction boundaries; no downloads, timing races or live model weights.

- Build a multi-batch A index, activate B, commit exactly its first 64-row batch, then interrupt. A fresh search must score only B rows and report partial coverage; unchanged A rows must remain dirty on a subsequent B refresh, which completes coverage without a dimension mismatch. Also check the zero-B-row lexical fallback.
- Pause an A writer after inference, activate B and commit B rows, then release A. Its Phase C must discard the whole batch and leave B metadata and vectors intact. Reverse the ordering so A commits first and verify its rows become ineligible at B activation. Pause competing switches from the same observed generation and verify only one activates; the loser aborts. Switch A → B → A and verify an old A batch is still rejected by its generation fence.
- Mutate or forget a source during inference and verify Phase C skips it and invalidation erases its vector regardless of generation. Verify mismatched query identity and malformed or wrong-sized vectors are never scored, including when dimensions coincide.
- Seed two current-generation rows whose `text_sha256` matches their source text — one with a valid L2-normalized vector and one with a deterministically malformed vector (truncated `vector` byte length for the active `dims`/`dtype`) — then run a non-`--full` incremental refresh with the deterministic fake encoder. The malformed matching row must classify dirty under the Phase A check and be re-embedded to a validated vector, while the valid matching row stays clean with no upsert; a subsequent search scores both rows.

## 6. Latency Budget

Today's median `scribe search` wall-clock latency on the live store (~2,300 units) is **60 ms** (cold process invocation). Every CLI search pays cold process startup, so **query-time model load is the single dominant latency risk**.

| Phase | Today (BM25) | Hybrid — static `potion-base-32M` (`mmap`) | Hybrid — quantized 384-d transformer (`candle`) |
|---|---:|---:|---:|
| Process start + config + SQLite snapshot open | ~15 ms | ~15 ms | ~15 ms |
| Read entries + sessions + segments + BM25 | ~42 ms | ~42 ms | ~42 ms |
| Read `unit_embeddings` BLOBs (~2.1–2.6 MB) | 0 ms | ~3–5 ms | ~3–5 ms |
| Load weights + embed 1 query (cold CLI, warm OS cache) | 0 ms | ~2–10 ms | ~60–185 ms |
| Exact cosine dot-product scan (2,300 units, SIMD) | 0 ms | ~0.5–1 ms | ~0.5–1 ms |
| Weighted RRF + collapse + render | ~3 ms | ~3 ms | ~3 ms |
| **Estimated median (`p50`)** | **~60 ms** | **~65–76 ms** | **~125–250 ms** |

**Hard latency gates:**

- **Target ceiling:** Cold CLI `scribe search` (warm OS page cache, ~2,300 units) MUST stay at **`p50 ≤ 150 ms`** and **`p95 ≤ 300 ms`**.
- **At 10× scale (~23,000 units):** Vector read + exact cosine scan adds only ~15–25 ms (still well inside budget without needing ANN indexes).
- **If a quantized transformer exceeds `p50 = 150 ms` in Stage 0:** Do **not** silently ship a slow CLI and do **not** add a background HTTP daemon without operator approval. Either consider the smaller/static model using only calibration results and cold latency before the candidate freeze (§7.4), optimize weight loading (`mmap` + quantized weights + single-pass vocab), or bring the exact measured calibration recall-vs-latency table back to the operator to decide whether to relax the latency ceiling or adopt Doc2Query (Alternative C). Any held-out failure stops that candidate evaluation; before selecting or evaluating a revised candidate, fix a new independent acceptance set disjoint from all previously used calibration and acceptance inputs.

## 7. Evaluation Specification

No implementation may land on intuition (`CP-5`). The fixed synthetic corpus and its disjoint calibration and acceptance queries are committed; Stage 0 must materialize them in a temporary `scribe.db`, and Stage 2 must run the acceptance set against that store. A separate operator-run live acceptance set is kept out of git (`STD-06 §R15`). The existing 2026-12-17 live benchmark is exploratory evidence, not an independent release set.

### 7.1 Synthetic corpus design (`crates/scribe/tests/fixtures/search-paraphrase-eval.json`)

The version-1 JSON is the complete source of text, identifiers, status, and query membership, not an example. It contains 25 active and three hidden entries; 20 active sessions with ten segments each and two inactive sessions without segments. Entries have no quote, `said` text or topics; all are user authored in project `scribe`. Hidden entries are superseded, retired and forgotten respectively; forgotten content is empty. Every session has the exact title, header fields, segment headings and text in the fixture, and no topics. No other records are present. All timestamps are `2026-11-01T10:00:00Z`, except segment end times, which are one hour later. Use default tag definitions and default filters. Populate all other metadata exactly as `scribe_store::fixture::{entry, session, segment}` at the tested commit does, with all segments sealed; preserve the fixture IDs, status and active flags. This also fixes tie-break fields and the searchable `said` field. The positive targets include the full text for `session:s-9#1` and `decision-8`; the latter competes with the same matching paragraph repeated in 197 session segments across the corpus, including all ten segments in `session:s-11` (and other dense distractors). The fixture supplies every distractor byte, including paragraph breaks.

The public lexical-ranking test `crates/scribe-core/tests/paraphrase_eval.rs` constructs those records and checks completeness, split isolation, zero-overlap retrieval, and the lexical controls. It does not run a semantic model or prove the future database materializer. Stage 0 must build a temporary store from the same values, confirm its lexical results agree with this boundary, and record the tested commit, fixture SHA-256, full ranked cites and scores for all queries, and computed baselines. At base `6df39c2d2c5098934ea757b4ebea10deacd9307b`, this corpus yields Stratum 1 `0/12` @1 and @5, Stratum 2 `2/6` @1 and `6/6` @5, and Stratum 3 `8/8` @1 and @5. Recompute and record these rather than inferring them from labels. Use the same fixture revision and store for baseline and candidate, pinning the implementation commit and tokenizer; no generated prose, timestamps, defaults from a different revision, or private data may enter the corpus.

The fixture contains ten **calibration** inputs (`c01`–`c10`): four positive queries targeting distractor entries and six absent-topic negatives. The 32 queries below are **acceptance** only. Their query strings and positive target IDs do not overlap the calibration inputs or their targets; the shared corpus is intentional. The boundary test checks that separation. Do not use acceptance rankings, scores, labels or live results to tune a model, rank weights, thresholds, or select a candidate. This small public set is a reproducible regression gate, not a statistical estimate of real-world false positives.

### 7.2 Fixed 32-query synthetic evaluation set

Every acceptance query is evaluated at `--limit 5` (matching the skill default from [ORB-38134]) with default filters. The fixture is authoritative for full target text; the following tables show the query labels and target texts for readability.

#### Stratum 1: Zero-overlap paraphrases (12 queries — 0 shared stemmed tokens with target)

| ID | Query | Expected record | Synthetic target text | BM25 overlap |
|---|---|---|---|---:|
| `q01` | `"keep secret files off the screen"` | `preferences-1` | `Never print ~/.zprofile or shell rc contents to stdout.` | 0 |
| `q02` | `"which cheap model watches the squad"` | `decision-1` | `The sentry role stays pinned to Haiku.` | 0 |
| `q03` | `"how should feature branches land on main"` | `preferences-2` | `Always squash agent pull requests and preserve merge commits for releases.` | 0 |
| `q04` | `"avoid breaking machine readable cli output"` | `standard-1` | `JSON envelopes are additive only: never rename, drop, or retype shipped fields.` | 0 |
| `q05` | `"prevent background workers from colliding on disk"` | `decision-2` | `Every concurrent writer runs inside one immediate SQLite transaction with a ten-second busy wait.` | 0 |
| `q06` | `"where do forgotten records go when erased"` | `decision-3` | `Deleted entries keep their identifier tombstone and blank their prose so citations never dangle.` | 0 |
| `q07` | `"how do agents check out past chats without mcp"` | `decision-4` | `Retrieval stays on the terminal binary guided by one skill file instead of advertised server tools.` | 0 |
| `q08` | `"stop long sessions from overwriting early history"` | `preferences-3` | `Keep a rewritable summary header above an append-only log of sealed segments.` | 0 |
| `q09` | `"can a read command create cache files"` | `standard-2` | `Inspection verbs take no locks, skip migrations, and succeed against immutable directories.` | 0 |
| `q10` | `"why did release binaries fail signature checks"` | `session:s-4#2` | `Updater verification incident: RSA padding mismatch between the workflow key and the self-update verifier rejected valid tarballs.` | 0 |
| `q11` | `"should we import older memory notes from the previous app"` | `decision-5` | `Start the catalog fresh with zero automatic backfill from the legacy office library.` | 0 |
| `q12` | `"what happens when an external secret appears in a transcript"` | `standard-3` | `All persisted prose passes one durability redactor that masks Bearer tokens and configured environment credentials.` | 0 |

#### Stratum 2: Partial-overlap paraphrases under distractor noise (6 queries)

| ID | Query | Expected record | Synthetic target text | Shared stem |
|---|---|---|---|---|
| `p01` | `"custom tag vocabulary owned by agents"` | `decision-6` | `Agent-created categories live in the database while config file entries take precedence.` | `agent` |
| `p02` | `"how long can a hook stall user input"` | `standard-4` | `Prompt-submit hooks finish within thirty seconds and never spawn detached daemons.` | `hook` |
| `p03` | `"who is allowed to settle user preference proposals"` | `preferences-4` | `Only a typed approval from the owner can accept or reject claims about their own rules.` | `preferenc` (tag) |
| `p04` | `"cleanup of stale open session groups"` | `session:s-7#1` | `Seat departure and close summaries: leaving a group drops group-only turns and invalidates cached close summaries immediately.` | `group` |
| `p05` | `"retry delay after a failing distillation pass"` | `decision-7` | `Consecutive session-pass timeouts back off exponentially and surface the last error code in session show.` | `pass` |
| `p06` | `"unanswered questions blocking release work"` | `open-item-1` | `Which checksum format should release downloads verify in the npm proxy?` | `releas` |

#### Stratum 3: Exact / lexical control queries (8 queries — zero-regression guard)

| ID | Query | Expected record | Guardrail exercised |
|---|---|---|---|
| `x01` | `"never prints ~/.zprofile"` | `preferences-1` | Exact literal match |
| `x02` | `"sentry Haiku"` | `decision-1` | Exact rare proper nouns |
| `x03` | `"squash merge commits releases"` | `preferences-2` | Multi-term lexical match |
| `x04` | `"ORB-4210 migration checksum"` | `session:s-9#1` | Identifier lookup (must not be diluted by dense vectors) |
| `x05` | `"preferences stdout"` | `preferences-1` | Named tag boost + lexical |
| `x06` | `"sqlite transaction busy wait"` | `decision-2` | Technical phrase |
| `x07` | `"redactor Bearer tokens"` | `standard-3` | Technical phrase |
| `x08` | `"crew memory experiment result"` | `decision-8` | Entry outranking all ten matching distractor segments in `session:s-11` (197 matching segments corpus-wide) ([ORB-38137]) |

#### Stratum 4: Absent-topic negative queries (6 queries — false-positive / `weak_match` guard)

| ID | Query | Expected record | Required verdict |
|---|---|---|---|
| `n01` | `"kubernetes cluster migration plan"` | *(none)* | `weak_match: true` |
| `n02` | `"postgres replication lag alert threshold"` | *(none)* | `weak_match: true` |
| `n03` | `"graphql federation schema stitching"` | *(none)* | `weak_match: true` |
| `n04` | `"terraform state locking dynamodb table"` | *(none)* | `weak_match: true` |
| `n05` | `"mobile push notification badge counter"` | *(none)* | `weak_match: true` |
| `n06` | `"stripe webhook invoice retry schedule"` | *(none)* | `weak_match: true` |

### 7.3 Live-store shadow evaluation (operator-run, local only)

Before candidate selection, the operator privately fixes a fresh 29-query live acceptance set, disjoint in query text and intended target from the historical 2026-12-17 set and all calibration inputs. It must include eight zero-overlap paraphrases, one further paraphrase, lexical controls and absent-topic negatives, with their expected targets or absence fixed before the candidate is frozen. Record its private composition and lexical baseline locally. The historical set and its `0/8` and `1/9` figures remain exploratory; they cannot certify a held-out result. The operator evaluates the frozen candidate read-only once against the fresh set before Stage 2 merges, without using its results for model selection or tuning.

On the implementation task record only aggregates and provenance: benchmark revision and selection/freeze dates, split counts and stratum definitions, tested commit and binary version, fixture digest, model identifier and verified weights digest, frozen thresholds and ranking parameters, platform and timing protocol, aggregate baseline and candidate Recall@1/@5, absent-query `weak_match` rate and cold p50/p95. Keep live query strings, record IDs, per-query outputs, store content, and any digest of low-entropy private queries or IDs local and out of task artifacts and git. Give the private manifest an opaque operator-assigned revision, not a content hash; preserve it locally for authorized audit. Aggregate counts are published only when they do not reveal private content. If the operator cannot establish a fresh disjoint set or safely record aggregates, release acceptance is not met.

### 7.4 Metrics, threshold calibration, and pass/fail bars

For each positive stratum, compute:

- **Recall@1:** fraction of queries whose expected record is ranked `#1`.
- **Recall@5:** fraction of queries whose expected record appears in ranks `#1..#5`.
- **MRR@5:** mean reciprocal rank truncated at 5 (diagnostic tie-breaker).

Calibrate $\tau_{\min}$ (semantic admission floor) and $\tau_{\text{strong}}$ (`weak_match` override floor) during Stage 0 using only `c01`–`c10`. Choose $\tau_{\text{strong}}$ strictly above the maximum cosine similarity of any eligible corpus unit for `c05`–`c10` plus `0.03`, with $\tau_{\text{strong}} > \tau_{\min}$. Use the positive calibration queries to choose the admission floor and rank parameters. If no valid thresholds exist within the cosine range, the candidate fails calibration. Select one candidate using only calibration results and the latency budget, then freeze its model, weights, thresholds, ranking parameters and corpus revision before observing any acceptance result. Evaluate that frozen candidate once against the synthetic and fresh live acceptance sets. Their gates accept or reject it; they do not rank candidates, select a replacement or tune parameters. Apply both the cosine and actual `weak_match` gates to held-out `n01`–`n06` with the frozen values. If any acceptance gate fails, report the failure and stop. Before selecting or evaluating a revised candidate, fix a new independent acceptance set disjoint from all previously used calibration and acceptance inputs; never reuse the failed set for acceptance.

A build passes **only if every row below holds simultaneously**:

| Stratum / metric | BM25 baseline | Required build bar |
|---|---|---|
| **Synthetic Stratum 1 — Zero-overlap paraphrases (12)** | Recall@1: `0/12 (0%)`; Recall@5: `0/12 (0%)` | **Recall@1 ≥ `5/12 (41.7%)`; Recall@5 ≥ `8/12 (66.7%)`** |
| **Synthetic Stratum 2 — Partial-overlap paraphrases (6)** | Measured on fixture | **Recall@5 ≥ BM25 baseline** and ≥ `5/6 (83.3%)`; **Recall@1 strictly above BM25 baseline** (the `6/6` @5 baseline leaves no room for strict @5 improvement) |
| **Synthetic Stratum 3 — Lexical controls (8)** | Measured on fixture (target `8/8` @5) | **Zero regression:** Recall@1 and Recall@5 ≥ BM25 baseline (`8/8` @5, `x04` and `x08` at `#1`) |
| **Synthetic Stratum 4 — Absent-topic negatives (6)** | `weak_match: true` on `6/6` | **`6/6 (100%)` `weak_match: true`**; zero absent query reaches $\tau_{\text{strong}}$ |
| **Fresh live 29-query acceptance — Zero-overlap (8) / all paraphrases (9)** | Measured on the fresh set | **Recall@5 ≥ `5/8 (62.5%)`** zero-overlap and **≥ `6/9 (66.7%)`** all paraphrases; no lexical regression |
| **Cold CLI latency (~2,300 units, 50 runs, warm OS cache)** | Median `60 ms` | **`p50 ≤ 150 ms`**, **`p95 ≤ 300 ms`** |
| **Invariants** | Read-only, forget-safe | Passes on `0555` read-only root (`STD-01 §R31`); hidden/inactive units stay in BM25 statistics (`--include-hidden` never alters BM25 scores) and trigger `hidden_matches` notices without leaking when `--include-hidden` is false; forgotten entries/sessions return 0 hits and 0 `hidden_matches` in both lexical and hybrid modes; `--lexical` and fallback lexical match pre-Stage-2 plain/table stdout+stderr byte-for-byte and pre-Stage-2 JSON field values identically while emitting additive `search_mode: "lexical"`, `semantic_coverage: null`, `semantic_score: null`, and `match_kind: "lexical"` |

**Stage 2 mode/coverage compatibility cases:** Apply the §2.4 $U_{\text{vis}}$ definition to mode selection, coverage, and these cases. A query whose filters select no units returns `search_mode: "lexical"`, `semantic_coverage: null`, `hidden_matches: 0`, and no hidden-match notice; it must not divide by zero. A query selecting only hidden/inactive units with `--include-hidden` false also uses lexical mode with null coverage and no visible hits; lexical matches are counted once per hidden record and emit the established hidden-match notice, while no lexical match emits no notice. With `--include-hidden`, those units enter $U_{\text{vis}}$: use hybrid mode and a numeric coverage fraction only when at least one has a current embedding, otherwise lexical mode and null coverage; `hidden_matches` is zero and no hidden notice is emitted. A query filtered to project B with lexical matches and no current vectors for B stays lexical with null coverage even if project A has current vectors, preserving B's pinned BM25 scores and order.

## 8. Staged Delivery Plan

Implementation waits for operator approval and splits into four bounded stages so a failing hypothesis stops before schema or dependency churn:

| Stage | Deliverable | Exit gate |
|---|---|---|
| **Stage 0 — Benchmark spike** | Prototype harness (no `scribe.db` migration) measuring `potion-base-32M`, `snowflake-arctic-embed-xs` (quantized), and `bge-small-en-v1.5` (quantized) on `c01`–`c10`; use only calibration results and cold latency against the budget to select one candidate, freeze it, then evaluate it once on the 32-query synthetic acceptance set and fresh local live acceptance set. | Calibration and cold-latency comparison for the candidates (calibration and cold latency alone drive selection); selected model, weights, calibrated $(\tau_{\min}, \tau_{\text{strong}})$, ranking parameters and corpus revision frozen before acceptance and signed off before Stage 1. Benchmark report records measured Recall@1/@5, MRR@5, `weak_match`, and cold `p50`/`p95` for the frozen candidate as applicable to the §7.4 acceptance protocol. The held-out gates decide only whether that frozen choice passes; they do not select, rank, or tune candidates. If it fails, stop; a revised candidate requires a newly fixed independent acceptance set before selection or evaluation. |
| **Stage 1 — Storage & index builder** | Migration `V31` (`embedding_meta`, `unit_embeddings`, invalidation triggers), `repository/embedding.rs`, `runtime/embed.rs` port, and `scribe index rebuild` CLI command. | Hermetic store tests (triggers, forget erasure, `secure_delete`, stale-write skip, generation switches and interleaved writers in §5.4, read-only root refusal on write, `scribe export` omission). |
| **Stage 2 — Hybrid search & eval gate** | Weighted RRF fusion in `app/search/rule.rs`, `--lexical`, additive JSON fields (`semantic_score`, `match_kind`, `search_mode`, `semantic_coverage`), updated `weak_match`, and committed corpus and split-query fixture. | All §7.4 bars pass; `make ci-fast`, `make ci-lint`, `make goldens UPDATE=1` reviewed and green. |
| **Stage 3 — Incremental refresh & docs** | Incremental dirty-unit catch-up in `scribe-session-pass` / `scribe-consistency`, skill update (`skills/scribe/references/lookups.md` + mirrors), and amendments to `2_design.md`, `3_vision.md`, `4_decisions.md`, `specs/store.md`, and `specs/output-contract.md`. | Full `make ci` passes on Linux and macOS; live-store shadow eval recorded. |

## 9. Historical Embedding Choices

These were the choices proposed for the embedding alternative. The tool-free path uses the [current approval checklist](#approval-checklist).

1. **Primary mechanism:** Local dense embeddings in `scribe.db` fused with BM25 via weighted RRF (Alternative A) vs index-time LLM Doc2Query via Orbit (Alternative C) vs caller-side query expansion only (Alternative B.1).
   - **Recommended:** Local embeddings + BM25 weighted RRF (offline, zero API cost, works for both human CLI and agents, keeps search local without adding an index-time cloud-model pass over `#scribe` entries).
2. **Amending the §6 no-model-call rule and no-persisted-index decision:** Permit a pinned, deterministic, local, read-only embedding encoder for ranking only while keeping generative LLMs, network access, subprocesses, credentials, and read-path writes strictly forbidden (§4.2).
   - **Recommended:** Approve this narrow amendment.
3. **Latency ceiling and Stage 0 model gate:** Accept `p50 ≤ 150 ms` / `p95 ≤ 300 ms` cold CLI latency (up from 60 ms today) and let Stage 0 select one candidate among `potion-base-32M` (near-60 ms, zero ML deps) and the quantized 384-d pure-Rust transformers (`snowflake-arctic-embed-xs` / `bge-small-en-v1.5`) using calibration results and cold latency only. Freeze that choice before the one held-out evaluation; measured §7.4 gates then accept or reject it and must not select or tune a replacement. A failed choice requires a newly fixed independent acceptance set before a revised candidate is selected or evaluated.
   - **Recommended:** Approve the Stage 0 gate first before adding any ML crate or SQLite migration.
4. **Phase 1 unit scope:** Embed entries, session headers, and session segments only; keep `--kind message` on FTS5 and `--kind memory` on BM25.
   - **Recommended:** Keep Phase 1 scoped to default `scribe search` units.

## 10. Task References

- [ORB-39977] — tracks implementation and benchmark acceptance for tool-free ranking.
- [ORB-39978] — records the local execution boundary for design review.
- [ORB-39979] — records context catalog evidence and the interpretation gate.
- [ORB-38135] — authored this paraphrase-recall design spec and evaluation suite.
- [ORB-38552] — specifies generation fencing and model-switch recovery in the draft index design.
- [ORB-38132] — changed query-named projects and topics from silent filters to ranking boosts.
- [ORB-38134] — capped default `scribe` skill search lookups at five hits.
- [ORB-38136] — added per-hit `term_coverage` and the `weak_match` verdict to `scribe search`.
- [ORB-38137] — collapsed matching session units per session and weighted session units at `0.5×` against entries.
- [ORB-27911] — removed `ask`, the Orbit task search, and the tmux popup; established the model-free CLI boundary.
- [ORB-28144] — completed the split where Orbit runs generative model activities and Scribe prepares and verifies them.
- [ORB-21747] — recorded the initial standalone plugin design and the in-memory, index-free retrieval decision.

> Resolve any task above with `orbit task show <ID>` or `git log --grep=<ID>`.
