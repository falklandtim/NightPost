//! Offscreen UI tests for searching (egui_kittest), on the demo accounts.
//! `NIGHTPOST_SHOTS=<dir>` saves screenshots.

use super::ui_tests::{harness, save};
use super::*;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

/// Run frames until the search thread's answer is shown (at most 5 s).
pub(super) fn wait_for_search(h: &mut Harness<'static, NightPostApp>) {
    let until = Instant::now() + Duration::from_secs(5);
    while h.state().search_pending() {
        assert!(Instant::now() < until, "the search never finished");
        std::thread::sleep(Duration::from_millis(5));
        h.run_steps(1);
    }
    h.run_steps(1);
}

fn subjects(h: &Harness<'static, NightPostApp>) -> Vec<String> {
    h.state().rows.iter().map(|r| r.t.subject.clone()).collect()
}

/// Type into the search box, as the toolbar does.
fn type_search(h: &mut Harness<'static, NightPostApp>, words: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().search = words.into();
    h.state_mut().search_edited(&ctx);
}

/// A search's rows show the part of the email that matched, not its
/// opening words, with the matching word highlighted.
#[test]
fn search_rows_show_the_matching_words() {
    for (name, th) in [("light", theme::MOONLIT_LIGHT), ("dark", theme::MOONLIT_DARK)] {
        let mut h = harness(th);
        h.run_steps(3);
        // Deep in the body of the demo roadmap email, past its usual preview.
        type_search(&mut h, "indexing");
        wait_for_search(&mut h);
        let rows: Vec<String> = h.state().rows.iter().map(|r| r.t.snippet.clone()).collect();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(rows[0].contains("search indexing ahead of snooze"), "{rows:?}");
        let marked: Vec<&str> = h.state().rows[0].t.snippet_parts().into_iter().filter(|(_, hit)| *hit).map(|(w, _)| w).collect();
        assert_eq!(marked, ["indexing"]);
        save(&mut h, &format!("search-snippet-{name}"));
    }
}

/// Typing doesn't search on every letter: the list waits for a pause,
/// then shows the newest search's rows, never an older one's.
#[test]
fn typing_searches_once_it_pauses() {
    let mut h = harness(theme::MOONLIT_LIGHT);
    h.run_steps(3);
    let inbox = subjects(&h);
    type_search(&mut h, "roadm");
    // Nothing searched yet: the list is as it was.
    assert!(h.state().search_due.is_some());
    assert_eq!(subjects(&h), inbox);
    type_search(&mut h, "roadmap");
    wait_for_search(&mut h);
    assert!(h.state().search_due.is_none());
    let found = subjects(&h);
    assert!(!found.is_empty() && found.iter().all(|s| s.to_lowercase().contains("roadmap")), "{found:?}");
    // Two searches sent back to back: only the second's answer is shown.
    h.state_mut().search = "indexing".into();
    h.state_mut().reload();
    h.state_mut().search = "zzzz-nothing-matches".into();
    h.state_mut().reload();
    wait_for_search(&mut h);
    assert!(subjects(&h).is_empty(), "{:?}", subjects(&h));
    h.get_by_label("No conversations match your search.");
}

/// Clearing the search goes straight back to the mailbox, and an answer
/// still on its way for the old search isn't shown over it.
#[test]
fn clearing_the_search_drops_its_answer() {
    let mut h = harness(theme::MOONLIT_LIGHT);
    h.run_steps(3);
    let inbox = subjects(&h);
    h.state_mut().search = "indexing".into();
    h.state_mut().reload();
    type_search(&mut h, "");
    assert_eq!(subjects(&h), inbox);
    std::thread::sleep(Duration::from_millis(200));
    h.run_steps(3);
    assert!(!h.state().search_pending());
    assert_eq!(subjects(&h), inbox);
}

/// All mail from one sender, across folders and tabs (a search, so the
/// tabs go).
#[test]
fn show_sender_lists_their_mail() {
    let mut h = harness(theme::MOONLIT_LIGHT);
    h.run_steps(3);
    h.state_mut().category = nightpost_core::category::PRIMARY;
    h.state_mut().show_sender("hello@kowhai.demo");
    wait_for_search(&mut h);
    assert!(!h.state().tabs_shown());
    assert_eq!(subjects(&h).len(), 1);
}
