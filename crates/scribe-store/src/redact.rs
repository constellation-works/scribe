//! The one redactor for persisted free text (STD-05 R13, R14;
//! docs/design/0-scribe/4_decisions.md, "Persisted free text passes one
//! redactor").
//!
//! Before the store writes an entry, a session record or a proposal, every
//! free-text field in [`REDACTED_FIELDS`] passes [`Redactor`], which masks the
//! live values of the configured credential variables
//! (`Config::secret_names`, in scribe-core) and high-confidence credential shapes
//! (STD-05 R14): an `Authorization: Bearer …` token, `ghp_`/`github_pat_`,
//! `sk-ant-`/`sk-`, `AKIA…` and `xox[bp]-` tokens, and PEM private-key
//! blocks. It matches values and shapes, not words, so a sentence about a
//! token is kept and the token itself is not, and ordinary hyphenated words
//! such as `task-pilot` survive. Identifiers,
//! timestamps and paths are not free text and are left alone; audit lines
//! carry no free text at all. No I/O: the caller reads the environment and
//! hands the values in (STD-02 R3).

use crate::entry::Entry;
use crate::proposal::Proposal;
use crate::session::{SEGMENT_HEADING_CHARS, SessionRecord};

/// Every free-text field the redactor covers, as `<record>.<field>`. A unit
/// test pins this list against the fields [`Redactor`] actually masks; a new
/// free-text field joins both or the test fails.
pub const REDACTED_FIELDS: &[&str] = &[
    "entry.said",
    "entry.content",
    "entry.retirement_reason",
    "entry.quote",
    "entry.evidence",
    "entry.instruction.quote",
    "entry.removal_instruction.quote",
    "entry.window.text",
    "entry.outcome.reason",
    "entry.outcome.task",
    "entry.decision.rationale",
    "entry.decision.reason_quote",
    "entry.decision.options",
    "entry.item.options",
    "entry.item.why",
    "entry.item.blocked",
    "entry.item.answer.words",
    "entry.item.closed.note",
    "session.title",
    "session.summary",
    "session.goals",
    "session.next",
    "session.terms.term",
    "session.terms.said",
    "session.log.heading",
    "session.log.text",
    "session.active_change.reason",
    "proposal.reason",
    "proposal.instruction.quote",
    "proposal.quotes.text",
    "proposal.candidate.quote",
    "proposal.candidate.context",
    "proposal.candidate.statement",
    "proposal.candidate.subject",
    "proposal.candidate.evidence",
    "proposal.candidate.admitted.matched",
    "proposal.candidate.admitted.criteria",
    "tag.description",
    "group.title",
    "group.kind",
    "seat.role",
    "group.summary",
    "message.text",
];

/// A value shorter than this is not masked: a one-character "secret" would
/// shred every record, and no real credential is that short.
pub const MIN_SECRET_CHARS: usize = 8;

/// The shortest tail after a credential prefix that counts as a credential.
/// Shorter look-alikes (a word, a truncated example) are left alone.
const MIN_SHAPE_TAIL: usize = 8;

/// Masks configured secret values in free text.
#[derive(Clone, Default)]
pub struct Redactor {
    /// `(variable name, value)`, longest value first, so a secret that
    /// contains another is masked whole.
    secrets: Vec<(String, String)>,
}

impl Redactor {
    /// A redactor for `(name, value)` pairs. Empty and short values are
    /// skipped (see [`MIN_SECRET_CHARS`]).
    pub fn new(secrets: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut secrets: Vec<(String, String)> = secrets
            .into_iter()
            .filter(|(_, value)| value.chars().count() >= MIN_SECRET_CHARS)
            .collect();
        secrets.sort_by(|left, right| {
            right
                .1
                .len()
                .cmp(&left.1.len())
                .then_with(|| left.0.cmp(&right.0))
        });
        secrets.dedup_by(|left, right| left.1 == right.1);
        Self { secrets }
    }

    /// `text` with every configured value replaced by `[redacted:<NAME>]`
    /// and every high-confidence credential shape replaced by a labelled
    /// marker such as `[redacted:github-token]`.
    #[must_use]
    pub fn mask(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for (name, value) in &self.secrets {
            if out.contains(value.as_str()) {
                out = out.replace(value.as_str(), &format!("[redacted:{name}]"));
            }
        }
        mask_shapes(&out)
    }

    /// Mask an entry's free text.
    pub fn entry(&self, entry: &mut Entry) {
        self.mask_all(entry_fields(entry));
    }

    /// Mask a store tag's description.
    pub fn tag(&self, tag: &mut crate::StoreTag) {
        self.mask_all(tag_fields(tag));
    }

    /// Mask the free-text metadata of a group before storing it.
    pub fn group(&self, draft: &mut crate::group::NewGroup) {
        self.mask_all(group_fields(draft));
    }

    /// Mask a group's summary.
    pub fn group_summary(&self, summary: &str) -> String {
        self.mask(summary)
    }

    /// Mask a stored message's text.
    pub fn message(&self, text: &str) -> String {
        self.mask(text)
    }

    /// Mask a session record's free text. A segment heading a marker made
    /// longer than [`SEGMENT_HEADING_CHARS`] is cut back to it, so the
    /// record still reads back.
    pub fn session(&self, record: &mut SessionRecord) {
        self.mask_all(session_fields(record));
        for segment in &mut record.log {
            if segment.heading.chars().count() > SEGMENT_HEADING_CHARS {
                segment.heading = segment
                    .heading
                    .chars()
                    .take(SEGMENT_HEADING_CHARS)
                    .collect::<String>()
                    .trim_end()
                    .to_owned();
            }
        }
    }

    /// Mask a proposal's free text.
    pub fn proposal(&self, proposal: &mut Proposal) {
        self.mask_all(proposal_fields(proposal));
    }

    fn mask_all<'a>(&self, fields: impl IntoIterator<Item = (&'static str, &'a mut String)>) {
        for (_, text) in fields {
            *text = self.mask(text);
        }
    }

    /// This redactor, masking `value` as `[redacted:<name>]` as well.
    #[must_use]
    pub fn also(self, name: &str, value: &str) -> Self {
        Self::new(
            self.secrets
                .into_iter()
                .chain([(name.to_owned(), value.to_owned())]),
        )
    }
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the values themselves (STD-05 R13).
        let names: Vec<&str> = self.secrets.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("Redactor").field("names", &names).finish()
    }
}

/// Whether `byte` may sit inside a credential token of the given alphabet.
fn is_shape_char(byte: u8, alphabet: &[u8]) -> bool {
    byte.is_ascii_alphanumeric() || alphabet.contains(&byte)
}

/// A match at `i` starts a new token: it is not the tail of a longer word
/// or identifier (STD-05 R14: never mask part of an ordinary identifier).
fn at_token_start(bytes: &[u8], index: usize) -> bool {
    index == 0
        || !(bytes[index - 1].is_ascii_alphanumeric() || matches!(bytes[index - 1], b'_' | b'-'))
}

/// The end of the token starting at `i`, over `alphabet` plus alphanumerics.
fn token_end(bytes: &[u8], index: usize, alphabet: &[u8]) -> usize {
    let mut end = index;
    while end < bytes.len() && is_shape_char(bytes[end], alphabet) {
        end += 1;
    }
    end
}

/// A PEM private-key block starting at `i`: its end (the whole block, or
/// the rest of the text when the end marker is missing, failing closed).
fn pem_block_end(text: &str, index: usize) -> Option<usize> {
    let rest = text.get(index..)?;
    if !rest.starts_with("-----BEGIN ") {
        return None;
    }
    let header_end = rest.find('\n').unwrap_or(rest.len());
    if !rest[..header_end].contains("PRIVATE KEY-----") {
        return None;
    }
    let close = "PRIVATE KEY-----";
    Some(
        rest.find("-----END ")
            .and_then(|start| {
                rest[start..]
                    .find(close)
                    .map(|at| index + start + at + close.len())
            })
            .unwrap_or(text.len()),
    )
}

/// An `Authorization: Bearer <token>` header starting at `i`
/// (case-insensitive): the token's `(start, end)`, header kept as written.
fn bearer_token_span(text: &str, index: usize) -> Option<(usize, usize)> {
    const SCHEME: &str = "authorization:";
    const BEARER: &str = "bearer";
    // Compared in place: a lower-cased copy of the rest of the text on every
    // call would make masking a whole captured stream quadratic.
    let rest = text.get(index..)?;
    if !rest.get(..SCHEME.len())?.eq_ignore_ascii_case(SCHEME) {
        return None;
    }
    let after_scheme = rest[SCHEME.len()..].trim_start_matches([' ', '\t']);
    if !after_scheme
        .get(..BEARER.len())?
        .eq_ignore_ascii_case(BEARER)
    {
        return None;
    }
    let after_bearer = &after_scheme[BEARER.len()..];
    if !after_bearer.starts_with([' ', '\t']) {
        return None;
    }
    let token = after_bearer.trim_start_matches([' ', '\t']);
    let token_start = index + (rest.len() - token.len());
    let bytes = text.as_bytes();
    let end = token_end(bytes, token_start, b"._~+/=-");
    (end - token_start >= MIN_SHAPE_TAIL).then_some((token_start, end))
}

/// A prefixed credential starting at `i`: its `(end, replacement)`.
fn prefixed_shape(bytes: &[u8], index: usize) -> Option<(usize, &'static str)> {
    // Longest prefixes first, so `sk-ant-…` is not claimed by `sk-`.
    const PREFIXES: &[(&[u8], &[u8], &str)] = &[
        (b"github_pat_", b"_", "[redacted:github-token]"),
        (b"ghp_", b"", "[redacted:github-token]"),
        (b"sk-ant-", b"-_", "[redacted:api-key]"),
        (b"sk-", b"-_", "[redacted:api-key]"),
        (b"xoxb-", b"-", "[redacted:slack-token]"),
        (b"xoxp-", b"-", "[redacted:slack-token]"),
    ];
    for (prefix, alphabet, replacement) in PREFIXES {
        if bytes[index..].starts_with(prefix) {
            let tail_start = index + prefix.len();
            let end = token_end(bytes, tail_start, alphabet);
            if end - tail_start >= MIN_SHAPE_TAIL {
                return Some((end, replacement));
            }
        }
    }
    // An AWS access key id: `AKIA` plus exactly 16 upper-case/digit chars.
    if bytes[index..].starts_with(b"AKIA") {
        let end = index + 4 + 16;
        if end <= bytes.len()
            && bytes[index + 4..end]
                .iter()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            && (end == bytes.len() || !bytes[end].is_ascii_alphanumeric())
        {
            return Some((end, "[redacted:aws-access-key]"));
        }
    }
    None
}

/// `text` with every high-confidence credential shape masked.
fn mask_shapes(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if at_token_start(bytes, index) {
            if let Some(end) = pem_block_end(text, index) {
                out.push_str("[redacted:private-key]");
                index = end;
                continue;
            }
            if let Some((start, end)) = bearer_token_span(text, index) {
                out.push_str(&text[index..start]);
                out.push_str("[redacted:bearer]");
                index = end;
                continue;
            }
            if let Some((end, replacement)) = prefixed_shape(bytes, index) {
                out.push_str(replacement);
                index = end;
                continue;
            }
        }
        let ch_len = text[index..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&text[index..index + ch_len]);
        index += ch_len;
    }
    out
}

/// The free-text fields of an entry, named as in [`REDACTED_FIELDS`].
pub fn entry_fields(entry: &mut Entry) -> Vec<(&'static str, &mut String)> {
    let mut fields = vec![
        ("entry.said", &mut entry.said),
        ("entry.content", &mut entry.content),
    ];
    if let Some(reason) = &mut entry.retirement_reason {
        fields.push(("entry.retirement_reason", reason));
    }
    if let Some(quote) = &mut entry.quote {
        fields.push(("entry.quote", quote));
    }
    if let Some(evidence) = &mut entry.evidence {
        fields.push(("entry.evidence", evidence));
    }
    if let Some(instruction) = &mut entry.instruction
        && let Some(quote) = &mut instruction.quote
    {
        fields.push(("entry.instruction.quote", quote));
    }
    if let Some(instruction) = &mut entry.removal_instruction
        && let Some(quote) = &mut instruction.quote
    {
        fields.push(("entry.removal_instruction.quote", quote));
    }
    if let Some(window) = &mut entry.window {
        for turn in &mut window.turns {
            fields.push(("entry.window.text", &mut turn.text));
        }
    }
    if let Some(outcome) = &mut entry.outcome {
        if let Some(reason) = &mut outcome.reason {
            fields.push(("entry.outcome.reason", reason));
        }
        if let Some(task) = &mut outcome.task {
            fields.push(("entry.outcome.task", task));
        }
    }
    if let Some(decision) = &mut entry.decision {
        if let Some(rationale) = &mut decision.rationale {
            fields.push(("entry.decision.rationale", rationale));
        }
        if let Some(reason) = &mut decision.reason_quote {
            fields.push(("entry.decision.reason_quote", reason));
        }
        for option in &mut decision.options {
            fields.push(("entry.decision.options", option));
        }
    }
    if let Some(item) = &mut entry.item {
        for option in &mut item.options {
            fields.push(("entry.item.options", option));
        }
        if let Some(why) = &mut item.why {
            fields.push(("entry.item.why", why));
        }
        fields.push(("entry.item.blocked", &mut item.blocked));
        if let Some(answer) = &mut item.answer {
            fields.push(("entry.item.answer.words", &mut answer.words));
        }
        if let Some(closed) = &mut item.closed {
            fields.push(("entry.item.closed.note", &mut closed.note));
        }
    }
    fields
}

/// The free-text fields of a session record; each term and each segment
/// is two fields.
pub fn session_fields(record: &mut SessionRecord) -> Vec<(&'static str, &mut String)> {
    let mut fields = vec![
        ("session.title", &mut record.title),
        ("session.summary", &mut record.summary),
        ("session.goals", &mut record.goals),
        ("session.next", &mut record.next),
    ];
    for term in &mut record.terms {
        fields.push(("session.terms.term", &mut term.term));
        fields.push(("session.terms.said", &mut term.said));
    }
    for segment in &mut record.log {
        fields.push(("session.log.heading", &mut segment.heading));
        fields.push(("session.log.text", &mut segment.text));
    }
    if let Some(change) = &mut record.active_change {
        fields.push(("session.active_change.reason", &mut change.reason));
    }
    fields
}

/// The free-text fields of a proposal; each quote is one field.
pub fn proposal_fields(proposal: &mut Proposal) -> Vec<(&'static str, &mut String)> {
    let mut fields = vec![("proposal.reason", &mut proposal.reason)];
    if let Some(instruction) = &mut proposal.instruction
        && let Some(quote) = &mut instruction.quote
    {
        fields.push(("proposal.instruction.quote", quote));
    }
    fields.extend(
        proposal
            .quotes
            .iter_mut()
            .map(|quote| ("proposal.quotes.text", &mut quote.text)),
    );
    if let Some(candidate) = &mut proposal.candidate {
        fields.push(("proposal.candidate.quote", &mut candidate.quote));
        if let Some(context) = &mut candidate.context {
            fields.push(("proposal.candidate.context", context));
        }
        if let Some(statement) = &mut candidate.statement {
            fields.push(("proposal.candidate.statement", statement));
        }
        if let Some(subject) = &mut candidate.subject {
            fields.push(("proposal.candidate.subject", subject));
        }
        if let Some(evidence) = &mut candidate.evidence {
            fields.push(("proposal.candidate.evidence", evidence));
        }
        if let Some(admitted) = &mut candidate.admitted {
            fields.push(("proposal.candidate.admitted.matched", &mut admitted.matched));
            if let Some(criteria) = &mut admitted.criteria {
                fields.push(("proposal.candidate.admitted.criteria", criteria));
            }
        }
    }
    fields
}

/// Store tag free text.
pub(super) fn tag_fields(tag: &mut crate::StoreTag) -> Vec<(&'static str, &mut String)> {
    vec![("tag.description", &mut tag.description)]
}

pub(super) fn group_fields(draft: &mut crate::group::NewGroup) -> [(&'static str, &mut String); 2] {
    [
        ("group.title", &mut draft.title),
        ("group.kind", &mut draft.kind),
    ]
}
