//! The full-text search index: an SQLite FTS5 table, `messages_fts`, over
//! each message's subject, sender, To and Cc, body text and attachment
//! names, with one index row per `messages` row (same rowid).
//!
//! Design:
//! - **Triggers keep it in step**, not Rust code. They live in the database,
//!   so an older NightPost (or another process) writing messages keeps the
//!   index right too. Older copies never look at the table, so nothing
//!   breaks for them.
//! - **It holds its own copy of the text** rather than pointing at
//!   `messages` ("external content"). That costs disk (about the size of
//!   the body text again), but a row missing from the index can never
//!   corrupt it, so the index can be filled in the background after it's
//!   created, while sync goes on writing. And `snippet()` works, which a
//!   contentless index can't do.
//! - **Tokens fold case and accents** for every language
//!   (`unicode61 remove_diacritics 2`), and a prefix index (`prefix='2 3'`)
//!   makes search-as-you-type quick: "inv" finds "invoice".
//! - **Ranking** is `bm25()`, weighting the subject and sender above the
//!   body, blended with age (see [`RANK`]).
//!
//! Changing the columns or tokenizer later means a new table name, since
//! older copies' triggers write to this one.

use super::*;

/// The index, and the triggers that keep it matching `messages`. Run on
/// every open; each statement does nothing if its object is already there.
///
/// The insert trigger first removes any row with the same id: messages
/// ids can be reused, and a stale row would make the insert fail (and with
/// it, the sync that saved the message). Attachment names come from the
/// JSON list; `json_tree` and the `json_valid` guard mean a malformed list
/// is skipped instead of failing the write.
pub(super) const SCHEMA: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    subject, sender, recipients, body, attachments,
    tokenize = 'unicode61 remove_diacritics 2',
    prefix = '2 3'
);
CREATE TRIGGER IF NOT EXISTS messages_fts_insert AFTER INSERT ON messages BEGIN
    DELETE FROM messages_fts WHERE rowid = NEW.id;
    INSERT INTO messages_fts (rowid, subject, sender, recipients, body, attachments)
    VALUES (NEW.id, NEW.subject, NEW.from_name || ' ' || NEW.from_email, NEW.to_json || ' ' || NEW.cc_json, NEW.body_text,
            (SELECT group_concat(a.value, ' ') FROM json_tree(CASE WHEN json_valid(NEW.attachments) THEN NEW.attachments ELSE '[]' END) a
             WHERE a.key = 'filename' AND a.type = 'text'));
END;
CREATE TRIGGER IF NOT EXISTS messages_fts_delete AFTER DELETE ON messages BEGIN
    DELETE FROM messages_fts WHERE rowid = OLD.id;
END;
CREATE TRIGGER IF NOT EXISTS messages_fts_update
AFTER UPDATE OF subject, from_name, from_email, to_json, cc_json, body_text, attachments ON messages BEGIN
    DELETE FROM messages_fts WHERE rowid = OLD.id;
    INSERT INTO messages_fts (rowid, subject, sender, recipients, body, attachments)
    VALUES (NEW.id, NEW.subject, NEW.from_name || ' ' || NEW.from_email, NEW.to_json || ' ' || NEW.cc_json, NEW.body_text,
            (SELECT group_concat(a.value, ' ') FROM json_tree(CASE WHEN json_valid(NEW.attachments) THEN NEW.attachments ELSE '[]' END) a
             WHERE a.key = 'filename' AND a.type = 'text'));
END;
"#;

/// The messages matching a search, joined to `messages m` as `hit`, with
/// `hit.bm`, their `bm25()` score (negative; lower is better). A subject
/// match counts ten times a body match, the sender five, attachment names
/// three, To and Cc twice. `?` is the match expression.
pub(super) const HITS: &str = " JOIN (SELECT rowid AS id, bm25(messages_fts, 10.0, 5.0, 2.0, 1.0, 3.0) AS bm
                                FROM messages_fts WHERE messages_fts MATCH ?) hit ON hit.id = m.id ";

/// How a search's results are ordered, best first: the `bm25()` score
/// shrinks towards zero with age, to half after a year, so a strong old
/// match still beats a weak new one, but a fresh match wins a tie. `?` is
/// now, in seconds; a date in the future counts as today.
pub(super) const RANK: &str = "hit.bm / (1.0 + MAX(0, ? - m.date) / 31536000.0)";

/// How many messages [`Store::index_for_search`] indexes per transaction,
/// so sync's writes can slip in between.
const BATCH: i64 = 500;

impl Store {
    /// Add every message the search index lacks: those saved before the
    /// index existed. Returns how many were added. Blocking, and a few
    /// seconds on a large database the first time, so run it off the UI
    /// thread ([`index_in_background`]); later calls find nothing to do.
    pub fn index_for_search(&self) -> Result<usize> {
        let mut total = 0;
        loop {
            // The check and the insert are one statement, so a message
            // the trigger indexes meanwhile isn't added twice.
            let n = self.conn.execute(
                "INSERT INTO messages_fts (rowid, subject, sender, recipients, body, attachments)
                 SELECT m.id, m.subject, m.from_name || ' ' || m.from_email, m.to_json || ' ' || m.cc_json, m.body_text,
                        (SELECT group_concat(a.value, ' ') FROM json_tree(CASE WHEN json_valid(m.attachments) THEN m.attachments ELSE '[]' END) a
                         WHERE a.key = 'filename' AND a.type = 'text')
                 FROM messages m WHERE m.id NOT IN (SELECT rowid FROM messages_fts) LIMIT ?1",
                [BATCH],
            )?;
            total += n;
            if (n as i64) < BATCH {
                return Ok(total);
            }
        }
    }

    /// The part of each message's body around the words that matched, on
    /// one line, with where those words are in it ([`marked`]), by message
    /// id; messages whose body didn't match are left out. `fts` is the
    /// search's match expression (`filter.rs`).
    pub(super) fn hit_snippets(&self, fts: &str, messages: &[i64]) -> Result<HashMap<i64, Marked>> {
        // One pass over the matches, keeping only these messages: asking
        // for each by rowid walks the whole match list every time (seconds
        // for a common word over 100,000 messages). The `+` stops SQLite
        // handing the rowid test to FTS5, which would do just that.
        // Column 3 is the body; the subject is shown on the row anyway.
        let mut st = self.conn.prepare_cached(
            "SELECT rowid, snippet(messages_fts, 3, char(1), char(2), '…', 16) FROM messages_fts
             WHERE messages_fts MATCH ?1 AND +rowid IN (SELECT value FROM json_each(?2))",
        )?;
        let ids = serde_json::to_string(messages)?;
        let rows = st.query_map(params![fts, ids], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = HashMap::new();
        for row in rows {
            let (id, snippet) = row?;
            // FTS5 gives the body's opening words when only another column
            // matched; the start marker (char 1) says whether the body did.
            if snippet.contains(START) {
                out.insert(id, marked(&snippet));
            }
        }
        Ok(out)
    }
}

/// A snippet's text and where the matched words are in it ([`marked`]).
pub(super) type Marked = (String, Vec<std::ops::Range<usize>>);

/// What FTS5's `snippet()` puts before and after each matching word.
const START: char = '\u{1}';
const END: char = '\u{2}';

/// A snippet with its markers taken out and its spaces and line breaks
/// made single spaces, and the byte ranges of the marked words in that.
/// The email's own text could hold a marker character too; an unpaired
/// one is dropped, so the worst it can do is mark the wrong words.
fn marked(snippet: &str) -> Marked {
    let mut text = String::with_capacity(snippet.len());
    let mut hits = Vec::new();
    let mut open: Option<usize> = None;
    let mut space = false;
    for c in snippet.chars() {
        match c {
            START => open = open.or(Some(text.len() + usize::from(space && !text.is_empty()))),
            END => {
                if let Some(start) = open.take() {
                    if start < text.len() {
                        hits.push(start..text.len());
                    }
                }
            }
            c if c.is_whitespace() => space = true,
            c => {
                if space && !text.is_empty() {
                    text.push(' ');
                }
                space = false;
                text.push(c);
            }
        }
    }
    (text, hits)
}

/// Fill the search index on a thread of its own, from a new connection
/// to the database at `path`. Errors are logged, not shown: search still
/// works on what's indexed, and the next launch tries again.
pub fn index_in_background(path: PathBuf) {
    let spawned = std::thread::Builder::new().name("search-index".into()).spawn(move || {
        let started = std::time::Instant::now();
        match Store::open(&path).and_then(|s| s.index_for_search()) {
            Ok(0) => {}
            Ok(n) => log::info!("search: indexed {n} messages in {:.1} s", started.elapsed().as_secs_f64()),
            Err(e) => log::warn!("search: couldn't index older mail: {e:#}"),
        }
    });
    if let Err(e) = spawned {
        log::warn!("search: couldn't start indexing: {e}");
    }
}

/// Search words as an FTS5 query term: their tokens as a phrase, the
/// last one a prefix if `prefix` ("inv" finds "invoice"), limited to
/// `column` if given. `None` for words with nothing to search for, such
/// as "!!!". The words are quoted, so FTS5's own syntax (`AND`, `*`, `:`,
/// brackets) in them is searched as text, never run.
pub(super) fn term(words: &str, column: Option<&str>, prefix: bool) -> Option<String> {
    if !words.chars().any(char::is_alphanumeric) {
        return None;
    }
    let phrase = format!("\"{}\"{}", words.replace('"', "\"\""), if prefix { "*" } else { "" });
    Some(match column {
        Some(c) => format!("{c} : {phrase}"),
        None => phrase,
    })
}

mod filter;
pub(super) use filter::Search;

#[cfg(test)]
mod tests;
