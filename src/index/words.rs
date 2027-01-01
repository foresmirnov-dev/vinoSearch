//! Exact words: the FTS5 lookup a query's vector score is nudged by.

use rusqlite::{Connection, params};

/// The chunks holding every word of a query, best (bm25) first,
/// looked up once per query for every kind.
pub struct Words {
    pub(super) ids: Vec<i64>,
    /// The query is one identifier-like word (`INV-20431`, `E0502`, `TODO`)
    /// or wholly quoted: exact matches lead instead of nudging.
    pub(super) exact: bool,
    /// Words that matched nothing and were looked up as the nearest words the
    /// index has instead (#274): (as typed, looked up as).
    pub corrected: Vec<(String, String)>,
}

/// Added to the cosine of a chunk holding every word of the query. About the
/// gap between a good result and the next few, so exact words reorder near
/// ties and lift a chunk just under its kind's `min_score` over it, without
/// carrying an unrelated chunk past a related one.
pub(super) const WORDS_BOOST: f32 = 0.05;
/// A word in more chunks than this is no exact string to find, and ranking
/// it costs more than the vectors: bm25 over 2,856 chunks took 14 ms, and
/// "the" (81k of 113k chunks) 250 ms (2026-10-25). Such words are left out of the lookup,
/// and counting up to this stops early.
pub(super) const WORDS_MAX_CHUNKS: usize = 2000;
/// Chunks taken from the word index, across every kind.
const WORDS_TAKE: usize = 200;

impl Words {
    /// None for a query with no words, or only words in too many chunks.
    /// A failed lookup is None too: exact words add to a search, they never
    /// stop one.
    pub fn find(conn: &Connection, query: &str) -> Option<Self> {
        let Expression { terms, exact } = expression(query)?;
        let found = match ranked(conn, &terms) {
            Ok(ids) => ids.map(|ids| Self {
                ids,
                exact,
                corrected: Vec::new(),
            }),
            Err(e) => {
                eprintln!("words {terms:?}: {e}");
                return None;
            }
        };
        if found.as_ref().is_some_and(|w| !w.ids.is_empty()) || exact && quoted(query) {
            return found;
        }
        match corrected(conn, query) {
            Ok(Some(w)) => Some(w),
            Ok(None) => found,
            Err(e) => {
                eprintln!("words {query:?}, correcting: {e}");
                found
            }
        }
    }
}

/// A query as the word index reads it.
pub(super) struct Expression {
    /// Its terms as FTS5 phrases.
    pub(super) terms: Vec<String>,
    /// Whether exact matches should lead.
    pub(super) exact: bool,
}

/// `query`'s terms as FTS5 phrases: every word, or each quoted part. Each is
/// quoted, so no word is read as an operator (AND, NEAR), a column filter
/// (`:`), a prefix (`*`) or a syntax error, and the tokenizer splits it on
/// punctuation as it split the chunks; a term with no letters or digits, an
/// empty phrase, is left out (pinned by
/// `index::tests::no_query_can_break_the_word_lookup`,
/// `index::tests::operators_are_words_like_any_other`).
pub(super) fn expression(query: &str) -> Option<Expression> {
    let query = query.trim();
    let words = terms(query);
    let phrases: Vec<String> = words
        .iter()
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .map(|t| phrase(t))
        .collect();
    if phrases.is_empty() {
        return None;
    }
    Some(Expression {
        terms: phrases,
        exact: quoted(query) || (words.len() == 1 && identifier(query)),
    })
}

fn quoted(query: &str) -> bool {
    query.len() > 1 && query.starts_with('"') && query[1..].find('"') == Some(query.len() - 2)
}

/// Fold Cyrillic `ё`/`Ё` to `е` to match the FTS5 index triggers.
pub(super) fn fold_yo(s: &str) -> String {
    s.replace(['ё', 'Ё'], "е")
}

fn phrase(term: &str) -> String {
    format!("\"{}\"", fold_yo(term).replace('"', "\"\""))
}

/// `query`'s words, a quoted part (to the closing quote or the end) as one.
fn terms(query: &str) -> Vec<&str> {
    let mut terms = Vec::new();
    let mut rest = query;
    while let Some(c) = rest.chars().next() {
        if c.is_whitespace() {
            rest = &rest[c.len_utf8()..];
        } else if c == '"' {
            let body = &rest[1..];
            let end = body.find('"').unwrap_or(body.len());
            terms.push(&body[..end]);
            rest = body.get(end + 1..).unwrap_or("");
        } else {
            let end = rest
                .find(|c: char| c.is_whitespace() || c == '"')
                .unwrap_or(rest.len());
            terms.push(&rest[..end]);
            rest = &rest[end..];
        }
    }
    terms
}

/// A word an embedding has no sense of: one with a digit, inner punctuation
/// (`foo_bar`, `v2.1`, `INV-20431`) or all capitals (`TODO`, `ENOENT`).
fn identifier(word: &str) -> bool {
    let inner = word.trim_matches(|c: char| !c.is_alphanumeric());
    let letters = inner.chars().filter(|c| c.is_alphabetic()).count();
    inner.chars().any(|c| c.is_ascii_digit())
        || inner.contains(|c: char| !c.is_alphanumeric() && c != '\'')
        || (letters >= 2 && !inner.chars().any(char::is_lowercase))
}

/// Chunks holding every term in no more than WORDS_MAX_CHUNKS chunks, best
/// first, at most WORDS_TAKE; None if every term is in more. Without the
/// common ones a long query costs little more than a short one: "how is the
/// NPU driver version checked" took 30 ms with them (2026-10-25).
pub(super) fn ranked(conn: &Connection, terms: &[String]) -> rusqlite::Result<Option<Vec<i64>>> {
    let mut count = conn.prepare(
        "SELECT count(*) FROM (SELECT 1 FROM chunk_words WHERE chunk_words MATCH ?1 LIMIT ?2)",
    )?;
    let mut rare = Vec::new();
    for t in terms {
        let n: i64 = count.query_row(params![t, WORDS_MAX_CHUNKS as i64 + 1], |r| r.get(0))?;
        if n as usize <= WORDS_MAX_CHUNKS {
            rare.push(t.as_str());
        }
    }
    if rare.is_empty() {
        return Ok(None);
    }
    conn.prepare("SELECT rowid FROM chunk_words WHERE chunk_words MATCH ?1 ORDER BY rank LIMIT ?2")?
        .query_map(params![rare.join(" AND "), WORDS_TAKE as i64], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()
        .map(Some)
}

/// A word is corrected only with at least this many letters; shorter ones
/// have too many neighbours. From this many, two edits are allowed.
const CORRECT_FROM: usize = 4;
const TWO_EDITS_FROM: usize = 8;
/// Inflected non-ASCII scripts have dense short neighbours, so require longer
/// words before attempting edit-distance correction (pinned by
/// `index::tests::short_cyrillic_words_are_not_miscorrected_to_unrelated_neighbours`).
const CORRECT_FROM_NON_ASCII: usize = 6;
const TWO_EDITS_FROM_NON_ASCII: usize = 12;
/// Nearest words kept as alternatives, and how much rarer than the most
/// common of them one may be: a word in a tenth as many chunks is mostly a
/// misspelling itself.
const ALTERNATIVES: usize = 3;
const RARER_BY: i64 = 10;

/// `query` with each word that matches no chunk replaced by the nearest words
/// the index does have, then looked up again; None if no word could be replaced.
/// Only plain unquoted words of CORRECT_FROM letters or more are corrected:
/// numbers, identifiers and quoted words are meant as typed (`INV-2043l` isn't
/// turned into some other invoice). Nearest is Damerau-Levenshtein (adjacent
/// swaps count as one edit), one edit for shorter words and two from
/// TWO_EDITS_FROM letters, ties broken by how many chunks hold the word. Candidates
/// share the typed word's first letter, which keeps the scan to one slice of the
/// word list (pinned by `index::tests::a_misspelt_word_finds_the_nearest_word`,
/// `index::tests::numbers_identifiers_and_quoted_words_are_not_corrected`).
fn corrected(conn: &Connection, query: &str) -> rusqlite::Result<Option<Words>> {
    conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS temp.chunk_vocab
         USING fts5vocab(main, 'chunk_words', 'row');",
    )?;
    let mut doc_count = conn.prepare("SELECT doc FROM temp.chunk_vocab WHERE term = ?1")?;
    let mut slice =
        conn.prepare("SELECT term, doc FROM temp.chunk_vocab WHERE term >= ?1 AND term < ?2")?;
    let mut terms = Vec::new();
    let mut corrected = Vec::new();
    for (word, was_quoted) in quoted_terms(query) {
        let char_len = word.chars().count();
        let min_len = if word.is_ascii() {
            CORRECT_FROM
        } else {
            CORRECT_FROM_NON_ASCII
        };
        let plain = !was_quoted
            && char_len >= min_len
            && word.chars().all(char::is_alphabetic)
            && !identifier(word);
        let lower = fold_yo(&word.to_lowercase());
        if !plain || doc_count.exists([&lower])? {
            if word.chars().any(char::is_alphanumeric) {
                terms.push(phrase(word));
            }
            continue;
        }
        let lower_chars = lower.chars().count();
        let two_from = if word.is_ascii() {
            TWO_EDITS_FROM
        } else {
            TWO_EDITS_FROM_NON_ASCII
        };
        let edits = if lower_chars >= two_from { 2 } else { 1 };
        let first = lower.chars().next().expect("CORRECT_FROM letters");
        let after = next_scalar(first);
        let mut near: Vec<(usize, i64, String)> = slice
            .query_map(params![first.to_string(), after.to_string()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?
            .filter_map(Result::ok)
            .filter(|(t, _)| t.chars().count().abs_diff(lower_chars) <= edits)
            .filter_map(|(t, doc)| within(&lower, &t, edits).map(|d| (d, doc, t)))
            .collect();
        let Some(best) = near.iter().map(|(d, ..)| *d).min() else {
            terms.push(phrase(word));
            continue;
        };
        near.retain(|(d, ..)| *d == best);
        near.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
        let most = near[0].1;
        near.retain(|(_, doc, _)| doc * RARER_BY >= most);
        near.truncate(ALTERNATIVES);
        let alternatives: Vec<String> = near.iter().map(|(.., t)| phrase(t)).collect();
        terms.push(format!("({})", alternatives.join(" OR ")));
        corrected.push((
            word.to_owned(),
            near.iter()
                .map(|(.., t)| t.as_str())
                .collect::<Vec<_>>()
                .join(" | "),
        ));
    }
    if corrected.is_empty() {
        return Ok(None);
    }
    Ok(ranked(conn, &terms)?.map(|ids| Words {
        ids,
        exact: false,
        corrected,
    }))
}

/// `query`'s words as `terms` splits them, each with whether it was quoted.
fn quoted_terms(query: &str) -> Vec<(&str, bool)> {
    terms(query)
        .into_iter()
        .map(|t| {
            let at = t.as_ptr() as usize - query.as_ptr() as usize;
            (t, at > 0 && query.as_bytes()[at - 1] == b'"')
        })
        .collect()
}

/// The next valid Unicode scalar value after `c`, skipping the surrogate range.
fn next_scalar(c: char) -> char {
    let n = c as u32 + 1;
    let n = if (0xD800..=0xDFFF).contains(&n) {
        0xE000
    } else {
        n
    };
    char::from_u32(n).unwrap_or(char::MAX)
}

/// The Damerau-Levenshtein distance from `a` to `b` (optimal string
/// alignment: an adjacent swap is one edit) if it is at most `max`. Operates
/// on Unicode scalar values so Cyrillic and accented scripts work too.
fn within(a: &str, b: &str, max: usize) -> Option<usize> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        let mut least = usize::MAX;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = d;
            least = least.min(d);
        }
        if least > max {
            return None;
        }
    }
    let d = rows[a.len()][b.len()];
    (d <= max).then_some(d)
}
