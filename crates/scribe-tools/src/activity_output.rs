//! The model's answer inside an Orbit agent activity's step output
//! (docs/design/0-scribe/2_design.md §19.3).
//!
//! An agent activity's step output is its response envelope's `result` merged
//! with Orbit's own record of the invocation (`provider`, `argv_redacted`,
//! `exit_code`, `final_message` and the like), and `response_result_fields`
//! names the keys that are the agent's. A job that hands `steps.<id>.output`
//! to an apply tool therefore hands it the answer beside that record. The
//! answer types refuse unknown fields, so the apply boundary keeps the listed
//! keys and parses only those; an output without the list is the answer as it
//! stands (a CLI caller's answer, or a deterministic step's output).
//!
//! This is the one place the record is told from the answer. The answer types
//! keep refusing a field the model itself invented: such a key is listed in
//! `response_result_fields` by Orbit, so it reaches the type and is refused
//! there. An output Orbit marked with an invalid envelope lists no keys and
//! reaches the type untouched, so it is refused as well.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// The key Orbit lists the agent's answer fields under.
const RESULT_FIELDS: &str = "response_result_fields";

/// The model's answer in a step output: only the keys `response_result_fields`
/// lists, or `output` itself when the field is absent or not an array. An empty
/// array lists no keys, so the answer is an empty object.
#[must_use]
pub fn answer_of(output: Value) -> Value {
    let Value::Object(mut object) = output else {
        return output;
    };
    let Some(fields) = object.get(RESULT_FIELDS).and_then(Value::as_array) else {
        return Value::Object(object);
    };
    let keys: Vec<String> = fields
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let kept = keys
        .into_iter()
        .filter_map(|key| object.remove(&key).map(|value| (key, value)))
        .collect();
    Value::Object(kept)
}

/// Parse a step output as the model's answer `T`; see [`answer_of`].
///
/// # Errors
///
/// The answer's own parse error: a missing, mistyped or unknown field.
pub fn from_output<T: DeserializeOwned>(output: Value) -> Result<T, serde_json::Error> {
    serde_json::from_value(answer_of(output))
}

/// `#[serde(deserialize_with = ...)]` for a field that holds a step output.
///
/// # Errors
///
/// The answer's own parse error, as [`from_output`].
pub fn deserialize<'de, T, D>(deserializer: D) -> Result<T, D::Error>
where
    T: DeserializeOwned,
    D: Deserializer<'de>,
{
    from_output(Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}
