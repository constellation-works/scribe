//! Memory verbs: acknowledging a `now` item, forgetting an item, restoring a
//! profile revision, and the profile refresh's read and write (§15.4–§15.6).
//! Each decides inside one store write, over the memory rows and the files
//! as the open journals leave them ([`Memory::commit`](scribe_store::repository::Memory::commit)).

use scribe_tools::memory_refresh::ProfileSession;
use scribe_tools::memory_refresh::{ApplyRefreshRequest, Basis};
use std::collections::BTreeSet;
use time::OffsetDateTime;

use super::rule::{self as memory, profile};
use super::writer::{self, Caller, NotNow, Words, WriterTurn};
use crate::app::tag::ConfigReads;
use crate::app::tag::check_agent_author;
use crate::entry::EntryStatus;
use crate::store::refusal;
use crate::store::repository::{ARCHIVED_KINDS, HINT_KINDS, HistoryRow, MemoryCommit};
use crate::store::{CloseOutcome, Milestone, NowItem, Stem};
use crate::store::{bare, not_found};
use crate::{AuthorName, MemoryShown, Redactor, Result, SessionId, Store, WriteRefusal};

/// The most sessions one refresh reads.
pub const REFRESH_SESSIONS: usize = 40;

/// Each session's summary in a refresh, in characters.
pub const REFRESH_SUMMARY_CHARS: usize = 1500;

/// How many sessions a refresh reads verbatim.
pub const REFRESH_VERBATIM_SESSIONS: usize = 3;

/// Each verbatim session's user text, in characters.
pub const REFRESH_VERBATIM_CHARS: usize = 12_000;

/// What `memory refresh` reads before it asks the model (§15.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileInputs {
    /// The current profile, or the empty template.
    pub profile: String,
    /// Its Pinned section, which the rebuild copies.
    pub pinned: String,
    /// The user's hand edits since the last revision.
    pub corrections: Option<String>,
    /// Migrated `profile` and `projects` items, for a first profile.
    pub hints: Vec<String>,
    /// The sessions read, oldest first.
    pub sessions: Vec<ProfileSession>,
    /// Sessions after the cursor left for later runs.
    pub backlog: usize,
    /// Open `now` items still ahead or within their 14 days.
    pub now: Vec<NowItem>,
    /// `now` items to settle: past their 14 days, or closed by a session.
    pub passed: Vec<NowItem>,
    /// Every milestone.
    pub milestones: Vec<Milestone>,
    /// Active user-backed preference entries
    /// ([`Entry::is_user_backed`](crate::entry::Entry::is_user_backed)):
    /// id and what they say.
    pub preferences: Vec<(String, String)>,
    /// Every tag name in the table, which the profile may cite.
    pub tags: Vec<String>,
    /// Every entry id, which the profile may cite.
    pub known: BTreeSet<String>,
    /// Where the cursor moves once the profile is written: the last session read.
    pub cursor_to: Option<(OffsetDateTime, SessionId)>,
    /// What the write checks has not changed since these inputs were read.
    pub basis: Basis,
}

impl ProfileInputs {
    /// Whether a refresh has nothing to do: no session after the cursor, no
    /// hand edit and no passed `now` item. It then calls no model and writes
    /// nothing.
    #[must_use]
    pub fn nothing_new(&self) -> bool {
        self.sessions.is_empty() && self.corrections.is_none() && self.passed.is_empty()
    }
}

/// What `memory refresh` wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefreshWritten {
    /// The new profile revision, when the profile changed.
    pub revision: Option<i64>,
    /// Milestones written, by stem.
    pub milestones: Vec<String>,
    /// Passed `now` items removed (to a milestone or to history), by stem.
    pub removed: Vec<String>,
    /// Sessions read.
    pub sessions: usize,
    /// Sessions after the new cursor left for later runs.
    pub backlog: usize,
}

/// Current memory and the refresh scope verified under the store lock.
struct RefreshCommitState<'a> {
    files: &'a crate::store::repository::MemoryFiles,
    latest: Option<&'a crate::store::repository::Revision>,
    closed: Option<&'a crate::store::repository::Revision>,
    pinned: &'a str,
    tags: &'a [String],
    known: &'a BTreeSet<String>,
    passed: &'a [NowItem],
    backlog: usize,
    cursor_to: Option<&'a (OffsetDateTime, SessionId)>,
}

/// The memory verbs, implemented for [`Store`].
pub trait MemoryVerbs {
    /// Mark a `now` item raised in `session` by the agent `author`
    /// (`memory ack`, §15.4): it limits unprompted mentions. The same
    /// session again changes nothing.
    ///
    /// # Errors
    ///
    /// `reserved_author`, `usage_error` for `profile`,
    /// `memory_not_found`, `memory_not_now` (a milestone), and store failures.
    fn ack_memory(
        &self,
        id: &str,
        session: SessionId,
        author: AuthorName,
        now: OffsetDateTime,
    ) -> Result<(NowItem, bool)>;

    /// Forget a `now` item or milestone for good for the agent `author`
    /// (§15.5): its file removed and its history rows deleted. The profile
    /// is corrected by editing it, not forgotten.
    ///
    /// # Errors
    ///
    /// `reserved_author`, `usage_error` for `profile`,
    /// `memory_not_found`, and store failures.
    fn forget_memory(
        &self,
        id: &str,
        author: AuthorName,
        now: OffsetDateTime,
    ) -> Result<MemoryShown>;

    /// Write profile revision `n` back as a new revision (`memory
    /// restore`). Restoring the revision the profile already is changes
    /// nothing.
    ///
    /// # Errors
    ///
    /// `revision_not_found`, and store failures.
    fn restore_profile(&self, count: i64, now: OffsetDateTime) -> Result<Option<i64>>;

    /// What `memory refresh` sends the model (§15.6), read under the lock
    /// after any replay and migration, which it may write. The hand-edit
    /// diff (taken between the masked documents), hints, session summaries,
    /// verbatim turns and preference statements pass `redactor` as whole
    /// texts before they are split, prefixed or cut to their bounds, so no
    /// such step keeps part of a masked value.
    ///
    /// # Errors
    ///
    /// A session or entry file that does not parse, and store failures.
    fn profile_inputs(&self, now: OffsetDateTime, redactor: &Redactor) -> Result<ProfileInputs>;

    /// [`MemoryVerbs::profile_inputs`] for Scribe's own worker
    /// (docs/design/worker/2_design.md §6), or why it writes no profile
    /// now. Whether `worker` still stands, whose words the request can
    /// hold, the user's choice of a writer and when the profile was last
    /// written are read in the one write that reads the inputs, so nothing
    /// recorded in between is sent unasked.
    ///
    /// # Errors
    ///
    /// As [`MemoryVerbs::profile_inputs`].
    fn profile_inputs_for(
        &self,
        now: OffsetDateTime,
        redactor: &Redactor,
        worker: &WriterTurn,
    ) -> Result<std::result::Result<ProfileInputs, NotNow>>;

    /// Check a prepared refresh apply request against the live store and commit
    /// it (§15.6, §19.3.5): re-checks `Basis`, forgotten sessions,
    /// `profile::check`, milestone bounds and sensitive gates under the write
    /// lock, and recomputes the passed `now` items and the sessions the
    /// cursor covers instead of trusting the request's derived fields.
    ///
    /// # Errors
    ///
    /// `memory_changed`, `invalid_id`, a `profile_*` refusal, or store failures.
    /// `summaries_changed` for the plugin's routine once any provider's
    /// summary switch has been set, and for a worker once what its run
    /// began with no longer stands or the rule no longer names its
    /// provider.
    fn write_refresh_prepared(
        &self,
        request: &ApplyRefreshRequest,
        redactor: &Redactor,
        guard: &memory::Guard,
        now: OffsetDateTime,
        by: Caller,
    ) -> Result<RefreshWritten>;
}

impl MemoryVerbs for Store {
    fn ack_memory(
        &self,
        id: &str,
        session: SessionId,
        author: AuthorName,
        now: OffsetDateTime,
    ) -> Result<(NowItem, bool)> {
        check_agent_author(&author)?;
        if id.trim() == "profile" {
            return Err(refusal(
                WriteRefusal::InvalidId,
                format!("{id} is a reserved memory file; only now items can be acknowledged"),
            ));
        }
        self.write(|tx| {
            let stem = bare(id).to_owned();
            let ((item, changed), _) = tx.memory().commit(now, |rows, files| {
                let Some(mut item) = files
                    .now
                    .iter()
                    .find(|item| item.stem.as_str() == stem)
                    .cloned()
                else {
                    if files
                        .milestones
                        .iter()
                        .any(|milestone| milestone.stem.as_str() == stem)
                    {
                        return Err(refusal(
                            WriteRefusal::MemoryNotNow,
                            format!("{stem} is a milestone; only now items are acknowledged"),
                        ));
                    }
                    return Err(not_found(id, self.root()));
                };
                if item
                    .raised
                    .as_ref()
                    .is_some_and(|raised| raised.session == session)
                {
                    return Ok((MemoryCommit::default(), (item, false)));
                }
                item.raised = Some(crate::store::Raised {
                    at: now,
                    session: session.clone(),
                });
                let commit = MemoryCommit {
                    ops: vec![rows.now_op(&item)?],
                    ..MemoryCommit::default()
                };
                Ok((commit, (item, true)))
            })?;
            Ok((item, changed))
        })
    }

    fn forget_memory(
        &self,
        id: &str,
        author: AuthorName,
        now: OffsetDateTime,
    ) -> Result<MemoryShown> {
        check_agent_author(&author)?;
        if id.trim() == "profile" {
            return Err(refusal(
                WriteRefusal::InvalidId,
                "the profile is not forgotten: edit memory/profile.md outside Pinned, and the next refresh takes the edit as a correction",
            ));
        }
        self.write(|tx| {
            let stem = bare(id).to_owned();
            let (shown, journal) = tx.memory().commit(now, |rows, files| {
                let (shown, op) =
                    if let Some(item) = files.now.iter().find(|item| item.stem.as_str() == stem) {
                        (MemoryShown::Now(item.clone()), rows.remove_now(&item.stem))
                    } else if let Some(item) = files
                        .milestones
                        .iter()
                        .find(|milestone| milestone.stem.as_str() == stem)
                    {
                        (
                            MemoryShown::Milestone(item.clone()),
                            rows.remove_milestone(&item.stem),
                        )
                    } else {
                        // A file the store upgrade retired survives only as a
                        // history row; forgetting it erases that row, the turns
                        // it cites and every journal copy of the file.
                        let row = rows
                            .history(ARCHIVED_KINDS)?
                            .into_iter()
                            .rfind(|row| row.item == stem)
                            .ok_or_else(|| not_found(id, self.root()))?;
                        let op = match (row.kind.as_str(), stem.parse::<Stem>()) {
                            ("milestones", Ok(stem)) => rows.remove_milestone(&stem),
                            (_, Ok(stem)) => rows.remove_now(&stem),
                            (_, Err(_)) => return Err(not_found(id, self.root())),
                        };
                        let commit = MemoryCommit {
                            ops: vec![op],
                            forget_history: vec![stem.clone()],
                            forget_messages: vec![stem.clone()],
                            ..MemoryCommit::default()
                        };
                        return Ok((commit, MemoryShown::Archived(row)));
                    };
                let commit = MemoryCommit {
                    ops: vec![op],
                    forget_history: vec![stem.clone()],
                    forget_messages: vec![stem.clone()],
                    ..MemoryCommit::default()
                };
                Ok((commit, shown))
            })?;
            // Keep the removal operation and discard earlier copies of this
            // file, including copies in already closed journals.
            tx.memory().scrub_copies(&journal)?;
            Ok(shown)
        })
    }

    fn restore_profile(&self, revision: i64, now: OffsetDateTime) -> Result<Option<i64>> {
        self.write(|tx| {
            let (_, journal) = tx.memory().commit(now, |rows, files| {
                let (latest, closed) = rows.revisions()?;
                let stored = rows.revision(revision)?.ok_or_else(|| {
                    let message = match latest.as_ref().map(|latest| latest.number) {
                        Some(number) => {
                            format!("no profile revision {revision}; the latest is {number}")
                        }
                        None => format!(
                            "no profile revision {revision}; no profile revision has been stored yet"
                        ),
                    };
                    refusal(WriteRefusal::RevisionNotFound, message)
                })?;
                if let (Some(file), Some(closed)) = (&files.profile, &closed)
                    && closed.file_sha256.as_deref() != Some(rows.digest(file).as_str())
                {
                    return Err(refusal(
                        WriteRefusal::ProfileEdited,
                        "profile has pending hand edits; refresh first to preserve them".to_owned(),
                    ));
                }
                let same = latest.is_some_and(|latest| latest.content == stored.content)
                    && files.profile.as_deref() == Some(stored.content.as_str());
                if same {
                    return Ok((MemoryCommit::default(), ()));
                }
                let commit = MemoryCommit {
                    ops: vec![rows.profile_op(&stored.content)],
                    revision: Some(stored.content),
                    ..MemoryCommit::default()
                };
                Ok((commit, ()))
            })?;
            Ok(journal.revision())
        })
    }

    fn profile_inputs(&self, now: OffsetDateTime, redactor: &Redactor) -> Result<ProfileInputs> {
        match read_profile_inputs(self, now, redactor, None)? {
            Ok(inputs) => Ok(inputs),
            // Only a worker's read is ever refused.
            Err(_) => Err(crate::Error::ProfileWriterChanged),
        }
    }

    fn profile_inputs_for(
        &self,
        now: OffsetDateTime,
        redactor: &Redactor,
        worker: &WriterTurn,
    ) -> Result<std::result::Result<ProfileInputs, NotNow>> {
        read_profile_inputs(self, now, redactor, Some(worker))
    }

    fn write_refresh_prepared(
        &self,
        request: &ApplyRefreshRequest,
        redactor: &Redactor,
        guard: &memory::Guard,
        now: OffsetDateTime,
        by: Caller,
    ) -> Result<RefreshWritten> {
        write_refresh(self, request, redactor, guard, now, by)
    }
}

/// [`MemoryVerbs::profile_inputs`], and for a `worker` its turn and the
/// rule, all in one write.
fn read_profile_inputs(
    store: &Store,
    now: OffsetDateTime,
    redactor: &Redactor,
    worker: Option<&WriterTurn>,
) -> Result<std::result::Result<ProfileInputs, NotNow>> {
    store.write(|tx| {
        // The turn first: a run whose switch or choice changed reads
        // nothing more.
        let gate = match worker {
            Some(began) => {
                let switch = tx.sessions().summaries_now(began.provider)?;
                let turn = tx.sessions().profile_turn_now()?;
                if !writer::stands(began, switch, &turn) {
                    return Ok(Err(NotNow::Changed));
                }
                Some((began.provider, turn))
            }
            None => None,
        };
        let config = tx.tags().config()?;
        let (entries, skipped) = tx.entries().all()?;
        if let Some(bad) = skipped.into_iter().next() {
            return Err(bad.error);
        }
        let mut loaded = tx.sessions().loaded()?;
        if let Some((_, bad)) = loaded.skipped.pop() {
            return Err(bad.error);
        }
        let forgotten = std::mem::take(&mut loaded.forgotten);
        let control = std::mem::take(&mut loaded.control);
        let records = loaded.records;
        let today = now.date();
        let (inputs, _) = tx.memory().commit(now, |rows, files| {
            let (latest, closed) = rows.revisions()?;
            // What an old store kept of its profile goes into the first
            // request only, and the rule below counts what is sent.
            let old = if latest.is_none() {
                rows.history(HINT_KINDS)?
            } else {
                Vec::new()
            };
            if let Some((provider, turn)) = &gate {
                let first = rows.revision(1)?.map(|first| first.created);
                let since = writer::since(first, files.profile.is_some());
                let hints = !old.is_empty();
                let words = Words::of(&entries, &records, &control, &forgotten, since, hints);
                let written = latest.as_ref().map(|revision| revision.created);
                let not_now = writer::refused(*provider, turn, &words)
                    .or_else(|| (!writer::due(now, turn, written)).then_some(NotNow::Young));
                if let Some(not_now) = not_now {
                    return Ok((MemoryCommit::default(), Err(not_now)));
                }
            }
            let cursor = rows.cursor()?;
            let file_sha = files.profile.as_deref().map(|text| rows.digest(text));
            let current = files
                .profile
                .clone()
                .or_else(|| latest.as_ref().map(|revision| revision.content.clone()))
                .unwrap_or_else(profile::template);
            // Whether the user edited is read from the raw text, so an edit
            // only to masked text still counts; the diff the model reads is
            // taken between the masked documents, before its prefixes and
            // bound can split a value the redactor would mask.
            let corrections = match (&files.profile, &closed) {
                (Some(file), Some(closed))
                    if closed.file_sha256.as_deref() != file_sha.as_deref()
                        && !profile::diff(&closed.content, file).is_empty() =>
                {
                    Some(profile::diff(
                        &redactor.mask(&closed.content),
                        &redactor.mask(file),
                    ))
                }
                _ => None,
            };
            let pinned = profile::pinned(&current)
                .or_else(|| {
                    closed
                        .as_ref()
                        .and_then(|revision| profile::pinned(&revision.content))
                })
                .unwrap_or_default()
                .to_owned();
            let hints = old
                .into_iter()
                .map(|row| {
                    let text = redactor.mask(&row.text);
                    let first = text.lines().next().unwrap_or_default();
                    format!("{} ({}): {first}", row.kind, row.item)
                })
                .collect();
            let mut due: Vec<&crate::SessionRecord> = records
                .iter()
                .filter(|record| record.active && after_cursor(record, cursor.as_ref()))
                .collect();
            due.sort_by(|left, right| {
                (left.updated, left.id.as_str()).cmp(&(right.updated, right.id.as_str()))
            });
            let backlog = due.len().saturating_sub(REFRESH_SESSIONS);
            due.truncate(REFRESH_SESSIONS);
            let signals = rows.signals()?;
            let mut texts = Vec::new();
            for session_record in &due {
                texts.push(rows.user_text(session_record.id.as_str())?);
            }
            let mut ranked: Vec<usize> = (0..due.len()).collect();
            ranked.sort_by(|&left, &right| {
                let sa = signals.get(due[left].id.as_str()).copied().unwrap_or(0);
                let sb = signals.get(due[right].id.as_str()).copied().unwrap_or(0);
                sb.cmp(&sa).then_with(|| {
                    texts[right]
                        .chars()
                        .count()
                        .cmp(&texts[left].chars().count())
                })
            });
            let verbatim: BTreeSet<usize> = ranked
                .into_iter()
                .filter(|&index| !texts[index].is_empty())
                .take(REFRESH_VERBATIM_SESSIONS)
                .collect();
            let sessions = due
                .iter()
                .enumerate()
                .map(|(index, record)| ProfileSession {
                    id: record.id.to_string(),
                    project: record.project.to_string(),
                    date: scribe_store::record::nullable_date::format(record.updated.date()),
                    title: record.title.clone(),
                    summary: cut(
                        &redactor.mask(&format!(
                            "{}\nGoals: {}",
                            record.summary.trim(),
                            record.goals.trim()
                        )),
                        REFRESH_SUMMARY_CHARS,
                    ),
                    verbatim: verbatim
                        .contains(&index)
                        .then(|| cut(&redactor.mask(&texts[index]), REFRESH_VERBATIM_CHARS)),
                })
                .collect();
            let cursor_to = due.last().map(|record| (record.updated, record.id.clone()));
            let (passed, ahead): (Vec<NowItem>, Vec<NowItem>) = files
                .now
                .iter()
                .cloned()
                .partition(|item| memory::settles(item, today));
            let preferences = entries
                .iter()
                // Only preferences the user backs (`entry list --user-backed`,
                // §16.6): an agent note never reaches the profile or `brief`.
                .filter(|entry| {
                    entry.status == EntryStatus::Active
                        && entry.tag.as_str() == "preferences"
                        && entry.is_user_backed()
                })
                // The statement, not `said`: an approved claim's `said`
                // is its approval command (ORB-38133).
                .map(|entry| {
                    let content = one_line(&redactor.mask(&entry.content));
                    (entry.id.to_string(), cut(&content, 160))
                })
                .collect();
            let inputs = ProfileInputs {
                profile: current,
                pinned,
                corrections,
                hints,
                sessions,
                backlog,
                now: ahead,
                passed,
                milestones: files.milestones.clone(),
                preferences,
                tags: config
                    .tags
                    .tags()
                    .iter()
                    .map(|tag| tag.name.to_string())
                    .collect(),
                known: entries.iter().map(|entry| entry.id.to_string()).collect(),
                cursor_to,
                basis: Basis {
                    latest: latest.map(|revision| revision.number),
                    file: file_sha,
                    cursor,
                    now: files.now.iter().map(|item| item.stem.clone()).collect(),
                },
            };
            Ok((MemoryCommit::default(), Ok(inputs)))
        })?;
        Ok(inputs)
    })
}

/// [`MemoryVerbs::write_refresh_prepared`].
fn write_refresh(
    store: &Store,
    request: &ApplyRefreshRequest,
    redactor: &Redactor,
    guard: &memory::Guard,
    now: OffsetDateTime,
    by: Caller,
) -> Result<RefreshWritten> {
    let cursor_to = match &request.cursor_to {
        Some(cursor) => {
            let id: SessionId = cursor.session.parse().map_err(|err| {
                refusal(
                    WriteRefusal::InvalidId,
                    format!("cursor_to.session is not a valid session id: {err}"),
                )
            })?;
            Some((cursor.at, id))
        }
        None => None,
    };
    store.write(|tx| {
        // The turn first: once a provider's summary switch has been set
        // the plugin's routine writes no profile, whatever else matches,
        // and a worker writes none once what its run began with no
        // longer stands.
        let gate = match by {
            Caller::Hand => None,
            Caller::Routine => {
                if tx.sessions().summaries_set_now()? {
                    return Err(crate::Error::ProfileSummariesSet);
                }
                None
            }
            Caller::Worker(began) => {
                let switch = tx.sessions().summaries_now(began.provider)?;
                let turn = tx.sessions().profile_turn_now()?;
                if !writer::stands(&began, switch, &turn) {
                    return Err(crate::Error::ProfileWriterChanged);
                }
                Some((began.provider, turn))
            }
        };
        // Once any provider's summary switch has been set Orbit's
        // profile job answers that there is nothing to do, so a
        // conflict names `prepare`/`apply` instead of that job
        // (docs/design/worker/2_design.md §9).
        let switched = tx.sessions().summaries_set_now()?;
        let forgotten = tx.sessions().forgotten_ids()?;
        if request
            .session_ids
            .iter()
            .any(|session| forgotten.iter().any(|id| id.as_str() == session))
        {
            return Err(refusal(
                WriteRefusal::MemoryChanged,
                format!(
                    "a session was forgotten while the profile was rebuilt; {}",
                    apply_again(switched)
                ),
            ));
        }
        let config = tx.tags().config()?;
        let (entries, skipped) = tx.entries().all()?;
        if let Some(bad) = skipped.into_iter().next() {
            return Err(bad.error);
        }
        let tags: Vec<String> = config
            .tags
            .tags()
            .iter()
            .map(|tag| tag.name.to_string())
            .collect();
        let known: BTreeSet<String> = entries.iter().map(|entry| entry.id.to_string()).collect();
        let mut loaded = tx.sessions().loaded()?;
        if let Some((_, bad)) = loaded.skipped.pop() {
            return Err(bad.error);
        }
        let forgotten_at = std::mem::take(&mut loaded.forgotten);
        let control = std::mem::take(&mut loaded.control);
        let records = loaded.records;
        let mask = |text: &str| redactor.mask(text);
        let (written, journal) = tx.memory().commit(now, |rows, files| {
            let (latest, closed) = rows.revisions()?;
            if let Some((provider, turn)) = &gate {
                // The rule again, over the store as it now is: a chat of
                // another provider recorded since the request was read
                // takes the answer's turn away.
                let first = rows.revision(1)?.map(|first| first.created);
                let since = writer::since(first, files.profile.is_some());
                let hints = latest.is_none() && !rows.history(HINT_KINDS)?.is_empty();
                let words = Words::of(&entries, &records, &control, &forgotten_at, since, hints);
                if writer::refused(*provider, turn, &words).is_some() {
                    return Err(crate::Error::ProfileWriterChanged);
                }
            }
            let basis = Basis {
                latest: latest.as_ref().map(|revision| revision.number),
                file: files.profile.as_deref().map(|text| rows.digest(text)),
                cursor: rows.cursor()?,
                now: files.now.iter().map(|item| item.stem.clone()).collect(),
            };
            if basis != request.basis {
                return Err(refusal(
                    WriteRefusal::MemoryChanged,
                    format!(
                        "memory changed while the profile was rebuilt; nothing was written, {}",
                        apply_again(switched)
                    ),
                ));
            }
            let current = files
                .profile
                .clone()
                .or_else(|| latest.as_ref().map(|revision| revision.content.clone()))
                .unwrap_or_else(profile::template);
            let pinned = profile::pinned(&current)
                .or_else(|| {
                    closed
                        .as_ref()
                        .and_then(|revision| profile::pinned(&revision.content))
                })
                .unwrap_or_default()
                .to_owned();
            let passed = checked_passed(&request.passed_stems, &files.now, now, switched)?;
            let backlog = check_refresh_sessions(
                request,
                cursor_to.as_ref(),
                basis.cursor.as_ref(),
                &records,
                now,
                switched,
            )?;
            plan_refresh_commit(
                rows,
                RefreshCommitState {
                    files,
                    latest: latest.as_ref(),
                    closed: closed.as_ref(),
                    pinned: &pinned,
                    tags: &tags,
                    known: &known,
                    passed: &passed,
                    backlog,
                    cursor_to: cursor_to.as_ref(),
                },
                request,
                &mask,
                guard,
                now,
            )
        })?;
        let mut written = written;
        written.revision = journal.revision();
        if gate.is_some() {
            // With the profile, in the one write: the next run is due a
            // week from this one.
            tx.sessions().keep_profile_run(now)?;
        }
        Ok(written)
    })
}

/// What a `memory apply` conflict names as the way to rebuild: Orbit's job
/// while no provider's summary switch has been set, `prepare`/`apply` once
/// any switch is set (docs/design/worker/2_design.md §9).
fn apply_again(switched: bool) -> &'static str {
    if switched {
        "run 'scribe memory prepare --json' and 'scribe memory apply' again"
    } else {
        "run 'orbit run job scribe-memory-refresh' again"
    }
}

/// The refusal for an apply request whose derived fields fall outside what
/// `prepare` would cover on the live store.
fn not_prepared(what: &str, switched: bool) -> crate::Error {
    refusal(
        WriteRefusal::MemoryChanged,
        format!(
            "{what} does not match what 'memory prepare' covers; nothing was written, {}",
            apply_again(switched)
        ),
    )
}

/// Whether session `r` sorts after `cursor`, the order a refresh reads in.
fn after_cursor(record: &crate::SessionRecord, cursor: Option<&(OffsetDateTime, String)>) -> bool {
    cursor.is_none_or(|(at, id)| (record.updated, record.id.as_str()) > (*at, id.as_str()))
}

/// The request's `passed_stems`, recomputed under the write lock: each must
/// name a `now` item that is past its 14 days today or closed (§15.6). A
/// stem that no longer names an item, or names one still open and current,
/// refuses the request.
fn checked_passed(
    stems: &[Stem],
    now_items: &[NowItem],
    now: OffsetDateTime,
    switched: bool,
) -> Result<Vec<NowItem>> {
    let today = now.date();
    let mut passed: Vec<NowItem> = Vec::with_capacity(stems.len());
    for stem in stems {
        let Some(item) = now_items.iter().find(|item| &item.stem == stem) else {
            return Err(refusal(
                WriteRefusal::MemoryChanged,
                format!(
                    "memory changed while the profile was rebuilt; nothing was written, {}",
                    apply_again(switched)
                ),
            ));
        };
        if !memory::settles(item, today) {
            return Err(not_prepared(
                "passed_stems names an open now item within its 14 days, which",
                switched,
            ));
        }
        if !passed.iter().any(|existing| existing.stem == item.stem) {
            passed.push(item.clone());
        }
    }
    Ok(passed)
}

/// Check the request's `session_ids` and `cursor_to` against the sessions
/// `prepare` reads after the live cursor (§15.6), and return the backlog
/// left after `cursor_to`, recomputed. Every id must be an active session
/// after the cursor, at most [`REFRESH_SESSIONS`] of them; `cursor_to` must
/// match one of them by both ID and update timestamp, not be in the future,
/// and skip no active session between the cursor and itself.
fn check_refresh_sessions(
    request: &ApplyRefreshRequest,
    cursor_to: Option<&(OffsetDateTime, SessionId)>,
    cursor: Option<&(OffsetDateTime, String)>,
    records: &[crate::SessionRecord],
    now: OffsetDateTime,
    switched: bool,
) -> Result<usize> {
    let due: Vec<&crate::SessionRecord> = records
        .iter()
        .filter(|record| record.active && after_cursor(record, cursor))
        .collect();
    let ids: BTreeSet<&str> = request.session_ids.iter().map(String::as_str).collect();
    if ids.len() != request.session_ids.len() || ids.len() > REFRESH_SESSIONS {
        return Err(not_prepared("session_ids", switched));
    }
    if !ids
        .iter()
        .all(|id| due.iter().any(|record| record.id.as_str() == *id))
    {
        return Err(not_prepared("session_ids", switched));
    }
    let Some((at, session)) = cursor_to else {
        if !ids.is_empty() {
            return Err(not_prepared("cursor_to", switched));
        }
        return Ok(due.len());
    };
    let to = (*at, session.as_str());
    let behind = cursor.is_some_and(|(c_at, c_id)| to <= (*c_at, c_id.as_str()));
    if *at > now
        || behind
        || !ids.contains(session.as_str())
        || !due
            .iter()
            .any(|record| record.id.as_str() == session.as_str() && record.updated == *at)
    {
        return Err(not_prepared("cursor_to", switched));
    }
    if due.iter().any(|record| {
        (record.updated, record.id.as_str()) <= to && !ids.contains(record.id.as_str())
    }) {
        return Err(not_prepared("cursor_to", switched));
    }
    Ok(due
        .iter()
        .filter(|record| (record.updated, record.id.as_str()) > to)
        .count())
}

fn plan_refresh_commit(
    rows: &crate::store::repository::MemoryRows<'_>,
    state: RefreshCommitState<'_>,
    request: &ApplyRefreshRequest,
    mask: &dyn Fn(&str) -> String,
    guard: &memory::Guard,
    now: OffsetDateTime,
) -> Result<(MemoryCommit, RefreshWritten)> {
    let masks = |text: &str| mask(text) != text;
    let RefreshCommitState {
        files,
        latest,
        closed,
        pinned,
        tags,
        known,
        passed,
        backlog,
        cursor_to,
    } = state;
    let answer = &request.answer;
    let session_ids = &request.session_ids;
    let text = if answer.profile.ends_with('\n') {
        answer.profile.clone()
    } else {
        format!("{}\n", answer.profile)
    };
    // `prepare` sent Pinned masked; a faithful copy of that masked body
    // writes the user's own Pinned back unchanged.
    let text = profile::unmask_pinned(&text, pinned, mask);
    profile::check(&text, pinned, tags, known, &masks).map_err(|profile_refusal| {
        let kind = match profile_refusal {
            profile::ProfileRefusal::Shape => WriteRefusal::ProfileShape,
            profile::ProfileRefusal::Pinned => WriteRefusal::ProfilePinned,
            profile::ProfileRefusal::TooLong => WriteRefusal::ProfileTooLong,
            profile::ProfileRefusal::UnknownLink => WriteRefusal::ProfileUnknownLink,
            profile::ProfileRefusal::Sensitive => WriteRefusal::ProfileSensitive,
        };
        refusal(
            kind,
            format!(
                "the rebuilt profile was refused ({}); nothing was written",
                profile_refusal.code()
            ),
        )
    })?;
    if profile::names_generated(&text, guard) {
        return Err(refusal(
            WriteRefusal::ProfileNamed,
            "the rebuilt profile was refused (profile_named): a section outside Pinned holds a known user name; nothing was written",
        ));
    }
    let sources: Vec<SessionId> = session_ids
        .iter()
        .filter_map(|session_id| session_id.parse().ok())
        .collect();
    let mut commit = MemoryCommit::default();
    let mut out = RefreshWritten {
        sessions: session_ids.len(),
        backlog,
        ..RefreshWritten::default()
    };
    let mut promoted: Vec<&Stem> = Vec::new();
    let mut stones: Vec<Milestone> = Vec::new();
    for profile_milestone_answer in &answer.milestones {
        let bad = || {
            refusal(
                WriteRefusal::ProfileMilestone,
                "a promoted milestone names no passed now item (a cancelled one is never promoted), or has no real date, title or text within bounds; nothing was written",
            )
        };
        let title = one_line(&profile_milestone_answer.title);
        let body = one_line(&profile_milestone_answer.text);
        let date = crate::parse_day(profile_milestone_answer.date.trim()).map_err(|_| bad())?;
        if title.is_empty()
            || title.chars().count() > crate::store::TITLE_CHARS
            || body.is_empty()
            || body.chars().count() > crate::store::TEXT_CHARS
            || !memory::plausible_date(date, now.date())
        {
            return Err(bad());
        }
        if masks(&title)
            || masks(&body)
            || scribe_tools::text::finance_word(&title)
            || scribe_tools::text::finance_word(&body)
        {
            return Err(refusal(
                WriteRefusal::ProfileSensitive,
                "a promoted milestone holds a credential or a finance word; nothing was written",
            ));
        }
        if memory::named(&title, &body, guard) {
            return Err(refusal(
                WriteRefusal::ProfileNamed,
                "a promoted milestone holds a known user name or does not say 'the user'; nothing was written",
            ));
        }
        let from = match profile_milestone_answer
            .now
            .as_deref()
            .map(bare)
            .filter(|text| !text.is_empty())
        {
            Some(stem) => Some(
                passed
                    .iter()
                    .find(|item| item.stem.as_str() == stem)
                    .filter(|item| {
                        item.closed
                            .as_ref()
                            .is_none_or(|closed| closed.outcome != CloseOutcome::Cancelled)
                    })
                    .ok_or_else(bad)?,
            ),
            None => None,
        };
        if let Some(item) = from {
            promoted.push(&item.stem);
            commit
                .link_copies
                .push((item.stem.to_string(), Stem::new(date, &title).to_string()));
        }
        stones.push(Milestone {
            stem: Stem::new(date, &title),
            date,
            sources: from.map_or_else(|| sources.clone(), |item| item.sources.clone()),
            updated: now,
            title,
            text: body,
        });
    }
    for stone in stones {
        if !files
            .milestones
            .iter()
            .any(|milestone| milestone.stem == stone.stem)
        {
            out.milestones.push(stone.stem.to_string());
            commit.ops.push(rows.milestone_op(&stone)?);
        }
    }
    for item in passed {
        if !files.now.iter().any(|now_item| now_item.stem == item.stem) {
            continue;
        }
        if !promoted.contains(&&item.stem) {
            commit.history.push(HistoryRow {
                item: item.stem.to_string(),
                kind: String::from("now"),
                text: format!("{}\n{}", item.title, item.text),
                sources: item.sources.iter().map(ToString::to_string).collect(),
                removed_at: now,
                reason: None,
            });
        }
        out.removed.push(item.stem.to_string());
        commit.ops.push(rows.remove_now(&item.stem));
    }
    let changed = latest.is_none_or(|revision| revision.content != text)
        || files.profile.as_deref() != Some(text.as_str())
        || closed.is_none_or(|revision| {
            revision.file_sha256.as_deref() != Some(rows.digest(&text).as_str())
        });
    if changed {
        commit.ops.insert(0, rows.profile_op(&text));
        commit.revision = Some(text);
    }
    commit.cursor = cursor_to.cloned();
    Ok((commit, out))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
