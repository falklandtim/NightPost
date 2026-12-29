//! Tests for the query parser and its server forms. What the queries find
//! in a database is tested in `store/search/tests.rs`.

use super::*;
use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};

/// Thursday 10 December 2026, 15:30 local time.
fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 10, 15, 30, 0).unwrap()
}

fn parse(q: &str) -> Option<Node> {
    Query::parse_at(q, now()).root
}

fn canon(q: &str) -> String {
    Query::parse_at(q, now()).canonical()
}

fn words(field: Option<Field>, text: &str, phrase: bool) -> Node {
    Node::Term(Term::Words { field, text: text.into(), phrase })
}

fn word(text: &str) -> Node {
    words(None, text, false)
}

fn midnight(y: i32, m: u32, d: u32) -> DateTime<Utc> {
    Local.from_local_datetime(&NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(0, 0, 0).unwrap()).unwrap().with_timezone(&Utc)
}

#[test]
fn words_phrases_and_fields() {
    assert_eq!(parse("invoice"), Some(word("invoice")));
    assert_eq!(parse("  invoice   march "), Some(Node::And(vec![word("invoice"), word("march")])));
    assert_eq!(parse("\"quarterly report\""), Some(words(None, "quarterly report", true)));
    assert_eq!(parse("from:anna"), Some(words(Some(Field::From), "anna", false)));
    assert_eq!(parse("FROM:anna"), Some(words(Some(Field::From), "anna", false)));
    assert_eq!(parse("from:\"Anna Smith\""), Some(words(Some(Field::From), "Anna Smith", true)));
    assert_eq!(parse("to:kim cc:lee"), Some(Node::And(vec![words(Some(Field::To), "kim", false), words(Some(Field::Cc), "lee", false)])));
    assert_eq!(parse("filename:pdf"), Some(words(Some(Field::Filename), "pdf", false)));
    assert_eq!(
        parse("subject:(dinner -lunch)"),
        Some(Node::And(vec![words(Some(Field::Subject), "dinner", false), Node::Not(Box::new(words(Some(Field::Subject), "lunch", false)))]))
    );
}

/// Gmail's precedence: OR binds tighter than the space between words.
#[test]
fn or_not_and_groups() {
    assert_eq!(parse("a b OR c"), Some(Node::And(vec![word("a"), Node::Or(vec![word("b"), word("c")])])));
    assert_eq!(parse("(a b) OR c"), Some(Node::Or(vec![Node::And(vec![word("a"), word("b")]), word("c")])));
    assert_eq!(parse("{a b c}"), Some(Node::Or(vec![word("a"), word("b"), word("c")])));
    assert_eq!(parse("a AND b"), parse("a b"));
    assert_eq!(parse("-spam"), Some(Node::Not(Box::new(word("spam")))));
    assert_eq!(parse("--spam"), Some(word("spam")));
    assert_eq!(parse("-(a OR b)"), Some(Node::Not(Box::new(Node::Or(vec![word("a"), word("b")])))));
    // Lower-case "or" is a word, as in Gmail; so is a hyphenated word.
    assert_eq!(parse("this or that"), Some(Node::And(vec![word("this"), word("or"), word("that")])));
    assert_eq!(parse("e-mail"), Some(word("e-mail")));
}

#[test]
fn flags_places_and_tabs() {
    assert_eq!(parse("is:unread"), Some(Node::Term(Term::Is(Flag::Unread))));
    assert_eq!(parse("is:Starred"), Some(Node::Term(Term::Is(Flag::Starred))));
    assert_eq!(parse("is:pinned"), Some(Node::Term(Term::Is(Flag::Pinned))));
    assert_eq!(parse("has:attachment"), Some(Node::Term(Term::HasAttachment)));
    assert_eq!(parse("in:sent"), Some(Node::Term(Term::In("sent".into()))));
    assert_eq!(parse("label:\"Tax 2026\""), Some(Node::Term(Term::Label("Tax 2026".into()))));
    assert_eq!(parse("category:promotions"), Some(Node::Term(Term::Category("promotions".into()))));
    assert!(Query::parse("in:trash a").wants_bin());
    assert!(Query::parse("in:anywhere").wants_bin());
    assert!(!Query::parse("in:inbox trash").wants_bin());
}

#[test]
fn dates() {
    let before = |q: &str| match parse(q) {
        Some(Node::Term(Term::Before(t))) => t,
        other => panic!("{q}: {other:?}"),
    };
    let after = |q: &str| match parse(q) {
        Some(Node::Term(Term::After(t))) => t,
        other => panic!("{q}: {other:?}"),
    };
    assert_eq!(before("before:2026/01/31"), midnight(2026, 1, 31));
    assert_eq!(before("before:2026-1-31"), midnight(2026, 1, 31));
    assert_eq!(after("after:2025/03"), midnight(2025, 3, 1));
    assert_eq!(after("after:2024"), midnight(2024, 1, 1));
    assert_eq!(after("newer:today"), midnight(2026, 12, 10));
    assert_eq!(after("after:yesterday"), midnight(2026, 12, 9));
    // 10 December 2026 is a Thursday.
    assert_eq!(after("after:monday"), midnight(2026, 12, 7));
    assert_eq!(after("after:thu"), midnight(2026, 12, 10));
    assert_eq!(after("after:\"last thursday\""), midnight(2026, 12, 3));
    assert_eq!(after("after:\"this week\""), midnight(2026, 12, 7));
    assert_eq!(after("after:\"last week\""), midnight(2026, 11, 30));
    assert_eq!(after("after:\"last month\""), midnight(2026, 11, 1));
    assert_eq!(after("after:\"this year\""), midnight(2026, 1, 1));
    assert_eq!(after("after:\"last year\""), midnight(2025, 1, 1));
    assert_eq!(after("after:march"), midnight(2026, 3, 1));
    assert_eq!(after("after:\"Jan 2025\""), midnight(2025, 1, 1));
    assert_eq!(after("after:\"3 days ago\""), (now() - chrono::Duration::days(3)).with_timezone(&Utc));
    assert_eq!(after("after:1767225600"), DateTime::from_timestamp(1_767_225_600, 0).unwrap());
    assert_eq!(before("older_than:2w"), (now() - chrono::Duration::weeks(2)).with_timezone(&Utc));
    assert_eq!(before("older_than:3m"), Local.with_ymd_and_hms(2026, 9, 10, 15, 30, 0).unwrap().with_timezone(&Utc));
    assert_eq!(after("newer_than:1y"), Local.with_ymd_and_hms(2025, 12, 10, 15, 30, 0).unwrap().with_timezone(&Utc));
    assert_eq!(after("newer_than:12h"), (now() - chrono::Duration::hours(12)).with_timezone(&Utc));
}

#[test]
fn sizes() {
    assert_eq!(parse("larger:5M"), Some(Node::Term(Term::Larger(5 << 20))));
    assert_eq!(parse("size:500"), Some(Node::Term(Term::Larger(500))));
    assert_eq!(parse("smaller:10kb"), Some(Node::Term(Term::Smaller(10 << 10))));
}

/// An unknown operator, or a value that makes no sense, is searched as
/// words; an operator with no value yet (still being typed) is skipped.
#[test]
fn what_isnt_understood_is_words() {
    assert_eq!(parse("before:soon"), Some(word("before:soon")));
    assert_eq!(parse("is:important"), Some(word("is:important")));
    assert_eq!(parse("larger:huge"), Some(word("larger:huge")));
    assert_eq!(parse("older_than:99999y"), Some(word("older_than:99999y")));
    assert_eq!(parse("https://example.com"), Some(word("https://example.com")));
    assert_eq!(parse("10:30"), Some(word("10:30")));
    assert_eq!(parse("from:"), None);
    assert_eq!(parse("invoice from:"), Some(word("invoice")));
    assert_eq!(parse("!!! -- ()"), None);
}

#[test]
fn hostile_input_never_fails() {
    let deep_open = "(".repeat(100_000);
    let deep_neg = "-".repeat(100_000) + "x";
    let many = "word ".repeat(10_000);
    let quotes = "\"".repeat(1001);
    let mixed = "from:(a OR (b {c -d} \"e".to_string();
    for q in ["", "\"", "\"\"", "(", ")", "{", "}", ")(", "OR", "AND", "OR OR", "- -", "-", "a OR", "OR b", "🦀🦀", "ünï", "\0\r\n", "is:", "label:\"", "subject:(", &deep_open, &deep_neg, &many, &quotes, &mixed] {
        let parsed = Query::parse_at(q, now());
        // And the server forms of it.
        let _ = (parsed.canonical(), parsed.gmail_search(), parsed.imap_search());
    }
    // Long queries are cut short.
    let terms = |n: &Option<Node>| match n {
        Some(Node::And(all)) => all.len(),
        _ => 0,
    };
    assert_eq!(terms(&parse(&many)), MAX_TERMS);
    assert_eq!(parse("\"half a phrase"), Some(words(None, "half a phrase", true)));
    assert_eq!(parse("(a b"), Some(Node::And(vec![word("a"), word("b")])));
    assert_eq!(parse("a) b"), Some(Node::And(vec![word("a"), word("b")])));
    assert_eq!(parse(&format!("{}x", "(".repeat(MAX_DEPTH * 3))), Some(word("x")));
}

#[test]
fn canonical_form_shows_what_was_understood() {
    assert_eq!(canon("FROM:Anna   invoice OR receipt"), "from:Anna (invoice OR receipt)");
    assert_eq!(canon("before:2026/1/5 larger:1k -is:read"), "before:2026/01/05 larger:1024 -is:read");
    assert_eq!(canon("label:\"Tax 2026\" in:sent"), "label:\"Tax 2026\" in:sent");
    assert_eq!(canon("subject:(a b)"), "subject:a subject:b");
    assert_eq!(canon("!!!"), "");
    // What it prints reads back the same.
    for q in ["from:\"Anna Smith\" -(a OR b) has:attachment", "older_than:2d category:Invoices", "{x y} -\"exact words\""] {
        let once = Query::parse_at(q, now());
        assert_eq!(Query::parse_at(&once.canonical(), now()), once, "{q}");
    }
}

/// What Gmail can't know is left out, only ever widening the search.
#[test]
fn gmail_form() {
    let raw = |q: &str| Query::parse_at(q, now()).gmail_raw();
    assert_eq!(raw("from:anna is:pinned"), "from:anna");
    assert_eq!(raw("is:pinned OR from:anna"), "");
    assert_eq!(raw("-is:pinned invoice"), "invoice");
    assert_eq!(raw("in:archive"), "-in:inbox");
    assert_eq!(raw("-in:archive"), "in:inbox");
    assert_eq!(raw("in:Receipts category:social category:Invoices"), "label:Receipts category:social");
    assert_eq!(raw("is:unstarred"), "-is:starred");
    assert_eq!(raw("after:2026/12/01"), format!("after:{}", midnight(2026, 12, 1).timestamp()));
    let s = Query::parse_at("subject:\"tax return\" back\\slash", now()).gmail_search();
    assert_eq!(s.criteria, r#"X-GM-RAW "subject:\"tax return\" back\\slash""#);
    assert!(!s.utf8);
    assert!(Query::parse_at("café", now()).gmail_search().utf8);
    assert_eq!(Query::parse_at("is:pinned", now()).gmail_search().criteria, "ALL");
}

#[test]
fn imap_form() {
    let imap = |q: &str| Query::parse_at(q, now()).imap_search().criteria;
    assert_eq!(imap(""), "ALL");
    let anywhere = |w: &str| format!("OR FROM {w} OR TO {w} OR CC {w} OR SUBJECT {w} BODY {w}");
    // Never TEXT, which reads every header: see `imap_term`.
    assert_eq!(imap("invoice"), anywhere("\"invoice\""));
    assert_eq!(imap("-invoice"), format!("NOT {}", anywhere("\"invoice\"")));
    assert_eq!(imap("from:anna subject:\"tax return\""), "(FROM \"anna\" SUBJECT \"tax return\")");
    assert_eq!(imap("to:kim"), "OR TO \"kim\" CC \"kim\"");
    assert_eq!(imap("a OR b OR c"), format!("OR {} OR {} {}", anywhere("\"a\""), anywhere("\"b\""), anywhere("\"c\"")));
    assert_eq!(imap("is:unread -is:starred"), "(UNSEEN NOT FLAGGED)");
    assert_eq!(imap("has:attachment label:x filename:pdf is:pinned"), "ALL");
    assert_eq!(imap("larger:2k smaller:5k"), "(LARGER 2048 SMALLER 5120)");
    // Whole days, widened so nothing is missed.
    assert_eq!(imap("after:2026/03/02 before:2026/03/05"), "(SINCE 2-Mar-2026 BEFORE 6-Mar-2026)");
    // Nothing typed can end the command or start another.
    let sneaky = Query::parse_at("\"x\r\nA1 DELETE INBOX\" \\", now()).imap_search().criteria;
    assert!(!sneaky.contains(['\r', '\n']), "{sneaky}");
    assert_eq!(sneaky, anywhere("\"xA1 DELETE INBOX\""));
}
