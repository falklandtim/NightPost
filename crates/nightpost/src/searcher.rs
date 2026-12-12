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
//!
//! A second thread asks the mail servers about mail that isn't on this
//! computer (`engine::ServerSearch`), once typing has paused for longer.
//! It downloads what it finds and says which conversations it added; the
//! app then searches locally again, and lists them in a section of their
//! own. It keeps its connections open between searches. Answers are for a
//! query, not a generation: a local search run again for another reason
//! (a sync finishing) mustn't throw away the server's answer.
//!
//! Between searches, the same thread brings the last year's mail onto this
//! computer, a small batch at a time (`backfill.rs`), on the same
//! connections; a search waits for at most one batch.

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use nightpost_core::engine::{ServerFound, ServerSearch};
use chrono::{DateTime, Utc};
use nightpost_core::{MailboxView, Store, ThreadSummary};
use std::path::PathBuf;
use std::time::Instant;

/// How many conversations a search lists, as the list does unsearched.
const LIMIT: usize = 500;

/// A search's conversations, best first, each with when it wakes if it's
/// snoozed: a search finds snoozed mail too.
pub type Rows = Vec<(ThreadSummary, Option<DateTime<Utc>>)>;

struct Ask {
    generation: u64,
    view: MailboxView,
    query: String,
}

struct Found {
    generation: u64,
    rows: Result<Rows, String>,
}

/// The servers' answer to a search, from [`Searcher::take_server`].
pub struct ServerAnswer {
    /// What the servers had that wasn't here, all accounts together.
    pub found: ServerFound,
    /// Accounts whose server couldn't be searched, with why, to log.
    pub failed: Vec<String>,
}

struct ServerDone {
    query: String,
    answer: ServerAnswer,
}

/// The app's handle on the search threads.
pub struct Searcher {
    tx: Sender<Ask>,
    rx: Receiver<Found>,
    /// The newest search asked for; answers to older ones are dropped.
    latest: u64,
    /// Whether the newest search's answer is still to come.
    waiting: bool,
    /// The newest search's words, for asking the servers.
    last_query: String,
    server_tx: Sender<String>,
    server_rx: Receiver<ServerDone>,
    /// The query the servers were last asked about, while the answer is
    /// still to come.
    server_waiting: Option<String>,
}

impl Searcher {
    /// Start the thread, searching the database at `db`. `ctx` is asked to
    /// repaint when an answer is ready.
    pub fn spawn(db: PathBuf, ctx: eframe::egui::Context) -> Self {
        let (tx, ask_rx) = crossbeam_channel::unbounded::<Ask>();
        let (found_tx, rx) = crossbeam_channel::unbounded::<Found>();
        let db_for_server = db.clone();
        let local_ctx = ctx.clone();
        std::thread::Builder::new()
            .name("search".into())
            .spawn(move || run(db, ask_rx, found_tx, local_ctx))
            .expect("spawn search thread");
        let (server_tx, server_ask_rx) = crossbeam_channel::unbounded::<String>();
        let (server_done_tx, server_rx) = crossbeam_channel::unbounded::<ServerDone>();
        let repaint = ctx.clone();
        // Without the thread, searches still work, on the mail here: asking
        // the servers then finds the channel closed and gives up.
        if let Err(e) = std::thread::Builder::new()
            .name("server-search".into())
            .spawn(move || run_server(db_for_server, server_ask_rx, server_done_tx, repaint))
        {
            log::warn!("server search: couldn't start its thread: {e}");
        }
        Searcher { tx, rx, latest: 0, waiting: false, last_query: String::new(), server_tx, server_rx, server_waiting: None }
    }

    /// Search `view` for `query`, replacing any search still running.
    /// The answer comes from [`Searcher::take`].
    pub fn ask(&mut self, view: MailboxView, query: String) {
        self.latest += 1;
        self.waiting = true;
        self.last_query = query.clone();
        // Fails only if the thread is gone; the list then stays as it was.
        let _ = self.tx.send(Ask { generation: self.latest, view, query });
    }

    /// Forget the search in progress, if any: its answer won't be shown.
    /// The servers' answer, if one is coming, isn't wanted either.
    pub fn cancel(&mut self) {
        self.latest += 1;
        self.waiting = false;
        self.server_waiting = None;
    }

    /// Don't show the servers' answer to the search in progress, if one
    /// is coming: the search has changed.
    pub fn cancel_server(&mut self) {
        self.server_waiting = None;
    }

    /// Ask the mail servers about the newest search (see the module
    /// notes). The answer comes from [`Searcher::take_server`].
    pub fn ask_server(&mut self) {
        if self.last_query.trim().is_empty() {
            return;
        }
        self.server_waiting = Some(self.last_query.clone());
        // Fails only if the thread is gone: no answer, as if nothing was found.
        if self.server_tx.send(self.last_query.clone()).is_err() {
            self.server_waiting = None;
        }
    }

    /// Whether the servers' answer to the newest search is still to come.
    pub fn server_waiting(&self) -> bool {
        self.server_waiting.is_some()
    }

    /// The servers' answer to the newest search, once it's ready.
    /// Answers to searches since replaced are dropped.
    pub fn take_server(&mut self) -> Option<ServerAnswer> {
        let mut out = None;
        while let Ok(done) = self.server_rx.try_recv() {
            if self.server_waiting.as_deref() == Some(done.query.as_str()) {
                self.server_waiting = None;
                out = Some(done.answer);
            }
        }
        out
    }

    /// Whether a search's answer is still to come.
    pub fn waiting(&self) -> bool {
        self.waiting
    }

    /// The newest search's answer, once it's ready; older ones are
    /// dropped. A search that failed gives the error, to log.
    pub fn take(&mut self) -> Option<Result<Rows, String>> {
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
            Some(s) => s.search_threads(&ask.view, &ask.query, LIMIT).map_err(|e| format!("{e:#}")),
            None => Err("the database couldn't be opened".into()),
        };
        if tx.send(Found { generation: ask.generation, rows }).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

fn run_server(db: PathBuf, rx: Receiver<String>, tx: Sender<ServerDone>, ctx: eframe::egui::Context) {
    let mut store: Option<Store> = None;
    let mut search = ServerSearch::default();
    let mut backfill = crate::backfill::Pace::new(Instant::now());
    loop {
        // A search, or else the backfill's next step when it's due.
        let mut query = match rx.recv_timeout(backfill.due.saturating_duration_since(Instant::now())) {
            Ok(query) => query,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                if store.is_none() {
                    store = Store::open(&db).map_err(|e| log::warn!("backfill: couldn't open the database: {e:#}")).ok();
                }
                match &store {
                    Some(s) => backfill.step(s, &mut search, Instant::now()),
                    // Try again at the next step's time, not straight away.
                    None => backfill = crate::backfill::Pace::new(Instant::now()),
                }
                continue;
            }
        };
        // A server search takes a while; only the newest one matters.
        while let Ok(newer) = rx.try_recv() {
            query = newer;
        }
        if store.is_none() {
            store = Store::open(&db).map_err(|e| log::warn!("server search: couldn't open the database: {e:#}")).ok();
        }
        let mut answer = ServerAnswer { found: ServerFound::default(), failed: Vec::new() };
        match &store {
            Some(s) => {
                for account in s.accounts().unwrap_or_default() {
                    match search.search(s, &account, &query) {
                        Ok(found) => answer.found.merge(found),
                        // The account's id, not its address: this goes to the log.
                        Err(e) => answer.failed.push(format!("account {}: {e:#}", account.id)),
                    }
                }
            }
            None => answer.failed.push("the database couldn't be opened".into()),
        }
        if tx.send(ServerDone { query, answer }).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
