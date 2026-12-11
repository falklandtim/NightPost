//! Offscreen UI tests for searching (egui_kittest), on the demo accounts.
//! `NIGHTPOST_SHOTS=<dir>` saves screenshots.

use super::ui_tests::{harness, save};
use super::*;

/// A search's rows show the part of the email that matched, not its
/// opening words, so you can see why each was found.
#[test]
fn search_rows_show_the_matching_words() {
    for (name, th) in [("light", theme::MOONLIT_LIGHT), ("dark", theme::MOONLIT_DARK)] {
        let mut h = harness(th);
        h.run_steps(3);
        // Deep in the body of the demo roadmap email, past its usual preview.
        h.state_mut().search = "indexing".into();
        h.state_mut().reload();
        h.run_steps(3);
        let rows: Vec<String> = h.state().rows.iter().map(|r| r.t.snippet.clone()).collect();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert!(rows[0].contains("search indexing ahead of snooze"), "{rows:?}");
        save(&mut h, &format!("search-snippet-{name}"));
    }
}
