//! The indexed files a query's filters leave, and the chunks to search for them.

use super::filter::{DATE, Filter, Sql, listed_kind};
use super::{Hit, Kind};
use anyhow::Result;
use rusqlite::{Connection, params_from_iter};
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

/// Newest first, a photo by when it was taken. Code only for a `code:` query, which finds nothing else.
fn files(conn: &Connection, filter: &Filter) -> Result<Vec<File>> {
    let mut sql = "SELECT f.id, f.path, f.sha256 FROM files f WHERE TRUE".to_owned();
    let mut values = Vec::new();
    for Sql { clause, value } in filter.sql() {
        sql.push_str(" AND ");
        sql.push_str(&clause);
        values.push(value);
    }
    sql.push_str(&format!(" ORDER BY {DATE} DESC, f.path"));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(values), |r| {
        Ok(File {
            id: r.get(0)?,
            path: r.get(1)?,
            sha256: r.get(2)?,
        })
    })?;
    let mut out = Vec::new();
    for file in rows {
        let file = file?;
        let path = Path::new(&file.path);
        if (listed_kind(path) == Kind::Code) == filter.is_for_code() && filter.takes(path) {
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
    use super::super::filter::{Condition, End, FileType, Side};
    use super::super::test_support::Scratch;
    use super::super::{Vectors, search, search_among, tests::axis};
    use super::*;
    use crate::ml::embed::DIM;
    use rusqlite::params;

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
        Filter(vec![Condition::Size(Side::Over, bytes)])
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
        let recent = Filter(vec![Condition::Since(500)]);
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
    fn a_condition_on_the_index_can_be_reversed() {
        let dir = Scratch::new("among-not");
        let conn = dir.db();
        add(&conn, "/small.md", 10, 0, "a", None);
        add(&conn, "/big.md", 6_000_000, 0, "b", None);
        let not_over = Filter(vec![Condition::Size(Side::Over, 5_000_000).not()]);
        assert_eq!(paths(list(&conn, &not_over, 10).unwrap()), ["/small.md"]);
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

    fn photo(conn: &Connection, path: &str, mtime: i64, camera: &str, taken: Option<i64>) {
        add(conn, path, 10, mtime, path, None);
        conn.execute(
            "INSERT INTO photos (file_id, camera, taken, width, height)
             VALUES (?1, ?2, ?3, 4000, 3000)",
            params![conn.last_insert_rowid(), camera, taken],
        )
        .unwrap();
    }

    fn listed(conn: &Connection, condition: Condition) -> Vec<String> {
        paths(list(conn, &Filter(vec![condition]), 10).unwrap())
    }

    #[test]
    fn a_photo_is_dated_by_when_it_was_taken_and_else_by_its_file() {
        let dir = Scratch::new("among-taken");
        let conn = dir.db();
        photo(&conn, "/copied-lately.jpg", 900, "", Some(100));
        photo(&conn, "/new.jpg", 800, "", Some(700));
        photo(&conn, "/undated.png", 600, "", None);
        assert_eq!(
            listed(&conn, Condition::Since(500)),
            ["/new.jpg", "/undated.png"]
        );
        assert_eq!(
            listed(&conn, Condition::Before(500)),
            ["/copied-lately.jpg"]
        );
        let taken = |end| listed(&conn, Condition::Taken(end, 500));
        assert_eq!(taken(End::Since), ["/new.jpg"]);
        assert_eq!(taken(End::Before), ["/copied-lately.jpg"]);
        let modified = listed(&conn, Condition::Modified(End::Since, 850));
        assert_eq!(modified, ["/copied-lately.jpg"]);
    }

    #[test]
    fn a_camera_matches_by_whole_words() {
        let dir = Scratch::new("among-camera");
        let conn = dir.db();
        photo(&conn, "/a.jpg", 3, "apple iphone 15 pro", None);
        photo(&conn, "/b.jpg", 2, "apple iphone 1", None);
        photo(&conn, "/c.jpg", 1, "", None);
        let by = |words: &str| listed(&conn, Condition::Camera(words.into()));
        assert_eq!(by("iphone"), ["/a.jpg", "/b.jpg"]);
        assert_eq!(by("iphone 1"), ["/b.jpg"]);
        assert_eq!(by("iphone 15"), ["/a.jpg"]);
    }

    #[test]
    fn megapixels_are_an_exclusive_bound() {
        let dir = Scratch::new("among-pixels");
        let conn = dir.db();
        photo(&conn, "/a.jpg", 0, "", None);
        let over = |n| listed(&conn, Condition::Pixels(Side::Over, n));
        assert!(over(12_000_000).is_empty());
        assert_eq!(over(11_999_999), ["/a.jpg"]);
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
        let mut filter = Filter(vec![Condition::Length(Side::Over, 600.0)]);
        let long = paths(list(&conn, &filter, 10).unwrap());
        assert_eq!(long, ["/long.mp3", "/long.mp4"]);
        filter.0.push(Condition::Type(FileType::Video));
        assert_eq!(paths(list(&conn, &filter, 10).unwrap()), ["/long.mp4"]);
    }
}
