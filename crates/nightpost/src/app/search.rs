//! The search box's side of searching: waiting for a pause in typing
//! before searching, and showing the answer from the search thread
//! (`searcher.rs`) when it comes.
//!
//! The mail servers are asked too, after a longer pause, for mail that
//! isn't on this computer. What they find is downloaded, so the local
//! search finds it as well; those conversations are listed after the
//! local ones, under "From the server", so the list doesn't reshuffle
//! under the pointer when they arrive.

use super::*;

/// How long typing has to pause before the search runs. Short enough to
/// feel instant, long enough not to search for every letter of a word.
pub(super) const SEARCH_DELAY: Duration = Duration::from_millis(100);

/// How long typing has to pause before the servers are asked. Longer
/// than [`SEARCH_DELAY`]: each ask is a round trip to every account's
/// server, so not for every half-typed word.
pub(super) const SERVER_DELAY: Duration = Duration::from_millis(900);

/// The heading over the conversations the servers found.
pub(super) const FROM_THE_SERVER: &str = "From the server";

/// The servers' part of the current search.
#[derive(Default)]
pub(super) struct ServerFinds {
    /// When to ask the servers about the search being typed.
    pub(super) due: Option<Instant>,
    /// The conversations the servers found that weren't here before.
    pub(super) threads: HashSet<(AccountId, String)>,
    /// Where they start in the list's rows, if any are listed.
    pub(super) from: Option<usize>,
    /// Matching emails left on the server, past what was downloaded.
    pub(super) more: usize,
    /// Some server couldn't be searched (the log says why).
    pub(super) failed: bool,
}

impl NightPostApp {
    /// The words in the search box changed (typed, pasted or cleared).
    pub(super) fn search_edited(&mut self, ctx: &egui::Context) {
        self.selected = None;
        self.open = None;
        // Another search: what the servers found for the last one doesn't
        // apply, and their answer to it isn't wanted.
        self.server = ServerFinds::default();
        self.searcher.cancel_server();
        if self.search.trim().is_empty() {
            // Back to the mailbox at once: no search to wait for.
            self.reload();
        } else {
            self.search_due = Some(Instant::now() + SEARCH_DELAY);
            self.server.due = Some(Instant::now() + SERVER_DELAY);
            ctx.request_repaint_after(SEARCH_DELAY);
        }
    }

    /// Each frame: run the search once typing has paused, and show its
    /// rows when they arrive.
    pub(super) fn poll_search(&mut self, ctx: &egui::Context) {
        if let Some(due) = self.search_due {
            let now = Instant::now();
            if now >= due {
                self.reload();
            } else {
                ctx.request_repaint_after(due - now);
            }
        }
        match self.searcher.take() {
            Some(Ok(found)) => self.show_search_rows(found),
            // The list keeps its last rows; the log says why.
            Some(Err(e)) => log::warn!("search failed: {e}"),
            None => {}
        }
        self.poll_server(ctx);
    }

    /// Show a search's rows: the local finds first, best first, then the
    /// servers' finds under their own heading.
    /// Snoozed conversations show when they wake, as in Snoozed.
    fn show_search_rows(&mut self, found: crate::searcher::Rows) {
        let finds = &self.server.threads;
        let (from_server, here): (crate::searcher::Rows, crate::searcher::Rows) = found.into_iter().partition(|(t, _)| finds.contains(&(t.account_id, t.thread_key.clone())));
        let rows = here.into_iter().chain(from_server).map(|(t, snoozed_until)| Row { t, snoozed_until }).collect();
        self.show_rows(rows);
        let finds = &self.server.threads;
        self.server.from = self.rows.iter().position(|r| finds.contains(&(r.t.account_id, r.t.thread_key.clone())));
    }

    /// Ask the servers once typing has paused for long enough, and take
    /// their answer when it comes.
    fn poll_server(&mut self, ctx: &egui::Context) {
        if let Some(due) = self.server.due {
            let now = Instant::now();
            // After the local search has been sent, so it's for those words.
            if now >= due && self.search_due.is_none() {
                self.server.due = None;
                self.searcher.ask_server();
            } else {
                ctx.request_repaint_after(due.saturating_duration_since(now).max(SEARCH_DELAY));
            }
        }
        let Some(answer) = self.searcher.take_server() else { return };
        for e in &answer.failed {
            log::warn!("server search failed: {e}");
        }
        self.server.failed = !answer.failed.is_empty();
        self.server.more = answer.found.missing.saturating_sub(answer.found.fetched);
        // A conversation listed already (an older email of it was found)
        // stays where it is.
        let listed: HashSet<(AccountId, String)> = self.rows.iter().map(|r| (r.t.account_id, r.t.thread_key.clone())).collect();
        self.server.threads = answer.found.threads.into_iter().filter(|k| !listed.contains(k)).collect();
        if !self.server.threads.is_empty() {
            // Search again: the downloaded mail is here now.
            self.reload();
        }
    }

    /// The line under a search's results about the servers' part, if any.
    pub(super) fn server_note(&self) -> Option<String> {
        if self.search.trim().is_empty() {
            None
        } else if self.searcher.server_waiting() || self.server.due.is_some() {
            Some("Searching older mail on the server…".into())
        } else if self.server.failed {
            Some("Couldn't search older mail on the server.".into())
        } else if self.server.more > 0 {
            let n = self.server.more;
            Some(format!("{n} more on the server. Add words to narrow the search."))
        } else {
            None
        }
    }

    /// Whether a search has been typed but its rows aren't shown yet.
    pub(super) fn search_pending(&self) -> bool {
        self.search_due.is_some() || self.searcher.waiting()
    }
}
