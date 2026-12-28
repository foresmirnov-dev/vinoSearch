//! A query less one of its filters, for a window that shows each with a way
//! to take it out.

use super::reader::{Lead, lead, plain};
use super::vocabulary::{ABOUT, AND, ANY_TYPE};
use std::collections::BTreeSet;
use std::ops::Range;

/// Where a query's parts are, in words.
#[derive(Debug, Default)]
pub struct Layout {
    pub text: Range<usize>,
    pub taken: Vec<Range<usize>>,
}

/// What reading a query gave: the words to search for, and its filters.
#[derive(Debug, PartialEq)]
pub struct Reading {
    pub text: String,
    pub taken: Vec<String>,
}

/// `typed` without its filter `i`, worded so that `read` gives the same words
/// to search for and the other filters. A filter that can't stand without `i`
/// goes too: "over 10 minutes" is a length only for videos (pinned by
/// `index::filter::tests::a_filter_that_needs_the_one_removed_goes_with_it`).
/// Empty when nothing is left.
pub fn without(
    typed: &[&str],
    layout: &Layout,
    i: usize,
    of_code: bool,
    read: impl Fn(&str) -> Reading,
) -> String {
    let parts = Parts::of(typed, layout, of_code);
    let text = typed[layout.text.clone()].join(" ");
    let mut dropped = BTreeSet::from([i]);
    while dropped.len() < layout.taken.len() {
        let kept = parts.phrases_but(&dropped);
        let mut lost = BTreeSet::new();
        for wording in parts.wordings(&dropped) {
            let got = read(&wording);
            if got.text == text && got.taken == kept {
                return wording;
            }
            lost = (0..layout.taken.len())
                .filter(|n| !dropped.contains(n) && !got.taken.contains(&parts.phrase(*n)))
                .collect();
        }
        if lost.is_empty() {
            break;
        }
        dropped.extend(lost);
    }
    text
}

struct Parts<'a> {
    typed: &'a [&'a str],
    layout: &'a Layout,
    /// The type it starts with, or "files".
    lead: Option<Lead>,
}

impl<'a> Parts<'a> {
    fn of(typed: &'a [&'a str], layout: &'a Layout, of_code: bool) -> Self {
        let words: Vec<String> = typed.iter().map(|w| plain(w)).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        Parts {
            typed,
            layout,
            lead: lead(&words).filter(|_| !of_code),
        }
    }

    fn phrase(&self, n: usize) -> String {
        self.typed[self.layout.taken[n].clone()].join(" ")
    }

    fn phrases_but(&self, dropped: &BTreeSet<usize>) -> Vec<String> {
        let all = 0..self.layout.taken.len();
        let kept = all.filter(|n| !dropped.contains(n));
        kept.map(|n| self.phrase(n)).collect()
    }

    fn starts_with_a_type(&self) -> bool {
        self.lead.as_ref().is_some_and(|l| l.file_type.is_some())
    }

    /// Ways to word it, best first. Some filters only count after a type or
    /// "files", so one of them has "files" for a type that is dropped.
    fn wordings(&self, dropped: &BTreeSet<usize>) -> Vec<String> {
        let type_dropped = self.starts_with_a_type() && dropped.contains(&0);
        if !type_dropped {
            return vec![self.words_but(dropped, None)];
        }
        let bare = self.words_but(dropped, None);
        let of_files = self.words_but(dropped, Some(ANY_TYPE));
        if self.layout.text.is_empty() {
            vec![of_files, bare]
        } else {
            vec![bare, of_files]
        }
    }

    fn words_but(&self, dropped: &BTreeSet<usize>, first: Option<&str>) -> String {
        let is_kept = |at: usize| {
            let mut taken = self.layout.taken.iter().enumerate();
            taken.any(|(n, words)| words.contains(&at) && !dropped.contains(&n))
        };
        let is_dropped = |at: usize| dropped.iter().any(|&n| self.layout.taken[n].contains(&at));
        let type_dropped = self.starts_with_a_type() && dropped.contains(&0);
        let has_lead = first.is_some() || self.lead.is_some() && !type_dropped;
        let only_a_type_is_left = self.starts_with_a_type()
            && !type_dropped
            && dropped.len() + 1 == self.layout.taken.len();

        let mut out: Vec<&str> = first.into_iter().collect();
        let mut has_about = false;
        for (at, word) in self.typed.iter().enumerate() {
            let in_text = self.layout.text.contains(&at);
            if at == self.layout.text.start && in_text && only_a_type_is_left && !has_about {
                out.push(ABOUT_IT);
            }
            let said = plain(word);
            let keep = if in_text || is_kept(at) {
                true
            } else if is_dropped(at) {
                false
            } else if said == AND {
                at > 0 && is_kept(at - 1) && is_kept(at + 1)
            } else if ABOUT.contains(&said.as_str()) {
                has_about = has_lead;
                has_lead
            } else {
                true
            };
            if keep {
                out.push(word);
            }
        }
        out.join(" ")
    }
}

/// "pdfs lease" is no filter, and "pdfs about lease" is.
const ABOUT_IT: &str = "about";
