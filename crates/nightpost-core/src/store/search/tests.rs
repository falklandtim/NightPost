//! Tests for the search index, on the demo accounts plus made-up mail
//! whose words appear nowhere in the demo data.

use super::super::*;
use crate::demo;

fn tmp() -> Store {
    let s = Store::open(&crate::test_db_path("search-test")).unwrap();
    demo::seed(&s).unwrap();
    s
}

/// A folder for made-up mail in the first demo account.
fn folder(s: &Store, path: &str, role: FolderRole) -> (AccountId, FolderId) {
    let account = s.accounts().unwrap()[0].id;
    (account, s.upsert_folder(account, path, role).unwrap())
}

/// Save one made-up message, `days` old, in its own conversation.
fn mail(s: &Store, (account, folder): (AccountId, FolderId), uid: u32, subject: &str, body: &str, days: i64) -> MessageId {
    let id = format!("search-{folder}-{uid}@test.invalid");
    let m = Message {
        id: 0,
        account_id: account,
        folder_id: folder,
        uid,
        message_id: id.clone(),
        thread_key: id,
        in_reply_to: String::new(),
        references: vec![],
        subject: subject.into(),
        from: Contact { name: "Robin Example".into(), email: "robin@sender.invalid".into() },
        to: vec![Contact { name: "Kim Reader".into(), email: "kim@reader.invalid".into() }],
        cc: vec![],
        date: Utc::now() - chrono::Duration::days(days),
        snippet: body.chars().take(40).collect(),
        body_text: body.into(),
        body_html: None,
        attachments: vec![],
        unread: false,
        starred: false,
        category: 0,
    };
    s.insert_message(&m).unwrap()
}

fn subjects(s: &Store, query: &str) -> Vec<String> {
    s.threads(&MailboxView::Everything, query, 100).unwrap().into_iter().map(|t| t.subject).collect()
}

/// A strong match (in the subject) from a few weeks ago comes before a
/// weak one (once, in the body) from today; newest-first put it last.
#[test]
fn best_match_comes_first() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    mail(&s, f, 1, "Lunch on Friday", "Also, the zebrafish tank needs cleaning at some point.", 0);
    mail(&s, f, 2, "Zebrafish order confirmed", "Your zebrafish order of six zebrafish is on its way.", 40);
    assert_eq!(subjects(&s, "zebrafish"), ["Zebrafish order confirmed", "Lunch on Friday"]);
}

/// When the match is as good, the newer message wins.
#[test]
fn a_tie_goes_to_the_newer() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    mail(&s, f, 1, "Quokka photos", "Quokka", 300);
    mail(&s, f, 2, "Quokka photos", "Quokka", 2);
    let rows = s.threads(&MailboxView::Everything, "quokka", 10).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].last_date > rows[1].last_date);
}

/// Case and accents fold in every language, words match from their start
/// (so typing can stop part way), and not from the middle.
#[test]
fn words_fold_case_and_accents_and_match_from_the_start() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    mail(&s, f, 1, "Meeting at the Café Zürich", "See you there.", 1);
    mail(&s, f, 2, "Restart the build", "The Xylograph job restarts tonight.", 1);
    assert_eq!(subjects(&s, "cafe zurich"), ["Meeting at the Café Zürich"]);
    assert_eq!(subjects(&s, "ZÜRICH"), ["Meeting at the Café Zürich"]);
    assert_eq!(subjects(&s, "xylo"), ["Restart the build"]);
    assert!(subjects(&s, "start").is_empty(), "\"start\" isn't a word in \"restart\"");
}

/// Plain words also find To, Cc and attachment names; the operators
/// look only in their own field.
#[test]
fn finds_recipients_and_attachment_names() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    let id = mail(&s, f, 1, "Papers", "Here you are.", 1);
    let mut m = s.message(id).unwrap().unwrap();
    m.uid = 2;
    m.message_id = "other@test.invalid".into();
    m.thread_key = m.message_id.clone();
    m.subject = "Numbers".into();
    m.cc = vec![Contact { name: "Odessa Quill".into(), email: "oq@cc.invalid".into() }];
    m.attachments = vec![Attachment { filename: "Wombat-Accounts-2026.pdf".into(), mime_type: "application/pdf".into(), size: 10 }];
    s.insert_message(&m).unwrap();
    assert_eq!(subjects(&s, "wombat"), ["Numbers"]);
    assert_eq!(subjects(&s, "odessa"), ["Numbers"]);
    assert_eq!(subjects(&s, "to:odessa"), ["Numbers"]);
    assert!(subjects(&s, "from:odessa").is_empty());
    assert!(subjects(&s, "subject:wombat").is_empty());
    assert_eq!(subjects(&s, "subject:numb"), ["Numbers"]);
}

/// A whole address finds that address only. The index splits addresses
/// into words, so `bob@example.com` also found `alice.bob@example.com`.
#[test]
fn a_whole_address_is_matched_exactly() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    let people = ["bob@numbat.invalid", "alice.bob@numbat.invalid", "bob@numbat.invalid.example"];
    for (i, who) in people.iter().enumerate() {
        let i = i as u32;
        for (uid, field) in [(i + 1, "from"), (i + 11, "to"), (i + 21, "cc")] {
            let id = mail(&s, f, uid, &format!("{field} {i}"), "numbats", 1);
            let list = serde_json::to_string(&[Contact { name: "Bob".into(), email: who.to_string() }]).unwrap();
            let (column, value) = match field {
                "from" => ("from_email", who.to_string()),
                "to" => ("to_json", list),
                _ => ("cc_json", list),
            };
            s.conn.execute(&format!("UPDATE messages SET {column}=?2 WHERE id=?1"), params![id, value]).unwrap();
        }
    }
    let found = |q: &str| {
        let mut all = subjects(&s, q);
        all.sort();
        all
    };
    assert_eq!(found("from:bob@numbat.invalid"), ["from 0"]);
    assert_eq!(found("from:BOB@Numbat.invalid"), ["from 0"]);
    assert_eq!(found("from:\"bob@numbat.invalid\""), ["from 0"]);
    assert_eq!(found("to:bob@numbat.invalid"), ["cc 0", "to 0"]);
    // In an OR, beside other words, and left out with "-".
    assert_eq!(found("from:bob@numbat.invalid OR from:alice.bob@numbat.invalid"), ["from 0", "from 1"]);
    assert_eq!(found("from:bob@numbat.invalid is:read numbats"), ["from 0"]);
    assert_eq!(found("subject:from -from:bob@numbat.invalid numbats"), ["from 1", "from 2"]);
    // Part of an address, still being typed, matches as words do.
    assert_eq!(found("from:bob@numbat").len(), 3);
    assert_eq!(found("from:numbat.invalid").len(), 3);
    // A list of people that isn't JSON is skipped, not an error.
    s.conn.execute("UPDATE messages SET to_json='bob@numbat.invalid' WHERE subject='to 0'", []).unwrap();
    assert_eq!(found("to:bob@numbat.invalid"), ["cc 0"]);
}

/// Searching everywhere leaves out Trash and Spam unless asked.
#[test]
fn leaves_out_trash_and_spam_unless_asked() {
    let s = tmp();
    mail(&s, folder(&s, "Tests", FolderRole::Other), 1, "Narwhal (kept)", "narwhal", 1);
    mail(&s, folder(&s, "Trash", FolderRole::Trash), 1, "Narwhal (binned)", "narwhal", 1);
    mail(&s, folder(&s, "Junk", FolderRole::Spam), 1, "Narwhal (spam)", "narwhal", 1);
    assert_eq!(subjects(&s, "narwhal"), ["Narwhal (kept)"]);
    assert_eq!(subjects(&s, "narwhal in:trash"), ["Narwhal (binned)"]);
    assert_eq!(subjects(&s, "in:spam narwhal"), ["Narwhal (spam)"]);
}

/// The preview shows where the body matched, not its opening words.
#[test]
fn the_preview_shows_the_match() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    let filler = "Nothing much to say here. ".repeat(30);
    mail(&s, f, 1, "News", &format!("{filler}\n\nThe pangolin\narrived safely.  {filler}"), 1);
    let row = s.threads(&MailboxView::Everything, "pangolin", 1).unwrap().remove(0);
    assert!(row.snippet.contains("The pangolin arrived safely"), "{}", row.snippet);
    // A subject-only match keeps the usual preview.
    mail(&s, f, 2, "Pangolin facts", "Short note.", 1);
    let row = s.threads(&MailboxView::Everything, "subject:pangolin", 5).unwrap().into_iter().find(|t| t.subject == "Pangolin facts").unwrap();
    assert_eq!(row.snippet, "Short note.");
}

/// The triggers follow every change: a new body, a deleted message and a
/// removed folder.
#[test]
fn the_index_follows_changes() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    let id = mail(&s, f, 1, "Draft", "about the axolotl", 1);
    assert_eq!(subjects(&s, "axolotl"), ["Draft"]);
    s.conn.execute("UPDATE messages SET body_text='about the capybara' WHERE id=?1", [id]).unwrap();
    assert!(subjects(&s, "axolotl").is_empty());
    assert_eq!(subjects(&s, "capybara"), ["Draft"]);
    // Flags alone don't touch the index.
    s.conn.execute("UPDATE messages SET unread=1 WHERE id=?1", [id]).unwrap();
    assert_eq!(subjects(&s, "capybara"), ["Draft"]);
    s.delete_folder(f.1).unwrap();
    assert!(subjects(&s, "capybara").is_empty());
    let left: i64 = s.conn.query_row("SELECT COUNT(*) FROM messages_fts WHERE rowid=?1", [id], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

/// Mail saved before the index existed is found once
/// [`Store::index_for_search`] has run, and running it again adds nothing.
#[test]
fn older_mail_is_indexed_later() {
    let p = crate::test_db_path("search-old");
    let s = Store::open(&p).unwrap();
    demo::seed(&s).unwrap();
    // As an older NightPost left it: no index.
    s.conn.execute_batch("DROP TABLE messages_fts; DROP TRIGGER messages_fts_insert; DROP TRIGGER messages_fts_delete; DROP TRIGGER messages_fts_update;").unwrap();
    mail(&s, folder(&s, "Tests", FolderRole::Other), 1, "Old news", "the okapi", 1);
    drop(s);
    let s = Store::open(&p).unwrap();
    assert!(subjects(&s, "okapi").is_empty(), "not indexed yet");
    let total: i64 = s.conn.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)).unwrap();
    assert_eq!(s.index_for_search().unwrap() as i64, total);
    assert_eq!(subjects(&s, "okapi"), ["Old news"]);
    assert_eq!(s.index_for_search().unwrap(), 0);
}

/// A malformed attachment list doesn't stop the message being saved.
#[test]
fn bad_attachment_lists_are_skipped() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    let id = mail(&s, f, 1, "Odd", "the tapir", 1);
    s.conn.execute("UPDATE messages SET attachments='not json', subject='Odder' WHERE id=?1", [id]).unwrap();
    assert_eq!(subjects(&s, "tapir"), ["Odder"]);
}

/// Search syntax, quotes and odd characters are searched as text, never
/// an error.
#[test]
fn hostile_queries_are_just_words() {
    let s = tmp();
    mail(&s, folder(&s, "Tests", FolderRole::Other), 1, "Gnu \"quoted\" (yak) * NEAR", "body", 1);
    for q in ["\"", "\"\"", "*", "AND", "OR NOT", "NEAR(", "(", "gnu)", "a:b:c", "from:", "subject:\"", "!!!", "🦀", "ünï", "-", "'", "gnu*", &"x".repeat(10_000)] {
        s.threads(&MailboxView::Everything, q, 10).unwrap_or_else(|e| panic!("{q:?}: {e:#}"));
    }
    assert_eq!(subjects(&s, "\"quoted\""), ["Gnu \"quoted\" (yak) * NEAR"]);
    assert_eq!(subjects(&s, "(yak)"), ["Gnu \"quoted\" (yak) * NEAR"]);
}

/// Phrases, OR, `-` and groups, as Gmail reads them.
#[test]
fn phrases_or_and_not() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    mail(&s, f, 1, "Gecko one", "the gecko report is late", 1);
    mail(&s, f, 2, "Gecko two", "report about the gecko", 1);
    mail(&s, f, 3, "Iguana", "the iguana report", 1);
    let mut both = subjects(&s, "\"gecko report\"");
    assert_eq!(both, ["Gecko one"], "a phrase is the words in order");
    both = subjects(&s, "gecko OR iguana");
    both.sort();
    assert_eq!(both, ["Gecko one", "Gecko two", "Iguana"]);
    let mut not = subjects(&s, "report -gecko");
    assert_eq!(not, ["Iguana"]);
    not = subjects(&s, "report -subject:(one OR iguana)");
    assert_eq!(not, ["Gecko two"]);
    // Words in an OR with a flag are found too.
    s.conn.execute("UPDATE messages SET starred=1 WHERE subject='Gecko two'", []).unwrap();
    let mut either = subjects(&s, "label:tests (iguana OR is:starred)");
    either.sort();
    assert_eq!(either, ["Gecko two", "Iguana"]);
    assert!(subjects(&s, "\"report gecko iguana\"").is_empty());
}

/// Dates, sizes, read state and attachment names.
#[test]
fn dates_sizes_flags_and_file_names() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    mail(&s, f, 1, "Marmot new", "marmot", 2);
    mail(&s, f, 2, "Marmot old", "marmot", 200);
    let id = mail(&s, f, 3, "Marmot big", &format!("marmot {}", "x".repeat(20_000)), 30);
    assert_eq!(subjects(&s, "marmot newer_than:1w"), ["Marmot new"]);
    assert_eq!(subjects(&s, "marmot older_than:6m"), ["Marmot old"]);
    let mut mid = subjects(&s, "marmot after:\"100 days ago\" before:yesterday");
    mid.sort();
    assert_eq!(mid, ["Marmot big", "Marmot new"]);
    assert_eq!(subjects(&s, "marmot larger:10k"), ["Marmot big"]);
    assert_eq!(subjects(&s, "marmot smaller:10k").len(), 2);
    s.conn.execute("UPDATE messages SET unread=1 WHERE id=?1", [id]).unwrap();
    assert_eq!(subjects(&s, "marmot is:unread"), ["Marmot big"]);
    assert_eq!(subjects(&s, "marmot is:read").len(), 2);
    s.conn
        .execute("UPDATE messages SET attachments=?2 WHERE id=?1", params![id, r#"[{"filename":"Marmot-Census.pdf","mime_type":"application/pdf","size":5000000}]"#])
        .unwrap();
    assert_eq!(subjects(&s, "filename:census"), ["Marmot big"]);
    assert_eq!(subjects(&s, "marmot larger:4M"), ["Marmot big"]);
    assert!(subjects(&s, "subject:census").is_empty());
}

/// `in:` and `label:` look at every copy of a message, as Gmail keeps
/// one per label: a message in the Inbox labelled Work is found by both.
#[test]
fn folders_and_labels_by_any_copy() {
    let s = tmp();
    let inbox = folder(&s, "INBOX", FolderRole::Inbox);
    let work = folder(&s, "Work Stuff", FolderRole::Other);
    let id = mail(&s, inbox, 9001, "Lemur plans", "lemur", 1);
    let mut copy = s.message(id).unwrap().unwrap();
    copy.folder_id = work.1;
    copy.uid = 1;
    s.insert_message(&copy).unwrap();
    mail(&s, work, 2, "Lemur budget", "lemur", 1);
    let mut work_mail = subjects(&s, "lemur label:\"work stuff\"");
    work_mail.sort();
    assert_eq!(work_mail, ["Lemur budget", "Lemur plans"]);
    assert_eq!(subjects(&s, "lemur label:work-stuff in:inbox"), ["Lemur plans"]);
    assert_eq!(subjects(&s, "lemur -in:inbox"), ["Lemur budget"]);
    assert_eq!(subjects(&s, "lemur in:\"Work Stuff\"").len(), 2);
    assert!(subjects(&s, "lemur label:nowhere").is_empty());
    // Sent is a role.
    mail(&s, folder(&s, "Sent", FolderRole::Sent), 1, "Lemur reply", "lemur", 1);
    assert_eq!(subjects(&s, "lemur in:sent"), ["Lemur reply"]);
    assert_eq!(subjects(&s, "in:anywhere lemur").len(), 3);
}

/// The preview marks where the matched words are, for highlighting; an
/// email holding the marker characters itself can't break that.
#[test]
fn the_preview_marks_the_matched_words() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    mail(&s, f, 1, "Zoo", "Feeding  the\n\nwombats and the wombat pups at noon.", 1);
    let row = s.threads(&MailboxView::Everything, "wombat", 1).unwrap().remove(0);
    let marked: Vec<&str> = row.snippet_parts().into_iter().filter(|(_, hit)| *hit).map(|(w, _)| w).collect();
    assert_eq!(marked, ["wombats", "wombat"]);
    assert_eq!(row.snippet_parts().into_iter().map(|(w, _)| w).collect::<String>(), row.snippet);
    assert!(row.snippet.contains("Feeding the wombats"), "{}", row.snippet);
    mail(&s, f, 2, "Odd", "stray \u{2} end \u{1}start and a quoll \u{1}\u{1} here", 1);
    let row = s.threads(&MailboxView::Everything, "quoll", 1).unwrap().remove(0);
    assert!(row.snippet_parts().iter().any(|(w, hit)| *hit && w.contains("quoll")), "{:?}", row.snippet_parts());
    // Ranges that don't fit the text are skipped, not a panic.
    let mut bad = row.clone();
    bad.snippet = "héllo".into();
    bad.snippet_hits = vec![2..3, std::ops::Range { start: 4, end: 1 }, 0..99, 1..3];
    assert_eq!(bad.snippet_parts().into_iter().map(|(w, _)| w).collect::<String>(), "héllo");
}

/// Each tab's unread count in one query is what searching each tab
/// found, and snoozed conversations don't count.
#[test]
fn unread_by_tab_matches_each_tabs_search() {
    let s = tmp();
    let inbox = MailboxView::Unified(FolderRole::Inbox);
    let counts = s.unread_by_tab(&inbox).unwrap();
    for c in crate::category::ALL {
        let searched = s.threads(&inbox, &format!("is:unread category:{c}"), 500).unwrap().len() as i64;
        assert_eq!(counts.get(&c).copied().unwrap_or(0), searched, "tab {c}");
    }
    let all = s.threads(&inbox, "is:unread", 500).unwrap();
    assert_eq!(counts.values().sum::<i64>(), all.len() as i64);
    assert!(!all.is_empty(), "the demo inbox has unread mail");
    let t = &all[0];
    s.snooze(t.account_id, &t.thread_key, Utc::now() + chrono::Duration::days(1)).unwrap();
    assert_eq!(s.unread_by_tab(&inbox).unwrap().values().sum::<i64>(), all.len() as i64 - 1);
}

/// Timings over many messages, so a later change can't make search
/// slower unseen: each query took 100 ms or less on Tim's MacBook Pro
/// (2026-12-11), and must stay under 400 ms. Slow to set up, so run by hand:
/// `cargo test --release -p nightpost-core searches_many_messages_quickly -- --ignored --nocapture`.
#[test]
#[ignore]
fn searches_many_messages_quickly() {
    const N: u32 = 100_000;
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    let words = ["invoice", "meeting", "photos", "travel", "receipt", "project", "family", "weekend", "report", "dinner", "flight", "contract"];
    let started = std::time::Instant::now();
    s.conn.execute_batch("BEGIN").unwrap();
    for i in 0..N {
        let w = |k: u32| words[((i * 7 + k * 13) % words.len() as u32) as usize];
        let body = format!("Hello, about the {} and the {}. {} Thanks, see you at the {}.", w(1), w(2), "Lorem ipsum dolor sit amet. ".repeat(20), w(3));
        mail(&s, f, i + 1, &format!("{} {} #{i}", w(0), w(4)), &body, (i % 3650) as i64);
    }
    s.conn.execute_batch("COMMIT").unwrap();
    eprintln!("saved {N} messages in {:.1} s", started.elapsed().as_secs_f64());
    for q in ["invoice", "inv", "dinner flight", "from:robin", "subject:contract", "zzzz", "lorem", "invoice is:unread", "lorem has:attachment", "\"see you at the dinner\"", "invoice OR receipt -flight", "report older_than:1y", "label:tests photos", "larger:1M", "from:robin@sender.invalid", "to:kim@reader.invalid", "lorem -to:kim@reader.invalid"] {
        let started = std::time::Instant::now();
        let n = s.threads(&MailboxView::Everything, q, 500).unwrap().len();
        let took = started.elapsed();
        eprintln!("{q:>24}: {n:>4} rows in {:>4} ms", took.as_millis());
        assert!(took < std::time::Duration::from_millis(400), "{q} took {took:?}");
    }
}


/// A search finds snoozed conversations and says when each wakes; the
/// unsearched list (and `threads`) still hides them. Tim searched for a
/// supplier's newest thread and couldn't find it because it was snoozed.
#[test]
fn search_finds_snoozed_conversations() {
    let s = tmp();
    let f = folder(&s, "Tests", FolderRole::Other);
    mail(&s, f, 1, "Wombat calendars proof", "The wombat calendars are ready to print.", 2);
    let t = s.threads(&MailboxView::Everything, "wombat", 10).unwrap().remove(0);
    let wakes = Utc::now() + chrono::Duration::days(4);
    s.snooze(t.account_id, &t.thread_key, wakes).unwrap();

    let found = s.search_threads(&MailboxView::Everything, "wombat", 10).unwrap();
    assert_eq!(found.len(), 1, "the snoozed conversation is found");
    assert_eq!(found[0].0.thread_key, t.thread_key);
    assert_eq!(found[0].1.map(|d| d.timestamp()), Some(wakes.timestamp()), "with its wake time");
    // In its folder too, as a search typed there.
    assert_eq!(s.search_threads(&MailboxView::Folder(f.1), "wombat", 10).unwrap().len(), 1);

    // The lists themselves still hide it.
    assert!(s.threads(&MailboxView::Everything, "wombat", 10).unwrap().is_empty());
    assert!(!s.search_threads(&MailboxView::Folder(f.1), "", 10).unwrap().iter().any(|(r, _)| r.thread_key == t.thread_key));

    // Awake, it's found with no wake time.
    s.unsnooze(t.account_id, &t.thread_key).unwrap();
    assert_eq!(s.search_threads(&MailboxView::Everything, "wombat", 10).unwrap()[0].1, None);
}
