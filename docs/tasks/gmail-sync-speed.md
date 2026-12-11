# Task: make Gmail sync quicker

**Status: in progress.** Started 2026-12-11. This page says what's been done, what the log shows, and what's next. Update it as each step lands.

Read [AGENTS.md](../../AGENTS.md) first. Where this brief and AGENTS.md disagree, AGENTS.md wins.

## The problem

Tim sometimes restarted NightPost to see new mail. The log from 30 November to 11 December showed why: NightPost has one sync thread, and on Gmail a full check of all 111 folders took a median of about 230 s (p90 about 290 s) out of each 5-minute cycle. Pushed Inbox syncs waited behind it, for 3 to 6 minutes. A quiet check, with nothing changed, still took about 70 s. iCloud (26 folders) was never the problem. No hang was found.

The cause is how Gmail works. Each label is an IMAP folder, and Gmail's change counter (HIGHESTMODSEQ) is one for the whole account. Any change anywhere moves every label's counter, so the "has this folder changed?" question (`STATUS`) can't tell one label from another. Each question costs Gmail about 0.6 s, and opening a folder over 1 s. Across 108 labels that adds up to minutes. The amount of data was never the issue.

## Done

All on main. Each step was tested on the Mac with demo accounts and a scripted IMAP server, then seen working on Tim's Gmail through the log. The iPhone shares the core changes (it has no Inbox lane). Linux runs the same code but hasn't been checked there since.

| Commit | What | Effect seen |
|---|---|---|
| f8eb876 | Log lines: launch, push, each Inbox sync's time, each full check's time | Made the rest measurable |
| 738edad | Folders where only flags changed fetch just the changed messages (`CHANGEDSINCE`, `sync_plan::Check::FlagsSince`) | Gmail accepted it ("108 just flags"), but busy checks still took 190–200 s: the cost is per question, not per byte |
| 33ddb62 | The Inbox lane (`crates/nightpost/src/inbox_lane.rs`): push syncs the Inbox on its own thread, never behind a full check | Push to Inbox in 2–7 s |
| 104abc0 | Gmail labels asked about only when they may have changed (`engine/gmail_labels.rs`), every label at launch and every half hour; `create_folder_in` looks locally before signing in | Quiet check 73 s → 25 s; busy check 150–440 s → 50 s; "tab labels" 1 s+ → 0.0 s |
| 421581e | A log line for each folder whose check takes 2 s or more | Not seen yet: Tim needs to quit and reopen NightPost |

### How the label step works

Plain labels (role Other, not NightPost's snooze folders) sync after the other folders. Then NightPost asks All Mail, Trash and Spam which messages changed since their counters at the last sync (`UID FETCH 1:* (UID) (CHANGEDSINCE n)`). Every label holding a copy of one of those messages, matched by Message-ID (`Store::folders_sharing`), is checked as usual. The other labels wait. Sync activity says "Checked 9 of 111 folders".

**Known gap:** a label added on Gmail's website or by a Gmail filter isn't on our copy yet, so nothing points at that label. It shows within half an hour, at the next sweep. The email itself shows in All Mail and the Inbox at once. The README says so.

**Why not the Mailspring way** (sync All Mail only and read each message's labels with `X-GM-LABELS`): imap-proto 0.10, under `imap` 2.4.1, can't parse an `X-GM-LABELS` FETCH reply, and a reply it can't parse leaves the connection unusable (see `actions::gmail_label`). After the move off `imap` 2.4.1 ([imap-upgrade.md](../imap-upgrade.md)) this becomes possible and would close the gap above.

## What the log shows now (2026-12-11, 16:48–17:00)

| | Before | Now |
|---|---|---|
| Gmail full check, nothing changed | ~73 s | 24.8 s (Checked 9 of 111, 8 unchanged) |
| Gmail full check, something changed | 150–440 s | 50.5 s (Checked 9 of 111, 7 just flags) |
| Gmail full check at launch (every label) | — | 91.5 s, once |
| Pushed Gmail Inbox sync | 4.5–5 s | 5.6–7.7 s, of which the Inbox itself 2.4–4.6 s |
| Pushed iCloud Inbox sync | ~1.6 s | 2.2 s (Inbox itself 0.3 s) |

Tim's own test: an email sent to him from another service turned up quickly after pressing Sync.

A Gmail Inbox sync now splits like this (from the "sync: Inbox of account 5" line): flags 1.4–1.9 s, new mail 0–1.9 s, tabs 0.9–1.6 s, tab labels 0.0 s. The rest of a pushed sync's 5–7 s is signing in (a new connection each time).

## Next

In this order, each its own commit with a test:

1. **Read the slow-folder lines** once Tim has reopened NightPost and a few checks have run. They say which of the 9 folders take the 25–50 s, and how long the "asked what changed" step takes. The guess is All Mail; unproven.
2. **Inbox flags by `CHANGEDSINCE`.** The Inbox is always checked in full: every UID, every flag (1.4–1.9 s on Gmail). When its counter says only flags changed, fetch just those, as the other folders do. New mail still needs the full path, and the Inbox's tab sorting has to keep working.
3. **Tab searches only when needed.** `sort_inbox` runs two `X-GM-RAW "category:…"` searches on every Gmail Inbox sync (about 1 s). Run them when new mail arrived, and on a slower timer to catch mail moved between tabs on the web.
4. **Maybe: keep the Inbox lane's connection open** between pushes, to save the sign-in on each one. Weigh it against Gmail's limit of 15 connections per account (push already holds one per account).
5. **Later, with the IMAP upgrade:** labels from `X-GM-LABELS`, closing the half-hour gap for labels added elsewhere.

Not planned: changing how labels are stored. Each label stays a folder with its own copies of the mail.
