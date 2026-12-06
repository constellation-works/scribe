//! Fixed English date phrases, interpreted against a supplied local day.

use time::{Date, Duration, Month};

fn day(year: i32, month: u8, date: u8) -> Option<Date> {
    Date::from_calendar_date(year, Month::try_from(month).ok()?, date).ok()
}

fn calendar(month: u8, date: u8, year: Option<i32>, today: Date) -> Option<Date> {
    if let Some(year) = year {
        return day(year, month, date);
    }
    (today.year()..=today.year() + 2)
        .filter_map(|year| day(year, month, date))
        .find(|date| *date >= today && super::plausible_date(*date, today))
}

fn number(word: &str) -> Option<u8> {
    word.trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .parse()
        .ok()
}

fn month(word: &str) -> Option<u8> {
    [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ]
    .iter()
    .position(|m| *m == word)
    .and_then(|i| u8::try_from(i).ok().map(|n| n + 1))
}

/// Resolve the first recognized date phrase in `quote` to inclusive days.
#[must_use]
pub fn when(quote: &str, today: Date) -> Option<(Date, Date)> {
    let lower = quote.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '/'))
        .filter(|w| !w.is_empty())
        .collect();
    let add = |n| today.checked_add(Duration::days(n));
    let one = |d| Some((d, d));
    for (i, word) in words.iter().enumerate() {
        let next = |n: usize| words.get(i + n).copied().unwrap_or("");
        let prev = i
            .checked_sub(1)
            .and_then(|j| words.get(j))
            .copied()
            .unwrap_or("");
        let parts: Vec<&str> = word.split('-').collect();
        if parts.len() == 3
            && parts[0].len() == 4
            && let (Ok(y), Ok(m), Ok(d)) = (parts[0].parse(), parts[1].parse(), parts[2].parse())
            && let Some(date) = day(y, m, d)
        {
            return one(date);
        }
        let parts: Vec<&str> = word.split('/').collect();
        if (parts.len() == 2 || parts.len() == 3)
            && let (Ok(m), Ok(d)) = (parts[0].parse(), parts[1].parse())
        {
            let year = if parts.len() == 3 {
                parts[2].parse().ok()
            } else {
                None
            };
            if let Some(date) = calendar(m, d, year, today) {
                return one(date);
            }
        }
        if let Some(m) = month(word)
            && let Some(d) = number(next(1))
        {
            let year = next(2).parse::<i32>().ok().filter(|y| *y >= 1000);
            if let Some(date) = calendar(m, d, year, today) {
                return one(date);
            }
        }
        if let (Some(d), Some(m)) = (number(word), month(next(1))) {
            let year = next(2).parse::<i32>().ok().filter(|y| *y >= 1000);
            if let Some(date) = calendar(m, d, year, today) {
                return one(date);
            }
        }
        match *word {
            "today" | "tonight" => return one(today),
            "tomorrow" => {
                return one(add(
                    if i >= 3 && words[i - 3..i] == ["the", "day", "after"] {
                        2
                    } else {
                        1
                    },
                )?);
            }
            "this" if ["morning", "afternoon", "evening"].contains(&next(1)) => return one(today),
            "this" | "next" if next(1) == "week" || next(1) == "weekend" => {
                let sunday = 7 - i64::from(today.weekday().number_from_monday());
                let following = if *word == "next" { 7 } else { 0 };
                let (start, end) = if next(1) == "week" {
                    (
                        if following == 0 { 0 } else { sunday + 1 },
                        sunday + following,
                    )
                } else {
                    (sunday - 1 + following, sunday + following)
                };
                return Some((add(start)?, add(end)?));
            }
            "end"
                if (next(1) == "of" && next(2) == "month")
                    || (next(1) == "of" && next(2) == "the" && next(3) == "month") =>
            {
                let first = if today.month() == Month::December {
                    day(today.year() + 1, 1, 1)?
                } else {
                    day(today.year(), today.month() as u8 + 1, 1)?
                };
                return Some((first - Duration::days(3), first - Duration::days(1)));
            }
            "next" if next(1) == "month" => {
                let (y, m) = if today.month() == Month::December {
                    (today.year() + 1, 1)
                } else {
                    (today.year(), today.month() as u8 + 1)
                };
                let first = day(y, m, 1)?;
                let after = if m == 12 {
                    day(y + 1, 1, 1)?
                } else {
                    day(y, m + 1, 1)?
                };
                return Some((first, after - Duration::days(1)));
            }
            "in" => {
                if let Ok(n) = next(1).parse::<i64>() {
                    let (scale, spread) = match next(2) {
                        "day" | "days" => (1, 1),
                        "week" | "weeks" => (7, 3),
                        _ => continue,
                    };
                    let center = n.checked_mul(scale)?;
                    return Some((
                        add(center.checked_sub(spread)?)?,
                        add(center.checked_add(spread)?)?,
                    ));
                }
            }
            _ => {}
        }
        if let Some(index) = [
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
        ]
        .iter()
        .position(|w| w == word)
        {
            let delta = (i64::try_from(index).ok()? + 1
                - i64::from(today.weekday().number_from_monday()))
            .rem_euclid(7);
            if prev == "next" {
                let first = if delta == 0 { 7 } else { delta };
                return Some((add(first)?, add(if delta == 0 { 7 } else { delta + 7 })?));
            }
            return one(add(delta)?);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::when;

    #[test]
    fn resolves_table() {
        let today = date!(2026 - 12 - 02);
        let cases = [
            ("2026-12-20", date!(2026 - 12 - 20), date!(2026 - 12 - 20)),
            ("12/20", date!(2026 - 12 - 20), date!(2026 - 12 - 20)),
            (
                "20th December 2026",
                date!(2026 - 12 - 20),
                date!(2026 - 12 - 20),
            ),
            (
                "December 20th",
                date!(2026 - 12 - 20),
                date!(2026 - 12 - 20),
            ),
            ("today", today, today),
            ("tonight", today, today),
            ("this morning", today, today),
            ("this afternoon", today, today),
            ("this evening", today, today),
            ("tomorrow", date!(2026 - 12 - 03), date!(2026 - 12 - 03)),
            (
                "the day after tomorrow",
                date!(2026 - 12 - 04),
                date!(2026 - 12 - 04),
            ),
            ("Friday", date!(2026 - 12 - 04), date!(2026 - 12 - 04)),
            ("next Friday", date!(2026 - 12 - 04), date!(2026 - 12 - 11)),
            (
                "next Wednesday",
                date!(2026 - 12 - 09),
                date!(2026 - 12 - 09),
            ),
            ("this week", today, date!(2026 - 12 - 06)),
            ("next week", date!(2026 - 12 - 07), date!(2026 - 12 - 13)),
            ("this weekend", date!(2026 - 12 - 05), date!(2026 - 12 - 06)),
            ("next weekend", date!(2026 - 12 - 12), date!(2026 - 12 - 13)),
            (
                "end of the month",
                date!(2026 - 12 - 29),
                date!(2026 - 12 - 31),
            ),
            ("end of month", date!(2026 - 12 - 29), date!(2026 - 12 - 31)),
            ("next month", date!(2027 - 01 - 01), date!(2027 - 01 - 31)),
            ("in 2 days", date!(2026 - 12 - 03), date!(2026 - 12 - 05)),
            ("in 2 weeks", date!(2026 - 12 - 13), date!(2026 - 12 - 19)),
        ];
        for (phrase, start, end) in cases {
            assert_eq!(when(phrase, today), Some((start, end)), "{phrase}");
        }
        assert_eq!(when("the deadline is due", today), None);
    }
}
