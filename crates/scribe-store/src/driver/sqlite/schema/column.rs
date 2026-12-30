//! Column additions shared by the group and session migrations.

use cw_sqlite::rusqlite::{self, Transaction};

/// Add a column unless a replay after a schema-version reset finds it there.
pub(super) fn add_column(
    tx: &Transaction<'_>,
    table: &str,
    name: &str,
    kind: &str,
) -> rusqlite::Result<()> {
    let exists = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, name],
        |row| row.get::<_, bool>(0),
    )?;
    if !exists {
        tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {name} {kind};"))?;
    }
    Ok(())
}
