//! Filters typed in a query: "pdfs about the lease over 5 mb" searches PDFs
//! over 5 MB for "the lease". Only wording that is clearly about the file
//! counts, in English; a query with none is searched exactly as typed.
//!
//! A new filter is a [`Condition`] that says which files it holds for, and a
//! rule in `rules::RULES` that reads its phrase. A new wording for one there
//! is already is a row in `vocabulary`.

mod conditions;
mod dates;
mod folders;
mod reader;
mod removal;
mod rules;
#[cfg(test)]
mod tests;
mod vocabulary;

use conditions::kind_by_name;
pub use conditions::listed_kind;
pub(super) use conditions::{Condition, DATE, FileType, Sql};
#[cfg(test)]
pub(super) use conditions::{End, Side};
pub(super) use dates::unix_time;

use super::{Kind, scope};
use anyhow::Result;
use folders::Folders;
use rusqlite::Connection;
use std::path::Path;
use vinosearch_shared::dbus::results;

/// What a file must be: every condition holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter(pub(super) Vec<Condition>);

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The conditions the index's tables decide.
    pub(super) fn sql(&self) -> impl Iterator<Item = Sql> {
        self.0.iter().filter_map(Condition::sql)
    }

    /// Code is only ever found by asking for it.
    pub(super) fn is_for_code(&self) -> bool {
        self.0.contains(&Condition::Type(FileType::Code))
    }

    /// Whether those a path decides all hold for `path`.
    pub(super) fn takes(&self, path: &Path) -> bool {
        self.holds(path, Some(listed_kind(path)))
    }

    /// As `takes`, for a file found by its name.
    pub(super) fn takes_name(&self, path: &Path) -> bool {
        self.holds(path, kind_by_name(path))
    }

    fn holds(&self, path: &Path, kind: Option<Kind>) -> bool {
        self.0.iter().all(|c| c.on_path(path, kind) != Some(false))
    }
}

/// What of the index a query can name.
#[derive(Default)]
pub struct Indexed {
    folders: Folders,
    /// As `photos::camera_words`.
    cameras: Vec<String>,
}

impl Indexed {
    /// Looked up only for a query that may name one.
    fn named_in(conn: &Connection, query: &str) -> Result<Self> {
        let mut indexed = Self::default();
        if reader::may_name_a_folder(query) {
            indexed.folders = Folders::indexed(conn)?;
        }
        if reader::may_name_a_camera(query) {
            indexed.cameras = super::photos::cameras(conn)?;
        }
        Ok(indexed)
    }

    /// Whether one's name has `words` in a row.
    fn has_camera(&self, words: &str) -> bool {
        let words = format!(" {words} ");
        !words.trim().is_empty()
            && self
                .cameras
                .iter()
                .any(|c| format!(" {c} ").contains(&words))
    }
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
    layout: removal::Layout,
}

/// The words a filter was typed as, and the query without it.
pub type Removable = (String, String);

impl Query {
    /// With no index at hand, so "in Downloads" is not read as a folder nor
    /// "taken with my iphone" as a camera.
    pub fn parse(query: &str) -> Self {
        Self::parse_at(query, super::opened::now(), &Indexed::default())
    }

    /// With the folders and cameras in the index.
    pub fn parse_for(conn: &Connection, query: &str) -> Result<Self> {
        let indexed = Indexed::named_in(conn, query)?;
        Ok(Self::parse_at(query, super::opened::now(), &indexed))
    }

    fn parse_at(query: &str, now: i64, indexed: &Indexed) -> Self {
        let (text, kinds) = scope(query);
        let read = if kinds == [Kind::Code] {
            reader::read_code(text, now, indexed)
        } else {
            reader::read(text, now, indexed)
        };
        let read = read.unwrap_or_else(|| reader::Read {
            text: text.to_owned(),
            ..Default::default()
        });
        Query {
            text: read.text,
            kinds,
            filter: Filter(read.conditions),
            taken: read.taken,
            layout: read.layout,
        }
    }

    /// The filters in `query`, in order.
    pub fn removable(conn: &Connection, query: &str) -> Result<Vec<Removable>> {
        let indexed = Indexed::named_in(conn, query)?;
        Ok(Self::removable_at(query, super::opened::now(), &indexed))
    }

    fn removable_at(query: &str, now: i64, indexed: &Indexed) -> Vec<Removable> {
        let parsed = Self::parse_at(query, now, indexed);
        let of_code = parsed.kinds == [Kind::Code];
        let prefix = if of_code { "code: " } else { "" };
        let read = |wording: &str| {
            let got = Self::parse_at(&format!("{prefix}{wording}"), now, indexed);
            removal::Reading {
                text: got.text,
                taken: got.taken,
            }
        };
        let typed: Vec<&str> = scope(query).0.split_whitespace().collect();
        let without = |i| match removal::without(&typed, &parsed.layout, i, of_code, read) {
            nothing if nothing.is_empty() => nothing,
            left => format!("{prefix}{left}"),
        };
        let taken = parsed.taken.iter().enumerate();
        taken
            .map(|(i, words)| (words.clone(), without(i)))
            .collect()
    }

    /// Filters and nothing to search for: the files that match, newest first.
    pub fn lists_files(&self) -> bool {
        self.text.is_empty() && !self.filter.is_empty()
    }

    /// The one kind of file this can find, as a `results` value; None for any.
    pub fn only_kind(&self) -> Option<&'static str> {
        let of_filters = self.filter.0.iter().find_map(Condition::only_kind);
        let of_scope = (self.kinds == [Kind::Code]).then_some(Kind::Code);
        of_scope.or(of_filters).map(|kind| match kind {
            Kind::Text => results::TEXT,
            Kind::Document => results::DOCUMENT,
            Kind::Image => results::IMAGE,
            Kind::Code => results::CODE,
            Kind::Session => results::SESSION,
            Kind::Media => results::MEDIA,
        })
    }

    /// Whether there is enough typed to search. A launcher's minimum is about
    /// the words to embed, which a list has none of.
    pub fn has_chars(&self, min: usize) -> bool {
        self.lists_files() || self.text.trim().chars().count() >= min
    }
}
