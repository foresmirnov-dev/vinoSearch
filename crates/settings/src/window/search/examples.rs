//! Searches to try while the box is empty: nobody guesses that "over 1 mb"
//! can be typed.

use vinosearch_shared::config::Formats;

#[derive(Debug)]
pub struct Example {
    pub query: &'static str,
    pub shows: &'static str,
    /// Whether these file types are indexed, so it can find something.
    works_with: fn(&Formats) -> bool,
}

const MOST: usize = 6;

/// The first ones that work are shown. `docs/using.md` lists them all (pinned
/// by `tests::the_docs_list_every_example`).
const ALL: &[Example] = &[
    Example {
        query: "how do I renew my passport",
        shows: "Ask a question",
        works_with: |_| true,
    },
    Example {
        query: "photos of a beach at sunset",
        shows: "Describe a photo",
        works_with: Formats::images_enabled,
    },
    Example {
        query: "pdfs from this year over 1 mb",
        shows: "Filter by type, date and size",
        works_with: Formats::documents_enabled,
    },
    Example {
        query: "videos longer than 10 minutes",
        shows: "Filter by length",
        works_with: Formats::media_enabled,
    },
    Example {
        query: "code: retry a failed download in python",
        shows: "Search source code",
        works_with: Formats::code_enabled,
    },
    Example {
        query: "\"boat insurance\"",
        shows: "Find exact words",
        works_with: |_| true,
    },
    Example {
        query: "meeting notes from last week",
        shows: "Filter by date",
        works_with: |_| true,
    },
    Example {
        query: "files from this month",
        shows: "List files, newest first",
        works_with: |_| true,
    },
];

pub fn for_formats(formats: &Formats) -> impl Iterator<Item = &'static Example> {
    let works = ALL.iter().filter(|e| (e.works_with)(formats));
    works.take(MOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queries(formats: &Formats) -> Vec<&'static str> {
        for_formats(formats).map(|e| e.query).collect()
    }

    #[test]
    fn with_only_text_on_there_are_four_and_none_needs_another_type() {
        assert_eq!(
            queries(&Formats::default()),
            [
                "how do I renew my passport",
                "\"boat insurance\"",
                "meeting notes from last week",
                "files from this month",
            ]
        );
    }

    #[test]
    fn a_type_that_is_on_has_its_example() {
        let mut formats = Formats::default();
        formats.code.enabled = Some(true);
        let shown = queries(&formats);
        assert!(shown.iter().any(|q| q.starts_with("code:")));
        assert!(!shown.iter().any(|q| q.starts_with("photos")));
    }

    #[test]
    fn with_everything_on_there_are_six() {
        let mut formats = Formats::default();
        formats.images.enabled = Some(true);
        formats.documents.enabled = Some(true);
        formats.media.enabled = Some(true);
        formats.code.enabled = Some(true);
        assert_eq!(queries(&formats).len(), MOST);
    }

    #[test]
    fn the_docs_list_every_example() {
        let docs = include_str!("../../../../../docs/using.md");
        for e in ALL {
            assert!(docs.contains(&format!("`{}`", e.query)), "{}", e.query);
        }
    }
}
