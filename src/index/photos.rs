//! Each indexed image's camera, date taken and size, for the filters. Read
//! from its header as it is indexed, and by `fill_some` for those indexed
//! before.

use super::filter::listed_kind;
use super::{Kind, filter::unix_time};
use crate::extract::photo::{self, Photo};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// Photos `fill_some` reads at once, as a query can be waiting behind it.
const AT_ONCE: usize = 20;
/// The last file `fill_some` has looked at.
const FILLED_TO: &str = "photos.filled_to";

pub fn create(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS photos (
             file_id INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE,
             -- As `camera_words` spells it, or empty.
             camera TEXT NOT NULL,
             -- Unix seconds, the camera's clock taken as this machine's time zone.
             taken INTEGER,
             width INTEGER NOT NULL,
             height INTEGER NOT NULL
         );",
    )?;
    Ok(())
}

/// A camera's name as its words in lowercase, however it was typed:
/// `SONY ILCE-7M3` is "sony ilce 7m3".
pub fn camera_words(name: &str) -> String {
    let words = name.split(|c: char| !c.is_alphanumeric());
    let words: Vec<String> = words
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.join(" ")
}

/// Records what `bytes`, the image at `key`, says of itself.
pub fn note(conn: &Connection, key: &str, bytes: &[u8]) -> Result<()> {
    let Some(photo) = photo::read(bytes) else {
        return Ok(());
    };
    let Photo {
        camera,
        taken,
        width,
        height,
    } = photo;
    conn.execute(
        "INSERT OR REPLACE INTO photos (file_id, camera, taken, width, height)
         SELECT id, ?2, ?3, ?4, ?5 FROM files WHERE path = ?1",
        params![
            key,
            camera_words(&camera),
            taken.map(unix_time),
            width,
            height
        ],
    )?;
    Ok(())
}

/// Reads the headers of some images indexed before this table. False once
/// none are left. Needs no model.
pub fn fill_some(conn: &Connection) -> Result<bool> {
    let filled_to: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [FILLED_TO], |r| {
            r.get(0)
        })
        .optional()?;
    let from: i64 = filled_to.and_then(|id| id.parse().ok()).unwrap_or(0);
    let (images, last) = next_images(conn, from)?;
    let more = images.len() == AT_ONCE;
    if last == from {
        return Ok(false);
    }
    let tx = conn.unchecked_transaction()?;
    for path in &images {
        if let Ok(bytes) = std::fs::read(path) {
            note(&tx, path, &bytes)?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
        params![FILLED_TO, last.to_string()],
    )?;
    tx.commit()?;
    Ok(more)
}

/// The next images after file `from` with no row yet, and the last file looked at.
fn next_images(conn: &Connection, from: i64) -> Result<(Vec<String>, i64)> {
    let mut files = conn.prepare(
        "SELECT id, path FROM files f WHERE id > ?1
           AND NOT EXISTS (SELECT 1 FROM photos p WHERE p.file_id = f.id)
         ORDER BY id",
    )?;
    let mut files = files.query([from])?;
    let mut images = Vec::new();
    let mut last = from;
    while images.len() < AT_ONCE
        && let Some(file) = files.next()?
    {
        last = file.get(0)?;
        let path: String = file.get(1)?;
        if listed_kind(Path::new(&path)) == Kind::Image {
            images.push(path);
        }
    }
    Ok((images, last))
}

/// Every camera in the index, as `camera_words`.
pub fn cameras(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT DISTINCT camera FROM photos WHERE camera != ''")?;
    let names = stmt.query_map([], |r| r.get(0))?;
    Ok(names.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::Scratch;
    use super::*;
    use crate::extract::photo::tests::{exif, jpeg};

    fn add(conn: &Connection, path: &str) {
        conn.execute(
            "INSERT INTO files (path, mtime, size) VALUES (?1, 0, 0)",
            [path],
        )
        .unwrap();
    }

    fn noted(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM photos", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn photos_indexed_before_are_filled_in_a_few_at_a_time_and_once() {
        let dir = Scratch::new("photos-fill");
        let conn = dir.db();
        let exif = exif("Apple", "iPhone 15", "2024:06:15 14:03:22");
        for i in 0..=AT_ONCE {
            let path = dir.join(format!("{i}.jpg"));
            std::fs::write(&path, jpeg(16, 16, &exif)).unwrap();
            add(&conn, path.to_str().unwrap());
        }
        add(&conn, "/notes.md");
        add(&conn, "/gone.jpg");
        assert!(fill_some(&conn).unwrap());
        assert_eq!(noted(&conn), AT_ONCE as i64);
        assert!(!fill_some(&conn).unwrap());
        assert_eq!(noted(&conn), AT_ONCE as i64 + 1);
        assert_eq!(cameras(&conn).unwrap(), ["apple iphone 15"]);

        conn.execute("DELETE FROM photos", []).unwrap();
        assert!(!fill_some(&conn).unwrap());
        assert_eq!(noted(&conn), 0, "files looked at are not read again");
    }

    #[test]
    fn a_photos_row_goes_with_its_file() {
        let dir = Scratch::new("photos-gone");
        let conn = dir.db();
        add(&conn, "/a.jpg");
        note(&conn, "/a.jpg", &jpeg(16, 16, &[])).unwrap();
        assert_eq!(noted(&conn), 1);
        super::super::remove(&conn, Path::new("/a.jpg")).unwrap();
        assert_eq!(noted(&conn), 0);
    }

    #[test]
    fn a_camera_is_its_words_however_it_is_typed() {
        assert_eq!(camera_words("SONY ILCE-7M3"), "sony ilce 7m3");
        assert_eq!(camera_words("  "), "");
    }
}
