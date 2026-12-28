//! The words filters are typed in.

use super::conditions::{FileType, Side};

pub struct TypeWords {
    pub file_type: FileType,
    /// Alone, as in "photos of a boat".
    pub plurals: &'static [&'static str],
    /// Before "files", as in "pdf files".
    pub before_files: &'static [&'static str],
}

pub const TYPES: &[TypeWords] = &[
    TypeWords {
        file_type: FileType::Pdf,
        plurals: &["pdfs"],
        before_files: &["pdf"],
    },
    TypeWords {
        file_type: FileType::Image,
        plurals: &["photos", "pictures", "images"],
        before_files: &["image"],
    },
    TypeWords {
        file_type: FileType::Video,
        plurals: &["videos"],
        before_files: &["video"],
    },
    TypeWords {
        file_type: FileType::Audio,
        plurals: &[],
        before_files: &["audio"],
    },
    TypeWords {
        file_type: FileType::Spreadsheet,
        plurals: &["spreadsheets"],
        before_files: &[],
    },
    TypeWords {
        file_type: FileType::Presentation,
        plurals: &["presentations"],
        before_files: &[],
    },
    TypeWords {
        file_type: FileType::Document,
        plurals: &["documents"],
        before_files: &[],
    },
];
pub const ANY_TYPE: &str = "files";
pub const SCREENSHOT: &[&str] = &["screenshots", "screenshot"];

/// Between a type and what to search for, which they're no part of.
pub const ABOUT: &[&str] = &["of", "about"];
pub const EXCLUDING: &[&str] = &[NOT, "except", "excluding"];
pub const NOT: &str = "not";
pub const JOINING_EXCLUSION: &[&str] = &["but", "and"];
pub const AND: &str = "and";
pub const LISTING: &[&str] = &[AND, OR];

/// A question is about what files say (pinned by
/// `index::filter::tests::wording_that_is_not_about_the_file_is_left_alone`).
pub const QUESTIONS: &[&str] = &[
    "how", "what", "why", "when", "where", "who", "which", "can", "could", "do", "does", "did",
    "is", "are", "was", "were", "should", "will",
];
/// Before a size, date or length these change what it means, and only types
/// and names can be excluded (pinned by
/// `index::filter::tests::a_negated_condition_is_not_applied_backwards`).
pub const REVERSING: &[&str] = &[
    "not",
    "no",
    "or",
    "except",
    "excluding",
    "without",
    "never",
    "isn't",
];

/// What the amount after a comparison can be of.
#[derive(Clone, Copy, PartialEq)]
pub enum Measure {
    Size,
    Length,
    /// Only for audio and video: "recipes under 30 minutes" is about cooking.
    LengthOfMedia,
    Age,
}

pub struct Comparison {
    pub words: &'static [&'static str],
    pub side: Side,
    pub of: &'static [Measure],
}

const fn comparison(
    words: &'static [&'static str],
    side: Side,
    of: &'static [Measure],
) -> Comparison {
    Comparison { words, side, of }
}

const SIZE_OR_LENGTH: &[Measure] = &[Measure::Size, Measure::LengthOfMedia];

pub const COMPARISONS: &[Comparison] = &[
    comparison(&["over"], Side::Over, SIZE_OR_LENGTH),
    comparison(&["above"], Side::Over, SIZE_OR_LENGTH),
    comparison(&["more", "than"], Side::Over, SIZE_OR_LENGTH),
    comparison(&["under"], Side::Under, SIZE_OR_LENGTH),
    comparison(&["below"], Side::Under, SIZE_OR_LENGTH),
    comparison(&["less", "than"], Side::Under, SIZE_OR_LENGTH),
    comparison(&["larger", "than"], Side::Over, &[Measure::Size]),
    comparison(&["bigger", "than"], Side::Over, &[Measure::Size]),
    comparison(&["greater", "than"], Side::Over, &[Measure::Size]),
    comparison(&["smaller", "than"], Side::Under, &[Measure::Size]),
    comparison(&["longer", "than"], Side::Over, &[Measure::Length]),
    comparison(&["shorter", "than"], Side::Under, &[Measure::Length]),
    comparison(&["older", "than"], Side::Over, &[Measure::Age]),
    comparison(&["newer", "than"], Side::Under, &[Measure::Age]),
];

/// Words for a unit, and how many bytes or seconds it is.
pub type Units = &'static [(&'static [&'static str], f64)];

/// A MB is a million bytes, as GNOME Files counts it.
pub const SIZES: Units = &[
    (&["kb", "kilobyte", "kilobytes"], 1e3),
    (&["mb", "megabyte", "megabytes"], 1e6),
    (&["gb", "gigabyte", "gigabytes"], 1e9),
];
pub const LENGTHS: Units = &[
    (&["second", "seconds", "sec", "secs"], 1.0),
    (&["minute", "minutes", "min", "mins"], 60.0),
    (&["hour", "hours", "hr", "hrs"], 3600.0),
];
const DAY: f64 = 24.0 * 3600.0;
pub const AGES: Units = &[
    (&["day", "days"], DAY),
    (&["week", "weeks"], 7.0 * DAY),
    (&["month", "months"], 30.0 * DAY),
    (&["year", "years"], 365.0 * DAY),
];

pub struct MonthWords {
    pub name: &'static str,
    /// Counted only with a year: "letters from jan" may be from a person.
    pub short: &'static [&'static str],
}

const fn month(name: &'static str, short: &'static [&'static str]) -> MonthWords {
    MonthWords { name, short }
}

pub const MONTHS: &[MonthWords] = &[
    month("january", &["jan"]),
    month("february", &["feb"]),
    month("march", &["mar"]),
    month("april", &["apr"]),
    month("may", &[]),
    month("june", &["jun"]),
    month("july", &["jul"]),
    month("august", &["aug"]),
    month("september", &["sep", "sept"]),
    month("october", &["oct"]),
    month("november", &["nov"]),
    month("december", &["dec"]),
];
pub const BEFORE: &str = "before";
pub const BETWEEN: &str = "between";
pub const IN: &str = "in";
pub const TO: &str = "to";
pub const OR: &str = "or";

pub const MODIFIED: &[&str] = &["modified", "changed", "edited"];
pub const FROM: &str = "from";
pub const SINCE: &str = "since";
/// Without "modified" before them these are about the content: "revenue in
/// the last 3 months".
pub const MODIFIED_IN: &[&str] = &[FROM, SINCE, IN, "within"];
