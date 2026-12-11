//! Which of a Gmail account's labels a sync needs to look at.
//!
//! Gmail shows each label as a folder, and its change counter
//! (HIGHESTMODSEQ) is one for the whole account: any change anywhere moves
//! every label's counter. So the one STATUS question per folder that leaves
//! an unchanged folder alone (`sync_plan`) can't tell one label from
//! another, and asking it of Tim's 108 labels took about 65 s of every
//! sync, even when nothing had changed at all.
//!
//! Instead, a sync first checks the folders that aren't plain labels
//! (Inbox, All Mail, Sent, Trash, Spam and the rest), then asks All Mail,
//! Trash and Spam which messages changed since the counter they had last
//! time (`CHANGEDSINCE`). Every label already holding a copy of one of
//! those messages may have changed: a read, a star, the label taken off,
//! the message deleted. Only those labels are checked; the rest wait.
//!
//! What this can't see is a label added to a message somewhere else, by
//! Gmail on the web or a filter, because the label isn't on our copy yet.
//! Gmail would say (`X-GM-LABELS`), but imap-proto 0.10 can't read that
//! reply and leaves the connection unusable (see `gmail_label`). So every
//! label is still asked about at least every [`SWEEP_SECS`], and the mail
//! itself shows in All Mail (and the Inbox) at once. Moving to a newer IMAP
//! library (`docs/imap-upgrade.md`) would let us ask Gmail directly.

use crate::models::{Account, AccountId, Folder, FolderId, FolderRole};
use crate::store::Store;
use crate::sync_plan::FolderStatus;
use anyhow::{anyhow, Result};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

/// Ask about every label at least this often (seconds).
pub const SWEEP_SECS: i64 = 30 * 60;

/// When each account last had every label asked about, by database and
/// account. Kept in memory: a new launch starts with a full sweep, which
/// is what a restart to "see new mail" should do anyway.
static SWEPT: Mutex<BTreeMap<(PathBuf, AccountId), i64>> = Mutex::new(BTreeMap::new());

/// Is this folder a plain Gmail label, checked only when something says it
/// may have changed? Needs CONDSTORE (the counters). Gmail's own folders
/// stay checked every time, Starred included (a star added elsewhere
/// doesn't show on our copies), and so do NightPost's snooze folders,
/// which snooze sync reads.
pub fn waits_for_changes(account: &Account, folder: &Folder, condstore: bool) -> bool {
    condstore && account.is_gmail() && folder.role == FolderRole::Other && !crate::snooze_sync::is_internal_folder(&folder.path)
}

/// Is a sweep of every label due, given when the last one was (if any
/// this launch)?
pub fn sweep_due(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|at| now - at >= SWEEP_SECS)
}

/// When this account's labels were last all asked about, this launch.
pub fn last_sweep(store: &Store, account: AccountId) -> Option<i64> {
    let swept = SWEPT.lock().unwrap_or_else(|p| p.into_inner());
    swept.get(&(store.path().to_path_buf(), account)).copied()
}

/// Note that every label of this account was asked about at `at`.
pub fn swept(store: &Store, account: AccountId, at: i64) {
    let mut swept = SWEPT.lock().unwrap_or_else(|p| p.into_inner());
    swept.insert((store.path().to_path_buf(), account), at);
}

/// The folders whose changes say which labels changed (All Mail, Trash
/// and Spam: a message in a label is in one of them), each with its saved
/// status from the last sync. Read before this sync saves new ones.
pub fn sources(store: &Store, folders: &[Folder]) -> Result<Vec<(Folder, Option<FolderStatus>)>> {
    let mut found = Vec::new();
    for f in folders.iter().filter(|f| matches!(f.role, FolderRole::All | FolderRole::Trash | FolderRole::Spam)) {
        let saved = store.folder_status(f.id)?.and_then(|(key, _)| FolderStatus::from_key(&key));
        found.push((f.clone(), saved));
    }
    Ok(found)
}

/// The labels that may have changed since the last sync: every folder
/// holding a copy of a message that changed in All Mail, Trash or Spam
/// since their saved counters. An error (no All Mail, no saved counter, a
/// rebuilt folder) means "can't tell", and the caller checks every label.
pub fn touched<T: std::io::Read + std::io::Write>(store: &Store, session: &mut imap::Session<T>, sources: &[(Folder, Option<FolderStatus>)]) -> Result<HashSet<FolderId>> {
    if !sources.iter().any(|(f, _)| f.role == FolderRole::All) {
        return Err(anyhow!("no All Mail to compare with"));
    }
    let mut touched = HashSet::new();
    for (folder, saved) in sources {
        let since = saved.as_ref().and_then(|s| s.modseq.map(|m| (s.uid_validity, m)));
        let Some((validity, since)) = since else { return Err(anyhow!("no saved counter for {}", folder.path)) };
        let mbox = session.examine(&folder.path)?;
        if mbox.uid_validity != Some(validity) {
            return Err(anyhow!("{} was rebuilt", folder.path));
        }
        // Gmail turns down `1:*` in an empty folder, and there's nothing
        // to ask about anyway.
        if mbox.exists == 0 {
            continue;
        }
        let changed: Vec<u32> = session.uid_fetch("1:*", format!("(UID) (CHANGEDSINCE {since})"))?.iter().filter_map(|f| f.uid).collect();
        touched.extend(store.folders_sharing(folder.id, &changed)?);
    }
    Ok(touched)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests_support::Script;

    fn gmail(store: &Store) -> Account {
        let mut a = store.accounts().unwrap().remove(0);
        a.imap.host = "imap.gmail.com".into();
        a
    }

    fn folder(store: &Store, account: &Account, id: FolderId) -> Folder {
        store.folders(account.id).unwrap().into_iter().find(|f| f.id == id).unwrap()
    }

    #[test]
    fn only_plain_gmail_labels_wait() {
        let p = crate::test_db_path("labels-wait");
        let _ = std::fs::remove_file(&p);
        let store = Store::open(&p).unwrap();
        crate::demo::seed(&store).unwrap();
        let account = gmail(&store);
        let label = folder(&store, &account, store.upsert_folder(account.id, "Receipts", FolderRole::Other).unwrap());
        let starred = folder(&store, &account, store.upsert_folder(account.id, "[Gmail]/Starred", FolderRole::Starred).unwrap());
        let snoozed = folder(&store, &account, store.upsert_folder(account.id, crate::snooze_sync::SNOOZED_FOLDER, FolderRole::Other).unwrap());
        assert!(waits_for_changes(&account, &label, true));
        assert!(!waits_for_changes(&account, &label, false), "no counters to go by");
        assert!(!waits_for_changes(&account, &starred, true));
        assert!(!waits_for_changes(&account, &snoozed, true));
        let icloud = Account { imap: crate::models::ServerConfig { host: "imap.mail.me.com".into(), ..account.imap.clone() }, ..account.clone() };
        assert!(!waits_for_changes(&icloud, &label, true), "only Gmail's counter is account-wide");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn every_label_is_asked_about_every_half_hour() {
        assert!(sweep_due(None, 1_000), "first sync after a launch");
        assert!(!sweep_due(Some(1_000), 1_000 + SWEEP_SECS - 1));
        assert!(sweep_due(Some(1_000), 1_000 + SWEEP_SECS));
    }

    #[test]
    fn sweeps_are_kept_per_database_and_account() {
        let (a, b) = (crate::test_db_path("labels-sweep-a"), crate::test_db_path("labels-sweep-b"));
        let (a, b) = (Store::open(&a).unwrap(), Store::open(&b).unwrap());
        assert_eq!(last_sweep(&a, 7), None);
        swept(&a, 7, 500);
        assert_eq!(last_sweep(&a, 7), Some(500));
        assert_eq!(last_sweep(&a, 8), None);
        assert_eq!(last_sweep(&b, 7), None);
    }

    /// A message read in All Mail touches the label it's in, and one moved
    /// to Trash the label it was in. A label with neither isn't touched.
    #[test]
    fn labels_holding_a_changed_message_are_touched() {
        let p = crate::test_db_path("labels-touched");
        let _ = std::fs::remove_file(&p);
        let store = Store::open(&p).unwrap();
        crate::demo::seed(&store).unwrap();
        let account = gmail(&store);
        let mut mail = store.threads(&crate::models::MailboxView::Folder(store.folder_by_role(account.id, FolderRole::Inbox).unwrap().unwrap().id), "", 2).unwrap().into_iter();
        let (one, two) = (mail.next().unwrap(), mail.next().unwrap());
        let first = |t: &crate::models::ThreadSummary| store.thread_messages(account.id, &t.thread_key).unwrap()[0].message_id.clone();
        let (read, trashed) = (first(&one), first(&two));
        let all = store.upsert_folder(account.id, "[Gmail]/All Mail", FolderRole::All).unwrap();
        let trash = store.upsert_folder(account.id, "[Gmail]/Trash", FolderRole::Trash).unwrap();
        let receipts = store.upsert_folder(account.id, "Receipts", FolderRole::Other).unwrap();
        let travel = store.upsert_folder(account.id, "Travel", FolderRole::Other).unwrap();
        let quiet = store.upsert_folder(account.id, "Quiet", FolderRole::Other).unwrap();
        for (id, folder, uid) in [(&read, all, 70), (&read, receipts, 3), (&trashed, trash, 9), (&trashed, travel, 4)] {
            assert!(store.copy_known_message(account.id, id, folder, uid, false, false).unwrap());
        }
        let status = |m: u64| Some(FolderStatus { uid_validity: 1, uid_next: 100, messages: 1, unseen: 0, modseq: Some(m) });
        let sources = vec![(folder(&store, &account, all), status(500)), (folder(&store, &account, trash), status(400))];

        let replies = b"a1 OK logged in\r\n\
            * 1 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\na2 OK [READ-ONLY] done\r\n\
            * 1 FETCH (UID 70 MODSEQ (501))\r\na3 OK fetched\r\n\
            * 1 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\na4 OK [READ-ONLY] done\r\n\
            * 1 FETCH (UID 9 MODSEQ (502))\r\na5 OK fetched\r\n";
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut s = imap::Client::new(Script::new(replies, sent.clone())).login("u", "p").map_err(|e| e.0).unwrap();
        let found = touched(&store, &mut s, &sources).unwrap();
        assert!(found.contains(&receipts) && found.contains(&travel), "{found:?}");
        assert!(!found.contains(&quiet));
        let sent = String::from_utf8(sent.borrow().clone()).unwrap();
        assert!(sent.contains("a3 UID FETCH 1:* (UID) (CHANGEDSINCE 500)\r\n"), "{sent}");
        assert!(sent.contains("a5 UID FETCH 1:* (UID) (CHANGEDSINCE 400)\r\n"), "{sent}");
        let _ = std::fs::remove_file(&p);
    }

    /// Without a saved counter, or with All Mail rebuilt, it can't tell.
    #[test]
    fn without_a_counter_it_cant_tell() {
        let p = crate::test_db_path("labels-cant-tell");
        let _ = std::fs::remove_file(&p);
        let store = Store::open(&p).unwrap();
        crate::demo::seed(&store).unwrap();
        let account = gmail(&store);
        let all = folder(&store, &account, store.upsert_folder(account.id, "[Gmail]/All Mail", FolderRole::All).unwrap());
        let login = || imap::Client::new(Script::new(b"a1 OK logged in\r\n* 1 EXISTS\r\n* OK [UIDVALIDITY 2] ok\r\na2 OK done\r\n", Default::default())).login("u", "p").map_err(|e| e.0).unwrap();
        assert!(touched(&store, &mut login(), &[]).is_err(), "no All Mail");
        assert!(touched(&store, &mut login(), &[(all.clone(), None)]).is_err(), "never synced");
        let was = FolderStatus { uid_validity: 1, uid_next: 100, messages: 1, unseen: 0, modseq: Some(5) };
        assert!(touched(&store, &mut login(), &[(all, Some(was))]).is_err(), "rebuilt");
        let _ = std::fs::remove_file(&p);
    }
}
