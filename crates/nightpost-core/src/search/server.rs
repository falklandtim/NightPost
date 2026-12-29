//! A query written back out: in NightPost's own syntax (to show what was
//! understood), in Gmail's (for `X-GM-RAW`), and as an IMAP `SEARCH`.
//!
//! The server forms are for finding mail that isn't on this computer
//! (phase 4 of `docs/tasks/search.md`). Some conditions only NightPost
//! knows (`is:pinned`, its own inbox tabs), and an IMAP `SEARCH` runs in
//! one folder and has no `has:attachment`. Those are left out in a way
//! that only ever widens the search: a missing condition counts as
//! "matches anything", in an `AND`, an `OR` and under `NOT` alike. So the
//! server returns at least everything that matches, and the local query,
//! run again on what comes back, makes the final choice.

use super::query::{Field, Flag, Node, Query, Term};
use chrono::{DateTime, Local, Timelike, Utc};

/// An IMAP `UID SEARCH` command's criteria, ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapSearch {
    /// The criteria, with every string quoted and escaped, and control
    /// characters (line breaks) removed, so nothing typed can end the
    /// command early or start another.
    pub criteria: String,
    /// The strings include non-ASCII characters, so the command needs
    /// `CHARSET UTF-8` first. Strictly, IMAP wants such strings sent as
    /// literals rather than quoted; check what Gmail and others accept
    /// before relying on it (phase 4).
    pub utf8: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dialect {
    NightPost,
    Gmail,
}

impl Query {
    /// The query in NightPost's syntax, as understood: dates resolved,
    /// sizes in bytes, times to the minute. For showing what was
    /// understood; empty if there's nothing to search for.
    pub fn canonical(&self) -> String {
        self.root.as_ref().and_then(|n| render(n, Dialect::NightPost, true)).unwrap_or_default()
    }

    /// The query in Gmail's search syntax, for `X-GM-RAW`, leaving out
    /// what Gmail can't know (see the module notes). Empty if nothing is
    /// left: search everything.
    pub fn gmail_raw(&self) -> String {
        self.root.as_ref().and_then(|n| render(n, Dialect::Gmail, true)).unwrap_or_default()
    }

    /// Gmail's search as an IMAP command: `X-GM-RAW "…"`, or `ALL`.
    pub fn gmail_search(&self) -> ImapSearch {
        let raw = self.gmail_raw();
        if raw.is_empty() {
            return ImapSearch { criteria: "ALL".into(), utf8: false };
        }
        ImapSearch { utf8: !raw.is_ascii(), criteria: format!("X-GM-RAW {}", imap_string(&raw)) }
    }

    /// The query as standard IMAP `SEARCH` criteria, for servers other
    /// than Gmail. Run it in each folder to be searched.
    pub fn imap_search(&self) -> ImapSearch {
        let criteria = self.root.as_ref().and_then(imap).unwrap_or_else(|| "ALL".into());
        ImapSearch { utf8: !criteria.is_ascii(), criteria }
    }
}

/// `node` written out, or `None` if nothing of it is left in this dialect.
/// `top`: the node isn't inside another, so an `AND` needs no brackets.
fn render(node: &Node, dialect: Dialect, top: bool) -> Option<String> {
    match node {
        Node::And(all) => {
            let parts: Vec<String> = all.iter().filter_map(|n| render(n, dialect, false)).collect();
            match parts.len() {
                0 => None,
                1 => parts.into_iter().next(),
                _ if top => Some(parts.join(" ")),
                _ => Some(format!("({})", parts.join(" "))),
            }
        }
        Node::Or(any) => {
            let parts = any.iter().map(|n| render(n, dialect, false)).collect::<Option<Vec<_>>>()?;
            Some(format!("({})", parts.join(" OR ")))
        }
        Node::Not(n) => {
            // Words starting with "-" are quoted, so a leading "-" is
            // always a negation: two cancel out.
            let inner = render(n, dialect, false)?;
            Some(inner.strip_prefix('-').map(String::from).unwrap_or_else(|| format!("-{inner}")))
        }
        Node::Term(t) => term(t, dialect),
    }
}

fn term(t: &Term, dialect: Dialect) -> Option<String> {
    let gmail = dialect == Dialect::Gmail;
    Some(match t {
        Term::Words { field, text, phrase } => {
            let op = match field {
                None => "",
                Some(Field::From) => "from:",
                Some(Field::To) => "to:",
                Some(Field::Cc) => "cc:",
                Some(Field::Subject) => "subject:",
                Some(Field::Filename) => "filename:",
            };
            format!("{op}{}", value(text, *phrase))
        }
        Term::Is(flag) => match (flag, gmail) {
            (Flag::Unread, _) => "is:unread".into(),
            (Flag::Read, _) => "is:read".into(),
            (Flag::Starred, _) => "is:starred".into(),
            (Flag::Unstarred, true) => "-is:starred".into(),
            (Flag::Unstarred, false) => "is:unstarred".into(),
            (Flag::Pinned, true) => return None,
            (Flag::Pinned, false) => "is:pinned".into(),
        },
        Term::HasAttachment => "has:attachment".into(),
        Term::In(place) if gmail => match place.to_lowercase().as_str() {
            "inbox" | "sent" | "drafts" | "trash" | "spam" | "starred" | "anywhere" => format!("in:{}", place.to_lowercase()),
            "bin" => "in:trash".into(),
            "junk" => "in:spam".into(),
            // Gmail has no Archive: archived mail is what's not in the Inbox.
            "archive" => "-in:inbox".into(),
            // All Mail: Gmail's own default.
            "all" => return None,
            _ => format!("label:{}", value(place, false)),
        },
        Term::In(place) => format!("in:{}", value(place, false)),
        Term::Label(name) => format!("label:{}", value(name, false)),
        Term::Category(name) if gmail => match name.to_lowercase().as_str() {
            c @ ("primary" | "social" | "promotions" | "updates" | "forums") => format!("category:{c}"),
            // NightPost's own tabs.
            _ => return None,
        },
        Term::Category(name) => format!("category:{}", value(name, false)),
        // Gmail takes Unix seconds, to the second.
        Term::Before(t) if gmail => format!("before:{}", t.timestamp()),
        Term::After(t) if gmail => format!("after:{}", t.timestamp()),
        Term::Before(t) => format!("before:{}", when(*t)),
        Term::After(t) => format!("after:{}", when(*t)),
        Term::Larger(n) => format!("larger:{n}"),
        Term::Smaller(n) => format!("smaller:{n}"),
    })
}

/// A value as the parser will read it back: quoted if it's a phrase or
/// has spaces or brackets in it. Quotes inside can't be written, so they
/// become spaces (they're not letters, so the search is the same).
fn value(text: &str, phrase: bool) -> String {
    let text = text.replace('"', " ");
    if phrase || text.contains(|c: char| c.is_whitespace() || "(){}".contains(c)) || text.starts_with('-') {
        format!("\"{text}\"")
    } else {
        text
    }
}

/// A date for NightPost's syntax: the day if it's local midnight, else
/// the minute too.
fn when(t: DateTime<Utc>) -> String {
    let local = t.with_timezone(&Local);
    if local.hour() == 0 && local.minute() == 0 {
        local.format("%Y/%m/%d").to_string()
    } else {
        local.format("\"%Y/%m/%d %H:%M\"").to_string()
    }
}

/// `node` as IMAP `SEARCH` criteria, or `None` if IMAP can't express it.
fn imap(node: &Node) -> Option<String> {
    match node {
        Node::And(all) => {
            let parts: Vec<String> = all.iter().filter_map(imap).collect();
            match parts.len() {
                0 => None,
                1 => parts.into_iter().next(),
                _ => Some(format!("({})", parts.join(" "))),
            }
        }
        // IMAP's OR takes two keys; more nest: OR a (OR b c).
        Node::Or(any) => {
            let parts = any.iter().map(imap).collect::<Option<Vec<_>>>()?;
            parts.into_iter().rev().reduce(|right, left| format!("OR {left} {right}"))
        }
        Node::Not(n) => Some(format!("NOT {}", imap(n)?)),
        Node::Term(t) => imap_term(t),
    }
}

fn imap_term(t: &Term) -> Option<String> {
    // IMAP dates are whole days. Widen to the day's edges so nothing
    // that matches is missed.
    let date = |t: &DateTime<Utc>| t.with_timezone(&Local).date_naive();
    Some(match t {
        Term::Words { field, text, .. } => {
            let s = imap_string(text);
            match field {
                // Not TEXT: that also reads Received lines and Message-IDs,
                // so a host's name would match nearly all of its mail.
                None => format!("OR FROM {s} OR TO {s} OR CC {s} OR SUBJECT {s} BODY {s}"),
                Some(Field::From) => format!("FROM {s}"),
                Some(Field::To) => format!("OR TO {s} CC {s}"),
                Some(Field::Cc) => format!("CC {s}"),
                Some(Field::Subject) => format!("SUBJECT {s}"),
                Some(Field::Filename) => return None,
            }
        }
        Term::Is(Flag::Unread) => "UNSEEN".into(),
        Term::Is(Flag::Read) => "SEEN".into(),
        Term::Is(Flag::Starred) => "FLAGGED".into(),
        Term::Is(Flag::Unstarred) => "UNFLAGGED".into(),
        Term::Before(t) => format!("BEFORE {}", date(t).succ_opt()?.format("%-d-%b-%Y")),
        Term::After(t) => format!("SINCE {}", date(t).format("%-d-%b-%Y")),
        Term::Larger(n) => format!("LARGER {n}"),
        Term::Smaller(n) => format!("SMALLER {n}"),
        Term::Is(Flag::Pinned) | Term::HasAttachment | Term::In(_) | Term::Label(_) | Term::Category(_) => return None,
    })
}

/// An IMAP quoted string: `\` and `"` escaped, control characters
/// (CR, LF, NUL…) dropped, so the text can't break out of the command.
pub(super) fn imap_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars().filter(|c| !c.is_control()) {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}
