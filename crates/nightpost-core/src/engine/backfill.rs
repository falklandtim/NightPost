//! Backfill: bringing the last year's mail onto this computer, so a search
//! finds it without asking the server, and finds it on a plane.
//!
//! A first sync takes only the newest [`super::INITIAL_WINDOW`] emails of
//! each folder. The backfill fills in the rest of the last
//! [`BACKFILL_DAYS`], a small batch at a time, newest first, through the
//! server search's own path (`server_search.rs`): the same folders (Gmail's
//! All Mail; elsewhere every folder but Trash and Spam), the same
//! read-only `EXAMINE`, the same kept connection, and the same downloads
//! (copies of known mail filed from the local copy, the rest without their
//! attachments). Each batch is one `UID SEARCH SINCE <a year ago>`, and
//! what's here is left out, so nothing needs remembering between batches
//! or launches: the server says what's still missing.
//!
//! Desktop only (Tim, 2026-12-11): a year of mail is too much for the phone.
//! The caller runs it in the background (the desktop's `server-search`
//! thread, between searches) and paces it. Phase 4 of `docs/tasks/search.md`.

use super::*;
use crate::search::ImapSearch;

/// How far back the backfill goes: older mail is found by asking the
/// server (Tim's choice: the last year, plus the server for the rest).
pub const BACKFILL_DAYS: i64 = 365;

/// How many emails one step downloads, per account. Small, so a search
/// typed meanwhile (which waits for the step) isn't held up for long.
pub const BACKFILL_BATCH: usize = 20;

/// How an account's backfill stands after a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backfill {
    /// Some came down; `left` more are still on the server. Step again.
    More { added: usize, left: usize },
    /// Nothing more to do for now: the last year is here, or the last step
    /// got no further (mail that can't be saved, such as NightPost's own
    /// sync state, stays "missing" for good).
    Done,
}

/// The search for mail since `since`, in IMAP's date form (`1-Dec-2025`).
/// IMAP's SINCE compares the date the server received the email.
pub fn since_criteria(since: chrono::NaiveDate) -> ImapSearch {
    ImapSearch { criteria: format!("SINCE {}", since.format("%-d-%b-%Y")), utf8: false }
}

impl ServerSearch {
    /// One step of `account`'s backfill: download up to [`BACKFILL_BATCH`]
    /// of the newest emails from the last [`BACKFILL_DAYS`] that aren't
    /// here. Blocks on the network. The demo accounts fill in from their
    /// pretend server (`demo::backfill`).
    pub fn backfill(&mut self, store: &Store, account: &Account, now: chrono::DateTime<chrono::Utc>) -> Result<Backfill> {
        let since = now - chrono::Duration::days(BACKFILL_DAYS);
        let found = if account.demo {
            crate::demo::backfill(store, account, since, BACKFILL_BATCH)?
        } else {
            self.run(store, account, &since_criteria(since.date_naive()), BACKFILL_BATCH)?
        };
        Ok(self.backfill_progress(account.id, &found))
    }

    /// Whether `found`, a step's result, leaves more to do. A step that
    /// left as much missing as the one before got nowhere: without this
    /// check, an email that can't be saved would be fetched for ever.
    pub(super) fn backfill_progress(&mut self, account: AccountId, found: &ServerFound) -> Backfill {
        let before = self.backfill_missing.insert(account, found.missing);
        if found.missing == 0 || found.fetched == 0 || before.is_some_and(|b| found.missing >= b) {
            // The next pass starts afresh.
            self.backfill_missing.remove(&account);
            return Backfill::Done;
        }
        Backfill::More { added: found.fetched, left: found.missing.saturating_sub(found.fetched) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(missing: usize, fetched: usize) -> ServerFound {
        ServerFound { missing, fetched, threads: Vec::new() }
    }

    #[test]
    fn dates_are_in_imaps_form() {
        let d = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).unwrap();
        assert_eq!(since_criteria(d).criteria, "SINCE 1-Dec-2025");
        let d = chrono::NaiveDate::from_ymd_opt(2026, 3, 14).unwrap();
        assert_eq!(since_criteria(d).criteria, "SINCE 14-Mar-2026");
    }

    /// Steps carry on while the missing count falls, and stop when it's
    /// done or stuck, and the next pass starts again.
    #[test]
    fn stops_when_done_or_stuck() {
        let mut s = ServerSearch::default();
        assert_eq!(s.backfill_progress(AccountId::from(1), &found(50, 20)), Backfill::More { added: 20, left: 30 });
        assert_eq!(s.backfill_progress(AccountId::from(1), &found(30, 20)), Backfill::More { added: 20, left: 10 });
        // Another account's steps don't count against this one.
        assert_eq!(s.backfill_progress(AccountId::from(2), &found(40, 20)), Backfill::More { added: 20, left: 20 });
        // Two emails that can't be saved: fetched again, still missing.
        assert_eq!(s.backfill_progress(AccountId::from(1), &found(2, 2)), Backfill::More { added: 2, left: 0 });
        assert_eq!(s.backfill_progress(AccountId::from(1), &found(2, 2)), Backfill::Done);
        // The next pass is allowed its first step again.
        assert_eq!(s.backfill_progress(AccountId::from(1), &found(2, 2)), Backfill::More { added: 2, left: 0 });
        assert_eq!(s.backfill_progress(AccountId::from(2), &found(0, 0)), Backfill::Done);
    }

    /// The demo accounts' pretend server: the last year's older mail comes
    /// down, mail from before then doesn't, and then there's nothing to do.
    #[test]
    fn demo_accounts_fill_in_the_last_year() {
        let p = std::env::temp_dir().join(format!("nightpost-backfill-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let store = Store::open(&p).unwrap();
        crate::demo::seed(&store).unwrap();
        let mut s = ServerSearch::default();
        let local = |q: &str| store.threads(&MailboxView::Everything, q, 10).unwrap();
        assert!(local("renewal").is_empty());
        let now = chrono::Utc::now();
        let mut added = 0;
        for account in store.accounts().unwrap() {
            while let Backfill::More { added: n, .. } = s.backfill(&store, &account, now).unwrap() {
                added += n;
            }
        }
        assert_eq!(added, 1, "only the renewal is from the last year");
        assert_eq!(local("renewal").len(), 1);
        assert!(local("kickoff").is_empty(), "two years old: left on the server");
        let _ = std::fs::remove_file(&p);
    }
}
