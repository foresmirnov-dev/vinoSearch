//! Reading a phrase as conditions: one rule for each thing a filter is about.

use super::conditions::{Condition, Side};
use super::dates::{Period, age, ago, period};
use super::vocabulary::{
    COMPARISONS, FROM, LENGTHS, MODIFIED, MODIFIED_IN, Measure, SINCE, SIZES, Units,
};

/// Words in the longest phrase a rule reads: "modified in the last 3 weeks".
pub const LONGEST: usize = 6;
pub const SHORTEST: usize = 2;

/// Words that may be a filter, in lowercase.
pub struct Phrase<'a> {
    pub words: &'a [&'a str],
    /// The query is for audio or video.
    pub of_media: bool,
    pub now: i64,
}

/// The conditions a phrase sets, if all of it is one the rule knows.
type Rule = fn(&Phrase) -> Option<Vec<Condition>>;

const RULES: &[Rule] = &[size, length, last_changed, modified];

pub fn conditions(phrase: &Phrase) -> Option<Vec<Condition>> {
    RULES.iter().find_map(|rule| rule(phrase))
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
