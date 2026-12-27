//! That `scribe init` asked the user about a provider's summaries and got
//! an answer that was not a yes (docs/design/worker/2_design.md §6): it
//! asks once. A store without the table reads as one where init never
//! asked.

use time::OffsetDateTime;

use super::Sessions;
use crate::driver::sqlite::schema::QUESTIONS_VERSION;
use crate::driver::sqlite::{db_error, stamp};
use crate::repository::{Access, ReadWrite};
use crate::{Provider, Result};

impl<A: Access> Sessions<'_, A> {
    /// Whether `init` asked about `provider`'s summaries before and the
    /// answer was not a yes.
    ///
    /// # Errors
    ///
    /// The store's read errors.
    pub fn asked_at_init(&self, provider: Provider) -> Result<bool> {
        let context = A::read_context(&self.context);
        if !context.root_exists()? {
            return Ok(false);
        }
        let (asked, _) = context.read_with(|conn, version, path| {
            if version < QUESTIONS_VERSION {
                return Ok(false);
            }
            conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM summary_questions WHERE provider = ?1)",
                [provider.as_str()],
                |row| row.get(0),
            )
            .map_err(|error| db_error("read what init asked from", path, error))
        })?;
        Ok(asked)
    }
}

impl Sessions<'_, ReadWrite> {
    /// Keep that `init` asked about `provider`'s summaries at `at` and the
    /// answer was not a yes. Returns whether that was not kept before.
    ///
    /// # Errors
    ///
    /// The store's write errors.
    pub fn keep_asked_at_init(&self, provider: Provider, at: OffsetDateTime) -> Result<bool> {
        self.context.step("write to", |conn, path| {
            let kept = conn
                .execute(
                    "INSERT INTO summary_questions (provider, asked) VALUES (?1, ?2)
                     ON CONFLICT (provider) DO NOTHING",
                    (provider.as_str(), stamp(at)),
                )
                .map_err(|error| db_error("write what init asked to", path, error))?;
            Ok(kept > 0)
        })
    }
}
