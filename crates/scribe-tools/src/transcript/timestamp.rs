//! The time of a transcript message, as every provider writes it.

use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

/// A message's RFC 3339 time, or `None` for text that is not one or a time
/// whose UTC form is outside the years 0 to 9999, such as
/// `9999-12-31T23:59:59-01:00`: the store keeps times in UTC and could not
/// write it.
pub(super) fn timestamp(text: &str) -> Option<OffsetDateTime> {
    let at = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    let utc = at.checked_to_offset(UtcOffset::UTC)?;
    (0..=9999).contains(&utc.year()).then_some(at)
}
