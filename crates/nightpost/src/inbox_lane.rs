//! The Inbox lane: when push says an account's Inbox changed, sync just
//! that Inbox on a thread of its own, at once.
//!
//! Pushed changes used to queue on the one sync thread, behind any full
//! check of every folder. On Gmail a full check can take over three
//! minutes, so new mail could sit on the server that long, or longer when
//! a second check followed the first. Here they never wait for one.
//!
//! Requests that arrive while a round is running are merged into the next
//! round, one sync per account however many pushes came. The accounts in
//! a round sync side by side, each on its own connection and database
//! handle, so a slow Gmail doesn't hold up iCloud. A full check may sync
//! the same Inbox at the same moment; that's safe, as the store keeps one
//! copy of each message (one row per folder and UID).

use crate::worker::Event;
use crossbeam_channel::{Receiver, Sender};
use nightpost_core::{Account, AccountId, Store};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Instant;

/// Start the Inbox lane. Send an account's id to the returned sender when
/// its Inbox changed on the server.
pub fn spawn(db: PathBuf, ev: Sender<Event>, ctx: eframe::egui::Context) -> Sender<AccountId> {
    let (tx, rx) = crossbeam_channel::unbounded::<AccountId>();
    let _ = std::thread::Builder::new().name("inbox".into()).spawn(move || {
        let store = match Store::open(&db) {
            Ok(s) => s,
            Err(e) => {
                let _ = ev.send(Event::Error(format!("{e:#}")));
                return;
            }
        };
        let changed = || {
            let _ = ev.send(Event::Changed);
            ctx.request_repaint();
        };
        run(&store, &rx, nightpost_core::engine::sync_inbox, changed);
    });
    tx
}

/// Every account asked for so far: the first request (waiting for it),
/// and any others already queued. `None` when the channel has closed.
fn next_round(rx: &Receiver<AccountId>) -> Option<BTreeSet<AccountId>> {
    let mut ids = BTreeSet::from([rx.recv().ok()?]);
    ids.extend(rx.try_iter());
    Some(ids)
}

/// Serve requests until the channel closes: each round syncs the Inbox of
/// every account asked for, side by side, with `sync`, then calls
/// `changed` if any of them worked, so the window reloads.
fn run(store: &Store, rx: &Receiver<AccountId>, sync: impl Fn(&Store, &Account) -> anyhow::Result<usize> + Sync, changed: impl Fn()) {
    while let Some(ids) = next_round(rx) {
        let accounts: Vec<Account> = store.accounts().unwrap_or_default().into_iter().filter(|a| ids.contains(&a.id)).collect();
        // A handle each, opened here: a database handle can move to another
        // thread but not be shared by two.
        let jobs: Vec<(Account, anyhow::Result<Store>)> = accounts.into_iter().map(|a| (a, store.reopen())).collect();
        let sync = &sync;
        let any_ok = std::thread::scope(|scope| {
            let running: Vec<_> = jobs
                .into_iter()
                .map(|(a, handle)| {
                    scope.spawn(move || {
                        let started = Instant::now();
                        // A failure is recorded in the activity log by `sync`.
                        let ok = handle.and_then(|s| sync(&s, &a)).is_ok();
                        // With the "push: … changed" line, this shows how long new mail took to arrive.
                        log::info!("sync: Inbox of account {} checked in {:.1} s{}", a.id, started.elapsed().as_secs_f64(), if ok { "" } else { " (failed)" });
                        ok
                    })
                })
                .collect();
            // Every one joined (not `any`, which would stop at the first
            // that worked). One that panicked counts as failed, and the
            // lane carries on.
            let results: Vec<bool> = running.into_iter().map(|j| j.join().unwrap_or(false)).collect();
            results.contains(&true)
        });
        if any_ok {
            changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    fn scratch_store(name: &str) -> (PathBuf, Store, Vec<AccountId>) {
        let db = std::env::temp_dir().join(format!("np-inbox-lane-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&db);
        let store = Store::open(&db).unwrap();
        nightpost_core::demo::seed(&store).unwrap();
        let ids = store.accounts().unwrap().iter().map(|a| a.id).collect();
        (db, store, ids)
    }

    /// Pushes that pile up while a round runs become one sync per account
    /// in the next round, not one per push.
    #[test]
    fn queued_pushes_merge_into_one_sync_per_account() {
        let (tx, rx) = crossbeam_channel::unbounded();
        for id in [1, 2, 1, 1, 2] {
            tx.send(id).unwrap();
        }
        assert_eq!(next_round(&rx), Some(BTreeSet::from([1, 2])));
        drop(tx);
        assert_eq!(next_round(&rx), None, "the lane stops when the channel closes");
    }

    /// Two accounts' Inboxes sync side by side, so a slow one doesn't hold
    /// up the other, and the window is told once.
    #[test]
    fn accounts_sync_side_by_side_and_the_window_hears() {
        let (db, store, ids) = scratch_store("side");
        assert!(ids.len() >= 2, "the demo has two accounts");
        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send(ids[0]).unwrap();
        tx.send(ids[1]).unwrap();
        drop(tx);
        let synced = Mutex::new(vec![]);
        let told = Mutex::new(0);
        let started = Instant::now();
        let sync = |_: &Store, a: &Account| {
            std::thread::sleep(Duration::from_millis(300));
            synced.lock().unwrap().push(a.id);
            Ok(0)
        };
        run(&store, &rx, sync, || *told.lock().unwrap() += 1);
        assert!(started.elapsed() < Duration::from_millis(550), "side by side, not one after the other: {:?}", started.elapsed());
        let mut synced = synced.into_inner().unwrap();
        synced.sort();
        assert_eq!(synced, ids[..2]);
        assert_eq!(told.into_inner().unwrap(), 1);
        let _ = std::fs::remove_file(&db);
    }

    /// A failed sync isn't reported as a change, and the lane carries on
    /// to the next round.
    #[test]
    fn a_failure_is_not_a_change_and_the_lane_carries_on() {
        let (db, store, ids) = scratch_store("fail");
        let (tx, rx) = crossbeam_channel::unbounded();
        tx.send(ids[0]).unwrap();
        // The last sender: the failing round sends the next push with it,
        // then lets it go, so the lane stops after the second round.
        let later = Mutex::new(Some(tx));
        let rounds = Mutex::new(0);
        let told = Mutex::new(0);
        let sync = |_: &Store, _: &Account| {
            let mut n = rounds.lock().unwrap();
            *n += 1;
            if *n == 1 {
                if let Some(tx) = later.lock().unwrap().take() {
                    tx.send(ids[0]).unwrap();
                }
                return Err(anyhow::anyhow!("server said no"));
            }
            Ok(1)
        };
        run(&store, &rx, sync, || *told.lock().unwrap() += 1);
        assert_eq!(*rounds.lock().unwrap(), 2);
        assert_eq!(told.into_inner().unwrap(), 1, "only the round that worked");
        let _ = std::fs::remove_file(&db);
    }
}
