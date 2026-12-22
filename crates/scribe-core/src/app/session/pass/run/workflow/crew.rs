//! The weighted crew pool a session-pass window is distilled on
//! (2_design.md §19.3.2): which crew a window's first attempt runs on, and
//! the other crew its one alternate attempt uses after a timeout.
//!
//! The grammar mirrors Orbit's crew pools: bare names (equal weights) or
//! `name:weight` entries, never mixed. Orbit draws a pool once per run;
//! scribe draws per window, keyed on the window's sealed basis, so each
//! window's draw is independent and a replayed step draws the same crew.

use serde_json::json;

/// The most entries a pool may list.
const MAX_ENTRIES: usize = 16;

/// The longest crew name accepted.
const MAX_NAME: usize = 64;

/// A parsed, valid crew pool: at least one crew with a positive weight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrewPool {
    /// Crews with a positive weight, in name order.
    members: Vec<(String, u64)>,
}

impl CrewPool {
    /// Parse `entries`; `Ok(None)` for an empty pool, which leaves the
    /// single configured crew in charge.
    ///
    /// # Errors
    ///
    /// A one-line reason for an entry list that is not a valid pool.
    pub fn parse(entries: &[String]) -> Result<Option<Self>, String> {
        if entries.is_empty() {
            return Ok(None);
        }
        if entries.len() > MAX_ENTRIES {
            return Err(format!("a crew pool lists at most {MAX_ENTRIES} crews"));
        }
        let mut weighted = None;
        let mut members: Vec<(String, u64)> = Vec::new();
        for entry in entries {
            let (name, weight) = match entry.split_once(':') {
                Some((name, weight)) => {
                    let weight = weight
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .filter(|weight| *weight <= 1_000_000)
                        .ok_or_else(|| {
                            "a crew pool weight is a whole number from 0 to 1000000".to_owned()
                        })?;
                    (name.trim(), Some(weight))
                }
                None => (entry.trim(), None),
            };
            if name.is_empty()
                || name.chars().count() > MAX_NAME
                || name.chars().any(char::is_whitespace)
            {
                return Err(format!(
                    "a crew pool entry names one crew of 1 to {MAX_NAME} characters"
                ));
            }
            if *weighted.get_or_insert(weight.is_some()) != weight.is_some() {
                return Err(
                    "a crew pool lists only bare crews or only name:weight entries".to_owned(),
                );
            }
            if members.iter().any(|(known, _)| known == name) {
                return Err(format!("a crew pool names {name} more than once"));
            }
            members.push((name.to_owned(), weight.unwrap_or(1)));
        }
        members.retain(|(_, weight)| *weight > 0);
        if members.is_empty() {
            return Err("a crew pool gives at least one crew a weight above 0".to_owned());
        }
        members.sort();
        Ok(Some(Self { members }))
    }

    /// The crews for the window `key` names: the first by weight, and the
    /// alternate by weight among the others.
    #[must_use]
    pub fn draw(&self, key: &str) -> CrewDraw {
        let first = pick(&self.members, ticket("crew draw", key));
        let others: Vec<(String, u64)> = self
            .members
            .iter()
            .filter(|(name, _)| *name != first)
            .cloned()
            .collect();
        let alternate =
            (!others.is_empty()).then(|| pick(&others, ticket("alternate crew draw", key)));
        CrewDraw { first, alternate }
    }
}

/// The crews one window runs on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrewDraw {
    /// The first attempt's crew.
    pub first: String,
    /// A different crew for the one retry after a first-attempt timeout;
    /// `None` when the pool has no other crew with a positive weight.
    pub alternate: Option<String>,
}

/// A uniform 64-bit ticket for `key`, labeled by what it draws.
fn ticket(label: &str, key: &str) -> u64 {
    let digest = scribe_store::digest::bytes_sha256(json!([label, key]).to_string().as_bytes());
    u64::from_str_radix(&digest[..16], 16).unwrap_or(0)
}

/// Walk `members` in order over `[0, total)`.
fn pick(members: &[(String, u64)], ticket: u64) -> String {
    let total: u64 = members.iter().map(|(_, weight)| weight).sum();
    let mut at = ticket % total.max(1);
    for (name, weight) in members {
        if at < *weight {
            return name.clone();
        }
        at -= weight;
    }
    members[members.len() - 1].0.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(entries: &[&str]) -> Result<Option<CrewPool>, String> {
        CrewPool::parse(
            &entries
                .iter()
                .map(|entry| (*entry).to_owned())
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn an_empty_pool_leaves_the_single_crew() {
        assert_eq!(pool(&[]), Ok(None));
    }

    #[test]
    fn invalid_pools_are_refused() {
        for entries in [
            &["haiku:50", "luna"][..],
            &["haiku:50", "haiku:50"],
            &["haiku:0", "luna:0"],
            &["haiku:-1"],
            &["haiku:x"],
            &[""],
            &["two words"],
        ] {
            assert!(pool(entries).is_err(), "{entries:?}");
        }
    }

    #[test]
    fn a_draw_is_stable_and_the_alternate_is_the_other_crew() {
        let pool = pool(&["luna:50", "haiku:50"]).unwrap().unwrap();
        let draw = pool.draw("basis-1");
        assert_eq!(draw, pool.draw("basis-1"));
        let alternate = draw.alternate.clone().unwrap();
        assert_ne!(alternate, draw.first);
        assert!(["haiku", "luna"].contains(&draw.first.as_str()));
        assert!(["haiku", "luna"].contains(&alternate.as_str()));
    }

    #[test]
    fn equal_weights_split_first_choices_evenly_and_zero_is_never_drawn() {
        let pool = pool(&["haiku:50", "luna:50", "sonnet:0"]).unwrap().unwrap();
        let mut haiku = 0;
        for window in 0..4000 {
            let draw = pool.draw(&format!("window-{window}"));
            assert_ne!(draw.first, "sonnet");
            assert_ne!(draw.alternate.as_deref(), Some("sonnet"));
            haiku += usize::from(draw.first == "haiku");
        }
        // 4000 fair draws land within 1800..2200 with overwhelming odds.
        assert!((1800..2200).contains(&haiku), "{haiku}");
    }

    #[test]
    fn bare_names_weigh_equally_and_a_single_crew_has_no_alternate() {
        let pool_of_two = pool(&["haiku", "luna"]).unwrap().unwrap();
        let firsts: std::collections::BTreeSet<String> = (0..64)
            .map(|window| pool_of_two.draw(&window.to_string()).first)
            .collect();
        assert_eq!(firsts.len(), 2);
        let single = pool(&["haiku:5", "luna:0"]).unwrap().unwrap();
        assert_eq!(
            single.draw("any"),
            CrewDraw {
                first: "haiku".into(),
                alternate: None
            }
        );
    }
}
