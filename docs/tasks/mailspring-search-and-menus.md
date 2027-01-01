# What Mailspring teaches us: search, and a proper menu bar

A plan, written 2026-12-19. Tim's decisions are at the end (2026-12-30). M1 to M5, S1 and S2 are built (M3 run on
Fedora KDE, not yet on Omarchy);
the rest isn't yet.

Read alongside `docs/tasks/search.md`, where phases 1 to 4 are already built.

## Where this comes from

Mailspring's code was read from fresh shallow clones of `Foundry376/Mailspring` (the app, in
TypeScript) and `Foundry376/Mailspring-Sync` (the sync engine, in C++). Both are GPL-3.0, so they
fit our licence. Even so, nothing below is copied: these are ideas and lessons, and we write our
own code, as house rule 12 asks. Files read:

- Search: `app/src/services/search/` (`search-query-backend-local.ts`,
  `search-query-backend-remote.ts`, `server-search.ts`, `trash-and-spam.ts`),
  `internal_packages/thread-search/` (the search bar), and in the engine `MailSync/constants.h`,
  `MailProcessor.cpp` and `SearchWorker.cpp`.
- Menus: `app/menus/darwin.js`, `linux.js`, `win32.js`.

## Part 1: Search

### How Mailspring does it

| | Mailspring | NightPost today |
|---|---|---|
| Local index | FTS5 `ThreadSearch`, **one row per conversation**, tokenizer `porter unicode61` | FTS5 `messages_fts`, one row per message, `unicode61 remove_diacritics 2`, prefix index |
| Body text indexed | First **15,000 characters** per message (was 5,000) | The whole body |
| Query language | Gmail-style: `from: to: subject: in: is: has: before: since:`, AND, OR, NOT | More of Gmail's: also `cc:`, `filename:`, `label:`, `category:`, `older_than:`, `larger:`, phrases |
| Server search | Gmail `X-GM-RAW`; others an IMAP `SEARCH` tree built from the query | The same |
| Plain word on the server (not Gmail) | `OR FROM/TO/CC/SUBJECT/BODY` | `TEXT` |
| Bodies downloaded per server search | Up to 500 | 50 a account, then "N more on the server" |
| One search per account at a time | Yes: a queue, a 2-minute deadline, cancel | Newer search replaces older; no deadline found in `engine/server_search.rs` |
| Non-ASCII words to a non-Gmail server | Refused unless the server takes non-synchronising literals | Sent as a quoted UTF-8 string (unchecked: Tim's `café` test) |
| Fastmail | Uses `FUZZY` so Cyrus reads its Xapian index | Not handled |
| `from:bob@example.com` | Index finds candidates, then an exact address check | Index only, so it also finds `alice.bob@example.com` |
| Trash and Spam | Left out unless the query asks | The same |
| Search bar | Operator suggestions, contacts, folders, date presets, subjects | Plain text box |
| Folder scope | Written into the query (`in:sent `), so it shows and can be removed | Implicit: a folder's search stays in the folder |
| Find in the open conversation | ⌘F in the thread, Find Next, Find Previous | None (⌘F is the mailbox search) |

### What's worth taking

NightPost's search is already ahead of Mailspring's in syntax, ranking and highlighting. These
are the gaps where Mailspring knows something we don't, smallest first.

**S1. Plain words on non-Gmail servers: stop using `TEXT`.** (small)
`TEXT` matches every header, including `Received:` lines and Message-IDs, so a host name or a
random string matches nearly every message that passed through that server. Send
`OR FROM w OR TO w OR CC w OR SUBJECT w BODY w` instead, which is what Apple Mail and others do.
Change `imap_term` in `nightpost-core/src/search/server.rs`; test the IMAP form it writes. Gmail
is unaffected (it uses `X-GM-RAW`).

**S2. Exact addresses in `from:` and `to:`.** (small to medium)
The FTS tokenizer splits addresses at `@` and `.`, so `from:bob@example.com` also finds
`alice.bob@example.com` and `bob@example.community`. When the value is a whole address, keep the
FTS match to narrow, then check the stored address exactly (case-insensitive) in
`store/search/filter.rs`. Names and partial values (`from:anna`, `from:example.com`) keep
matching as now. Test with the demo database.

**S3. Stemming: "colours" finds "colour", "invoices" finds "invoice".** (medium, needs Tim's OK)
Mailspring adds the `porter` stemmer. Our tokenizer has no stemmer, so the original plan's
problem 5 is only half fixed. Porter is English only, which suits Tim's mail; other languages
are indexed as now, just not stemmed. Changing the tokenizer means a new table
(`messages_fts2`) and a reindex in the background on each machine (each has its own database).
If an older build opens the same database afterwards, it recreates the old table and fills it
again, so both indexes grow until the newer build runs again and drops the old one. That's
wasteful, not harmful, but it's still a schema change, so Tim's OK first (house rule 11).

**S4. Cap the indexed body text.** (small, do with S3)
Mailspring indexes the first 15,000 characters of each message. Most of what people search for
is near the top, and long newsletters and quoted replies make the index big (the database was
566 MB after the backfill). Measure first on a scratch copy of the database: index size and a
set of searches, whole body against the first 20,000 characters. Only cap if it saves a lot.
If done, do it in the same new table as S3 so there's one reindex, not two.

**S5. Non-ASCII words to non-Gmail servers.** (small, after Tim's `café` test)
IMAP strictly needs a literal for non-ASCII text, and `imap` 2.4.1 can't send one in a search.
If Tim's iCloud test shows `café` fails, check the server's capabilities: with `LITERAL+` send a
non-synchronising literal; without it, don't ask that server, and say so under the results
("iCloud can't search for accented words"), rather than show nothing. Gmail first: it may just
work.

**S6. A deadline on server searches.** (small, check first)
Confirm what bounds a hung server search today (socket timeouts in `engine/`?). If nothing does,
give each server search a deadline (Mailspring uses 2 minutes, since it downloads up to 500
bodies; ours fetches 50, so 60 s is plenty), so a server that never answers can't leave
"Searching older mail…" on screen for ever.

**S7. A search box that helps (this is search.md phase 5).** (large)
Mailspring's bar shows how to make the operators discoverable without typing them:
- Empty box: list the operators (`from:`, `to:`, `in:`, `is:`, `has:`, `before:`, `after:`,
  `subject:`) with a word on what each takes.
- Typing an operator: suggest its values. `from:`/`to:` from contacts (top contacts when
  nothing's typed), `in:` from folders, Inbox first and Trash last, dates from presets
  (`yesterday`, `last week`, `last month`), `is:` and `has:` from their fixed lists.
- Three or more plain characters: suggest contacts and matching subjects (up to 10), Gmail-style.
- Scope as a chip: in a folder, the box starts with an `in:Sent` chip that can be removed with
  Backspace to search everything. Today the scope is invisible.
- Our own additions from search.md phase 5 still stand: Top Hits, facets, recent searches,
  saved searches synced through the NightPost Sync state.

**S8. Find in this conversation.** (medium to large: see M6, it's shared with the menus)

**Not worth taking:**
- One index row per conversation. Ours is per message, which gives better snippets and ranking.
- Downloading 500 bodies per search. Our "50, then N more on the server" is gentler on the
  servers and the disk.
- Fastmail `FUZZY`. Only matters for Fastmail accounts; revisit if Tim adds one.

## Part 2: The menu bar

### What NightPost has today

- **Mac**: the app menu that winit makes (About, Hide, Quit) and an Edit menu added in
  `web_host.rs` (`edit_menu`) so ⌘C, ⌘V and the rest work in the WebKit windows. Nothing else.
  Every other action is a key, a toolbar button or a right-click menu.
- **Linux**: no menu bar at all.
- Keys are matched one by one in `app/input.rs` (`handle_keys`), and the `?` sheet and
  `docs/manual/shortcuts.md` list them separately, so the three can drift apart.

### Mailspring's menus (macOS), for comparison

- **Mailspring**: About, Preferences, Add Account, Check for Updates, Services, Hide, Quit.
- **File**: Sync New Mail Now, New Message, Close Window, Print Current Thread.
- **Edit**: Undo, Redo, Cut, Copy, Paste, Paste and Match Style, Select All; Select All
  Read / Unread / Starred / Unstarred; Mark All as Read; Find ▸ Find in Mailbox, Find in Thread,
  Find Next, Find Previous.
- **View**: reading pane layouts; Go to Inbox / Unread / Starred / Sent / Drafts / All Mail;
  Actual Size, Zoom In, Zoom Out; Full Screen.
- **Thread**: Reply, Reply All, Forward, Forward as Attachment; Mark as Unread / Read / Spam /
  Not Spam / Important; Star; Snooze; Save as .eml; Move to Trash, Archive, Move to Folder,
  Apply Label; Expand / collapse conversation.
- **Developer**, **Window** (Minimize, Zoom, Mail/Calendar/Contacts, Bring All to Front),
  **Help**.

On Linux and Windows Mailspring keeps the same menus, with Preferences and Quit moved into
Edit and File.

### Proposed menus for NightPost

★ marks something that doesn't exist yet and needs building; everything else calls an action
NightPost already has. Shortcuts in brackets are the ones we already use.

**NightPost** (Mac only; on Linux these go into File and Edit)
About NightPost · Preferences… (⌘,) · Add Account… · Hide, Hide Others, Show All · Quit (⌘Q)

**File**
New Message (`c`, ★ ⌘N) · Sync Now (★ ⌘⇧N) · Sync Activity (⌘⇧L) · ★ Save As… (.eml) ·
★ Print… (⌘P) · Close Window (⌘W) · *Linux:* Preferences…, Quit (Ctrl Q)

**Edit**
Undo (⌘Z) · Redo (⌘⇧Z, text only for now) · Cut · Copy · Paste · Select All (⌘A) ·
★ Select Unread / Read / Starred · Mark All as Read · Find ▸ Search Mail (⌘F, `/`),
★ Find in Conversation, ★ Find Next (⌘G), ★ Find Previous (⌘⇧G)

**View**
Go To ▸ Inbox (`g i`), Starred (`g s`), Sent (`g t`), Drafts (`g d`), Snoozed (`g z`), Archive ·
Inbox Tab ▸ All, Primary, Promotions, Social, your own tabs (★ ⌘1 to ⌘9) ·
Filter ▸ All, Unread, Starred, Pinned, With Attachments (ticked when on) ·
★ Show/Hide Sidebar · ★ Actual Size (⌘0), Zoom In (⌘+), Zoom Out (⌘−) · Enter Full Screen (Mac)

**Message**
Reply (`r`, ★ ⌘R) · Reply All (`a`, ★ ⌘⇧R) · Forward (`f`, ★ ⌘⇧F) · Archive (`e`) ·
Move to Trash (`#`) · Report as Spam (`!`) · Move to… (`v`) · Label… (`l`, Gmail) ·
Snooze… (`b`) · Unsnooze · Star (`s`) · Pin to Top (`p`) · Mark as Read/Unread (`u`) ·
Show Original · All Mail from Sender · Put in Tab ▸

**Window** (Mac)
Minimize (⌘M) · Zoom · open message windows · Bring All to Front

**Help**
Keyboard Shortcuts (`?`) · ★ NightPost Help (the manual on GitHub) · ★ Report a Problem
(new GitHub issue) · Sync Activity

Items that can't act grey out: Reply with no conversation open, Label… on a non-Gmail account,
Message items while a composer window is in front.

### How to build it

**One command list, three ways in.** The heart of it is a new `app/commands.rs`:

```rust
/// Everything the user can ask NightPost to do from a menu, key or button.
pub(super) enum Command { NewMessage, Reply, ReplyAll, Forward, Archive, Trash, Spam,
    MoveTo, Label, Snooze, Star, Pin, ToggleRead, MarkAllRead, SelectAll, Undo,
    Search, GoTo(FolderRole), Tab(u8), Filter(Filter), SyncNow, SyncActivity,
    Preferences, Shortcuts, /* … */ }
```

- `Command::label()` and `Command::keys()` (its ⌘ shortcut and its single key, if any).
- `NightPostApp::can(cmd) -> bool` decides greying out; `NightPostApp::run(cmd)` does it, by
  calling the existing `act_move`, `act_star`, `compose_reply` and the rest.
- `MENUS`: the menu layout as data (titles, commands, separators), with the few Mac/Linux
  differences marked.
- `handle_keys` turns a key into a `Command` and calls `run`. The `?` sheet and the manual's
  shortcut table are generated from (or tested against) the same list, so they can't drift.

**Mac: a native menu built from `MENUS`.** New `mac_menu.rs` (platform code, `unsafe` with
`// SAFETY:` comments), using `objc2-app-kit`, which we already depend on: no new crate.
- One small Objective-C target class (`define_class!`, as `mac_web.rs` already does). Each menu
  item carries its command's number in its `tag`; the action puts it on a queue the app drains
  each frame, and asks egui to repaint.
- `validateMenuItem:` greys items out and ticks the current filter and tab, from a small
  snapshot the app writes each frame.
- The Edit menu's Cut/Copy/Paste keep their standard responder actions, as now, so the WebKit
  composer windows keep working.
- Key equivalents only for ⌘ shortcuts. Single-letter keys stay in egui (a menu that grabs `r`
  would break typing), and the menu shows them in the `?` sheet, not in the menu.
- Must check: when the menu takes ⌘R, egui doesn't also see it (AppKit stops a key equivalent it
  handles, but confirm), and ⌘C/⌘V/⌘A still reach egui's own text fields.
- `NSApp.setWindowsMenu` gives the Window menu its window list for free.

**Linux: the same menus, drawn by egui.** Omarchy (Hyprland) has no global menu bar, and KDE's
only serves Qt and GTK apps, so we draw it ourselves from `MENUS`, in a new `app/menubar.rs`,
with the same `can`/`run`. Alt opens it and arrow keys move through it, as in other Linux apps.
Where it sits is Tim's call (below).

**Composer windows** are WebKit windows of their own. On the Mac the menu bar is shared, so
while a composer is in front, Message and View items grey out and File gets Send (⌘Return) and
Save Draft (⌘S). On Linux each composer is a GTK window with no egui menu; it keeps its own
toolbar and keys, as now.

### New features the menus need

Each is its own change with its own test:

| | Work | Size |
|---|---|---|
| Select Unread / Read / Starred | Marks rows in the current list by state | Small |
| Save As… (.eml) | The raw message is already fetched for Show Original; save it through `rfd`, already a dependency | Small |
| Show/Hide Sidebar | A flag in the layout, kept in the preferences | Small |
| Zoom | `ctx.set_zoom_factor`; the reader already follows `ctx.zoom_factor()` | Small |
| Help, Report a Problem | Open a URL in the browser | Small |
| ⌘R, ⌘⇧R, ⌘⇧F, ⌘N, ⌘1–9 | New ⌘ shortcuts for existing actions, so the menus can show them | Small |
| Print | Mac: WKWebView's print operation; Linux: WebKitGTK's `PrintOperation` from the off-screen view. With Blitz on, print through WebKit anyway | Medium |
| Find in Conversation | Mac: WKWebView `findString`; Linux: WebKitGTK's `FindController`, then redraw the off-screen picture; Blitz: our own search through its text. Plus a small find bar | Large |
| Open in its own window | Double-click a conversation (or Message ▸ Open in New Window) to read it in a window of its own, with its own ⌘F and ⌘P. Single click still opens it in the reading pane. Drafts still open in the composer. On the Mac a WebKit window like the composer's; on Linux a GTK window. Asked for by Tim, 2026-12-30 | Medium to large |
| Import and export | File ▸ Import… and Export…. Export: a conversation or selection as `.eml`, a folder as `.mbox`. Import: `.eml` and `.mbox` into a folder Tim chooses, uploaded to the mail server so it shows on every machine. Import writes to a real mailbox, so it needs a design, a preview of what will be added, and Tim's OK first. Asked for by Tim, 2026-12-30 | Export medium, import large |
| Redo | Our undo reverses server actions in order; redoing them is new work. Leave Redo for text fields only unless Tim wants it | Skip for now |

## Order

| Step | What | Depends on |
|---|---|---|
| M1 | `commands.rs`: the command list, `can`/`run`, `handle_keys` through it, `?` sheet from it. No visible change | Nothing |
| S1 | Plain words: `OR FROM TO CC SUBJECT BODY` on non-Gmail servers | Nothing |
| S2 | Exact address match for `from:`/`to:` | Nothing |
| M2 | Mac native menus, existing actions only | M1 |
| M3 | Linux menu, existing actions only | M1, Tim's choice below |
| M4 | The small new items: select by state, Save As, sidebar, zoom, Help, new ⌘ shortcuts | M2, M3 |
| S6 | Server search deadline (check first) | Nothing |
| S3 + S4 | Stemming and capped body in a new index table | Tim's OK; measurement |
| S5 | Non-ASCII to non-Gmail servers | Tim's `café` test |
| M5 | Print | M2, M3 |
| S7 | Search box suggestions and scope chip | M1 (suggestion keys) |
| M7 | Open a conversation in its own window | M2 |
| M6 / S8 | Find in Conversation, in the reading pane and in M7's window; swaps ⌘F and ⌘⌥F | M2, M3, M7 |
| M8 | Export (`.eml`, `.mbox`) | M4 (Save As) |
| M9 | Import (`.eml`, `.mbox`) | M8, a design and Tim's OK |

M1 to M3 give both platforms a full menu bar using what NightPost already does. M4 is a batch of
quick wins. Each step updates the README, `docs/manual/` (a new "Menus" section in the
shortcuts page, and the search page for S-steps) and `docs/architecture.md` where the structure
changes (M1, M2, S3). Each is tested on the demo accounts, shown in a UI screenshot, and
installed on the Mac for Tim to try; the Linux steps are built and run in the Fedora VM.

### Tests

- M1: every command in `MENUS` has a key or a menu entry; every key in the `?` sheet is a
  command; running each command on the demo database doesn't panic.
- M2: the menu builds from `MENUS` with every item's tag mapping back to a command (a Mac-only
  test); then by hand on the Mac: each item works, greys out when it should, and ⌘C/⌘V still
  work in text fields and composers.
- M3: an egui UI test opens each menu and takes a screenshot (`NIGHTPOST_SHOTS`).
- S1, S2: unit tests on the IMAP form and on the demo database.
- S3, S4: the existing 100,000-message timing test, before and after, plus the index's size.

## Tim's decisions (2026-12-30)

1. **Linux menu**: (b), the ☰ button.
2. **⌘F**: as Apple Mail. ⌘F finds in the open conversation, ⌘⌥F searches the mailbox. Swap them
   when Find in Conversation (M6) is built; until then ⌘F stays the mailbox search, as it would
   otherwise do nothing.
3. **Stemming (S3)**: yes, with S4 if the measurement shows the cap is worth it.
4. **Menu name**: Message.

The questions as they were put:

1. **The Linux menu bar**: (a) a classic menu bar row above the toolbar, as KDE apps have;
   (b) a ☰ button at the left of the toolbar holding the same menus, as GNOME apps do, which
   keeps the window's layout the same as the Mac; or (c) a hidden bar that Alt shows.
   Suggested: (b).
2. **⌘F**: keep it as the mailbox search (as now), with Find in Conversation on ⌘⌥F? Or follow
   Apple Mail, where ⌘F finds in the message and ⌘⌥F searches the mailbox? Suggested: keep ⌘F
   as search; it's what NightPost does today.
3. **Stemming (S3)**: English stemming for better recall ("invoices" finds "invoice") at the
   cost of a background reindex on each machine. Suggested: yes, together with S4 if the
   measurement shows the cap is worth it.
4. **Name of the menu**: "Message" (as Apple Mail) or "Conversation" (closer to what the list
   shows)? Suggested: Message.
