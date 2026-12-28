//! The indexed files a query's filters leave, and the chunks to search for them.

use super::filter::{Filter, listed_kind};
use super::{Hit, Kind};
use anyhow::Result;
use rusqlite::{Connection, params};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Between one listed file's score and the next: small enough that a whole
/// list stays over every `min_score`.
const LIST_STEP: f32 = 1e-4;

struct File {
    id: i64,
    path: String,
    sha256: Option<Vec<u8>>,
}

/// What a filtered search may return.
pub struct Among {
    chunks: HashSet<i64>,
    paths: HashSet<String>,
}

impl Among {
    /// None for no filter: every file.
    pub fn find(conn: &Connection, filter: &Filter) -> Result<Option<Self>> {
        if filter.is_empty() {
            return Ok(None);
        }
        let files = files(conn, filter)?;
        let ids: HashSet<i64> = files.iter().map(|f| f.id).collect();
        let mut chunks = HashSet::new();
        let mut with_chunks = HashSet::new();
        let mut stmt = conn.prepare("SELECT id, file_id FROM chunks")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let file: i64 = row.get(1)?;
            if ids.contains(&file) {
                chunks.insert(row.get(0)?);
                with_chunks.insert(file);
            }
        }
        // A copy keeps no chunks of its own: the file it copies holds them.
        let mut holders = conn.prepare(
            "SELECT c.id FROM files f JOIN chunks c ON c.file_id = f.id WHERE f.sha256 = ?1",
        )?;
        for copy in files.iter().filter(|f| !with_chunks.contains(&f.id)) {
            let held = holders.query_map([&copy.sha256], |r| r.get(0))?;
            chunks.extend(held.collect::<rusqlite::Result<Vec<i64>>>()?);
        }
        Ok(Some(Among {
            chunks,
            paths: files.into_iter().map(|f| f.path).collect(),
        }))
    }

    pub(super) fn has(&self, chunk: i64) -> bool {
        self.chunks.contains(&chunk)
    }

    /// Of a file and its copies, those the filters leave: a copy can match
    /// when the file holding its chunks doesn't (pinned by
    /// `tests::a_copy_that_matches_is_shown_for_the_file_it_copies`).
    pub(super) fn narrow(&self, path: String, copies: Vec<String>) -> (String, Vec<String>) {
        let mut left: Vec<String> = std::iter::once(path.clone())
            .chain(copies)
            .filter(|p| self.paths.contains(p))
            .collect();
        if left.is_empty() {
            return (path, left);
        }
        (left.remove(0), left)
    }
}

/// Newest first. Never code, which only a `code:` query finds.
fn files(conn: &Connection, filter: &Filter) -> Result<Vec<File>> {
    let mut stmt = conn.prepare(
        "SELECT f.id, f.path, f.sha256 FROM files f
         WHERE (?1 IS NULL OR f.size > ?1) AND (?2 IS NULL OR f.size < ?2)
           AND (?3 IS NULL OR f.mtime >= ?3) AND (?4 IS NULL OR f.mtime < ?4)
           AND (?5 IS NULL AND ?6 IS NULL OR EXISTS (
               SELECT 1 FROM files g JOIN media m ON m.file_id = g.id
               WHERE (g.id = f.id OR g.sha256 = f.sha256)
                 AND (?5 IS NULL OR m.seconds > ?5) AND (?6 IS NULL OR m.seconds < ?6)))
         ORDER BY f.mtime DESC, f.path",
    )?;
    let rows = stmt.query_map(
        params![
            filter.over_bytes,
            filter.under_bytes,
            filter.since,
            filter.before,
            filter.longer_than,
            filter.shorter_than,
        ],
        |r| {
            Ok(File {
                id: r.get(0)?,
                path: r.get(1)?,
                sha256: r.get(2)?,
            })
        },
    )?;
    let mut out = Vec::new();
    for file in rows {
        let file = file?;
        let path = Path::new(&file.path);
        if listed_kind(path) != Kind::Code && filter.takes(path) {
            out.push(file);
        }
    }
    Ok(out)
}

/// The files `filter` leaves, newest first, at most `k` of each kind, copies
/// folded into the newest. Needs no model.
pub fn list(conn: &Connection, filter: &Filter, k: usize) -> Result<Vec<Hit>> {
    let mut hits: Vec<Hit> = Vec::new();
    let mut by_content: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut listed: HashMap<i64, usize> = HashMap::new();
    for file in files(conn, filter)? {
        if let Some(&first) = file.sha256.as_ref().and_then(|h| by_content.get(h)) {
            hits[first].copies.push(file.path);
            continue;
        }
        let kind = listed_kind(Path::new(&file.path));
        let of_kind = listed.entry(kind as i64).or_default();
        if *of_kind == k {
            continue;
        }
        *of_kind += 1;
        if let Some(hash) = file.sha256 {
            by_content.insert(hash, hits.len());
        }
        hits.push(Hit {
            kind,
            score: 1.0 - LIST_STEP * *of_kind as f32,
            path: file.path,
            line: Hit::WHOLE_FILE,
            text: String::new(),
            copies: Vec::new(),
            vector: None,
            similar: Vec::new(),
        });
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::super::filter::FileType;
    use super::super::test_support::Scratch;
    use super::super::{Vectors, search, search_among, tests::axis};
    use super::*;
    use crate::ml::embed::DIM;

    /// A file with a chunk along `axis`, unless it is a copy.
    fn add(conn: &Connection, path: &str, size: i64, mtime: i64, sha: &str, along: Option<usize>) {
        conn.execute(
            "INSERT INTO files (path, mtime, size, sha256) VALUES (?1, ?2, ?3, ?4)",
            params![path, mtime, size, sha.as_bytes()],
        )
        .unwrap();
        let id = conn.last_insert_rowid();
        if let Some(along) = along {
            conn.execute(
                "INSERT INTO chunks (file_id, start_line, text, embedding, kind)
                 VALUES (?1, 1, 'words', ?2, ?3)",
                params![id, axis(along), listed_kind(Path::new(path)) as i64],
            )
            .unwrap();
        }
    }

    fn paths(hits: Vec<Hit>) -> Vec<String> {
        hits.into_iter().map(|h| h.path).collect()
    }

    fn over(bytes: i64) -> Filter {
        Filter {
            over_bytes: Some(bytes),
            ..Filter::default()
        }
    }

    fn along_axis_0() -> Vec<f32> {
        let mut q = vec![0f32; DIM];
        q[0] = 1.0;
        q
    }

    #[test]
    fn a_match_ranked_below_the_cut_is_found_when_filtered_for() {
        let dir = Scratch::new("among-cut");
        let conn = dir.db();
        for i in 0..50 {
            add(&conn, &format!("/{i}.md"), 10, 0, &i.to_string(), Some(0));
        }
        add(&conn, "/big.md", 6_000_000, 0, "big", Some(1));
        let vectors = Vectors::load(&conn).unwrap();
        let q = along_axis_0();
        let all = paths(search(&conn, &vectors, &q, None, Kind::Text, 5).unwrap());
        assert!(!all.contains(&"/big.md".to_owned()));
        let among = Among::find(&conn, &over(5_000_000)).unwrap();
        let hits = search_among(&conn, &vectors, &q, None, among.as_ref(), Kind::Text, 5).unwrap();
        assert_eq!(paths(hits), ["/big.md"]);
    }

    #[test]
    fn exact_words_are_filtered_too() {
        let dir = Scratch::new("among-words");
        let conn = dir.db();
        add(&conn, "/small.md", 10, 0, "a", Some(0));
        add(&conn, "/big.md", 6_000_000, 0, "b", Some(1));
        let vectors = Vectors::load(&conn).unwrap();
        let words = super::super::Words::find(&conn, "\"words\"").unwrap();
        let among = Among::find(&conn, &over(5_000_000)).unwrap();
        let hits = search_among(
            &conn,
            &vectors,
            &along_axis_0(),
            Some(&words),
            among.as_ref(),
            Kind::Text,
            5,
        )
        .unwrap();
        assert_eq!(paths(hits), ["/big.md"]);
    }

    #[test]
    fn a_copy_that_matches_is_shown_for_the_file_it_copies() {
        let dir = Scratch::new("among-copy");
        let conn = dir.db();
        add(&conn, "/old.md", 10, 100, "same", Some(0));
        add(&conn, "/new.md", 10, 900, "same", None);
        let vectors = Vectors::load(&conn).unwrap();
        let recent = Filter {
            since: Some(500),
            ..Filter::default()
        };
        let among = Among::find(&conn, &recent).unwrap();
        let q = along_axis_0();
        let hits = search_among(&conn, &vectors, &q, None, among.as_ref(), Kind::Text, 5).unwrap();
        assert!(hits[0].copies.is_empty());
        assert_eq!(paths(hits), ["/new.md"]);
    }

    #[test]
    fn a_list_is_newest_first_with_copies_folded_and_no_code() {
        let dir = Scratch::new("among-list");
        let conn = dir.db();
        add(&conn, "/old.md", 9_000_000, 1, "a", None);
        add(&conn, "/new.md", 9_000_000, 3, "b", None);
        add(&conn, "/copy.md", 9_000_000, 2, "b", None);
        add(&conn, "/small.md", 10, 4, "c", None);
        add(&conn, "/main.rs", 9_000_000, 5, "d", None);
        let hits = list(&conn, &over(5_000_000), 10).unwrap();
        assert_eq!(hits[0].copies, ["/copy.md"]);
        assert_eq!(paths(hits), ["/new.md", "/old.md"]);
        assert_eq!(list(&conn, &over(5_000_000), 1).unwrap().len(), 1);
    }

    #[test]
    fn files_left_out_are_not_listed() {
        let dir = Scratch::new("among-except");
        let conn = dir.db();
        for path in ["/beach.png", "/Screenshot_1.png", "/lease.pdf"] {
            add(&conn, path, 10, 0, path, None);
        }
        let query = super::super::Query::parse("images not screenshots");
        assert_eq!(
            paths(list(&conn, &query.filter, 10).unwrap()),
            ["/beach.png"]
        );
    }

    #[test]
    fn a_size_bound_is_exclusive() {
        let dir = Scratch::new("among-bound");
        let conn = dir.db();
        add(&conn, "/at.md", 5_000_000, 0, "a", None);
        add(&conn, "/over.md", 5_000_001, 0, "b", None);
        let hits = list(&conn, &over(5_000_000), 10).unwrap();
        assert_eq!(paths(hits), ["/over.md"]);
    }

    #[test]
    fn a_length_leaves_only_media_and_a_type_only_its_files() {
        let dir = Scratch::new("among-length");
        let conn = dir.db();
        add(&conn, "/notes.md", 10, 0, "n", None);
        for (path, seconds) in [
            ("/long.mp4", 900.0),
            ("/short.mp4", 60.0),
            ("/long.mp3", 900.0),
        ] {
            add(&conn, path, 10, 0, path, None);
            conn.execute(
                "INSERT INTO media (file_id, seconds) VALUES (?1, ?2)",
                params![conn.last_insert_rowid(), seconds],
            )
            .unwrap();
        }
        let mut filter = Filter {
            longer_than: Some(600.0),
            ..Filter::default()
        };
        let long = paths(list(&conn, &filter, 10).unwrap());
        assert_eq!(long, ["/long.mp3", "/long.mp4"]);
        filter.file_type = Some(FileType::Video);
        assert_eq!(paths(list(&conn, &filter, 10).unwrap()), ["/long.mp4"]);
    }
}
