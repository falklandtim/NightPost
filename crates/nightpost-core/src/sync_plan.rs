//! Planning a sync: which folders go first, and which can be left alone
//! because nothing in them has changed since the last sync.
//!
//! A full check of a folder (SELECT, every UID, every flag) costs several
//! round trips and a few kilobytes per hundred emails; across a hundred
//! Gmail labels that is most of an ordinary sync. One `STATUS` question
//! per folder says whether anything changed. With CONDSTORE (Gmail,
//! iCloud, Fastmail) its HIGHESTMODSEQ moves on every change, flags
//! included, so an unchanged answer is the whole truth about the server.
//! Without it, the counts miss a star added or a read balanced by an
//! unread, so those folders are still checked in full every
//! [`RECHECK_SECS`]. Every folder is checked in full once a day
//! ([`RECHECK_CONDSTORE_SECS`]) anyway, in case this copy went astray: a
//! change made here that never reached the server moves no counter.
//!
//! When only the counter moved (no mail came or went: the same UIDNEXT and
//! the same count) only flags changed, so [`Check::FlagsSince`] asks for
//! just the messages changed since the saved counter (CONDSTORE
//! `CHANGEDSINCE`) rather than every flag. This matters most on Gmail,
//! where one change anywhere moves the counter of every label at once: a
//! single archive made all 111 folders of an account look changed, and the
//! full check of them all took about four minutes of each five.

use crate::models::FolderRole;
use anyhow::{Context, Result};

/// Without CONDSTORE, check a folder in full at least this often (seconds),
/// for the flag changes the counts can't see.
pub const RECHECK_SECS: i64 = 60 * 60;

/// With CONDSTORE, check a folder in full at least this often (seconds).
pub const RECHECK_CONDSTORE_SECS: i64 = 24 * 60 * 60;

/// Where a folder comes in a sync: the ones you look at first (Inbox,
/// Sent, Drafts, Archive and Gmail's All Mail), then Trash and Spam, then
/// the rest. Sent and Drafts before All Mail costs Gmail nothing: All Mail
/// reuses their copies (`reuse_known_mail`) as they would its.
pub fn sync_rank(role: FolderRole) -> u8 {
    match role {
        FolderRole::Inbox => 0,
        FolderRole::Sent => 1,
        FolderRole::Drafts => 2,
        FolderRole::Archive => 3,
        FolderRole::All => 4,
        FolderRole::Trash => 5,
        FolderRole::Spam => 6,
        FolderRole::Starred | FolderRole::Other => 7,
    }
}

/// What the server says about a folder without opening it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderStatus {
    pub uid_validity: u32,
    pub uid_next: u32,
    pub messages: u32,
    pub unseen: u32,
    /// CONDSTORE's change counter; `None` when the server has none.
    pub modseq: Option<u64>,
}

impl FolderStatus {
    /// Read a `STATUS` reply. `None` if it isn't one we understand, which
    /// the caller treats as "changed" (a full check is always safe).
    pub fn parse(reply: &[u8]) -> Option<Self> {
        let text = String::from_utf8_lossy(reply);
        let start = text.find("* STATUS ")?;
        // The values are the last bracketed list on the reply's line. A
        // folder name can hold brackets ("Receipts (old)") and can come as
        // a literal, ending its line with `{n}`, so take the first line
        // from here that ends with `)`, and its last `(`.
        let line = text[start..].lines().find(|l| l.trim_end().ends_with(')'))?.trim_end();
        let open = line.rfind('(')?;
        let inner = line.get(open + 1..line.len() - 1)?;
        let mut words = inner.split_ascii_whitespace();
        let (mut validity, mut next, mut messages, mut unseen, mut modseq) = (None, None, None, None, None);
        while let (Some(k), Some(v)) = (words.next(), words.next()) {
            match k.to_ascii_uppercase().as_str() {
                "UIDVALIDITY" => validity = v.parse().ok(),
                "UIDNEXT" => next = v.parse().ok(),
                "MESSAGES" => messages = v.parse().ok(),
                "UNSEEN" => unseen = v.parse().ok(),
                "HIGHESTMODSEQ" => modseq = v.parse().ok(),
                _ => {}
            }
        }
        Some(Self { uid_validity: validity?, uid_next: next?, messages: messages?, unseen: unseen?, modseq })
    }

    /// The status as saved after a sync, to compare with the next one.
    pub fn key(&self) -> String {
        let m = self.modseq.map(|m| m.to_string()).unwrap_or_default();
        format!("v{} n{} m{} u{} h{m}", self.uid_validity, self.uid_next, self.messages, self.unseen)
    }

    /// Read back a saved [`key`](Self::key). `None` for anything else,
    /// which the caller treats as "check in full".
    pub fn from_key(key: &str) -> Option<Self> {
        let mut parts = key.split(' ');
        let mut field = |prefix: char| parts.next().and_then(|p| p.strip_prefix(prefix));
        let (v, n, m, u, h) = (field('v')?, field('n')?, field('m')?, field('u')?, field('h')?);
        let modseq = if h.is_empty() { None } else { Some(h.parse().ok()?) };
        Some(Self { uid_validity: v.parse().ok()?, uid_next: n.parse().ok()?, messages: m.parse().ok()?, unseen: u.parse().ok()?, modseq })
    }
}

/// What a folder needs this sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// Nothing changed: leave it alone.
    Skip,
    /// No mail came or went, only flags changed: fetch the flags of the
    /// messages changed since this counter (CONDSTORE `CHANGEDSINCE`).
    FlagsSince(u64),
    /// Check every message.
    Full,
}

/// What a folder needs, from its saved status (key, time of the last full
/// check) and what the server says now. A folder is checked in full if it
/// was never synced, if anything but flags may have changed, or if its last
/// full check is too old (a day with CONDSTORE, an hour without).
pub fn check(saved: Option<&(String, i64)>, now: &FolderStatus, now_secs: i64) -> Check {
    let Some((key, checked_at)) = saved else { return Check::Full };
    let limit = if now.modseq.is_some() { RECHECK_CONDSTORE_SECS } else { RECHECK_SECS };
    if now_secs - checked_at >= limit {
        return Check::Full;
    }
    if *key == now.key() {
        return Check::Skip;
    }
    let Some(was) = FolderStatus::from_key(key) else { return Check::Full };
    // Same UIDNEXT: nothing arrived. Same count as well: so nothing left
    // either. A counter that went backwards means the server lost track,
    // and only a full check is safe.
    let only_flags = was.uid_validity == now.uid_validity && was.uid_next == now.uid_next && was.messages == now.messages;
    match (was.modseq, now.modseq) {
        (Some(before), Some(after)) if only_flags && after > before => Check::FlagsSince(before),
        _ => Check::Full,
    }
}

/// Ask the server for a folder's status, without opening it.
pub fn folder_status<T: std::io::Read + std::io::Write>(session: &mut imap::Session<T>, path: &str, condstore: bool) -> Result<Option<FolderStatus>> {
    let items = if condstore { "(UIDVALIDITY UIDNEXT MESSAGES UNSEEN HIGHESTMODSEQ)" } else { "(UIDVALIDITY UIDNEXT MESSAGES UNSEEN)" };
    let reply = session.run_command_and_read_response(format!("STATUS {} {items}", crate::engine::imap_quote(path))).with_context(|| format!("asking about {path}"))?;
    Ok(FolderStatus::parse(&reply))
}

/// Seconds since 1970, for [`check`].
pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_you_look_at_come_first() {
        let mut roles = vec![FolderRole::Other, FolderRole::Spam, FolderRole::All, FolderRole::Trash, FolderRole::Drafts, FolderRole::Starred, FolderRole::Sent, FolderRole::Inbox, FolderRole::Archive];
        roles.sort_by_key(|r| sync_rank(*r));
        assert_eq!(&roles[..7], &[FolderRole::Inbox, FolderRole::Sent, FolderRole::Drafts, FolderRole::Archive, FolderRole::All, FolderRole::Trash, FolderRole::Spam]);
    }

    #[test]
    fn reads_a_status_reply() {
        let r = b"* STATUS \"[Gmail]/All Mail\" (UIDVALIDITY 11 UIDNEXT 44292 MESSAGES 231 UNSEEN 3 HIGHESTMODSEQ 7011231777)\r\na4 OK Success\r\n";
        let s = FolderStatus::parse(r).unwrap();
        assert_eq!(s, FolderStatus { uid_validity: 11, uid_next: 44292, messages: 231, unseen: 3, modseq: Some(7011231777) });
    }

    #[test]
    fn brackets_and_literals_in_folder_names() {
        let r = b"* STATUS \"Receipts (old)\" (MESSAGES 2 UIDNEXT 9 UIDVALIDITY 1 UNSEEN 0)\r\na4 OK\r\n";
        assert_eq!(FolderStatus::parse(r).map(|s| (s.messages, s.modseq)), Some((2, None)));
        let r = b"* STATUS {7}\r\nInvoice (MESSAGES 5 UIDNEXT 6 UIDVALIDITY 1 UNSEEN 1)\r\na4 OK\r\n";
        assert_eq!(FolderStatus::parse(r).map(|s| s.messages), Some(5));
    }

    #[test]
    fn a_reply_missing_a_count_isnt_trusted() {
        assert_eq!(FolderStatus::parse(b"* STATUS INBOX (MESSAGES 5 UIDNEXT 6)\r\na4 OK\r\n"), None);
        assert_eq!(FolderStatus::parse(b"a4 NO no such folder\r\n"), None);
        assert_eq!(FolderStatus::parse(b"* STATUS INBOX (MESSAGES x UIDNEXT 6 UIDVALIDITY 1 UNSEEN 0)\r\n"), None);
    }

    #[test]
    fn only_an_unchanged_folder_is_left_alone() {
        let s = FolderStatus { uid_validity: 1, uid_next: 10, messages: 9, unseen: 2, modseq: Some(500) };
        let saved = (s.key(), 1_000);
        // Never synced: check it.
        assert_eq!(check(None, &s, 1_000), Check::Full);
        // Same counter, within the day.
        assert_eq!(check(Some(&saved), &s, 1_000 + RECHECK_CONDSTORE_SECS - 1), Check::Skip);
        // A day on, a full check all the same.
        assert_eq!(check(Some(&saved), &s, 1_000 + RECHECK_CONDSTORE_SECS), Check::Full);
        // New mail.
        assert_eq!(check(Some(&saved), &FolderStatus { uid_next: 11, messages: 10, modseq: Some(501), ..s.clone() }, 1_000), Check::Full);
    }

    /// Gmail moves every label's counter when anything changes anywhere,
    /// so most "changed" folders have only had flags change, or nothing.
    #[test]
    fn a_moved_counter_alone_means_only_flags_changed() {
        let s = FolderStatus { uid_validity: 1, uid_next: 10, messages: 9, unseen: 2, modseq: Some(500) };
        let saved = (s.key(), 1_000);
        // Read here, read elsewhere: the unseen count may move too.
        assert_eq!(check(Some(&saved), &FolderStatus { modseq: Some(501), unseen: 1, ..s.clone() }, 1_000), Check::FlagsSince(500));
        // One left: the count went down, so find out which.
        assert_eq!(check(Some(&saved), &FolderStatus { modseq: Some(501), messages: 8, ..s.clone() }, 1_000), Check::Full);
        // One came and one went: the count is the same, but UIDNEXT moved.
        assert_eq!(check(Some(&saved), &FolderStatus { modseq: Some(501), uid_next: 11, ..s.clone() }, 1_000), Check::Full);
        // The folder was rebuilt.
        assert_eq!(check(Some(&saved), &FolderStatus { modseq: Some(501), uid_validity: 2, ..s.clone() }, 1_000), Check::Full);
        // The counter went backwards: the server lost track.
        assert_eq!(check(Some(&saved), &FolderStatus { modseq: Some(499), ..s.clone() }, 1_000), Check::Full);
        // A day on, a full check all the same.
        assert_eq!(check(Some(&saved), &FolderStatus { modseq: Some(501), ..s.clone() }, 1_000 + RECHECK_CONDSTORE_SECS), Check::Full);
        // A saved key we can't read.
        assert_eq!(check(Some(&("garbage".into(), 1_000)), &s, 1_000), Check::Full);
    }

    #[test]
    fn saved_keys_read_back() {
        let s = FolderStatus { uid_validity: 7, uid_next: 10, messages: 9, unseen: 2, modseq: Some(500) };
        assert_eq!(FolderStatus::from_key(&s.key()), Some(s.clone()));
        let plain = FolderStatus { modseq: None, ..s };
        assert_eq!(FolderStatus::from_key(&plain.key()), Some(plain));
        assert_eq!(FolderStatus::from_key("v1 n2 m3"), None);
        assert_eq!(FolderStatus::from_key("v1 n2 m3 u4 hx"), None);
    }

    #[test]
    fn without_condstore_it_is_checked_in_full_now_and_then() {
        let s = FolderStatus { uid_validity: 1, uid_next: 10, messages: 9, unseen: 2, modseq: None };
        let saved = (s.key(), 1_000);
        assert_eq!(check(Some(&saved), &s, 1_000 + RECHECK_SECS - 1), Check::Skip);
        assert_eq!(check(Some(&saved), &s, 1_000 + RECHECK_SECS), Check::Full);
        // Without a counter, a changed count is all we have: check in full.
        assert_eq!(check(Some(&saved), &FolderStatus { unseen: 1, ..s.clone() }, 1_000), Check::Full);
    }

    #[test]
    fn asks_for_the_change_counter_only_where_there_is_one() {
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let replies = b"a1 OK logged in\r\n* STATUS \"My \\\"Box\\\"\" (UIDVALIDITY 1 UIDNEXT 6 MESSAGES 5 UNSEEN 0 HIGHESTMODSEQ 9)\r\na2 OK done\r\n* STATUS INBOX (UIDVALIDITY 1 UIDNEXT 6 MESSAGES 5 UNSEEN 0)\r\na3 OK done\r\n";
        let script = crate::engine::tests_support::Script::new(replies, sent.clone());
        let mut s = imap::Client::new(script).login("u", "p").map_err(|e| e.0).unwrap();
        assert_eq!(folder_status(&mut s, "My \"Box\"", true).unwrap().and_then(|s| s.modseq), Some(9));
        assert_eq!(folder_status(&mut s, "INBOX", false).unwrap().map(|s| s.modseq), Some(None));
        let sent = String::from_utf8(sent.borrow().clone()).unwrap();
        assert!(sent.contains("a2 STATUS \"My \\\"Box\\\"\" (UIDVALIDITY UIDNEXT MESSAGES UNSEEN HIGHESTMODSEQ)\r\n"), "{sent}");
        assert!(sent.contains("a3 STATUS \"INBOX\" (UIDVALIDITY UIDNEXT MESSAGES UNSEEN)\r\n"), "{sent}");
    }
}
