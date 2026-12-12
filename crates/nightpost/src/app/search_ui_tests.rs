//! Offscreen UI tests for searching (egui_kittest), on the demo accounts.
//! `NIGHTPOST_SHOTS=<dir>` saves screenshots.

use super::ui_tests::{harness, save};
use super::*;
use super::list::{list_layout, ListExtras};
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
    // The servers are still being asked about it.
    h.get_by_label("Searching older mail on the server…");
    wait_for_server(&mut h);
    h.run_steps(1);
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

/// Run frames until the servers' answer is in and shown (at most 10 s).
fn wait_for_server(h: &mut Harness<'static, NightPostApp>) {
    let until = Instant::now() + Duration::from_secs(10);
    while h.state().search_pending() || h.state().server.due.is_some() || h.state().searcher.server_waiting() {
        assert!(Instant::now() < until, "the server search never finished");
        std::thread::sleep(Duration::from_millis(10));
        h.run_steps(1);
    }
    wait_for_search(h);
}

/// Older mail that isn't on this computer is found on the server (the
/// demo accounts' pretend one), and listed after the local finds under
/// "From the server", while the line under the list says it's looking.
#[test]
fn search_finds_older_mail_on_the_server() {
    for (name, th) in [("light", theme::MOONLIT_LIGHT), ("dark", theme::MOONLIT_DARK)] {
        let mut h = harness(th);
        h.run_steps(3);
        // "notes" is in the roadmap email here, and in the kickoff notes
        // on the work account's server.
        type_search(&mut h, "notes OR kickoff");
        wait_for_search(&mut h);
        assert!(h.state().server.due.is_some());
        assert_eq!(h.state().server_note().as_deref(), Some("Searching older mail on the server…"));
        wait_for_server(&mut h);
        let found = subjects(&h);
        let from = h.state().server.from.expect("a section from the server");
        assert_eq!(found.get(from).map(String::as_str), Some("Northwind kickoff notes"), "{found:?}");
        assert!(from > 0, "the local finds come first: {found:?}");
        assert_eq!(h.state().server_note(), None);
        let s = h.state();
        let extras = ListExtras { server_from: s.server.from, footer: s.server_note(), ..Default::default() };
        let headings: Vec<String> = list_layout(&s.rows, true, &extras, Utc::now())
            .into_iter()
            .filter_map(|(_, _, item)| match item {
                ListItem::Header(t) => Some(t),
                ListItem::Row(_) => None,
            })
            .collect();
        assert_eq!(headings.iter().filter(|t| t.starts_with(FROM_THE_SERVER)).count(), 1, "{headings:?}");
        h.run_steps(2);
        save(&mut h, &format!("search-from-server-{name}"));
    }
}

/// Typing on before the servers answer: the answer to the old words isn't
/// shown with the new ones.
#[test]
fn a_server_answer_for_old_words_is_dropped() {
    let mut h = harness(theme::MOONLIT_LIGHT);
    h.run_steps(3);
    type_search(&mut h, "kickoff");
    wait_for_search(&mut h);
    h.state_mut().server.due = Some(Instant::now());
    h.run_steps(1);
    assert!(h.state().searcher.server_waiting());
    type_search(&mut h, "roadmap");
    wait_for_search(&mut h);
    // The kickoff answer arrives while the roadmap search waits for its own.
    std::thread::sleep(Duration::from_millis(300));
    h.run_steps(2);
    assert!(h.state().server.threads.is_empty());
    wait_for_server(&mut h);
    assert!(h.state().server.from.is_none());
    assert!(!subjects(&h).iter().any(|s| s.contains("kickoff")), "{:?}", subjects(&h));
}

/// A snoozed conversation is out of the Inbox but still found by a
/// search, its row showing when it wakes, as in Snoozed.
#[test]
fn search_finds_snoozed_mail_with_its_wake_time() {
    let mut h = harness(theme::MOONLIT_LIGHT);
    h.run_steps(3);
    type_search(&mut h, "indexing");
    wait_for_search(&mut h);
    let t = h.state().rows[0].t.clone();
    let wakes = Utc::now() + chrono::Duration::days(3);
    h.state().store.snooze(t.account_id, &t.thread_key, wakes).unwrap();

    type_search(&mut h, "");
    h.state_mut().reload();
    h.run_steps(1);
    assert!(!h.state().rows.iter().any(|r| r.t.thread_key == t.thread_key), "out of the Inbox");

    type_search(&mut h, "indexing");
    wait_for_search(&mut h);
    let row = h.state().rows.iter().find(|r| r.t.thread_key == t.thread_key).map(|r| r.snoozed_until);
    assert_eq!(row.flatten().map(|d| d.timestamp()), Some(wakes.timestamp()), "found, with its wake time");
    save(&mut h, "search-finds-snoozed");
}
