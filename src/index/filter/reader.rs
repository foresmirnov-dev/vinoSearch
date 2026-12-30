//! Finding the filters in a query: a file type first, phrases right after it
//! or at the end, and what to leave out. What's between is searched for.

use super::Indexed;
use super::conditions::{Condition, FileType};
use super::dates::ends_in_month;
use super::removal::Layout;
use super::rules::{self, Phrase, Rule};
use super::vocabulary::{
    ABOUT, AND, ANY_TYPE, EXCLUDING, IN, JOINING_EXCLUSION, LISTING, NOT, OR, PIECES_OF_CODE,
    QUESTIONS, REVERSING, SCREENSHOT, TAKEN, TYPES,
};
use std::ops::Range;

/// A query's filters, and `text` less the words they were.
#[derive(Default)]
pub struct Read {
    pub text: String,
    pub conditions: Vec<Condition>,
    pub taken: Vec<String>,
    pub layout: Layout,
}

pub fn may_name_a_folder(text: &str) -> bool {
    text.split_whitespace().any(|w| plain(w) == IN)
}

pub fn may_name_a_camera(text: &str) -> bool {
    text.split_whitespace()
        .any(|w| TAKEN.contains(&plain(w).as_str()))
}

/// None when `text` has no filters.
pub fn read(text: &str, now: i64, indexed: &Indexed) -> Option<Read> {
    let typed: Vec<&str> = text.split_whitespace().collect();
    let lowercase: Vec<String> = typed.iter().map(|w| plain(w)).collect();
    let words: Vec<&str> = lowercase.iter().map(String::as_str).collect();
    if QUESTIONS.contains(words.first()?) {
        return None;
    }
    let lead = lead(&words);
    let file_type = lead.as_ref().and_then(|l| l.file_type);
    let mut reader = Reader {
        left: lead.as_ref().map_or(0, |l| l.words)..words.len(),
        typed: &typed,
        words: &words,
        of_media: file_type.is_some_and(FileType::has_length),
        of_images: file_type == Some(FileType::Image),
        now,
        indexed,
        rules: rules::FOR_FILES,
    };

    let mut found = Vec::new();
    if lead.is_some() {
        found.extend(std::iter::from_fn(|| reader.take_first()));
    }
    let after_first = found.len();
    let mut may_exclude = lead.is_some();
    loop {
        let phrase = match reader.take_last() {
            None if may_exclude => {
                may_exclude = false;
                reader.take_exclusion()
            }
            phrase => phrase,
        };
        let Some(phrase) = phrase else { break };
        found.insert(after_first, phrase);
    }

    let left = &words[reader.left.clone()];
    let about = left.first().is_some_and(|w| ABOUT.contains(w));
    if let (Some(lead), Some(t)) = (&lead, file_type)
        && (!found.is_empty() || left.is_empty() || about && left.len() > 1)
    {
        found.insert(0, (0..lead.words, vec![Condition::Type(t)]));
    }
    if found.is_empty() {
        return None;
    }
    if lead.is_some() && about {
        reader.left.start += 1;
    }
    let mut read = Read {
        text: typed[reader.left.clone()].join(" "),
        ..Read::default()
    };
    read.layout.text = reader.left;
    for (words, conditions) in found {
        read.taken.push(typed[words.clone()].join(" "));
        read.layout.taken.push(words);
        read.conditions.extend(conditions);
    }
    Some(read)
}

/// As `read`, for the query after `code:`. The type is code, so none is
/// looked for, and nothing can be left out.
pub fn read_code(text: &str, now: i64, indexed: &Indexed) -> Option<Read> {
    let typed: Vec<&str> = text.split_whitespace().collect();
    let lowercase: Vec<String> = typed.iter().map(|w| plain(w)).collect();
    let words: Vec<&str> = lowercase.iter().map(String::as_str).collect();
    let mut reader = Reader {
        left: 0..words.len(),
        typed: &typed,
        words: &words,
        of_media: false,
        of_images: false,
        now,
        indexed,
        rules: if QUESTIONS.contains(words.first()?) {
            rules::FOR_A_QUESTION_ABOUT_CODE
        } else {
            rules::FOR_CODE
        },
    };
    let mut found: Vec<Found> = std::iter::from_fn(|| reader.take_last()).collect();
    found.extend(reader.take_leading_language());
    if found.is_empty() {
        return None;
    }
    found.reverse();
    let mut read = Read {
        text: typed[reader.left.clone()].join(" "),
        conditions: vec![Condition::Type(FileType::Code)],
        ..Read::default()
    };
    read.layout.text = reader.left;
    for (words, conditions) in found {
        read.taken.push(typed[words.clone()].join(" "));
        read.layout.taken.push(words);
        read.conditions.extend(conditions);
    }
    Some(read)
}

pub fn plain(word: &str) -> String {
    word.trim_end_matches([',', '.', '?', '!']).to_lowercase()
}

pub struct Lead {
    /// None for "files", which are of any type.
    pub file_type: Option<FileType>,
    words: usize,
}

/// The type `words` start with.
pub fn lead(words: &[&str]) -> Option<Lead> {
    let first = words.first()?;
    if *first == ANY_TYPE {
        return Some(Lead {
            file_type: None,
            words: 1,
        });
    }
    let of_files = words.get(1) == Some(&ANY_TYPE);
    TYPES.iter().find_map(|t| {
        let words = if of_files && t.before_files.contains(first) {
            2
        } else if t.plurals.contains(first) {
            1
        } else {
            return None;
        };
        Some(Lead {
            file_type: Some(t.file_type),
            words,
        })
    })
}

/// Which words a filter was, and what it asks.
type Found = (Range<usize>, Vec<Condition>);

struct Reader<'a> {
    typed: &'a [&'a str],
    /// `typed` in lowercase, without the punctuation after a word.
    words: &'a [&'a str],
    /// The words no filter has taken.
    left: Range<usize>,
    of_media: bool,
    of_images: bool,
    now: i64,
    indexed: &'a Indexed,
    rules: &'static [Rule],
}

impl Reader<'_> {
    /// The phrase the words left open with, and any "and" before it.
    fn take_first(&mut self) -> Option<Found> {
        let Range { start, end } = self.left;
        let from = start + usize::from(self.words[start..end].first() == Some(&AND));
        let found = lengths()
            .filter(|n| from + n <= end)
            .find_map(|n| self.phrase(from..from + n))?;
        if self.goes_on(&found.0) {
            return None;
        }
        self.left.start = found.0.end;
        Some(found)
    }

    /// The phrase the words left close with, and any "and" between it and the
    /// one taken before.
    fn take_last(&mut self) -> Option<Found> {
        let Range { start, end } = self.left;
        let joined = end < self.words.len() && self.words[start..end].last() == Some(&AND);
        let to = end - usize::from(joined);
        let found = lengths()
            .filter(|n| start + n <= to)
            .find_map(|n| self.phrase(to - n..to))?;
        let from = found.0.start;
        let reversed = self.words[start..from]
            .last()
            .is_some_and(|w| REVERSING.contains(w));
        if reversed || self.in_quotes(from) {
            return None;
        }
        self.left.end = from;
        Some(found)
    }

    /// Whether the words after a phrase change what it means: "from 2022 or
    /// 2023", "from march 5", "in work order format" (pinned by
    /// `index::filter::tests::a_date_that_goes_on_is_not_cut_short`,
    /// `index::filter::tests::a_folder_that_goes_on_is_not_a_folder`).
    fn goes_on(&self, phrase: &Range<usize>) -> bool {
        let Some(next) = self.words[..self.left.end].get(phrase.end) else {
            return false;
        };
        let a_day = next.starts_with(|c: char| c.is_ascii_digit());
        let phrase = &self.words[phrase.clone()];
        *next == OR || a_day && ends_in_month(phrase) || phrase[0] == IN && !ABOUT.contains(next)
    }

    fn phrase(&self, at: Range<usize>) -> Option<Found> {
        let phrase = Phrase {
            words: &self.words[at.clone()],
            of_media: self.of_media,
            of_images: self.of_images,
            now: self.now,
            indexed: self.indexed,
        };
        let conditions = self.rules.iter().find_map(|rule| rule(&phrase))?;
        Some((at, conditions))
    }

    /// "python" of "python function to retry". The rest still says what to
    /// look for.
    fn take_leading_language(&mut self) -> Option<Found> {
        let [name, piece, ..] = &self.words[self.left.clone()] else {
            return None;
        };
        let language = rules::written_in(name).filter(|_| PIECES_OF_CODE.contains(piece))?;
        let at = self.left.start;
        self.left.start += 1;
        Some((at..at + 1, vec![language]))
    }

    /// What the words left close by leaving out. Only single words, as "a",
    /// "a and b" or "a, b": more can be about anything.
    fn take_exclusion(&mut self) -> Option<Found> {
        let Range { start, end } = self.left;
        let negation = (start..end)
            .rev()
            .find(|&i| EXCLUDING.contains(&self.words[i]))?;
        let mut left_out = Vec::new();
        let mut expected = true;
        for i in negation + 1..end {
            let word = self.words[i];
            if LISTING.contains(&word) {
                if expected && !self.typed[i - 1].ends_with(',') {
                    return None;
                }
                expected = true;
                continue;
            }
            if !expected || !can_be_excluded(word, self.words[negation]) {
                return None;
            }
            left_out.push(noun(word).not());
            expected = self.typed[i].ends_with(',');
        }
        let joined = negation > start && JOINING_EXCLUSION.contains(&self.words[negation - 1]);
        let from = negation - usize::from(joined);
        if left_out.is_empty() || expected || self.in_quotes(from) {
            return None;
        }
        self.left.end = from;
        Some((from..end, left_out))
    }

    fn in_quotes(&self, at: usize) -> bool {
        let quotes = self.typed[..at].iter().map(|w| w.matches('"').count());
        quotes.sum::<usize>() % 2 == 1
    }
}

/// Longest first, so "modified from last week" isn't left with "modified".
fn lengths() -> impl Iterator<Item = usize> {
    (rules::SHORTEST..=rules::LONGEST).rev()
}

fn noun(word: &str) -> Condition {
    if let Some(t) = TYPES.iter().find(|t| t.plurals.contains(&word)) {
        Condition::Type(t.file_type)
    } else if SCREENSHOT.contains(&word) {
        Condition::Screenshot
    } else {
        Condition::Named(word.to_owned())
    }
}

/// "Not" needs a plural after it: "images not loading" is a problem to look
/// up (pinned by
/// `index::filter::tests::not_before_anything_but_a_plural_excludes_nothing`).
fn can_be_excluded(word: &str, negation: &str) -> bool {
    let a_word = word.chars().count() > 2 && word.chars().all(char::is_alphabetic);
    a_word && (negation != NOT || word.ends_with('s'))
}
