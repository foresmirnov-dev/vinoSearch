//! Searches made in the search window: the newest [`KEEP`], and those saved,
//! which stay until removed. Each has its query and the window's filters, not
//! its results, so "pdfs from this week" moves with the week. Kept in
//! `index.sqlite`, as `index::opened` is: past queries say a lot about what is
//! in the files, so they are encrypted with them.

use anyhow::Result;
use rusqlite::{Connection, params};

/// Searches remembered at most, not counting saved ones.
pub const KEEP: i64 = 50;

/// A query, the window's filters as it wrote them, and whether it is saved.
pub type Past = (String, String, bool);

pub fn create(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS searches (
             query TEXT PRIMARY KEY,
             filters TEXT NOT NULL,
             saved INTEGER NOT NULL,
             nth INTEGER NOT NULL
         ) WITHOUT ROWID;",
    )?;
    Ok(())
}

/// The place after every other. Not the time: two in a second need an order.
const NEXT: &str = "(SELECT coalesce(max(nth), 0) + 1 FROM searches)";

/// `query` was searched for. A saved one stays as it was saved (pinned by
/// `tests::searching_for_a_saved_one_leaves_it_as_saved`).
pub fn remember(conn: &Connection, query: &str, filters: &str) -> Result<()> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(());
    }
    conn.execute(
        &format!(
            "INSERT INTO searches (query, filters, saved, nth) VALUES (?1, ?2, 0, {NEXT})
             ON CONFLICT (query) DO UPDATE SET filters = excluded.filters, nth = excluded.nth
             WHERE NOT saved"
        ),
        params![query, filters],
    )?;
    drop_the_oldest(conn)
}

fn drop_the_oldest(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM searches WHERE NOT saved AND query NOT IN
             (SELECT query FROM searches WHERE NOT saved ORDER BY nth DESC LIMIT ?1)",
        [KEEP],
    )?;
    Ok(())
}

pub fn save(conn: &Connection, query: &str, filters: &str) -> Result<()> {
    let query = query.trim();
    anyhow::ensure!(!query.is_empty(), "there is no search to save");
    conn.execute(
        &format!(
            "INSERT INTO searches (query, filters, saved, nth) VALUES (?1, ?2, 1, {NEXT})
             ON CONFLICT (query) DO UPDATE SET filters = excluded.filters, saved = 1,
                 nth = CASE WHEN saved THEN nth ELSE excluded.nth END"
        ),
        params![query, filters],
    )?;
    Ok(())
}

/// Back among the recent ones, as the newest.
pub fn unsave(conn: &Connection, query: &str) -> Result<()> {
    conn.execute(
        &format!("UPDATE searches SET saved = 0, nth = {NEXT} WHERE query = ?1 AND saved"),
        [query.trim()],
    )?;
    drop_the_oldest(conn)
}

pub fn forget(conn: &Connection, query: &str) -> Result<()> {
    conn.execute("DELETE FROM searches WHERE query = ?1", [query.trim()])?;
    Ok(())
}

/// Forgets all but the saved ones, for the setting turned off. Writes only
/// when there is something to forget.
pub fn forget_recent(conn: &Connection) -> Result<()> {
    let any: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM searches WHERE NOT saved)",
        [],
        |r| r.get(0),
    )?;
    if any {
        conn.execute("DELETE FROM searches WHERE NOT saved", [])?;
    }
    Ok(())
}

/// Saved ones, then recent ones, each newest first.
pub fn all(conn: &Connection) -> Result<Vec<Past>> {
    let mut stmt =
        conn.prepare("SELECT query, filters, saved FROM searches ORDER BY saved DESC, nth DESC")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::test_support::Scratch;

    fn past(conn: &Connection) -> Vec<Past> {
        all(conn).unwrap()
    }

    fn entry(query: &str, filters: &str, saved: bool) -> Past {
        (query.to_owned(), filters.to_owned(), saved)
    }

    #[test]
    fn the_newest_comes_first_and_a_repeat_is_listed_once() {
        let dir = Scratch::new("searches-order");
        let conn = dir.db();
        for (query, filters) in [
            ("tents", ""),
            ("boats", ""),
            (" tents ", "images"),
            (" ", ""),
        ] {
            remember(&conn, query, filters).unwrap();
        }
        assert_eq!(
            past(&conn),
            [entry("tents", "images", false), entry("boats", "", false)]
        );
    }

    #[test]
    fn saved_ones_come_first_and_outlast_newer_searches() {
        let dir = Scratch::new("searches-saved");
        let conn = dir.db();
        remember(&conn, "tents", "").unwrap();
        save(&conn, "tents", "images").unwrap();
        for i in 0..KEEP + 5 {
            remember(&conn, &format!("search {i}"), "").unwrap();
        }
        let past = past(&conn);
        assert_eq!(past.len() as i64, KEEP + 1);
        assert_eq!(past[0], entry("tents", "images", true));
        assert_eq!(past[1].0, format!("search {}", KEEP + 4));
        assert_eq!(past.last().unwrap().0, "search 5");
    }

    #[test]
    fn searching_for_a_saved_one_leaves_it_as_saved() {
        let dir = Scratch::new("searches-resaved");
        let conn = dir.db();
        save(&conn, "tents", "images").unwrap();
        save(&conn, "boats", "").unwrap();
        remember(&conn, "tents", "").unwrap();
        assert_eq!(
            past(&conn),
            [entry("boats", "", true), entry("tents", "images", true)]
        );
        save(&conn, "tents", "pdfs").unwrap();
        assert_eq!(past(&conn)[1], entry("tents", "pdfs", true));
    }

    #[test]
    fn one_no_longer_saved_is_the_newest_recent_one() {
        let dir = Scratch::new("searches-unsaved");
        let conn = dir.db();
        save(&conn, "tents", "").unwrap();
        remember(&conn, "boats", "").unwrap();
        unsave(&conn, "tents").unwrap();
        assert_eq!(
            past(&conn),
            [entry("tents", "", false), entry("boats", "", false)]
        );
    }

    #[test]
    fn forgetting_the_recent_ones_keeps_the_saved() {
        let dir = Scratch::new("searches-forget");
        let conn = dir.db();
        for query in ["tents", "boats", "stoves"] {
            remember(&conn, query, "").unwrap();
        }
        save(&conn, "maps", "").unwrap();
        forget(&conn, "boats").unwrap();
        assert_eq!(past(&conn).len(), 3);
        forget_recent(&conn).unwrap();
        forget_recent(&conn).unwrap();
        assert_eq!(past(&conn), [entry("maps", "", true)]);
        forget(&conn, "maps").unwrap();
        assert!(past(&conn).is_empty());
    }

    #[test]
    fn nothing_is_not_a_search_to_save() {
        let dir = Scratch::new("searches-empty");
        assert!(save(&dir.db(), " ", "").is_err());
    }
}
