#![cfg(unix)]
//! Adapter-level channel checks for Antigravity shortened inputs on repeated
//! steps.
//!
//! Admitted under STD-04 R23: `emit_antigravity` drops `HookReply.message`
//! when `block` is `None` (guarded by `output::tests::hook`), so the built
//! binary cannot distinguish `PreInvocation`'s `message` (user channel) from
//! `context` (agent channel) for a non-terminated turn.

use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use time::macros::datetime;

use crate::app::hook::antigravity::{self, AntigravityInput, AntigravityPayload};
use crate::composition::Context;
use crate::runtime::error::CommandError;
use crate::runtime::{Clock, Ctx, Discovered, TranscriptState, Transcripts, Unreadable};
use crate::session::{ControlState, SessionControl};
use crate::testing::{Seed, private_tempdir, seed};
use crate::transcript::antigravity::{self as transcript, HookLog};
use crate::{Label, Project, Provider, SessionId};

const NOW: OffsetDateTime = datetime!(2026-12-29 12:00 UTC);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> OffsetDateTime {
        NOW
    }

    fn now_precise(&self) -> OffsetDateTime {
        NOW
    }
}

struct MemoryLog {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Transcripts for MemoryLog {
    type Error = CommandError;

    fn dir(&self, _: Provider) -> Option<PathBuf> {
        None
    }

    fn files(&self, _: Provider) -> Result<Vec<(SessionId, PathBuf)>, CommandError> {
        Ok(Vec::new())
    }

    fn antigravity_hook(&self, _: &Path, _: &SessionId) -> Result<Option<HookLog>, Unreadable> {
        Ok(Some(HookLog {
            path: self.path.clone(),
            log: transcript::read(&self.bytes).map_err(Unreadable::Refused)?,
        }))
    }

    fn check(&self, _: Provider, _: &Path, _: &SessionId) -> Result<TranscriptState, String> {
        Ok(TranscriptState::Present)
    }

    fn read(&self, _: Provider, _: &Path) -> std::io::Result<Vec<u8>> {
        Ok(self.bytes.clone())
    }

    fn read_checked(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        Ok(Some(self.bytes.clone()))
    }

    fn read_tail(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<scribe_tools::transcript::Message>>, Unreadable> {
        unreachable!("antigravity::run reads via antigravity_hook")
    }

    fn read_checked_unparsed(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        unreachable!("antigravity::run reads via antigravity_hook")
    }

    fn modified(&self, _: &Path) -> Option<std::time::SystemTime> {
        None
    }

    fn project_of(&self, _: &Path) -> Project {
        "scribe".parse().unwrap()
    }

    fn claude_header(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        unreachable!("antigravity::run reads via antigravity_hook")
    }

    fn discovered(&self, _: Provider) -> Result<Discovered, CommandError> {
        unreachable!("antigravity::run reads via antigravity_hook")
    }

    fn listed(&self, _: Provider) -> Result<Discovered, CommandError> {
        unreachable!("antigravity::run reads via antigravity_hook")
    }

    fn locate_own(&self, _: Provider, _: &SessionId) -> Result<Option<PathBuf>, CommandError> {
        unreachable!("antigravity::run reads via antigravity_hook")
    }

    fn claude_window(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
        _: Option<&crate::ClaudeCapturePosition>,
        _: Option<u64>,
        _: crate::runtime::Touched,
    ) -> Result<Option<crate::runtime::ClaudeRead>, Unreadable> {
        unreachable!("antigravity::run reads via antigravity_hook")
    }
}

fn log_bytes(rows: &[serde_json::Value]) -> Vec<u8> {
    rows.iter()
        .map(|row| format!("{row}\n"))
        .collect::<String>()
        .into_bytes()
}

#[test]
fn repeated_shortened_step_channels_match_pre_invocation_and_stop() {
    let session: SessionId = "c0ffee00-2222-4333-8444-555555555555".parse().unwrap();
    let host_label = Label::sanitized("test-host", "host");

    let before = Some("antigravity-3");
    for (stop, recorded, first_text, cursor, expect_combined) in [
        (false, true, "/scribe off", before, true),
        (true, true, "/scribe off", before, true),
        (false, false, "/scribe off", before, true),
        (false, false, "Plain text.", before, false),
        (false, true, "Plain text.", None, true),
        (true, true, "Plain text.", None, true),
        (false, false, "Plain text.", None, false),
        (false, false, "/scribe off", None, true),
        // The cursor alone cannot distinguish startup on the cut row
        // from a hook that already gave the shortening notice there.
        (false, true, "Plain text.", Some("antigravity-5"), false),
    ] {
        let rows = [
            serde_json::json!({
                "step_index": 3,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "created_at": "2026-12-29T11:58:00Z",
                "content": "<USER_REQUEST>Earlier turn.</USER_REQUEST>"
            }),
            serde_json::json!({
                "step_index": 5,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "created_at": "2026-12-29T11:59:00Z",
                "content": format!("<USER_REQUEST>{first_text}</USER_REQUEST>"),
                "truncated_fields": ["content"]
            }),
            serde_json::json!({
                "step_index": 5,
                "source": "USER_EXPLICIT",
                "type": "USER_INPUT",
                "created_at": "2026-12-29T11:59:30Z",
                "content": "<USER_REQUEST>Ship them later.</USER_REQUEST>"
            }),
        ];
        let case =
            format!("stop={stop}, recorded={recorded}, first_text={first_text}, cursor={cursor:?}");
        let dir = private_tempdir();
        let root = dir.path().join("store");
        let mut control = ControlState::default();
        if recorded {
            control.sessions.insert(
                session.clone(),
                SessionControl {
                    provider: Provider::Antigravity,
                    on: true,
                    since: Some(NOW),
                    ..SessionControl::default()
                },
            );
        }
        if let Some(cursor) = cursor {
            control
                .codex_cursors
                .insert(session.clone(), cursor.to_owned());
        }
        seed(
            &root,
            &Seed {
                control,
                ..Seed::default()
            },
        );
        let host = Context::at(root, None);
        let path = dir.path().join("transcript.jsonl");
        let transcripts = MemoryLog {
            path: path.clone(),
            bytes: log_bytes(&rows),
        };
        let ctx = Ctx {
            clock: &FixedClock,
            transcripts: &transcripts,
            ..host.core()
        };
        let payload = AntigravityPayload {
            conversation_id: Some(session.as_str().to_owned()),
            transcript_path: Some(path),
            last_user_input: Some(String::from("Ship them later.")),
            cwd: Some(dir.path().display().to_string()),
            ..AntigravityPayload::default()
        };
        let mut no_past = |_: Provider, _: &SessionId, _: &Path| Ok(None);
        let reply = antigravity::run(
            &ctx,
            AntigravityInput {
                stop,
                payload: &payload,
                provider: Provider::Antigravity,
                host: host_label.clone(),
                read_past: &mut no_past,
            },
        )
        .expect("antigravity hook");

        let context = reply.context.expect("agent channel notice");
        assert_eq!(context.matches("scribe:").count(), 1, "{case}: {context}");
        assert!(
            context.contains("was written more than once"),
            "{case}: {context}"
        );
        assert_eq!(
            context.contains("send it again in shorter messages"),
            expect_combined,
            "{case}: {context}"
        );
        assert!(!context.contains(first_text), "{case}: {context}");
        assert!(!context.contains("Ship them later."), "{case}: {context}");
        if expect_combined && !stop {
            assert_eq!(reply.message.as_deref(), Some(context.as_str()), "{case}");
        } else {
            assert!(reply.message.is_none(), "{case}: {:?}", reply.message);
        }
        assert!(reply.block.is_none(), "{case}: {:?}", reply.block);

        // A second invocation produces neither user nor agent notice.
        let again = antigravity::run(
            &ctx,
            AntigravityInput {
                stop,
                payload: &payload,
                provider: Provider::Antigravity,
                host: host_label.clone(),
                read_past: &mut no_past,
            },
        )
        .expect("second invocation");
        assert!(again.message.is_none(), "{case}: {again:?}");
        assert!(again.context.is_none(), "{case}: {again:?}");
    }
}
