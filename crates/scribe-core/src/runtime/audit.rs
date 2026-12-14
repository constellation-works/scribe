//! Command declarations and their admission through the shared kit.

/// The ids of the user's instruction a write ran on (2_design.md §12.4): the
/// resolved session, and the turn's message once the check found it.
/// Ids only; the instruction's words never reach the audit log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstructionNote {
    /// The resolved session searched for the instruction.
    pub session: Option<String>,
    /// The uuid of the turn that backs it, once the turn was found.
    pub message: Option<String>,
}

/// Where an operation admits its records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Exactly one mutation, with a start before dispatch.
    Single,
    /// One audited operation with independently committed store writes.
    Independent,
    /// Zero or many resolved effects in one database transaction.
    Items,
    /// One provider event, including a standalone failure before admission.
    Hook,
    /// A session step whose committed effects survive post-commit errors.
    SessionStep,
    /// The operation owns its admission point and commit.
    Stepwise,
}

/// How a command appears in the audit log, and how it commits. Declared by
/// each app's `Command::audit` for the commands that write: the hooks,
/// `session pass` and `consistency scan` (also when the plugin's routine
/// tools run them), and the direct write verbs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditMeta {
    /// The command path, such as `hook user-prompt-submit`.
    pub command: &'static str,
    /// How the command admits its audit records.
    pub mode: Mode,
}

/// What a write verb names before it runs, so a refused write is still
/// attributable: the record it targets, resolved to its id, and the
/// `--author` it acted as. Ids and names only, never argument values
/// (STD-05 R2, R13). `None` where the command names neither.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditSubject {
    /// The resolved id of the record, or `None` when it does not resolve.
    pub target: Option<String>,
    /// The agent's `--author` name, or `None` for a command without one.
    pub author: Option<String>,
}

/// How an app's `exec` audits a mutating command: its path and commit mode,
/// and the subject resolved before it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audit {
    /// The command path and how it commits.
    pub meta: AuditMeta,
    /// The record and agent it names.
    pub subject: AuditSubject,
}

impl Audit {
    /// The audit a command declares: `meta` from its `audit`, with the
    /// subject `subject` resolves, or `None` when it is not audited. Only
    /// an audited command resolves its subject.
    pub(crate) fn declared(
        meta: Option<AuditMeta>,
        subject: impl FnOnce() -> AuditSubject,
    ) -> Option<Self> {
        meta.map(|meta| Self {
            meta,
            subject: subject(),
        })
    }
}

/// One item the command admits: how it ended, the record, the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) target: Option<String>,
    pub(crate) error_code: Option<&'static str>,
}

impl Line {
    /// A success naming `target`.
    pub(crate) fn success(target: Option<String>) -> Self {
        Self {
            target,
            error_code: None,
        }
    }

    /// A failure naming `target`, with its stable code.
    pub(crate) fn failure(target: Option<String>, code: &'static str) -> Self {
        Self {
            target,
            error_code: Some(code),
        }
    }

    /// One line for `changed` naming `target`, and none when nothing changed.
    pub(crate) fn written(target: Option<String>, changed: bool) -> Vec<Self> {
        if changed {
            vec![Self::success(target)]
        } else {
            Vec::new()
        }
    }
}

/// The lines an app's outcome gives: the record it acted on, or one per
/// write or refusal for the outcomes that report several.
pub(crate) trait Audited {
    /// The lines, in the order they are written.
    fn lines(&self) -> Vec<Line>;
}

/// One write or refusal a hook run made: what the kit writes one
/// line for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookOutcome {
    /// The record it acted on: an entry id, or `session:<id>` for a refusal.
    pub target: Option<String>,
    /// The stable code of a refusal; `None` for a write.
    pub error_code: Option<&'static str>,
}

pub(crate) struct Admission<'a> {
    pub(crate) handle: cw_app::AuditHandle<'a>,
    pub(crate) notes: std::cell::RefCell<InstructionNote>,
    pub(crate) attempted: std::cell::Cell<bool>,
}

impl<'a> Admission<'a> {
    pub(crate) fn admit(
        &self,
        items: impl IntoIterator<Item = cw_app::Item>,
    ) -> Result<cw_app::Batch<'a>, cw_base::Error> {
        self.attempted.set(true);
        self.handle.admit(items)
    }
}

impl crate::runtime::AuditNotes for Admission<'_> {
    fn session(&self, session: &str) {
        self.handle.instruction_session(session);
        self.notes.borrow_mut().session = Some(session.to_owned());
    }

    fn message(&self, message: &str) {
        self.handle.instruction_message(message);
        self.notes.borrow_mut().message = Some(message.to_owned());
    }
}
