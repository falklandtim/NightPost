//! The search query language: one parser for the app's search box, the
//! MCP `search` tool and the iPhone, so all three understand the same words.
//!
//! A query is read into a tree ([`Node`], [`Term`]) by [`Query::parse`],
//! using Gmail's syntax so there's nothing new to learn: `from:anna`,
//! `"exact phrase"`, `-word`, `a OR b`, `( )` and `{ }`, `has:attachment`,
//! `is:unread`, `in:sent`, `label:work`, `before:2026/01/31`,
//! `older_than:3m`, `larger:5M` and more (see `query.rs`). Dates may be
//! plain English too: `after:"last month"`, `before:monday`.
//!
//! The tree then has more than one form:
//! - the local database's: `store/search/filter.rs` turns it into SQL and a
//!   full-text match;
//! - the server's ([`Query::gmail_raw`], [`Query::imap_search`]), for
//!   asking the mail server about mail that isn't on this computer
//!   (phase 4 of `docs/tasks/search.md`);
//! - its own, written back out ([`Query::canonical`]), to show what was
//!   understood.
//!
//! Bad input never fails: an unknown operator, or one whose value doesn't
//! make sense (`before:soon`), is searched as plain words. Unbalanced
//! quotes and brackets close at the end. Sizes are capped
//! ([`MAX_CHARS`], [`MAX_TERMS`], [`MAX_DEPTH`]) so a huge or deeply
//! nested query can't exhaust memory, the stack or SQLite's limits.

mod values;
mod query;
mod server;

pub use query::{Field, Flag, Node, Query, Term};
pub use server::ImapSearch;

/// Only this much of a query is read; the rest is ignored. Nobody types
/// more, and it keeps the SQL and the server's command small.
pub const MAX_CHARS: usize = 1_000;
/// At most this many words and operators are used from one query.
pub const MAX_TERMS: usize = 64;
/// Brackets and `-` nest at most this deep; deeper ones are ignored.
/// Keeps parsing off the stack's edge and under SQLite's expression depth.
pub const MAX_DEPTH: usize = 16;

#[cfg(test)]
mod tests;
