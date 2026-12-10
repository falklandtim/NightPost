//! Tests for finding and folding quoted earlier messages, with the shapes
//! Gmail, Apple Mail, Outlook and Thunderbird give their replies.

use super::*;

fn parts(text: &str) -> Vec<(bool, String)> {
    text_parts(text).into_iter().map(|p| (p.quoted, p.text)).collect()
}

/// The folded part of `html`, or `None` if nothing was folded. Also checks
/// the fold only added its wrapper: every byte of the email is still there.
fn folded(html: &str) -> Option<String> {
    let out = fold_html(html);
    if out == html {
        return None;
    }
    let open = out.find("<details").expect("a fold");
    let inner = out[open..].find("</summary>").map(|i| open + i + "</summary>".len()).expect("a summary");
    let close = out.rfind("</details>").expect("closed");
    assert_eq!(format!("{}{}{}", &out[..open], &out[inner..close], &out[close + "</details>".len()..]), html, "only the wrapper is added");
    Some(out[inner..close].to_string())
}

#[test]
fn plain_text_without_a_quote_is_one_part() {
    assert_eq!(parts("Hi Ann,\n\nSee you at 7.\n"), [(false, "Hi Ann,\n\nSee you at 7.".to_string())]);
    assert_eq!(parts(""), [(false, String::new())]);
}

#[test]
fn quoted_lines_and_their_attribution_fold() {
    let t = "Sounds good!\n\nOn Mon, 1 Dec 2026 at 10:00, Ann <ann@example.com> wrote:\n> Dinner at 7?\n>\n> Ann\n";
    assert_eq!(parts(t), [(false, "Sounds good!".into()), (true, "On Mon, 1 Dec 2026 at 10:00, Ann <ann@example.com> wrote:\n> Dinner at 7?\n>\n> Ann".into())]);
}

#[test]
fn gmail_attribution_broken_before_wrote_folds() {
    let t = "Yes.\n\nOn Mon, 1 Dec 2026 at 10:00, Ann Long-Name <ann@example.com>\nwrote:\n> Dinner?\n";
    assert_eq!(parts(t), [(false, "Yes.".into()), (true, "On Mon, 1 Dec 2026 at 10:00, Ann Long-Name <ann@example.com>\nwrote:\n> Dinner?".into())]);
}

#[test]
fn answers_between_quoted_lines_stay_in_sight() {
    let t = "> Can you do Tuesday?\nYes.\n\n> And bring the slides?\nWill do.";
    assert_eq!(
        parts(t),
        [(true, "> Can you do Tuesday?".into()), (false, "Yes.".into()), (true, "> And bring the slides?".into()), (false, "Will do.".into())]
    );
}

#[test]
fn outlook_quotes_fold_from_their_header() {
    let t = "Thanks, done.\n\nFrom: Ann <ann@example.com>\nSent: Monday, 1 December 2026 10:00\nTo: Tim\nSubject: Report\n\nCan you send the report?";
    let p = parts(t);
    assert_eq!(p[0], (false, "Thanks, done.".into()));
    assert!(p[1].0 && p[1].1.starts_with("From: Ann") && p[1].1.ends_with("send the report?"), "{p:?}");
    assert_eq!(p.len(), 2);
    let old = parts("Fine.\n\n-----Original Message-----\nFrom: Ann\nHi");
    assert_eq!(old.len(), 2);
    assert!(old[1].0);
}

#[test]
fn gmail_quote_folds() {
    let html = r#"<div dir="ltr">Sounds good, see you then!</div><br><div class="gmail_quote gmail_quote_container"><div dir="ltr" class="gmail_attr">On Mon, Ann wrote:<br></div><blockquote class="gmail_quote" style="margin:0 0 0 .8ex"><div dir="ltr">Dinner at 7?</div></blockquote></div>"#;
    let q = folded(html).expect("folded");
    assert!(q.starts_with("<div class=\"gmail_quote") && q.ends_with("</blockquote></div>"), "{q}");
}

#[test]
fn gmail_quote_inside_a_wrapper_folds() {
    let html = "<html><head><style>p{color:red}</style></head><body><div dir=\"ltr\"><div>Yes.</div><div class=\"gmail_quote\">On Mon, Ann wrote:<blockquote>Hi</blockquote></div></div></body></html>";
    let q = folded(html).expect("folded");
    assert_eq!(q, "<div class=\"gmail_quote\">On Mon, Ann wrote:<blockquote>Hi</blockquote></div>");
}

#[test]
fn apple_mail_quote_folds_with_its_attribution() {
    // Apple Mail: the attribution in a cite of its own, inside a div, then the quote.
    let html = "<html><body><div>Great, thanks.</div><div><br><blockquote type=\"cite\"><div>On 1 Dec 2026, at 10:00, Ann wrote:</div><br></blockquote></div><blockquote type=\"cite\"><div>Dinner at 7?</div></blockquote></body></html>";
    let q = folded(html).expect("folded");
    assert!(q.starts_with("<div><br><blockquote type=\"cite\">") && q.ends_with("Dinner at 7?</div></blockquote>"), "{q}");
}

#[test]
fn thunderbird_attribution_folds_with_the_quote_after_it() {
    let html = "<p>Agreed.</p><div class=\"moz-cite-prefix\">On 01/12/2026 10:00, Ann wrote:<br></div><blockquote type=\"cite\">Dinner?</blockquote><br>";
    assert_eq!(folded(html).as_deref(), Some("<div class=\"moz-cite-prefix\">On 01/12/2026 10:00, Ann wrote:<br></div><blockquote type=\"cite\">Dinner?</blockquote>"));
}

#[test]
fn outlook_web_quote_folds() {
    let html = "<div>Done, thanks.</div><div id=\"appendonsend\"></div><hr style=\"display:inline-block;width:98%\"><div id=\"divRplyFwdMsg\"><b>From:</b> Ann<br><b>Sent:</b> Monday</div><div>Can you send it?</div>";
    let q = folded(html).expect("folded");
    assert!(q.starts_with("<div id=\"appendonsend\">") && q.ends_with("Can you send it?</div>"), "{q}");
}

#[test]
fn nightposts_own_replies_fold() {
    // As crate::mail_html::quote_html writes it.
    let html = "<div>New words</div><div class=\"nightpost-quote\"><div>On 1 Dec, Ann wrote:</div><blockquote type=\"cite\">Earlier</blockquote></div>";
    assert!(folded(html).unwrap().starts_with("<div class=\"nightpost-quote\">"));
}

#[test]
fn what_must_stay_open_does() {
    // No quote.
    assert_eq!(folded("<p>Hello</p>"), None);
    // Nothing written above it: the whole email would vanish.
    assert_eq!(folded("<div class=\"gmail_quote\">On Mon, Ann wrote:<blockquote>Hi</blockquote></div>"), None);
    assert_eq!(folded("<div>&nbsp;<br></div><div class=\"gmail_quote\">On Mon, Ann wrote:</div>"), None);
    // A forward is the point of the email.
    assert_eq!(folded("<div>FYI</div><div class=\"gmail_quote\">---------- Forwarded message ---------<br>From: Ann</div>"), None);
    assert_eq!(folded("<div>FYI</div><blockquote type=\"cite\">Begin forwarded message:</blockquote>"), None);
    // Answers written between quoted lines.
    assert_eq!(folded("<div>See below.</div><blockquote type=\"cite\">Tuesday?</blockquote><div>Yes, Tuesday.</div>"), None);
    // Inside a paragraph a <details> would be moved by the browser.
    assert_eq!(folded("<p>Yes. <span><blockquote type=\"cite\">Hi</blockquote></span></p>"), None);
}

#[test]
fn a_picture_counts_as_something_written() {
    assert!(folded("<div><img src=\"cid:a\"></div><div class=\"gmail_quote\">On Mon, Ann wrote:</div>").is_some());
}

#[test]
fn styles_and_comments_are_not_text() {
    let html = "<style>.x{}</style><!-- a < b --><div class=\"gmail_quote\">On Mon, Ann wrote:</div>";
    assert_eq!(folded(html), None, "nothing written above the quote");
    let html = "<div>Yes</div><div class=\"gmail_quote\">On Mon, Ann wrote:</div><style>.x{}</style><!-- footer -->";
    assert!(folded(html).is_some(), "a style after the quote isn't text after it");
}

#[test]
fn odd_html_never_panics() {
    for html in ["<", "<div class=\"gmail_quote\"", "</div></div><blockquote type=cite>", "a < b <blockquote type=\"cite\">é", "<div>é</div><div class=gmail_quote>ü", "<!--", "<style>"] {
        let _ = fold_html(html);
    }
}
