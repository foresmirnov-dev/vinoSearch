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
mod rules;
#[cfg(test)]
mod tests;
mod vocabulary;

#[cfg(test)]
pub(super) use conditions::Side;
pub(super) use conditions::{Condition, FileType, Sql, listed_kind};

use super::{Kind, scope};
use anyhow::Result;
use folders::Folders;
use rusqlite::Connection;
use std::path::Path;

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
        self.0.iter().all(|c| c.on_path(path) != Some(false))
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
}

impl Query {
    /// With no index at hand, so "in Downloads" is not read as a folder.
    pub fn parse(query: &str) -> Self {
        Self::parse_at(query, super::opened::now(), &Folders::default())
    }

    /// With the folders in the index, looked up only for a query that may
    /// name one.
    pub fn parse_for(conn: &Connection, query: &str) -> Result<Self> {
        let folders = if reader::may_name_a_folder(query) {
            Folders::indexed(conn)?
        } else {
            Folders::default()
        };
        Ok(Self::parse_at(query, super::opened::now(), &folders))
    }

    fn parse_at(query: &str, now: i64, folders: &Folders) -> Self {
        let (text, kinds) = scope(query);
        let read = if kinds == [Kind::Code] {
            reader::read_code(text, now, folders)
        } else {
            reader::read(text, now, folders)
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
