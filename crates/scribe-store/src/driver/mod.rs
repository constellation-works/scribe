//! The storage mechanisms under the store, one module per mechanism: the
//! file layer ([`files`]) and `scribe.db` ([`sqlite`]). A driver sets a
//! mechanism up and returns a handle; it holds no record query and imports
//! nothing of `db/`, `repository/`, `codec/` or `Store`
//! (scripts/check-dependency-direction.sh).

pub(crate) mod files;
pub(crate) mod sqlite;
