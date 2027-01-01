//! The folders a query can name: "invoices in Downloads".

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use std::path::PathBuf;

/// The indexed roots and the folders directly in them. Deeper ones are left
/// out, so that "borrow checker in rust" is rarely about one (pinned by
/// `tests::only_a_root_and_the_folders_directly_in_it_can_be_named`).
#[derive(Default)]
pub struct Folders(Vec<Folder>);

struct Folder {
    /// Its name in lowercase.
    words: Vec<String>,
    path: PathBuf,
}

impl Folders {
    pub fn new(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let folder = |path: PathBuf| {
            let name = path.file_name()?.to_string_lossy().to_lowercase();
            let words = name.split_whitespace().map(str::to_owned).collect();
            Some(Folder { words, path })
        };
        Folders(paths.into_iter().filter_map(folder).collect())
    }

    pub fn indexed(conn: &Connection) -> Result<Self> {
        let mut paths = Vec::new();
        for root in crate::index::roots(conn)? {
            for table in ["files", "names"] {
                paths.extend(directly_in(conn, table, &root.to_string_lossy())?);
            }
            paths.push(root);
        }
        paths.sort();
        paths.dedup();
        Ok(Self::new(paths))
    }

    /// Every folder of this name: two can share one.
    pub(super) fn named(&self, words: &[&str]) -> Vec<PathBuf> {
        let same = self.0.iter().filter(|f| f.words == words);
        same.map(|f| f.path.clone()).collect()
    }
}

/// The folders in `root` with a file of `table` somewhere in them. Skips from
/// one to the next by the index on `path`, without reading the files in them.
fn directly_in(conn: &Connection, table: &str, root: &str) -> Result<Vec<PathBuf>> {
    /// The character after `/`, so what sorts after everything in a folder.
    const PAST: char = '0';
    const LOWEST: char = '\u{1}';
    let root = root.trim_end_matches('/');
    let (inside, end) = (format!("{root}/"), format!("{root}{PAST}"));
    let mut next = conn.prepare(&format!(
        "SELECT path FROM {table} WHERE path >= ?1 AND path < ?2 ORDER BY path LIMIT 1"
    ))?;
    let mut found = Vec::new();
    let mut from = inside.clone();
    while let Some(path) = next
        .query_row([&from, &end], |r| r.get::<_, String>(0))
        .optional()?
    {
        from = match path[inside.len()..].split_once('/') {
            Some((name, _)) => {
                found.push(PathBuf::from(format!("{inside}{name}")));
                format!("{inside}{name}{PAST}")
            }
            None => format!("{path}{LOWEST}"),
        };
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::test_support::Scratch;

    fn indexed(name: &str, roots: &[&str], files: &[&str]) -> Folders {
        let dir = Scratch::new(name);
        let conn = crate::index::open(&dir.join("index.sqlite")).unwrap();
        for root in roots {
            conn.execute("INSERT INTO roots (path) VALUES (?1)", [root])
                .unwrap();
        }
        for file in files {
            conn.execute(
                "INSERT INTO files (path, mtime, size) VALUES (?1, 0, 0)",
                [file],
            )
            .unwrap();
        }
        Folders::indexed(&conn).unwrap()
    }

    fn paths(folders: &Folders) -> Vec<&str> {
        let paths = folders.0.iter().map(|f| f.path.to_str().unwrap());
        paths.collect()
    }

    #[test]
    fn only_a_root_and_the_folders_directly_in_it_can_be_named() {
        let folders = indexed(
            "folders-depth",
            &["/h/docs"],
            &["/h/docs/a.md", "/h/docs/Tax/2024/b.md", "/h/other/c.md"],
        );
        assert_eq!(paths(&folders), ["/h/docs", "/h/docs/Tax"]);
    }

    /// `-` and `.` sort before `/`, and `0` after it.
    #[test]
    fn folders_whose_names_start_alike_are_all_found() {
        let folders = indexed(
            "folders-alike",
            &["/h"],
            &[
                "/h/tax-old/a.md",
                "/h/tax.md",
                "/h/tax/a.md",
                "/h/tax/b.md",
                "/h/tax0/a.md",
                "/h0/a.md",
            ],
        );
        assert_eq!(paths(&folders), ["/h", "/h/tax", "/h/tax-old", "/h/tax0"]);
    }
}
