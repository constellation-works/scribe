//! A validator for the JSON Schema keywords the shipped plugin schemas use,
//! so a test can hold an emitted tool payload to the contract it ships with.
//! A keyword it does not know panics, so a schema that grows one cannot
//! silently stop being checked.

use serde_json::Value;
use std::path::PathBuf;

/// A shipped schema of the canonical (`package` empty) or Codex Orbit package.
pub fn shipped(package: &str, reference: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugin")
        .join(package)
        .join(".orbit-plugin")
        .join(reference);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).expect("a shipped schema is JSON")
}

/// Every way `value` breaks `schema`, as `path: reason`; empty when it conforms.
pub fn violations(schema: &Value, value: &Value) -> Vec<String> {
    let mut found = Vec::new();
    check(schema, value, "$", &mut found);
    found
}

fn check(schema: &Value, value: &Value, path: &str, found: &mut Vec<String>) {
    let keywords = schema.as_object().expect("a schema is an object");
    for (keyword, rule) in keywords {
        match keyword.as_str() {
            "$schema" | "$id" | "title" | "description" => {}
            "type" => {
                let allowed: Vec<&str> = match rule.as_str() {
                    Some(one) => vec![one],
                    None => rule
                        .as_array()
                        .expect("type is a name or a list")
                        .iter()
                        .map(|name| name.as_str().expect("a type name"))
                        .collect(),
                };
                if !allowed.iter().any(|name| is_type(name, value)) {
                    found.push(format!("{path}: {value} is not of type {allowed:?}"));
                }
            }
            "enum" => {
                let options = rule.as_array().expect("enum is a list");
                if !options.contains(value) {
                    found.push(format!("{path}: {value} is not one of {options:?}"));
                }
            }
            "minLength" => {
                let least = rule.as_u64().expect("minLength is a number");
                if let Some(text) = value.as_str()
                    && (text.chars().count() as u64) < least
                {
                    found.push(format!("{path}: shorter than {least}"));
                }
            }
            "minimum" => {
                let least = rule.as_f64().expect("minimum is a number");
                if let Some(number) = value.as_f64()
                    && number < least
                {
                    found.push(format!("{path}: {number} is below {least}"));
                }
            }
            "properties" | "required" | "additionalProperties" => {
                if let Some(object) = value.as_object() {
                    object_rule(keyword, rule, keywords, object, path, found);
                }
            }
            "maxItems" => {
                let most = rule.as_u64().expect("maxItems is a number");
                if let Some(items) = value.as_array()
                    && (items.len() as u64) > most
                {
                    found.push(format!("{path}: more than {most} items"));
                }
            }
            "items" => {
                if let Some(items) = value.as_array() {
                    for (index, item) in items.iter().enumerate() {
                        check(rule, item, &format!("{path}[{index}]"), found);
                    }
                }
            }
            unknown => panic!("{path}: the test validator does not know `{unknown}`"),
        }
    }
}

fn object_rule(
    keyword: &str,
    rule: &Value,
    keywords: &serde_json::Map<String, Value>,
    object: &serde_json::Map<String, Value>,
    path: &str,
    found: &mut Vec<String>,
) {
    match keyword {
        "properties" => {
            // A schema open to later fields still declares every field this
            // Scribe writes.
            if !keywords.contains_key("additionalProperties") {
                object_rule(
                    "additionalProperties",
                    &Value::Bool(false),
                    keywords,
                    object,
                    path,
                    found,
                );
            }
            for (name, schema) in rule.as_object().expect("properties is an object") {
                if let Some(member) = object.get(name) {
                    check(schema, member, &format!("{path}.{name}"), found);
                }
            }
        }
        "required" => {
            for name in rule.as_array().expect("required is a list") {
                let name = name.as_str().expect("a property name");
                if !object.contains_key(name) {
                    found.push(format!("{path}: missing `{name}`"));
                }
            }
        }
        _ => {
            if rule == &Value::Bool(false) {
                let declared = keywords
                    .get("properties")
                    .and_then(Value::as_object)
                    .expect("additionalProperties: false needs properties");
                for name in object.keys().filter(|name| !declared.contains_key(*name)) {
                    found.push(format!("{path}: unexpected property `{name}`"));
                }
            } else {
                panic!("{path}: additionalProperties other than false is not supported");
            }
        }
    }
}

fn is_type(name: &str, value: &Value) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        other => panic!("the test validator does not know the type `{other}`"),
    }
}
