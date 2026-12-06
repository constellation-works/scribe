//! The model's answer inside an Orbit agent activity's step output
//! (docs/design/scribe/2_design.md §19.3).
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
/// lists, or `output` itself when it lists none.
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

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Answer {
        title: String,
    }

    #[test]
    fn an_orbit_output_is_read_as_its_listed_answer_keys() {
        let output = json!({
            "title": "t", "response_result_fields": ["title"],
            "provider": "claude", "argv_redacted": ["claude"], "exit_code": 0
        });
        assert_eq!(
            from_output::<Answer>(output).unwrap(),
            Answer { title: "t".into() }
        );
    }

    #[test]
    fn a_key_the_model_added_is_listed_and_still_refused() {
        let output = json!({
            "title": "t", "extra": 1, "response_result_fields": ["title", "extra"],
            "argv_redacted": ["claude"]
        });
        let err = from_output::<Answer>(output).unwrap_err();
        assert!(err.to_string().contains("unknown field `extra`"), "{err}");
    }

    #[test]
    fn an_unlisted_key_is_never_the_answer() {
        let output = json!({"title": "t", "extra": 1, "response_result_fields": ["title"]});
        assert!(from_output::<Answer>(output).is_ok());
    }

    #[test]
    fn an_output_without_the_list_is_the_answer_as_it_stands() {
        assert!(from_output::<Answer>(json!({"title": "t"})).is_ok());
        let err = from_output::<Answer>(json!({"title": "t", "argv_redacted": []})).unwrap_err();
        assert!(
            err.to_string().contains("unknown field `argv_redacted`"),
            "{err}"
        );
    }

    #[test]
    fn an_invalid_envelope_lists_no_answer_and_is_refused() {
        // Orbit sets `response_result_fields` to null when the envelope was invalid.
        let output = json!({"response_result_fields": null, "argv_redacted": []});
        assert!(from_output::<Answer>(output).is_err());
        assert!(from_output::<Answer>(json!({"response_result_fields": []})).is_err());
    }

    #[test]
    fn a_listed_key_the_output_lacks_is_left_out() {
        let output = json!({"title": "t", "response_result_fields": ["title", "gone"]});
        assert!(from_output::<Answer>(output).is_ok());
    }
}
