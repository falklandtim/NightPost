//! Searching the mail server for mail that isn't on this computer.
//!
//! A first sync downloads only the newest [`super::INITIAL_WINDOW`] emails
//! of each folder, so a local search can't find older mail. This asks the
//! server too, with the same query (`crate::search`): Gmail through its
//! own index (`X-GM-RAW`, in All Mail, which holds every email but Trash
//! and Spam), other servers with a standard `UID SEARCH` in each folder
//! but Trash and Spam. Matches that aren't here yet are downloaded, newest
//! first and without their attachments (`slim_fetch`), and saved like any
//! other email. So they show up in the local search's results, and stay
//! findable afterwards.
//!
//! The server's form of a query leaves out what only NightPost knows
//! (`is:pinned`, its own tabs), so the server finds at least everything
//! that matches; the local search, run again afterwards, makes the final
//! choice. Phase 4 of `docs/tasks/search.md`.

use super::*;
use crate::search::{ImapSearch, Query};
use std::collections::HashMap;

/// At most this many emails are downloaded per account for one search,
/// newest first. Enough to find what you're looking for; a vague search
/// ("the") shouldn't download the mailbox. The rest are counted in
/// [`ServerFound::missing`].
pub const SERVER_HITS: usize = 50;

/// What a server search found that wasn't on this computer.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ServerFound {
    /// How many matching emails the server has that weren't here, the
    /// ones downloaded included.
    pub missing: usize,
    /// How many of those are here now: at most [`SERVER_HITS`] an account.
    /// The rest stay on the server; a narrower search finds them.
    pub fetched: usize,
    /// The conversations the downloaded emails belong to, each once.
    pub threads: Vec<(AccountId, String)>,
}

impl ServerFound {
    /// Add `other`'s finds to these (another folder's or account's).
    pub fn merge(&mut self, other: ServerFound) {
        self.missing += other.missing;
        self.fetched += other.fetched;
        for t in other.threads {
            if !self.threads.contains(&t) {
                self.threads.push(t);
            }
        }
    }
}

/// Searches the accounts' servers, keeping a connection to each open
/// between searches: signing in again for every search would add a second
/// or more each time. Blocking; use it from a thread of its own.
#[derive(Default)]
pub struct ServerSearch {
    sessions: HashMap<AccountId, Session>,
    /// How much each account's backfill had left to download after its
    /// last step, to stop a pass that has stopped getting anywhere
    /// (`backfill.rs`).
    pub(super) backfill_missing: HashMap<AccountId, usize>,
}

impl ServerSearch {
    /// Search `account`'s server for `raw` (the search box's syntax),
    /// download what matches and isn't here (at most [`SERVER_HITS`]), and
    /// say what was added. Does nothing if the query has nothing the
    /// server can narrow by (only `is:pinned`, say). The demo accounts
    /// search a pretend server (`demo::search_server`).
    pub fn search(&mut self, store: &Store, account: &Account, raw: &str) -> Result<ServerFound> {
        let query = Query::parse(raw);
        if account.demo {
            return crate::demo::search_server(store, account, raw);
        }
        let criteria = if account.is_gmail() { query.gmail_search() } else { query.imap_search() };
        // Nothing to narrow by: that would be the newest mail, which sync has.
        if criteria.criteria == "ALL" {
            return Ok(ServerFound::default());
        }
        self.run(store, account, &criteria, SERVER_HITS)
    }

    /// Run `criteria` on `account`'s server and download up to `budget`
    /// of the newest matches that aren't here, on the kept connection.
    pub(super) fn run(&mut self, store: &Store, account: &Account, criteria: &ImapSearch, budget: usize) -> Result<ServerFound> {
        let folders = server_folders(store, account)?;
        if folders.is_empty() {
            return Ok(ServerFound::default());
        }
        let mut session = match self.sessions.remove(&account.id) {
            Some(s) => s,
            None => connect(account)?,
        };
        // A kept connection may have timed out since the last search.
        let (found, alive) = retry_on_new_connection(&mut session, |s| search_folders(store, s, account, &folders, criteria, budget, true), |s| s.noop().is_ok(), || connect(account));
        match found {
            Err(e) if e.downcast_ref::<SlimFailed>().is_some() => {
                // The connection can't be trusted after a failed slim
                // download (see SlimFailed): a new one, whole emails.
                let mut fresh = connect(account)?;
                let found = search_folders(store, &mut fresh, account, &folders, criteria, budget, false);
                self.sessions.insert(account.id, fresh);
                found
            }
            found => {
                if alive {
                    self.sessions.insert(account.id, session);
                }
                found
            }
        }
    }
}

/// The folders to search on the server. Gmail: All Mail, which has every
/// label's mail once. Others: every folder but Trash and Spam, which a
/// search leaves out (as Gmail's does). Folders sync hasn't reached yet
/// are left to it: without their UIDVALIDITY, a download could be filed
/// under UIDs that sync would later find don't belong.
fn server_folders(store: &Store, account: &Account) -> Result<Vec<Folder>> {
    let folders = store.folders(account.id)?.into_iter().filter(|f| f.uid_validity != 0);
    Ok(if account.is_gmail() {
        folders.filter(|f| f.role == FolderRole::All).collect()
    } else {
        folders.filter(|f| !matches!(f.role, FolderRole::Trash | FolderRole::Spam)).collect()
    })
}

/// Run `criteria` in each folder, and download the newest matches that
/// aren't here, `budget` in all ([`SERVER_HITS`] for a search). With
/// `slim`, big emails come without their attachments, as in sync.
pub(crate) fn search_folders<T: std::io::Read + std::io::Write>(
    store: &Store,
    session: &mut imap::Session<T>,
    account: &Account,
    folders: &[Folder],
    criteria: &ImapSearch,
    mut budget: usize,
    slim: bool,
) -> Result<ServerFound> {
    // Strings in the criteria are UTF-8 when they aren't plain ASCII; the
    // server has to be told, or it reads them as ASCII and fails.
    let command = if criteria.utf8 { format!("CHARSET UTF-8 {}", criteria.criteria) } else { criteria.criteria.clone() };
    let mut found = ServerFound::default();
    for folder in folders {
        // Read-only: searching mustn't change anything on the server.
        let mbox = session.examine(&folder.path).with_context(|| format!("opening {}", folder.path))?;
        // The folder was emptied and refilled on the server: its UIDs mean
        // other emails now. Sync starts it again; nothing to add until then.
        if mbox.uid_validity.unwrap_or(0) != folder.uid_validity || mbox.exists == 0 {
            continue;
        }
        let hits = session.uid_search(&command).with_context(|| format!("searching {}", folder.path))?;
        let known: HashSet<u32> = store.known_uids(folder.id)?.into_iter().collect();
        let mut missing: Vec<u32> = hits.difference(&known).copied().collect();
        missing.sort_unstable_by(|a, b| b.cmp(a));
        found.missing += missing.len();
        missing.truncate(budget);
        budget -= missing.len();
        found.fetched += missing.len();
        // Copies of mail that's here already (Gmail labels) are filed from
        // the local copy; those were findable already, so aren't "new".
        let download = reuse_known_mail(store, session, account, folder, &missing)?;
        download_new(store, session, account, folder, &download, slim)?;
        found.merge(ServerFound { threads: store.threads_of_uids(folder.id, &download)?, ..Default::default() });
        if budget == 0 {
            break;
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
