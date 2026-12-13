//! Read table rows for the JSONL export in its stable order and shape.

use serde_json::{Map, Value};
use std::path::Path;

use crate::Result;
use crate::driver::sqlite::{Conn, SqlValue as Sql, db_error};

/// Convert one SQLite column value into the JSON value `export_rows` writes.
fn export_sql_value(sql: Sql) -> Value {
    match sql {
        Sql::Null => Value::Null,
        Sql::Integer(count) => Value::Number(count.into()),
        Sql::Real(real) => serde_json::Number::from_f64(real).map_or(Value::Null, Value::Number),
        Sql::Text(text) => Value::String(text),
        Sql::Blob(bytes) => Value::String(String::from_utf8_lossy(&bytes).into_owned()),
    }
}

/// Every table's rows as JSON objects, for `scribe export --as jsonl`:
/// `(table, row)` in table order, then row order. Reads only.
pub(crate) fn export_rows(
    conn: &Conn,
    version: u32,
    db: &Path,
    tables: &[(&'static str, &str)],
) -> Result<Vec<(&'static str, Value)>> {
    let err = |error| db_error("export", db, error);
    let mut out = Vec::new();
    for &(table, order) in tables {
        let mut select = conn
            .prepare(&export_select(table, order, version))
            .map_err(err)?;
        let names: Vec<String> = select.column_names().map(str::to_owned).collect();
        let mut rows = select.query([]).map_err(err)?;
        while let Some(row) = rows.next().map_err(err)? {
            let mut obj = Map::new();
            for (index, name) in names.iter().enumerate() {
                let value = export_sql_value(row.get::<_, Sql>(index).map_err(err)?);
                obj.insert(name.clone(), value);
            }
            // A database last written by an older build can still carry
            // the original header on its tombstone.
            if table == "sessions" && obj.get("forgotten").is_some_and(|value| !value.is_null()) {
                for (name, value) in &mut obj {
                    match name.as_str() {
                        "id" | "provider_session" | "forgotten" => {}
                        "has_record" | "has_switch" => *value = Value::from(0),
                        _ => *value = Value::Null,
                    }
                }
            }
            out.push((table, Value::Object(obj)));
        }
    }
    Ok(out)
}

/// The `SELECT` [`export_rows`] runs for one table. Deletion residue from
/// older builds is omitted even on a read-only database.
fn export_select(table: &str, order: &str, version: u32) -> String {
    if version >= 4
        && matches!(
            table,
            "rebuild_checkpoints" | "segments" | "session_terms" | "session_links"
        )
    {
        return format!(
            "SELECT c.* FROM {table} AS c
             JOIN sessions AS s ON s.id = c.session
             WHERE s.forgotten IS NULL
             ORDER BY {order}"
        );
    }
    format!("SELECT * FROM {table} ORDER BY {order}")
}
