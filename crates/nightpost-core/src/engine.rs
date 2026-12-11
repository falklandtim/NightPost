//! The IMAP sync engine and server-side mail actions.
//!
//! Every function here is blocking; callers run them on a worker thread.

use crate::activity::Level;
use crate::credentials;
use crate::models::*;
use crate::parse;
use crate::smtp::{self, OutgoingMessage};
use crate::store::Store;
use crate::sync_plan;
use anyhow::{anyhow, Context, Result};
use std::collections::{BTreeMap, HashSet};
use std::net::TcpStream;

type Session = imap::Session<native_tls::TlsStream<TcpStream>>;

/// How many of the newest messages to download per folder on first sync.
pub const INITIAL_WINDOW: usize = 300;
const FETCH_CHUNK: usize = 25;

/// Connect and sign in, by password or Google sign-in as the account uses.
pub fn connect(account: &Account) -> Result<Session> {
    match account.auth {
        Auth::Password => connect_with(account, &credentials::get_password(&account.email)?),
        Auth::Google => crate::oauth::imap_login(open_client(account)?, account).with_context(|| format!("signing in {}", account.email)),
    }
}

fn open_client(account: &Account) -> Result<imap::Client<native_tls::TlsStream<TcpStream>>> {
    let tls = native_tls::TlsConnector::builder().build()?;
    let s = &account.imap;
    if s.security == Security::None {
        return Err(anyhow!("unencrypted IMAP is not supported"));
    }
    // Not imap::connect: it opens the socket with no timeouts, and a
    // connection that died quietly (a phone going to the background, Wi-Fi
    // changing) then blocked a sync for ever, spinner and all.
    let tcp = open_tcp(s)?;
    let client = match s.security {
        Security::StartTls => {
            let mut plain = imap::Client::new(tcp);
            plain.read_greeting()?;
            plain.secure(&s.host, &tls)?
        }
        _ => {
            let stream = tls.connect(&s.host, tcp).map_err(|e| anyhow!("TLS with {}: {e}", s.host))?;
            let mut client = imap::Client::new(stream);
            client.read_greeting()?;
            client
        }
    };
    Ok(client)
}

/// A TCP connection to `server` that gives up rather than hang: 20 seconds
/// to connect, and [`crate::idle::IO_TIMEOUT`] for any one read or write.
pub(crate) fn open_tcp(server: &ServerConfig) -> Result<TcpStream> {
    use std::net::ToSocketAddrs;
    let addr = (server.host.as_str(), server.port)
        .to_socket_addrs()
        .with_context(|| format!("looking up {}", server.host))?
        .next()
        .ok_or_else(|| anyhow!("couldn't find {}", server.host))?;
    let tcp = TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(20))
        .with_context(|| format!("connecting to {}:{}", server.host, server.port))?;
    tcp.set_read_timeout(Some(crate::idle::IO_TIMEOUT))?;
    tcp.set_write_timeout(Some(crate::idle::IO_TIMEOUT))?;
    keep_alive(&tcp)?;
    Ok(tcp)
}

/// Quiet time before the first TCP keepalive probe.
pub(crate) const KEEPALIVE_AFTER: std::time::Duration = std::time::Duration::from_secs(60);
/// Time between probes once the other end stops answering.
pub(crate) const KEEPALIVE_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

/// Send TCP keepalives on a quiet connection. A push connection sits
/// silent through each IDLE wait (`idle::CYCLE`), and something on the
/// way to Gmail forgot such connections in under 8 minutes: every cycle
/// ended in "Operation timed out" and a fresh sign-in, the dead connection
/// still counted towards Gmail's limit of 15, and mail that arrived in the
/// meantime waited for the next timed check. A probe every minute keeps the
/// route open, and a connection that dies anyway is noticed within about
/// two minutes instead of at the end of the cycle.
fn keep_alive(tcp: &TcpStream) -> Result<()> {
    let ka = socket2::TcpKeepalive::new().with_time(KEEPALIVE_AFTER).with_interval(KEEPALIVE_EVERY).with_retries(4);
    socket2::SockRef::from(tcp).set_tcp_keepalive(&ka).context("turning on TCP keepalive")
}

/// Connect with a password (account setup checks one before saving it).
pub fn connect_with(account: &Account, password: &str) -> Result<Session> {
    let client = open_client(account)?;
    let session = client
        .login(&account.username, password)
        .map_err(|(e, _)| anyhow!("IMAP login failed for {}: {e}", account.username))?;
    Ok(session)
}

/// Check credentials for the account setup screen.
pub fn test_login(account: &Account, password: &str) -> Result<()> {
    let mut s = connect_with(account, password)?;
    let _ = s.logout();
    Ok(())
}

#[derive(Debug, Clone)]
pub enum SyncProgress {
    Folder { account_id: AccountId, name: String, done: usize, total: usize },
    NewMessages { account_id: AccountId, count: usize },
}

/// Sync one folder now: one the phone has just opened, while a long sync
/// may still be working through the others (on its own connection; a
/// message both save is kept once). Does nothing for the demo accounts.
pub fn sync_folder_now(store: &Store, account: &Account, folder: &Folder) -> Result<usize> {
    if account.demo {
        return Ok(0);
    }
    let mut session = connect(account)?;
    let n = sync_folder_slim_first(store, &mut session, account, folder, &|| connect(account)).with_context(|| format!("syncing {}", folder.path))?;
    let _ = session.logout();
    Ok(n)
}

/// Sync just the Inbox, after a push from the server. Falls back to a full
/// sync if the folders haven't been discovered yet.
pub fn sync_inbox(store: &Store, account: &Account) -> Result<usize> {
    if account.demo {
        return Ok(0);
    }
    let Some(inbox) = store.folder_by_role(account.id, FolderRole::Inbox)? else {
        return sync_account(store, account, |_| {});
    };
    let r = (|| {
        let mut session = connect(account)?;
        let n = sync_folder_slim_first(store, &mut session, account, &inbox, &|| connect(account))?;
        let _ = session.logout();
        Ok(n)
    })();
    match &r {
        Ok(n) => {
            store.sync_ok(account.id);
            if *n > 0 {
                store.note(Some(account.id), Level::Info, format!("Inbox: {n} new"));
            }
        }
        Err(e) => store.sync_failed(account.id, &format!("{e:#}")),
    }
    r
}

/// Full sync of one account: folder list, new messages, flag changes, deletions.
pub fn sync_account(store: &Store, account: &Account, progress: impl FnMut(SyncProgress)) -> Result<usize> {
    if account.demo {
        return Ok(0);
    }
    let started = std::time::Instant::now();
    let r = sync_all_folders(store, account, progress);
    match &r {
        Ok((tally, folders)) => {
            store.sync_ok(account.id);
            store.note(Some(account.id), Level::Info, checked_note(tally, *folders, started.elapsed()));
        }
        Err(e) => store.sync_failed(account.id, &format!("{e:#}")),
    }
    r.map(|(tally, _)| tally.new)
}

/// The activity line for one account's sync: what was checked, and how
/// long it took, so a slow sync shows in Sync activity and the log.
fn checked_note(t: &Tally, folders: usize, took: std::time::Duration) -> String {
    let flags = if t.flags_only > 0 { format!(", {} just flags", t.flags_only) } else { String::new() };
    let failed = if t.failed > 0 { format!(", {} couldn't be synced", t.failed) } else { String::new() };
    // "16 of 111": the labels nothing said had changed weren't asked about.
    let checked = if t.waiting > 0 { format!("{} of {folders}", folders.saturating_sub(t.waiting)) } else { folders.to_string() };
    format!("Checked {checked} folders ({} unchanged{flags}{failed}) · {} new · {:.1} s", t.unchanged, t.new, took.as_secs_f64())
}

/// Sync several accounts side by side, each on its own thread, server
/// connection and database handle, so one big or slow account doesn't hold
/// up the rest. `progress` hears from every account (each report says which).
/// Returns each account's result, in the order given.
pub fn sync_accounts(store: &Store, accounts: Vec<Account>, progress: impl Fn(SyncProgress) + Sync) -> Vec<(Account, Result<usize>)> {
    // A handle each, opened here: a database handle can move to another
    // thread but not be shared by two.
    let jobs: Vec<(Account, Result<Store>)> = accounts.into_iter().map(|a| (a, store.reopen())).collect();
    let progress = &progress;
    std::thread::scope(|scope| {
        let running: Vec<_> = jobs
            .into_iter()
            .map(|(a, handle)| {
                let job = scope.spawn({
                    let a = a.clone();
                    move || sync_account(&handle?, &a, progress)
                });
                (a, job)
            })
            .collect();
        running
            .into_iter()
            .map(|(a, job)| {
                let r = job.join().unwrap_or_else(|_| Err(anyhow!("the sync of {} stopped unexpectedly", a.email)));
                (a, r)
            })
            .collect()
    })
}

/// The work of `sync_account`: what the check came to, and how many
/// folders there were.
fn sync_all_folders(store: &Store, account: &Account, mut progress: impl FnMut(SyncProgress)) -> Result<(Tally, usize)> {
    let mut session = connect(account)?;
    let names = session.list(Some(""), Some("*"))?;
    let mut found = Vec::new();
    for n in names.iter() {
        let attrs: Vec<String> = n
            .attributes()
            .iter()
            .map(|a| match a {
                imap::types::NameAttribute::NoSelect => "\\Noselect".to_string(),
                imap::types::NameAttribute::Custom(c) => c.to_string(),
                other => format!("{other:?}"),
            })
            .collect();
        if attrs.iter().any(|a| a.eq_ignore_ascii_case("\\Noselect") || a.eq_ignore_ascii_case("\\NonExistent")) {
            continue;
        }
        // Gmail's [Gmail]/Important duplicates INBOX; skip it. The snooze
        // state folder isn't mail, under its own name or OwlPost's.
        let state = [crate::snooze_sync::STATE_FOLDER, crate::snooze_sync::LEGACY_STATE_FOLDER];
        if n.name().eq_ignore_ascii_case("[Gmail]/Important") || state.contains(&n.name()) {
            continue;
        }
        found.push((n.name().to_string(), attrs));
    }
    drop(names);
    let mut paths = Vec::new();
    for (path, role) in folder_roles(&found) {
        store.upsert_folder(account.id, &path, role)?;
        paths.push(path);
    }
    store.delete_folders_not_in(account.id, &paths)?;

    let mut folders = store.folders(account.id)?;
    // The folders you look at first (Inbox, Sent, Drafts, Archive, All
    // Mail), so the phone is usable long before a first sync ends.
    folders.sort_by_key(|f| sync_plan::sync_rank(f.role));
    let condstore = session.capabilities().map(|c| c.has_str("CONDSTORE")).unwrap_or(false);
    let total = folders.len();
    let tally = sync_folders_and_labels(store, &mut session, account, folders, condstore, &|| connect(account), &mut progress)?;
    let _ = session.logout();
    // Snoozes made, cancelled or due on other machines.
    if let Err(e) = crate::snooze_sync::sync_snoozes(store, account) {
        store.note(Some(account.id), Level::Warn, format!("Couldn't sync snoozes and tabs: {e:#}"));
    }
    Ok((tally, total))
}

/// Check an account's folders: first all but its plain Gmail labels, then
/// only the labels that may have changed (`gmail_labels`), or every label
/// when a sweep is due or there's no telling.
fn sync_folders_and_labels<T: std::io::Read + std::io::Write>(
    store: &Store,
    session: &mut imap::Session<T>,
    account: &Account,
    folders: Vec<Folder>,
    condstore: bool,
    reconnect: &impl Fn() -> Result<imap::Session<T>>,
    progress: &mut impl FnMut(SyncProgress),
) -> Result<Tally> {
    let total = folders.len();
    let (labels, first): (Vec<Folder>, Vec<Folder>) = folders.into_iter().partition(|f| gmail_labels::waits_for_changes(account, f, condstore));
    let now = sync_plan::now_secs();
    let sweep = labels.is_empty() || gmail_labels::sweep_due(gmail_labels::last_sweep(store, account.id), now);
    // The counters from the last sync, read before this one saves new ones.
    let sources = if sweep { Vec::new() } else { gmail_labels::sources(store, &first)? };
    // Progress counts every folder of the account, labels included.
    let mut whole = |p: SyncProgress| match p {
        SyncProgress::Folder { account_id, name, done, .. } => progress(SyncProgress::Folder { account_id, name, done, total }),
        other => progress(other),
    };
    let mut tally = sync_folders(store, session, account, &first, condstore, reconnect, &mut whole)?;
    if labels.is_empty() || tally.lost {
        tally.failed += if tally.lost { labels.len() } else { 0 };
        return Ok(tally);
    }
    let chosen: Vec<Folder> = if sweep {
        labels
    } else {
        let started = std::time::Instant::now();
        let touched = gmail_labels::touched(store, session, &sources);
        log_if_slow(account.id, "All Mail, Trash and Spam", "asked what changed", started.elapsed());
        match touched {
            Ok(touched) => {
                let (chosen, waiting): (Vec<Folder>, Vec<Folder>) = labels.into_iter().partition(|f| touched.contains(&f.id));
                tally.waiting = waiting.len();
                chosen
            }
            Err(e) => {
                log::info!("sync: checking every label of account {}: {e:#}", account.id);
                labels
            }
        }
    };
    let all_labels = tally.waiting == 0;
    // …and counts on from the folders already done.
    let done = first.len();
    let mut offset = |p: SyncProgress| match p {
        SyncProgress::Folder { account_id, name, done: i, .. } => whole(SyncProgress::Folder { account_id, name, done: done + i, total }),
        other => whole(other),
    };
    let rest = sync_folders(store, session, account, &chosen, condstore, reconnect, &mut offset)?;
    if all_labels && !rest.lost {
        gmail_labels::swept(store, account.id, now);
    }
    Ok(tally.and(rest))
}

/// A folder's check taking longer than this is named in the log, to show
/// where a slow sync's time goes.
const SLOW_FOLDER: std::time::Duration = std::time::Duration::from_secs(2);

/// The log line for one folder's check, if it was slow: which folder, what
/// was done (`what`) and how long it took. Folder names only, no mail.
fn slow_folder_line(account: AccountId, path: &str, what: &str, took: std::time::Duration) -> Option<String> {
    (took >= SLOW_FOLDER).then(|| format!("sync: account {account}: {path} took {:.1} s ({what})", took.as_secs_f64()))
}

/// Log [`slow_folder_line`]'s line, if there is one.
fn log_if_slow(account: AccountId, path: &str, what: &str, took: std::time::Duration) {
    if let Some(line) = slow_folder_line(account, path, what, took) {
        log::info!("{line}");
    }
}

/// What one account's check of its folders came to.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tally {
    /// New emails saved.
    pub(crate) new: usize,
    /// Folders that couldn't be synced.
    pub(crate) failed: usize,
    /// Folders left alone: the server said nothing changed.
    pub(crate) unchanged: usize,
    /// Folders where only flags changed, brought up to date with
    /// `CHANGEDSINCE` rather than a full check.
    pub(crate) flags_only: usize,
    /// Gmail labels not asked about: nothing said they changed.
    pub(crate) waiting: usize,
    /// The connection was lost and couldn't be replaced, so the check
    /// stopped there.
    pub(crate) lost: bool,
}

impl Tally {
    /// Two checks of one account, one after the other, as one.
    fn and(self, then: Tally) -> Tally {
        Tally {
            new: self.new + then.new,
            failed: self.failed + then.failed,
            unchanged: self.unchanged + then.unchanged,
            flags_only: self.flags_only + then.flags_only,
            waiting: self.waiting + then.waiting,
            lost: self.lost || then.lost,
        }
    }
}

/// Check each folder in turn, in the order given, doing only what the
/// server's status says it needs (`sync_plan::check`): nothing, the flags
/// changed since last time, or a full check.
fn sync_folders<T: std::io::Read + std::io::Write>(
    store: &Store,
    session: &mut imap::Session<T>,
    account: &Account,
    folders: &[Folder],
    condstore: bool,
    reconnect: impl Fn() -> Result<imap::Session<T>>,
    progress: &mut impl FnMut(SyncProgress),
) -> Result<Tally> {
    let total = folders.len();
    let mut tally = Tally::default();
    for (i, f) in folders.iter().enumerate() {
        progress(SyncProgress::Folder { account_id: account.id, name: f.name.clone(), done: i, total });
        let started = std::time::Instant::now();
        // One STATUS question instead of a full check, for every folder
        // but the Inbox (always checked: it's one folder, and its tabs
        // are sorted as it syncs). A failed question just means a full check.
        let status = if f.role == FolderRole::Inbox { None } else { sync_plan::folder_status(session, &f.path, condstore).ok().flatten() };
        let now = sync_plan::now_secs();
        let saved = store.folder_status(f.id)?;
        let check = match &status {
            Some(st) => sync_plan::check(saved.as_ref(), st, now),
            None => sync_plan::Check::Full,
        };
        if check == sync_plan::Check::Skip {
            tally.unchanged += 1;
            log_if_slow(account.id, &f.path, "unchanged", started.elapsed());
            continue;
        }
        let attempt = |s: &mut imap::Session<T>| match check {
            sync_plan::Check::FlagsSince(modseq) => sync_flags_since(store, s, f, modseq).map(|()| 0),
            _ => sync_folder_slim_first(store, s, account, f, &reconnect),
        };
        let (result, connected) = retry_on_new_connection(session, attempt, |s| s.noop().is_ok(), &reconnect);
        let what = match (check, result.is_ok()) {
            (_, false) => "failed",
            (sync_plan::Check::FlagsSince(_), true) => "just flags",
            _ => "in full",
        };
        log_if_slow(account.id, &f.path, what, started.elapsed());
        if !connected {
            // No way back to the server: say so once, not once per folder.
            tally.failed += total - i;
            tally.lost = true;
            store.note(Some(account.id), Level::Warn, format!("Lost the connection; {} folders left for the next sync", total - i));
            break;
        }
        match result {
            Ok(n) => {
                tally.new += n;
                // The status from before the check: anything that changed
                // during it shows as a change next time. A flags-only check
                // keeps the time of the last full one, so the daily full
                // check still comes round.
                if let Some(st) = &status {
                    let checked_at = match (check, &saved) {
                        (sync_plan::Check::FlagsSince(_), Some((_, at))) => *at,
                        _ => now,
                    };
                    store.set_folder_status(f.id, &st.key(), checked_at)?;
                }
                if matches!(check, sync_plan::Check::FlagsSince(_)) {
                    tally.flags_only += 1;
                }
                if n > 0 {
                    progress(SyncProgress::NewMessages { account_id: account.id, count: n });
                }
            }
            Err(e) => {
                tally.failed += 1;
                store.note(Some(account.id), Level::Warn, format!("Couldn't sync {}: {e:#}", f.path));
            }
        }
    }
    Ok(tally)
}

/// Bring a folder's flags up to date when no mail came or went: ask only
/// for the messages whose flags changed since `modseq` (CONDSTORE
/// `CHANGEDSINCE`, RFC 7162), not for every flag in the folder. Opened
/// read-only (EXAMINE), since nothing here changes the folder.
fn sync_flags_since<T: std::io::Read + std::io::Write>(store: &Store, session: &mut imap::Session<T>, folder: &Folder, modseq: u64) -> Result<()> {
    session.examine(&folder.path)?;
    for fetch in session.uid_fetch("1:*", format!("(UID FLAGS) (CHANGEDSINCE {modseq})"))?.iter() {
        if let Some(uid) = fetch.uid {
            let (unread, starred) = flags(fetch.flags());
            store.set_flags_by_uid(folder.id, uid, unread, starred)?;
        }
    }
    Ok(())
}

/// Each folder's role. The server's SPECIAL-USE flags win: once it marks
/// `[Gmail]/Trash` as `\\Trash`, a plain label that happens to be called
/// "Deleted Messages" or "Drafts" (old clients made these) is just a folder.
fn folder_roles(found: &[(String, Vec<String>)]) -> Vec<(String, FolderRole)> {
    let flagged: Vec<FolderRole> = found.iter().filter_map(|(_, a)| FolderRole::from_attributes(a)).collect();
    found
        .iter()
        .map(|(path, attrs)| {
            let role = FolderRole::from_attributes(attrs).unwrap_or_else(|| match FolderRole::from_name(path) {
                r if r != FolderRole::Inbox && flagged.contains(&r) => FolderRole::Other,
                r => r,
            });
            (path.clone(), role)
        })
        .collect()
}

/// Which messages to download, newest first. The first sync takes the
/// newest [`INITIAL_WINDOW`]; after that only mail that arrived since
/// (UIDs above the last one seen). Older mail outside the window stays on
/// the server: without the `last_uid` floor, every sync of a big folder
/// like All Mail re-downloaded hundreds of old messages.
fn uids_to_fetch(server: &HashSet<u32>, known: &HashSet<u32>, last_uid: u32) -> Vec<u32> {
    let mut new: Vec<u32> = server.difference(known).copied().filter(|u| last_uid == 0 || *u > last_uid).collect();
    new.sort_unstable_by(|a, b| b.cmp(a));
    if last_uid == 0 {
        new.truncate(INITIAL_WINDOW);
    }
    new
}

/// Run `attempt` on the connection. If it fails and the connection has
/// died (a phone changing networks or going to the background, a server
/// timeout), connect again and try once more. Without this, one dropped
/// connection failed every folder after it, including the snoozed mail's.
/// Returns the result and whether there's still a working connection.
fn retry_on_new_connection<S, T>(
    session: &mut S,
    mut attempt: impl FnMut(&mut S) -> Result<T>,
    alive: impl FnOnce(&mut S) -> bool,
    reconnect: impl FnOnce() -> Result<S>,
) -> (Result<T>, bool) {
    let first = attempt(session);
    if first.is_ok() || alive(session) {
        return (first, true);
    }
    match reconnect() {
        Ok(fresh) => {
            *session = fresh;
            (attempt(session), true)
        }
        Err(e) => (Err(e.context("reconnecting")), false),
    }
}

/// Of the `new` UIDs, file the emails this account already has (the same
/// Message-ID in another folder) from the local copy, and return the rest,
/// which need downloading. Asking for only the Message-ID costs a few bytes
/// an email, against the whole email with its attachments: on Gmail, where
/// every label is a folder holding copies, this is most of a first sync.
fn reuse_known_mail<T: std::io::Read + std::io::Write>(store: &Store, session: &mut imap::Session<T>, account: &Account, folder: &Folder, new: &[u32]) -> Result<Vec<u32>> {
    let mut download = Vec::new();
    for chunk in new.chunks(500) {
        let fetches = session.uid_fetch(uid_set(chunk), "(UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])")?;
        let mut answered = HashSet::new();
        for fetch in fetches.iter() {
            let Some(uid) = fetch.uid else { continue };
            answered.insert(uid);
            let (unread, starred) = flags(fetch.flags());
            let unread = unread && !matches!(folder.role, FolderRole::Sent | FolderRole::Drafts);
            let known = match fetch.header().and_then(parse::message_id_of) {
                Some(id) => store.copy_known_message(account.id, &id, folder.id, uid, unread, starred)?,
                None => false,
            };
            if !known {
                download.push(uid);
            }
        }
        // A server that skipped one: download it the usual way.
        download.extend(chunk.iter().filter(|u| !answered.contains(u)));
    }
    // Newest first, as uids_to_fetch gave them.
    download.sort_unstable_by(|a, b| b.cmp(a));
    Ok(download)
}

/// Bring one folder into line with the server. With `slim`, big emails
/// come without their attachments (`slim_fetch`); an error marked
/// [`SlimFailed`] means that part went wrong and the connection can't be
/// trusted: see [`sync_folder_slim_first`].
fn sync_folder<T: std::io::Read + std::io::Write>(store: &Store, session: &mut imap::Session<T>, account: &Account, folder: &Folder, slim: bool) -> Result<usize> {
    let started = std::time::Instant::now();
    let mbox = session.select(&folder.path)?;
    let validity = mbox.uid_validity.unwrap_or(0);
    if folder.uid_validity != 0 && folder.uid_validity != validity {
        log::info!("UIDVALIDITY changed for {}, resyncing", folder.path);
        store.clear_folder(folder.id)?;
    }
    let server: HashSet<u32> = if mbox.exists == 0 { HashSet::new() } else { session.uid_search("ALL")? };
    let known: HashSet<u32> = store.known_uids(folder.id)?.into_iter().collect();

    // Deleted on the server.
    let gone: Vec<u32> = known.difference(&server).copied().collect();
    store.delete_uids(folder.id, &gone)?;

    // Flag refresh for what we already have.
    let still: Vec<u32> = known.intersection(&server).copied().collect();
    for chunk in still.chunks(500) {
        let set = uid_set(chunk);
        for fetch in session.uid_fetch(&set, "(UID FLAGS)")?.iter() {
            if let Some(uid) = fetch.uid {
                let (unread, starred) = flags(fetch.flags());
                store.set_flags_by_uid(folder.id, uid, unread, starred)?;
            }
        }
    }

    let checked = started.elapsed();
    let new = uids_to_fetch(&server, &known, folder.last_uid);
    let new = reuse_known_mail(store, session, account, folder, &new)?;
    let inserted = download_new(store, session, account, folder, &new, slim)?;
    if folder.role == FolderRole::Inbox {
        let fetched = started.elapsed();
        if let Err(e) = sort_inbox(store, session, account, folder) {
            store.note(Some(account.id), Level::Warn, format!("Couldn't sort {} into tabs: {e:#}", folder.path));
        }
        let sorted = started.elapsed();
        if let Err(e) = crate::snooze_sync::label_tabs(store, account) {
            store.note(Some(account.id), Level::Warn, format!("Couldn't label your tabs on Gmail: {e:#}"));
        }
        // Where an Inbox sync's time goes, to see what's worth making quicker.
        let s = |d: std::time::Duration| d.as_secs_f64();
        let (all, labelled) = (started.elapsed(), started.elapsed() - sorted);
        log::info!(
            "sync: Inbox of account {}: {:.1} s (flags {:.1}, new mail {:.1}, tabs {:.1}, tab labels {:.1})",
            account.id,
            s(all),
            s(checked),
            s(fetched - checked),
            s(sorted - fetched),
            s(labelled)
        );
    }
    let max_uid = server.iter().copied().max().unwrap_or(folder.last_uid);
    store.set_folder_sync_state(folder.id, validity, max_uid.max(folder.last_uid))?;
    Ok(inserted)
}

/// A slim download went wrong. The IMAP library stops reading a reply it
/// can't parse (imap-proto 0.10 trips over some part structures), leaving
/// the rest of it on the connection, so the connection is finished with.
#[derive(Debug)]
pub struct SlimFailed;

impl std::fmt::Display for SlimFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("downloading without attachments")
    }
}

/// [`sync_folder`] with slim downloads, and if they go wrong, the folder
/// again on a new connection with whole emails, as before slim downloads.
pub(crate) fn sync_folder_slim_first<T: std::io::Read + std::io::Write>(
    store: &Store,
    session: &mut imap::Session<T>,
    account: &Account,
    folder: &Folder,
    reconnect: &impl Fn() -> Result<imap::Session<T>>,
) -> Result<usize> {
    match sync_folder(store, session, account, folder, true) {
        Err(e) if e.downcast_ref::<SlimFailed>().is_some() => {
            store.note(Some(account.id), Level::Info, format!("{}: whole emails this time ({e:#})", folder.path));
            *session = reconnect()?;
            sync_folder(store, session, account, folder, false)
        }
        r => r,
    }
}

/// Download the new emails (`new`, newest first) and save them. With
/// `slim`, the big ones come without their attachments.
fn download_new<T: std::io::Read + std::io::Write>(store: &Store, session: &mut imap::Session<T>, account: &Account, folder: &Folder, new: &[u32], slim: bool) -> Result<usize> {
    let planned = if slim && !new.is_empty() { crate::slim_fetch::plan(session, new).map_err(|e| e.context(SlimFailed))? } else { Default::default() };
    let save = |body: &[u8], uid: u32, unread: bool, starred: bool, part: Option<&crate::slim_fetch::Part>| -> Result<bool> {
        let Some(mut m) = parse::parse_message(body, account.id, folder.id, uid) else { return Ok(false) };
        // NightPost's snooze list (Gmail also shows it in All Mail and Trash).
        if crate::snooze_sync::is_state_sender(&m.from.email) {
            return Ok(false);
        }
        if let Some(p) = part {
            crate::slim_fetch::fill_in_sizes(&mut m, p);
        }
        m.unread = unread && !matches!(folder.role, FolderRole::Sent | FolderRole::Drafts);
        m.starred = starred;
        m.thread_key = store.resolve_thread_key(account.id, &m.message_id, &m.in_reply_to, &m.references)?;
        store.insert_message(&m)?;
        Ok(true)
    };
    let mut inserted = 0;
    for chunk in new.chunks(FETCH_CHUNK) {
        let (thin, whole): (Vec<u32>, Vec<u32>) = chunk.iter().partition(|u| planned.contains_key(u));
        for uid in thin {
            let Some(part) = planned.get(&uid) else { continue };
            let (body, unread, starred) = crate::slim_fetch::fetch(session, uid, part).map_err(|e| e.context(SlimFailed))?;
            inserted += usize::from(save(&body, uid, unread, starred, Some(part))?);
        }
        if whole.is_empty() {
            continue;
        }
        let fetches = session.uid_fetch(uid_set(&whole), "(UID FLAGS BODY.PEEK[])")?;
        for fetch in fetches.iter() {
            let (Some(uid), Some(body)) = (fetch.uid, fetch.body()) else { continue };
            let (unread, starred) = flags(fetch.flags());
            inserted += usize::from(save(body, uid, unread, starred, None)?);
        }
    }
    Ok(inserted)
}

/// Sort the Inbox into categories. Gmail's own (its Promotions and Social
/// tabs) win on Gmail; elsewhere mail downloaded before categories existed
/// is sorted from its headers, once.
fn sort_inbox<T: std::io::Read + std::io::Write>(store: &Store, session: &mut imap::Session<T>, account: &Account, folder: &Folder) -> Result<()> {
    use crate::category::{PRIMARY, PROMOTIONS, SOCIAL};
    if account.is_gmail() {
        let promos: HashSet<u32> = session.uid_search("X-GM-RAW \"category:promotions\"")?;
        let social: HashSet<u32> = session.uid_search("X-GM-RAW \"category:social\"")?;
        for (uid, now) in store.folder_categories(folder.id)? {
            let want = if social.contains(&uid) { SOCIAL } else if promos.contains(&uid) { PROMOTIONS } else { PRIMARY };
            if now != Some(want) {
                store.set_category_by_uid(folder.id, uid, want)?;
            }
        }
        return Ok(());
    }
    let unsorted = store.unsorted_uids(folder.id)?;
    for chunk in unsorted.chunks(200) {
        for f in session.uid_fetch(uid_set(chunk), "(UID BODY.PEEK[HEADER])")?.iter() {
            if let (Some(uid), Some(h)) = (f.uid, f.header()) {
                store.set_category_by_uid(folder.id, uid, crate::category::classify_raw(h))?;
            }
        }
    }
    Ok(())
}

fn flags(f: &[imap::types::Flag]) -> (bool, bool) {
    let seen = f.iter().any(|x| matches!(x, imap::types::Flag::Seen));
    let flagged = f.iter().any(|x| matches!(x, imap::types::Flag::Flagged));
    (!seen, flagged)
}

/// Compact `1,2,3,7` → `1:3,7`.
pub fn uid_set(uids: &[u32]) -> String {
    let mut v = uids.to_vec();
    v.sort_unstable();
    v.dedup();
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let start = v[i];
        let mut end = start;
        while i + 1 < v.len() && v[i + 1] == end + 1 {
            i += 1;
            end = v[i];
        }
        out.push(if start == end { start.to_string() } else { format!("{start}:{end}") });
        i += 1;
    }
    out.join(",")
}

/// Create a folder (a label on Gmail) and return its id.
pub fn create_folder(store: &Store, account: &Account, name: &str) -> Result<FolderId> {
    create_folder_in(store, account, None, name)
}

/// The server's folder separator: `/` on Gmail and iCloud, `.` on some others.
fn hierarchy_delimiter(s: &mut Session) -> String {
    s.list(Some(""), Some(""))
        .ok()
        .and_then(|names| names.iter().next().and_then(|n| n.delimiter().map(str::to_string)))
        .unwrap_or_else(|| "/".to_string())
}

/// Create a folder, inside `parent` when given, and return its id. An
/// existing folder of that name is returned as it is.
pub fn create_folder_in(store: &Store, account: &Account, parent: Option<&Folder>, name: &str) -> Result<FolderId> {
    let name = name.trim();
    if name.is_empty() {
        return Err(anyhow!("folder name is empty"));
    }
    // A top-level folder that's already here needs no server: look before
    // signing in. Gmail's Inbox sync asks for each tab's label every time
    // (`snooze_sync::label_tabs`), and a sign-in each cost about a second.
    if parent.is_none() {
        if let Some(f) = store.folders(account.id)?.into_iter().find(|f| f.path.eq_ignore_ascii_case(name)) {
            return Ok(f.id);
        }
    }
    let mut session = if account.demo { None } else { Some(connect(account)?) };
    let path = match parent {
        Some(p) => {
            let delim = session.as_mut().map(hierarchy_delimiter).unwrap_or_else(|| "/".into());
            if name.contains(delim.as_str()) {
                return Err(anyhow!("a folder name can't contain “{delim}”"));
            }
            format!("{}{delim}{name}", p.path)
        }
        None => name.to_string(),
    };
    if let Some(f) = store.folders(account.id)?.into_iter().find(|f| f.path.eq_ignore_ascii_case(&path)) {
        return Ok(f.id);
    }
    if let Some(mut s) = session {
        s.create(&path).with_context(|| format!("the server wouldn't create “{path}”"))?;
        let _ = s.subscribe(&path);
        let _ = s.logout();
    }
    store.upsert_folder(account.id, &path, FolderRole::Other)
}

/// Why a folder can't be deleted, if it can't: only your own folders can
/// go, and not while they have folders inside them.
pub fn cant_delete_folder(store: &Store, folder: &Folder) -> Result<Option<String>> {
    if folder.role != FolderRole::Other || crate::snooze_sync::is_internal_folder(&folder.path) {
        return Ok(Some(format!("{} is one of the account's own folders", folder.name)));
    }
    let inside = store.folders(folder.account_id)?.into_iter().any(|f| crate::models::folder_parent(&f.path).as_deref() == Some(folder.path.as_str()));
    Ok(inside.then(|| format!("“{}” has folders inside it. Delete those first.", folder.name)))
}

/// Delete a folder (a label on Gmail). Its mail isn't lost: Gmail keeps it
/// in All Mail, and on other servers it's moved to Trash first (deleting an
/// IMAP folder deletes the mail in it).
pub fn delete_folder(store: &Store, account: &Account, folder: &Folder) -> Result<()> {
    if let Some(why) = cant_delete_folder(store, folder)? {
        return Err(anyhow!(why));
    }
    if !account.demo {
        let mut s = connect(account)?;
        let mut trash = None;
        if !account.is_gmail() {
            let mbox = s.select(&folder.path)?;
            if mbox.exists > 0 {
                let t = folder_for_role(store, account, FolderRole::Trash).context("there's nowhere to put its mail")?;
                let uids: Vec<u32> = s.uid_search("ALL")?.into_iter().collect();
                if !uids.is_empty() {
                    let set = uid_set(&uids);
                    if s.capabilities()?.has_str("MOVE") {
                        s.uid_mv(&set, &t.path)?;
                    } else {
                        uid_copy(&mut s, &set, &t.path)?;
                        s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)")?;
                        s.expunge()?;
                    }
                }
                trash = Some(t);
            }
            // Some servers won't delete the folder that's open.
            s.close()?;
        }
        s.delete(&folder.path).with_context(|| format!("the server wouldn't delete “{}”", folder.path))?;
        let _ = s.unsubscribe(&folder.path);
        if let Some(t) = trash {
            let _ = sync_folder(store, &mut s, account, &t, false);
        }
        let _ = s.logout();
    } else if let Some(t) = store.folder_by_role(account.id, FolderRole::Trash)? {
        for k in store.thread_keys_in_folder(folder.id)? {
            store.move_thread_local_from(account.id, &k, &[folder.id], t.id)?;
        }
    }
    store.delete_folder(folder.id)
}

/// A message copied off a server: its raw bytes, flags and arrival date.
type Downloaded = (Vec<u8>, Vec<imap::types::Flag<'static>>, Option<chrono::DateTime<chrono::FixedOffset>>);

/// Move a conversation into a folder of another account. Each message is
/// copied across (keeping its date, and whether it's read or starred), then
/// the originals go to the first account's Trash, so if anything fails part
/// way nothing is lost. Returns how many messages were copied.
pub fn move_thread_across(store: &Store, from: &Account, thread_key: &str, viewed: Option<FolderId>, to: &Account, target: &Folder) -> Result<usize> {
    if target.account_id != to.id {
        return Err(anyhow!("that folder belongs to another account"));
    }
    let trash = folder_for_role(store, from, FolderRole::Trash).with_context(|| format!("can't take the originals out of {}", from.email))?;
    let sources = move_sources(from, copies_by_folder(store, from, thread_key)?, viewed, trash.id);
    // Already in Trash: copy it out of there, and leave the originals.
    let sources = if sources.is_empty() { move_sources(from, copies_by_folder(store, from, thread_key)?, viewed, 0) } else { sources };
    if sources.is_empty() {
        return Err(anyhow!("the conversation isn't in a folder it can be moved from"));
    }
    // Each message once, though Gmail lists it under several labels.
    let mut seen = HashSet::new();
    let wanted: Vec<FolderId> = sources.iter().map(|((id, _, _), _)| *id).collect();
    let picked: Vec<Message> = store
        .thread_copies(from.id, thread_key)?
        .into_iter()
        .filter(|m| wanted.contains(&m.folder_id))
        .filter(|m| m.message_id.is_empty() || seen.insert(m.message_id.clone()))
        .collect();
    if from.demo || to.demo {
        let mut uid = store.known_uids(target.id)?.into_iter().max().unwrap_or(0);
        for m in &picked {
            uid += 1;
            let mut c = m.clone();
            c.account_id = to.id;
            c.folder_id = target.id;
            c.uid = uid;
            c.thread_key = store.resolve_thread_key(to.id, &c.message_id, &c.in_reply_to, &c.references)?;
            store.insert_message(&c)?;
        }
        if !wanted.contains(&trash.id) {
            store.move_thread_local_from(from.id, thread_key, &wanted, trash.id)?;
        }
        return Ok(picked.len());
    }
    // Download them all before writing anything.
    let mut raws: Vec<Downloaded> = Vec::new();
    let mut s = connect(from)?;
    let mut by_folder: BTreeMap<FolderId, Vec<&Message>> = BTreeMap::new();
    for m in &picked {
        by_folder.entry(m.folder_id).or_default().push(m);
    }
    for (fid, msgs) in by_folder {
        let folder = store.folder(fid)?.ok_or_else(|| anyhow!("a folder the conversation is in no longer exists"))?;
        s.select(&folder.path)?;
        for m in msgs {
            let fetches = s.uid_fetch(m.uid.to_string(), "(BODY.PEEK[] INTERNALDATE)")?;
            let Some(f) = fetches.iter().find(|f| f.body().is_some()) else {
                return Err(anyhow!("a message is no longer on the server. Sync, then try again"));
            };
            let mut flags = Vec::new();
            if !m.unread {
                flags.push(imap::types::Flag::Seen);
            }
            if m.starred {
                flags.push(imap::types::Flag::Flagged);
            }
            raws.push((f.body().unwrap_or_default().to_vec(), flags, f.internal_date()));
        }
    }
    let mut t = connect(to)?;
    for (raw, flags, date) in &raws {
        t.append_with_flags_and_date(&target.path, raw, flags, *date)
            .with_context(|| format!("couldn't copy the mail into {} on {}", target.name, to.email))?;
    }
    let _ = sync_folder(store, &mut t, to, target, false);
    let _ = t.logout();
    let _ = s.logout();
    if !wanted.contains(&trash.id) {
        move_thread_to(store, from, thread_key, &trash, viewed)?;
    }
    Ok(raws.len())
}

/// Send a message and file a copy in Sent when the server won't.
pub fn send(store: &Store, account: &Account, out: &OutgoingMessage) -> Result<String> {
    if account.demo {
        return demo_send(store, account, out);
    }
    // A password, or for Google sign-in a fresh access token.
    let secret = match account.auth {
        Auth::Password => credentials::get_password(&account.email)?,
        Auth::Google => crate::oauth::access_token(account)?,
    };
    let (id, raw) = smtp::send(account, &secret, out)?;
    if let Some(sent) = store.folder_by_role(account.id, FolderRole::Sent)? {
        match connect(account) {
            Ok(mut s) => {
                file_in_sent(store, &mut s, account, &sent, &id, &raw);
                let _ = s.logout();
            }
            Err(e) => log::warn!("could not reach Sent after sending: {e}"),
        }
    }
    Ok(id)
}

/// After sending, put a copy in Sent if the server won't, then fetch Sent so
/// the reply shows in its conversation straight away. Gmail files its own
/// copy, and push only watches the Inbox, so without this a reply waited
/// for the next full check (every few minutes) to appear. Gmail may file
/// the copy a moment after SMTP accepts the message, so look once more if
/// it isn't there yet. Failures are only logged: the mail has gone, and the
/// next sync brings Sent up to date anyway.
fn file_in_sent(store: &Store, s: &mut Session, account: &Account, sent: &Folder, id: &str, raw: &[u8]) {
    let server_files = smtp::server_saves_sent_copy(account);
    if !server_files {
        if let Err(e) = s.append_with_flags(&sent.path, raw, &[imap::types::Flag::Seen]) {
            log::warn!("could not save to Sent: {e}");
        }
    }
    let _ = sync_folder(store, s, account, sent, false);
    let filed = || store.copy_in_role(account.id, id, FolderRole::Sent).ok().flatten().is_some();
    if server_files && !filed() {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let _ = sync_folder(store, s, account, sent, false);
    }
}

/// Save a draft in the account's Drafts folder on the server, where other
/// mail apps (and NightPost on other Macs) see it. `replace` is the draft this
/// one supersedes: it's deleted once the new one is safely saved. Returns
/// the new draft's Message-ID.
pub fn save_draft(store: &Store, account: &Account, out: &OutgoingMessage, replace: Option<&Message>) -> Result<String> {
    let (id, raw) = smtp::build_draft(account, out)?;
    let drafts = folder_for_role(store, account, FolderRole::Drafts).context("this account has no Drafts folder")?;
    if account.demo {
        let uid = store.known_uids(drafts.id)?.into_iter().max().unwrap_or(0) + 1;
        if let Some(mut m) = parse::parse_message(&raw, account.id, drafts.id, uid) {
            m.unread = false;
            m.thread_key = store.resolve_thread_key(account.id, &m.message_id, &m.in_reply_to, &m.references)?;
            store.insert_message(&m)?;
        }
    } else {
        let mut s = connect(account)?;
        s.append_with_flags(&drafts.path, &raw, &[imap::types::Flag::Draft, imap::types::Flag::Seen])
            .context("couldn't save the draft on the server")?;
        let _ = sync_folder(store, &mut s, account, &drafts, false);
        let _ = s.logout();
    }
    if let Some(old) = replace {
        if let Err(e) = delete_draft(store, account, old) {
            log::warn!("couldn't remove the old draft: {e:#}");
        }
    }
    Ok(id)
}

/// Delete a draft from the server (after it's sent or replaced).
pub fn delete_draft(store: &Store, account: &Account, draft: &Message) -> Result<()> {
    let copy = store.copy_in_role(account.id, &draft.message_id, FolderRole::Drafts)?;
    if !account.demo {
        if let Some(m) = &copy {
            let folder = store.folder(m.folder_id)?.ok_or_else(|| anyhow!("the Drafts folder no longer exists"))?;
            let mut s = connect(account)?;
            s.select(&folder.path)?;
            s.uid_store(m.uid.to_string(), "+FLAGS.SILENT (\\Deleted)")?;
            s.expunge()?;
            let _ = s.logout();
        }
    }
    // Gmail also lists drafts in All Mail: forget every copy.
    store.delete_message_everywhere(account.id, &draft.message_id)
}

/// What a draft needs, beyond what sync stores, to reopen it for editing.
#[derive(Debug, Default)]
pub struct DraftParts {
    pub bcc: Vec<Contact>,
    /// Its attachments, saved as files (inline pictures are left out).
    pub attachments: Vec<std::path::PathBuf>,
}

/// Fetch a draft's Bcc and attachments, to finish it in the composer.
pub fn open_draft(store: &Store, account: &Account, m: &Message) -> Result<DraftParts> {
    if account.demo {
        let attachments = (0..m.attachments.len()).map(|i| attachment_file(store, account, m, i)).collect::<Result<_>>()?;
        return Ok(DraftParts { bcc: vec![], attachments });
    }
    let raw = fetch_raw(store, account, m)?;
    draft_parts(&raw, &attachment_cache_dir().join("drafts").join(safe_filename(&m.message_id)))
}

/// The Bcc and attachments of a raw draft; attachments are written to `dir`.
pub fn draft_parts(raw: &[u8], dir: &std::path::Path) -> Result<DraftParts> {
    use mail_parser::MimeHeaders;
    let msg = mail_parser::MessageParser::default().parse(raw).ok_or_else(|| anyhow!("couldn't read the draft"))?;
    let mut out = DraftParts { bcc: parse::contacts(msg.bcc()), attachments: vec![] };
    for part in msg.attachments() {
        // Pictures shown inside the HTML (a signature's logo, say) aren't
        // attachments the composer could show.
        if part.content_id().is_some() && part.content_disposition().is_none_or(|d| d.is_inline()) {
            continue;
        }
        std::fs::create_dir_all(dir)?;
        let mut path = dir.join(safe_filename(part.attachment_name().unwrap_or("attachment")));
        let mut n = 1;
        while out.attachments.contains(&path) {
            n += 1;
            let name = safe_filename(part.attachment_name().unwrap_or("attachment"));
            let (stem, ext) = name.rsplit_once('.').map(|(s, e)| (s.to_string(), format!(".{e}"))).unwrap_or((name.clone(), String::new()));
            path = dir.join(format!("{stem} {n}{ext}"));
        }
        std::fs::write(&path, part.contents())?;
        out.attachments.push(path);
    }
    Ok(out)
}

/// The full raw message, fetched again from the server.
pub fn fetch_raw(store: &Store, account: &Account, m: &Message) -> Result<Vec<u8>> {
    let folder = store.folder(m.folder_id)?.ok_or_else(|| anyhow!("the message's folder no longer exists"))?;
    let mut s = connect(account)?;
    s.select(&folder.path)?;
    let fetches = s.uid_fetch(m.uid.to_string(), "BODY.PEEK[]")?;
    let raw = fetches
        .iter()
        .find_map(|f| f.body().map(<[u8]>::to_vec))
        .ok_or_else(|| anyhow!("the message is no longer on the server — try syncing"))?;
    let _ = s.logout();
    Ok(raw)
}

fn demo_send(store: &Store, account: &Account, out: &OutgoingMessage) -> Result<String> {
    let (id, raw) = smtp::build(account, out)?;
    let sent = store
        .folder_by_role(account.id, FolderRole::Sent)?
        .ok_or_else(|| anyhow!("no Sent folder"))?;
    let uid = store.known_uids(sent.id)?.into_iter().max().unwrap_or(0) + 1;
    if let Some(mut m) = parse::parse_message(&raw, account.id, sent.id, uid) {
        m.unread = false;
        m.thread_key = store.resolve_thread_key(account.id, &m.message_id, &m.in_reply_to, &m.references)?;
        store.insert_message(&m)?;
    }
    Ok(id)
}

/// Where downloaded attachments are kept, e.g.
/// `~/Library/Caches/co.timson.NightPost/attachments`. It's a cache: the
/// server keeps the real copy, and macOS may clear this folder.
/// `NIGHTPOST_CACHE`, then [`crate::use_folders`], override it.
pub fn attachment_cache_dir() -> std::path::PathBuf {
    if let Ok(p) = std::env::var("NIGHTPOST_CACHE") {
        return std::path::PathBuf::from(p).join("attachments");
    }
    if let Some(cache) = crate::chosen_cache_dir() {
        return cache.join("attachments");
    }
    directories::ProjectDirs::from("co", "timson", "NightPost")
        .map(|d| d.cache_dir().join("attachments"))
        .unwrap_or_else(|| std::env::temp_dir().join("nightpost-attachments"))
}

/// A file name that's safe on every OS (no path separators or reserved
/// characters), keeping the extension.
pub fn safe_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    if cleaned.is_empty() { "attachment".into() } else { cleaned }
}

/// The cached copy of attachment `index` of `m`: downloaded from the server
/// the first time, then reused.
pub fn attachment_file(store: &Store, account: &Account, m: &Message, index: usize) -> Result<std::path::PathBuf> {
    attachment_file_in(&attachment_cache_dir(), store, account, m, index)
}

pub fn attachment_file_in(cache: &std::path::Path, store: &Store, account: &Account, m: &Message, index: usize) -> Result<std::path::PathBuf> {
    use std::hash::{Hash, Hasher};
    let meta = m.attachments.get(index).ok_or_else(|| anyhow!("that attachment no longer exists"))?;
    // Keyed by Message-ID, so it survives the message moving folders.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&m.message_id, m.account_id).hash(&mut h);
    let dir = cache.join(format!("{:016x}-{index}", h.finish()));
    let path = dir.join(safe_filename(&meta.filename));
    if path.is_file() {
        // Copies cached before quarantining began get the mark too.
        crate::file_safety::quarantine(&path);
        return Ok(path);
    }
    let data = if account.demo { demo_attachment(&meta.filename) } else { download_attachment(store, account, m, index)? };
    std::fs::create_dir_all(&dir)?;
    // Write then rename, so a half-finished download is never opened.
    let tmp = dir.join(format!(".{}.part", std::process::id()));
    std::fs::write(&tmp, &data)?;
    std::fs::rename(&tmp, &path)?;
    crate::file_safety::quarantine(&path);
    Ok(path)
}

/// Fetch the message again and pull out one attachment.
fn download_attachment(store: &Store, account: &Account, m: &Message, index: usize) -> Result<Vec<u8>> {
    let raw = fetch_raw(store, account, m)?;
    attachment_from_raw(&raw, index, &m.attachments[index].filename)
}

/// Attachment `index` of a raw message (matched by name if the order differs).
pub fn attachment_from_raw(raw: &[u8], index: usize, filename: &str) -> Result<Vec<u8>> {
    let msg = mail_parser::MessageParser::default().parse(raw).ok_or_else(|| anyhow!("couldn't read the message"))?;
    let name = |a: &mail_parser::MessagePart| mail_parser::MimeHeaders::attachment_name(a).unwrap_or("attachment").to_string();
    let parts: Vec<_> = msg.attachments().collect();
    let part = parts
        .get(index)
        .filter(|a| name(a) == filename)
        .or_else(|| parts.iter().find(|a| name(a) == filename))
        .ok_or_else(|| anyhow!("couldn't find {filename} in the message"))?;
    Ok(part.contents().to_vec())
}

/// Demo accounts have no server: make a stand-in file to open.
fn demo_attachment(filename: &str) -> Vec<u8> {
    if filename.to_ascii_lowercase().ends_with(".pdf") {
        // A minimal one-page PDF that says what it is.
        let text = "(NightPost demo attachment) Tj";
        let content = format!("BT /F1 24 Tf 72 720 Td {text} ET");
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = vec![];
        for (i, o) in objs.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
        }
        let xref = pdf.len();
        pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1));
        for off in offsets {
            pdf.push_str(&format!("{off:010} 00000 n \n"));
        }
        pdf.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1));
        return pdf.into_bytes();
    }
    format!("This is a stand-in for {filename}, attached to a demo message in NightPost.\n").into_bytes()
}

mod actions;
pub mod gmail_labels;
mod backfill;
mod server_search;
pub use backfill::{since_criteria, Backfill, BACKFILL_BATCH, BACKFILL_DAYS};
pub use server_search::{ServerFound, ServerSearch, SERVER_HITS};
pub(crate) use actions::imap_quote;
use actions::{copies_by_folder, move_sources, uid_copy};
pub use actions::{folder_for_role, move_plan, move_thread, move_thread_to, restore_thread, set_label, set_thread_starred, set_thread_unread, undo_move, user_message, ServerBusy};
#[cfg(test)]
use actions::{gmail_label, retry_server_fault, server_fault, settle, Retried};

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod tests_support;
