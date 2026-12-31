//! `search` and `similar`, as text or as JSON.

use crate::extract::{self, media, session};
use crate::index::{self, Hit, Kind};
use crate::ml::vision;
use crate::search::results::{Found, found};
use crate::{Settings, embedder, snippet};
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// What `--json` prints: one object, with an empty `results` for no matches
/// (pinned by `tests/search_json.rs`).
#[derive(serde::Serialize)]
struct Document<'a> {
    filters: &'a [String],
    results: Vec<Match>,
    /// Files whose contents aren't indexed, found by name.
    names: Vec<String>,
}

/// A `Found` by the names `Control1.Search` documents, and the files with
/// the same content.
#[derive(serde::Serialize)]
struct Match {
    path: String,
    kind: String,
    /// None for a file listed for its filters alone, which nothing scored.
    score: Option<f64>,
    snippet: String,
    unit: String,
    at: u32,
    mtime: i64,
    copies: Vec<String>,
}

impl Match {
    /// None for a file gone since it was indexed.
    fn of(mut hit: Hit) -> Option<Match> {
        let copies = std::mem::take(&mut hit.copies);
        let scored = hit.line != Hit::WHOLE_FILE;
        let Found {
            path,
            kind,
            score,
            snippet,
            unit,
            at,
            mtime,
        } = found(hit)?;
        Some(Match {
            path,
            kind,
            score: scored.then(|| to_four_places(score)),
            snippet,
            unit,
            at,
            mtime,
            copies,
        })
    }
}

fn to_four_places(score: f64) -> f64 {
    (score * 1e4).round() / 1e4
}

fn print_json(filters: &[String], hits: Vec<Hit>, names: Vec<String>) -> Result<()> {
    let results = hits.into_iter().filter_map(Match::of).collect();
    let document = Document {
        filters,
        results,
        names,
    };
    println!("{}", serde_json::to_string_pretty(&document)?);
    Ok(())
}

pub fn search(
    query: &str,
    n: usize,
    json: bool,
    openvino_dir: Option<PathBuf>,
    s: &Settings,
) -> Result<bool> {
    let conn = index::open(&index::default_db()?)?;
    index::purge(&conn, &s.excludes)?;
    index::purge_types(&conn, &s.types)?;
    index::purge_other_models(&conn)?;
    let query = index::Query::parse_for(&conn, query)?;
    if !query.taken.is_empty() {
        eprintln!("filters: {}", query.taken.join(", "));
    }
    let off = query.only_kind().and_then(|k| s.file.formats.turned_off(k));
    if let Some(off) = off {
        eprintln!("{off}");
    }
    if query.lists_files() {
        let hits = index::list(&conn, &query.filter, n)?;
        if json {
            print_json(&query.taken, hits, Vec::new())?;
            return Ok(true);
        }
        for hit in hits {
            println!("{}", hit.path);
            print_copies(&hit);
        }
        return Ok(true);
    }
    let mut emb = embedder(openvino_dir, &s.device)?;
    let t0 = Instant::now();
    let q = emb.query_for(&query.text, query.kinds)?;
    let t1 = Instant::now();
    let vectors = index::Vectors::load(&conn)?;
    let words = index::Words::find(&conn, &query.text);
    let among = index::Among::find(&conn, &query.filter)?;
    for (typed, instead) in words.iter().flat_map(|w| &w.corrected) {
        eprintln!("no file has \"{typed}\": matching words also as {instead}");
    }
    let mut hits = Vec::new();
    for kind in query.kinds {
        hits.extend(index::search_among(
            &conn,
            &vectors,
            &q,
            words.as_ref(),
            among.as_ref(),
            *kind,
            n,
        )?);
    }
    eprintln!(
        "query {:.1} ms, search {:.1} ms",
        (t1 - t0).as_secs_f64() * 1e3,
        t1.elapsed().as_secs_f64() * 1e3
    );
    let names = names_for(&conn, &query, n)?;
    if json {
        print_json(&query.taken, hits, names)?;
        return Ok(true);
    }
    for hit in hits {
        if hit.kind == Kind::Image {
            println!("{:.3}  {}  (image)", hit.score, hit.path);
            continue;
        }
        println!(
            "{:.3}  {}{}\n       {}",
            hit.score,
            hit.path,
            place_in_file(&hit),
            snippet(&hit.text)
        );
        print_copies(&hit);
    }
    for path in names {
        println!("name   {path}");
    }
    Ok(true)
}

/// The files `query` finds by name: none for one with filters, which names
/// aren't held to yet, or for code (pinned by
/// `tests::a_query_with_filters_or_for_code_finds_no_names`).
fn names_for(
    conn: &rusqlite::Connection,
    query: &index::Query,
    limit: usize,
) -> Result<Vec<String>> {
    if !query.taken.is_empty() || query.kinds.contains(&Kind::Code) {
        return Ok(Vec::new());
    }
    index::names::named(conn, &query.text, limit)
}

/// Where in its file a hit is, as the text printed straight after the path:
/// `:12`, `, page 3`, `, heard at 04:05`.
fn place_in_file(hit: &Hit) -> String {
    let path = Path::new(&hit.path);
    match hit.kind {
        Kind::Document if !extract::is_document(path) => " (text in the image)".to_owned(),
        Kind::Document => format!(", {} {}", extract::unit(path), hit.line),
        Kind::Session => match session::Part::of(hit.line) {
            (session::Part::Transcript, line) => format!(", transcript:{line}"),
            (session::Part::Summary, line) => format!(", summary:{line}"),
        },
        Kind::Media => match media::Track::of(hit.line) {
            (media::Track::Sound, seconds) => format!(", heard at {}", media::stamp(seconds)),
            (media::Track::Picture, seconds) => format!(", seen at {}", media::stamp(seconds)),
        },
        _ => format!(":{}", hit.line),
    }
}

fn print_copies(hit: &Hit) {
    if !hit.copies.is_empty() {
        println!("       same as: {}", hit.copies.join(", "));
    }
}

pub fn similar(
    file: &Path,
    n: usize,
    min_score: Option<f32>,
    json: bool,
    openvino_dir: Option<PathBuf>,
    s: &Settings,
) -> Result<bool> {
    let conn = index::open(&index::default_db()?)?;
    let path = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    let key = path.to_string_lossy().into_owned();
    let vectors = index::Vectors::load(&conn)?;
    let t0 = Instant::now();
    let mut hits = match index::similar(&conn, &vectors, &key, n)? {
        Some(hits) => hits,
        None if index::listed_kind(&path) == Kind::Image => {
            let pixels = vision::prepare(&vision::load(&std::fs::read(&path)?)?)?;
            let v = embedder(openvino_dir, &s.device)?.image(&pixels)?;
            index::similar_images(&conn, &vectors, &key, &v, n)?
        }
        None => bail!(
            "{key} has no text in the index to compare. Index its folder first; only images can be compared without."
        ),
    };
    eprintln!("compared in {:.1} ms", t0.elapsed().as_secs_f64() * 1e3);
    hits.retain(|h| min_score.is_none_or(|m| h.score >= m));
    if json {
        print_json(&[], hits, Vec::new())?;
        return Ok(true);
    }
    for hit in hits {
        println!("{:.3}  {}", hit.score, hit.path);
        print_copies(&hit);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(kind: Kind, path: &str, line: i64) -> Hit {
        Hit {
            kind,
            score: 0.9,
            path: path.into(),
            line,
            text: String::new(),
            copies: Vec::new(),
            vector: None,
            similar: Vec::new(),
        }
    }

    /// This source file, so there is one to be found on disk.
    fn a_file_that_exists() -> String {
        format!("{}/src/cli/search.rs", env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn json_has_the_d_bus_names_and_the_copies() {
        let path = a_file_that_exists();
        let mut h = hit(Kind::Code, &path, 7);
        h.score = 0.812_34;
        h.text = "fn  a()\n{}".into();
        h.copies = vec!["/h/copy.rs".into()];
        let mut got = serde_json::to_value(Match::of(h).unwrap()).unwrap();
        assert!(got["mtime"].take().as_i64().unwrap() > 0);
        assert_eq!(
            got,
            serde_json::json!({
                "path": path, "kind": "code", "score": 0.8123, "snippet": "fn a() {}",
                "unit": "line", "at": 7, "mtime": null, "copies": ["/h/copy.rs"],
            })
        );
    }

    #[test]
    fn a_file_listed_for_its_filters_has_no_score_in_json() {
        let listed = hit(Kind::Text, &a_file_that_exists(), Hit::WHOLE_FILE);
        assert_eq!(Match::of(listed).unwrap().score, None);
    }

    #[test]
    fn a_file_gone_since_it_was_indexed_is_not_in_json() {
        assert!(Match::of(hit(Kind::Text, "/nonexistent/gone.md", 1)).is_none());
    }

    #[test]
    fn a_query_with_filters_or_for_code_finds_no_names() {
        let dir = crate::index::test_support::Scratch::new("cli-names");
        let db = dir.db();
        std::fs::write(dir.join("lease.xyz"), "x").unwrap();
        let mut formats = vinosearch_shared::config::Formats::default();
        formats.names.enabled = Some(true);
        let types = index::FileTypes::new(&formats).unwrap();
        index::names::note_changed(&db, &dir.join("lease.xyz"), &types).unwrap();
        let found = |q: &str| names_for(&db, &index::Query::parse(q), 5).unwrap().len();
        assert_eq!(found("lease"), 1);
        assert_eq!(found("code: lease"), 0);
        assert_eq!(found("lease over 5 mb"), 0);
    }

    #[test]
    fn text_and_code_are_placed_by_line() {
        assert_eq!(place_in_file(&hit(Kind::Text, "/h/notes.md", 12)), ":12");
        assert_eq!(place_in_file(&hit(Kind::Code, "/h/main.rs", 7)), ":7");
    }

    #[test]
    fn a_document_is_placed_by_its_own_unit() {
        assert_eq!(
            place_in_file(&hit(Kind::Document, "/h/tax.pdf", 3)),
            ", page 3"
        );
        assert_eq!(
            place_in_file(&hit(Kind::Document, "/h/budget.csv", 40)),
            ", row 40"
        );
    }

    #[test]
    fn text_read_from_a_picture_has_no_place() {
        assert_eq!(
            place_in_file(&hit(Kind::Document, "/h/screenshot.png", 1)),
            " (text in the image)"
        );
    }

    #[test]
    fn a_session_names_the_part_that_matched() {
        let transcript = hit(Kind::Session, "/h/talk.vwsession", 5);
        assert_eq!(place_in_file(&transcript), ", transcript:5");
        let summary_line = session::SUMMARY_LINES as i64 + 2;
        let summary = hit(Kind::Session, "/h/talk.vwsession", summary_line);
        assert_eq!(place_in_file(&summary), ", summary:2");
    }

    #[test]
    fn media_is_placed_by_time_on_the_track_that_matched() {
        let heard = hit(Kind::Media, "/h/film.mkv", 245);
        assert_eq!(place_in_file(&heard), ", heard at 04:05");
        let seen = hit(Kind::Media, "/h/film.mkv", media::FRAME_LINES as i64 + 3725);
        assert_eq!(place_in_file(&seen), ", seen at 1:02:05");
    }
}
