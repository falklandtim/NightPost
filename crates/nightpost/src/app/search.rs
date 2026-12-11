//! The search box's side of searching: waiting for a pause in typing
//! before searching, and showing the answer from the search thread
//! (`searcher.rs`) when it comes.

use super::*;

/// How long typing has to pause before the search runs. Short enough to
/// feel instant, long enough not to search for every letter of a word.
pub(super) const SEARCH_DELAY: Duration = Duration::from_millis(100);

impl NightPostApp {
    /// The words in the search box changed (typed, pasted or cleared).
    pub(super) fn search_edited(&mut self, ctx: &egui::Context) {
        self.selected = None;
        self.open = None;
        if self.search.trim().is_empty() {
            // Back to the mailbox at once: no search to wait for.
            self.reload();
        } else {
            self.search_due = Some(Instant::now() + SEARCH_DELAY);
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
            Some(Ok(found)) => {
                let rows = found.into_iter().map(|t| Row { t, snoozed_until: None }).collect();
                self.show_rows(rows);
            }
            // The list keeps its last rows; the log says why.
            Some(Err(e)) => log::warn!("search failed: {e}"),
            None => {}
        }
    }

    /// Whether a search has been typed but its rows aren't shown yet.
    pub(super) fn search_pending(&self) -> bool {
        self.search_due.is_some() || self.searcher.waiting()
    }
}
