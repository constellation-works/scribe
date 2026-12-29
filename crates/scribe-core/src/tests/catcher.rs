//! The catcher configuration the tag-rule tests share.

use crate::config::Config;

/// The `idea` catcher scribe shipped until 2_design.md §15.9 phase 2, now
/// a config example (specs/catchers.md): an action tag whose claims the
/// pass writes itself.
const IDEA_CATCHER: &str = concat!(
    r#"
[tags.idea]
action = true
description = "a future consideration worth revisiting"
[tags.idea.capture]
from = "user"
route = "write"
"#,
    r#"triggers = ["have * an idea", "had an idea", "here's an idea", "#,
    r#""what do you think about * idea", "what if we"]"#,
    "\n",
    r#"criteria = "The user proposes something that could be built, changed or tried, "#,
    r#"and the session does not carry it out.""#,
    "\n",
    r#"not = "A direction to act now; a preference; a question of fact; "#,
    r#"an idea the session goes on to carry out.""#,
    "\n",
);

/// The shipped tags plus [`IDEA_CATCHER`].
pub(crate) fn tags_with_idea() -> crate::tag::TagTable {
    Config::parse(IDEA_CATCHER).unwrap().tags
}
