//! Periods such as "last week" and "yesterday", in the user's time zone.

use super::rules::amount;
use super::vocabulary::AGES;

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

fn local(at: i64) -> libc::tm {
    // SAFETY: tm is plain integers and a pointer, for which zeros are valid;
    // localtime_r writes it through a valid pointer, and leaves zeros on an error.
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&at, &mut t);
        t
    }
}

/// Midnight, local time, of `now`'s day as `change` moves it.
fn local_midnight(now: i64, change: impl FnOnce(&mut libc::tm)) -> i64 {
    let mut t = local(now);
    (t.tm_hour, t.tm_min, t.tm_sec) = (0, 0, 0);
    // The day moved to may be on the other side of a clock change.
    t.tm_isdst = -1;
    change(&mut t);
    // SAFETY: mktime reads and normalizes one tm through a valid pointer.
    unsafe { libc::mktime(&mut t) }
}
