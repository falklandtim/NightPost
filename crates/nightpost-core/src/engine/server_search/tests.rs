//! Server search against a scripted IMAP server, and the demo accounts'
//! pretend server.

use super::*;
use crate::engine::tests_support::Script;
use std::cell::RefCell;
use std::rc::Rc;

const EMAIL: &str = "From: Ann <ann@example.com>\r\nTo: Bob <bob@example.com>\r\nSubject: The report\r\nMessage-ID: <r1@example.com>\r\nDate: Mon, 23 Nov 2020 10:00:00 +0000\r\n\r\nHere's the old report.\r\n";

fn lit(s: &str) -> String {
    format!("{{{}}}\r\n{s}", s.len())
}

/// A database with the demo accounts and a synced All Mail for the
/// Gmail one (UIDVALIDITY 1), which is returned.
fn all_mail(name: &str) -> (Store, Account, Folder, std::path::PathBuf) {
    let p = std::env::temp_dir().join(format!("nightpost-server-search-{name}-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&p);
    let store = Store::open(&p).unwrap();
    crate::demo::seed(&store).unwrap();
    let account = store.accounts().unwrap().into_iter().find(|a| a.is_gmail()).unwrap();
    let id = store.upsert_folder(account.id, "[Gmail]/All Mail (synced)", FolderRole::All).unwrap();
    store.set_folder_sync_state(id, 1, 500).unwrap();
    let folder = store.folders(account.id).unwrap().into_iter().find(|f| f.id == id).unwrap();
    (store, account, folder, p)
}

fn session(replies: &str, sent: &Rc<RefCell<Vec<u8>>>) -> imap::Session<Script> {
    imap::Client::new(Script::new(replies.as_bytes(), sent.clone())).login("u", "p").map_err(|e| e.0).unwrap()
}

/// The server's replies: signed in, the folder opened (UIDVALIDITY
/// `validity`), and `search` as the SEARCH answer.
fn opened(validity: u32, search: &str) -> String {
    let hits = if search.is_empty() { String::new() } else { format!(" {search}") };
    format!("a1 OK logged in\r\n* 3 EXISTS\r\n* OK [UIDVALIDITY {validity}] ok\r\na2 OK [READ-ONLY] done\r\n* SEARCH{hits}\r\na3 OK done\r\n")
}

fn sent_text(sent: &Rc<RefCell<Vec<u8>>>) -> String {
    String::from_utf8(sent.borrow().clone()).unwrap()
}

fn gmail(q: &str) -> ImapSearch {
    Query::parse(q).gmail_search()
}

/// An old email that only the server has is found with Gmail's own
/// search, downloaded and filed, and its conversation reported.
#[test]
fn finds_and_downloads_mail_that_isnt_here() {
    let (store, account, folder, p) = all_mail("finds");
    let sent = Rc::new(RefCell::new(Vec::new()));
    let replies = format!(
        "{}* 1 FETCH (UID 41 FLAGS (\\Seen) BODY[HEADER.FIELDS (MESSAGE-ID)] {})\r\na4 OK done\r\n* 1 FETCH (UID 41 FLAGS (\\Seen) BODY[] {})\r\na5 OK done\r\n",
        opened(1, "41"),
        lit("Message-ID: <r1@example.com>\r\n\r\n"),
        lit(EMAIL)
    );
    let mut s = session(&replies, &sent);
    let found = search_folders(&store, &mut s, &account, std::slice::from_ref(&folder), &gmail("report"), SERVER_HITS, false).unwrap();
    assert_eq!(found, ServerFound { missing: 1, fetched: 1, threads: vec![(account.id, "r1@example.com".into())] });
    let sent = sent_text(&sent);
    // Read-only, and Gmail's own search syntax.
    assert!(sent.contains("a2 EXAMINE \"[Gmail]/All Mail (synced)\"\r\n"), "{sent}");
    assert!(sent.contains("a3 UID SEARCH X-GM-RAW \"report\"\r\n"), "{sent}");
    let m = store.thread_messages(account.id, "r1@example.com").unwrap().remove(0);
    assert_eq!((m.subject.as_str(), m.folder_id, m.uid, m.unread), ("The report", folder.id, 41, false));
    // And the local search finds it now.
    assert!(store.threads(&MailboxView::Everything, "old report", 10).unwrap().iter().any(|t| t.thread_key == "r1@example.com"));
    let _ = std::fs::remove_file(&p);
}

/// What's here already isn't downloaded again, or reported as new.
#[test]
fn skips_mail_thats_already_here() {
    let (store, account, folder, p) = all_mail("known");
    let mut m = crate::parse::parse_message(EMAIL.as_bytes(), account.id, folder.id, 41).unwrap();
    m.thread_key = "r1@example.com".into();
    store.insert_message(&m).unwrap();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let mut s = session(&opened(1, "41"), &sent);
    let found = search_folders(&store, &mut s, &account, std::slice::from_ref(&folder), &gmail("report"), SERVER_HITS, false).unwrap();
    assert_eq!(found, ServerFound::default());
    assert!(!sent_text(&sent).contains("FETCH"), "{}", sent_text(&sent));
    let _ = std::fs::remove_file(&p);
}

/// A folder whose UIDVALIDITY changed holds other emails under the same
/// UIDs now: nothing is searched or filed there until sync starts it again.
#[test]
fn leaves_a_renumbered_folder_to_sync() {
    let (store, account, folder, p) = all_mail("validity");
    let sent = Rc::new(RefCell::new(Vec::new()));
    let mut s = session("a1 OK logged in\r\n* 3 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\na2 OK [READ-ONLY] done\r\n", &sent);
    let found = search_folders(&store, &mut s, &account, std::slice::from_ref(&folder), &gmail("report"), SERVER_HITS, false).unwrap();
    assert_eq!(found, ServerFound::default());
    assert!(!sent_text(&sent).contains("SEARCH"));
    let _ = std::fs::remove_file(&p);
}

/// Words that aren't plain ASCII are sent as UTF-8, and the server told.
#[test]
fn says_when_the_search_is_utf8() {
    let (store, account, folder, p) = all_mail("utf8");
    let sent = Rc::new(RefCell::new(Vec::new()));
    let mut s = session(&opened(1, ""), &sent);
    search_folders(&store, &mut s, &account, std::slice::from_ref(&folder), &gmail("café"), SERVER_HITS, false).unwrap();
    assert!(sent_text(&sent).contains("a3 UID SEARCH CHARSET UTF-8 X-GM-RAW \"café\"\r\n"), "{}", sent_text(&sent));
    let _ = std::fs::remove_file(&p);
}

/// A vague search downloads only the newest SERVER_HITS matches, and
/// counts the rest.
#[test]
fn downloads_only_the_newest_matches() {
    let (store, account, folder, p) = all_mail("cap");
    let uids: Vec<String> = (1..=60).map(|u| u.to_string()).collect();
    let sent = Rc::new(RefCell::new(Vec::new()));
    // The server answers none of the fetches (Message-IDs, then two
    // batches of downloads), which is survived.
    let replies = format!("{}a4 OK done\r\na5 OK done\r\na6 OK done\r\n", opened(1, &uids.join(" ")));
    let mut s = session(&replies, &sent);
    let found = search_folders(&store, &mut s, &account, std::slice::from_ref(&folder), &gmail("the"), SERVER_HITS, false).unwrap();
    assert_eq!((found.missing, found.fetched), (60, SERVER_HITS));
    assert!(found.threads.is_empty());
    let sent = sent_text(&sent);
    assert!(sent.contains("a4 UID FETCH 11:60 (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])"), "{sent}");
    let _ = std::fs::remove_file(&p);
}

/// A search with nothing the server can narrow by (only NightPost's own
/// pins) doesn't go to the server at all: it would only bring the newest
/// mail, which sync has. Nor does an account with no folder to search.
/// (A real account here, so going to the server would fail the test.)
#[test]
fn doesnt_ask_the_server_for_nothing() {
    let p = std::env::temp_dir().join(format!("nightpost-server-search-nothing-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&p);
    let store = Store::open(&p).unwrap();
    let mut account = Account {
        id: 0,
        display_name: "Test".into(),
        email: "nobody@invalid.example".into(),
        username: "nobody@invalid.example".into(),
        imap: ServerConfig { host: "imap.invalid.example".into(), port: 993, security: Security::Tls },
        smtp: ServerConfig { host: "smtp.invalid.example".into(), port: 587, security: Security::StartTls },
        color: "#000000".into(),
        signature: String::new(),
        demo: false,
        auth: Auth::Password,
    };
    account.id = store.add_account(&account).unwrap();
    let mut search = ServerSearch::default();
    assert_eq!(search.search(&store, &account, "is:pinned").unwrap(), ServerFound::default());
    // No synced folders yet.
    store.upsert_folder(account.id, "INBOX", FolderRole::Inbox).unwrap();
    assert_eq!(search.search(&store, &account, "report").unwrap(), ServerFound::default());
    let _ = std::fs::remove_file(&p);
}

/// The demo accounts' pretend server has older mail that only a search
/// brings down: found once, then it's here, and searched locally.
#[test]
fn the_demo_server_has_older_mail() {
    let p = std::env::temp_dir().join(format!("nightpost-server-search-demo-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&p);
    let store = Store::open(&p).unwrap();
    crate::demo::seed(&store).unwrap();
    let work = store.accounts().unwrap().into_iter().find(|a| a.is_gmail()).unwrap();
    let local = |q: &str| store.threads(&MailboxView::Everything, q, 10).unwrap();
    assert!(local("kickoff").is_empty());
    let mut search = ServerSearch::default();
    let found = search.search(&store, &work, "kickoff").unwrap();
    assert_eq!((found.missing, found.threads.len()), (1, 1));
    let hits = local("kickoff");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].subject, "Northwind kickoff notes");
    assert!(hits[0].has_attachments);
    // Here now: the server has nothing more.
    assert_eq!(search.search(&store, &work, "kickoff").unwrap(), ServerFound::default());
    // The server's search is the same as the local one: operators work,
    // and mail that doesn't match stays there.
    assert_eq!(search.search(&store, &work, "from:accounts paid").unwrap().missing, 1);
    assert_eq!(search.search(&store, &work, "dinner").unwrap(), ServerFound::default());
    assert!(local("wellington").is_empty(), "the other account's archive stays put");
    let _ = std::fs::remove_file(&p);
}
