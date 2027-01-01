# Reading mail

## The window

NightPost's window has three parts:

- **The sidebar** on the left. At the top, **All Accounts** brings every account together: **Unified Inbox**, **Starred**, **Snoozed**, **Drafts**, **Sent**, **Archive**, **Spam** and **Trash**. Under it, each account has its own folders. Folders inside other folders fold away under their parent: click the arrow beside a folder to show or hide what's inside, or the arrow beside an account to fold the whole account away. NightPost remembers what you left open.
- **The message list** in the middle: one row per conversation, newest first. Drag its right-hand edge to make it wider or narrower.
- **The reading pane** on the right: the conversation you've clicked.

The sidebar button at the left of the toolbar hides or shows the sidebar.

Emails that belong together (replies, and replies to replies) are shown as one conversation. Your own replies are part of it too, even though they're kept in Sent.

## The message list

The list is grouped under headings: **Pinned**, **Today**, **Yesterday**, **Earlier this week**, **Last week**, then by month. **Hide** beside Pinned folds the pinned conversations away.

Each row shows who's in the conversation, its subject and the start of its newest message (yours included), with the date. Unread conversations have a dot before the name and a tint of the same colour. Pinned conversations have a purple pin and a purple tint, which is deeper when they hold unread mail. A small box shows how many emails a conversation has, a star shows it's starred, and a paperclip shows it has attachments.

Above the list:

- **The Inbox tabs** (see below).
- **The filters:** **Unread**, **Starred**, **Pinned** and **With attachments**.
- **✓ Mark all as read** marks everything in the list as read.

**Archive** in All Accounts shows archived mail from every account. Gmail has no Archive folder, so for Gmail it shows the conversations in All Mail that aren't in the Inbox.

## Inbox tabs

The Inbox has tabs, each with its unread count:

- **All:** everything, and where the Inbox opens.
- **Primary:** mail from people, and replies.
- **Promotions:** newsletters and marketing.
- **Social:** mail from social networks.

NightPost sorts each email using hidden information in it. For example, newsletters carry an "unsubscribe" header, and social networks mark their own mail. Gmail accounts use Gmail's own sorting.

You can change where things go:

- **Always put a sender's mail in a tab:** right-click a conversation → **Always put their mail in ▸**, and choose a tab. This covers mail already there, and all future mail from that address.
- **Put one conversation in a tab:** right-click → **Put this conversation in ▸**. This beats the sender's rule, and replies stay with it.
- **Make your own tab**, say **Invoices:** choose **New tab…** from either menu. To remove one of your tabs, right-click it; its mail goes back to the usual tabs. On Gmail, a conversation in one of your tabs also gets a Gmail label of the same name, so you see it grouped on your phone too.
- **See everything from one sender:** right-click → **All mail from …**.

Your tabs and rules are kept on the mail server, so every computer running NightPost uses the same ones.

## Searching

Click the search box at the top right, or press ⌘ F or `/`. Type words to find them in the subject, sender, To and Cc, text or attachment names. The best matches come first: a word in the subject counts for more than one in the text, and newer mail wins a tie. Under each result you see the part of the email that matched, with the matched words highlighted. The list updates as you type, a moment after you pause; on the iPhone too, without pressing Search.

Words match from their start, so you can stop part way: `inv` finds "invoice", but `art` doesn't find "start". Capitals and accents don't matter: `cafe` finds "Café". Trash and Spam are left out unless you ask for them. Snoozed conversations are found too: they show the clock and when they wake, as in **Snoozed**, and stay snoozed.

The first time you open this version, NightPost adds your mail to its search index in the background; that takes a few seconds, and until then a search may miss some older mail.

NightPost keeps only your newer mail on this computer (for most folders, the newest 300 emails and whatever arrived since). So about a second after you stop typing, it also asks your mail servers, and "Searching older mail on the server…" shows under the results. Gmail searches all your mail with its own search; other servers search each folder except Trash and Spam. Matches that weren't on this computer are downloaded (up to 50 of the newest for each account, without their attachments, which come when you open them) and listed under **From the server**, below the rest. They stay on this computer, so searching for them again is instant. If more matched, the line under the results says how many: add words to narrow the search. With no connection, the line says the server couldn't be searched, and you still see what's on this computer. The iPhone works the same way: with no folder open, a search looks through all the mail on the phone, whichever list you were in, and then asks the servers; with a folder open, it searches that folder on the phone only.

### The last year, without a connection

On the Mac and on Linux, NightPost also brings the rest of the last year's mail onto your computer, in the background: the headers and text of each email, not its attachments (they come when you open them). It starts a couple of minutes after NightPost opens, takes a little at a time so your new mail always comes first, and looks again every few hours. Once it's done, a search finds anything from the last year at once, even with no connection; for older mail, NightPost asks the server as above. The first time, with a lot of mail, it can take a while and adds to the space NightPost uses on disk. The iPhone doesn't do this: it keeps only your newest mail, and asks the server for the rest.

Search uses Gmail's syntax, so if you know Gmail's you know NightPost's. Words you type must all be found. You can also:

| Type | To find |
|---|---|
| `"exact words"` | those words together, in that order |
| `-word` | mail without the word (`-from:anna`, `-(a b)` work too) |
| `invoice OR receipt` | either word (`OR` in capitals); `{invoice receipt}` is the same |
| `( )` | a group: `from:anna (invoice OR receipt)` |
| `from:anna` | mail from Anna (`from:"Anna Smith"` for a full name; a whole address, `from:anna@example.com`, finds only that address) |
| `to:sam@example.com` | mail to (or copied to) that address; `cc:` too |
| `subject:invoice` | "invoice" in the subject; `subject:(tax return)` for both words |
| `filename:pdf` | attachments with "pdf" in their name |
| `is:unread`, `is:read`, `is:starred`, `is:unstarred`, `is:pinned` | conversations in that state |
| `has:attachment` | conversations with attachments |
| `in:inbox`, `in:sent`, `in:drafts`, `in:archive` | mail in that place |
| `in:trash`, `in:spam`, `in:anywhere` | mail in Trash or Spam, or everywhere including them |
| `label:receipts`, `in:receipts` | mail in that folder or Gmail label (`label:tax-2026` for "Tax 2026") |
| `category:promotions` | one Inbox tab, yours included (`category:invoices`) |
| `after:2026/03/01`, `before:2026/04/01` | mail from on or after a day, or before it |
| `after:yesterday`, `after:monday`, `after:"last month"`, `after:march` | the same, in words: `today`, `yesterday`, a weekday (the latest one), `"last monday"`, `"this week"`, `"last week"`, `"this month"`, `"last month"`, `"this year"`, `"last year"`, a month (`march`, `"march 2025"`), or `"3 days ago"` |
| `newer_than:2w`, `older_than:6m` | mail newer or older than an age: `h` hours, `d` days, `w` weeks, `m` months, `y` years |
| `larger:5M`, `smaller:200K` | mail bigger or smaller than a size (roughly: the text plus the attachments) |

Combine them, for example `from:anna has:attachment after:"last month"`. As in Gmail, `OR` holds its neighbours tighter than a space: `a b OR c` means a, and b or c. Anything NightPost doesn't understand, such as `before:soon`, is searched as ordinary words. Press Esc to clear the search.

## HTML email

Emails are shown as they were designed, with their layout, pictures and colours. In a conversation, older emails fold up; click one to open it.

A reply usually carries the earlier messages quoted under it. NightPost folds them away behind **•••**, so you see only what's new; click **•••** to show them, and again to hide them. This works in formatted and plain-text email, on the Mac and Linux, with either email engine. A forwarded email, or a reply written in between the quoted lines, is left open so you don't miss anything.

NightPost protects you while you read:

- **Trackers are blocked.** Many emails contain an invisible picture that tells the sender when, and roughly where, you opened it. NightPost removes the ones it recognises, and a note above the email names the blocked tracker.
- **Other pictures load straight away.** Any of them could still tell the sender you've opened the email. To stop that too, turn off **Load remote images** in Preferences → Appearance. Each email then shows a **Load images** button.
- **Pictures sent inside an email**, such as a photo placed in the text, appear a moment after the email opens. NightPost fetches the email from the server again for them, so they need a connection. They come with the email, not from the web, so they don't need **Load images**.
- **Nothing in an email can run, or change NightPost.** Scripts and forms are blocked, and an email can't move you to a web page or change your settings.
- **Links open in your web browser.**

With a dark theme, emails are recoloured to match: pale backgrounds turn dark and dark text turns light. Pictures, buttons and coloured banners keep their look. To see emails on white as designed, turn off **Match emails to a dark theme** in Preferences → Appearance. The iPhone does the same in dark mode; turn it off there in Settings → **Match emails to dark mode**.

To see plain text instead, turn off **Show emails as designed (HTML)** in Preferences → Appearance.

**On Linux,** you can't select text in an HTML email drawn by WebKit. To select and copy it, choose **Blitz (experimental)** under **Email engine** in Preferences → Appearance. Blitz draws emails inside NightPost itself, on the Mac and on Linux. Drag across the text, then press ⌘C (Ctrl+C on Linux) or right-click → **Copy**. It's a pre-release: some older emails look plainer than in WebKit. WebKit stays the default.

## Attachments

Click an attachment to open it in its usual app. NightPost downloads it from the server the first time.

Files that could harm your computer ask first, with **Open Anyway** or **Cancel**. These are programs, scripts, installers, archives such as `.zip` and `.dmg`, and documents with macros. On the Mac, saved attachments are also marked as downloaded from the internet, so macOS checks them before they run. Linux has no such mark, so that question is the only check.

Right-click an attachment for **Save to Downloads** (it never overwrites a file already there) or **Save As…**.

## Printing

Open a conversation and press ⌘P, or choose **File → Print…**. Your system's print dialog opens, where you can also save a PDF.

The whole conversation prints, newest first, in black on white whatever your theme, with the subject at the top and who wrote each message, to whom and when. Colours and pictures in an email print as the email has them. Web pictures print only if they're showing on screen, so press **Load images** first if you want them.

Earlier messages quoted under a reply are left out when the conversation has more than one message, since those messages normally print themselves. A single email prints whole, quotes included.

## Sender photos and logos

Beside each email you'll see one of:

- **The person's photo,** from your Contacts. On the Mac, the first time, macOS asks whether NightPost may use Contacts. On the iPhone, NightPost uses Contacts once you've allowed it, which it asks the first time you type an address; Linux has no Contacts to read.
- **The company's logo,** when it publishes one, or its website's icon.
- **A coloured letter,** otherwise.

Logos are fetched only from the sender's own website, never from a lookup service that would learn who emails you. Addresses at Gmail, iCloud, Outlook and other mailbox providers never get a company logo. To turn pictures off, untick **Show sender photos and logos** in Preferences → Appearance, or on the iPhone in Settings.

## The original email

**More (⋯) → Show original** opens the newest email's raw source, to copy, or save as a `.eml` file.
