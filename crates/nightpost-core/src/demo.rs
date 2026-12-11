//! Sample accounts and mail so NightPost can be tried without a server.
//! Demo accounts are flagged `demo = true` and never touch the network.

use crate::models::*;
use crate::store::Store;
use anyhow::Result;
use chrono::{Duration, Utc};

struct Seed {
    folder: FolderRole,
    from: (&'static str, &'static str),
    to: (&'static str, &'static str),
    subject: &'static str,
    body: &'static str,
    hours_ago: i64,
    id: &'static str,
    reply_to: Option<&'static str>,
    unread: bool,
    starred: bool,
    attachment: Option<&'static str>,
}

/// A designed (HTML) email, to show off HTML rendering: a table layout
/// like real newsletters, with a remote image that stays blocked until
/// "Load images".
const NEWSLETTER_ID: &str = "nov-roast@kowhai.demo";
const NEWSLETTER_HTML: &str = r##"<!doctype html><html><head><style>
  .btn { background:#2f5d50; color:#fff !important; text-decoration:none; padding:12px 26px; border-radius:24px; font-weight:600; display:inline-block; }
  h1 { font-family: Georgia, serif; font-weight: normal; }
</style></head><body style="margin:0;background:#f3efe7;">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="background:#f3efe7;"><tr><td align="center" style="padding:24px 12px;">
  <table role="presentation" width="560" cellpadding="0" cellspacing="0" style="max-width:560px;width:100%;background:#ffffff;border-radius:12px;overflow:hidden;">
    <tr><td style="background:#2f5d50;color:#f3efe7;padding:18px 28px;font:600 13px/1 -apple-system,Helvetica,sans-serif;letter-spacing:.12em;">KŌWHAI COFFEE</td></tr>
    <tr><td><img src="https://images.kowhai.demo/guji-hero.jpg" width="560" alt="Bag of Ethiopia Guji beans" style="display:block;width:100%;height:auto;background:#d9cbb2;min-height:120px;"></td></tr>
    <tr><td style="padding:28px 28px 8px;color:#2b2b2b;font:15px/1.6 -apple-system,Helvetica,sans-serif;">
      <h1 style="margin:0 0 12px;font-size:28px;color:#2f5d50;">November roast: Ethiopia Guji</h1>
      <p style="margin:0 0 16px;">Bright, floral and juicy, with notes of <b>peach</b> and <b>jasmine</b>. Roasted on Mondays, at your door by Wednesday.</p>
      <table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="margin:8px 0 20px;border-top:1px solid #eee;border-bottom:1px solid #eee;">
        <tr>
          <td style="padding:12px 0;font:13px -apple-system,Helvetica,sans-serif;color:#777;">Origin<br><b style="color:#2b2b2b;">Guji, Ethiopia</b></td>
          <td style="padding:12px 0;font:13px -apple-system,Helvetica,sans-serif;color:#777;">Process<br><b style="color:#2b2b2b;">Natural</b></td>
          <td style="padding:12px 0;font:13px -apple-system,Helvetica,sans-serif;color:#777;">Roast<br><b style="color:#2b2b2b;">Light</b></td>
        </tr>
      </table>
      <p style="text-align:center;margin:0 0 24px;"><a class="btn" href="https://kowhai.demo/guji">Shop the roast</a></p>
    </td></tr>
    <tr><td style="padding:16px 28px 24px;color:#999;font:12px/1.5 -apple-system,Helvetica,sans-serif;border-top:1px solid #f0f0f0;">Kōwhai Coffee · 12 Cuba St · <a href="https://kowhai.demo/unsubscribe" style="color:#999;">Unsubscribe</a></td></tr>
  </table>
</td></tr></table>
<script>document.body.innerHTML = 'hacked';</script>
</body></html>"##;

/// A reply written in Gmail, quoting the conversation under it, to show
/// the quote folded away behind "•••".
const DINNER_REPLY_ID: &str = "dinner-3@chen.family";
const DINNER_REPLY_HTML: &str = r#"<div dir="ltr">Already done 😄 Table for four under Chen. See you then!<div><br></div><div>M</div></div><br>
<div class="gmail_quote gmail_quote_container"><div dir="ltr" class="gmail_attr">On Fri, Alex Rivera &lt;alex@icloud.demo&gt; wrote:<br></div>
<blockquote class="gmail_quote" style="margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex">We'd love to! 7 works. Should I book?<br><br>Alex<br><br>
On Thu, Maya Chen &lt;maya@chen.family&gt; wrote:<br>
<blockquote class="gmail_quote" style="margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex">Hey Alex!<br><br>Are you and Sam free for dinner this Saturday? We're thinking of trying the new Basque place on Elm St around 7.<br><br>Let me know!<br>Maya</blockquote></blockquote></div>"#;

const ME_PERSONAL: (&str, &str) = ("Alex Rivera", "alex@icloud.demo");
const ME_WORK: (&str, &str) = ("Alex Rivera", "alex.rivera@gmail.demo");

fn personal() -> Vec<Seed> {
    vec![
        Seed {
            folder: FolderRole::Inbox,
            from: ("Maya Chen", "maya@chen.family"),
            to: ME_PERSONAL,
            subject: "Dinner on Saturday?",
            body: "Hey Alex!\n\nAre you and Sam free for dinner this Saturday? We're thinking of trying the new Basque place on Elm St around 7.\n\nLet me know!\nMaya",
            hours_ago: 30,
            id: "dinner-1@chen.family",
            reply_to: None,
            unread: false,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Sent,
            from: ME_PERSONAL,
            to: ("Maya Chen", "maya@chen.family"),
            subject: "Re: Dinner on Saturday?",
            body: "We'd love to! 7 works. Should I book?\n\nAlex\n\nOn Thu, Maya Chen <maya@chen.family> wrote:\n> Hey Alex!\n>\n> Are you and Sam free for dinner this Saturday? We're thinking of trying the new Basque place on Elm St around 7.\n>\n> Let me know!\n> Maya",
            hours_ago: 28,
            id: "dinner-2@icloud.demo",
            reply_to: Some("dinner-1@chen.family"),
            unread: false,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Inbox,
            from: ("Maya Chen", "maya@chen.family"),
            to: ME_PERSONAL,
            subject: "Re: Dinner on Saturday?",
            body: "Already done 😄 Table for four under Chen. See you then!\n\nM\n\nOn Fri, Alex Rivera <alex@icloud.demo> wrote:\n> We'd love to! 7 works. Should I book?\n>\n> Alex",
            hours_ago: 2,
            id: DINNER_REPLY_ID,
            reply_to: Some("dinner-2@icloud.demo"),
            unread: true,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Inbox,
            from: ("Apple", "no_reply@email.apple.demo"),
            to: ME_PERSONAL,
            subject: "Your receipt from Apple",
            body: "Receipt\n\niCloud+ with 200 GB storage — Monthly\nTotal: $2.99\n\nThis subscription renews automatically.",
            hours_ago: 50,
            id: "receipt-1@apple.demo",
            reply_to: None,
            unread: false,
            starred: false,
            attachment: Some("receipt.pdf"),
        },
        Seed {
            folder: FolderRole::Inbox,
            from: ("Northside Running Club", "hello@northside.run"),
            to: ME_PERSONAL,
            subject: "Sunday long run: new route 🏃",
            body: "Hi runners,\n\nThis Sunday we're heading along the river path for 14 km. Meet at the boathouse at 8:00. Coffee afterwards at Dock Street.\n\nSee you there,\nThe NRC team",
            hours_ago: 9,
            id: "run-1@northside.run",
            reply_to: None,
            unread: true,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Archive,
            from: ("Jordan Blake", "jordan@blake.studio"),
            to: ME_PERSONAL,
            subject: "Photos from the wedding",
            body: "Here's the full gallery link — the ones by the lake came out especially well.\n\nJordan",
            hours_ago: 24 * 12,
            id: "photos-1@blake.studio",
            reply_to: None,
            unread: false,
            starred: true,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Inbox,
            from: ("Kōwhai Coffee", "hello@kowhai.demo"),
            to: ME_PERSONAL,
            subject: "November roast: Ethiopia Guji is here",
            body: "November roast: Ethiopia Guji\n\nBright, floral and juicy, with notes of peach and jasmine.\n\nShop the roast: https://kowhai.demo/guji\n\nKōwhai Coffee · 12 Cuba St",
            hours_ago: 50,
            id: NEWSLETTER_ID,
            reply_to: None,
            unread: false,
            starred: false,
            attachment: None,
        },
    ]
}

fn work() -> Vec<Seed> {
    vec![
        Seed {
            folder: FolderRole::Inbox,
            from: ("Priya Natarajan", "priya@northwind.demo"),
            to: ME_WORK,
            subject: "Q4 roadmap review — slides attached",
            body: "Hi Alex,\n\nAttached are the draft slides for Thursday's roadmap review. Could you take a look at the sync-engine section and flag anything that looks off?\n\nIn particular:\n  • Is the offline-first milestone realistic for December?\n  • Should we move search indexing ahead of snooze?\n\nThanks!\nPriya",
            hours_ago: 5,
            id: "roadmap-1@northwind.demo",
            reply_to: None,
            unread: true,
            starred: true,
            attachment: Some("Q4-roadmap.key"),
        },
        Seed {
            folder: FolderRole::Inbox,
            from: ("GitHub", "notifications@github.demo"),
            to: ME_WORK,
            subject: "[nightpost] Fix IMAP IDLE reconnect (#142)",
            body: "@alex requested your review on this pull request.\n\nThis change reconnects IDLE sessions after a NAT timeout and backs off exponentially.\n\n3 files changed, 87 insertions(+), 12 deletions(-)",
            hours_ago: 1,
            id: "gh-142@github.demo",
            reply_to: None,
            unread: true,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Inbox,
            from: ("Sam Okafor", "sam@northwind.demo"),
            to: ME_WORK,
            subject: "Offsite logistics",
            body: "Team — the offsite is confirmed for the 18th–19th. Train tickets are booked; I'll send calendar invites today.\n\nSam",
            hours_ago: 26,
            id: "offsite-1@northwind.demo",
            reply_to: None,
            unread: false,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Sent,
            from: ME_WORK,
            to: ("Sam Okafor", "sam@northwind.demo"),
            subject: "Re: Offsite logistics",
            body: "Thanks Sam! Any dietary form we should fill in?",
            hours_ago: 25,
            id: "offsite-2@gmail.demo",
            reply_to: Some("offsite-1@northwind.demo"),
            unread: false,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Inbox,
            from: ("Sam Okafor", "sam@northwind.demo"),
            to: ME_WORK,
            subject: "Re: Offsite logistics",
            body: "Yes — link coming in the invite. Vegetarian is the default this time.",
            hours_ago: 20,
            id: "offsite-3@northwind.demo",
            reply_to: Some("offsite-2@gmail.demo"),
            unread: false,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Inbox,
            from: ("Linear", "updates@linear.demo"),
            to: ME_WORK,
            subject: "Weekly digest: 12 issues completed",
            body: "Your team completed 12 issues this week. Top contributors: Priya (5), Alex (4), Sam (3).",
            hours_ago: 72,
            id: "linear-1@linear.demo",
            reply_to: None,
            unread: false,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Drafts,
            from: ME_WORK,
            to: ("Priya Natarajan", "priya@northwind.demo"),
            subject: "Hiring plan notes",
            body: "Draft — two backend roles, one design. Need budget sign-off before posting.",
            hours_ago: 40,
            id: "draft-1@gmail.demo",
            reply_to: None,
            unread: false,
            starred: false,
            attachment: None,
        },
        Seed {
            folder: FolderRole::Spam,
            from: ("Prize Center", "winner@totally-legit.demo"),
            to: ME_WORK,
            subject: "You've WON a free cruise!!!",
            body: "Click here to claim your prize.",
            hours_ago: 15,
            id: "spam-1@totally-legit.demo",
            reply_to: None,
            unread: true,
            starred: false,
            attachment: None,
        },
    ]
}

fn seed_account(store: &Store, account: &Account, seeds: Vec<Seed>, roles: &[(&str, FolderRole)]) -> Result<()> {
    let mut folder_ids = std::collections::HashMap::new();
    for (path, role) in roles {
        folder_ids.insert(*role, store.upsert_folder(account.id, path, *role)?);
    }
    seed_messages(store, account, &folder_ids, seeds, 1)
}

/// Save `seeds` as `account`'s messages, with UIDs counting up from
/// `first_uid`. Every seed's folder must be in `folder_ids`.
fn seed_messages(store: &Store, account: &Account, folder_ids: &std::collections::HashMap<FolderRole, FolderId>, seeds: Vec<Seed>, first_uid: u32) -> Result<()> {
    // Map our ids to full reference chains as we go.
    let mut chains: std::collections::HashMap<&str, Vec<String>> = Default::default();
    for (i, s) in seeds.into_iter().enumerate() {
        let Some(&folder_id) = folder_ids.get(&s.folder) else { continue };
        let references = match s.reply_to {
            Some(parent) => {
                let mut c = chains.get(parent).cloned().unwrap_or_default();
                c.push(parent.to_string());
                c
            }
            None => vec![],
        };
        chains.insert(s.id, references.clone());
        let mut m = Message {
            id: 0,
            account_id: account.id,
            folder_id,
            uid: first_uid + i as u32,
            message_id: s.id.to_string(),
            thread_key: String::new(),
            in_reply_to: s.reply_to.unwrap_or_default().to_string(),
            references,
            subject: s.subject.to_string(),
            from: Contact::new(s.from.0, s.from.1),
            to: vec![Contact::new(s.to.0, s.to.1)],
            cc: vec![],
            date: Utc::now() - Duration::hours(s.hours_ago),
            snippet: crate::parse::make_snippet(s.body),
            body_text: s.body.to_string(),
            body_html: match s.id {
                NEWSLETTER_ID => Some(NEWSLETTER_HTML.to_string()),
                DINNER_REPLY_ID => Some(DINNER_REPLY_HTML.to_string()),
                _ => None,
            },
            attachments: s
                .attachment
                .map(|f| vec![Attachment { filename: f.into(), mime_type: "application/octet-stream".into(), size: 482_113 }])
                .unwrap_or_default(),
            unread: s.unread,
            starred: s.starred,
            // The newsletter and the club's mail show off the tabs.
            category: match s.from.1 {
                _ if s.id == NEWSLETTER_ID => crate::category::PROMOTIONS,
                e if e.contains("running") => crate::category::SOCIAL,
                _ => crate::category::PRIMARY,
            },
        };
        m.thread_key = store.resolve_thread_key(account.id, &m.message_id, &m.in_reply_to, &m.references)?;
        store.insert_message(&m)?;
    }
    Ok(())
}

/// The pretend server's UIDs for [`archive`] mail start here, clear of
/// the seeded mail's.
const ARCHIVE_UID: u32 = 1_000;

/// A demo account's older mail, which "a first sync didn't download": it
/// lives only on the pretend server until a search finds it there
/// ([`search_server`]). All in the account's Archive folder.
fn archive(account: &Account) -> Vec<Seed> {
    const DAY: i64 = 24;
    let seed = |from, to, subject, body, days: i64, id, attachment| Seed {
        folder: FolderRole::Archive,
        from,
        to,
        subject,
        body,
        hours_ago: days * DAY,
        id,
        reply_to: None,
        unread: false,
        starred: false,
        attachment,
    };
    match account.email.as_str() {
        e if e == ME_WORK.1 => vec![
            seed(
                ("Priya Natarajan", "priya@northwind.demo"),
                ME_WORK,
                "Northwind kickoff notes",
                "Hi Alex,\n\nNotes from Monday's kickoff are attached. The budget is agreed, and the first milestone is the offline sync prototype.\n\nPriya",
                700,
                "kickoff-1@northwind.demo",
                Some("kickoff-notes.pdf"),
            ),
            seed(
                ("Northwind Accounts", "accounts@northwind.demo"),
                ME_WORK,
                "Invoice NW-2291 paid",
                "Thanks, Alex. Invoice NW-2291 for the September consulting work has been paid in full.",
                420,
                "invoice-2291@northwind.demo",
                None,
            ),
            // Within the last year, for the backfill to bring down.
            seed(
                ("Priya Natarajan", "priya@northwind.demo"),
                ME_WORK,
                "Northwind contract renewal",
                "Hi Alex,\n\nThe renewal is signed for another year, on the same terms. Thanks for all the work on the sync engine.\n\nPriya",
                200,
                "renewal@northwind.demo",
                None,
            ),
        ],
        e if e == ME_PERSONAL.1 => vec![
            seed(
                ("Kea Air", "bookings@kea-air.demo"),
                ME_PERSONAL,
                "Your trip to Wellington is confirmed",
                "Kia ora Alex,\n\nYour flight to Wellington on 14 March is confirmed. Booking reference KX7Q2P.\n\nKea Air",
                500,
                "trip-wlg@kea-air.demo",
                None,
            ),
            seed(
                ("Maya Chen", "maya@chen.family"),
                ME_PERSONAL,
                "Photos from the lake house",
                "Here are the photos from the lake house weekend. The one of Sam and the kayak is my favourite!\n\nMaya",
                1_100,
                "lake-house@chen.family",
                None,
            ),
        ],
        _ => vec![],
    }
}

/// A demo account's server search: finds the account's older mail
/// that matches `query` and isn't here yet, and saves it in the Archive
/// folder, as a real server search does with All Mail. The pretend
/// server's index is the local search itself, on a database of its own in
/// memory, so the two agree.
pub fn search_server(store: &Store, account: &Account, query: &str) -> Result<crate::engine::ServerFound> {
    use std::collections::HashMap;
    let mut found = crate::engine::ServerFound::default();
    let Some(folder) = store.folder_by_role(account.id, FolderRole::Archive)? else { return Ok(found) };
    let server = Store::open(std::path::Path::new(":memory:"))?;
    let mut there = account.clone();
    there.id = server.add_account(account)?;
    let server_folder = server.upsert_folder(there.id, &folder.path, FolderRole::Archive)?;
    seed_messages(&server, &there, &HashMap::from([(FolderRole::Archive, server_folder)]), archive(account), ARCHIVE_UID)?;
    let mut matched = Vec::new();
    for t in server.threads(&MailboxView::Everything, query, 100)? {
        matched.extend(server.thread_messages(there.id, &t.thread_key)?.into_iter().map(|m| m.uid));
    }
    let known: std::collections::HashSet<u32> = store.known_uids(folder.id)?.into_iter().collect();
    let ids = HashMap::from([(FolderRole::Archive, folder.id)]);
    let mut added = Vec::new();
    for (i, seed) in archive(account).into_iter().enumerate() {
        let uid = ARCHIVE_UID + i as u32;
        if matched.contains(&uid) && !known.contains(&uid) {
            seed_messages(store, account, &ids, vec![seed], uid)?;
            added.push(uid);
        }
    }
    (found.missing, found.fetched) = (added.len(), added.len());
    found.threads = store.threads_of_uids(folder.id, &added)?;
    Ok(found)
}

/// A demo account's backfill step: up to `budget` of its older mail from
/// `since` on that isn't here yet, newest first, saved in the Archive
/// folder, as a real backfill does with All Mail. Offline.
pub fn backfill(store: &Store, account: &Account, since: chrono::DateTime<Utc>, budget: usize) -> Result<crate::engine::ServerFound> {
    use std::collections::{HashMap, HashSet};
    let mut found = crate::engine::ServerFound::default();
    let Some(folder) = store.folder_by_role(account.id, FolderRole::Archive)? else { return Ok(found) };
    let known: HashSet<u32> = store.known_uids(folder.id)?.into_iter().collect();
    let now = Utc::now();
    let mut missing: Vec<(u32, Seed)> = archive(account)
        .into_iter()
        .enumerate()
        .map(|(i, seed)| (ARCHIVE_UID + i as u32, seed))
        .filter(|(uid, seed)| now - chrono::Duration::hours(seed.hours_ago) >= since && !known.contains(uid))
        .collect();
    missing.sort_by_key(|(_, seed)| seed.hours_ago);
    found.missing = missing.len();
    let ids = HashMap::from([(FolderRole::Archive, folder.id)]);
    let mut added = Vec::new();
    for (uid, seed) in missing.into_iter().take(budget) {
        seed_messages(store, account, &ids, vec![seed], uid)?;
        added.push(uid);
    }
    found.fetched = added.len();
    found.threads = store.threads_of_uids(folder.id, &added)?;
    Ok(found)
}

/// Add the demo accounts (idempotent).
pub fn seed(store: &Store) -> Result<()> {
    if store.accounts()?.iter().any(|a| a.demo) {
        return Ok(());
    }
    let mk = |name: &str, (_, email): (&str, &str), color: &str, imap: &str, smtp: &str| Account {
        id: 0,
        display_name: name.into(),
        email: email.into(),
        username: email.into(),
        imap: ServerConfig { host: imap.into(), port: 993, security: Security::Tls },
        smtp: ServerConfig { host: smtp.into(), port: 587, security: Security::StartTls },
        color: color.into(),
        signature: "— Alex".into(),
        demo: true,
        auth: Auth::Password,
    };
    let mut personal_acc = mk("Alex Rivera", ME_PERSONAL, "#3693f3", "imap.mail.me.com", "smtp.mail.me.com");
    personal_acc.id = store.add_account(&personal_acc)?;
    seed_account(
        store,
        &personal_acc,
        personal(),
        &[
            ("INBOX", FolderRole::Inbox),
            ("Sent Messages", FolderRole::Sent),
            ("Drafts", FolderRole::Drafts),
            ("Archive", FolderRole::Archive),
            ("Junk", FolderRole::Spam),
            ("Deleted Messages", FolderRole::Trash),
            ("Receipts", FolderRole::Other),
        ],
    )?;
    let mut work_acc = mk("Alex Rivera", ME_WORK, "#d93025", "imap.gmail.com", "smtp.gmail.com");
    work_acc.id = store.add_account(&work_acc)?;
    seed_account(
        store,
        &work_acc,
        work(),
        &[
            ("INBOX", FolderRole::Inbox),
            ("[Gmail]/Sent Mail", FolderRole::Sent),
            ("[Gmail]/Drafts", FolderRole::Drafts),
            ("[Gmail]/All Mail", FolderRole::Archive),
            ("[Gmail]/Spam", FolderRole::Spam),
            ("[Gmail]/Trash", FolderRole::Trash),
            ("Projects/NightPost", FolderRole::Other),
            ("Clients", FolderRole::Other),
        ],
    )?;
    // Gmail-style labels: the PR notification is also labelled with its project.
    let project = store.upsert_folder(work_acc.id, "Projects/NightPost", FolderRole::Other)?;
    let key = store.resolve_thread_key(work_acc.id, "gh-142@github.demo", "", &[])?;
    store.copy_thread_local(work_acc.id, &key, project)?;
    Ok(())
}

pub fn remove(store: &Store) -> Result<()> {
    for a in store.accounts()?.into_iter().filter(|a| a.demo) {
        store.remove_account(a.id)?;
    }
    Ok(())
}
