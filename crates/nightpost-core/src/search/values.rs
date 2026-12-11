//! Reading the values of date and size operators: `before:2026/01/31`,
//! `after:"last month"`, `older_than:3m`, `larger:5M`.
//!
//! Dates look back from now, unlike snooze's `parse_when`, which looks
//! forward ("monday" there is next Monday; here it's the last one). A day,
//! month or year means its start, in local time, so `after:2026/03/01
//! before:2026/04/01` is March. Seasons ("last spring") are left out on
//! purpose: which months they are depends on the hemisphere.

use chrono::{DateTime, Datelike, Duration, Local, Months, NaiveDate, NaiveDateTime, TimeZone, Utc, Weekday};

/// The start of the day, month or year `value` names, or a moment
/// (`"2026/01/31 14:30"`, Unix seconds), in local time. `None` if it isn't
/// a date. Accepts `2026/01/31`, `2026-01-31`, `2026/01`, `2026`,
/// `today`, `yesterday`, weekdays (`monday`, `mon`, `last monday`),
/// `this week|month|year`, `last week|month|year`, month names
/// (`march`, `march 2025`) and ages (`3 days ago`, `2w`).
pub(super) fn moment(value: &str, now: DateTime<Local>) -> Option<DateTime<Utc>> {
    let s = value.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let today = now.date_naive();
    if s.len() >= 9 && s.chars().all(|c| c.is_ascii_digit()) {
        return DateTime::from_timestamp(s.parse().ok()?, 0);
    }
    for fmt in ["%Y/%m/%d %H:%M", "%Y-%m-%d %H:%M"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(&s, fmt) {
            return local(t);
        }
    }
    for fmt in ["%Y/%m/%d", "%Y-%m-%d"] {
        if let Ok(d) = NaiveDate::parse_from_str(&s, fmt) {
            return day(d);
        }
    }
    if let Some(d) = year_month(&s) {
        return day(d);
    }
    let start = match s.as_str() {
        "today" => today,
        "yesterday" => today.pred_opt()?,
        "this week" => week_start(today),
        "last week" => week_start(today) - Duration::days(7),
        "this month" => today.with_day(1)?,
        "last month" => today.with_day(1)?.checked_sub_months(Months::new(1))?,
        "this year" => NaiveDate::from_ymd_opt(today.year(), 1, 1)?,
        "last year" => NaiveDate::from_ymd_opt(today.year() - 1, 1, 1)?,
        _ => {
            if let Some(d) = weekday(&s, today).or_else(|| month(&s, today)) {
                d
            } else {
                return ago(s.trim_end_matches(" ago"), now);
            }
        }
    };
    day(start)
}

/// `now` less an age: a number and a unit, `3d`, `2 weeks`, `6m`
/// (months), `1y`, `12h`. `None` if it isn't one.
pub(super) fn ago(value: &str, now: DateTime<Local>) -> Option<DateTime<Utc>> {
    let s = value.trim().to_lowercase();
    let split = s.find(|c: char| !c.is_ascii_digit())?;
    let (num, unit) = s.split_at(split);
    // Over 10,000 of anything is before any email; it also keeps the
    // arithmetic below from overflowing.
    let n: u32 = num.parse().ok().filter(|n| *n <= 10_000)?;
    let then = match unit.trim() {
        "h" | "hour" | "hours" => now - Duration::hours(n.into()),
        "d" | "day" | "days" => now - Duration::days(n.into()),
        "w" | "week" | "weeks" => now - Duration::weeks(n.into()),
        "m" | "month" | "months" => now.checked_sub_months(Months::new(n))?,
        "y" | "year" | "years" => now.checked_sub_months(Months::new(n.checked_mul(12)?))?,
        _ => return None,
    };
    Some(then.with_timezone(&Utc))
}

/// A size in bytes: `500000`, `500K`, `5M`, `1G` (also `KB`, `MB`, `GB`).
/// `None` if it isn't one, or is too big to count.
pub(super) fn size(value: &str) -> Option<u64> {
    let s = value.trim().to_lowercase();
    let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let n: u64 = num.parse().ok()?;
    let times: u64 = match unit {
        "" | "b" => 1,
        "k" | "kb" => 1 << 10,
        "m" | "mb" => 1 << 20,
        "g" | "gb" => 1 << 30,
        _ => return None,
    };
    n.checked_mul(times)
}

/// The start of a local day. On the rare day a clock change skips
/// midnight, the first moment that exists.
fn day(d: NaiveDate) -> Option<DateTime<Utc>> {
    local(d.and_hms_opt(0, 0, 0)?).or_else(|| local(d.and_hms_opt(1, 0, 0)?))
}

fn local(t: NaiveDateTime) -> Option<DateTime<Utc>> {
    Local.from_local_datetime(&t).earliest().map(|t| t.with_timezone(&Utc))
}

/// `2026/03`, `2026-03` or `2026`: the month's or year's first day.
fn year_month(s: &str) -> Option<NaiveDate> {
    let mut parts = s.split(['/', '-']);
    let year: i32 = parts.next().filter(|y| y.len() == 4)?.parse().ok()?;
    let month: u32 = match parts.next() {
        None => 1,
        Some(m) if (1..=2).contains(&m.len()) => m.parse().ok()?,
        Some(_) => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, 1)
}

/// Monday of the week `d` is in.
fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday().into())
}

/// `monday` (the latest one, today included), `last monday` (before
/// today), and three-letter forms.
fn weekday(s: &str, today: NaiveDate) -> Option<NaiveDate> {
    let (last, name) = match s.strip_prefix("last ") {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let wd = [
        ("monday", Weekday::Mon), ("tuesday", Weekday::Tue), ("wednesday", Weekday::Wed), ("thursday", Weekday::Thu),
        ("friday", Weekday::Fri), ("saturday", Weekday::Sat), ("sunday", Weekday::Sun),
    ]
    .into_iter()
    .find(|(full, _)| name == *full || (name.len() == 3 && full.starts_with(name)))?
    .1;
    let mut back = (today.weekday().num_days_from_monday() as i64 - wd.num_days_from_monday() as i64).rem_euclid(7);
    if last && back == 0 {
        back = 7;
    }
    Some(today - Duration::days(back))
}

/// `march` (the latest March that has begun) or `march 2025`; three-letter
/// forms too.
fn month(s: &str, today: NaiveDate) -> Option<NaiveDate> {
    const NAMES: [&str; 12] =
        ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let mut words = s.split(' ');
    let name = words.next()?;
    let index = NAMES.iter().position(|full| name == *full || (name.len() == 3 && full.starts_with(name)))?;
    let month = index as u32 + 1;
    let year = match words.next() {
        Some(y) => y.parse().ok().filter(|_| y.len() == 4)?,
        None if month <= today.month() => today.year(),
        None => today.year() - 1,
    };
    if words.next().is_some() {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, 1)
}
