//! Everything NightPost can be asked to do with a key, in one list, so the
//! keys, the `?` sheet and Preferences → Shortcuts can't drift apart (a
//! test holds the manual's table to it too). The menus ([`MENUS`]) are made
//! of the same commands: a menu bar on the Mac (`mac_menu`), a ☰ button on Linux
//! (`menubar`).
//!
//! Design: a [`Command`] is what to do. [`SHORTCUTS`] gives each its keys
//! and its name. `NightPostApp::can` says whether it can act now, and
//! `NightPostApp::run` does it, by calling the `act_…` methods in
//! `actions`. `input` turns key presses into commands.

use super::*;

/// Something the user can ask for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Command {
    NewMessage,
    Reply,
    ReplyAll,
    Forward,
    Archive,
    Snooze,
    MoveTo,
    Label,
    Pin,
    Star,
    MarkUnread,
    Trash,
    Spam,
    Undo,
    Next,
    Previous,
    SelectAll,
    Search,
    GoInbox,
    GoStarred,
    GoSent,
    GoDrafts,
    GoSnoozed,
    Preferences,
    SyncActivity,
    Shortcuts,
    CloseWindow,
    AddAccount,
    SyncNow,
    MarkAllRead,
    GoArchive,
    /// One of the Inbox's tabs, by category.
    InboxTab(u8),
    Filter(ListFilter),
    ToggleSidebar,
    Unsnooze,
    ShowOriginal,
    SenderMail,
    SelectUnread,
    SelectRead,
    SelectStarred,
    /// Save the open conversation's newest email as a `.eml` file.
    SaveAs,
    /// Print the open conversation, through the system's print dialog.
    Print,
    ZoomIn,
    ZoomOut,
    ActualSize,
    /// The manual, in the browser.
    Help,
    /// A new issue on GitHub, in the browser.
    ReportProblem,
}

/// NightPost's page on GitHub, for the Help menu.
const PROJECT_URL: &str = "https://github.com/falklandtim/NightPost";

impl Command {
    /// Its ⌘ shortcut works while typing, and over a sheet. The rest only
    /// work when the list has the keyboard.
    pub(super) fn anywhere(self) -> bool {
        matches!(
            self,
            Command::Preferences
                | Command::Search
                | Command::SyncActivity
                | Command::SyncNow
                | Command::CloseWindow
                | Command::NewMessage
                | Command::ZoomIn
                | Command::ZoomOut
                | Command::ActualSize
        )
    }
}

/// One way to give a command from the keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Press {
    /// ⌘ (Ctrl on Linux) and a key.
    Cmd(Key),
    /// ⌘ and Shift (Ctrl and Shift) and a key.
    CmdShift(Key),
    /// A character typed on its own. The text, not the key, so `#` and `?`
    /// work wherever a keyboard layout puts them.
    Type(&'static str),
    /// `g`, then this character.
    Go(&'static str),
    /// A key that types nothing, such as an arrow.
    Plain(Key),
}

impl Press {
    /// How it's written in lists, for this platform; `None` for one not
    /// worth listing.
    fn shown(self) -> Option<String> {
        let mac = cfg!(target_os = "macos");
        Some(match self {
            // + without Shift, so it's listed already.
            Press::Cmd(Key::Equals) => return None,
            Press::Cmd(k) => format!("{}{}", if mac { "⌘" } else { "Ctrl+" }, key_name(k)),
            Press::CmdShift(k) => format!("{}{}", if mac { "⌘⇧" } else { "Ctrl+Shift+" }, key_name(k)),
            Press::Type(t) => t.to_string(),
            Press::Go(t) => format!("g  {t}"),
            // What a Mac keyboard calls Delete, so it's listed already.
            Press::Plain(Key::Backspace) => return None,
            Press::Plain(k) => key_name(k).to_string(),
        })
    }
}

fn key_name(k: Key) -> &'static str {
    match k {
        Key::Comma => ",",
        Key::Plus => "+",
        Key::Minus => "-",
        Key::ArrowDown => "↓",
        Key::ArrowUp => "↑",
        k => k.name(),
    }
}

/// The headings shortcuts are listed under.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Group {
    Write,
    Act,
    Around,
    GoTo,
    Mouse,
    Composer,
}

/// A command's keys, and what the lists call it.
pub(super) struct Shortcut {
    pub group: Group,
    pub command: Command,
    pub presses: &'static [Press],
    pub what: &'static str,
}

const fn key(group: Group, command: Command, presses: &'static [Press], what: &'static str) -> Shortcut {
    Shortcut { group, command, presses, what }
}

/// Every command with a key, in the order they're listed.
pub(super) const SHORTCUTS: &[Shortcut] = &[
    key(Group::Write, Command::NewMessage, &[Press::Type("c"), Press::Cmd(Key::N)], "New message"),
    key(Group::Write, Command::Reply, &[Press::Type("r"), Press::Cmd(Key::R)], "Reply"),
    key(Group::Write, Command::ReplyAll, &[Press::Type("a"), Press::CmdShift(Key::R)], "Reply all"),
    key(Group::Write, Command::Forward, &[Press::Type("f"), Press::CmdShift(Key::F)], "Forward"),
    key(Group::Act, Command::Archive, &[Press::Type("e"), Press::Type("y")], "Done (archive)"),
    key(Group::Act, Command::Snooze, &[Press::Type("b"), Press::Type("h")], "Snooze"),
    key(Group::Act, Command::MoveTo, &[Press::Type("v")], "Move to folder"),
    key(Group::Act, Command::Label, &[Press::Type("l")], "Label (Gmail)"),
    key(Group::Act, Command::Pin, &[Press::Type("p")], "Pin to top / unpin"),
    key(Group::Act, Command::Star, &[Press::Type("s")], "Star / unstar"),
    key(Group::Act, Command::MarkUnread, &[Press::Type("u")], "Mark unread"),
    key(Group::Act, Command::Trash, &[Press::Type("#"), Press::Plain(Key::Delete), Press::Plain(Key::Backspace)], "Move to Trash"),
    key(Group::Act, Command::Spam, &[Press::Type("!")], "Report spam"),
    key(Group::Act, Command::Undo, &[Press::Cmd(Key::Z)], "Undo"),
    key(Group::Act, Command::Print, &[Press::Cmd(Key::P)], "Print"),
    key(Group::Around, Command::Next, &[Press::Type("j"), Press::Plain(Key::ArrowDown)], "Next conversation"),
    key(Group::Around, Command::Previous, &[Press::Type("k"), Press::Plain(Key::ArrowUp)], "Previous conversation"),
    key(Group::Around, Command::SelectAll, &[Press::Cmd(Key::A)], "Select all"),
    key(Group::Around, Command::Search, &[Press::Cmd(Key::F), Press::Type("/")], "Search"),
    key(Group::GoTo, Command::GoInbox, &[Press::Go("i")], "Inbox"),
    key(Group::GoTo, Command::GoStarred, &[Press::Go("s")], "Starred"),
    key(Group::GoTo, Command::GoSent, &[Press::Go("t")], "Sent"),
    key(Group::GoTo, Command::GoDrafts, &[Press::Go("d")], "Drafts"),
    key(Group::GoTo, Command::GoSnoozed, &[Press::Go("z")], "Snoozed"),
    key(Group::GoTo, Command::Preferences, &[Press::Cmd(Key::Comma)], "Preferences"),
    key(Group::GoTo, Command::SyncActivity, &[Press::CmdShift(Key::L)], "Sync activity"),
    key(Group::GoTo, Command::SyncNow, &[Press::CmdShift(Key::N)], "Sync now"),
    key(Group::Around, Command::ZoomIn, &[Press::Cmd(Key::Plus), Press::Cmd(Key::Equals)], "Zoom in"),
    key(Group::Around, Command::ZoomOut, &[Press::Cmd(Key::Minus)], "Zoom out"),
    key(Group::Around, Command::ActualSize, &[Press::Cmd(Key::Num0)], "Actual size"),
    key(Group::GoTo, Command::Shortcuts, &[Press::Type("?")], "This list"),
    key(Group::Composer, Command::CloseWindow, &[Press::Cmd(Key::W)], "Close the window (Preferences too)"),
];

/// Keys and clicks that aren't commands: they extend a selection, or
/// belong to one window. Listed with the rest; ⌘ becomes Ctrl on Linux.
const NOTES: &[(Group, &str, &str)] = &[
    (Group::Around, "Shift ↓  ↑", "Select several"),
    (Group::Around, "Esc", "Close, or clear the search or selection"),
    (Group::GoTo, "⌘1 to ⌘9", "The Inbox's tabs"),
    (Group::Mouse, "⌘-click", "Add to / remove from the selection"),
    (Group::Mouse, "Shift-click", "Select a range"),
    (Group::Composer, "⌘Return", "Send"),
    (Group::Composer, "⌘S", "Save the draft"),
    (Group::Composer, "⌘K", "Add a link"),
];

/// One group's lines for a shortcuts list: the keys, and what they do.
pub(crate) fn listed(group: Group) -> Vec<(String, &'static str)> {
    let commands = SHORTCUTS.iter().filter(|s| s.group == group).map(|s| {
        let keys: Vec<String> = s.presses.iter().filter_map(|p| p.shown()).collect();
        (keys.join(" or "), s.what)
    });
    let notes = NOTES.iter().filter(|n| n.0 == group).map(|(_, keys, what)| {
        let keys = if cfg!(target_os = "macos") { keys.to_string() } else { keys.replace("⌘-", "Ctrl-").replace('⌘', "Ctrl+") };
        (keys, *what)
    });
    commands.chain(notes).collect()
}

/// Whether ⌘⇧ with this key is a command of its own.
pub(super) fn has_shifted(k: Key) -> bool {
    command_for(Press::CmdShift(k)).is_some()
}

/// The command a key press gives, if any.
pub(super) fn command_for(press: Press) -> Option<Command> {
    SHORTCUTS.iter().find(|s| s.presses.contains(&press)).map(|s| s.command)
}

/// The command typed as `text`: on its own, or after `g`.
pub(super) fn command_typed(text: &str, after_g: bool) -> Option<Command> {
    let is = |p: &Press| match p {
        Press::Type(t) => !after_g && *t == text,
        Press::Go(t) => after_g && *t == text,
        _ => false,
    };
    SHORTCUTS.iter().find(|s| s.presses.iter().any(is)).map(|s| s.command)
}

/// One line of a menu.
pub(super) enum Entry {
    Do(Command),
    /// A line between groups.
    Line,
    /// A menu within the menu.
    Sub(&'static str, &'static [Entry]),
    /// The Inbox's tabs, which come and go, as a menu of their own.
    InboxTabs,
    /// Cut, Copy and Paste, which each system does its own way.
    Clipboard,
}

/// One menu: its title, and what's in it.
pub(super) struct Menu {
    pub title: &'static str,
    pub entries: &'static [Entry],
}

use Entry::{Clipboard, Do, InboxTabs, Line, Sub};

/// The menus, left to right. The Mac adds its own app and Window menus.
pub(super) const MENUS: &[Menu] = &[
    Menu { title: "File", entries: &[Do(Command::NewMessage), Line, Do(Command::SyncNow), Do(Command::SyncActivity), Line, Do(Command::SaveAs), Do(Command::Print), Line, Do(Command::CloseWindow)] },
    Menu {
        title: "Edit",
        entries: &[Do(Command::Undo), Line, Clipboard, Do(Command::SelectAll), Sub("Select", &[Do(Command::SelectUnread), Do(Command::SelectRead), Do(Command::SelectStarred)]), Line, Do(Command::MarkAllRead), Line, Do(Command::Search)],
    },
    Menu {
        title: "View",
        entries: &[
            Sub(
                "Go To",
                &[Do(Command::GoInbox), Do(Command::GoStarred), Do(Command::GoSnoozed), Do(Command::GoDrafts), Do(Command::GoSent), Do(Command::GoArchive)],
            ),
            InboxTabs,
            Sub(
                "Filter",
                &[
                    Do(Command::Filter(ListFilter::All)),
                    Line,
                    Do(Command::Filter(ListFilter::Unread)),
                    Do(Command::Filter(ListFilter::Starred)),
                    Do(Command::Filter(ListFilter::Pinned)),
                    Do(Command::Filter(ListFilter::Attachments)),
                ],
            ),
            Line,
            Do(Command::Next),
            Do(Command::Previous),
            Line,
            Do(Command::ToggleSidebar),
            Line,
            Do(Command::ActualSize),
            Do(Command::ZoomIn),
            Do(Command::ZoomOut),
        ],
    },
    Menu {
        title: "Message",
        entries: &[
            Do(Command::Reply),
            Do(Command::ReplyAll),
            Do(Command::Forward),
            Line,
            Do(Command::Archive),
            Do(Command::Trash),
            Do(Command::Spam),
            Line,
            Do(Command::MoveTo),
            Do(Command::Label),
            Do(Command::Snooze),
            Do(Command::Unsnooze),
            Line,
            Do(Command::MarkUnread),
            Do(Command::Star),
            Do(Command::Pin),
            Line,
            Do(Command::SenderMail),
            Do(Command::ShowOriginal),
        ],
    },
    Menu { title: "Help", entries: &[Do(Command::Help), Do(Command::Shortcuts), Line, Do(Command::SyncActivity), Do(Command::ReportProblem)] },
];

#[cfg(any(target_os = "macos", test))]
/// Every command with a menu item, once each, but for the Inbox's tabs.
pub(super) fn menu_commands() -> Vec<Command> {
    fn add(entries: &[Entry], out: &mut Vec<Command>) {
        for e in entries {
            match e {
                Do(c) if !out.contains(c) => out.push(*c),
                Sub(_, inner) => add(inner, out),
                _ => {}
            }
        }
    }
    // On the Mac these two are in the app's own menu.
    let mut out = vec![Command::Preferences, Command::AddAccount];
    MENUS.iter().for_each(|m| add(m.entries, &mut out));
    out
}

/// How a command's menu item looks now.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Look {
    pub title: String,
    pub enabled: bool,
    pub ticked: bool,
}

impl Command {
    /// Its name in a menu, before [`NightPostApp::look`] fits it to what's open.
    pub(super) fn menu_title(self) -> &'static str {
        match self {
            Command::NewMessage => "New Message",
            Command::Reply => "Reply",
            Command::ReplyAll => "Reply All",
            Command::Forward => "Forward",
            Command::Archive => "Archive",
            Command::Snooze => "Snooze…",
            Command::MoveTo => "Move to…",
            Command::Label => "Label…",
            Command::Pin => "Pin to Top",
            Command::Star => "Star",
            Command::MarkUnread => "Mark as Unread",
            Command::Trash => "Move to Trash",
            Command::Spam => "Report as Spam",
            Command::Undo => "Undo",
            Command::Next => "Next Conversation",
            Command::Previous => "Previous Conversation",
            Command::SelectAll => "Select All",
            Command::Search => "Search Mail",
            Command::GoInbox => "Inbox",
            Command::GoStarred => "Starred",
            Command::GoSent => "Sent",
            Command::GoDrafts => "Drafts",
            Command::GoSnoozed => "Snoozed",
            Command::GoArchive => "Archive",
            Command::Preferences => "Preferences…",
            Command::SyncActivity => "Sync Activity",
            Command::Shortcuts => "Keyboard Shortcuts",
            Command::CloseWindow => "Close Window",
            Command::AddAccount => "Add Account…",
            Command::SyncNow => "Sync Now",
            Command::MarkAllRead => "Mark All as Read",
            Command::InboxTab(_) => "Inbox Tab",
            Command::Filter(ListFilter::Attachments) => "With Attachments",
            Command::Filter(f) => f.label(),
            Command::ToggleSidebar => "Hide Sidebar",
            Command::Unsnooze => "Return to Inbox Now",
            Command::ShowOriginal => "Show Original",
            Command::SenderMail => "All Mail from Sender",
            Command::SelectUnread => "Unread",
            Command::SelectRead => "Read",
            Command::SelectStarred => "Starred",
            Command::SaveAs => "Save As…",
            Command::Print => "Print…",
            Command::ZoomIn => "Zoom In",
            Command::ZoomOut => "Zoom Out",
            Command::ActualSize => "Actual Size",
            Command::Help => "NightPost Help",
            Command::ReportProblem => "Report a Problem",
        }
    }

    /// Its first key, as the ☰ menus show it: egui's menus don't take the
    /// keys they show, so a letter is fine. Empty if it has none.
    pub(super) fn keys_shown(self) -> String {
        SHORTCUTS.iter().find(|s| s.command == self).and_then(|s| s.presses.first()?.shown()).unwrap_or_default()
    }

    #[cfg(any(target_os = "macos", test))]
    /// Its ⌘ shortcut for a menu: the key, and whether Shift goes with it.
    pub(super) fn menu_key(self) -> Option<(String, bool)> {
        let presses = SHORTCUTS.iter().find(|s| s.command == self)?.presses;
        presses.iter().find_map(|p| match p {
            Press::Cmd(k) => Some((key_name(*k).to_lowercase(), false)),
            Press::CmdShift(k) => Some((key_name(*k).to_lowercase(), true)),
            _ => None,
        })
    }

    #[cfg(target_os = "macos")]
    /// Acts on what the main window shows, so it means nothing while
    /// another window (a message being written) is in front.
    pub(super) fn needs_main_window(self) -> bool {
        !matches!(
            self,
            Command::NewMessage
                | Command::SyncNow
                | Command::SyncActivity
                | Command::Preferences
                | Command::AddAccount
                | Command::Shortcuts
                | Command::GoInbox
                | Command::GoStarred
                | Command::GoSent
                | Command::GoDrafts
                | Command::GoSnoozed
                | Command::GoArchive
                | Command::Help
                | Command::ReportProblem
        )
    }
}

impl NightPostApp {
    /// How `command`'s menu item looks now: its name, whether it can be
    /// chosen, and its tick. `typing`: a text field has the keyboard.
    pub(super) fn look(&self, typing: bool, command: Command) -> Look {
        let any_window = matches!(command, Command::Preferences | Command::AddAccount | Command::CloseWindow);
        // A sheet covers the list: what's behind it stays as it is.
        let covered = self.setup.is_some() || self.activity.is_some() || self.show_keys || self.new_tab.is_some() || self.folder_dialog.is_some() || self.risky_open.is_some();
        let sheet = matches!(command, Command::Shortcuts | Command::SyncActivity | Command::Help | Command::ReportProblem | Command::ZoomIn | Command::ZoomOut | Command::ActualSize);
        let enabled = match command {
            // While typing, these keys belong to the text.
            Command::Undo | Command::SelectAll if typing => false,
            Command::Undo => !self.undo.is_empty(),
            Command::SelectAll => !self.rows.is_empty(),
            _ => self.can(command),
        };
        let title = match command {
            Command::Star if self.multi() && self.target_rows().iter().all(|t| t.starred) => "Unstar",
            Command::Star if self.open.as_ref().is_some_and(|o| o.messages.iter().any(|m| m.starred)) => "Unstar",
            Command::Pin if self.can(command) && self.target_rows().iter().all(|t| t.pinned) => "Unpin",
            Command::MarkUnread if self.multi() && self.target_rows().iter().any(|t| t.unread) => "Mark as Read",
            Command::ToggleSidebar if !self.show_sidebar => "Show Sidebar",
            Command::InboxTab(c) => self.tabs.iter().find(|(x, _, _)| *x == c).map(|(_, name, _)| name.as_str()).unwrap_or_default(),
            _ => command.menu_title(),
        };
        let at = |r: FolderRole| self.selection == Selection::Unified(r);
        let ticked = match command {
            Command::Filter(f) => self.filter == f,
            Command::InboxTab(c) => self.tabs_shown() && self.category == c,
            Command::GoInbox => at(FolderRole::Inbox),
            Command::GoStarred => at(FolderRole::Starred),
            Command::GoSent => at(FolderRole::Sent),
            Command::GoDrafts => at(FolderRole::Drafts),
            Command::GoArchive => at(FolderRole::Archive),
            Command::GoSnoozed => self.selection == Selection::Snoozed,
            _ => false,
        };
        // With no accounts there's only the welcome page.
        let ready = any_window || (!self.accounts.is_empty() && (!covered || sheet));
        Look { title: title.to_string(), enabled: enabled && ready, ticked }
    }

    /// Whether `command` has something to act on now. Undo always does:
    /// with nothing to take back, it says so.
    pub(super) fn can(&self, command: Command) -> bool {
        match command {
            Command::Reply | Command::ReplyAll | Command::Forward => self.open.is_some(),
            Command::Archive | Command::Trash | Command::Spam | Command::Star | Command::Pin | Command::MarkUnread | Command::Snooze => self.open.is_some() || self.multi(),
            // Folders belong to one account, so the selection must too.
            Command::MoveTo => self.targets_account().is_some(),
            Command::Label => self.targets_account().and_then(|a| self.accounts.iter().find(|x| x.id == a)).is_some_and(|a| a.is_gmail()),
            // The Add Account window has the keyboard.
            Command::Search | Command::SyncActivity => self.setup.is_none(),
            // The panels inside the main window; others close themselves.
            Command::CloseWindow => self.prefs.is_some() || self.setup.is_some(),
            Command::SyncNow => !self.syncing,
            Command::MarkAllRead => self.rows.iter().any(|r| r.t.unread),
            Command::Unsnooze => self.open.as_ref().is_some_and(|o| o.snoozed_until.is_some()),
            Command::ShowOriginal | Command::SaveAs | Command::Print => self.open.is_some(),
            Command::SenderMail => self.open_sender().is_some(),
            _ => true,
        }
    }

    /// Do `command`, or nothing if it can't act now ([`Self::can`]).
    pub(super) fn run(&mut self, ctx: &egui::Context, command: Command) {
        if !self.can(command) {
            return;
        }
        // The toolbar's pop-ups open when it next draws and finds this set.
        let open_popup = |id: &'static str| ctx.memory_mut(|m| m.data.insert_temp(egui::Id::new(id), true));
        match command {
            Command::NewMessage => self.compose_new(),
            Command::Reply => self.compose_reply(0),
            Command::ReplyAll => self.compose_reply(1),
            Command::Forward => self.compose_reply(2),
            Command::Archive => self.act_move(FolderRole::Archive),
            Command::Trash => self.act_move(FolderRole::Trash),
            Command::Spam => self.act_move(FolderRole::Spam),
            Command::Snooze => open_popup("snooze_open"),
            Command::MoveTo => open_popup("picker_open_move"),
            Command::Label => open_popup("picker_open_label"),
            Command::Pin => self.act_pin(),
            Command::Star => self.act_star(),
            Command::MarkUnread => self.act_unread(),
            Command::Undo => self.undo_last(),
            Command::Next => self.move_selection(1),
            Command::Previous => self.move_selection(-1),
            Command::SelectAll => self.select_all(),
            Command::Search => self.focus_search = true,
            Command::GoInbox => self.set_selection(Selection::Unified(FolderRole::Inbox)),
            Command::GoStarred => self.set_selection(Selection::Unified(FolderRole::Starred)),
            Command::GoSent => self.set_selection(Selection::Unified(FolderRole::Sent)),
            Command::GoDrafts => self.set_selection(Selection::Unified(FolderRole::Drafts)),
            Command::GoSnoozed => self.set_selection(Selection::Snoozed),
            Command::Preferences => self.prefs = Some(Prefs::new(Tab::Appearance)),
            Command::SyncActivity => self.toggle_activity(None),
            Command::Shortcuts => self.show_keys = !self.show_keys,
            // The frontmost first: Preferences, then Add Account.
            Command::CloseWindow if self.prefs.is_some() => self.prefs = None,
            Command::CloseWindow => self.setup = None,
            Command::AddAccount => self.setup = Some(AccountSetup::default()),
            Command::SyncNow => self.sync_now(),
            Command::MarkAllRead => self.mark_all_read(),
            Command::GoArchive => self.set_selection(Selection::Unified(FolderRole::Archive)),
            Command::InboxTab(c) => {
                if !self.tabs_shown() {
                    self.set_selection(Selection::Unified(FolderRole::Inbox));
                }
                self.show_tab(c);
            }
            Command::Filter(f) => self.show_filter(f),
            Command::ToggleSidebar => self.show_sidebar = !self.show_sidebar,
            Command::Unsnooze => self.act_unsnooze(),
            Command::ShowOriginal => self.show_original(),
            Command::SaveAs => self.save_original_as(),
            Command::Print => self.print_open(),
            Command::SelectUnread => self.select_where("unread", |t| t.unread),
            Command::SelectRead => self.select_where("read", |t| !t.unread),
            Command::SelectStarred => self.select_where("starred", |t| t.starred),
            Command::ZoomIn => egui::gui_zoom::zoom_in(ctx),
            Command::ZoomOut => egui::gui_zoom::zoom_out(ctx),
            Command::ActualSize => ctx.set_zoom_factor(1.0),
            Command::Help => ctx.open_url(egui::OpenUrl::new_tab(format!("{PROJECT_URL}/tree/main/docs/manual"))),
            Command::ReportProblem => ctx.open_url(egui::OpenUrl::new_tab(format!("{PROJECT_URL}/issues/new"))),
            Command::SenderMail => {
                if let Some(email) = self.open_sender() {
                    self.show_sender(&email);
                }
            }
        }
    }

    /// The newest sender in the open conversation who isn't you.
    fn open_sender(&self) -> Option<String> {
        self.open.as_ref()?;
        self.target_rows().first().and_then(|t| self.other_sender(t))
    }
}

#[cfg(test)]
mod tests {
    use super::super::ui_tests::{harness, save};
    use super::*;

    /// No key gives two commands, or the second could never be reached.
    #[test]
    fn each_key_gives_one_command() {
        let all: Vec<Press> = SHORTCUTS.iter().flat_map(|s| s.presses.iter().copied()).collect();
        for (i, p) in all.iter().enumerate() {
            assert!(!all[..i].contains(p), "{p:?} is listed twice");
        }
        // "g" starts "g i", so it can't be a command itself.
        assert_eq!(command_typed("g", false), None);
    }

    /// The manual's table lists every key NightPost answers to.
    #[test]
    fn the_manual_lists_every_key() {
        let manual = include_str!("../../../../docs/manual/shortcuts.md");
        for s in SHORTCUTS {
            for p in s.presses.iter().filter(|p| p.shown().is_some()) {
                let written = match p {
                    Press::Cmd(k) => format!("⌘ {}", key_name(*k)),
                    Press::CmdShift(k) => format!("⌘ Shift {}", key_name(*k)),
                    Press::Type(t) => format!("`{t}`"),
                    Press::Go(t) => format!("`g` then `{t}`"),
                    Press::Plain(k) => key_name(*k).to_string(),
                };
                let in_keys = |l: &str| l.split('|').nth(1).is_some_and(|keys| keys.contains(&written));
                assert!(manual.lines().any(in_keys), "{written} ({}) isn't in the manual", s.what);
            }
        }
    }

    /// Every command runs without a panic, with nothing open, with a
    /// conversation open, and with several selected. One app for each, put
    /// back between commands: an app's threads and files outlast it, and
    /// one per command and state used up Linux's 1,024 open files.
    #[test]
    fn every_command_runs() {
        for state in ["nothing open", "one open", "several selected"] {
            let mut h = harness(theme::MOONLIT_LIGHT);
            for command in SHORTCUTS.iter().map(|s| s.command).chain(menu_commands()) {
                // With one open these ask where to save or how to print, and
                // wait for an answer.
                if matches!(command, Command::SaveAs | Command::Print) && state == "one open" {
                    continue;
                }
                egui::Popup::close_all(&h.ctx);
                let app = h.state_mut();
                (app.prefs, app.setup, app.activity, app.show_keys) = (None, None, None, false);
                app.composers.clear();
                app.filter = ListFilter::All;
                app.category = ALL_TAB;
                app.set_selection(Selection::Unified(FolderRole::Inbox));
                h.run_steps(2);
                // Archive, Trash and Spam use the demo mail up.
                if h.state().rows.len() < 2 {
                    h = harness(theme::MOONLIT_LIGHT);
                    h.run_steps(2);
                }
                let app = h.state_mut();
                match state {
                    "one open" => app.select(0),
                    "several selected" => {
                        app.marked = (0..2).filter_map(|i| app.row_key(i)).collect();
                        app.marks_changed();
                    }
                    _ => {}
                }
                let ctx = h.ctx.clone();
                h.state_mut().run(&ctx, command);
                h.run_steps(3);
            }
        }
    }

    /// The ? sheet fits the smallest window NightPost allows (it scrolls).
    #[test]
    fn the_sheet_fits_a_small_window() {
        use egui_kittest::kittest::Queryable;
        let mut h = harness(theme::MOONLIT_LIGHT);
        h.set_size(egui::vec2(900.0, 560.0));
        h.state_mut().show_keys = true;
        h.run_steps(4);
        save(&mut h, "keyboard-shortcuts-small");
        assert!(h.get_by_label("Done").rect().top() >= 0.0);
        assert!(h.get_by_label("Write").rect().top() > 0.0);
    }

    /// Preferences → Shortcuts lists every group, mouse and composer too.
    #[test]
    fn preferences_list_the_shortcuts() {
        use egui_kittest::kittest::Queryable;
        let mut h = harness(theme::MOONLIT_LIGHT);
        h.state_mut().prefs = Some(Prefs::new(Tab::Shortcuts));
        h.run_steps(4);
        save(&mut h, "prefs-shortcuts");
        h.get_by_label("Add to / remove from the selection");
    }

    /// Every command with a key can be found in the menus too, and no
    /// two menu items share a shortcut.
    #[test]
    fn the_menus_have_every_command() {
        let menus = menu_commands();
        for s in SHORTCUTS {
            assert!(menus.contains(&s.command), "{:?} has a key but no menu item", s.command);
        }
        let keys: Vec<_> = menus.iter().filter_map(|c| c.menu_key()).collect();
        for (i, k) in keys.iter().enumerate() {
            assert!(!keys[..i].contains(k), "{k:?} is on two items");
        }
        assert_eq!(Command::SyncActivity.menu_key(), Some(("l".into(), true)));
        assert_eq!(Command::Preferences.menu_key(), Some((",".into(), false)));
        assert_eq!(Command::Reply.menu_key(), Some(("r".into(), false)));
        assert_eq!(Command::Archive.menu_key(), None, "a menu can't take a letter you might type");
    }

    /// ⌘⇧R and ⌘⇧F are their own commands, not ⌘R and ⌘F with a stray
    /// Shift; ⌘ and a number shows that Inbox tab.
    #[test]
    fn command_keys_and_shift() {
        let mut h = harness(theme::MOONLIT_LIGHT);
        h.state_mut().select(0);
        h.run_steps(2);
        let shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        h.key_press_modifiers(shift, Key::F);
        h.run_steps(2);
        assert_eq!(h.state().composers.len(), 1, "forwarded");
        assert!(!h.ctx.wants_keyboard_input() || !h.state().focus_search, "and didn't search");
        h.state_mut().composers.clear();
        h.run_steps(2);
        for (modifiers, title) in [(egui::Modifiers::COMMAND, "Reply"), (shift, "Reply All")] {
            h.key_press_modifiers(modifiers, Key::R);
            h.run_steps(2);
            assert_eq!(h.state().composers.iter().map(|c| c.title.clone()).collect::<Vec<_>>(), [title]);
            h.state_mut().composers.clear();
            h.run_steps(2);
        }
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Num3);
        h.run_steps(2);
        assert_eq!(h.state().category, h.state().tabs[2].0);
        assert_ne!(h.state().category, ALL_TAB);
    }

    /// Edit ▸ Select marks the rows in that state.
    #[test]
    fn select_by_state() {
        let mut h = harness(theme::MOONLIT_LIGHT);
        h.run_steps(2);
        let ctx = h.ctx.clone();
        h.state_mut().run(&ctx, Command::SelectUnread);
        let unread = h.state().rows.iter().filter(|r| r.t.unread).count();
        assert!(unread > 1);
        assert_eq!(h.state().marked.len(), unread);
        assert!(h.state().target_rows().iter().all(|t| t.unread));
    }

    /// Menu items grey out, change name and carry ticks with what's open.
    #[test]
    fn menu_items_follow_the_window() {
        let mut h = harness(theme::MOONLIT_LIGHT);
        h.run_steps(2);
        let look = |h: &egui_kittest::Harness<'static, NightPostApp>, c| h.state().look(h.ctx.wants_keyboard_input(), c);
        assert!(!look(&h, Command::Reply).enabled && !look(&h, Command::Undo).enabled);
        assert!(look(&h, Command::GoInbox).ticked && look(&h, Command::InboxTab(ALL_TAB)).ticked);
        h.state_mut().select(0);
        assert!(look(&h, Command::Reply).enabled);
        assert_eq!(look(&h, Command::Pin).title, "Pin to Top");
        let ctx = h.ctx.clone();
        h.state_mut().run(&ctx, Command::Pin);
        assert_eq!(look(&h, Command::Pin).title, "Unpin");
        assert!(look(&h, Command::Undo).enabled);
        // While typing in the search box, undo belongs to the text.
        h.state_mut().run(&ctx, Command::Search);
        h.run_steps(3);
        assert!(!look(&h, Command::Undo).enabled && !look(&h, Command::SelectAll).enabled);
        h.key_press(Key::Escape);
        h.run_steps(2);
        h.state_mut().run(&ctx, Command::Filter(ListFilter::Unread));
        assert!(look(&h, Command::Filter(ListFilter::Unread)).ticked && !look(&h, Command::Filter(ListFilter::All)).ticked);
        // From another mailbox, a tab goes back to the Inbox first.
        h.state_mut().run(&ctx, Command::GoSent);
        assert!(!look(&h, Command::InboxTab(ALL_TAB)).ticked);
        h.state_mut().run(&ctx, Command::InboxTab(nightpost_core::category::PROMOTIONS));
        assert!(look(&h, Command::GoInbox).ticked && look(&h, Command::InboxTab(nightpost_core::category::PROMOTIONS)).ticked);
        // Behind a sheet, the list's commands wait.
        h.state_mut().run(&ctx, Command::Shortcuts);
        assert!(!look(&h, Command::GoSent).enabled && look(&h, Command::Shortcuts).enabled);
    }

    /// Commands that need a conversation wait for one; Label needs Gmail.
    #[test]
    fn commands_know_when_they_can_act() {
        let mut h = harness(theme::MOONLIT_LIGHT);
        h.run_steps(2);
        for c in [Command::Reply, Command::Archive, Command::MoveTo, Command::Label, Command::Snooze] {
            assert!(!h.state().can(c), "{c:?} with nothing open");
        }
        for i in 0..h.state().rows.len() {
            h.state_mut().select(i);
            let app = h.state();
            let account = app.rows[i].t.account_id;
            let gmail = app.accounts.iter().find(|a| a.id == account).unwrap().is_gmail();
            assert!(app.can(Command::Reply) && app.can(Command::Archive) && app.can(Command::MoveTo));
            assert_eq!(app.can(Command::Label), gmail);
        }
        h.state_mut().select_all();
        assert!(!h.state().can(Command::Reply), "no replying to several at once");
        assert!(h.state().can(Command::Archive));
    }

    /// `g` waits for the next letter, however many frames go by between
    /// them. It used to be forgotten on the very next frame, so `g i` did
    /// nothing unless both came in at once.
    #[test]
    fn g_waits_for_the_next_letter() {
        let mut h = harness(theme::MOONLIT_LIGHT);
        h.run_steps(3);
        h.event(egui::Event::Text("g".into()));
        h.run_steps(4);
        h.event(egui::Event::Text("z".into()));
        h.run_steps(2);
        assert_eq!(h.state().selection, Selection::Snoozed);
        // Too late: the letter is a command of its own again.
        h.state_mut().pending_g = Instant::now().checked_sub(Duration::from_secs(5));
        h.event(egui::Event::Text("?".into()));
        h.run_steps(2);
        assert!(h.state().show_keys);
    }
}
