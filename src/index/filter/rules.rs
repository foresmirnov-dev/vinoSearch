//! Reading a phrase as conditions: one rule for each thing a filter is about.

use super::conditions::{Condition, Side};
use super::dates::{Period, age, ago, calendar, calendar_range, period};
use super::folders::Folders;
use super::vocabulary::{
    AND, BEFORE, BETWEEN, COMPARISONS, FROM, IN, LANGUAGES, LENGTHS, MODIFIED, MODIFIED_IN,
    Measure, SINCE, SIZES, TO, Units, WRITTEN,
};

/// Words in the longest phrase a rule reads: "modified between
/// march 2019 and june 2021".
pub const LONGEST: usize = 7;
pub const SHORTEST: usize = 2;

/// Words that may be a filter, in lowercase.
pub struct Phrase<'a> {
    pub words: &'a [&'a str],
    /// The query is for audio or video.
    pub of_media: bool,
    pub now: i64,
    pub folders: &'a Folders,
}

/// The conditions a phrase sets, if all of it is one the rule knows.
pub type Rule = fn(&Phrase) -> Option<Vec<Condition>>;

pub const FOR_FILES: &[Rule] = &[size, length, last_changed, dated, modified, folder];

/// Sizes, lengths and ages are what code is about, as in "delete rows older
/// than 30 days" (pinned by
/// `index::filter::tests::what_code_does_is_not_a_filter`).
pub const FOR_CODE: &[Rule] = &[language, dated, modified, folder];
pub const FOR_A_QUESTION_ABOUT_CODE: &[Rule] = &[language];

/// "in python", "written in python"
fn language(p: &Phrase) -> Option<Vec<Condition>> {
    let words = p.words.strip_prefix(&[WRITTEN]).unwrap_or(p.words);
    match words {
        [IN, name] => Some(vec![written_in(name)?]),
        _ => None,
    }
}

pub fn written_in(name: &str) -> Option<Condition> {
    let language = LANGUAGES.iter().find(|l| l.names.contains(&name))?;
    Some(Condition::Language(language.extensions))
}

/// "over 5 mb"
fn size(p: &Phrase) -> Option<Vec<Condition>> {
    let (side, rest) = compared(p.words, Measure::Size)?;
    Some(vec![Condition::Size(side, amount(rest, SIZES)? as i64)])
}

/// "longer than 10 minutes"
fn length(p: &Phrase) -> Option<Vec<Condition>> {
    let of_media = || compared(p.words, Measure::LengthOfMedia).filter(|_| p.of_media);
    let (side, rest) = compared(p.words, Measure::Length).or_else(of_media)?;
    Some(vec![Condition::Length(side, amount(rest, LENGTHS)?)])
}

/// "older than a year"
fn last_changed(p: &Phrase) -> Option<Vec<Condition>> {
    let (side, rest) = compared(p.words, Measure::Age)?;
    let at = ago(p.now, age(rest)?);
    Some(vec![match side {
        Side::Over => Condition::Before(at),
        Side::Under => Condition::Since(at),
    }])
}

/// "from march 2024", "since march", "before 2023", "between march and june
/// 2023", "modified in 2024". "In 2024" alone is about the content, as in
/// "revenue in 2024" (pinned by
/// `index::filter::tests::a_year_or_month_without_its_preposition_is_not_a_filter`).
fn dated(p: &Phrase) -> Option<Vec<Condition>> {
    let (first, rest) = p.words.split_first()?;
    let modified = MODIFIED.contains(first);
    let (preposition, when) = if modified {
        rest.split_first()?
    } else {
        (first, rest)
    };
    let range = |joined_by| {
        let at = when.iter().position(|w| *w == joined_by)?;
        calendar_range(&when[..at], &when[at + 1..], p.now)
    };
    let within =
        |t: std::ops::Range<i64>| vec![Condition::Since(t.start), Condition::Before(t.end)];
    match *preposition {
        FROM => calendar(when, p.now).or_else(|| range(TO)).map(within),
        BETWEEN => range(AND).map(within),
        IN if modified => calendar(when, p.now).map(within),
        SINCE => Some(vec![Condition::Since(calendar(when, p.now)?.start)]),
        BEFORE => Some(vec![Condition::Before(calendar(when, p.now)?.start)]),
        _ => None,
    }
}

/// "from last week", "since yesterday", "modified in the last 3 days"
fn modified(p: &Phrase) -> Option<Vec<Condition>> {
    let (first, rest) = p.words.split_first()?;
    let (preposition, when) = if MODIFIED.contains(first) {
        match rest.split_first() {
            Some((word, when)) if MODIFIED_IN.contains(word) => (*word, when),
            _ => (FROM, rest),
        }
    } else if [FROM, SINCE].contains(first) {
        (*first, rest)
    } else {
        return None;
    };
    let Period { since, before } = period(when, p.now)?;
    let before = before.filter(|_| preposition != SINCE);
    let since = Condition::Since(since);
    Some(
        std::iter::once(since)
            .chain(before.map(Condition::Before))
            .collect(),
    )
}

/// "in Downloads"
fn folder(p: &Phrase) -> Option<Vec<Condition>> {
    let folders = p.folders.named(p.words.strip_prefix(&[IN])?);
    (!folders.is_empty()).then(|| vec![Condition::In(folders)])
}

/// Which way `words` compare a `measure`, and what they compare it to.
fn compared<'a>(words: &'a [&'a str], measure: Measure) -> Option<(Side, &'a [&'a str])> {
    COMPARISONS
        .iter()
        .filter(|c| c.of.contains(&measure))
        .find_map(|c| Some((c.side, words.strip_prefix(c.words)?)))
}

/// "5 mb" or "5mb", in bytes or seconds.
pub fn amount(words: &[&str], units: Units) -> Option<f64> {
    let (number, unit) = match words {
        [number, unit] => (*number, *unit),
        [joined] => joined.split_at(joined.find(char::is_alphabetic)?),
        _ => return None,
    };
    let number_only = number.chars().all(|c| c.is_ascii_digit() || c == '.');
    let number: f64 = number.parse().ok().filter(|_| number_only)?;
    let (_, size) = units.iter().find(|(words, _)| words.contains(&unit))?;
    Some(number * size)
}
