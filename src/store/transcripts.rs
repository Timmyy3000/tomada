//! What was heard in a project's media: the words of each file, piece by
//! piece as they were found, in an optional table beside the history. No
//! part of the history, and an older engine passes it by.

use rusqlite::{params, Connection, OptionalExtension};

use super::db;
use crate::contract::Result;
use crate::speech::words::Word;

const TABLE: &str = "CREATE TABLE IF NOT EXISTS transcripts (media TEXT NOT NULL, recipe TEXT NOT NULL, first INTEGER NOT NULL, until INTEGER NOT NULL, last INTEGER NOT NULL, words TEXT NOT NULL, PRIMARY KEY (media, recipe, first))";

/// The words of a file, on 16 kHz samples from its first.
#[derive(Default, Debug)]
pub struct Kept {
    pub words: Vec<Word>,
    /// Heard up to here, and whether that is the end of the file.
    pub until: i64,
    pub done: bool,
}

/// What is kept of a file, as far as its pieces follow one another. A table
/// or a row that does not read as one is as good as none.
pub fn of(conn: &Connection, media: &str, recipe: &str) -> Kept {
    let mut kept = Kept::default();
    let Ok(mut q) = conn.prepare("SELECT first, until, last, words FROM transcripts WHERE media = ?1 AND recipe = ?2 ORDER BY first") else {
        return kept;
    };
    let rows = q.query_map([media, recipe], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, bool>(2)?, r.get::<_, String>(3)?)));
    for (first, until, last, words) in rows.into_iter().flatten().flatten() {
        let Ok(words) = serde_json::from_str::<Vec<(String, usize, usize, f32)>>(&words) else { break };
        if first != kept.until || until < first || kept.done {
            break;
        }
        kept.words.extend(words.into_iter().map(|(text, start, end, sure)| Word { text, start, end, sure }));
        (kept.until, kept.done) = (until, last);
    }
    kept
}

/// Keeps a piece, `first .. until`. What another recipe heard in the file goes.
pub fn keep(conn: &Connection, media: &str, recipe: &str, (first, until, last): (i64, i64, bool), words: &[Word]) -> Result<()> {
    let words: Vec<(&str, usize, usize, f32)> = words.iter().map(|w| (w.text.as_str(), w.start, w.end, (w.sure * 1000.0).round() / 1000.0)).collect();
    conn.execute_batch(TABLE).map_err(db)?;
    conn.execute("DELETE FROM transcripts WHERE media = ?1 AND recipe != ?2", [media, recipe]).map_err(db)?;
    conn.execute(
        "INSERT OR REPLACE INTO transcripts VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![media, recipe, first, until, last, serde_json::to_string(&words).expect("words serialise")],
    )
    .map_err(db)?;
    Ok(())
}

/// Says of a file that its last piece is its end.
pub fn finish(conn: &Connection, media: &str, recipe: &str) -> Result<()> {
    let last: Option<i64> = conn.query_row("SELECT max(first) FROM transcripts WHERE media = ?1 AND recipe = ?2", [media, recipe], |r| r.get(0)).optional().map_err(db)?.flatten();
    conn.execute("UPDATE transcripts SET last = 1 WHERE media = ?1 AND recipe = ?2 AND first = ?3", params![media, recipe, last]).map_err(db)?;
    Ok(())
}
