//! Past searches, listed while the box is empty, and the filters each was made
//! with, as text for the runner to keep.

use serde_json::{Map, Value, json};

use super::{Filters, Modified};

/// Recent ones listed before "Show more".
pub const FEW: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub query: String,
    pub filters: Filters,
    pub saved: bool,
}

const FOLDER: &str = "folder";
const MODIFIED: &str = "modified";
const EXTENSION: &str = "extension";

impl Modified {
    fn key(self) -> &'static str {
        match self {
            Modified::Any => "any",
            Modified::Day => "day",
            Modified::Week => "week",
            Modified::Month => "month",
            Modified::Year => "year",
        }
    }
}

impl Filters {
    fn kinds(&mut self) -> [(&'static str, &'static str, &mut bool); 6] {
        [
            ("images", "Images", &mut self.images),
            ("text", "Text", &mut self.text),
            ("documents", "Documents", &mut self.documents),
            ("code", "Code", &mut self.code),
            ("sessions", "Sessions", &mut self.sessions),
            ("media", "Media", &mut self.media),
        ]
    }

    /// Only what differs from the default, which is empty.
    pub fn to_text(&self) -> String {
        let mut out = Map::new();
        for (key, _, on) in self.clone().kinds() {
            if !*on {
                out.insert(key.to_owned(), json!(false));
            }
        }
        if let Some(folder) = &self.folder {
            out.insert(FOLDER.to_owned(), json!(folder));
        }
        if self.modified != Modified::Any {
            out.insert(MODIFIED.to_owned(), json!(self.modified.key()));
        }
        if let Some(extension) = &self.extension {
            out.insert(EXTENSION.to_owned(), json!(extension));
        }
        if out.is_empty() {
            String::new()
        } else {
            Value::Object(out).to_string()
        }
    }

    /// What it doesn't know, as from a newer version, is left at the default.
    pub fn from_text(text: &str) -> Self {
        let mut filters = Filters::default();
        let Ok(saved) = serde_json::from_str::<Value>(text) else {
            return filters;
        };
        for (key, _, on) in filters.kinds() {
            *on = saved[key].as_bool().unwrap_or(true);
        }
        let text = |key: &str| saved[key].as_str().map(str::to_owned);
        filters.folder = text(FOLDER);
        filters.extension = text(EXTENSION);
        filters.modified = Modified::ALL
            .into_iter()
            .find(|m| saved[MODIFIED] == m.key())
            .unwrap_or(Modified::Any);
        filters
    }

    /// Said beside a past search: "Images, Past week". Empty with none set.
    pub fn summary(&self) -> String {
        let mut said = Vec::new();
        let mut kinds = self.clone();
        let kinds = kinds.kinds();
        if kinds.iter().any(|(_, _, on)| !**on) {
            let on = kinds.iter().filter(|(_, _, on)| **on);
            said.extend(on.map(|(_, name, _)| (*name).to_owned()));
        }
        if let Some(folder) = &self.folder {
            said.push(super::tilde(std::path::Path::new(folder)));
        }
        if self.modified != Modified::Any {
            said.push(self.modified.label().to_owned());
        }
        if let Some(extension) = &self.extension {
            said.push(super::type_name(extension));
        }
        said.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_come_back_as_they_were() {
        let every = Filters {
            images: false,
            code: false,
            folder: Some("/srv/a \"b\"".into()),
            modified: Modified::Month,
            extension: Some(String::new()),
            ..Filters::default()
        };
        for filters in [Filters::default(), every] {
            assert_eq!(Filters::from_text(&filters.to_text()), filters);
        }
        assert_eq!(Filters::default().to_text(), "");
    }

    #[test]
    fn what_cannot_be_read_filters_nothing() {
        for text in ["", "{", "[]", "3", r#"{"modified":"decade","new":1}"#] {
            assert_eq!(Filters::from_text(text), Filters::default(), "{text}");
        }
    }

    #[test]
    fn a_summary_names_what_is_filtered() {
        assert_eq!(Filters::default().summary(), "");
        let filters = Filters {
            text: false,
            documents: false,
            code: false,
            sessions: false,
            media: false,
            modified: Modified::Week,
            extension: Some("png".into()),
            ..Filters::default()
        };
        assert_eq!(filters.summary(), "Images, Past week, PNG");
    }
}
