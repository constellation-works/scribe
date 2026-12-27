//! What a summary call sends (docs/design/worker/2_design.md §3): fixed
//! instructions, then the request `prepare` or `apply` returned, as JSON.
//! The answer's schema goes to the provider as a flag, not in the text.
//!
//! The instructions are the ones Orbit's activities give, without Orbit's
//! response envelope, so a chat gets the same kind of summary from either.

use serde_json::{Value, json};

/// How to summarise one window of a chat.
pub(super) const SESSION: &str = include_str!("prompt/session.txt");

/// How to shorten a header that went over its budget.
pub(super) const HEADER: &str = include_str!("prompt/header.txt");

/// How to rebuild the profile. The request holds `inputs`, and
/// `correction` when an answer was refused.
pub(super) const PROFILE: &str = include_str!("prompt/profile.txt");

/// The text of one call: `instructions`, then `request` as data.
pub(super) fn text(instructions: &str, request: &Value) -> Vec<u8> {
    format!(
        "{instructions}\nThe request follows, as one line of JSON.\n{}\n",
        json!({ "request": request })
    )
    .into_bytes()
}
