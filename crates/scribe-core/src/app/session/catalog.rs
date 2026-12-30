//! `scribe session catalog` (2_design.md §19.3.3): switch one past session
//! on with `cataloged_by`. The worker reads the switch. The Orbit catalog
//! job also carries its selection in the job inputs.

use scribe_tools::text::replay_word;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use super::pass::{CatalogSelection, PassPayload, PassReport};
use super::rule::control::{self, CatalogGate};
use super::writer::Writer;
use crate::app::session;
use crate::app::tag::{ConfigReads, check_agent_author};
use crate::runtime::error::{ANTIGRAVITY_ORBIT_JOBS, CommandError};
use crate::runtime::resolve::{refuse_forgotten, transcript_path};
use crate::runtime::{Ctx, PortError, Unreadable};
use crate::{Author, AuthorName, Project, Provider, SessionControl, SessionFilter, SessionId};

/// What `session catalog` runs.
pub struct CatalogInput<'i> {
    /// The session, or a prefix of its id.
    pub id: &'i SessionId,
    /// The agent cataloging it.
    pub author: &'i AuthorName,
    /// The project of the first record (`--project`); else attributed.
    pub project: Option<Project>,
    /// The provider whose transcript it is.
    pub provider: Provider,
}

/// The `scribe-session-catalog` job's `begin` input.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogBeginInput {
    /// The session, or a prefix of its id.
    pub session: SessionId,
    /// The agent cataloging it.
    pub author: AuthorName,
    /// The project of the first record; else attributed.
    #[serde(default)]
    pub project: Option<Project>,
    /// The provider whose transcript it is; the host's default when absent.
    #[serde(default)]
    pub provider: Option<Provider>,
}

/// What `begin` hands the job's window loop.
#[derive(Debug, Serialize)]
pub struct CatalogBegun {
    /// The session's full id.
    pub session: SessionId,
    /// The same id as the pass selection's one session.
    pub sessions: Vec<SessionId>,
    /// Whether this call switched it on.
    pub wrote_switch: bool,
    /// The pass selection's catalog mode.
    pub catalog: CatalogSelection,
}

/// Why `session catalog` did not run.
#[derive(Debug)]
pub enum CatalogError<E> {
    /// A store error.
    Core(crate::Error),
    /// A port refused or failed.
    Port(E),
    /// No transcript of that session in `dir`.
    TranscriptNotFound {
        /// The session named.
        id: SessionId,
        /// The transcripts directory looked in.
        dir: PathBuf,
    },
    /// The transcript failed its provenance check.
    TranscriptRefused {
        /// The session.
        id: SessionId,
        /// Why.
        reason: String,
    },
    /// The transcript could not be read.
    Read {
        /// The file.
        what: String,
        /// The read error.
        source: std::io::Error,
    },
    /// The session has a record or switch, except an on, due catalog switch
    /// that can resume even when a partial record exists.
    SessionCataloged(SessionId, Writer),
    /// A usage error.
    Usage(String),
}

impl<E> From<crate::Error> for CatalogError<E> {
    fn from(err: crate::Error) -> Self {
        Self::Core(err)
    }
}

/// `session catalog`'s errors, each the variant it was before the flow moved.
impl From<CatalogError<CommandError>> for CommandError {
    fn from(err: CatalogError<CommandError>) -> Self {
        match err {
            CatalogError::Core(cause) => Self::Core(cause),
            CatalogError::Port(error) => error,
            CatalogError::TranscriptNotFound { id, dir } => Self::TranscriptNotFound { id, dir },
            CatalogError::TranscriptRefused { id, reason } => {
                Self::TranscriptRefused { id, reason }
            }
            CatalogError::Read { what, source } => Self::Read { what, source },
            CatalogError::SessionCataloged(id, writer) => {
                Self::SessionCataloged(id, writer.recorded())
            }
            CatalogError::Usage(message) => Self::Usage(message),
        }
    }
}

/// A catalog begun: its switch, whether this run wrote it, and the
/// transcript's bytes.
pub struct Begun {
    /// The session's full id.
    pub id: SessionId,
    /// Its catalog switch.
    pub switch: SessionControl,
    /// Whether this run switched it on.
    pub wrote_switch: bool,
    /// The transcript, as checked and read.
    pub bytes: Vec<u8>,
    /// Who writes the provider's windows, read before the switch was
    /// written: it only words what the caller says next.
    pub writer: Writer,
}

/// The job input flags the notice prints. Claude Code keeps the
/// omitted-provider input. Any other selected provider has to travel with the
/// job, or a host that also has Claude projects resolves the id there and
/// reports the transcript missing. Flags appear in the documented key order:
/// `session`, `author`, `project`, `provider` (2_design.md §19.3.3).
fn catalog_job_input(
    session: &SessionId,
    author: &AuthorName,
    project: Option<&Project>,
    provider: Provider,
) -> String {
    let mut flags = format!("--input session={session} --input author={author}");
    if let Some(project) = project {
        // A label holds no newline, so it always has a word.
        let project = replay_word(&format!("project={project}"))
            .unwrap_or_else(|| String::from("project=<project>"));
        flags.push_str(&format!(" --input {project}"));
    }
    if provider != Provider::ClaudeCode {
        flags.push_str(&format!(" --input provider={}", provider.as_str()));
    }
    flags
}

/// Run `session catalog`: begin the catalog, and name the job that runs
/// its windows.
///
/// # Errors
///
/// [`CatalogError`].
pub fn run<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: CatalogInput<'_>,
) -> Result<PassReport, CatalogError<E>> {
    let CatalogInput {
        id,
        author,
        project,
        provider,
    } = input;
    if provider == Provider::Antigravity && Writer::of(ctx, provider)? == Writer::Orbit {
        return Err(CatalogError::Usage(ANTIGRAVITY_ORBIT_JOBS.to_owned()));
    }
    check_agent_author(author)?;
    let begun = begin(
        ctx,
        provider,
        id,
        Author::agent(author.clone()),
        project.as_ref(),
    )?;
    let job_input = catalog_job_input(&begun.id, author, project.as_ref(), provider);
    let writer = begun.writer;
    Ok(PassReport {
        passes: vec![PassPayload::new(begun.id.to_string(), "waiting")],
        remaining: 1,
        notices: vec![writer.catalog_begun(provider, &job_input)],
        catalog: true,
        switch_written: begun.wrote_switch,
        persisted_targets: Vec::new(),
        memory_targets: Vec::new(),
        writer,
    })
}

/// The job's `begin`: the same switch write, idempotent when it resumes a
/// catalog switch.
///
/// # Errors
///
/// [`CatalogError`].
pub fn begin_job<E: PortError>(
    ctx: &Ctx<'_, E>,
    input: CatalogBeginInput,
    default_provider: Provider,
) -> Result<CatalogBegun, CatalogError<E>> {
    check_agent_author(&input.author)?;
    let provider = input.provider.unwrap_or(default_provider);
    let begun = begin(
        ctx,
        provider,
        &input.session,
        Author::agent(input.author.clone()),
        input.project.as_ref(),
    )?;
    Ok(CatalogBegun {
        session: begun.id.clone(),
        sessions: vec![begun.id],
        wrote_switch: begun.wrote_switch,
        catalog: CatalogSelection {
            author: input.author,
            project: input.project,
        },
    })
}

/// Resolve `input` to a transcript on this host: an exact file name, else a
/// session id the store resolves among them.
///
/// # Errors
///
/// `TranscriptNotFound` when there is no transcripts directory or no such
/// transcript; a store or port error.
pub fn resolve_transcript<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    input: &SessionId,
) -> Result<SessionId, CatalogError<E>> {
    let Some(dir) = ctx.transcripts.dir(provider) else {
        return Err(CatalogError::TranscriptNotFound {
            id: input.clone(),
            dir: PathBuf::from("(no transcripts directory)"),
        });
    };
    let files = ctx
        .transcripts
        .files(provider)
        .map_err(CatalogError::Port)?;
    let ids: Vec<String> = files.into_iter().map(|(id, _)| id.to_string()).collect();
    // An exact local filename already identifies the transcript. Keep this
    // direct read independent of catalog metadata such as group rosters; only
    // aliases need store resolution.
    let resolved = if ids.iter().any(|id| id == input.as_str()) {
        input.clone()
    } else {
        ctx.store
            .read()
            .sessions()
            .resolve_or_typed_with(input, &ids)?
    };
    if ids.iter().any(|id| id == resolved.as_str()) {
        Ok(resolved)
    } else {
        Err(CatalogError::TranscriptNotFound {
            id: input.clone(),
            dir,
        })
    }
}

/// Read the checked bytes of the transcript `id`, already resolved by
/// [`resolve_transcript`]: find its directory and current path, then read it
/// through the provenance check.
///
/// # Errors
///
/// `TranscriptNotFound` when there is no transcripts directory, no such file
/// or the file is gone; `TranscriptRefused` when provenance refuses it;
/// `Read` on an I/O error; a port error.
pub(crate) fn read_resolved<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    id: &SessionId,
) -> Result<Vec<u8>, CatalogError<E>> {
    let dir = ctx
        .transcripts
        .dir(provider)
        .ok_or_else(|| CatalogError::TranscriptNotFound {
            id: id.clone(),
            dir: PathBuf::from("(no transcripts directory)"),
        })?;
    let path = transcript_path(ctx, provider, id)
        .map_err(CatalogError::Port)?
        .ok_or_else(|| CatalogError::TranscriptNotFound {
            id: id.clone(),
            dir: dir.clone(),
        })?;
    match ctx.transcripts.read_checked(provider, &path, id) {
        Ok(Some(bytes)) => Ok(bytes),
        Ok(None) => Err(CatalogError::TranscriptNotFound {
            id: id.clone(),
            dir,
        }),
        Err(Unreadable::Refused(reason)) => Err(CatalogError::TranscriptRefused {
            id: id.clone(),
            reason,
        }),
        Err(Unreadable::Io(source)) => Err(CatalogError::Read {
            what: path.display().to_string(),
            source,
        }),
    }
}

/// Begin a catalog of `input` by `by`: resolve and read its transcript,
/// then write its catalog switch, or resume the one a failed catalog left.
///
/// # Errors
///
/// [`CatalogError`].
pub fn begin<E: PortError>(
    ctx: &Ctx<'_, E>,
    provider: Provider,
    input: &SessionId,
    by: Author,
    project: Option<&Project>,
) -> Result<Begun, CatalogError<E>> {
    let id = resolve_transcript(ctx, provider, input)?;
    refuse_forgotten(ctx.store, &id)?;
    let bytes = read_resolved(ctx, provider, &id)?;
    let store = ctx.store;
    let config = store.read().tags().config()?;
    let _redactor = ctx
        .redaction
        .redactor(&config)
        .map_err(CatalogError::Port)?;
    // Read before the write: it only words a refusal.
    let writer = Writer::of(ctx, provider)?;
    let (switch, wrote_switch) = store.write(|tx| {
        tx.sessions()
            .change_control(|state| -> Result<_, CatalogError<E>> {
                let has_record = recorded(ctx, &id)?;
                match control::catalog_gate(state, &id, has_record) {
                    CatalogGate::Refused => Err(CatalogError::SessionCataloged(id.clone(), writer)),
                    CatalogGate::Resume(mut switch) => {
                        if switch.provider != provider {
                            return Err(CatalogError::Usage(String::from(
                                "catalog switch belongs to another provider",
                            )));
                        }
                        // Before the first record exists, let an explicit
                        // `--project` update the saved choice for the local
                        // worker; leave `since`, `cataloged_by` and
                        // `wrote_switch` unchanged.
                        if !has_record
                            && let Some(project) = project
                            && switch.catalog_project.as_ref() != Some(project)
                        {
                            let entry = state.sessions.get_mut(&id).ok_or_else(|| {
                                CatalogError::Core(crate::Error::SessionNotFound {
                                    id: id.clone(),
                                    path: store.root().join("control.json"),
                                })
                            })?;
                            entry.catalog_project = Some(project.clone());
                            switch.catalog_project = Some(project.clone());
                        }
                        Ok((switch, false))
                    }
                    CatalogGate::Start => {
                        control::catalog_on(state, &id, by, ctx.clock.now());
                        let switch = state.sessions.get_mut(&id).ok_or_else(|| {
                            CatalogError::Core(crate::Error::SessionNotFound {
                                id: id.clone(),
                                path: store.root().join("control.json"),
                            })
                        })?;
                        switch.provider = provider;
                        switch.catalog_project = project.cloned();
                        Ok((switch.clone(), true))
                    }
                }
            })
    })??;
    Ok(Begun {
        id,
        switch,
        wrote_switch,
        bytes,
        writer,
    })
}

/// Whether `id` has a session record, readable or not.
fn recorded<E>(ctx: &Ctx<'_, E>, id: &SessionId) -> Result<bool, crate::Error> {
    let found = session::list_sessions(
        &ctx.store.read(),
        &SessionFilter {
            include_inactive: true,
            ..Default::default()
        },
        None,
    )?;
    let parsed = found.listing.items.iter().any(|record| &record.id == id);
    let skipped = found.skipped.iter().any(|skipped| {
        skipped.path.file_stem().and_then(|stem| stem.to_str()) == Some(id.as_str())
    });
    Ok(parsed || skipped)
}
