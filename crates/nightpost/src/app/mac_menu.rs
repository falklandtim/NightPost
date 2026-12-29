//! The Mac's menu bar, built from the shared list in `commands`
//! ([`MENUS`]) plus the parts only a Mac has: the NightPost and Window
//! menus, and Cut, Copy and Paste.
//!
//! Design:
//! - Each item carries its command's number in its `tag`. Choosing one puts
//!   the command in a queue, which the app empties at the start of its next
//!   frame: AppKit may call at any time, and the app's state isn't ours then.
//! - Before showing an item, or trying its key, AppKit asks whether it can
//!   act ([`Target`]'s `validateMenuItem:`). The answer comes from the
//!   [`Look`]s the app left after its last frame. An item that can't act
//!   doesn't take its key, so egui still sees it: that's how ⌘Z and ⌘A stay
//!   with a text field while you type in it.
//! - Cut, Copy and Paste are AppKit's own actions, sent to whatever has the
//!   keyboard. WebKit's windows need them; egui handles those keys itself.
//! - With another window in front (a message being written), Undo, Select
//!   All and Close Window go to that window instead.
//!
//! Everything here runs on the main thread (AppKit's rule).

use super::commands::{menu_commands, Entry, Look, MENUS};
use super::*;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, Sel};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSMenu, NSMenuItem, NSView};
use objc2_foundation::NSString;
use std::cell::RefCell;

/// The tag of an Inbox tab's item is this plus its category: tabs come and
/// go, so they aren't in the numbered list.
const TAB_TAGS: isize = 1000;

/// What the menu bar knows between frames.
struct Bar {
    ctx: egui::Context,
    target: Retained<Target>,
    /// An item's tag is its command's place in here.
    commands: Vec<Command>,
    /// How each command's item looks, as of the last frame.
    looks: Vec<(Command, Look)>,
    /// The main window has the keyboard (not a composer, say).
    main_in_front: bool,
    /// The View ▸ Inbox Tab menu, and the tabs it was last filled with.
    tab_menu: Retained<NSMenu>,
    tabs: Vec<(u8, String)>,
    /// Chosen since the last frame.
    chosen: Vec<Command>,
}

thread_local! {
    static BAR: RefCell<Option<Bar>> = const { RefCell::new(None) };
}

/// Run `f` on the menu bar, if it's been installed and isn't in use.
fn with_bar<T>(f: impl FnOnce(&mut Bar) -> T) -> Option<T> {
    BAR.with(|b| b.try_borrow_mut().ok()?.as_mut().map(f))
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; both methods have
    // the signatures AppKit expects of a menu item's target.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NightPostMenuTarget"]
    /// Receives every NightPost menu item.
    struct Target;

    impl Target {
        #[unsafe(method(runCommand:))]
        fn run_command(&self, item: &NSMenuItem) {
            let Some((command, main)) = with_bar(|b| Some((b.command(item.tag())?, b.main_in_front))).flatten() else { return };
            if let Some(action) = system_action(command, main, self.mtm()) {
                // SAFETY: a standard action, which takes the sender.
                unsafe { NSApplication::sharedApplication(self.mtm()).sendAction_to_from(action, None, Some(item)) };
                return;
            }
            with_bar(|b| {
                b.chosen.push(command);
                b.ctx.request_repaint();
            });
        }

        /// Whether the item can act now; also brings its name and tick up
        /// to date, as AppKit is about to show it.
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> Bool {
            let found = with_bar(|b| {
                let command = b.command(item.tag())?;
                let look = b.looks.iter().find(|(c, _)| *c == command).map(|(_, l)| l.clone())?;
                Some((command, look, b.main_in_front))
            });
            let Some((command, look, main)) = found.flatten() else { return Bool::NO };
            item.setTitle(&NSString::from_str(&look.title));
            item.setState(if look.ticked { NSControlStateValueOn } else { NSControlStateValueOff });
            Bool::new(match system_action(command, main, self.mtm()) {
                // SAFETY: a valid selector; the answer is only tested.
                Some(action) => unsafe { NSApplication::sharedApplication(self.mtm()).targetForAction(action) }.is_some(),
                None => look.enabled && (main || !command.needs_main_window()),
            })
        }
    }
);

impl Bar {
    fn command(&self, tag: isize) -> Option<Command> {
        if tag >= TAB_TAGS {
            return u8::try_from(tag - TAB_TAGS).ok().map(Command::InboxTab);
        }
        usize::try_from(tag).ok().and_then(|i| self.commands.get(i).copied())
    }

    /// The tabs changed (one was added, say): fill their menu again.
    fn fill_tabs(&mut self, tabs: Vec<(u8, String)>, mtm: MainThreadMarker) {
        self.tab_menu.removeAllItems();
        for (i, (c, name)) in tabs.iter().enumerate() {
            let item = command_item(mtm, &self.target, Command::InboxTab(*c), name, TAB_TAGS + isize::from(*c));
            // ⌘1 to ⌘9, as in `handle_keys`.
            if i < 9 {
                item.setKeyEquivalent(&NSString::from_str(&(i + 1).to_string()));
            }
            self.tab_menu.addItem(&item);
        }
        self.tabs = tabs;
    }
}

/// The window in front's own action for `command`, where it has one that
/// should be used rather than the app's: in any window but the main one, and
/// for Select All while the open email (a web view) has the keyboard, which
/// selects its text.
fn system_action(command: Command, main_in_front: bool, mtm: MainThreadMarker) -> Option<Sel> {
    match command {
        Command::Undo if !main_in_front => Some(sel!(undo:)),
        Command::SelectAll if !main_in_front || email_has_keyboard(mtm) => Some(sel!(selectAll:)),
        Command::CloseWindow if !main_in_front => Some(sel!(performClose:)),
        _ => None,
    }
}

/// Whether the keyboard is in the reading pane's web view, or part of it.
fn email_has_keyboard(mtm: MainThreadMarker) -> bool {
    let Some(first) = NSApplication::sharedApplication(mtm).keyWindow().and_then(|w| w.firstResponder()) else { return false };
    let mut view = first.downcast::<NSView>().ok();
    while let Some(v) = view {
        if v.downcast_ref::<crate::mac_web::WebView>().is_some() {
            return true;
        }
        // SAFETY: a live view's parent, on the main thread.
        view = unsafe { v.superview() };
    }
    false
}

/// An item for one of NightPost's commands, with its ⌘ shortcut if it has
/// one. Single keys such as `r` aren't shown: a menu that took them would
/// stop you typing them.
fn command_item(mtm: MainThreadMarker, target: &Target, command: Command, title: &str, tag: isize) -> Retained<NSMenuItem> {
    let (key, mask) = command.menu_key().unwrap_or_default();
    let item = system_item(mtm, title, sel!(runCommand:), &key);
    if mask {
        item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    }
    item.setTag(tag);
    // SAFETY: the target outlives the menu (both live as long as the app).
    unsafe { item.setTarget(Some(target)) };
    item
}

/// An item for one of AppKit's own actions, sent to whatever has the keyboard.
fn system_item(mtm: MainThreadMarker, title: &str, action: Sel, key: &str) -> Retained<NSMenuItem> {
    // SAFETY: every action used takes the sender, as a menu item's must.
    unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(action), &NSString::from_str(key)) }
}

fn submenu(mtm: MainThreadMarker, parent: &NSMenu, title: &str) -> Retained<NSMenu> {
    let title = NSString::from_str(title);
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
    let top = NSMenuItem::new(mtm);
    top.setTitle(&title);
    top.setSubmenu(Some(&menu));
    parent.addItem(&top);
    menu
}

/// What's needed while the menus are being built.
struct Builder<'a> {
    mtm: MainThreadMarker,
    target: &'a Target,
    commands: &'a [Command],
    tab_menu: Option<Retained<NSMenu>>,
}

impl Builder<'_> {
    fn item(&self, command: Command) -> Retained<NSMenuItem> {
        let tag = self.commands.iter().position(|c| *c == command).and_then(|i| isize::try_from(i).ok()).unwrap_or(-1);
        command_item(self.mtm, self.target, command, command.menu_title(), tag)
    }

    fn fill(&mut self, menu: &NSMenu, entries: &[Entry]) {
        for e in entries {
            match e {
                Entry::Do(c) => menu.addItem(&self.item(*c)),
                Entry::Line => menu.addItem(&NSMenuItem::separatorItem(self.mtm)),
                Entry::Sub(title, inner) => {
                    let sub = submenu(self.mtm, menu, title);
                    self.fill(&sub, inner);
                }
                Entry::InboxTabs => self.tab_menu = Some(submenu(self.mtm, menu, "Inbox Tab")),
                Entry::Clipboard => {
                    for (title, action, key) in [("Cut", sel!(cut:), "x"), ("Copy", sel!(copy:), "c"), ("Paste", sel!(paste:), "v")] {
                        menu.addItem(&system_item(self.mtm, title, action, key));
                    }
                }
            }
        }
    }
}

/// Put NightPost's menus in the menu bar, beside the app menu `winit` makes
/// (About, Services, Hide, Quit). Call once, after the app has started.
pub(super) fn install(ctx: &egui::Context) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if with_bar(|_| ()).is_some() {
        return;
    }
    let app = NSApplication::sharedApplication(mtm);
    let main = app.mainMenu().unwrap_or_else(|| {
        let m = NSMenu::new(mtm);
        app.setMainMenu(Some(&m));
        m
    });
    // SAFETY: NSObject's plain initialiser.
    let target: Retained<Target> = unsafe { msg_send![Target::alloc(mtm), init] };
    let commands = menu_commands();
    let mut b = Builder { mtm, target: &target, commands: &commands, tab_menu: None };
    // Preferences goes after About and its line, as in every Mac app.
    if let Some(first) = main.itemAtIndex(0).and_then(|i| i.submenu()) {
        let at = first.numberOfItems().min(2);
        first.insertItem_atIndex(&b.item(Command::Preferences), at);
        first.insertItem_atIndex(&b.item(Command::AddAccount), at + 1);
        first.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), at + 2);
    }
    for m in MENUS {
        if m.title == "Help" {
            let window = submenu(mtm, &main, "Window");
            window.addItem(&system_item(mtm, "Minimize", sel!(performMiniaturize:), "m"));
            window.addItem(&system_item(mtm, "Zoom", sel!(performZoom:), ""));
            window.addItem(&NSMenuItem::separatorItem(mtm));
            window.addItem(&system_item(mtm, "Bring All to Front", sel!(arrangeInFront:), ""));
            // AppKit lists the open windows at the end of it.
            app.setWindowsMenu(Some(&window));
        }
        let menu = submenu(mtm, &main, m.title);
        b.fill(&menu, m.entries);
        match m.title {
            "View" => {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                let full = system_item(mtm, "Enter Full Screen", sel!(toggleFullScreen:), "f");
                full.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Control);
                menu.addItem(&full);
            }
            // Gives it the search box that finds menu items.
            "Help" => app.setHelpMenu(Some(&menu)),
            _ => {}
        }
    }
    let tab_menu = b.tab_menu.take().unwrap_or_else(|| NSMenu::new(mtm));
    let bar = Bar { ctx: ctx.clone(), target, commands, looks: vec![], main_in_front: true, tab_menu, tabs: vec![], chosen: vec![] };
    BAR.with(|b| *b.borrow_mut() = Some(bar));
}

impl NightPostApp {
    /// Each frame: do what was chosen in the menus, and leave them this
    /// frame's state. Does nothing until [`install`] has run.
    pub(super) fn menu_bar(&mut self, ctx: &egui::Context) {
        let Some(chosen) = with_bar(|b| std::mem::take(&mut b.chosen)) else { return };
        let in_front = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        for command in chosen {
            // Chosen from a composer: what it shows is in the main window.
            if !in_front && command != Command::NewMessage && command != Command::SyncNow {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            self.run(ctx, command);
        }
        let tabs: Vec<(u8, String)> = self.tabs.iter().map(|(c, name, _)| (*c, name.clone())).collect();
        let all = menu_commands().into_iter().chain(tabs.iter().map(|(c, _)| Command::InboxTab(*c)));
        let looks = all.map(|c| (c, self.look(ctx.wants_keyboard_input(), c))).collect();
        with_bar(|b| {
            b.looks = looks;
            b.main_in_front = in_front;
            if b.tabs != tabs {
                if let Some(mtm) = MainThreadMarker::new() {
                    b.fill_tabs(tabs, mtm);
                }
            }
        });
    }
}
