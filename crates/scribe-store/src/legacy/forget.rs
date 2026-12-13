//! Erase forgotten sessions and entries from already-imported archive rows.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

use crate::driver::sqlite::Conn as Connection;
use crate::entry::{Entry, EntryId};
use crate::error::{Error, Result};
use crate::legacy::archive::{self as rows, ArchiveRow};
use crate::proposal::Proposal;
use crate::repository::document::{PendingArchiveForget, TextDigest};
use crate::session::SessionId;

/// The tag converted issue records carry.
const ISSUE_TAG: &str = "issue";

/// The keys of an audit line's structural fields (`AuditEvent`): timestamps,
/// command paths, statuses, record ids, codes, agent names, counts and the
/// `issue` record's ids, config trigger and hash. They never hold free text,
/// so a forget keeps them, and no entry's words are matched under them.
const AUDIT_STANDARD_KEYS: &[&str] = &[
    "format",
    "at",
    "command",
    "status",
    "target",
    "error_code",
    "author",
    "instruction_session",
    "instruction_message",
    "issue",
    "duration_ms",
];

/// Domain separation prefix for salted SHA-256 digests stored in
/// `pending_archive_forgets` before phase 8.
const ARCHIVE_FORGET_DOMAIN: &[u8] = b"scribe-archive-forget-v1\0";

/// The words a forget erases: cleartext, plus the salted digests a forget
/// recorded before phase 8 for archives it had not cleaned yet.
struct TextMatcher {
    texts: Vec<String>,
    digests: Option<DigestMatcher>,
}

impl TextMatcher {
    fn texts(texts: Vec<String>) -> Self {
        Self {
            texts,
            digests: None,
        }
    }

    fn digests(salt: &str, digests: &[TextDigest], db: &Path) -> Result<Self> {
        Ok(Self {
            texts: Vec::new(),
            digests: Some(DigestMatcher::new(salt, digests, db)?),
        })
    }

    fn matches(&self, haystack: &str) -> bool {
        self.texts
            .iter()
            .any(|text| haystack.contains(text.as_str()))
            || self
                .digests
                .as_ref()
                .is_some_and(|digest| digest.matches_str(haystack))
    }
}

/// Matches text against the salted SHA-256 digests (`{len, sha256}`) a
/// forget recorded, before phase 8, for archives it had not cleaned yet:
/// the archive import replays them on the imported records.
struct DigestMatcher {
    prefix: Sha256,
    digests_by_len: BTreeMap<usize, Vec<[u8; 32]>>,
}

impl DigestMatcher {
    fn new(salt: &str, digests: &[TextDigest], db_path: &Path) -> Result<Self> {
        let mut digests_by_len: BTreeMap<usize, Vec<[u8; 32]>> = BTreeMap::new();
        for digest in digests {
            let bytes = decode_hex_32(&digest.sha256).ok_or_else(|| {
                Error::corrupt(db_path, "pending archive forget digest is not 64 hex chars")
            })?;
            digests_by_len.entry(digest.len).or_default().push(bytes);
        }
        for group in digests_by_len.values_mut() {
            group.sort();
            group.dedup();
        }
        Ok(Self {
            prefix: salted_prefix(salt),
            digests_by_len,
        })
    }

    fn matches_str(&self, haystack: &str) -> bool {
        for (&len, targets) in &self.digests_by_len {
            if len == 0 || haystack.len() < len {
                continue;
            }
            for (start, _) in haystack.char_indices() {
                let Some(end) = start.checked_add(len) else {
                    break;
                };
                if end > haystack.len() {
                    break;
                }
                if !haystack.is_char_boundary(end) {
                    continue;
                }
                let mut hasher = self.prefix.clone();
                hasher.update(&haystack.as_bytes()[start..end]);
                let digest: [u8; 32] = hasher.finalize().into();
                if targets.binary_search(&digest).is_ok() {
                    return true;
                }
            }
        }
        false
    }
}

pub(super) fn scrub_pending_entry(
    conn: &Connection,
    db: &Path,
    item: &PendingArchiveForget,
) -> Result<()> {
    let matcher = TextMatcher::digests(&item.salt, &item.digests, db)?;
    scrub_entry_with(conn, db, &item.entry, None, matcher)?;
    Ok(())
}

/// Whether a value is the string `s`.
fn is_str(value: Option<&Value>, predicate: impl Fn(&str) -> bool) -> bool {
    value.and_then(Value::as_str).is_some_and(predicate)
}

/// Whether any string anywhere in `value` satisfies `f`.
fn any_string(value: &Value, operation: &dyn Fn(&str) -> bool) -> bool {
    match value {
        Value::String(text) => operation(text),
        Value::Array(items) => items.iter().any(|value| any_string(value, operation)),
        Value::Object(map) => map.values().any(|value| any_string(value, operation)),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

/// The marker a cite to an erased session carries (`Cite::mark_deleted`).
fn deleted_cite(cite: &mut Map<String, Value>) {
    cite.insert("session".into(), json!("deleted"));
    cite.insert("message".into(), Value::Null);
    cite.insert("at".into(), json!("1970-01-01T00:00:00Z"));
    cite.insert("prompt_sha256".into(), json!(""));
    cite.insert("line".into(), json!(0));
    cite.insert("cwd".into(), json!(""));
}

/// Erase session `id` (`s-<number>` too) from the archive tables. Returns
/// how many of the session's own records (its record and checkpoints) were
/// deleted, and whether anything changed.
pub(crate) fn scrub_session(
    conn: &Connection,
    db: &Path,
    id: &SessionId,
    number: Option<std::num::NonZeroU64>,
) -> Result<(usize, bool)> {
    let number = number.map(|number| format!("s-{number}"));
    let matches = |value: &str| value == id.as_str() || number.as_deref() == Some(value);
    let named = |value: &str| matches(value.strip_prefix("session:").unwrap_or(value));
    let mut own = 0;
    let mut changed = false;
    let mut removed: Vec<String> = Vec::new();
    // Entries first: the claims and pickups about an entry this removes
    // go with it.
    for row in rows::records(conn, db, &["entry"])? {
        let mut record = row.record.clone();
        let remove = match record.get_mut("front").and_then(Value::as_object_mut) {
            Some(front) => detach_entry(front, &matches),
            None => any_string(&record, &|text| text.contains(id.as_str())),
        };
        if remove {
            if let Some(entry) = record.pointer("/front/id").and_then(Value::as_str) {
                removed.push(entry.to_owned());
            }
            rows::delete(conn, db, row.id)?;
            changed = true;
        } else if record != row.record {
            rows::update(conn, db, row.id, &record)?;
            changed = true;
        }
    }
    let kinds = [
        "session",
        "checkpoint",
        "claims",
        "control",
        "marks",
        "pickups",
        "audit",
        "other",
    ];
    for row in rows::records(conn, db, &kinds)? {
        let mut record = row.record.clone();
        let mut delete = false;
        match row.kind.as_str() {
            "session" | "checkpoint" => {
                let of_session = match record.pointer("/front/id") {
                    Some(value) => is_str(Some(value), matches),
                    None => {
                        any_string(&record, &|text| text.contains(id.as_str()))
                            || row.path.contains(id.as_str())
                    }
                };
                if of_session {
                    own += 1;
                    delete = true;
                }
            }
            "other" => {
                delete = row.path.contains(id.as_str())
                    || any_string(&record, &|text| text.contains(id.as_str()));
            }
            "claims" => match record.get_mut("proposals").and_then(Value::as_array_mut) {
                Some(claims) => detach_claims(claims, &matches, &removed),
                None => delete = any_string(&record, &|text| text.contains(id.as_str())),
            },
            "control" => {
                for key in ["sessions", "codex_cursors"] {
                    if let Some(map) = record.get_mut(key).and_then(Value::as_object_mut) {
                        map.retain(|sid, _| !matches(sid));
                    }
                }
                if let Some(map) = record.get_mut("sessions").and_then(Value::as_object_mut) {
                    for switch in map.values_mut() {
                        if let Some(links) = switch
                            .get_mut("pending_links")
                            .and_then(Value::as_array_mut)
                        {
                            links.retain(|link| {
                                !(is_str(link.get("kind"), |key| key == "continues")
                                    && is_str(link.get("session"), matches))
                            });
                        }
                    }
                }
            }
            "marks" => {
                if let Some(marks) = record.get_mut("marks").and_then(Value::as_array_mut) {
                    marks.retain(|mark| !is_str(mark.get("session"), matches));
                }
            }
            "pickups" => {
                if let Some(pickups) = record.get_mut("pickups").and_then(Value::as_array_mut) {
                    pickups.retain(|pickup| {
                        !is_str(pickup.get("entry"), |entry| {
                            removed.iter().any(|reply| reply == entry)
                        })
                    });
                }
            }
            "audit" => match record.as_object_mut() {
                Some(line) => {
                    let related = is_str(line.get("target"), named)
                        || is_str(line.get("instruction_session"), matches)
                        || is_str(
                            line.get("issue").and_then(|issue| issue.get("session")),
                            matches,
                        );
                    if related {
                        line.retain(|key, _| AUDIT_STANDARD_KEYS.contains(&key.as_str()));
                    }
                }
                None => delete = any_string(&record, &|text| text.contains(id.as_str())),
            },
            _ => {}
        }
        if delete {
            rows::delete(conn, db, row.id)?;
            changed = true;
        } else if record != row.record {
            rows::update(conn, db, row.id, &record)?;
            changed = true;
        }
    }
    Ok((own, changed))
}

/// Detach an archived entry's frontmatter from the erased session, as the
/// live store detaches an entry. `true` when the entry goes: a handoff
/// naming the session, or scribe's own record of it.
fn detach_entry(front: &mut Map<String, Value>, matches: &dyn Fn(&str) -> bool) -> bool {
    let names_session = |value: &Value| {
        value
            .as_str()
            .and_then(|reply| reply.strip_prefix("session:"))
            .is_some_and(matches)
    };
    let related_names = front
        .get("related")
        .and_then(Value::as_array)
        .is_some_and(|related| related.iter().any(names_session));
    if is_str(front.get("tag"), |token| {
        token == crate::handoff::HANDOFF_TAG
    }) && related_names
    {
        return true;
    }
    let cited = front
        .get("cite")
        .and_then(|cited| cited.get("session"))
        .and_then(Value::as_str)
        .is_some_and(|text| text != "deleted" && matches(text));
    if cited {
        if is_str(
            front.get("author").and_then(|answer| answer.get("kind")),
            |key| key == "scribe",
        ) {
            return true;
        }
        if let Some(cite) = front.get_mut("cite").and_then(Value::as_object_mut) {
            deleted_cite(cite);
        }
        if let Some(from) = front.get_mut("content_from").and_then(Value::as_object_mut)
            && is_str(from.get("kind"), |key| key == "message")
        {
            from.insert("message".into(), json!("deleted"));
            from.insert("at".into(), json!("1970-01-01T00:00:00Z"));
        }
        if front.contains_key("window") {
            front.insert("window".into(), Value::Null);
        }
    }
    if is_str(front.get("evidence"), |entry| {
        entry.strip_prefix("session:").is_some_and(matches)
    }) {
        front.insert("evidence".into(), json!("session:deleted"));
    }
    if related_names {
        if let Some(related) = front.get_mut("related").and_then(Value::as_array_mut) {
            related.retain(|related| !names_session(related));
            if !related.iter().any(|record| record == "session:deleted") {
                related.push(json!("session:deleted"));
            }
        }
        if front
            .get("decision")
            .is_some_and(|document| !document.is_null())
        {
            front.insert("quote".into(), Value::Null);
            if let Some(decision) = front.get_mut("decision").and_then(Value::as_object_mut) {
                decision.insert("reason_quote".into(), Value::Null);
            }
        }
    }
    if let Some(item) = front.get_mut("item").and_then(Value::as_object_mut)
        && is_str(
            item.get("answer").and_then(|object| object.get("session")),
            matches,
        )
    {
        item.insert("answer".into(), Value::Null);
    }
    for key in ["instruction", "removal_instruction"] {
        if let Some(instruction) = front.get_mut(key).and_then(Value::as_object_mut)
            && is_str(instruction.get("session"), matches)
        {
            instruction.insert("quote".into(), Value::Null);
        }
    }
    false
}

/// Detach archived claims from the erased session: a claim sourced from it,
/// or about an entry the forget removed, goes; a settlement or instruction
/// from it loses its quote and cite.
fn detach_claims(claims: &mut Vec<Value>, matches: &dyn Fn(&str) -> bool, removed: &[String]) {
    let removed_entry =
        |value: Option<&Value>| is_str(value, |entry| removed.iter().any(|reply| reply == entry));
    claims.retain(|claim| {
        let source = is_str(claim.pointer("/candidate/cite/session"), |source| {
            source != "deleted" && matches(source)
        });
        !(source || removed_entry(claim.get("older")) || removed_entry(claim.get("newer")))
    });
    for claim in claims.iter_mut() {
        let Some(claim) = claim.as_object_mut() else {
            continue;
        };
        let settled = is_str(
            claim
                .get("settled_by")
                .and_then(|claim| claim.get("session")),
            |settled| settled != "deleted" && matches(settled),
        );
        let instructed = is_str(
            claim
                .get("instruction")
                .and_then(|instructed| instructed.get("session")),
            matches,
        );
        if settled || instructed {
            if let Some(instruction) = claim.get_mut("instruction").and_then(Value::as_object_mut) {
                instruction.insert("quote".into(), Value::Null);
            }
            if settled
                && let Some(cite) = claim.get_mut("settled_by").and_then(Value::as_object_mut)
            {
                deleted_cite(cite);
            }
        }
    }
}

/// Erase entry `entry` from the archive tables: its archived files, the
/// issue record it was converted from, the claims about it, and every
/// audit line whose free-text fields carry its words (`proposals` names
/// the live claims whose texts are erased with it). Returns whether
/// anything changed.
pub(crate) fn scrub_entry(
    conn: &Connection,
    db: &Path,
    entry: &Entry,
    proposals: &[Proposal],
) -> Result<bool> {
    let texts = erased_texts(entry, proposals);
    scrub_entry_with(conn, db, &entry.id, Some(entry), TextMatcher::texts(texts))
}

/// [`scrub_entry`] for the entry `id`, matching erased texts with `matcher`.
fn scrub_entry_with(
    conn: &Connection,
    db: &Path,
    id: &EntryId,
    entry: Option<&Entry>,
    mut matcher: TextMatcher,
) -> Result<bool> {
    let id_str = id.to_string();
    let mut changed = false;
    // Gather the archived copies' words first, so an audit line that holds
    // a pre-edit text is found too.
    let mut doomed = Vec::new();
    for row in rows::records(conn, db, &["entry", "issue", "claims"])? {
        match row.kind.as_str() {
            "entry" if is_str(row.record.pointer("/front/id"), |text| text == id_str) => {
                archived_entry_texts(&row.record, &mut matcher.texts);
                doomed.push(row.id);
            }
            "issue" if is_issue_source(&row, id, entry, &matcher) => {
                push_text(&mut matcher.texts, row.record.get("body"));
                push_text(&mut matcher.texts, row.record.get("text"));
                doomed.push(row.id);
            }
            "claims" => {
                if let Some(claims) = row.record.get("proposals").and_then(Value::as_array) {
                    for claim in claims {
                        claim_texts(claim, &id_str, &mut matcher.texts);
                    }
                }
            }
            _ => {}
        }
    }
    matcher.texts.retain(|text| !text.trim().is_empty());
    matcher.texts.sort();
    matcher.texts.dedup();
    for row in rows::records(conn, db, &["audit"])? {
        let carries = match &row.record {
            Value::Object(map) => map.iter().any(|(key, value)| {
                !AUDIT_STANDARD_KEYS.contains(&key.as_str())
                    && any_string(value, &|text| matcher.matches(text))
            }),
            other @ (Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)) => any_string(other, &|text| matcher.matches(text)),
        };
        if carries {
            rows::delete(conn, db, row.id)?;
            changed = true;
        }
    }
    for row in rows::records(conn, db, &["claims"])? {
        let mut record = row.record.clone();
        if let Some(claims) = record.get_mut("proposals").and_then(Value::as_array_mut) {
            forget_claims(claims, &id_str);
        }
        if record != row.record {
            rows::update(conn, db, row.id, &record)?;
            changed = true;
        }
    }
    for row in rows::records(conn, db, &["pickups", "marks"])? {
        let mut record = row.record.clone();
        for key in ["pickups", "marks"] {
            if let Some(list) = record.get_mut(key).and_then(Value::as_array_mut) {
                list.retain(|item| !is_str(item.get("entry"), |entry| entry == id_str));
            }
        }
        if record != row.record {
            rows::update(conn, db, row.id, &record)?;
            changed = true;
        }
    }
    for id in doomed {
        rows::delete(conn, db, id)?;
        changed = true;
    }
    Ok(changed)
}

/// Whether an archived issue record is the source of the converted entry
/// `id`: its body holds the entry's verified quote, or (for a replayed
/// forget) its text matches the erased digests.
fn is_issue_source(
    row: &ArchiveRow,
    id: &EntryId,
    entry: Option<&Entry>,
    matcher: &TextMatcher,
) -> bool {
    if id.tag().as_str() != ISSUE_TAG {
        return false;
    }
    let body = row
        .record
        .get("body")
        .or_else(|| row.record.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    match entry {
        Some(entry) => entry
            .quote
            .as_deref()
            .is_some_and(|quote| !quote.trim().is_empty() && body.contains(quote)),
        None => matcher.matches(body),
    }
}

/// Trimmed: a Markdown body ends in a newline the same words elsewhere (an
/// audit line's free text, a claim's quote) do not carry.
fn push_text(out: &mut Vec<String>, value: Option<&Value>) {
    if let Some(text) = value.and_then(Value::as_str).map(str::trim)
        && !text.is_empty()
    {
        out.push(text.to_owned());
    }
}

/// The free-text fields of an archived entry, as `erased_texts` reads a
/// live one (`redact::entry_fields`): the body, what was said and quoted,
/// and a decision's or open item's reasons, options, answer and note. Its
/// structural values (the answer location, authors, ids, cites, times) are
/// not the entry's words, so an audit line that shares only those stays.
fn archived_entry_texts(record: &Value, out: &mut Vec<String>) {
    push_text(out, record.get("body"));
    push_text(out, record.get("text"));
    let Some(front) = record.get("front") else {
        return;
    };
    for pointer in [
        "/said",
        "/quote",
        "/evidence",
        "/retirement_reason",
        "/instruction/quote",
        "/removal_instruction/quote",
        "/outcome/reason",
        "/decision/rationale",
        "/decision/reason_quote",
        "/item/why",
        "/item/blocked",
        "/item/answer/words",
        "/item/closed/note",
    ] {
        push_text(out, front.pointer(pointer));
    }
    if let Some(turns) = front.pointer("/window/turns").and_then(Value::as_array) {
        for turn in turns {
            push_text(out, turn.get("text"));
        }
    }
    for pointer in ["/decision/options", "/item/options"] {
        if let Some(options) = front.pointer(pointer) {
            strings(options, out);
        }
    }
}

fn strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(_) => push_text(out, Some(value)),
        Value::Array(items) => items.iter().for_each(|value| strings(value, out)),
        Value::Object(map) => map.values().for_each(|value| strings(value, out)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// The texts of an archived claim about entry `id`.
fn claim_texts(claim: &Value, id: &str, out: &mut Vec<String>) {
    let about = is_str(claim.get("older"), |text| text == id)
        || is_str(claim.get("newer"), |text| text == id);
    if about {
        push_text(out, claim.get("reason"));
        if let Some(candidate) = claim.get("candidate") {
            for key in ["quote", "context", "statement", "subject", "evidence"] {
                push_text(out, candidate.get(key));
            }
            push_text(out, candidate.pointer("/admitted/matched"));
        }
        push_text(out, claim.pointer("/instruction/quote"));
    }
    if let Some(quotes) = claim.get("quotes").and_then(Value::as_array) {
        for quote in quotes {
            if is_str(quote.get("entry"), |text| text == id) {
                push_text(out, quote.get("text"));
            }
        }
    }
}

/// Archived claims after entry `id` is erased: a claim about it goes, and
/// a quote of it in any other claim loses its text.
fn forget_claims(claims: &mut Vec<Value>, id: &str) {
    claims.retain(|claim| {
        !(is_str(claim.get("older"), |text| text == id)
            || is_str(claim.get("newer"), |text| text == id))
    });
    for claim in claims {
        if let Some(quotes) = claim.get_mut("quotes").and_then(Value::as_array_mut) {
            for quote in quotes {
                if is_str(quote.get("entry"), |text| text == id)
                    && let Some(quote) = quote.as_object_mut()
                {
                    quote.insert("text".into(), json!(""));
                }
            }
        }
    }
}

fn salted_prefix(salt: &str) -> Sha256 {
    let mut hasher = Sha256::new();
    hasher.update(ARCHIVE_FORGET_DOMAIN);
    hasher.update(salt.as_bytes());
    hasher.update(b"\0");
    hasher
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let nibble = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
        let hi = nibble(pair[0])?;
        let lo = nibble(pair[1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

fn push_non_empty(out: &mut Vec<String>, text: &str) {
    if !text.trim().is_empty() {
        out.push(text.to_owned());
    }
}

fn collect_proposal_texts(id: &EntryId, proposals: &[Proposal], out: &mut Vec<String>) {
    for proposal in proposals {
        if proposal.older == *id || proposal.newer.as_ref() == Some(id) {
            push_non_empty(out, &proposal.reason);
            if let Some(candidate) = &proposal.candidate {
                push_non_empty(out, &candidate.quote);
                for opt in [
                    candidate.context.as_deref(),
                    candidate.statement.as_deref(),
                    candidate.subject.as_deref(),
                    candidate.evidence.as_deref(),
                    candidate
                        .admitted
                        .as_ref()
                        .map(|admitted| admitted.matched.as_str()),
                ]
                .into_iter()
                .flatten()
                {
                    push_non_empty(out, opt);
                }
            }
            if let Some(quote) = proposal
                .instruction
                .as_ref()
                .and_then(|instruction| instruction.quote.as_deref())
            {
                push_non_empty(out, quote);
            }
        }
        for other_quote in proposal.quotes.iter().filter(|quote| quote.entry == *id) {
            push_non_empty(out, &other_quote.text);
        }
    }
}

/// The texts erased with `entry`: every free-text field the redactor
/// lists, except the outcome's Orbit task id (not the user's words, and it
/// would match unrelated audit lines), then the live claims' texts.
fn erased_texts(entry: &Entry, proposals: &[Proposal]) -> Vec<String> {
    let mut out = Vec::new();
    let mut record = entry.clone();
    for (name, text) in crate::redact::entry_fields(&mut record) {
        if !name.ends_with(".outcome.task") {
            push_non_empty(&mut out, text);
        }
    }
    collect_proposal_texts(&entry.id, proposals, &mut out);
    out.sort();
    out.dedup();
    out
}
