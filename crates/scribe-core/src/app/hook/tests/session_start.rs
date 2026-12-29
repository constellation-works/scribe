//! `session_start`'s predecessor reminder reads the provider transcripts and
//! the store's id universe once, however many choices it shows.

use scribe_store::fixture::session;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use time::macros::datetime;
use time::{Duration, OffsetDateTime};

use crate::app::hook::session_start::continuation_line;
use crate::composition::Context;
use crate::runtime::error::CommandError;
use crate::runtime::{Clock, TranscriptState, Transcripts, Unreadable};
use crate::testing::{Seed, private_tempdir, seed};
use crate::{Project, Provider, SessionId};

const NOW: OffsetDateTime = datetime!(2026-12-12 12:00 UTC);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> OffsetDateTime {
        NOW
    }

    fn now_precise(&self) -> OffsetDateTime {
        NOW
    }
}

/// A transcripts port that lists a fixed set of files and counts the walks.
struct Listing {
    files: Vec<(SessionId, PathBuf)>,
    walks: Cell<usize>,
}

impl Transcripts for Listing {
    type Error = CommandError;

    fn dir(&self, _: Provider) -> Option<PathBuf> {
        None
    }

    fn files(&self, _: Provider) -> Result<Vec<(SessionId, PathBuf)>, CommandError> {
        self.walks.set(self.walks.get() + 1);
        Ok(self.files.clone())
    }

    fn antigravity_hook(
        &self,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<crate::transcript::antigravity::HookLog>, Unreadable> {
        unreachable!("the reminder reads no transcript")
    }

    fn check(&self, _: Provider, _: &Path, _: &SessionId) -> Result<TranscriptState, String> {
        unreachable!("the reminder reads no transcript")
    }

    fn read(&self, _: Provider, _: &Path) -> std::io::Result<Vec<u8>> {
        unreachable!("the reminder reads no transcript")
    }

    fn read_checked(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        unreachable!("the reminder reads no transcript")
    }

    fn read_tail(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<scribe_tools::transcript::Message>>, Unreadable> {
        unreachable!("the reminder reads no transcript")
    }

    fn read_checked_unparsed(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
    ) -> Result<Option<Vec<u8>>, Unreadable> {
        unreachable!("the reminder reads no transcript")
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
        unreachable!("the reminder reads no transcript")
    }

    fn discovered(&self, _: Provider) -> Result<crate::runtime::Discovered, CommandError> {
        unreachable!("the reminder lists through `files`")
    }

    fn listed(&self, _: Provider) -> Result<crate::runtime::Discovered, CommandError> {
        unreachable!("the reminder lists through `files`")
    }

    fn locate_own(&self, _: Provider, _: &SessionId) -> Result<Option<PathBuf>, CommandError> {
        unreachable!("the reminder locates no transcript")
    }

    #[cfg(unix)]
    fn claude_window(
        &self,
        _: Provider,
        _: &Path,
        _: &SessionId,
        _: Option<&crate::ClaudeCapturePosition>,
        _: Option<u64>,
        _: crate::runtime::Touched,
    ) -> Result<Option<crate::runtime::ClaudeRead>, Unreadable> {
        unreachable!("the reminder reads no transcript")
    }
}

fn id(count: u32) -> String {
    format!("0b8ef4a6-0c6a-4d77-9c41-{count:012}")
}

#[test]
fn one_to_six_choices_walk_the_transcripts_once_and_keep_selectors_resolving() {
    for choices in 1..=6_u32 {
        let dir = private_tempdir();
        let root = dir.path().join("store");
        let mut sessions = Vec::new();
        for count in 1..=choices {
            let at = NOW - Duration::minutes(i64::from(count));
            let mut record = session(&id(count), at);
            record.updated = at;
            sessions.push(record);
        }
        seed(
            &root,
            &Seed {
                sessions,
                ..Seed::default()
            },
        );
        let host = Context::at(root.clone(), None);
        // A transcript literally named `s-1` shadows the first alias.
        let listing = Listing {
            files: vec![("s-1".parse().unwrap(), dir.path().join("s-1.jsonl"))],
            walks: Cell::new(0),
        };
        let ctx = crate::runtime::Ctx {
            clock: &FixedClock,
            transcripts: &listing,
            ..host.core()
        };
        let starter: SessionId = "new-session".parse().unwrap();
        let line = continuation_line(&ctx, &starter, Some("/work"), Provider::ClaudeCode)
            .expect("a reminder");
        assert_eq!(listing.walks.get(), 1, "{choices} choices: {line}");
        let selectors: Vec<&str> = if choices == 1 {
            line.split("continue ")
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .into_iter()
                .collect()
        } else {
            line.lines()
                .filter_map(|row| row.strip_prefix("- "))
                .filter_map(|row| row.split_whitespace().next())
                .collect()
        };
        assert_eq!(selectors.len(), choices as usize, "{line}");
        let known = vec![String::from("s-1")];
        for (shown, count) in selectors.iter().zip(1..=choices) {
            let selector: SessionId = shown.parse().unwrap();
            let resolved = ctx
                .store
                .read()
                .sessions()
                .resolve_with(&selector, &known)
                .unwrap();
            // Newest first: choice `count` is the one updated `count` minutes ago.
            assert_eq!(resolved.as_str(), id(count), "{shown} in {line}");
        }
        assert!(!selectors.contains(&"s-1"), "the shadowed alias: {line}");
    }
}
