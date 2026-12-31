//! Files found by name alone (#330): those in the indexed folders whose
//! contents aren't indexed. Kept by the check of each root and the watcher,
//! with no model. A file indexed since its name was noted is left out of the
//! answers and its row goes at the next check.

use super::filter::Sql;
use super::words::{expression, fold_yo};
use super::{FileTypes, Kind, Query, Under, stamp_of};
use anyhow::Result;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

type Stamp = (i64, i64);

pub(super) fn create(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS names (
             id INTEGER PRIMARY KEY,
             path TEXT NOT NULL UNIQUE,
             mtime INTEGER NOT NULL,
             size INTEGER NOT NULL
         );
         CREATE VIRTUAL TABLE IF NOT EXISTS name_words USING fts5(
             name, content = '', contentless_delete = 1,
             tokenize = 'unicode61 remove_diacritics 2'
         );
         CREATE TRIGGER IF NOT EXISTS name_words_delete AFTER DELETE ON names
         BEGIN DELETE FROM name_words WHERE rowid = OLD.id; END;",
    )?;
    Ok(())
}

fn note(conn: &Connection, path: &str, (mtime, size): Stamp) -> Result<()> {
    drop_path(conn, path)?;
    conn.prepare_cached("INSERT INTO names (path, mtime, size) VALUES (?1, ?2, ?3)")?
        .execute(params![path, mtime, size])?;
    let name = path.rsplit('/').next().unwrap_or(path);
    conn.prepare_cached("INSERT INTO name_words (rowid, name) VALUES (?1, ?2)")?
        .execute(params![conn.last_insert_rowid(), fold_yo(name)])?;
    Ok(())
}

fn drop_path(conn: &Connection, path: &str) -> Result<()> {
    conn.prepare_cached("DELETE FROM names WHERE path = ?1")?
        .execute([path])?;
    Ok(())
}

/// Forgets `path` and everything under it.
pub(super) fn remove(conn: &Connection, path: &Path) -> Result<()> {
    let under = Under::new(path);
    conn.execute(
        "DELETE FROM names WHERE path = ?1 OR (path >= ?2 AND path < ?3)",
        params![path.to_string_lossy(), under.from, under.to],
    )?;
    Ok(())
}

/// Forgets every name under `root` that `keeps` doesn't.
pub(super) fn retain_under(
    conn: &Connection,
    root: &Path,
    keeps: impl Fn(&Path) -> bool,
) -> Result<()> {
    for path in stamps_under(conn, root)?.keys() {
        if !keeps(Path::new(path)) {
            drop_path(conn, path)?;
        }
    }
    Ok(())
}

/// Forgets every name. Returns how many there were.
pub(super) fn clear(conn: &Connection) -> Result<usize> {
    Ok(conn.execute("DELETE FROM names WHERE true", [])?)
}

fn stamps_under(conn: &Connection, root: &Path) -> Result<HashMap<String, Stamp>> {
    let under = Under::new(root);
    let mut stmt =
        conn.prepare("SELECT path, mtime, size FROM names WHERE path >= ?1 AND path < ?2")?;
    let rows = stmt.query_map([under.from, under.to], |r| {
        Ok((r.get(0)?, (r.get(1)?, r.get(2)?)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// One walk of a root, comparing the names kept with the files there.
pub(super) struct Check<'a> {
    types: &'a FileTypes,
    known: HashMap<String, Stamp>,
    changed: Vec<(String, Stamp)>,
}

impl<'a> Check<'a> {
    /// None while names aren't kept.
    pub(super) fn of(conn: &Connection, root: &Path, types: &'a FileTypes) -> Result<Option<Self>> {
        if !types.names {
            return Ok(None);
        }
        Ok(Some(Check {
            types,
            known: stamps_under(conn, root)?,
            changed: Vec::new(),
        }))
    }

    /// A file whose contents aren't indexed.
    pub(super) fn saw(&mut self, entry: &walkdir::DirEntry) {
        if !self.types.keeps_name(entry.path()) {
            return;
        }
        let (Some(path), Some(stamp)) = (
            entry.path().to_str(),
            entry.metadata().ok().as_ref().and_then(stamp_of),
        ) else {
            return;
        };
        if self.known.remove(path) != Some(stamp) {
            self.changed.push((path.to_owned(), stamp));
        }
    }

    pub(super) fn finish(self, conn: &Connection) -> Result<()> {
        if self.known.is_empty() && self.changed.is_empty() {
            return Ok(());
        }
        let tx = conn.unchecked_transaction()?;
        for gone in self.known.keys() {
            drop_path(&tx, gone)?;
        }
        for (path, stamp) in &self.changed {
            note(&tx, path, *stamp)?;
        }
        Ok(tx.commit()?)
    }
}

/// Notes one file that changed, if it is found by its name.
pub fn note_changed(conn: &Connection, path: &Path, types: &FileTypes) -> Result<()> {
    let (Some(key), Ok(meta)) = (path.to_str(), fs::symlink_metadata(path)) else {
        return Ok(());
    };
    let by_content = types
        .kind(path)
        .is_some_and(|k| meta.len() <= k.max_bytes(path));
    if !meta.is_file() || by_content || !types.keeps_name(path) {
        return Ok(());
    }
    let Some(stamp) = stamp_of(&meta) else {
        return Ok(());
    };
    let tx = conn.unchecked_transaction()?;
    note(&tx, key, stamp)?;
    Ok(tx.commit()?)
}

/// Whether `path` is a file found by its name.
pub fn has(conn: &Connection, path: &str) -> Result<bool> {
    Ok(conn
        .query_row("SELECT 1 FROM names WHERE path = ?1", [path], |_| Ok(()))
        .optional()?
        .is_some())
}

#[derive(Debug, PartialEq)]
pub struct Named {
    pub path: String,
    /// Unix seconds.
    pub mtime: i64,
}

/// The names as the `files f` a filter's clauses ask about. With no `id` or
/// `sha256`, what is only known of an indexed file, as a camera or a length,
/// holds for none (pinned by
/// `tests::a_filter_on_what_only_an_index_knows_finds_no_names`).
const AS_FILES: &str =
    "(SELECT id AS name_id, NULL AS id, NULL AS sha256, path, mtime, size FROM names) f";

/// The files `query` finds by name, at most `limit`, less those gone: every
/// word in the name, each from its start ("inv" finds `invoice.zip`), best
/// first; newest first for filters alone. None for code.
pub fn find(conn: &Connection, query: &Query, limit: usize) -> Result<Vec<Named>> {
    if query.kinds.contains(&Kind::Code) {
        return Ok(Vec::new());
    }
    let mut sql = format!("SELECT f.path, f.mtime FROM {AS_FILES}");
    let mut values: Vec<Value> = Vec::new();
    let order = if query.lists_files() {
        sql.push_str(" WHERE TRUE");
        "f.mtime DESC, f.path"
    } else {
        let Some(words) = expression(&query.text) else {
            return Ok(Vec::new());
        };
        let starts: Vec<String> = words.terms.iter().map(|t| format!("{t}*")).collect();
        sql.push_str(" JOIN name_words w ON w.rowid = f.name_id WHERE name_words MATCH ?");
        values.push(starts.join(" ").into());
        "w.rank, f.mtime DESC"
    };
    for Sql { clause, value } in query.filter.sql() {
        sql.push_str(&format!(" AND {clause}"));
        values.push(value);
    }
    sql.push_str(&format!(
        " AND NOT EXISTS (SELECT 1 FROM files g WHERE g.path = f.path) ORDER BY {order}"
    ));
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(values))?;
    let mut found = Vec::new();
    while found.len() < limit {
        let Some(row) = rows.next()? else { break };
        let file = Named {
            path: row.get(0)?,
            mtime: row.get(1)?,
        };
        let path = Path::new(&file.path);
        if query.filter.takes_name(path) && path.exists() {
            found.push(file);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::Scratch;
    use super::super::{add_root, forget, purge, purge_types, remove, stale};
    use super::*;
    use crate::config::{Config, Excludes, Formats};

    fn types(names: bool) -> FileTypes {
        let mut formats = Formats::default();
        formats.names.enabled = Some(names);
        FileTypes::new(&formats).unwrap()
    }

    /// A folder with a file indexed by its contents and two that aren't.
    fn home() -> (Scratch, Connection) {
        let dir = Scratch::new("names");
        let db = dir.db();
        fs::create_dir_all(dir.join("home/old")).unwrap();
        for file in ["notes.md", "lease-2024.pdf", "old/scene.blend"] {
            fs::write(dir.join("home").join(file), "x").unwrap();
        }
        (dir, db)
    }

    fn check(dir: &Scratch, db: &Connection, types: &FileTypes) {
        stale(db, &dir.join("home"), &Excludes::default(), types).unwrap();
    }

    fn found(dir: &Scratch, db: &Connection, query: &str) -> Vec<String> {
        let home = format!("{}/", dir.join("home").display());
        let query = Query::parse_for(db, query).unwrap();
        let paths = find(db, &query, 10).unwrap();
        paths.iter().map(|n| n.path.replace(&home, "")).collect()
    }

    #[test]
    fn a_file_whose_contents_arent_indexed_is_found_by_its_name() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        assert_eq!(found(&dir, &db, "lease 2024"), ["lease-2024.pdf"]);
        assert_eq!(found(&dir, &db, "SCENE"), ["old/scene.blend"]);
        assert_eq!(found(&dir, &db, "lea"), ["lease-2024.pdf"]);
    }

    #[test]
    fn every_word_has_to_be_in_the_name() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        assert!(found(&dir, &db, "the lease for the flat").is_empty());
    }

    /// Files of these sizes and ages in days, found by name.
    fn sized(files: &[(&str, u64, u64)]) -> (Scratch, Connection) {
        let dir = Scratch::new("names-sized");
        let db = dir.db();
        for (file, size, days) in files {
            let path = dir.join("home").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let file = fs::File::create(path).unwrap();
            file.set_len(*size).unwrap();
            let age = std::time::Duration::from_secs(days * 86_400);
            file.set_modified(std::time::SystemTime::now() - age)
                .unwrap();
        }
        add_root(&db, &dir.join("home")).unwrap();
        check(&dir, &db, &types(true));
        (dir, db)
    }

    #[test]
    fn a_name_is_held_to_the_size_date_and_folder_asked_for() {
        let (dir, db) = sized(&[
            ("lease-big.zip", 9_000_000, 400),
            ("Old/lease-small.zip", 10, 1),
        ]);
        let found = |q: &str| found(&dir, &db, q);
        assert_eq!(found("lease over 5 mb"), ["lease-big.zip"]);
        assert_eq!(found("lease from last week"), ["Old/lease-small.zip"]);
        assert_eq!(found("lease older than 1 year"), ["lease-big.zip"]);
        assert_eq!(found("lease in old"), ["Old/lease-small.zip"]);
    }

    #[test]
    fn filters_alone_list_names_newest_first() {
        let (dir, db) = sized(&[
            ("a.zip", 9_000_000, 3),
            ("b.blend", 9_000_000, 1),
            ("c.zip", 10, 2),
        ]);
        assert_eq!(found(&dir, &db, "files over 5 mb"), ["b.blend", "a.zip"]);
    }

    #[test]
    fn a_type_that_is_off_is_found_by_its_type() {
        let (dir, db) = sized(&[
            ("trip.mp4", 10, 1),
            ("trip.jpg", 10, 2),
            ("trip.pdf", 10, 3),
            ("trip.zip", 10, 4),
        ]);
        let found = |q: &str| found(&dir, &db, q);
        assert_eq!(found("videos under 5 mb"), ["trip.mp4"]);
        assert_eq!(found("photos under 5 mb"), ["trip.jpg"]);
        assert_eq!(found("pdfs about trip"), ["trip.pdf"]);
        assert_eq!(
            found("files under 5 mb except photos"),
            ["trip.mp4", "trip.pdf", "trip.zip"]
        );
    }

    #[test]
    fn a_filter_on_what_only_an_index_knows_finds_no_names() {
        let (dir, db) = sized(&[("trip.mp4", 10, 1), ("trip.jpg", 10, 1)]);
        for query in [
            "videos longer than 1 minute",
            "videos shorter than 1 hour",
            "photos under 2 mp",
            "photos taken last week",
        ] {
            assert!(!Query::parse(query).filter.is_empty(), "{query}");
            assert!(found(&dir, &db, query).is_empty(), "{query}");
        }
    }

    #[test]
    fn a_code_query_finds_no_names() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        assert!(found(&dir, &db, "code: lease").is_empty());
    }

    #[test]
    fn a_file_indexed_by_its_contents_is_not_listed_by_name() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        assert!(found(&dir, &db, "notes").is_empty());
    }

    #[test]
    fn only_a_file_found_by_name_can_be_opened_as_one() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        let kept = |file: &str| has(&db, dir.join("home").join(file).to_str().unwrap()).unwrap();
        assert!(kept("lease-2024.pdf"));
        assert!(!kept("notes.md"));
        assert!(!kept("old"));
    }

    #[test]
    fn a_file_indexed_since_its_name_was_noted_is_not_listed() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        db.execute(
            "INSERT INTO files (path, mtime, size) SELECT path, mtime, size FROM names",
            [],
        )
        .unwrap();
        assert!(found(&dir, &db, "lease").is_empty());
    }

    #[test]
    fn no_name_is_kept_while_off() {
        let (dir, db) = home();
        check(&dir, &db, &types(false));
        note_changed(&db, &dir.join("home/lease-2024.pdf"), &types(false)).unwrap();
        assert!(found(&dir, &db, "lease").is_empty());
    }

    #[test]
    fn turning_it_off_forgets_every_name() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        purge_types(&db, &types(false)).unwrap();
        let left: i64 = db
            .query_row(
                "SELECT (SELECT count(*) FROM names) + (SELECT count(*) FROM name_words)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_check_follows_a_rename() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        let home = dir.join("home");
        fs::rename(home.join("lease-2024.pdf"), home.join("contract.pdf")).unwrap();
        check(&dir, &db, &types(true));
        assert!(found(&dir, &db, "lease").is_empty());
        assert_eq!(found(&dir, &db, "contract"), ["contract.pdf"]);
    }

    #[test]
    fn a_new_file_is_found_before_the_next_check() {
        let (dir, db) = home();
        fs::write(dir.join("home/backup.zip"), "x").unwrap();
        note_changed(&db, &dir.join("home/backup.zip"), &types(true)).unwrap();
        note_changed(&db, &dir.join("home/notes.md"), &types(true)).unwrap();
        assert_eq!(found(&dir, &db, "backup"), ["backup.zip"]);
        assert!(found(&dir, &db, "notes").is_empty());
    }

    #[test]
    fn a_deleted_file_is_not_listed_even_before_a_check() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        fs::remove_file(dir.join("home/lease-2024.pdf")).unwrap();
        assert!(found(&dir, &db, "lease").is_empty());
    }

    #[test]
    fn a_folder_removed_or_excluded_takes_its_names() {
        let (dir, db) = home();
        check(&dir, &db, &types(true));
        remove(&db, &dir.join("home/old")).unwrap();
        assert!(found(&dir, &db, "scene").is_empty());
        check(&dir, &db, &types(true));
        let config = Config {
            exclude: vec![dir.join("home/old").display().to_string()],
            ..Config::default()
        };
        purge(&db, &config.excludes().unwrap()).unwrap();
        assert!(found(&dir, &db, "scene").is_empty());
        assert_eq!(found(&dir, &db, "lease"), ["lease-2024.pdf"]);
    }

    #[test]
    fn forgetting_a_root_keeps_the_names_a_root_inside_it_walks() {
        let (dir, db) = home();
        let (outer, inner) = (dir.join("home"), dir.join("home/old"));
        add_root(&db, &outer).unwrap();
        add_root(&db, &inner).unwrap();
        check(&dir, &db, &types(true));
        forget(&db, &outer).unwrap();
        assert!(found(&dir, &db, "lease").is_empty());
        assert_eq!(found(&dir, &db, "scene"), ["old/scene.blend"]);
    }

    #[test]
    fn a_hidden_file_is_not_kept() {
        let (dir, db) = home();
        fs::write(dir.join("home/.netrc"), "x").unwrap();
        check(&dir, &db, &types(true));
        note_changed(&db, &dir.join("home/.netrc"), &types(true)).unwrap();
        assert!(found(&dir, &db, "netrc").is_empty());
    }
}
