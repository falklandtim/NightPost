//! A parsed search ([`crate::search::Query`]) as SQL for the conversation
//! list: `WHERE` words over `messages m` (joined to its folder `f`), plus
//! one full-text match expression for the index.
//!
//! Design: the query's top level is a list of conditions that must all
//! hold. Those made only of words (`invoice`, `from:anna`, `a OR b`) are
//! joined into one FTS5 match, which both narrows the list quickly and
//! ranks it (`HITS`, `RANK`). Everything else becomes SQL; words inside it
//! (under `-`, or in an `OR` with a flag) become a subquery on the index.
//! A whole address (`from:bob@example.com`) does both: the index splits
//! addresses into words, so it narrows, then SQL checks the exact address.
//! Values always go in as `?` arguments, never into the SQL text.

use super::super::*;
use crate::search::{Field, Flag, Node, Query, Term};

/// What a search asks of the list beyond its `WHERE` words.
pub(in crate::store) struct Search {
    /// The full-text match expression, if the query had words to look up
    /// at its top level.
    pub fts: Option<String>,
    /// The query asked for Trash or Spam (`in:trash`, `in:spam`, `in:anywhere`).
    pub bin: bool,
}

/// Messages one of whose copies is in a folder matching the condition on
/// `fx` (a `folders` row). By Message-ID, because Gmail keeps a copy per
/// label: `in:inbox label:work` wants a message with both labels, which
/// are two rows here. (A missing Message-ID is made unique when saved.)
fn copies_in(condition: &str) -> String {
    format!(
        "(m.account_id, m.message_id) IN (SELECT x.account_id, x.message_id FROM messages x
          JOIN folders fx ON fx.id = x.folder_id WHERE {condition})"
    )
}

/// A message's size, roughly: its text plus its attachments, in bytes.
/// We don't keep the size the server gives, so `larger:` is a guide.
const SIZE: &str = "(length(CAST(m.body_text AS BLOB)) + COALESCE((SELECT SUM(a.value)
    FROM json_tree(CASE WHEN json_valid(m.attachments) THEN m.attachments ELSE '[]' END) a
    WHERE a.key = 'size' AND a.type = 'integer'), 0))";

impl Store {
    /// Add a search's conditions to the list query (`sql` and `args`, as
    /// `AND …` words) and return its full-text match, for
    /// [`Store::threads`] to join on. See the module notes.
    pub(in crate::store) fn search_filter(&self, query: &str, sql: &mut String, args: &mut Vec<Box<dyn rusqlite::ToSql>>) -> Search {
        let query = Query::parse(query);
        let bin = query.wants_bin();
        let Some(root) = &query.root else {
            return Search { fts: None, bin };
        };
        let all: Vec<&Node> = match root {
            Node::And(all) => all.iter().collect(),
            one => vec![one],
        };
        let mut fts = Vec::new();
        for node in all {
            if let Some(m) = words_only(node) {
                fts.push(m);
                if !has_address(node) {
                    continue;
                }
            }
            if let Some(p) = self.condition(node, args) {
                sql.push_str(&format!(" AND ({p}) "));
            }
        }
        Search { fts: (!fts.is_empty()).then(|| fts.join(" AND ")), bin }
    }

    /// `node` as an SQL condition, its values pushed to `args`, or `None`
    /// if it puts no limit on the list.
    fn condition(&self, node: &Node, args: &mut Vec<Box<dyn rusqlite::ToSql>>) -> Option<String> {
        match node {
            Node::And(all) => {
                let parts: Vec<String> = all.iter().filter_map(|n| self.condition(n, args)).collect();
                (!parts.is_empty()).then(|| format!("({})", parts.join(") AND (")))
            }
            // One part with no limit means the whole OR has none.
            Node::Or(any) => {
                let mut parts = Vec::new();
                let mut part_args = Vec::new();
                for n in any {
                    parts.push(self.condition(n, &mut part_args)?);
                }
                args.extend(part_args);
                Some(format!("({})", parts.join(") OR (")))
            }
            Node::Not(n) => Some(format!("NOT ({})", self.condition(n, args)?)),
            Node::Term(t) => self.term_condition(t, node, args),
        }
    }

    fn term_condition(&self, term: &Term, node: &Node, args: &mut Vec<Box<dyn rusqlite::ToSql>>) -> Option<String> {
        Some(match term {
            Term::Words { field, text, .. } => {
                if let Some(address) = whole_address(*field, text) {
                    if *field == Some(Field::From) {
                        args.push(Box::new(address));
                        return Some("lower(m.from_email) = ?".into());
                    }
                    args.push(Box::new(address.clone()));
                    args.push(Box::new(address));
                    return Some(format!("{} OR {}", address_in("m.to_json"), address_in("m.cc_json")));
                }
                args.push(Box::new(words_only(node)?));
                "m.id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?)".into()
            }
            Term::Is(Flag::Unread) => "m.unread = 1".into(),
            Term::Is(Flag::Read) => "m.unread = 0".into(),
            Term::Is(Flag::Starred) => "m.starred = 1".into(),
            Term::Is(Flag::Unstarred) => "m.starred = 0".into(),
            Term::Is(Flag::Pinned) => "EXISTS (SELECT 1 FROM pins p WHERE p.account_id=m.account_id AND p.thread_key=m.thread_key)".into(),
            Term::HasAttachment => "m.attachments <> '[]'".into(),
            Term::In(place) => {
                let role = match place.to_lowercase().as_str() {
                    "anywhere" => return Some("1".into()),
                    "starred" => return Some("m.starred = 1".into()),
                    "archive" => return Some(Self::ARCHIVED.into()),
                    "bin" => "trash".to_string(),
                    "junk" => "spam".to_string(),
                    r @ ("inbox" | "sent" | "drafts" | "trash" | "spam" | "all") => r.to_string(),
                    // in:Receipts is a folder or label by name.
                    _ => return self.term_condition(&Term::Label(place.clone()), node, args),
                };
                args.push(Box::new(role));
                copies_in("fx.role = ?")
            }
            // Gmail writes a label with spaces as label:my-label.
            Term::Label(name) => {
                for _ in 0..3 {
                    args.push(Box::new(name.to_lowercase()));
                }
                copies_in("lower(fx.name) = ? OR lower(fx.path) = ? OR replace(lower(fx.name), ' ', '-') = ?")
            }
            Term::Category(name) => match self.category_by_name(name) {
                Some(c) => {
                    args.push(Box::new(c));
                    format!("{} = ?", Self::THREAD_CATEGORY)
                }
                // An unknown tab matches nothing.
                None => "0".into(),
            },
            Term::Before(t) => {
                args.push(Box::new(t.timestamp()));
                "m.date < ?".into()
            }
            Term::After(t) => {
                args.push(Box::new(t.timestamp()));
                "m.date >= ?".into()
            }
            Term::Larger(n) => {
                args.push(Box::new(i64::try_from(*n).unwrap_or(i64::MAX)));
                format!("{SIZE} > ?")
            }
            Term::Smaller(n) => {
                args.push(Box::new(i64::try_from(*n).unwrap_or(i64::MAX)));
                format!("{SIZE} < ?")
            }
        })
    }
}

/// `text`, in lower case, if it's a whole address in a field that holds
/// addresses. Part of one (`bob@`, `example.com`, `bob@exam`) isn't, and is
/// searched as words, so results still come while it's being typed.
fn whole_address(field: Option<Field>, text: &str) -> Option<String> {
    if !matches!(field, Some(Field::From | Field::To | Field::Cc)) || text.contains(char::is_whitespace) {
        return None;
    }
    let (name, domain) = text.split_once('@')?;
    let (host, ending) = domain.rsplit_once('.')?;
    // SQLite's lower() only folds ASCII, so do the same here.
    (!name.is_empty() && !host.is_empty() && ending.chars().count() >= 2 && !domain.contains('@')).then(|| text.to_ascii_lowercase())
}

/// Whether any of `node`'s words are a whole address.
fn has_address(node: &Node) -> bool {
    match node {
        Node::And(all) | Node::Or(all) => all.iter().any(has_address),
        Node::Not(n) => has_address(n),
        Node::Term(Term::Words { field, text, .. }) => whole_address(*field, text).is_some(),
        Node::Term(_) => false,
    }
}

/// SQL for "one of the people in `column` (a JSON list) has the address `?`".
fn address_in(column: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM json_tree(CASE WHEN json_valid({column}) THEN {column} ELSE '[]' END) a
          WHERE a.key = 'email' AND a.type = 'text' AND lower(a.atom) = ?)"
    )
}

/// `node` as an FTS5 match expression, if it's made only of words joined
/// by AND and OR (FTS5 has no NOT on its own, so `-word` is SQL).
fn words_only(node: &Node) -> Option<String> {
    match node {
        Node::Term(Term::Words { field, text, phrase }) => {
            let column = field.map(|f| match f {
                Field::From => "sender",
                Field::To | Field::Cc => "recipients",
                Field::Subject => "subject",
                Field::Filename => "attachments",
            });
            // A phrase must be as written; a word may be the start of one.
            super::term(text, column, !phrase)
        }
        Node::And(all) => Some(format!("({})", all.iter().map(words_only).collect::<Option<Vec<_>>>()?.join(" AND "))),
        Node::Or(any) => Some(format!("({})", any.iter().map(words_only).collect::<Option<Vec<_>>>()?.join(" OR "))),
        Node::Not(_) | Node::Term(_) => None,
    }
}
