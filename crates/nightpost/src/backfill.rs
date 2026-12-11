//! The backfill's pace: when to take the next step of bringing the last
//! year's mail onto this computer (`nightpost_core::engine::backfill`).
//!
//! It runs on the `server-search` thread (`searcher.rs`), between
//! searches, on the same kept connections, so it adds no connection to
//! any server and a search never waits behind more than one small step.
//! It starts a little after launch, so the first sync goes first; takes
//! one account at a time, one batch at a time, with a pause between, so
//! it stays in the background; and once every account is done, looks
//! again some hours later (for folders sync has reached since, and for
//! mail that was missing because a step failed).
//!
//! Desktop only: the phone keeps only the newest mail (Tim, 2026-12-11).

use nightpost_core::engine::{Backfill, ServerSearch};
use nightpost_core::{Account, Store};
use std::time::{Duration, Instant};

/// How long after launch the backfill starts: the first sync goes first.
const START: Duration = Duration::from_secs(120);
/// The pause between steps, so the backfill takes a share of the server's
/// time, not all of it, and Gmail's download limits aren't troubled.
const PAUSE: Duration = Duration::from_secs(3);
/// How long after a finished pass to look again.
const AGAIN: Duration = Duration::from_secs(6 * 60 * 60);

/// Where the backfill is: the accounts left in this pass, and when the
/// next step is due.
pub struct Pace {
    /// When the next step is due.
    pub due: Instant,
    /// The accounts this pass still has to finish, the current one first.
    /// Empty between passes: the next step starts a new pass.
    left: Vec<Account>,
    /// Emails the current account's steps have brought down, for the log.
    added: usize,
}

impl Pace {
    /// The first pass is due a little after launch.
    pub fn new(now: Instant) -> Self {
        Pace { due: now + START, left: Vec::new(), added: 0 }
    }

    /// Take one step for the current account, and set when the next one is
    /// due. Blocks on the network for the step. A failure is logged, and
    /// the account waits for the next pass.
    pub fn step(&mut self, store: &Store, search: &mut ServerSearch, now: Instant) {
        if self.left.is_empty() {
            self.left = store.accounts().unwrap_or_default();
            self.added = 0;
        }
        let Some(account) = self.left.first().cloned() else {
            // No accounts yet.
            self.due = now + AGAIN;
            return;
        };
        let finished = match search.backfill(store, &account, chrono::Utc::now()) {
            Ok(Backfill::More { added, .. }) => {
                self.added += added;
                false
            }
            Ok(Backfill::Done) => {
                if self.added > 0 {
                    log::info!("backfill: account {}: {} older emails from the last year downloaded", account.id, self.added);
                }
                true
            }
            Err(e) => {
                // The id, not the address: this goes to the log.
                log::warn!("backfill: account {}: {e:#}", account.id);
                true
            }
        };
        if finished {
            self.left.remove(0);
            self.added = 0;
        }
        self.due = now + if self.left.is_empty() { AGAIN } else { PAUSE };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pass works through every demo account, pausing between steps,
    /// then waits hours for the next one.
    #[test]
    fn a_pass_covers_every_account_then_rests() {
        let p = std::env::temp_dir().join(format!("nightpost-pace-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let store = Store::open(&p).unwrap();
        nightpost_core::demo::seed(&store).unwrap();
        let accounts = store.accounts().unwrap().len();
        let now = Instant::now();
        let mut pace = Pace::new(now);
        assert_eq!(pace.due, now + START);
        let mut search = ServerSearch::default();
        let mut steps = 0;
        loop {
            pace.step(&store, &mut search, now);
            steps += 1;
            if pace.due == now + AGAIN {
                break;
            }
            assert_eq!(pace.due, now + PAUSE);
            assert!(steps < 20, "the pass never ended");
        }
        // One account has a year-old email to bring down (two steps); the
        // others are done at once.
        assert_eq!(steps, accounts + 1);
        assert_eq!(store.threads(&nightpost_core::MailboxView::Everything, "renewal", 10).unwrap().len(), 1);
        let _ = std::fs::remove_file(&p);
    }
}
