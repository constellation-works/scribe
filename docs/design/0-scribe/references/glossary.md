---
type: design
summary: Glossary of terms with a specific meaning in scribe.
created_date: 2026-11-02
updated_date: 2026-12-06
last_validated: 2026-12-05
---

# Glossary: scribe

Terms with a specific meaning in this project.

| Term | Meaning |
|------|---------|
| **Tag** | A named record category supplied by scribe or configured with its aliases. Shipped tags include `decision`, `handoff`, `open-item`, `preferences` and `standard`. See [specs/store.md](../specs/store.md). |
| **Entry** | One stored record under a tag, with content, author, status and provenance. Some entries also carry a checked quote or structured decision, open-item or handoff fields. See [specs/output-contract.md](../specs/output-contract.md). |
| **Instruction** | A typed `#scribe` marker or settlement line such as `#scribe approve <id>`. Stop hands unresolved capture markers to the agent; settlement lines approve or reject proposals, or retire or forget entries. See [4_decisions.md](../4_decisions.md#the-consistency-scan-and-stop-call-no-model). |
| **Referent** | A reference such as "this" or "it" in a `#scribe` marker. The former form-3 referent call and the later annotation model call are retired; at Stop, eligible unsettled markers are handed to the agent for recording. The retired `[models]` settings (`models.referent`, `models.annotation`) and `[codex.models]` are refused at config load — remove them. The `[instructions]` keys `annotation`, `consistency` and `removal` are different: they still load, are checked, and no model call uses them. See [2_design.md §14.6](../2_design.md#146-what-happens-to-forms-1-2-and-3) and [specs/store.md#config](../specs/store.md#config). |
| **Session link** | A typed link (`spawned_from` or `continues`) from one session record to another, typed by Daniel with `/scribe on --from <id>` or `/scribe link <id>` and stored on the child; children are derived. Distinct from `related`, the references a session mentions. See [2_design.md §5.4](../2_design.md#54-session-links). |
| **Session record** | The catalog record of a session switched on with `/scribe on` or cataloged by name: a header over a log of segments. See [2_design.md §5](../2_design.md#5-scribe-on). |
| **Header** | The title, summary (a table of contents), goals and next steps of a session record, refreshed by a pass that folds in a new window. See [2_design.md §3](../2_design.md#3-storage). |
| **Log**, **segment** | The numbered message ranges in a session record. Each has a heading and text targeting 700 characters, up to 900. A pass can rewrite the last segment while it is open and appends new segments after sealed ones. An explicit `session rebuild` can replace the log. Cited `session:<id>#<n>`. See [2_design.md §5.5](../2_design.md#55-the-log-segments-and-sealing). |
| **Active**, **inactive** | Whether a session's content still describes something current, separate from `status`. An inactive session is hidden, not removed. **Pinned** (`keep_active`) sessions are exempt from automatic deactivation. See [2_design.md §5.7](../2_design.md#57-active-and-inactive-sessions). |
| **Author** | Who wrote an entry or proposal: `{kind, name}`, with `kind` `user` (a typed `#scribe` turn; older stores used `daniel`), `agent` (a CLI write verb) or `scribe` (scribe's routine). See [2_design.md §1.1](../2_design.md#11-the-cli-agent-surface). |
| **Candidate** | An uncataloged transcript from Claude Code, Codex or Antigravity that `transcript list` reports for Daniel to pick for cataloging. See [2_design.md §5.8](../2_design.md#58-cataloging-a-past-session). |
| **Cataloged by name** | A past session selected with `scribe session catalog <id> --author <name>` or the user's typed `/scribe catalog <id>`. Its record carries `cataloged_by`. |
| **Pass** | One refresh of a session record by the session-pass routine. |
| **Proposal** | A candidate entry or a consistency finding waiting for Daniel's approval or rejection. See [2_design.md §7](../2_design.md#7-consistency-routine). |
| **Hidden** | An entry whose status is `superseded` or `retired`, or an inactive session. Search leaves these out by default; `--include-hidden` includes them. |
| **Evidence** | The entries, session headers, segments or stored messages returned as ranked hits by `scribe search`. Search does not produce a model answer. |
| **Verbatim check** | The quote test: NFC-normalizes both strings, changes CRLF to LF, collapses whitespace, then checks for a case-sensitive substring at least 8 characters long. See [2_design.md §6.4](../2_design.md#64-the-verbatim-check). |
| **Data directory** | Where the store lives: `--root`, else `SCRIBE_ROOT`, else `~/.scribe`. |
| **Store format** | The integer `FORMAT` written in exports and the `control.json` format stamp; a newer one is refused. Phase 8 removed record-file decoders: records live in `scribe.db`, and persisted-shape changes use database migrations. See [specs/store.md](../specs/store.md). |
| **Audit log** | The kit-managed `<root>/audit.jsonl`: records audited mutating-command starts and outcomes with record ids and error codes, not arguments or record content. It is separate from `scribe.db`; the kit uses `<root>/.audit.lock` to serialize appends. |
| **Payload** | The typed record every output mode renders from. Its JSON form is the contract. See [specs/output-contract.md](../specs/output-contract.md). |
| **Sink** | The per-invocation resolution of output mode, color and width. |
| **List envelope** | The `--json` shape of every list: a record array plus `total`, `truncated` and `warnings`; keys include `entries`, `sessions`, `proposals`, `tags`, `hits`, `transcripts`, `marks`, and `items` for groups. A default `scribe search` (no `--kind` or `--tag`) that finds no visible entry, session or segment, while stored messages match, also reports `message_matches` (the count of those messages). Other searches omit it, even when stored messages match. |
