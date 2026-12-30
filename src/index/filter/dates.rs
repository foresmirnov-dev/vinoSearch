//! Periods such as "last week", "yesterday" and "march 2024", in the user's
//! time zone.

use super::rules::amount;
use super::vocabulary::{AGES, MONTHS};
use crate::extract::photo::WallClock;
use std::ops::Range;

/// From `since`, up to `before`.
pub struct Period {
    pub since: i64,
    pub before: Option<i64>,
}

/// "last week" is the seven days up to now, so on a Monday it still has
/// Friday's files (pinned by
/// `index::filter::tests::last_week_is_the_last_seven_days`).
pub fn period(when: &[&str], now: i64) -> Option<Period> {
    let when = when.strip_prefix(&["the"]).unwrap_or(when);
    let up_to_now = |since| Period {
        since,
        before: None,
    };
    Some(match when {
        ["today"] => up_to_now(day_start(now, 0)),
        ["yesterday"] => Period {
            since: day_start(now, 1),
            before: Some(day_start(now, 0)),
        },
        ["last" | "past", unit @ ("week" | "month" | "year")] => {
            up_to_now(ago(now, amount(&["1", unit], AGES)?))
        }
        ["last" | "past", span @ ..] => up_to_now(ago(now, age(span)?)),
        ["this", "week"] => up_to_now(day_start(now, days_since_monday(now))),
        ["this", "month"] => up_to_now(local_midnight(now, |t| t.tm_mday = 1)),
        ["this", "year"] => up_to_now(local_midnight(now, |t| {
            t.tm_mday = 1;
            t.tm_mon = 0;
        })),
        _ => return None,
    })
}

/// "3 weeks" or "a week" in seconds.
pub fn age(span: &[&str]) -> Option<f64> {
    match span {
        ["a" | "an", unit] => amount(&["1", unit], AGES),
        _ => amount(span, AGES),
    }
}

pub fn ago(now: i64, seconds: f64) -> i64 {
    now.saturating_sub(seconds as i64)
}

fn day_start(now: i64, days_back: i32) -> i64 {
    local_midnight(now, |t| t.tm_mday -= days_back)
}

fn days_since_monday(now: i64) -> i32 {
    (local(now).tm_wday + 6) % 7
}

/// Months counted from January of year 0.
type Month = i32;
const YEAR: Month = 12;
/// Files have no earlier dates, so an earlier year is about the content.
const FIRST_YEAR: i32 = 1970;

/// "march 2024", "march" or "2024", as typed.
struct Named {
    /// 0 for January.
    month: Option<i32>,
    year: Option<i32>,
}

impl Named {
    fn read(when: &[&str], this_month: Month) -> Option<Self> {
        let year = |word: &str| {
            let digits = word.len() == 4 && word.chars().all(|c| c.is_ascii_digit());
            let year = word.parse().ok().filter(|_| digits)?;
            (FIRST_YEAR..=this_month / YEAR)
                .contains(&year)
                .then_some(year)
        };
        Some(match when {
            [word] => match month_named(word) {
                Some(month) => Named {
                    month: Some(month),
                    year: None,
                },
                None => Named {
                    month: None,
                    year: Some(year(word)?),
                },
            },
            [month, of] => Named {
                month: Some(month_named(month).or_else(|| month_shortened(month))?),
                year: Some(year(of)?),
            },
            _ => return None,
        })
    }

    /// None for a month with no year.
    fn months(&self) -> Option<Range<Month>> {
        let january = self.year? * YEAR;
        Some(match self.month {
            Some(month) => january + month..january + month + 1,
            None => january..january + YEAR,
        })
    }
}

fn month_named(word: &str) -> Option<i32> {
    MONTHS.iter().position(|m| m.name == word).map(|m| m as i32)
}

fn month_shortened(word: &str) -> Option<i32> {
    let found = MONTHS.iter().position(|m| m.short.contains(&word));
    found.map(|m| m as i32)
}

pub fn ends_in_month(words: &[&str]) -> bool {
    words.last().is_some_and(|w| month_named(w).is_some())
}

/// The last `month` of a year up to and including `by`.
fn latest(month: i32, by: Month) -> Month {
    by - (by - month).rem_euclid(YEAR)
}

/// The times in "march 2024", "2024", or "march": the latest one to have
/// started. None if it hasn't started.
pub fn calendar(when: &[&str], now: i64) -> Option<Range<i64>> {
    let this_month = month_of(now);
    let named = Named::read(when, this_month)?;
    let months = named.months().or_else(|| {
        let month = latest(named.month?, this_month);
        Some(month..month + 1)
    })?;
    times(months, this_month)
}

/// The times from the start of `first` to the end of `last`. A month with no
/// year goes by the other's year: "between november and january 2023" starts
/// in 2022 (pinned by
/// `index::filter::tests::a_range_takes_a_missing_year_from_its_other_end`).
pub fn calendar_range(first: &[&str], last: &[&str], now: i64) -> Option<Range<i64>> {
    let this_month = month_of(now);
    let first = Named::read(first, this_month)?;
    let last = Named::read(last, this_month)?;
    let start = match (first.months(), last.months()) {
        (Some(months), _) => months.start,
        (None, Some(_)) if last.month.is_none() => return None,
        (None, Some(months)) => latest(first.month?, months.start),
        (None, None) => latest(first.month?, this_month),
    };
    let end = match last.months() {
        Some(months) => months.end,
        None if first.month.is_none() => return None,
        None => start + (last.month? - start).rem_euclid(YEAR) + 1,
    };
    times(start..end, this_month)
}

fn times(months: Range<Month>, this_month: Month) -> Option<Range<i64>> {
    let some_of_it_is_past = months.start <= this_month && months.start < months.end;
    some_of_it_is_past.then(|| month_start(months.start)..month_start(months.end))
}

fn month_of(at: i64) -> Month {
    let t = local(at);
    (t.tm_year + 1900) * YEAR + t.tm_mon
}

fn month_start(month: Month) -> i64 {
    local_midnight(0, |t| {
        t.tm_year = month / YEAR - 1900;
        t.tm_mon = month % YEAR;
        t.tm_mday = 1;
    })
}

/// `at` on this machine's clock, as Unix time.
pub fn unix_time(at: WallClock) -> i64 {
    local_midnight(0, |t| {
        t.tm_year = at.year - 1900;
        t.tm_mon = at.month - 1;
        t.tm_mday = at.day;
        (t.tm_hour, t.tm_min, t.tm_sec) = (at.hour, at.minute, at.second);
    })
}

pub(super) fn local(at: i64) -> libc::tm {
    // SAFETY: tm is plain integers and a pointer, for which zeros are valid;
    // localtime_r writes it through a valid pointer, and leaves zeros on an error.
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&at, &mut t);
        t
    }
}

/// Midnight, local time, of `now`'s day as `change` moves it, and the time of
/// day if it sets one.
fn local_midnight(now: i64, change: impl FnOnce(&mut libc::tm)) -> i64 {
    let mut t = local(now);
    (t.tm_hour, t.tm_min, t.tm_sec) = (0, 0, 0);
    // The day moved to may be on the other side of a clock change.
    t.tm_isdst = -1;
    change(&mut t);
    // SAFETY: mktime reads and normalizes one tm through a valid pointer.
    unsafe { libc::mktime(&mut t) }
}
