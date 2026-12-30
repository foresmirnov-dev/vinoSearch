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
    Pixels,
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

const AMOUNT: &[Measure] = &[Measure::Size, Measure::LengthOfMedia, Measure::Pixels];
const BULK: &[Measure] = &[Measure::Size, Measure::Pixels];

pub const COMPARISONS: &[Comparison] = &[
    comparison(&["over"], Side::Over, AMOUNT),
    comparison(&["above"], Side::Over, AMOUNT),
    comparison(&["more", "than"], Side::Over, AMOUNT),
    comparison(&["under"], Side::Under, AMOUNT),
    comparison(&["below"], Side::Under, AMOUNT),
    comparison(&["less", "than"], Side::Under, AMOUNT),
    comparison(&["larger", "than"], Side::Over, BULK),
    comparison(&["bigger", "than"], Side::Over, BULK),
    comparison(&["greater", "than"], Side::Over, BULK),
    comparison(&["smaller", "than"], Side::Under, BULK),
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
pub const RESOLUTIONS: Units = &[(&["mp", "megapixel", "megapixels"], 1e6)];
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

pub struct Language {
    pub names: &'static [&'static str],
    pub extensions: &'static [&'static str],
}

const fn language(names: &'static [&'static str], extensions: &'static [&'static str]) -> Language {
    Language { names, extensions }
}

/// A `.h` is both C and C++.
pub const LANGUAGES: &[Language] = &[
    language(&["rust"], &["rs"]),
    language(&["python"], &["py", "pyi"]),
    language(&["javascript", "js"], &["js", "mjs", "cjs", "jsx"]),
    language(&["typescript", "ts"], &["ts", "mts", "cts", "tsx"]),
    language(&["vue"], &["vue"]),
    language(&["svelte"], &["svelte"]),
    language(&["go", "golang"], &["go"]),
    language(&["c"], &["c", "h"]),
    language(
        &["c++", "cpp"],
        &["cc", "cpp", "cxx", "h", "hh", "hpp", "hxx"],
    ),
    language(&["objective-c", "objc"], &["m", "mm", "h"]),
    language(&["c#", "csharp"], &["cs"]),
    language(&["f#", "fsharp"], &["fs"]),
    language(&["java"], &["java"]),
    language(&["kotlin"], &["kt", "kts"]),
    language(&["scala"], &["scala"]),
    language(&["swift"], &["swift"]),
    language(&["dart"], &["dart"]),
    language(&["ruby"], &["rb"]),
    language(&["php"], &["php"]),
    language(&["perl"], &["pl", "pm"]),
    language(&["lua"], &["lua"]),
    language(&["zig"], &["zig"]),
    language(&["nix"], &["nix"]),
    language(&["elixir"], &["ex", "exs"]),
    language(&["erlang"], &["erl"]),
    language(&["haskell"], &["hs"]),
    language(&["ocaml"], &["ml", "mli"]),
    language(&["clojure"], &["clj"]),
    language(&["r"], &["r"]),
    language(&["julia"], &["jl"]),
    language(&["shell"], &["sh", "bash", "zsh", "fish"]),
    language(&["bash"], &["sh", "bash"]),
    language(&["zsh"], &["zsh"]),
    language(&["fish"], &["fish"]),
    language(&["powershell"], &["ps1"]),
    language(&["css"], &["css", "scss", "sass", "less"]),
    language(&["scss", "sass"], &["scss", "sass"]),
    language(&["sql"], &["sql"]),
    language(&["qml"], &["qml"]),
    language(&["gdscript"], &["gd"]),
    language(&["glsl"], &["glsl"]),
    language(&["wgsl"], &["wgsl"]),
    language(&["protobuf"], &["proto"]),
];
pub const WRITTEN: &str = "written";
/// After a language that starts a query: "python function to retry".
pub const PIECES_OF_CODE: &[&str] = &[
    "function",
    "functions",
    "method",
    "methods",
    "class",
    "classes",
    "module",
    "modules",
    "script",
    "scripts",
    "query",
    "queries",
    "program",
    "code",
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

pub const TAKEN: &[&str] = &["taken", "shot"];
pub const TAKEN_WITH: &[&str] = &["with", "on"];
/// Before a camera, which it's no part of.
pub const DETERMINERS: &[&str] = &["a", "an", "my", "the"];
pub const MODIFIED: &[&str] = &["modified", "changed", "edited"];
pub const FROM: &str = "from";
pub const SINCE: &str = "since";
/// Without "modified" before them these are about the content: "revenue in
/// the last 3 months".
pub const MODIFIED_IN: &[&str] = &[FROM, SINCE, IN, "within"];
