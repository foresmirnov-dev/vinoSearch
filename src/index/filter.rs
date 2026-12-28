//! Filters typed in a query: "pdfs about the lease over 5 mb" searches PDFs
//! over 5 MB for "the lease". Only wording that is clearly about the file
//! counts, in English; a query with none is searched exactly as typed.

use super::{Kind, openable_kind, scope};
use std::path::Path;

const KB: f64 = 1e3;
const MB: f64 = 1e6;
const GB: f64 = 1e9;
const MINUTE: f64 = 60.0;
const HOUR: f64 = 60.0 * MINUTE;
const DAY: f64 = 24.0 * HOUR;
const WEEK: f64 = 7.0 * DAY;
const MONTH: f64 = 30.0 * DAY;
const YEAR: f64 = 365.0 * DAY;

/// Words in the longest condition: "modified in the last 3 weeks".
const LONGEST_CONDITION: usize = 6;
const SHORTEST_CONDITION: usize = 2;

/// A question is about what files say (pinned by
/// `tests::wording_that_is_not_about_the_file_is_left_alone`).
const QUESTION_WORDS: &[&str] = &[
    "how", "what", "why", "when", "where", "who", "which", "can", "could", "do", "does", "did",
    "is", "are", "was", "were", "should", "will",
];
/// Before a size, date or length these change what it means, and only types
/// and names can be excluded (pinned by `tests::a_negated_condition_is_not_applied_backwards`).
const REVERSING_WORDS: &[&str] = &[
    "not",
    "no",
    "or",
    "except",
    "excluding",
    "without",
    "never",
    "isn't",
];

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "mov", "avi", "mpg", "mpeg", "wmv",
];
const SPREADSHEET_EXTENSIONS: &[&str] = &[
    "xlsx", "xlsm", "xlsb", "xltx", "xltm", "xls", "ods", "ots", "csv", "tsv",
];
const PRESENTATION_EXTENSIONS: &[&str] = &[
    "pptx", "pptm", "potx", "ppsx", "ppsm", "odp", "otp", "fodp", "ppt", "pot", "pps",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    Pdf,
    Image,
    Video,
    Audio,
    Spreadsheet,
    Presentation,
    /// Text or a document of any format.
    Document,
}

impl FileType {
    fn plural(word: &str) -> Option<Self> {
        Some(match word {
            "pdfs" => Self::Pdf,
            "photos" | "pictures" | "images" => Self::Image,
            "videos" => Self::Video,
            "spreadsheets" => Self::Spreadsheet,
            "presentations" => Self::Presentation,
            "documents" => Self::Document,
            _ => return None,
        })
    }

    /// As in "pdf files".
    fn before_files(word: &str) -> Option<Self> {
        Some(match word {
            "pdf" => Self::Pdf,
            "image" => Self::Image,
            "video" => Self::Video,
            "audio" => Self::Audio,
            _ => return None,
        })
    }

    fn has_length(self) -> bool {
        matches!(self, Self::Video | Self::Audio)
    }

    pub(super) fn holds(self, path: &Path) -> bool {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let ext = ext.as_str();
        let kind = listed_kind(path);
        match self {
            Self::Pdf => ext == "pdf",
            Self::Image => kind == Kind::Image,
            Self::Video => VIDEO_EXTENSIONS.contains(&ext),
            Self::Audio => kind == Kind::Media && !VIDEO_EXTENSIONS.contains(&ext),
            Self::Spreadsheet => SPREADSHEET_EXTENSIONS.contains(&ext),
            Self::Presentation => PRESENTATION_EXTENSIONS.contains(&ext),
            Self::Document => matches!(kind, Kind::Text | Kind::Document),
        }
    }
}

/// Files left out: "images not screenshots", "pdfs except invoices".
#[derive(Debug, Clone, PartialEq)]
pub enum Exclusion {
    Type(FileType),
    Screenshots,
    /// Files with this word in their name, singular or plural. What they say
    /// isn't looked at.
    Named(String),
}

impl Exclusion {
    fn of(word: &str) -> Self {
        if let Some(t) = FileType::plural(word) {
            return Self::Type(t);
        }
        match word {
            "screenshots" | "screenshot" => Self::Screenshots,
            _ => Self::Named(word.to_owned()),
        }
    }

    fn holds(&self, path: &Path) -> bool {
        match self {
            Self::Type(t) => t.holds(path),
            Self::Screenshots => is_screenshot(path),
            Self::Named(word) => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                words_in(&name).iter().any(|w| same_noun(w, word))
            }
        }
    }
}

/// Going by its name or a folder's, as screenshot tools write them:
/// `Screenshot_20261227.png`, `Screenshot From 2026-12-27.png`, `Pictures/Screenshots/`.
fn is_screenshot(path: &Path) -> bool {
    path.iter().any(|part| {
        let letters: String = part
            .to_string_lossy()
            .chars()
            .filter(|c| c.is_alphabetic())
            .collect();
        letters.to_lowercase().contains("screenshot")
    })
}

/// The words of a file name, lowercase: `TaxInvoice_2026-march` is tax, invoice, march.
fn words_in(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_lowercase = false;
    for c in name.chars() {
        let starts_word = !c.is_alphabetic() || c.is_uppercase() && after_lowercase;
        if starts_word {
            words.push(String::new());
        }
        if c.is_alphabetic() {
            words.last_mut().unwrap().extend(c.to_lowercase());
        }
        after_lowercase = c.is_lowercase();
    }
    words.retain(|w| !w.is_empty());
    words
}

fn same_noun(a: &str, b: &str) -> bool {
    let b = singulars(b);
    singulars(a).iter().any(|form| b.contains(form))
}

/// `word`, and what it may be the plural of.
fn singulars(word: &str) -> Vec<String> {
    const SHORTEST: usize = 3;
    let mut forms = vec![word.to_owned()];
    let stems = [
        word.strip_suffix('s').map(str::to_owned),
        word.strip_suffix("es").map(str::to_owned),
        word.strip_suffix("ies").map(|stem| format!("{stem}y")),
    ];
    forms.extend(
        stems
            .into_iter()
            .flatten()
            .filter(|s| s.chars().count() >= SHORTEST),
    );
    forms
}

/// The kind an indexed file is listed as, by its name. Image extensions are a
/// setting, so an image is whatever is no other kind.
pub(super) fn listed_kind(path: &Path) -> Kind {
    openable_kind(path).unwrap_or(Kind::Image)
}

/// What a file must be. Bounds are exclusive, except `since`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub file_type: Option<FileType>,
    pub over_bytes: Option<i64>,
    pub under_bytes: Option<i64>,
    /// Modified, in Unix seconds.
    pub since: Option<i64>,
    pub before: Option<i64>,
    pub longer_than: Option<f64>,
    pub shorter_than: Option<f64>,
    pub except: Vec<Exclusion>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether a file so named is of the type wanted and not left out.
    pub(super) fn takes(&self, path: &Path) -> bool {
        self.file_type.is_none_or(|t| t.holds(path)) && !self.except.iter().any(|e| e.holds(path))
    }

    fn add(&mut self, condition: Condition) {
        match condition {
            Condition::Size(Side::Over, n) => raise(&mut self.over_bytes, n as i64),
            Condition::Size(Side::Under, n) => lower(&mut self.under_bytes, n as i64),
            Condition::Length(Side::Over, s) => raise(&mut self.longer_than, s),
            Condition::Length(Side::Under, s) => lower(&mut self.shorter_than, s),
            Condition::Modified { since, before } => {
                if let Some(t) = since {
                    raise(&mut self.since, t);
                }
                if let Some(t) = before {
                    lower(&mut self.before, t);
                }
            }
        }
    }
}

fn raise<T: PartialOrd + Copy>(bound: &mut Option<T>, to: T) {
    if bound.is_none_or(|b| to > b) {
        *bound = Some(to);
    }
}

fn lower<T: PartialOrd + Copy>(bound: &mut Option<T>, to: T) {
    if bound.is_none_or(|b| to < b) {
        *bound = Some(to);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    Over,
    Under,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Condition {
    Size(Side, f64),
    Length(Side, f64),
    Modified {
        since: Option<i64>,
        before: Option<i64>,
    },
}

/// A query as it is searched.
#[derive(Debug)]
pub struct Query {
    /// What to embed and look up, less `code:` and any filters.
    pub text: String,
    pub kinds: &'static [Kind],
    pub filter: Filter,
    /// The words taken as filters, as typed.
    pub taken: Vec<String>,
}

impl Query {
    pub fn parse(query: &str) -> Self {
        Self::parse_at(query, super::opened::now())
    }

    fn parse_at(query: &str, now: i64) -> Self {
        let (text, kinds) = scope(query);
        if kinds != [Kind::Code]
            && let Some((text, filter, taken)) = filtered(text, now)
        {
            return Query {
                text,
                kinds,
                filter,
                taken,
            };
        }
        Query {
            text: text.to_owned(),
            kinds,
            filter: Filter::default(),
            taken: Vec::new(),
        }
    }

    /// Filters and nothing to search for: the files that match, newest first.
    pub fn lists_files(&self) -> bool {
        self.text.is_empty() && !self.filter.is_empty()
    }

    /// Whether there is enough typed to search. A launcher's minimum is about
    /// the words to embed, which a list has none of.
    pub fn has_chars(&self, min: usize) -> bool {
        self.lists_files() || self.text.trim().chars().count() >= min
    }
}

struct Lead {
    /// None for "files", which are of any type.
    file_type: Option<FileType>,
    words: usize,
}

/// `text`'s first words as a file type.
fn lead(words: &[String]) -> Option<Lead> {
    let first = words.first()?;
    if words.get(1).is_some_and(|w| w == "files")
        && let Some(t) = FileType::before_files(first)
    {
        return Some(Lead {
            file_type: Some(t),
            words: 2,
        });
    }
    if first == "files" {
        return Some(Lead {
            file_type: None,
            words: 1,
        });
    }
    FileType::plural(first).map(|t| Lead {
        file_type: Some(t),
        words: 1,
    })
}

/// `text` less its filters, the filters, and the words they were; None when it has none.
fn filtered(text: &str, now: i64) -> Option<(String, Filter, Vec<String>)> {
    let typed: Vec<&str> = text.split_whitespace().collect();
    let words: Vec<String> = typed.iter().map(|w| plain(w)).collect();
    if QUESTION_WORDS.contains(&words.first()?.as_str()) {
        return None;
    }
    let lead = lead(&words);
    let file_type = lead.as_ref().and_then(|l| l.file_type);
    let timed = file_type.is_some_and(FileType::has_length);
    let mut start = lead.as_ref().map_or(0, |l| l.words);
    let mut end = words.len();
    let mut filter = Filter::default();
    let mut taken = Vec::new();

    if lead.is_some() {
        while let Some((from, to, c)) = first_condition(&words, start, end, timed, now) {
            filter.add(c);
            taken.push(typed[from..to].join(" "));
            start = to;
        }
    }
    let after_first = taken.len();
    loop {
        let from = if let Some((from, to, c)) = last_condition(&words, start, end, timed, now)
            && !in_quotes(&typed[..from])
        {
            filter.add(c);
            taken.insert(after_first, typed[from..to].join(" "));
            from
        } else if lead.is_some()
            && filter.except.is_empty()
            && let Some((from, except)) = last_exclusion(&typed, &words, start, end)
            && !in_quotes(&typed[..from])
        {
            filter.except = except;
            taken.insert(after_first, typed[from..end].join(" "));
            from
        } else {
            break;
        };
        end = from;
    }

    let about = words[start..end]
        .first()
        .is_some_and(|w| w == "of" || w == "about");
    if let (Some(lead), Some(_)) = (&lead, file_type)
        && (!taken.is_empty() || about && end - start > 1 || start == end)
    {
        filter.file_type = file_type;
        taken.insert(0, typed[..lead.words].join(" "));
    }
    if filter.is_empty() {
        return None;
    }
    if lead.is_some() && about {
        start += 1;
    }
    Some((typed[start..end].join(" "), filter, taken))
}

fn plain(word: &str) -> String {
    word.trim_end_matches([',', '.', '?', '!']).to_lowercase()
}

fn in_quotes(before: &[&str]) -> bool {
    before.iter().map(|w| w.matches('"').count()).sum::<usize>() % 2 == 1
}

/// The condition `words[start..end]` opens with, an "and" before it included.
fn first_condition(
    words: &[String],
    start: usize,
    end: usize,
    timed: bool,
    now: i64,
) -> Option<(usize, usize, Condition)> {
    let from = start + usize::from(words[start..end].first().is_some_and(|w| w == "and"));
    (SHORTEST_CONDITION..=LONGEST_CONDITION)
        .rev()
        .filter(|n| from + n <= end)
        .find_map(|n| {
            Some((
                from,
                from + n,
                condition(&words[from..from + n], timed, now)?,
            ))
        })
}

/// The condition `words[start..end]` closes with, an "and" after it left out.
fn last_condition(
    words: &[String],
    start: usize,
    end: usize,
    timed: bool,
    now: i64,
) -> Option<(usize, usize, Condition)> {
    let joined = end < words.len() && words[start..end].last().is_some_and(|w| w == "and");
    let to = end - usize::from(joined);
    (SHORTEST_CONDITION..=LONGEST_CONDITION)
        .rev()
        .filter(|n| start + n <= to)
        .find_map(|n| Some((to - n, to, condition(&words[to - n..to], timed, now)?)))
        .filter(|(from, ..)| {
            !words[start..*from]
                .last()
                .is_some_and(|w| REVERSING_WORDS.contains(&w.as_str()))
        })
}

/// What `words[start..end]` closes by leaving out, and where that starts.
/// Only single words, as "a", "a and b" or "a, b": more can be about anything.
fn last_exclusion(
    typed: &[&str],
    words: &[String],
    start: usize,
    end: usize,
) -> Option<(usize, Vec<Exclusion>)> {
    let is_word = |w: &str, any: &[&str]| any.contains(&w);
    let negation = (start..end)
        .rev()
        .find(|&i| is_word(&words[i], &["not", "except", "excluding"]))?;
    let mut except = Vec::new();
    let mut expected = true;
    for i in negation + 1..end {
        let word = words[i].as_str();
        if is_word(word, &["and", "or"]) {
            if expected && !typed[i - 1].ends_with(',') {
                return None;
            }
            expected = true;
            continue;
        }
        if !expected || !can_be_excluded(word, &words[negation]) {
            return None;
        }
        except.push(Exclusion::of(word));
        expected = typed[i].ends_with(',');
    }
    if except.is_empty() || expected {
        return None;
    }
    let joined = negation > start && is_word(&words[negation - 1], &["but", "and"]);
    Some((negation - usize::from(joined), except))
}

/// "Not" needs a plural after it: "images not loading" is a problem to look
/// up (pinned by `tests::not_before_anything_but_a_plural_excludes_nothing`).
fn can_be_excluded(word: &str, negation: &str) -> bool {
    let a_word = word.chars().count() > 2 && word.chars().all(char::is_alphabetic);
    a_word && (negation != "not" || word.ends_with('s'))
}

fn condition(words: &[String], timed: bool, now: i64) -> Option<Condition> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["over" | "above", amount @ ..] => measured(Side::Over, amount, timed),
        ["under" | "below", amount @ ..] => measured(Side::Under, amount, timed),
        ["more", "than", amount @ ..] => measured(Side::Over, amount, timed),
        ["less", "than", amount @ ..] => measured(Side::Under, amount, timed),
        ["larger" | "bigger" | "greater", "than", amount @ ..] => {
            measured(Side::Over, amount, false)
        }
        ["smaller", "than", amount @ ..] => measured(Side::Under, amount, false),
        ["longer", "than", amount @ ..] => Some(Condition::Length(Side::Over, length(amount)?)),
        ["shorter", "than", amount @ ..] => Some(Condition::Length(Side::Under, length(amount)?)),
        ["older", "than", age @ ..] => Some(Condition::Modified {
            since: None,
            before: Some(ago(now, span(age)?)),
        }),
        ["newer", "than", age @ ..] => Some(Condition::Modified {
            since: Some(ago(now, span(age)?)),
            before: None,
        }),
        [
            "modified" | "changed" | "edited",
            "from" | "since" | "in" | "within",
            when @ ..,
        ] => period(when, now),
        ["modified" | "changed" | "edited", when @ ..] => period(when, now),
        ["from", when @ ..] => period(when, now),
        ["since", when @ ..] => period(when, now).map(|c| match c {
            Condition::Modified { since, .. } => Condition::Modified {
                since,
                before: None,
            },
            other => other,
        }),
        _ => None,
    }
}

/// A size, or a length when the query is for audio or video: "recipes under
/// 30 minutes" is about cooking.
fn measured(side: Side, amount: &[&str], timed: bool) -> Option<Condition> {
    match size(amount) {
        Some(bytes) => Some(Condition::Size(side, bytes)),
        None if timed => Some(Condition::Length(side, length(amount)?)),
        None => None,
    }
}

/// "5 mb" or "5mb" as its number and unit.
fn amount<'a>(words: &[&'a str]) -> Option<(f64, &'a str)> {
    let (number, unit) = match words {
        [number, unit] => (*number, *unit),
        [joined] => joined.split_at(joined.find(char::is_alphabetic)?),
        _ => return None,
    };
    let number_only = number.chars().all(|c| c.is_ascii_digit() || c == '.');
    let number = number.parse().ok().filter(|_| number_only)?;
    Some((number, unit))
}

/// Bytes, a MB being a million of them as GNOME Files counts it.
fn size(words: &[&str]) -> Option<f64> {
    let (n, unit) = amount(words)?;
    let unit = match unit {
        "kb" | "kilobyte" | "kilobytes" => KB,
        "mb" | "megabyte" | "megabytes" => MB,
        "gb" | "gigabyte" | "gigabytes" => GB,
        _ => return None,
    };
    Some(n * unit)
}

fn length(words: &[&str]) -> Option<f64> {
    let (n, unit) = amount(words)?;
    let unit = match unit {
        "second" | "seconds" | "sec" | "secs" => 1.0,
        "minute" | "minutes" | "min" | "mins" => MINUTE,
        "hour" | "hours" | "hr" | "hrs" => HOUR,
        _ => return None,
    };
    Some(n * unit)
}

fn span(words: &[&str]) -> Option<f64> {
    let (n, unit) = match words {
        ["a" | "an", unit] => (1.0, *unit),
        _ => amount(words)?,
    };
    Some(n * days_unit(unit)?)
}

fn days_unit(unit: &str) -> Option<f64> {
    Some(match unit {
        "day" | "days" => DAY,
        "week" | "weeks" => WEEK,
        "month" | "months" => MONTH,
        "year" | "years" => YEAR,
        _ => return None,
    })
}

fn ago(now: i64, seconds: f64) -> i64 {
    now.saturating_sub(seconds as i64)
}

/// "last week" is the seven days up to now, so on a Monday it still has
/// Friday's files (pinned by `tests::last_week_is_the_last_seven_days`).
fn period(when: &[&str], now: i64) -> Option<Condition> {
    let when = match when {
        ["the", rest @ ..] => rest,
        all => all,
    };
    let (since, before) = match when {
        ["today"] => (day_start(now, 0), None),
        ["yesterday"] => (day_start(now, 1), Some(day_start(now, 0))),
        ["last" | "past", unit @ ("week" | "month" | "year")] => (ago(now, days_unit(unit)?), None),
        ["last" | "past", count @ ..] => (ago(now, span(count)?), None),
        ["this", "week"] => (day_start(now, days_since_monday(now)), None),
        ["this", "month"] => (local_midnight(now, |t| t.tm_mday = 1), None),
        ["this", "year"] => {
            let january_first = |t: &mut libc::tm| {
                t.tm_mday = 1;
                t.tm_mon = 0;
            };
            (local_midnight(now, january_first), None)
        }
        _ => return None,
    };
    Some(Condition::Modified {
        since: Some(since),
        before,
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-27 12:00 UTC.
    const NOW: i64 = 1_798_372_800;
    const DAY_SECONDS: i64 = DAY as i64;

    fn parse(q: &str) -> Query {
        Query::parse_at(q, NOW)
    }

    fn pdf() -> Filter {
        of(FileType::Pdf)
    }

    fn of(t: FileType) -> Filter {
        Filter {
            file_type: Some(t),
            ..Filter::default()
        }
    }

    fn check(q: &str, text: &str, filter: Filter) {
        let got = parse(q);
        assert_eq!((got.text.as_str(), &got.filter), (text, &filter), "{q}");
    }

    #[test]
    fn a_query_of_filters_has_nothing_left_to_search_for() {
        let last_week = NOW - 7 * DAY_SECONDS;
        check(
            "pdfs from last week over 5 mb",
            "",
            Filter {
                since: Some(last_week),
                over_bytes: Some(5_000_000),
                ..pdf()
            },
        );
        check(
            "videos longer than 10 minutes",
            "",
            Filter {
                longer_than: Some(600.0),
                ..of(FileType::Video)
            },
        );
        for q in ["above 5mb", "files over 5 MB", "larger than 5 megabytes"] {
            let over = Filter {
                over_bytes: Some(5_000_000),
                ..Filter::default()
            };
            check(q, "", over);
        }
        assert!(parse("pdfs").lists_files());
        assert!(!parse("invoices from last week").lists_files());
    }

    #[test]
    fn the_rest_of_the_query_is_what_is_searched_for() {
        let over = Filter {
            over_bytes: Some(5_000_000),
            ..pdf()
        };
        check("pdfs about the lease over 5 mb", "the lease", over.clone());
        check("PDFs over 5 mb about the Lease", "the Lease", over.clone());
        check("pdf files lease over 5mb", "lease", over);
        check("photos of a boat", "a boat", of(FileType::Image));
        check(
            "invoices from last week",
            "invoices",
            Filter {
                since: Some(NOW - 7 * DAY_SECONDS),
                ..Filter::default()
            },
        );
    }

    #[test]
    fn wording_that_is_not_about_the_file_is_left_alone() {
        for q in [
            "how to compress a pdf",
            "how to upload files over 5 mb",
            "notes from last week's meeting",
            "photos from 2019",
            "recipes under 30 minutes",
            "what changed yesterday",
            "meeting yesterday",
            "revenue in the last 3 months",
            "sunset over the sea",
            "files about tax",
            "files",
            "photos of",
            "over 5",
            "over -5 mb",
            "over inf mb",
        ] {
            check(q, q, Filter::default());
            assert!(parse(q).taken.is_empty(), "{q}");
        }
    }

    #[test]
    fn a_negated_condition_is_not_applied_backwards() {
        for q in [
            "images not from last week",
            "pdfs not over 5 mb",
            "invoices no larger than 5 mb",
        ] {
            check(q, q, Filter::default());
        }
    }

    fn excepting(t: Option<FileType>, except: &[Exclusion]) -> Filter {
        Filter {
            file_type: t,
            except: except.to_vec(),
            ..Filter::default()
        }
    }

    fn named(word: &str) -> Exclusion {
        Exclusion::Named(word.to_owned())
    }

    #[test]
    fn a_type_or_a_name_can_be_left_out() {
        let images = Some(FileType::Image);
        let pdfs = Some(FileType::Pdf);
        let no_screenshots = excepting(images, &[Exclusion::Screenshots]);
        check("images not screenshots", "", no_screenshots.clone());
        check(
            "photos of a boat but not screenshots",
            "a boat",
            no_screenshots,
        );
        check(
            "pdfs except invoices",
            "",
            excepting(pdfs, &[named("invoices")]),
        );
        let two = excepting(pdfs, &[named("invoices"), named("receipts")]);
        for q in [
            "pdfs except invoices and receipts",
            "pdfs excluding invoices, receipts",
            "pdfs not invoices, or receipts",
        ] {
            check(q, "", two.clone());
        }
        let not_videos = excepting(None, &[Exclusion::Type(FileType::Video)]);
        check("files except videos", "", not_videos);
    }

    #[test]
    fn an_exclusion_goes_before_or_after_other_filters() {
        for q in [
            "pdfs about tax over 5 mb except invoices",
            "pdfs about tax except invoices over 5 mb",
            "pdfs over 5 mb about tax except invoices",
        ] {
            let wanted = Filter {
                over_bytes: Some(5_000_000),
                ..excepting(Some(FileType::Pdf), &[named("invoices")])
            };
            check(q, "tax", wanted);
        }
    }

    #[test]
    fn not_before_anything_but_a_plural_excludes_nothing() {
        for q in ["images not loading", "videos not playing", "pdfs not found"] {
            check(q, q, Filter::default());
        }
    }

    #[test]
    fn wording_that_names_no_single_word_excludes_nothing() {
        for q in [
            "pdfs except bank statements",
            "pdfs except",
            "pdfs except invoices and",
            "pdfs except and invoices",
            "pdfs \"except invoices\"",
            "notes not invoices",
            "everything except invoices",
        ] {
            check(q, q, Filter::default());
        }
    }

    #[test]
    fn a_name_is_matched_by_whole_words_singular_or_plural() {
        for name in [
            "invoice-12.pdf",
            "Invoices.pdf",
            "TaxInvoice_2026.pdf",
            "march invoice.pdf",
        ] {
            assert!(named("invoices").holds(Path::new(name)), "{name}");
        }
        assert!(!named("invoices").holds(Path::new("/invoices/lease.pdf")));
        assert!(!named("cats").holds(Path::new("/concatenate.pdf")));
        assert!(named("taxes").holds(Path::new("/tax 2025.pdf")));
        assert!(named("copies").holds(Path::new("/lease copy.pdf")));
    }

    #[test]
    fn a_screenshot_goes_by_its_name_or_folder() {
        for path in [
            "/p/Screenshot_20261227_101500.png",
            "/p/Screenshot From 2026-12-27 10-15-00.png",
            "/p/Screen Shot 2026-12-27.png",
            "/p/Screenshots/a.png",
        ] {
            assert!(Exclusion::Screenshots.holds(Path::new(path)), "{path}");
        }
        assert!(!Exclusion::Screenshots.holds(Path::new("/p/screen.png")));
    }

    #[test]
    fn quoted_text_is_never_a_filter() {
        for q in [
            "\"over 5 mb\"",
            "\"lease over 5 mb",
            "\"pdfs over 5 mb\"",
            "pdfs \"over 5 mb\"",
        ] {
            check(q, q, Filter::default());
        }
    }

    #[test]
    fn a_filter_after_a_quoted_part_still_counts() {
        let got = parse("\"the lease\" over 5 mb");
        assert_eq!(got.text, "\"the lease\"");
        assert_eq!(got.filter.over_bytes, Some(5_000_000));
    }

    #[test]
    fn code_queries_are_not_parsed() {
        let got = parse("code: files over 5 mb");
        assert_eq!(got.text, "files over 5 mb");
        assert_eq!(got.kinds, [Kind::Code]);
        assert!(got.filter.is_empty());
    }

    #[test]
    fn two_bounds_make_a_range() {
        check(
            "pdfs over 1.5 mb and under 2 gb",
            "",
            Filter {
                over_bytes: Some(1_500_000),
                under_bytes: Some(2_000_000_000),
                ..pdf()
            },
        );
        check(
            "lease over 1 mb and under 3 mb",
            "lease",
            Filter {
                over_bytes: Some(1_000_000),
                under_bytes: Some(3_000_000),
                ..Filter::default()
            },
        );
    }

    #[test]
    fn over_ten_minutes_is_a_length_only_for_audio_and_video() {
        let long = Filter {
            longer_than: Some(600.0),
            ..of(FileType::Video)
        };
        check("videos over 10 minutes", "", long);
        check(
            "walks over 10 minutes",
            "walks over 10 minutes",
            Filter::default(),
        );
    }

    #[test]
    fn last_week_is_the_last_seven_days() {
        assert_eq!(
            parse("pdfs from the last 7 days").filter,
            parse("pdfs from last week").filter
        );
    }

    #[test]
    fn yesterday_ends_at_midnight_unless_it_is_since_yesterday() {
        let from = parse("pdfs from yesterday").filter;
        let today = parse("pdfs from today").filter.since.unwrap();
        assert_eq!(from.before, Some(today));
        let hours = (today - from.since.unwrap()) / 3600;
        assert!(
            (23..=25).contains(&hours),
            "{hours} h, a clock change apart"
        );
        assert_eq!(parse("pdfs since yesterday").filter.before, None);
    }

    #[test]
    fn calendar_periods_start_at_or_before_today() {
        let since = |q: &str| parse(q).filter.since.unwrap();
        let today = since("pdfs from today");
        assert!(today <= NOW && NOW - today < 25 * 3600);
        let week = since("pdfs from this week");
        assert!(week <= today && today - week < 7 * DAY_SECONDS);
        assert!(since("pdfs from this month") <= today);
        assert!(since("pdfs from this year") <= since("pdfs from this month"));
    }

    #[test]
    fn older_than_is_an_upper_bound() {
        let f = parse("pdfs older than a year").filter;
        assert_eq!((f.since, f.before), (None, Some(NOW - 365 * DAY_SECONDS)));
    }

    #[test]
    fn the_words_taken_are_kept_in_order() {
        assert_eq!(
            parse("pdfs from last week about tax over 1 mb and under 5 mb").taken,
            ["pdfs", "from last week", "over 1 mb", "under 5 mb"]
        );
    }

    #[test]
    fn a_type_goes_by_the_file_name() {
        for (t, yes, no) in [
            (FileType::Pdf, "/a.PDF", "/a.docx"),
            (FileType::Image, "/a.heic", "/a.pdf"),
            (FileType::Video, "/a.mkv", "/a.mp3"),
            (FileType::Audio, "/a.mp3", "/a.mkv"),
            (FileType::Spreadsheet, "/a.csv", "/a.pdf"),
            (FileType::Presentation, "/a.odp", "/a.odt"),
            (FileType::Document, "/a.md", "/a.jpg"),
        ] {
            assert!(t.holds(Path::new(yes)), "{t:?} {yes}");
            assert!(!t.holds(Path::new(no)), "{t:?} {no}");
        }
    }
}
