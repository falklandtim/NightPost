//! Mail actions on the server: marking read and starred, moving (archive,
//! Trash, Spam, into a folder), undoing a move, and labels.
//!
//! Each one changes the local store as the server confirms it, and runs
//! its IMAP commands through [`write_with_retry`], which tries once more on
//! a fresh connection when the server refuses with a passing fault (Gmail's
//! "System Error" under load). Every function here blocks; callers run them
//! on a worker thread.

use super::{connect, sync_folder, uid_set, Session};
use crate::activity::Level;
use crate::models::*;
use crate::store::Store;
use anyhow::{anyhow, Context, Result};
use std::collections::{BTreeMap, HashSet};

/// How long to wait before sending a refused write again.
const RETRY_PAUSE: std::time::Duration = std::time::Duration::from_millis(1500);

/// Words in a `NO` reply that mean a passing fault on the server's side,
/// lower case. Gmail's is "System Error (Failure)"; the others are the
/// standard codes (RFC 5530) for the same thing.
const SERVER_FAULTS: [&str; 4] = ["system error", "[unavailable]", "[inuse]", "temporar"];

/// The server's words if `e` is a `NO` for a passing fault of its own,
/// which is worth one more try. Any other refusal (a missing folder, a bad
/// command) would only fail again, and a dead connection is
/// [`retry_on_new_connection`](super::retry_on_new_connection)'s job.
pub(super) fn server_fault(e: &anyhow::Error) -> Option<String> {
    e.chain().find_map(|c| match c.downcast_ref::<imap::error::Error>() {
        Some(imap::error::Error::No(text)) => {
            let lower = text.to_lowercase();
            SERVER_FAULTS.iter().any(|m| lower.contains(m)).then(|| text.clone())
        }
        _ => None,
    })
}

/// What [`retry_server_fault`] did, with the server's words for the fault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Retried {
    /// The first try worked, or failed for a reason a retry wouldn't fix.
    No,
    /// The server refused the first try; the second worked.
    Worked(String),
    /// The server refused both.
    FailedAgain(String),
}

/// Run a write; if the server turns it down with a passing fault
/// ([`server_fault`]), `pause`, connect afresh and try once more.
///
/// Gmail refuses writes under load ("NO System Error (Failure)"), most
/// often when Tim bins a batch quickly, and a moment later the same
/// command works. [`retry_on_new_connection`](super::retry_on_new_connection) doesn't cover it: after a
/// `NO` the connection is still alive. `attempt` must be safe to run twice,
/// and must re-`SELECT` its folder, as it gets a new connection.
pub(super) fn retry_server_fault<S, T>(session: &mut S, mut attempt: impl FnMut(&mut S) -> Result<T>, pause: impl FnOnce(), reconnect: impl FnOnce() -> Result<S>) -> (Result<T>, Retried) {
    let fault = match attempt(session) {
        Err(e) => match server_fault(&e) {
            Some(fault) => fault,
            None => return (Err(e), Retried::No),
        },
        ok => return (ok, Retried::No),
    };
    pause();
    let second = reconnect().context("connecting again to retry").and_then(|fresh| {
        *session = fresh;
        attempt(session)
    });
    let retried = if second.is_ok() { Retried::Worked(fault) } else { Retried::FailedAgain(fault) };
    (second, retried)
}

/// A write the server turned down twice for a passing fault of its own,
/// such as Gmail's "System Error" under load, even after NightPost waited
/// and tried again on a fresh connection. It's added as context on the error, so the
/// server's reply stays underneath for Sync activity and the log, while
/// [`user_message`] can tell Tim, in plain words, that waiting will fix it.
#[derive(Debug)]
pub struct ServerBusy {
    /// "Gmail", or the server's host name.
    pub server: String,
    /// The write, as in "the move to Trash".
    pub what: String,
}

impl std::fmt::Display for ServerBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} was busy and turned down {} twice", self.server, self.what)
    }
}

/// What to show the user when an action fails: for a [`ServerBusy`]
/// refusal, what happened and what to do; otherwise the error's own words,
/// as before. Sync activity and the log should keep `{e:#}`, which has the
/// server's reply.
pub fn user_message(e: &anyhow::Error) -> String {
    match e.downcast_ref::<ServerBusy>() {
        // Nothing is lost: a move only changes the store once the server
        // agrees, and the next sync puts a changed flag back.
        Some(busy) => format!("{busy}. Nothing is lost: try again in a minute."),
        None => format!("{e:#}"),
    }
}

/// After [`retry_server_fault`]: mark a write refused twice as
/// [`ServerBusy`], and say what Sync activity should note about any retry,
/// so we can see whether one is enough. `server` and `what` name them for
/// people ("Gmail", "the move to Trash").
pub(super) fn settle<T>(result: Result<T>, retried: Retried, server: &str, what: &str) -> (Result<T>, Option<(Level, String)>) {
    match retried {
        Retried::No => (result, None),
        Retried::Worked(fault) => (result, Some((Level::Info, format!("{server} refused {what} ({fault}); it worked on a second try")))),
        Retried::FailedAgain(fault) => {
            let busy = ServerBusy { server: server.to_string(), what: what.to_string() };
            (result.map_err(|e| e.context(busy)), Some((Level::Warn, format!("{server} refused {what} ({fault}), and again on a second try"))))
        }
    }
}

/// Connect to `account` and run a write there with [`retry_server_fault`],
/// noting any retry in Sync activity ([`settle`]). `what` names the write
/// ("the move to Trash"). Returns the result and the connection, for a sync
/// after. Blocks for the pause.
fn write_with_retry<T>(store: &Store, account: &Account, what: &str, attempt: impl FnMut(&mut Session) -> Result<T>) -> Result<(T, Session)> {
    let mut s = connect(account)?;
    let (result, retried) = retry_server_fault(&mut s, attempt, || std::thread::sleep(RETRY_PAUSE), || connect(account));
    let server = if account.is_gmail() { "Gmail" } else { account.imap.host.as_str() };
    let (result, note) = settle(result, retried, server, what);
    if let Some((level, text)) = note {
        store.note(Some(account.id), level, text);
    }
    match result {
        Ok(v) => Ok((v, s)),
        Err(e) => {
            let _ = s.logout();
            Err(e)
        }
    }
}

/// Group a thread's stored copies by folder path → UIDs.
pub(super) fn copies_by_folder(store: &Store, account: &Account, thread_key: &str) -> Result<BTreeMap<(FolderId, String, FolderRole), Vec<u32>>> {
    let mut map: BTreeMap<(FolderId, String, FolderRole), Vec<u32>> = BTreeMap::new();
    for m in store.thread_copies(account.id, thread_key)? {
        if let Some(f) = store.folder(m.folder_id)? {
            map.entry((f.id, f.path, f.role)).or_default().push(m.uid);
        }
    }
    Ok(map)
}

fn store_flag(store: &Store, account: &Account, thread_key: &str, flag: &str, add: bool) -> Result<()> {
    let copies = copies_by_folder(store, account, thread_key)?;
    let op = if add { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
    let what = format!("{op} ({flag})");
    // Setting a flag twice is harmless, so a retry can start from the top.
    let ((), mut s) = write_with_retry(store, account, &format!("STORE {what}"), |s| {
        for ((_, path, _), uids) in &copies {
            s.select(path).with_context(|| format!("opening {path}"))?;
            s.uid_store(uid_set(uids), &what).with_context(|| format!("STORE {what} ({} messages in {path})", uids.len()))?;
        }
        Ok(())
    })?;
    let _ = s.logout();
    Ok(())
}

/// Mark a conversation read or unread, here and then on the server.
pub fn set_thread_unread(store: &Store, account: &Account, thread_key: &str, unread: bool) -> Result<()> {
    store.set_thread_unread(account.id, thread_key, unread)?;
    if account.demo {
        return Ok(());
    }
    store_flag(store, account, thread_key, "\\Seen", !unread)
}

/// Star or unstar a conversation, here and then on the server.
pub fn set_thread_starred(store: &Store, account: &Account, thread_key: &str, starred: bool) -> Result<()> {
    store.set_thread_starred(account.id, thread_key, starred)?;
    if account.demo {
        return Ok(());
    }
    store_flag(store, account, thread_key, "\\Flagged", starred)
}

/// The folder copies a "move" takes out of the mailbox.
///
/// * With `from`, just that folder (the one being looked at).
/// * Otherwise Inbox / Spam / Trash on Gmail, so other labels survive, and
///   every real mailbox (not All Mail, Sent or Drafts) elsewhere.
pub(super) fn move_sources(account: &Account, copies: BTreeMap<(FolderId, String, FolderRole), Vec<u32>>, from: Option<FolderId>, target: FolderId) -> Vec<((FolderId, String, FolderRole), Vec<u32>)> {
    let pinned = from.filter(|f| copies.keys().any(|(id, _, role)| id == f && !matches!(role, FolderRole::All | FolderRole::Sent | FolderRole::Drafts)));
    copies
        .into_iter()
        .filter(|((fid, _, role), _)| {
            *fid != target
                && match pinned {
                    Some(f) => *fid == f,
                    None if account.is_gmail() => matches!(role, FolderRole::Inbox | FolderRole::Spam | FolderRole::Trash),
                    None => !matches!(role, FolderRole::All | FolderRole::Sent | FolderRole::Drafts),
                }
        })
        .collect()
}

/// The folder a role maps to (Archive falls back to Gmail's All Mail).
pub fn folder_for_role(store: &Store, account: &Account, role: FolderRole) -> Result<Folder> {
    store
        .folder_by_role(account.id, role)?
        .or_else(|| if role == FolderRole::Archive { store.folder_by_role(account.id, FolderRole::All).ok().flatten() } else { None })
        .ok_or_else(|| anyhow!("{} has no {} folder", account.email, role.label()))
}

/// Archive (or trash, spam, …) a thread.
pub fn move_thread(store: &Store, account: &Account, thread_key: &str, role: FolderRole) -> Result<()> {
    let target = folder_for_role(store, account, role)?;
    move_thread_to(store, account, thread_key, &target, None)
}

/// Move a thread into any folder (on Gmail: into a label, out of the Inbox).
pub fn move_thread_to(store: &Store, account: &Account, thread_key: &str, target: &Folder, from: Option<FolderId>) -> Result<()> {
    let sources = move_sources(account, copies_by_folder(store, account, thread_key)?, from, target.id);
    if account.demo {
        let ids: Vec<FolderId> = sources.iter().map(|((id, _, _), _)| *id).collect();
        if ids.is_empty() {
            store.copy_thread_local(account.id, thread_key, target.id)?;
        }
        store.move_thread_local_from(account.id, thread_key, &ids, target.id)?;
        return Ok(());
    }
    // The folders already moved out of, so a retry carries on from the one
    // the server refused rather than moving mail that's already gone.
    let mut moved_from: Vec<(FolderId, Vec<u32>)> = Vec::new();
    let mut copied = HashSet::new();
    let attempt = |s: &mut Session| -> Result<()> {
        let has_move = s.capabilities()?.has_str("MOVE");
        for ((fid, path, _), uids) in &sources {
            if moved_from.iter().any(|(done, _)| done == fid) {
                continue;
            }
            // Name the step that failed: the server's own words ("System Error",
            // "parse error") don't say which command it turned down.
            let step = |what: &str| format!("{what} ({} messages, {path} → {})", uids.len(), target.path);
            s.select(path).with_context(|| step("opening the folder"))?;
            let set = uid_set(uids);
            if has_move {
                s.uid_mv(&set, &target.path).with_context(|| step("MOVE"))?;
            } else {
                // Don't copy twice on a retry: that would leave two copies.
                if !copied.contains(fid) {
                    uid_copy(s, &set, &target.path).with_context(|| step("COPY"))?;
                    copied.insert(*fid);
                }
                s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)").with_context(|| step("marking deleted"))?;
                s.expunge().with_context(|| step("EXPUNGE"))?;
            }
            moved_from.push((*fid, uids.clone()));
        }
        Ok(())
    };
    let ((), mut s) = write_with_retry(store, account, &format!("the move to {}", target.name), attempt)?;
    for (fid, uids) in moved_from {
        store.delete_uids(fid, &uids)?;
    }
    if let Some(f) = store.folder(target.id)? {
        let _ = sync_folder(store, &mut s, account, &f, false);
    }
    let _ = s.logout();
    Ok(())
}

/// The folders a move to `target` would take the thread out of, so it can
/// be undone (see [`restore_thread`]).
pub fn move_plan(store: &Store, account: &Account, thread_key: &str, target: FolderId, from: Option<FolderId>) -> Result<Vec<FolderId>> {
    Ok(move_sources(account, copies_by_folder(store, account, thread_key)?, from, target).into_iter().map(|((id, _, _), _)| id).collect())
}

/// Undo a move: bring the thread from `from` (where it was moved to) back
/// into `to` (where it came from).
///
/// Gmail's All Mail is special: archiving there only removed the Inbox
/// label, so it's restored by copying (adding the label back). Moving out
/// of All Mail would delete the messages.
pub fn restore_thread(store: &Store, account: &Account, thread_key: &str, to: &Folder, from: &Folder) -> Result<()> {
    let copy_only = from.role == FolderRole::All;
    if account.demo {
        if copy_only {
            store.copy_thread_local(account.id, thread_key, to.id)?;
        } else {
            store.move_thread_local_from(account.id, thread_key, &[from.id], to.id)?;
        }
        return Ok(());
    }
    let copies = copies_by_folder(store, account, thread_key)?;
    let uids: Vec<u32> = copies.iter().filter(|((id, _, _), _)| *id == from.id).flat_map(|(_, u)| u.clone()).collect();
    if uids.is_empty() {
        return Err(anyhow!("the conversation is no longer in {}", from.name));
    }
    let set = uid_set(&uids);
    // Don't copy twice on a retry: off Gmail that would leave two copies.
    let mut copied = false;
    let attempt = |s: &mut Session| -> Result<()> {
        s.select(&from.path).with_context(|| format!("opening {}", from.path))?;
        let has_move = !copy_only && s.capabilities()?.has_str("MOVE");
        if has_move {
            return s.uid_mv(&set, &to.path).with_context(|| format!("MOVE ({} messages, {} → {})", uids.len(), from.path, to.path));
        }
        if !copied {
            uid_copy(s, &set, &to.path).with_context(|| format!("COPY ({} messages, {} → {})", uids.len(), from.path, to.path))?;
            copied = true;
        }
        if !copy_only {
            s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)").with_context(|| format!("marking deleted in {}", from.path))?;
            s.expunge().with_context(|| format!("EXPUNGE in {}", from.path))?;
        }
        Ok(())
    };
    let ((), mut s) = write_with_retry(store, account, &format!("the undo back to {}", to.name), attempt)?;
    if !copy_only {
        store.delete_uids(from.id, &uids)?;
    }
    let _ = sync_folder(store, &mut s, account, to, false);
    let _ = s.logout();
    Ok(())
}

/// Undo a move: bring a conversation back from `dest`, where it went, into
/// each folder in `sources`, the ones it left (from [`move_plan`], taken
/// before the move). A source folder that's since gone is skipped. Used by
/// ⌘Z on the desktop and shake to undo on the iPhone. Blocks on the network.
pub fn undo_move(store: &Store, account: &Account, thread_key: &str, dest: FolderId, sources: &[FolderId]) -> Result<()> {
    let from = store.folder(dest)?.ok_or_else(|| anyhow!("that folder no longer exists"))?;
    for id in sources {
        if let Some(to) = store.folder(*id)? {
            restore_thread(store, account, thread_key, &to, &from)?;
        }
    }
    Ok(())
}

/// Quote a mailbox / label name for an IMAP command.
pub(crate) fn imap_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Add or remove a Gmail label. `.SILENT` matters: without it Gmail echoes
/// each message's labels back (`* 1 FETCH (X-GM-LABELS …)`), which
/// imap-proto 0.10 can't parse, so a label change that worked was reported as
/// "Unable to parse status response" and the rest of the reply went unread.
pub(super) fn gmail_label<T: std::io::Read + std::io::Write>(s: &mut imap::Session<T>, set: &str, label: &str, add: bool) -> imap::error::Result<()> {
    let op = if add { "+X-GM-LABELS.SILENT" } else { "-X-GM-LABELS.SILENT" };
    s.uid_store(set, format!("{op} ({})", imap_quote(label))).map(|_| ())
}

/// `UID COPY` into a folder, with its name quoted. imap 2.4.1's `uid_copy`
/// sends the name bare (unlike `uid_mv` and `select`), so a folder with a
/// space, such as iCloud's "Deleted Messages", reached the server as two
/// words and it answered "Parse Error". Don't call `Session::uid_copy` directly.
pub(super) fn uid_copy<T: std::io::Read + std::io::Write>(s: &mut imap::Session<T>, set: &str, folder: &str) -> imap::error::Result<()> {
    s.uid_copy(set, imap_quote(folder))
}

/// Add or remove a label. Gmail uses real labels (`X-GM-LABELS`); on other
/// servers a label is a copy of the conversation in that folder.
pub fn set_label(store: &Store, account: &Account, thread_key: &str, label: &Folder, add: bool) -> Result<()> {
    if account.demo {
        if add {
            store.copy_thread_local(account.id, thread_key, label.id)?;
        } else {
            store.delete_thread_in_folder(account.id, thread_key, label.id)?;
        }
        return Ok(());
    }
    let copies = copies_by_folder(store, account, thread_key)?;
    // Each branch is one change that's harmless to repeat on a retry.
    let attempt = |s: &mut Session| -> Result<()> {
        if account.is_gmail() {
            // Any folder holding the messages will do; All Mail holds them all.
            let ((_, path, _), uids) = copies
                .iter()
                .find(|((_, _, role), _)| *role == FolderRole::All)
                .or_else(|| copies.iter().find(|((id, _, _), _)| *id != label.id))
                .or_else(|| copies.iter().next())
                .ok_or_else(|| anyhow!("conversation not found"))?;
            s.select(path).with_context(|| format!("opening {path}"))?;
            gmail_label(s, &uid_set(uids), &label.path, add).with_context(|| format!("changing label {} ({} messages)", label.path, uids.len()))?;
        } else if add {
            let ((_, path, _), uids) = copies
                .iter()
                .find(|((id, _, _), _)| *id != label.id)
                .ok_or_else(|| anyhow!("conversation not found"))?;
            s.select(path).with_context(|| format!("opening {path}"))?;
            uid_copy(s, &uid_set(uids), &label.path).with_context(|| format!("COPY to {} ({} messages)", label.path, uids.len()))?;
        } else if let Some(((_, path, _), uids)) = copies.iter().find(|((id, _, _), _)| *id == label.id) {
            s.select(path).with_context(|| format!("opening {path}"))?;
            let set = uid_set(uids);
            s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)").with_context(|| format!("marking deleted in {path}"))?;
            s.expunge().with_context(|| format!("EXPUNGE in {path}"))?;
        }
        Ok(())
    };
    let what = format!("{} the label {}", if add { "adding" } else { "removing" }, label.name);
    let ((), mut s) = write_with_retry(store, account, &what, attempt)?;
    if add {
        let _ = sync_folder(store, &mut s, account, label, false);
    } else {
        store.delete_thread_in_folder(account.id, thread_key, label.id)?;
    }
    let _ = s.logout();
    Ok(())
}
