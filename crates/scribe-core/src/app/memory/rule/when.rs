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
    let digits = word.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
    let date = digits.parse::<u8>().ok()?;
    let suffix = &word[digits.len()..];
    let ordinal = match date % 100 {
        11..=13 => "th",
        _ => match date % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        },
    };
    (suffix.is_empty() || suffix == ordinal).then_some(date)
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
    .position(|item| *item == word)
    .and_then(|index| u8::try_from(index).ok().map(|count| count + 1))
}

/// Resolve the first recognized date phrase in `quote` to inclusive days.
#[must_use]
pub fn when(quote: &str, today: Date) -> Option<(Date, Date)> {
    let lower = quote.to_lowercase();
    let words: Vec<&str> = lower
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-' || ch == '/' || ch == '×'))
        .filter(|word| !word.is_empty())
        .collect();
    let add = |inner_count: i64| {
        let seconds = inner_count.checked_mul(86_400)?;
        today.checked_add(Duration::seconds(seconds))
    };
    let one = |other_date| Some((other_date, other_date));
    for (other_index, word) in words.iter().enumerate() {
        let next = |other_count: usize| words.get(other_index + other_count).copied().unwrap_or("");
        let prev = other_index
            .checked_sub(1)
            .and_then(|inner_index| words.get(inner_index))
            .copied()
            .unwrap_or("");
        let parts: Vec<&str> = word.split('-').collect();
        if parts.len() == 3
            && parts[0].len() == 4
            && let (Ok(year_part), Ok(month_part), Ok(day_part)) =
                (parts[0].parse(), parts[1].parse(), parts[2].parse())
            && let Some(date) = day(year_part, month_part, day_part)
        {
            return one(date);
        }
        let parts: Vec<&str> = word.split('/').collect();
        if (parts.len() == 2 || parts.len() == 3)
            && let (Ok(each_month), Ok(each_day)) = (parts[0].parse(), parts[1].parse())
        {
            // A supplied year must be exactly four ASCII digits. One that is not is no date,
            // never a missing year.
            let year = match parts.get(2) {
                None => Some(None),
                Some(year) if year.len() == 4 && year.bytes().all(|byte| byte.is_ascii_digit()) => {
                    year.parse().ok().map(Some)
                }
                Some(_) => None,
            };
            if let Some(year) = year
                && let Some(date) = calendar(each_month, each_day, year, today)
            {
                return one(date);
            }
        }
        if let Some(inner_month) = month(word)
            && let Some(inner_day) = number(next(1))
        {
            let year = next(2).parse::<i32>().ok().filter(|year| *year >= 1000);
            if let Some(date) = calendar(inner_month, inner_day, year, today) {
                return one(date);
            }
        }
        if let (Some(other_day), Some(other_month)) = (number(word), month(next(1))) {
            let year = next(2).parse::<i32>().ok().filter(|year| *year >= 1000);
            if let Some(date) = calendar(other_month, other_day, year, today) {
                return one(date);
            }
        }
        match *word {
            "today" | "tonight" => return one(today),
            "tomorrow" => {
                return one(add(
                    if other_index >= 3
                        && words[other_index - 3..other_index] == ["the", "day", "after"]
                    {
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
                let (year, month) = if today.month() == Month::December {
                    (today.year() + 1, 1)
                } else {
                    (today.year(), today.month() as u8 + 1)
                };
                let first = day(year, month, 1)?;
                let after = if month == 12 {
                    day(year + 1, 1, 1)?
                } else {
                    day(year, month + 1, 1)?
                };
                return Some((first, after - Duration::days(1)));
            }
            "in" => {
                if let Ok(count) = next(1).parse::<i64>() {
                    let (scale, spread) = match next(2) {
                        "day" | "days" => (1, 1),
                        "week" | "weeks" => (7, 3),
                        _ => continue,
                    };
                    let center = count.checked_mul(scale)?;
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
        .position(|other_word| other_word == word)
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
