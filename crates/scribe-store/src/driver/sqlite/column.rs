//! How a record field is stored as a column of `scribe.db`: the column kinds,
//! the conversion of a JSON value to and from a SQLite value, and the quoting
//! of a column name. A table family's own file holds its column lists and
//! queries; this is the encoding they share.

use cw_sqlite::rusqlite::types::Value as Sql;
use serde_json::{Map, Value};

/// How a field is stored.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Col {
    /// A string, as TEXT.
    Text,
    /// A bool, as 0 or 1.
    Bool,
    /// A whole number, as INTEGER.
    Int,
    /// A list or an object, as its JSON text.
    Json,
}

/// `name` as a quoted SQL identifier.
pub(crate) fn quoted(name: &str) -> String {
    format!("\"{name}\"")
}

/// `value` as a SQLite value of column kind `col`; `field` names it in an error.
pub(crate) fn to_sql(
    field: &str,
    value: Option<&Value>,
    col: Col,
) -> std::result::Result<Sql, String> {
    Ok(match (value.unwrap_or(&Value::Null), col) {
        (Value::Null, _) => Sql::Null,
        (Value::String(text), Col::Text) => Sql::Text(text.clone()),
        (Value::Bool(flag), Col::Bool) => Sql::Integer(i64::from(*flag)),
        (Value::Number(number), Col::Int) => Sql::Integer(
            number
                .as_i64()
                .ok_or_else(|| format!("{field} is out of range"))?,
        ),
        (other_value, Col::Json) => Sql::Text(other_value.to_string()),
        (value, _) => return Err(format!("{field} has an unexpected shape: {value}")),
    })
}

/// A SQLite value of column kind `col` as a JSON value; `field` names it in an error.
pub(crate) fn from_sql(field: &str, value: Sql, col: Col) -> std::result::Result<Value, String> {
    Ok(match (value, col) {
        (Sql::Null, _) => Value::Null,
        (Sql::Text(other_text), Col::Text) => Value::String(other_text),
        (Sql::Integer(other_index), Col::Bool) => Value::Bool(other_index != 0),
        (Sql::Integer(index), Col::Int) => Value::Number(index.into()),
        (Sql::Text(text), Col::Json) => {
            serde_json::from_str(&text).map_err(|error| format!("{field} is not JSON: {error}"))?
        }
        (_, _) => return Err(format!("{field} has the wrong column type")),
    })
}

/// The JSON object a value serializes to.
pub(crate) fn object<T: serde::Serialize>(
    value: &T,
) -> std::result::Result<Map<String, Value>, String> {
    match serde_json::to_value(value).map_err(|error| error.to_string())? {
        Value::Object(map) => Ok(map),
        other @ (Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::String(_)
        | Value::Array(_)) => Err(format!("expected an object, found {other}")),
    }
}

/// The values of `spec`'s columns in `obj`, in `spec`'s order.
pub(crate) fn columns(
    obj: &Map<String, Value>,
    spec: &[(&str, Col)],
) -> std::result::Result<Vec<Sql>, String> {
    spec.iter()
        .map(|(name, col)| to_sql(name, obj.get(*name), *col))
        .collect()
}
