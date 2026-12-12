//! Searching, for the phone: every account's mail on the phone, then the
//! mail servers for what isn't on it.
//!
//! The same two steps as the desktop (`searcher.rs` there). The local
//! search is quick and runs as you type. The server search is slow (a
//! round trip to every account's server), so the app asks it only once
//! typing has paused for longer. What the servers find is downloaded and
//! saved like any other email, so the local search, run again, lists it.
//! Phase 4 of `docs/tasks/search.md`.

use super::*;
use nightpost_core::engine::{ServerFound, ServerSearch};

/// A conversation, by the two values that name it in every other call.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Record)]
pub struct ThreadRef {
    pub account_id: i64,
    pub thread_key: String,
}

/// What the mail servers found for a search that wasn't on the phone.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ServerFinds {
    /// The conversations that came down, to list after the ones that
    /// were on the phone already.
    pub threads: Vec<ThreadRef>,
    /// Matching emails still on the servers, past the ones downloaded
    /// (at most [`nightpost_core::engine::SERVER_HITS`] an account): more
    /// words narrow the search.
    pub more: u32,
    /// Why an account's server couldn't be searched, one line each
    /// ("tim@example.com: no connection"), to show. The other accounts'
    /// finds are still here.
    pub failed: Vec<String>,
}

#[uniffi::export]
impl Mail {
    /// Search every account's mail on the phone for `query` (the
    /// desktop's search words: `from:`, `is:unread`, "quoted phrases" …),
    /// best matches first. Leaves out Trash and Spam unless the query
    /// names them (`in:trash`), as on the desktop. Snoozed conversations
    /// are found too, with when they wake. Empty matches nothing.
    pub fn search(&self, query: String, limit: u32) -> Result<Vec<ThreadRow>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let store = self.store()?;
        Ok(store.search_threads(&MailboxView::Everything, query.trim(), limit as usize)?.into_iter().map(|(t, until)| thread_row(t, until.map(|d| d.timestamp()))).collect())
    }

    /// Ask every account's server about `query`, and download the matches
    /// that aren't on the phone. Search again afterwards ([`Mail::search`])
    /// to list them. Blocks on the network, for a second or more; the
    /// demo accounts search a pretend server instead. One server failing
    /// doesn't stop the others.
    pub fn search_server(&self, query: String) -> Result<ServerFinds> {
        let store = self.worker()?;
        // Keeps a connection to each server between searches; a second
        // search waits here for the first to finish.
        let mut search = self.server_search.lock().unwrap_or_else(|p| p.into_inner());
        let mut found = ServerFound::default();
        let mut failed = Vec::new();
        if !query.trim().is_empty() {
            for account in store.accounts()? {
                match search.search(&store, &account, query.trim()) {
                    Ok(f) => found.merge(f),
                    // Shown on the phone only, so the address can say which.
                    Err(e) => failed.push(format!("{}: {}", account.email, engine::user_message(&e))),
                }
            }
        }
        Ok(ServerFinds {
            threads: found.threads.into_iter().map(|(account_id, thread_key)| ThreadRef { account_id, thread_key }).collect(),
            more: found.missing.saturating_sub(found.fetched).try_into().unwrap_or(u32::MAX),
            failed,
        })
    }
}

/// The searcher a new [`Mail`] starts with: no connections yet.
pub(crate) fn new_server_search() -> Mutex<ServerSearch> {
    Mutex::new(ServerSearch::default())
}
