//! The version a write reads again once it holds the lock. Unit tests under
//! STD-04 R23, an interleaving that needs a seam: another handle moves the
//! store's version after a writer opened and before it takes the lock, and
//! no call through the store can place a step between those two.

use cw_sqlite::Writer;
use std::path::Path;

use crate::driver::sqlite::{DB_FILE, DEFAULT_LOCK_WAIT, open_new_writer, schema, scope};
use crate::testing::private_tempdir;
use crate::{Error, Result};

/// The two places a store write takes its lock.
#[derive(Clone, Copy, Debug)]
enum Taker {
    /// The store transaction.
    Store,
    /// A transaction a repository begins outside one.
    Outermost,
}

impl Taker {
    /// Take the lock on `writer` and give it back.
    fn take(self, writer: &Writer, path: &Path) -> Result<()> {
        match self {
            Self::Store => scope::begin_outer(writer, path).map(|()| scope::rollback_outer(writer)),
            Self::Outermost => scope::Tx::begin(writer, path, "write to").map(drop),
        }
    }
}

#[test]
fn a_write_never_begins_on_a_store_whose_version_moved_after_its_writer_opened() {
    let dir = private_tempdir();
    let path = dir.path().join(DB_FILE);
    let open = || open_new_writer(dir.path(), DEFAULT_LOCK_WAIT);
    // Another handle on the store, as another build's writer would be.
    let other = open().unwrap();
    let move_to = |version: u32| other.pragma_update(None, "user_version", version).unwrap();
    for taker in [Taker::Store, Taker::Outermost] {
        for moved_to in [schema() + 1, schema() - 1] {
            let case = format!("{taker:?}, version moved to {moved_to}");
            let writer = open().unwrap();
            move_to(moved_to);

            let refused = taker.take(&writer, &path).unwrap_err();

            if moved_to > schema() {
                // What a build gives when it opens a store a newer one wrote.
                assert!(
                    matches!(refused, Error::NewerFormat { .. }),
                    "{case}: {refused}"
                );
                assert_eq!(
                    refused.to_string(),
                    open().unwrap_err().to_string(),
                    "{case}"
                );
            } else {
                assert!(
                    matches!(refused, Error::Database { .. }),
                    "{case}: {refused}"
                );
            }
            // The refused writer holds nothing, and the store is as the other
            // handle left it.
            assert!(writer.is_autocommit(), "{case}");
            other.execute_batch("BEGIN IMMEDIATE; COMMIT").unwrap();
            let left: u32 = other
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
            assert_eq!(left, moved_to, "{case}");
            move_to(schema());
        }
    }
}
