use time::macros::date;

use crate::{SLUG_CHARS, Stem};

#[test]
fn a_stem_is_the_date_and_a_slug_of_the_title() {
    assert_eq!(
        Stem::new(date!(2026 - 12 - 12), "Sister's wedding!").as_str(),
        "2026-12-12-sister-s-wedding"
    );
    assert_eq!(
        Stem::new(date!(2026 - 12 - 12), "!!").as_str(),
        "2026-12-12-item"
    );
    assert!("2026-12-12-Sister".parse::<Stem>().is_err());
    assert!("../2026-12-12-x".parse::<Stem>().is_err());
}

#[test]
fn a_stem_slug_obeys_its_limit_and_kebab_case() {
    let exact_limit = format!("2026-12-12-{}", "a".repeat(SLUG_CHARS));
    let over_limit = format!("2026-12-12-{}", "a".repeat(SLUG_CHARS + 1));

    assert!(exact_limit.parse::<Stem>().is_ok());
    assert!(over_limit.parse::<Stem>().is_err());
    assert!("2026-12-12--leading".parse::<Stem>().is_err());
    assert!("2026-12-12-trailing-".parse::<Stem>().is_err());
    assert!("2026-12-12-repeated--hyphen".parse::<Stem>().is_err());
    assert!("2026-12-12-café".parse::<Stem>().is_err());
}
