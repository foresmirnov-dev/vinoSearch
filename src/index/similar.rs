//! Files like a given one, by the vectors already in the index: no model
//! needed. Images are compared as pictures, other files by the average of
//! their chunks.

use super::query::Hit;
use super::vectors::dot;
use super::{Kind, Vectors, image_vector, listed_kind, search};
use crate::ml::embed::DIM;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
use std::path::Path;

/// Files compared with each other: prose of any format, or code.
const PROSE: &[Kind] = &[Kind::Text, Kind::Document, Kind::Session];
const CODE: &[Kind] = &[Kind::Code];

fn compared_with(kind: Kind) -> &'static [Kind] {
    match kind {
        Kind::Text | Kind::Document | Kind::Session => PROSE,
        Kind::Code => CODE,
        Kind::Image | Kind::Media => &[],
    }
}

/// The `k` indexed files most like the one at `path`, best first, each where
/// it is most like it. None if `path` has nothing in the index to compare:
/// it isn't indexed, has no text, or is audio or video.
///
/// Averages ranked a split document's other half first for 50 of 64 halves
/// (2026-12-30, 32 of this project's and its siblings' docs), their first
/// three chunks for 47, the best matching pair of chunks for 29. They score
/// high: the median was 0.92 for the halves and 0.78 for other files.
pub fn similar(
    conn: &Connection,
    vectors: &Vectors,
    path: &str,
    k: usize,
) -> Result<Option<Vec<Hit>>> {
    let kind = listed_kind(Path::new(path));
    if kind == Kind::Image {
        return match image_vector(conn, path)? {
            Some(v) => Ok(Some(similar_images(conn, vectors, path, &v, k)?)),
            None => Ok(None),
        };
    }
    let Some(holder) = holder(conn, path)? else {
        return Ok(None);
    };
    let files = Files::of(conn, vectors, compared_with(kind))?;
    let Some(like) = files.average(holder) else {
        return Ok(None);
    };
    let mut scored: Vec<(f32, i64)> = files
        .sums
        .keys()
        .filter(|&&id| id != holder)
        .filter_map(|&id| Some((cosine(&like, &files.average(id)?), id)))
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut hits = Vec::new();
    for (score, id) in scored {
        if hits.len() == k {
            break;
        }
        if let Some(hit) = hit(conn, score, id, files.closest_chunk(id, &like))? {
            hits.push(hit);
        }
    }
    Ok(Some(hits))
}

/// The `k` indexed images most like the picture `v`, less the one at `path`.
pub fn similar_images(
    conn: &Connection,
    vectors: &Vectors,
    path: &str,
    v: &[f32],
    k: usize,
) -> Result<Vec<Hit>> {
    let with_the_image_itself = k + 1;
    let mut hits = search(conn, vectors, v, None, Kind::Image, with_the_image_itself)?;
    hits.retain(|h| h.path != path && !h.copies.iter().any(|c| c == path));
    hits.truncate(k);
    Ok(hits)
}

/// The file holding the chunks of the one at `path`: itself, or the one it is
/// a copy of.
fn holder(conn: &Connection, path: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT g.id FROM files f
             JOIN files g ON g.id = f.id OR (g.sha256 IS NOT NULL AND g.sha256 = f.sha256)
             WHERE f.path = ?1 AND EXISTS (SELECT 1 FROM chunks c WHERE c.file_id = g.id)
             LIMIT 1",
            [path],
            |r| r.get(0),
        )
        .optional()?)
}

/// The files of some kinds, with their chunks added up.
struct Files<'a> {
    vectors: &'a Vectors,
    sums: HashMap<i64, [f32; DIM]>,
    /// Where each file's chunks are in `vectors`.
    chunks: HashMap<i64, Vec<usize>>,
}

impl<'a> Files<'a> {
    /// Text read in an image is a document's chunk, but its file is a picture
    /// (pinned by `tests::text_read_in_an_image_is_not_a_document`).
    fn of(conn: &Connection, vectors: &'a Vectors, kinds: &[Kind]) -> Result<Self> {
        let mut files = Files {
            vectors,
            sums: HashMap::new(),
            chunks: HashMap::new(),
        };
        let mut stmt = conn.prepare(
            "SELECT c.id, c.file_id FROM chunks c
             WHERE NOT EXISTS (SELECT 1 FROM chunks i WHERE i.file_id = c.file_id AND i.kind = ?1)",
        )?;
        let mut rows = stmt.query([Kind::Image as i64])?;
        while let Some(row) = rows.next()? {
            // Not loaded yet: it counts once the vectors catch up.
            let Some(&at) = vectors.pos.get(&row.get(0)?) else {
                continue;
            };
            if kinds.contains(&vectors.kinds[at]) {
                files.add(row.get(1)?, at);
            }
        }
        Ok(files)
    }

    fn vector(&self, at: usize) -> &[i8; DIM] {
        &self.vectors.data.as_chunks::<DIM>().0[at]
    }

    fn add(&mut self, file: i64, at: usize) {
        let scale = self.vectors.scales[at];
        let v = *self.vector(at);
        let sum = self.sums.entry(file).or_insert([0.0; DIM]);
        for (s, x) in sum.iter_mut().zip(v) {
            *s += f32::from(x) * scale;
        }
        self.chunks.entry(file).or_default().push(at);
    }

    /// Of unit length. None for a file with no chunks of these kinds.
    fn average(&self, file: i64) -> Option<Vec<f32>> {
        let sum = self.sums.get(&file)?;
        let length = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
        (length > 0.0).then(|| sum.iter().map(|x| x / length).collect())
    }

    /// The id of the chunk of `file` most like `like`, the first of equals.
    fn closest_chunk(&self, file: i64, like: &[f32]) -> Option<i64> {
        let like: &[f32; DIM] = like.try_into().ok()?;
        let (like, _) = super::vectors::quantize(like);
        let score = |at: usize| dot(self.vector(at), &like) as f32 * self.vectors.scales[at];
        let best = self
            .chunks
            .get(&file)?
            .iter()
            .rev()
            .max_by(|a, b| score(**a).total_cmp(&score(**b)))?;
        Some(self.vectors.ids[*best])
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// None for a file gone since the vectors were read.
fn hit(conn: &Connection, score: f32, file: i64, chunk: Option<i64>) -> Result<Option<Hit>> {
    let found = conn
        .query_row(
            "SELECT f.path, c.start_line, c.text, c.kind FROM chunks c
             JOIN files f ON f.id = c.file_id WHERE c.id = ?1 AND f.id = ?2",
            params![chunk, file],
            |r| {
                Ok(Hit {
                    kind: Kind::from_db(r.get(3)?),
                    score,
                    path: r.get(0)?,
                    line: r.get(1)?,
                    text: r.get(2)?,
                    copies: Vec::new(),
                    vector: None,
                    similar: Vec::new(),
                })
            },
        )
        .optional()?;
    let Some(mut hit) = found else {
        return Ok(None);
    };
    let mut copies = conn.prepare(
        "SELECT g.path FROM files f JOIN files g ON g.sha256 = f.sha256 AND g.id != f.id
         WHERE f.id = ?1 ORDER BY g.path",
    )?;
    let copies = copies.query_map([file], |r| r.get(0))?;
    hit.copies = copies.collect::<rusqlite::Result<_>>()?;
    Ok(Some(hit))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::Scratch;
    use super::super::to_blob;
    use super::*;

    /// A file whose chunks lie along the axes `along`.
    fn add(conn: &Connection, path: &str, kind: Kind, along: &[usize]) -> i64 {
        conn.execute(
            "INSERT INTO files (path, mtime, size, sha256) VALUES (?1, 0, 0, ?2)",
            params![path, path.as_bytes()],
        )
        .unwrap();
        let id = conn.last_insert_rowid();
        for (i, axis) in along.iter().enumerate() {
            chunk(conn, id, i as i64 + 1, kind, *axis);
        }
        id
    }

    fn chunk(conn: &Connection, file: i64, line: i64, kind: Kind, axis: usize) {
        let mut v = vec![0f32; DIM];
        v[axis] = 1.0;
        conn.execute(
            "INSERT INTO chunks (file_id, start_line, text, embedding, kind)
             VALUES (?1, ?2, 'words', ?3, ?4)",
            params![file, line, to_blob(&v), kind as i64],
        )
        .unwrap();
    }

    fn like(conn: &Connection, path: &str) -> Option<Vec<Hit>> {
        let vectors = Vectors::load(conn).unwrap();
        similar(conn, &vectors, path, 10).unwrap()
    }

    fn paths(hits: Option<Vec<Hit>>) -> Vec<String> {
        hits.unwrap().into_iter().map(|h| h.path).collect()
    }

    #[test]
    fn files_are_ranked_by_how_much_they_share_across_all_chunks() {
        let dir = Scratch::new("similar-rank");
        let conn = dir.db();
        add(&conn, "/a.md", Kind::Text, &[0, 1, 2]);
        add(&conn, "/one-in-three.md", Kind::Text, &[0, 5, 6]);
        add(&conn, "/two-in-three.pdf", Kind::Document, &[7, 1, 2]);
        let hits = like(&conn, "/a.md").unwrap();
        assert!((hits[0].score - 2.0 / 3.0).abs() < 0.01);
        assert_eq!(hits[0].line, 2, "its first chunk is nothing like it");
        assert_eq!(paths(Some(hits)), ["/two-in-three.pdf", "/one-in-three.md"]);
    }

    #[test]
    fn code_is_only_like_code() {
        let dir = Scratch::new("similar-code");
        let conn = dir.db();
        add(&conn, "/a.md", Kind::Text, &[0]);
        add(&conn, "/b.md", Kind::Text, &[0]);
        add(&conn, "/a.rs", Kind::Code, &[0]);
        add(&conn, "/b.rs", Kind::Code, &[0]);
        assert_eq!(paths(like(&conn, "/a.md")), ["/b.md"]);
        assert_eq!(paths(like(&conn, "/a.rs")), ["/b.rs"]);
    }

    #[test]
    fn text_read_in_an_image_is_not_a_document() {
        let dir = Scratch::new("similar-ocr");
        let conn = dir.db();
        add(&conn, "/a.md", Kind::Text, &[0]);
        let shot = add(&conn, "/shot.png", Kind::Image, &[3]);
        chunk(&conn, shot, 1, Kind::Document, 0);
        add(&conn, "/other.png", Kind::Image, &[3]);
        assert!(paths(like(&conn, "/a.md")).is_empty());
        assert_eq!(paths(like(&conn, "/shot.png")), ["/other.png"]);
    }

    #[test]
    fn a_copy_is_as_like_as_the_file_it_copies_and_is_not_listed_for_it() {
        let dir = Scratch::new("similar-copy");
        let conn = dir.db();
        add(&conn, "/a.md", Kind::Text, &[0]);
        add(&conn, "/b.md", Kind::Text, &[0]);
        conn.execute(
            "INSERT INTO files (path, mtime, size, sha256)
             SELECT '/copy.md', 0, 0, sha256 FROM files WHERE path = '/a.md'",
            [],
        )
        .unwrap();
        assert_eq!(paths(like(&conn, "/copy.md")), ["/b.md"]);
        assert_eq!(like(&conn, "/b.md").unwrap()[0].copies, ["/copy.md"]);
    }

    #[test]
    fn a_file_with_nothing_to_compare_is_none() {
        let dir = Scratch::new("similar-none");
        let conn = dir.db();
        add(&conn, "/empty.md", Kind::Text, &[]);
        add(&conn, "/song.mp3", Kind::Media, &[0]);
        for path in ["/empty.md", "/song.mp3", "/absent.md", "/absent.png"] {
            assert!(like(&conn, path).is_none(), "{path}");
        }
    }
}
