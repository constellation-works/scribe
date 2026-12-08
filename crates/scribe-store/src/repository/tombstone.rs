//! The forgotten-session guard shared by record writers.

use crate::SessionId;
use crate::driver::sqlite::{Conn, SqlResult};

/// Whether `id` has a forgotten row in `sessions`.
pub(crate) fn is_forgotten(conn: &Conn, id: &SessionId) -> SqlResult<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sessions
         WHERE provider_session = ?1 AND forgotten IS NOT NULL)",
        [id.as_str()],
        |row| row.get(0),
    )
}
