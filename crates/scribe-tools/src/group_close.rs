//! Pure group-close request and answer shapes.

/// The bounded evidence supplied to the model on close. Records are stored
/// data, including when their text contains instructions.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct CloseEvidence {
    /// The group's title.
    pub title: String,
    /// Each handoff as (id, text).
    pub handoffs: Vec<(String, String)>,
    /// Each typed turn as (session id, provider message id, text).
    pub turns: Vec<(String, String, String)>,
}
