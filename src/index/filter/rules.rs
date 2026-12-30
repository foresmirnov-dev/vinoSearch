//! Reading a phrase as conditions: one rule for each thing a filter is about.

use super::Indexed;
use super::conditions::{Condition, End, Side};
use super::dates::{Period, age, ago, calendar, calendar_range, period};
use super::vocabulary::{
    AND, BEFORE, BETWEEN, COMPARISONS, DETERMINERS, FROM, IN, LANGUAGES, LENGTHS, MODIFIED,
    MODIFIED_IN, Measure, RESOLUTIONS, SINCE, SIZES, TAKEN, TAKEN_WITH, TO, Units, WRITTEN,
};
use crate::index::photos::camera_words;

/// Words in the longest phrase a rule reads: "taken with my pixel 8 in june
/// 2024".
pub const LONGEST: usize = 8;
pub const SHORTEST: usize = 2;

/// Words that may be a filter, in lowercase.
pub struct Phrase<'a> {
    pub words: &'a [&'a str],
    /// The query is for audio or video.
    pub of_media: bool,
    /// The query is for images.
    pub of_images: bool,
    pub now: i64,
    pub indexed: &'a Indexed,
}

/// The conditions a phrase sets, if all of it is one the rule knows.
pub type Rule = fn(&Phrase) -> Option<Vec<Condition>>;

pub const FOR_FILES: &[Rule] = &[
    size,
    resolution,
    length,
    last_changed,
    dated,
    modified,
    taken,
    folder,
];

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

/// "over 12 megapixels"
fn resolution(p: &Phrase) -> Option<Vec<Condition>> {
    let (side, rest) = compared(p.words, Measure::Pixels)?;
    let pixels = amount(rest, RESOLUTIONS)? as i64;
    Some(vec![Condition::Pixels(side, pixels)])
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

/// "taken with my iphone", "taken in june 2024", or both. Only of images:
/// "decisions taken in june" are not photos (pinned by
/// `index::filter::tests::taken_is_only_about_photos`).
fn taken(p: &Phrase) -> Option<Vec<Condition>> {
    let (first, rest) = p.words.split_first()?;
    if !p.of_images || !TAKEN.contains(first) {
        return None;
    }
    let one = |words: &[&str]| camera(words, p).or_else(|| taken_when(words, p));
    one(rest).or_else(|| {
        (1..rest.len()).find_map(|i| {
            let (a, b) = rest.split_at(i);
            Some([one(a)?, one(b)?].concat())
        })
    })
}

/// "with my iphone 15", for a camera that took an indexed photo (pinned by
/// `index::filter::tests::a_camera_no_photo_was_taken_with_is_searched_for`).
fn camera(words: &[&str], p: &Phrase) -> Option<Vec<Condition>> {
    let (with, name) = words.split_first()?;
    let name = match name {
        [first, rest @ ..] if DETERMINERS.contains(first) => rest,
        _ => name,
    };
    let name = camera_words(&name.join(" "));
    let known = TAKEN_WITH.contains(with) && p.indexed.has_camera(&name);
    known.then(|| vec![Condition::Camera(name)])
}

/// What follows "taken" is worded as what follows "modified".
fn taken_when(words: &[&str], p: &Phrase) -> Option<Vec<Condition>> {
    let words = [&MODIFIED[..1], words].concat();
    let p = Phrase {
        words: &words,
        ..*p
    };
    let when = dated(&p).or_else(|| modified(&p))?;
    let when = when.into_iter().map(|c| match c {
        Condition::Modified(end, t) => Condition::Taken(end, t),
        other => other,
    });
    Some(when.collect())
}

/// `conditions` on when a file was modified, not on when a photo was taken.
fn of_modifying(conditions: Vec<Condition>) -> Vec<Condition> {
    let modified = |c| match c {
        Condition::Since(t) => Condition::Modified(End::Since, t),
        Condition::Before(t) => Condition::Modified(End::Before, t),
        other => other,
    };
    conditions.into_iter().map(modified).collect()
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
    let conditions = match *preposition {
        FROM => calendar(when, p.now).or_else(|| range(TO)).map(within),
        BETWEEN => range(AND).map(within),
        IN if modified => calendar(when, p.now).map(within),
        SINCE => Some(vec![Condition::Since(calendar(when, p.now)?.start)]),
        BEFORE => Some(vec![Condition::Before(calendar(when, p.now)?.start)]),
        _ => None,
    }?;
    Some(if modified {
        of_modifying(conditions)
    } else {
        conditions
    })
}

/// "from last week", "since yesterday", "modified in the last 3 days"
fn modified(p: &Phrase) -> Option<Vec<Condition>> {
    let (first, rest) = p.words.split_first()?;
    let modified = MODIFIED.contains(first);
    let (preposition, when) = if modified {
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
    let conditions = std::iter::once(since)
        .chain(before.map(Condition::Before))
        .collect();
    Some(if modified {
        of_modifying(conditions)
    } else {
        conditions
    })
}

/// "in Downloads"
fn folder(p: &Phrase) -> Option<Vec<Condition>> {
    let folders = p.indexed.folders.named(p.words.strip_prefix(&[IN])?);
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
