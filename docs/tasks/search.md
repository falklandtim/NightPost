# Search: from garbage to great

A plan, written 2026-12-11. Phases 1 to 3 are built (2026-12-11, see their notes), and most of phase 4 (server search on the desktop and the iPhone, and the desktop's backfill); the MCP tool's server search is not.

## Why search is bad today

Found in the code and measured on Tim's Mac (counts and timings only, no mail read):

1. **Most mail isn't there to search.** First sync takes the newest 300 messages per folder
   (`engine::INITIAL_WINDOW`). The local database holds about 6,900 messages (6,250 distinct),
   and Gmail's All Mail has 611 of them. Anything older isn't found, ever, and nothing says so.
2. **Every word is a full scan.** `store/threads.rs` `search_filter` turns each word into
   `LIKE '%word%'` over subject, sender and the whole body. One word took 0.65 s on a 284 MB
   database. It gets slower as mail grows.
3. **It runs on the UI thread, on every keystroke**, and `reload()` then runs the query again
   for each Inbox tab's unread count. Typing stutters.
4. **No ranking.** Results are newest first, however weak the match. "invoice" in a footer
   ranks the same as "Invoice" in the subject.
5. **Substring matching is wrong both ways.** "art" finds "start" and "party"; "colour" doesn't
   find "colours" or "Colour"'s accented cousins; non-ASCII case doesn't fold.
6. **Trash and Spam come back as results**, and Gmail's copies of one message show once per label.
7. **Too little syntax.** No "quoted phrases", `-not`, `OR`, dates (`before:`, `after:`,
   `older_than:`), `in:`/`label:`, `cc:`, `filename:`. To/Cc and attachment names aren't
   searched by plain words.
8. **Results don't say why they matched.** The list shows the usual snippet, not the hit.

## How others do it

| App | Approach | Worth taking |
|---|---|---|
| Gmail | Server-side index of everything; operator syntax | The syntax Tim already knows; `X-GM-RAW` lets IMAP clients use it |
| Apple Mail | Local index (Spotlight), tokens as you type ("From: Anna", "Subject contains…"), Top Hits | Suggestion tokens, Top Hits |
| Thunderbird | Gloda: SQLite FTS, faceted results (people, dates, attachments) | Facets with counts |
| notmuch / mu | Xapian index of every message, tags, instant queries | Index everything locally; search is the main way to navigate |
| Mailspring | SQLite FTS5 locally, IMAP `SEARCH` on the server when local is thin | Hybrid local + server |
| Superhuman | Gmail's server search shown instantly, local cache for speed | Speed as the feature |
| Fastmail | Server Xapian index, JMAP | Server index for old mail |
| Shortwave, Canary | AI: natural-language questions, answers drawn from mail | Ask in plain words; but they send mail to a cloud model |

The pattern: **a real full-text index locally, the server's index for what isn't local, and a UI
that guides the query.** NightPost has none of the three yet.

## The plan

Each phase is its own change, with tests, and useful on its own. Phases 1 to 3 fix "garbage";
4 and 5 make it great; 6 is the innovative part.

### Phase 1: a proper local index (core)

- An FTS5 table, `messages_fts`, over subject, sender, To/Cc, body text and attachment names.
  The bundled SQLite we already ship has FTS5 compiled in (checked), so **no new dependency**.
- Tokenizer `unicode61 remove_diacritics 2`: case and accents fold for every language.
  A `prefix='2 3'` index makes search-as-you-type fast ("inv" finds "invoice").
- Keep it in step with **triggers on `messages`**, not Rust code. Triggers live in the database,
  so an older NightPost writing messages keeps the index right too (house rules, section 3).
  `CREATE VIRTUAL TABLE IF NOT EXISTS` and `CREATE TRIGGER IF NOT EXISTS`; first launch fills it
  on the worker thread. Older copies ignore the table, so nothing breaks for them.
- Rank with `bm25()`, weighting subject and sender above body, blended with recency, so a strong
  old match beats a weak new one but a fresh match wins a tie.
- One row per message, not per folder copy (`message_id`). Leave out Trash and Spam unless the
  query says `in:trash` or `in:spam`.
- `snippet()` gives the matching words to show in the list, highlighted.
- Test: a scaled-up demo database (say 100,000 synthetic messages) with timings for a set of
  queries, so later changes can't make it slower unseen.

**Built, 2026-12-11** (`store/search.rs`, tests in `store/search/tests.rs`). How it differs from
the plan above:

- The index **holds its own copy of the text** rather than pointing at `messages` (external
  content). External content can't use a view with `json_each` (needed for attachment names),
  and a row missing from an external-content index corrupts it, so it would have to be built in
  the same transaction as its triggers, blocking `Store::open` for seconds. With its own copy,
  `index_in_background` fills older mail afterwards, safely. Cost: on a scratch copy of Tim's
  database (6,925 messages, 298 MB) the index adds 87 MB; a contentless index would add 41 MB but
  can't give `snippet()`.
- One index row per `messages` row, so Gmail's copies are indexed once per label; results are
  still one row per conversation.
- The snippet is plain text (the body around the match). Highlighting the words is phase 3's
  list work.
- Timings (`searches_many_messages_quickly`, ignored, run with `--release -- --ignored`):
  100,000 messages, every query 100 ms or less on the MacBook Pro, from about 1 s before
  snippets were made in one pass. Filling the index for 6,925 real messages took about 2.5 s.

### Phase 2: one query language, shared everywhere (core)

A real parser in `nightpost-core` (`search/query.rs`), replacing `split_whitespace`:

- Gmail's operators, so nothing new to learn: `from: to: cc: subject: "phrase" -word OR ( )
  has:attachment filename:pdf is:unread/read/starred/pinned in:inbox/sent/trash label:
  category: before: after: older_than:3m newer_than:2w larger:5M`.
- Plain-English dates through the parser we already have for snooze (`snooze.rs`):
  `after:"last spring"`, `before:monday`.
- It produces a query tree, then **two outputs**: SQL for the local index, and the server's form
  (Gmail `X-GM-RAW`, or IMAP `SEARCH` for others). Phase 4 needs both.
- The app, the MCP `search` tool and the iPhone (through the FFI) all use it, so Dobby and Claude
  get better search for free.
- Bad input never errors: an unknown operator is searched as plain words. Unit tests for each
  operator and for hostile input (unbalanced quotes, huge queries, emoji).

**Built, 2026-12-11** (`search/` in core: `query.rs` the parser, `values.rs` dates and sizes,
`server.rs` the Gmail and IMAP forms; `store/search/filter.rs` the SQL). How it differs from the
plan above:

- **Dates have their own small parser**, not snooze's `parse_when`: that one looks forward
  ("monday" is next Monday), search looks back. It takes `2026/01/31`, `2026-01-31`, `2026/03`,
  `2026`, Unix seconds, `today`, `yesterday`, weekdays, `"last monday"`, `this/last
  week/month/year`, month names (`march`, `"march 2025"`) and `"3 days ago"`. **Seasons are left
  out**: "last spring" is different months in Auckland and London. Easy to add if Tim wants it
  read the New Zealand way.
- **Local SQL**: top-level conditions made only of words (and `OR` between words) become one FTS5
  match, which ranks; anything else is SQL, with words under `-` or beside a flag in an `OR` as a
  subquery on the index. `in:` and `label:` match a message if **any copy** of it is in the
  folder (by Message-ID), because Gmail keeps a copy per label: `in:inbox label:work` works.
- `to:` and `cc:` are the same locally (the index keeps To and Cc in one column); the IMAP form
  tells them apart. `larger:`/`smaller:` are rough locally (text plus attachment sizes): we don't
  store the server's size.
- **Server forms** (`Query::gmail_search`, `Query::imap_search`) are built and tested but nothing
  calls them yet: that's phase 4. What the server can't know (`is:pinned`, NightPost's own tabs;
  for IMAP also folders, `has:attachment`, `filename:`) is left out so the server's answer is
  always a superset, for the local query to filter. Strings are quoted and stripped of control
  characters, so a query can't break out of the IMAP command. **Check in phase 4**: non-ASCII in a
  quoted string (Gmail may want a literal), and that `imap` 2.4.1 passes `X-GM-RAW` through.
- `Query::canonical` writes the query back as understood; the MCP `search` tool returns it as
  `understood`. Phase 5's chips can use the same tree.
- Limits: 1,000 characters, 64 terms, brackets and `-` 16 deep; the rest is ignored.
- Timings (same ignored test, 100,000 messages): the new operators, phrases and `OR` all 140 ms
  or less; `label:` is the slowest.
- The app needed no change: it already passes its words (plus the filter buttons' `is:unread`
  and the tab's `category:N`) through `Store::threads`, as do the iPhone and MCP.

### Phase 3: off the UI thread (app)

- Search becomes a `worker::Cmd::Search { generation, query }`. The UI waits about 100 ms after
  the last keystroke, sends the query, and shows results only from the latest generation.
- Tab unread counts come from one grouped query, not one query per tab.
- The list shows the matched snippet with the words highlighted.
- iPhone: the same core call, so the phone gets it too.

After phase 3, search over local mail should feel instant and find the right thing first.

**Built, 2026-12-11** (`searcher.rs`, `app/search.rs`, `Store::unread_by_tab`). How it differs
from the plan above:

- **Its own thread, not a `worker::Cmd`.** The worker's commands share threads with server work,
  and a sync can keep a server busy for seconds; a search shouldn't wait behind that. The
  `search` thread has its own database handle, skips searches queued behind a newer one, and the
  app drops any answer that isn't for the newest search (clearing the search cancels too).
- Only searches moved off the UI thread. Unsearched lists still load on it: they use the
  folder and date indexes and take a few milliseconds.
- While a search is out, the list keeps its last rows; an empty list says "Searching…".
- **Tab counts**: one grouped query (`unread_by_tab`), used by the app, the MCP `list_tabs` tool
  and the iPhone, in place of a search per tab. (Tabs only show when not searching, so this was
  per reload, not per keystroke.)
- **Highlighting**: `snippet()` marks the words; the core turns the marks into byte ranges on
  `ThreadSummary::snippet_hits`, read safely through `snippet_parts()`. The desktop draws them on
  a wash of the accent; the iPhone gets `ThreadRow::snippet_parts` through the FFI and shows them
  in bold. Subjects aren't highlighted yet.
- **iPhone**: it already searched off the main thread; it now also searches as you type (150 ms
  after a pause, via `.task(id:)`), not only on pressing Search.

### Phase 4: all your mail, not just the newest 300 (engine)

This is the biggest single fix, because today most of Tim's mail can't be found.

- **Server search alongside local.** When a search runs, the worker also asks the server:
  Gmail with `UID SEARCH X-GM-RAW "…"` on All Mail (the same syntax, Gmail's own index); others
  with `UID SEARCH` built from the query tree. Hits we don't have locally are fetched slim
  (headers and text, `slim_fetch`) and stored like any message, so they appear in results and
  stay searchable. The list shows local results at once and adds a "From the server" section
  as it arrives, with a "Searching older mail on Gmail…" line meanwhile.
- **Offline backfill (optional, a preference).** A slow, low-priority job walks older mail and
  stores headers and text, newest first, so search works on a plane. "Keep mail searchable
  offline: 1 year / 5 years / all", with the disk space it uses. Text only, no attachments.
  Must not slow the Inbox sync (see the sync-slowness notes).
- `imap` 2.4.1's `uid_search` takes a raw string, so `X-GM-RAW` should pass through. Check that
  first, against the demo server path and then by Tim on a real account (house rule 4).

**Server search built, 2026-12-11** (`engine/server_search.rs`, the `server-search` thread in
`searcher.rs`, `app/search.rs`). Backfill is not started. How it differs from the plan above:

- **Its own thread, not the worker**, for the reason phase 3 gave: a sync mustn't hold a search up.
  It keeps one connection per account open between searches (a search is then an `EXAMINE` and
  a `UID SEARCH`), reconnecting once if the kept one has died.
- **Asked 900 ms after typing pauses**, not with every local search (100 ms): each ask is a
  round trip to every server. A query with nothing the server can narrow by (`is:pinned` alone)
  isn't sent.
- **Where**: Gmail, `X-GM-RAW` in All Mail (Trash and Spam aren't in it, so `in:trash` finds
  nothing more there). Others: the standard `UID SEARCH` in every folder but Trash and Spam.
  Folders sync hasn't reached yet, and folders whose UIDVALIDITY changed, are skipped: sync owns
  them. `EXAMINE`, so nothing on the server changes.
- **How much**: the newest 50 matches per account that aren't here are fetched, through sync's own
  path (copies of known mail filed from the local copy, the rest slim, and whole emails if slim
  fails). They're filed under their real folder and UID, so later syncs treat them like any other
  mail (flags kept in step, removed when gone). The rest are counted: "N more on the server. Add
  words to narrow the search."
- **The list**: local finds first, then "From the server · <month>" and the conversations the
  server added, so nothing reshuffles under the pointer. The servers' answer is matched to the
  search's words, not its number, so a reload by sync keeps it.
- **Demo path**: each demo account has a few older emails on a pretend server
  (`demo::search_server`), found by searching ("kickoff", "Wellington"). Its index is the local
  search on an in-memory database, so the two agree.
- `imap` 2.4.1 passes `X-GM-RAW` through as it is: sync already used it for Gmail's categories.
- **To check on a real account (Tim)**: a search finds old Gmail mail and lists it; a search
  with an accent (`café`) works on Gmail (sent as `CHARSET UTF-8` with a quoted UTF-8 string,
  which is not strictly IMAP: a literal would be, but `imap` 2.4.1 can't send one in a search);
  a non-Gmail account (iCloud) finds old mail too.
- **iPhone, 2026-12-11** (`nightpost-ffi/src/search.rs`, `MailModel.searchServer`). Its search
  was worse than it looked: with no folder open it searched only the list on screen (the Inbox,
  usually), though the box said "Search all mail", and in Snoozed it ignored the words. Now
  `Mail::search` searches all mail, as the desktop does; a folder's search stays in the folder.
  `Mail::search_server` uses the desktop's `ServerSearch` (connections kept between searches),
  asked 900 ms after typing pauses; finds are listed under "From the server", with the desktop's
  line under them. Results aren't split into pinned and the rest: best first. Seen in the
  simulator with the demo accounts; not yet on a phone with a real account.
- **Backfill, desktop, 2026-12-11** (`engine/backfill.rs`, `nightpost/src/backfill.rs`). Not on
  the iPhone (Tim: a year of mail is too much for the phone), and no preference yet. How it works:
  - **Through server search's path**: `ServerSearch::backfill` is a `UID SEARCH SINCE <a year
    ago>` in the same folders (Gmail's All Mail; elsewhere all but Trash and Spam), downloading
    the newest 20 missing (`BACKFILL_BATCH`) the same way, slim. Nothing is remembered between
    steps or launches: each step's search says what's still missing.
  - **On the `server-search` thread, between searches**, on its kept connections: no extra
    connection to any server, and a search waits for at most one step. From 2 minutes after
    launch, one account at a time, 3 s between steps; a finished pass looks again in 6 hours.
  - **Stops when stuck**: a step that leaves as much missing as the one before ends the account's
    pass (an email that can't be saved, such as the sync state, would otherwise be fetched for
    ever). A failed step is logged and waits for the next pass.
  - **Demo path**: the work demo account has one older email from the last year on its pretend
    server ("Northwind contract renewal"), which the backfill brings down; the older ones stay
    for server search.
  - **To check on a real account (Tim)**: the log's "backfill: account N: … downloaded" lines, the
    database's size afterwards, and that the Inbox still syncs promptly meanwhile.
  - **Known gap** (server search has it too): on Gmail, an email still in the Inbox but older than
    the newest 300 there comes down into All Mail only, so it's listed under Archive. Searching
    the Inbox first in each step would fix it, at a second or so a step on Gmail.
- **Not yet**: the MCP `search` tool searches only local mail. It could call
  `engine::ServerSearch` behind a `server: true` option, since it downloads.

**Snoozed mail is found, 2026-12-12.** Searches had left out snoozed conversations, as every
list does, so Tim couldn't find a supplier's newest thread. `Store::search_threads` is the typed
search: snoozed conversations are found, each with its wake time, shown on the row as in Snoozed
(desktop, iPhone and MCP `search`). `Store::threads` still hides them, for the lists, Inbox tabs
and tab labels.

### Phase 5: a search box that helps (app)

- **Suggestions as you type**, Apple-Mail style: "Anna Smith" (from contacts) becomes a `from:`
  chip; "pdf" offers "Attachments named pdf"; "last week" offers a date chip. Chips can be
  removed with Backspace like words.
- **Top Hits** first (the best three by rank), then the rest by date.
- **Facets** above the results with counts: people, accounts, folders, years, has attachment.
  One click narrows.
- **Recent searches** under the empty box.
- **Saved searches as smart folders** in the sidebar ("Invoices", "From the accountant"),
  synced to every machine through the NightPost Sync state (new record with `updated` and
  `removed`, `#[serde(default)]`, as section 3 requires).
- **Find in this conversation** (⌘F while reading): highlight and step through matches.

### Phase 6: the innovative part

Ideas beyond what most clients do, roughly in order of value for effort:

1. **Plain-English search with no AI and no cloud.** Phase 2's parser plus contacts and dates
   already understands "pdf from anna last spring" or "invoices from ACME over £500 this
   year". Deterministic, private and instant. Show the query it understood as chips, so it's
   never a black box.
2. **Search that knows your relationships.** Rank people Tim writes back to above senders he
   never answers; prefer conversations he took part in. We have Sent mail and reply links,
   so this is local data.
3. **Answer, not just a list.** "When is the Smith shoot?", "What's my Vodafone account
   number?". Phase 4 finds the candidates; a pattern layer pulls out dates, amounts, tracking
   numbers, codes and addresses from the top hits and shows them as a card above the results.
   Local and deterministic first.
4. **Semantic search on the device.** Find "the email about moving the deadline" when it says
   "pushed back to Friday". Small local embedding model, vectors in SQLite. Real mail never
   leaves the machine (house rule 3). Needs a new dependency (a Rust ML runtime and a model
   file, both on Mac and Linux), so Tim's OK first, and only if phases 1 to 5 leave a real gap.
5. **Ask through Claude.** Already possible via the MCP server: phase 2 makes its `search` tool
   much stronger. Sending mail to a model is Tim's choice per use, never automatic.

## Order and size

| Phase | Where | Roughly | Fixes |
|---|---|---|---|
| 1 Index | core, store | 1–2 days | 2, 4, 5, 6, 8 |
| 2 Query language | core | 1–2 days | 7 |
| 3 Off the UI thread | app, worker, iPhone | 1 day | 3 |
| 4 Server search, backfill | engine | 2–4 days | 1 |
| 5 Search UI | app | 3–5 days | |
| 6 Innovations | core, app | each its own task | |

Phases 1–3 can ship together as "fast search". Phase 4 is the one Tim will notice most.

## Decisions

- **Offline: the last year, plus the server for anything older** (Tim, 2026-12-11). Phase 4's
  backfill keeps 12 months of headers and text locally; older mail is found by asking the
  server. No preference needed for now.
- **Gmail syntax underneath, chips and plain English on top** (proposed). Tim rarely needs to
  type the operators, because the search box writes them as chips; Claude and Dobby use the
  syntax through MCP.
- **Semantic search (phase 6.4): undecided.** If done, an optional download when Tim turns it on,
  not part of the app (sizes in the phase 6 notes below).

### Semantic search: sizes (approximate, confirm before choosing)

| Model kind | Example | Download | Notes |
|---|---|---|---|
| Static embeddings | Model2Vec `potion-base-8M` | ~30 MB | Very fast, no neural runtime, plain Rust; weaker on subtle meaning |
| Small transformer | `bge-small-en-v1.5`, quantised | ~35 MB, plus ~5–20 MB runtime | Better quality, English only, slower to index |
| Multilingual | `multilingual-e5-small`, quantised | ~120 MB | For mail in several languages |

The app is 32 MB today. Vectors for a year of mail add roughly 20–50 MB to the database.
macOS has built-in embeddings (`NLEmbedding`) with nothing to download, but Linux doesn't, so
using them would make the feature Mac-only.

## Things not to break

- The demo accounts need a demo path for server search (house rule 4).
- The MCP `search` tool's existing syntax keeps working.
- README, `docs/manual/reading.md`, `docs/manual/assistants.md` and `docs/architecture.md`
  (new table, triggers, a worker command) change with each phase.
