# How NightPost fits together

A map for anyone opening the code cold. The house rules are in [AGENTS.md](../AGENTS.md); what each feature does for users is in the [README](../README.md).

## The two crates

| Crate | What it is | Depends on egui? |
|---|---|---|
| `crates/nightpost-core` | Everything that isn't the window: models, the SQLite store, the IMAP engine and push, SMTP, Google sign-in, snooze and its server sync, inbox categories, themes, and the MCP server. | No, and it must stay that way |
| `crates/nightpost-ffi` | The core for the iPhone app: a `Mail` object that UniFFI turns into Swift (`scripts/ios-rust.sh`). Plain records only: ids, strings, Unix-second dates. See [ios.md](ios.md). | No |
| `crates/nightpost` | The app: the egui window and its parts, the background threads, the web views (HTML email and the composer), Contacts, sender pictures, logging. One binary, `nightpost`, which is also the MCP server and a small CLI. | Yes |

```
nightpost (binary)
├── main.rs            start-up: the window, or `nightpost mcp`, or `nightpost themes`
├── app/               the window (state in mod.rs; one file per part, see below)
├── worker.rs          background threads: sync, push, actions, sender pictures
├── searcher.rs        the search threads: the list's searches, newest only, and the servers' searches
├── backfill.rs        the backfill's pace: steps between server searches, a pause between, a pass every 6 hours
├── inbox_lane.rs      syncs an Inbox the moment push says it changed, apart from the full sync
├── composer.rs        compose / reply / forward windows
├── web_host.rs        native windows holding a web page (the formatted composer)
├── mail_view.rs       HTML email in the reading pane (WebKit / WebKitGTK)
├── print.rs           Printing: a page of its own, then the system's dialog
├── mac_web.rs         macOS: WKWebView set up for those two (messages, links, background)
├── prefs.rs, onboarding.rs, avatars.rs, contacts.rs, attachments.rs, …
└── uses nightpost-core
        ├── store/         SQLite: accounts, folders, mail, snoozes, pins, tabs (a file each);
        │                  store/search.rs is the full-text search index (FTS5), and
        │                  store/search/filter.rs turns a parsed search into SQL for it
        ├── search/        the search syntax (Gmail's): a parser to a query tree, shared by the app,
        │                  MCP and the iPhone, and the tree as Gmail X-GM-RAW or IMAP SEARCH
        ├── engine.rs      IMAP sync, folders, drafts, sending and attachments
        ├── engine/actions.rs  read, star, move, undo and labels, each retried once if the server refuses with a passing fault
        ├── engine/server_search.rs  a search sent to the server, for mail that isn't here; what it finds is downloaded
        ├── engine/backfill.rs  the last year's mail brought down in small batches (SINCE a year ago), through server search's path
        ├── engine/gmail_labels.rs  which Gmail labels a sync asks about: those holding a message that changed, and all every half hour
        ├── sync_plan.rs   which folders sync first, and what each needs: nothing, changed flags only, or a full check (STATUS, CONDSTORE)
        ├── slim_fetch.rs  big emails downloaded without their attachments (BODYSTRUCTURE)
        ├── idle.rs        push mail (IMAP IDLE)
        ├── snooze_sync.rs the state kept on each server (snoozes, pins, tabs)
        ├── smtp.rs, oauth.rs, credentials.rs, parse.rs, category.rs
        ├── mail_html.rs   reading and writing HTML: the email page's policy, quotes, drafts made safe to edit
        ├── quotes.rs      the earlier messages quoted under a reply, found so the desktop (WebKit and Blitz) and the iPhone can fold them behind •••
        ├── inline_images.rs  pictures sent inside an email (`cid:`), as `data:` URLs for the reading pane
        ├── sender_logo.rs company logos for senders (BIMI, then the website's icon), cached on disk; used by the desktop's `avatars.rs` and the iPhone
        ├── email_dark.rs  the rules for recolouring an email to match a dark theme (Blitz), and the same rules as JavaScript for WebKit on the desktop and the iPhone
        ├── mcp.rs         the MCP server
        ├── flatpak.rs     running as a Flatpak: the MCP command, and the one-time copy of an installed copy's data
        └── theme.rs       Mailspring-compatible themes

nightpost-ffi (library for the iPhone app, UniFFI → Swift)
└── uses nightpost-core: the same store, engine and sync state
```

## Processes

On a computer, two kinds of process use the same database, `~/Library/Application Support/co.timson.NightPost/nightpost.db` on a Mac (`~/.local/share/…` on Linux, `~/.var/app/co.timson.NightPost/data/…` in the Flatpak, or `NIGHTPOST_DB`):

- **The app** (`nightpost`): the window and its threads.
- **The iPhone app** (`ios/`, SwiftUI) has its own database in its sandbox, set with `nightpost_core::use_folders`. It agrees with the computers through the mail server, like any other copy.
- **The MCP server** (`nightpost mcp`): started by an assistant (Claude, Dobby) over stdio. It reads mail from the database, and makes changes both there and on the server, with the same `engine` functions the app uses. It cannot send mail: `save_draft` puts a message in Drafts.

The database runs in WAL mode with a 10-second busy timeout, so both can read and write at once. Each thread opens its own `Store` connection. Anything both need to see, such as sync health and the activity log, lives in the database, not in memory.

## Threads in the app

The UI thread draws each frame and never waits on the network.

| Thread | Does | Started in |
|---|---|---|
| UI (main) | egui: draws, handles input, changes the local store at once | `main.rs`, `app/` |
| `sync` | One sync at a time, every 5 minutes or on request. Requests that queue up meanwhile are merged (`SyncPlan`). The accounts run side by side, a scoped thread each with its own connection and database handle (`engine::sync_accounts`). Within an account, folders go in order of importance; unchanged ones are skipped, and ones where only flags changed fetch just those (`CHANGEDSINCE`, `sync_plan.rs`); on Gmail, plain labels come last, and only those holding a message that changed in All Mail, Trash or Spam are asked about, with every label every half hour (`engine/gmail_labels.rs`); big emails come without attachments (`slim_fetch.rs`). After mail, each account's server state (snoozes, pins, tabs) is merged. | `worker::Worker::spawn` |
| push | One IMAP IDLE connection per account on its Inbox, run by a supervisor that replaces stalled ones, re-issued every 8 minutes and restarted after sleep. Every IMAP connection sends TCP keepalives after 60 quiet seconds (`engine::open_tcp`), so a silent IDLE isn't dropped on the way. A change from the server goes to the `inbox` thread. | `worker::push` |
| `inbox` | Syncs just the Inbox of each account push says changed, at once, apart from `sync`, so new mail never waits behind a full sync (Gmail's can take minutes). Pushes that queue up meanwhile become one sync per account; accounts run side by side, each with its own connection and database handle. It may sync an Inbox at the same moment as `sync` does; the store keeps one row per folder and UID, so that's safe. | `inbox_lane::spawn` |
| `actions` | Takes each `Cmd` from the UI and runs it on its own short-lived thread. Commands on the same conversation take turns in the order sent (`Turns`), so an undo never overtakes its action. At most three run against one account's server at once (`Lanes`), so a burst doesn't hit Gmail's connection limit. | `worker::Worker::spawn` |
| `search` | Runs the list's searches, with its own database handle, so typing never waits on the database. Not the sync thread, which can be busy with a server for seconds. The UI sends a search 100 ms after typing pauses (`app/search.rs`); searches that queue up are skipped for the newest, and the UI shows an answer only if it's for the newest search it sent. Unsearched lists are still read on the UI thread: they're quick. | `searcher::Searcher::spawn` |
| `server-search` | Asks each account's server about a search, once typing has paused for 900 ms (`app/search.rs`), and downloads the newest matches that aren't here (at most 50 an account, slim). Keeps one connection per account open between searches, apart from sync's. Answers are matched to the search's words, not its number, so a local search run again by a sync doesn't lose them. The UI then searches locally again, and lists the conversations it added under "From the server". Demo accounts search a pretend server (`demo::search_server`). Between searches it also runs the backfill (`backfill.rs`): from 2 minutes after launch, one account at a time, 20 emails a step with 3 s between, until the last year is here, then again every 6 hours. Desktop only. On the iPhone, `Mail::search_server` (`nightpost-ffi/src/search.rs`) does the same from a Swift background task. | `searcher::Searcher::spawn` |
| `search-index` | Once, at launch: adds mail saved before the search index existed to it, 500 messages per transaction, then ends. Later launches find nothing to do. The MCP server and the iPhone app start it too. | `store::index_in_background` |
| `avatars-N` | A few sender-picture lookups at a time (Contacts photo, BIMI logo, site icon). | `worker::Worker::spawn` |
| GTK (Linux only) | GTK 4's main loop (a `glib::MainLoop`), for WebKitGTK 6.0: the composer windows and the off-screen HTML view. Other threads post work to it. | `web_host` |
| `blitz-fetch-0` … `-3` (Blitz engine only) | Fetch an email's web pictures, style sheets and fonts for Blitz, once remote content is allowed, so the UI thread never waits on them. Started the first time they're needed; they end when the engine is switched back to WebKit. | `app/blitz_net.rs` `Pool::new` |

Results come back to the UI as `worker::Event`s on a channel, and the UI repaints.

## How a click becomes a change on the server

Archiving a conversation, for example:

1. **UI** (`app/actions.rs`): removes the row and updates the store at once, records an `Undo`, shows the toast, and sends `Cmd::Move(account, thread, Archive)`.
2. **actions thread** (`worker.rs` `run_action`): waits its turn for that conversation and a free lane for the account, then calls `engine::move_thread`.
3. **engine** (`engine/actions.rs`): connects over IMAP and moves the messages (on Gmail, only takes the Inbox label off), then updates the store to match the server. If Gmail refuses with "System Error" (it does under load), it waits 1.5 seconds and tries once more on a fresh connection.
4. **UI**: on `Event::Changed` it reloads the list; on `Event::Error` it shows what went wrong.

⌘Z sends the reverse command (`Cmd::Restore`, `Cmd::Unsnooze` …), which takes its turn after the original.

## Where things are kept

| What | Where |
|---|---|
| Accounts, folders (and each one's status at its last full check, `folder_status`), cached mail (headers, bodies, attachment names), snoozes, pins, tabs and rules, signatures, sync health and activity | SQLite (`store/`). Tables are created with `CREATE TABLE IF NOT EXISTS`; columns added later get guarded `ALTER TABLE` migrations in `Store::open`. The `outbox` table is created but unused: Undo Send holds the message in memory, and quitting sends it first. The search index, `messages_fts` (an FTS5 table over subject, sender, To and Cc, body text and attachment names), is kept in step with `messages` by triggers in the database, so older copies writing mail keep it right too; it holds its own copy of the text, so a missing row never corrupts it and older mail can be added in the background. |
| Passwords, Google refresh tokens, the Google client secret | The system keychain (`credentials.rs`): macOS Keychain, Secret Service on Linux. Never in the database. |
| Window size, theme, list options, open folders, collapsed accounts | eframe's settings storage (keys `nightpost.*` in `app/mod.rs`) |
| Attachment files | Fetched when first opened and cached in the system cache folder (`attachments/`); the server keeps the real copy |
| Sender logos | Cached for a month in the cache folder (`logos/`) |
| Log | `~/Library/Logs/NightPost/nightpost.log` (Mac), `~/.local/state/nightpost/nightpost.log` (Linux); rotated at 2 MB |

## What's kept on the mail server

So that every computer running NightPost agrees, and the phone sees the same mail:

- **Mail and flags:** read, starred, folders and labels, as any mail app keeps them.
- **Drafts:** in the account's Drafts folder, so other apps see them.
- **"NightPost Snoozed"** (a folder, or a label on Gmail): snoozed conversations wait here.
- **"NightPost Sync"**: one small message holding `snooze_sync::State` as JSON: snoozes, pins, your inbox tabs, sender rules and conversation rules. Records name conversations by Message-ID, since thread keys differ between machines. Each record carries `updated` and `removed`: the newer change wins, and removals stay 30 days as tombstones. Writes append the new copy, then delete the old ones, so a failure leaves two copies (merged next time), never none. A copy that can't be read stops the sync and is never deleted, and a state folder that won't open is an error, not "nothing snoozed". Each snooze sync first syncs "NightPost Snoozed"; if that fails it cancels, parks and releases nothing (`Local::folder_checked`), since a stale copy of the folder once cancelled every snooze.
- Before the rename these were **"OwlPost Snoozed"** and **"OwlPost Sync"**. `snooze_sync::migrate_legacy_folders` renames them (on the server and in the local store) the first time a NightPost syncs the account, and the state reader accepts OwlPost's header and sender. If an older OwlPost recreates the old folders, they're hidden and any mail in the old Snoozed folder goes back to the Inbox (`release_legacy_snoozed`).

Older copies of NightPost ignore fields they don't know, and may rewrite the state without them. Every sync puts back what this machine knows, so the loss is temporary. New fields must be `#[serde(default)]`.

## The window

`app/mod.rs` holds `NightPostApp`'s state, start-up and the frame. Each part of the window is in its own file, as another `impl NightPostApp` block:

| File | Part |
|---|---|
| `app/sidebar.rs` | All Accounts, then each account's folders as a tree |
| `app/list.rs` | The message list: header, tabs, rows, hover actions, right-click menu |
| `app/swipe.rs` | Swiping a row sideways: its buttons, the motion, and running the action |
| `app/reader.rs` | The open conversation (cards, or the HTML web view), attachments |
| `app/blitz_body.rs` | When Blitz is the chosen engine (Mac or Linux): each HTML email drawn by Blitz on the CPU into egui textures in its card, with text selection and copy |
| `app/blitz_dark.rs` | Blitz: recolours an email for a dark theme, reading Stylo's computed colours and writing new ones into each element's `style` as `!important` (the rules are `email_dark.rs`, the same as the WebKit view's script) |
| `app/blitz_net.rs` | Where Blitz gets an email's pictures: `data:` at once, web content (when allowed) from four `blitz-fetch-N` threads through `email_view::fetch`, with a size check before decoding |
| `app/momentum.rs` | Linux: touchpad momentum after a flick, which Wayland leaves to the app (the Mac's system adds its own), fed through `raw_input_hook` |
| `app/toolbar.rs` | The toolbar and its pop-ups (Move, Label, More, Snooze calendar) |
| `app/sheets.rs` | Dialogs and other windows: shortcuts, Sync activity, folders, new tab, Show original, composers, preferences |
| `app/actions.rs` | What each command does, multi-select, undo, Undo Send |
| `app/commands.rs` | The list of commands: each one's keys and name, whether it can act now, and running it. The `?` sheet and Preferences → Shortcuts are drawn from it, and `MENUS` arranges the same commands into menus |
| `app/mac_menu.rs` | The Mac's menu bar, built from `MENUS`. Choices wait in a queue for the next frame; each frame leaves the names, ticks and greying AppKit asks for. Cut, Copy and Paste go to whatever has the keyboard, which WebKit's windows need |
| `app/menubar.rs` | Linux's ☰ button: the same `MENUS`, drawn by egui. A choice runs once the menu has closed, so it can open a pop-up |
| `app/input.rs` | Turns key presses into commands, and handles worker events |
| `app/ui_tests.rs` | Offscreen UI tests with the demo accounts |

Colours come from the theme (`style::Colors`, built from a Mailspring-style palette in `nightpost-core/src/theme.rs`); nothing is hard-coded.

### Web views

- **Printing** (`print.rs`): a separate page, loaded in a web view that's never seen. Each email goes in a shadow root, not a frame, since WebKit can't split a frame across pages. The Content Security Policy is the reading pane's. The dialog is a sheet on the Mac; on Linux it's GTK's own window, run on the GTK thread.
- **HTML email** (`mail_view.rs`): one page per conversation, each email body in a sandboxed `<iframe>` under a strict Content Security Policy. The page's own small script sizes frames, recolours emails for dark themes, forwards shortcut keys and draws the attachment menu. Clicks come back as `nightpost://` links.
  - On the Mac it's a native WebKit view laid over the reading pane.
  - On Linux an egui window can't hold a web view on Wayland, so WebKitGTK 6.0 draws the page in a GTK 4 window that's never shown. The app shows it as a picture and maps clicks to a list of targets (links, folds, attachments).
  - Pictures sent inside an email (`cid:`) aren't in the synced copy. When an open email refers to some, the reader sends `Cmd::InlinePictures`; the worker fetches the whole email again and returns them as `data:` URLs (`inline_images.rs`), which the page puts in place, and the page is drawn again. Blitz gets the same pictures, put in before it lays the email out. They're kept only while the conversation is open.
- **Composer** (`composer.rs` + `web_host.rs`): a formatted editor in its own native window (WebKit or WebKitGTK), talking to the app through `postMessage`. Where no web view is available, an egui composer is used.

## Testing

- `cargo test --workspace`: unit tests in both crates, plus offscreen UI tests (`app/ui_tests.rs`, egui_kittest) that render the app with the demo accounts and click through it. `NIGHTPOST_SHOTS=<dir>` saves their screenshots.
- Demo accounts (`nightpost_core::demo`, `--demo`) never touch the network; every engine function has a demo path. Real accounts are tested by hand. `--demo` seeds the demo accounts into whichever database is open (`demo::seed`), so a run by hand uses `--db` or `NIGHTPOST_DB` with a throwaway path to keep them out of the real one. Tests open their own stores.
- `scripts/audit.sh`: the code audit's numbers (see [code-audit.md](code-audit.md)).
