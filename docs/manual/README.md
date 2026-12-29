# The NightPost manual

NightPost is an email client for Gmail, iCloud and any other IMAP account. It runs on the Mac and on Linux. This manual explains how to use it. For how it's built, see [the project README](../../README.md) and [AGENTS.md](../../AGENTS.md).

## Contents

1. [Installing NightPost](installing.md): on a Mac, and on Linux as a Flatpak or from source
2. [Adding your accounts](accounts.md): Gmail, iCloud and other mail, and checking they're connected
3. [Reading mail](reading.md): the window, the Inbox tabs, searching, HTML email and attachments
4. [Organising mail](organising.md): archive, trash, swipes, moving, labels, pins, snooze and undo
5. [Writing mail](writing.md): the composer, formatting, attachments, signatures and drafts
6. [Keyboard shortcuts](shortcuts.md)
7. [Preferences](preferences.md): every setting, page by page
8. [Using NightPost on several computers](several-computers.md): what's kept on the mail server
9. [Assistants and the MCP server](assistants.md): letting an assistant such as Claude read your mail
10. [When something goes wrong](troubleshooting.md): connection problems, the log file and known limits

## Mac and Linux

NightPost works the same on both, with a few differences, which each page points out:

- **Shortcut keys:** where this manual says ⌘ (Command), use **Ctrl** on Linux. The shortcuts list in the app shows the right one.
- **Contacts:** on the Mac, NightPost suggests addresses and shows photos from the Contacts app. Linux has no address book for it to use, so suggestions come from your mail only.
- **Passwords** are kept in the Mac's Keychain, or on Linux in your desktop's keyring (GNOME Keyring or KDE Wallet).
- **HTML email** is drawn by WebKit on both. On Linux you can't select text in it unless you choose the Blitz engine (see [Reading mail](reading.md)).

## Trying it without an account

NightPost can show a demo mailbox with made-up accounts and mail, so you can look around first. On the welcome screen, click **Just looking? Explore NightPost with a demo mailbox**. Later you can remove the demo accounts in Preferences → Accounts.
