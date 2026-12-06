use serde::Deserialize;
use serde_json::json;

use crate::activity_output::from_output;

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
