# Task: when Gmail turns down a move, try again

**Priority: high.** Nothing is lost when this happens, but it now happens most times Tim clears out the Inbox fast. The email bounces back and he has to bin it again. Written 2026-11-18; updated 2026-12-08 with what the log and Tim have since shown.

Read [AGENTS.md](../../AGENTS.md) first. Where this brief and AGENTS.md disagree, AGENTS.md wins.

## What happens

Gmail turns down a write with its catch-all reply for a fault on its own side:

```
Moving to Trash failed: MOVE (1 messages, INBOX → [Gmail]/Trash): No Response: System Error (Failure)
```

- The UI takes the row out straight away (`app/actions.rs`, `move_thread`) and sends `Cmd::Move` to the worker.
- `engine::move_thread_to` (`crates/nightpost-core/src/engine.rs`) sends `UID MOVE`, and Gmail answers `NO System Error (Failure)`.
- The local store only changes after the server agrees, so on the next refresh the email comes back. No mail is lost or half-moved.

## What we now know (2026-12-08)

The unknowns in the first version of this brief are answered.

- **It's a passing fault, not a bad email.** Tim: waiting and deleting the same email again generally works. On 8 December the failures were different emails, opened one after another.
- **It's any write, not just MOVE.** The same reply has turned down Archive (`INBOX → [Gmail]/All Mail`, 2 Dec) and marking read (3 Dec, and 8 Dec in the middle of a run of trash failures).
- **It comes when Tim works fast.** Tim: "the errors generally happen when I'm working fast". On 8 December he selected a batch of marketing emails and pressed the trash button: 6 failures in 90 seconds, then 10 more in about two minutes on a later run. Each failure is one message; the batch is sent as one `Cmd::Move` per conversation.
- **It often comes while a sync is running.** Tim saw it while NightPost was syncing.
- **Count in the log** (`System Error` lines): 4 on 30 Nov, 1 on 1 Dec, 2 on 2 Dec, 5 on 3 Dec, 18 on 8 Dec (to 13:45). All on the Gmail account; none on iCloud.

## Likely cause: too many writes at once on one Gmail account

Not confirmed. Gmail doesn't say why. But everything above points to load on the account.

- **Batch trash is a burst of connections.** `act_move` sends one `Cmd::Move` per selected conversation. The worker runs up to `ACTIONS_PER_ACCOUNT` (3) at once (`worker.rs`, `Lanes`). Each one connects and signs in afresh (OAuth), opens INBOX, sends `UID MOVE`, then re-syncs `[Gmail]/Trash` (`sync_folder` at the end of `move_thread_to`). Ten conversations means ten sign-ins and ten Trash syncs, three at a time.
- **On top of that, push (IDLE) and the background sync are connected too.**
- **Lead to check first: does each delete set off a full sync?** From 13:33 on 8 December every Gmail sync logged `Checked 111 folders (0 unchanged)`, where it had been `110 unchanged`. `sync_plan::unchanged` compares each folder's saved `STATUS` key, which includes `HIGHESTMODSEQ`. If Gmail's mod-sequence numbers are account-wide (not per folder), any write anywhere changes all 111 folders' keys, and the next sync opens every folder. Then fast deleting sets off a full sync, which runs alongside the next deletes. Find out from Gmail's documentation, or ask Tim to compare the `STATUS` replies of two folders before and after one change, by hand. Don't touch the real mailbox from a test (rule 4). If it's true, that's its own fix in `sync_plan` (for example, leave `HIGHESTMODSEQ` out of the key on Gmail and rely on `UIDNEXT`, `MESSAGES` and `UNSEEN`, with the existing daily full check), and it gets its own change and test.

## What to do

Do these as separate changes, in this order. Each is tested and seen working before the next.

### 1. Retry a refused write once, on a fresh connection

- **Write the failing tests first** (rule 9), in `crates/nightpost-core/src/engine/tests.rs`, in the style of the `retry_on_new_connection` tests there (a fake session; no real mailbox):
  - the first attempt gets `NO System Error (Failure)` and the second succeeds: the write succeeds, and it reconnected once;
  - a `NO` for a missing folder or bad command: no retry, fails straight away;
  - the server fault twice: fails, with the message from step 2.
- **Classify the reply:** a `NO` whose text has `System Error`, `[UNAVAILABLE]`, `[INUSE]` or `Temporary` is a server fault worth one retry. Nothing else is.
- **Retry:** wait about 1.5 seconds (it's off the UI thread), connect afresh, re-`SELECT` the folder, try once more. `retry_on_new_connection` won't do this as it is: it only reconnects when the connection has died, and after a `NO` it's alive. Give it a "should retry" test, or write a small helper beside it.
- **Use it for every write:** `move_thread_to`, `restore_thread` (undo), `store_flag` (read, star) and `set_label`. A retried `UID MOVE` or `STORE` is harmless if the first one did in fact land.
- **Comment why** (rule 10): Gmail refuses writes under load with "System Error"; a moment later the same command works.
- **Log the outcome** in Sync activity: "Gmail refused MOVE (System Error); worked on a second try", or that it failed twice. That tells us whether one retry is enough.
- **Don't fall back to COPY + delete + EXPUNGE** on Gmail. If MOVE half-worked on Gmail's side, a fallback could leave two copies, or take the message out of the Inbox without putting it in Trash.

### 2. A message Tim can act on

After the retry fails too, the toast says something like "Gmail couldn't move it to Trash just now; it's still in your Inbox. Try again in a minute." Keep the raw reply in Sync activity and the log, where it helps. Update the README's part on Sync activity and errors, and the troubleshooting page in `docs/manual/`.

### 3. One connection for a multi-select move

This is the real fix for "selected a bunch and hit trash". Send one command for the whole selection: one connection, one sign-in, one `UID MOVE` per source folder with all the UIDs, one Trash sync at the end.

- It must keep what the per-conversation commands give today: actions on the same conversation run in send order (`Turns`), so an undo never overtakes its move; and ⌘Z can undo the batch (`move_plan` per conversation).
- With the retry from step 1, a refused batch is retried as a whole; a batch that fails twice brings all its rows back together, with one toast.
- Check the code before deciding the shape (rule 6): `for_each_target`, `move_thread`, the undo stack and `Turns`.

### 4. The full-sync lead, if confirmed

See "Lead to check first" above. Its own change and test.

## Done when

- Each step's new test fails without its change and passes with it.
- The full checks in AGENTS.md section 7 pass. Say which machine they ran on.
- Installed on the Mac (`scripts/bundle-macos.sh --install`); Tim has quit and reopened it, selected a batch of Gmail mail and binned it. The log shows any `System Error` being retried, and how it went. Say plainly that the server-fault path was only tested with the fake session.
