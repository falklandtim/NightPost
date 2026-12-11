//! The search thread: runs the conversation list's searches off the UI
//! thread, so typing never waits on the database.
//!
//! Design: one thread with its own connection to the database. It isn't
//! the sync worker's thread, because that one can be busy with a server
//! for seconds at a time. Each search is numbered (its generation). The
//! thread skips any searches that queued up behind a newer one, and the
//! app shows an answer only if it's for the newest search it asked for,
//! so results never arrive out of order. The wait after each keystroke is
//! the app's (`app/search.rs`).

use crossbeam_channel::{Receiver, Sender};
use nightpost_core::{MailboxView, Store, ThreadSummary};
use std::path::PathBuf;

/// How many conversations a search lists, as the list does unsearched.
const LIMIT: usize = 500;

struct Ask {
    generation: u64,
    view: MailboxView,
    query: String,
}

struct Found {
    generation: u64,
    rows: Result<Vec<ThreadSummary>, String>,
}

/// The app's handle on the search thread.
pub struct Searcher {
    tx: Sender<Ask>,
    rx: Receiver<Found>,
    /// The newest search asked for; answers to older ones are dropped.
    latest: u64,
    /// Whether the newest search's answer is still to come.
    waiting: bool,
}

impl Searcher {
    /// Start the thread, searching the database at `db`. `ctx` is asked to
    /// repaint when an answer is ready.
    pub fn spawn(db: PathBuf, ctx: eframe::egui::Context) -> Self {
        let (tx, ask_rx) = crossbeam_channel::unbounded::<Ask>();
        let (found_tx, rx) = crossbeam_channel::unbounded::<Found>();
        std::thread::Builder::new()
            .name("search".into())
            .spawn(move || run(db, ask_rx, found_tx, ctx))
            .expect("spawn search thread");
        Searcher { tx, rx, latest: 0, waiting: false }
    }

    /// Search `view` for `query`, replacing any search still running.
    /// The answer comes from [`Searcher::take`].
    pub fn ask(&mut self, view: MailboxView, query: String) {
        self.latest += 1;
        self.waiting = true;
        // Fails only if the thread is gone; the list then stays as it was.
        let _ = self.tx.send(Ask { generation: self.latest, view, query });
    }

    /// Forget the search in progress, if any: its answer won't be shown.
    pub fn cancel(&mut self) {
        self.latest += 1;
        self.waiting = false;
    }

    /// Whether a search's answer is still to come.
    pub fn waiting(&self) -> bool {
        self.waiting
    }

    /// The newest search's answer, once it's ready; older ones are
    /// dropped. A search that failed gives the error, to log.
    pub fn take(&mut self) -> Option<Result<Vec<ThreadSummary>, String>> {
        let mut out = None;
        while let Ok(found) = self.rx.try_recv() {
            if found.generation == self.latest {
                self.waiting = false;
                out = Some(found.rows);
            }
        }
        out
    }
}

fn run(db: PathBuf, rx: Receiver<Ask>, tx: Sender<Found>, ctx: eframe::egui::Context) {
    let mut store: Option<Store> = None;
    while let Ok(mut ask) = rx.recv() {
        // Typing faster than searches finish: only the newest matters.
        while let Ok(newer) = rx.try_recv() {
            ask = newer;
        }
        if store.is_none() {
            store = Store::open(&db).map_err(|e| log::warn!("search: couldn't open the database: {e:#}")).ok();
        }
        let rows = match &store {
            Some(s) => s.threads(&ask.view, &ask.query, LIMIT).map_err(|e| format!("{e:#}")),
            None => Err("the database couldn't be opened".into()),
        };
        if tx.send(Found { generation: ask.generation, rows }).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
