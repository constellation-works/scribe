use scribe_store::fixture::entry;
use time::macros::{date, datetime};
use time::{Duration, OffsetDateTime};

use crate::consistency;
use crate::entry::Entry;
use crate::proposal::ProposalKind;

const T0: OffsetDateTime = datetime!(2026-10-01 09:00 UTC);

/// An active entry `id`, recorded `days` after T0, saying `content`.
fn with(id: &str, days: i64, content: &str) -> Entry {
    let mut other_entry = entry(id, T0 + Duration::days(days));
    other_entry.content = content.to_owned();
    other_entry.said = format!("#scribe {}: {content}", other_entry.tag);
    other_entry
}

#[test]
fn a_stale_draft_quotes_the_start_of_the_entry() {
    let mut entry = with("preferences-3", 6, "the release train leaves on Thursdays");
    entry.review_after = Some(date!(2026 - 11 - 01));
    let draft = consistency::stale(&entry);
    assert_eq!(draft.kind, ProposalKind::Stale);
    assert_eq!(draft.newer, None);
    assert_eq!(
        draft.quotes[0].text,
        "the release train leaves on Thursdays"
    );
    assert!(draft.reason.contains("2026-11-01"), "{}", draft.reason);
}
