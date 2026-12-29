//! The ☰ button on Linux: the same menus as the Mac's menu bar
//! ([`MENUS`]), drawn by egui. Hyprland has no menu bar, and KDE's only
//! serves Qt and GTK apps, so they sit behind one button, as in GNOME's apps
//! (Tim's choice, 2026-12-30). F10 opens it, also as in GNOME.
//!
//! What's chosen is done once the menu has closed, not at once: Move,
//! Label and Snooze open a pop-up of their own, which the closing menu
//! would otherwise take with it.
//!
//! It's built on every system so its tests run on the Mac too, but shown
//! only where `menu_button` is set.

use super::commands::{Entry, MENUS};
use super::*;

/// The room the button takes at the left of the toolbar.
pub(super) const MENU_BUTTON_W: f32 = 36.0;
/// How wide the menus are, so the shortcuts line up.
const MENU_W: f32 = 230.0;

/// What a menu item asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Choice {
    Do(Command),
    /// Close the window, which ends NightPost as its close button does.
    Quit,
}

impl NightPostApp {
    /// The button and, while it's open, its menus.
    pub(super) fn menu_button(&mut self, ui: &mut egui::Ui, col: &Colors) {
        let fg = style::blend(col.toolbar_text, col.toolbar, 0.7);
        let button = icons::bare(ui, Icon::Menu, "Menu (F10)", fg, col.toolbar);
        button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Menu"));
        let popup = egui::Popup::menu(&button);
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::F10)) {
            // From a text field too: the menu needs the arrow keys.
            ui.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id)
                }
            });
            egui::Popup::toggle_id(ui.ctx(), popup.get_id());
        }
        let mut chosen = None;
        popup.show(|ui| {
            ui.set_min_width(150.0);
            for m in MENUS {
                ui.menu_button(m.title, |ui| {
                    ui.set_min_width(MENU_W);
                    self.menu_entries(ui, m.entries, &mut chosen);
                    if m.title == "File" {
                        ui.separator();
                        // The Mac has these in its app menu.
                        for c in [Command::Preferences, Command::AddAccount] {
                            self.menu_item(ui, c, &mut chosen);
                        }
                        ui.separator();
                        if ui.add(egui::Button::new("Quit").shortcut_text("Ctrl+Q").min_size(egui::vec2(MENU_W, 0.0))).clicked() {
                            chosen = Some(Choice::Quit);
                        }
                    }
                });
            }
        });
        if chosen.is_some() {
            self.menu_choice = chosen;
            egui::Popup::close_all(ui.ctx());
            ui.ctx().request_repaint();
        }
    }

    fn menu_entries(&self, ui: &mut egui::Ui, entries: &[Entry], chosen: &mut Option<Choice>) {
        for e in entries {
            match e {
                Entry::Do(c) => self.menu_item(ui, *c, chosen),
                Entry::Line => {
                    ui.separator();
                }
                Entry::Sub(title, inner) => {
                    ui.menu_button(*title, |ui| {
                        ui.set_min_width(MENU_W);
                        self.menu_entries(ui, inner, chosen);
                    });
                }
                Entry::InboxTabs => {
                    ui.menu_button("Inbox Tab", |ui| {
                        ui.set_min_width(MENU_W);
                        for (c, _, _) in &self.tabs {
                            self.menu_item(ui, Command::InboxTab(*c), chosen);
                        }
                    });
                }
                // Clicking the button takes the keyboard from the text being
                // edited, so these would have nothing to act on.
                Entry::Clipboard => {}
            }
        }
    }

    fn menu_item(&self, ui: &mut egui::Ui, command: Command, chosen: &mut Option<Choice>) {
        // Not typing: opening the menu ended that.
        let look = self.look(false, command);
        let title = if look.ticked { format!("✓ {}", look.title) } else { look.title };
        let item = egui::Button::new(title).shortcut_text(command.keys_shown()).min_size(egui::vec2(MENU_W, 0.0));
        if ui.add_enabled(look.enabled, item).clicked() {
            *chosen = Some(Choice::Do(command));
        }
    }

    /// Each frame: do what was chosen, once the menu has gone; and Ctrl+Q.
    pub(super) fn menu_chosen(&mut self, ctx: &egui::Context) {
        if !self.menu_button {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Q)) {
            self.menu_choice = Some(Choice::Quit);
        }
        if egui::Popup::is_any_open(ctx) {
            return;
        }
        match self.menu_choice.take() {
            Some(Choice::Do(command)) => self.run(ctx, command),
            Some(Choice::Quit) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ui_tests::{harness, save};
    use super::*;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    fn with_menu(theme: &str) -> Harness<'static, NightPostApp> {
        let mut h = harness(theme);
        h.state_mut().menu_button = true;
        h.run_steps(3);
        h
    }

    fn click(h: &mut Harness<'static, NightPostApp>, label: &str) {
        h.get_by_label(label).click();
        h.run_steps(4);
    }

    /// For a menu in the menu: egui adds its arrow to the label.
    fn click_containing(h: &mut Harness<'static, NightPostApp>, label: &str) {
        h.get_by_label_contains(label).click();
        h.run_steps(4);
    }

    /// ☰, Message, Pin to Top pins the open conversation; the menu closes.
    #[test]
    fn the_menu_runs_commands() {
        for (name, th) in [("light", theme::MOONLIT_LIGHT), ("dark", theme::MOONLIT_DARK)] {
            let mut h = with_menu(th);
            h.state_mut().select(0);
            h.run_steps(2);
            click(&mut h, "Menu");
            click_containing(&mut h, "Message");
            save(&mut h, &format!("menu-button-{name}"));
            h.get_by_label_contains("Pin to Top").click();
            h.run_steps(5);
            assert!(!egui::Popup::is_any_open(&h.ctx), "the menu closed");
            assert!(h.state().open.is_some());
            let (a, k) = h.state().current().unwrap();
            assert!(h.state().store.is_pinned(a, &k).unwrap());
        }
    }

    /// Move to… opens the folder list, which the closing menu leaves open.
    #[test]
    fn a_choice_can_open_a_popup() {
        let mut h = with_menu(theme::MOONLIT_LIGHT);
        h.state_mut().select(0);
        h.run_steps(2);
        click(&mut h, "Menu");
        click_containing(&mut h, "Message");
        h.get_by_label_contains("Move to…").click();
        h.run_steps(6);
        assert!(egui::Popup::is_any_open(&h.ctx), "the folder list is open");
        save(&mut h, "menu-button-move");
    }

    /// F10 opens and closes it, from the search box too.
    #[test]
    fn f10_opens_the_menu() {
        let mut h = with_menu(theme::MOONLIT_LIGHT);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::F);
        h.run_steps(3);
        h.key_press(Key::F10);
        h.run_steps(3);
        assert!(egui::Popup::is_any_open(&h.ctx));
        h.key_press(Key::F10);
        h.run_steps(3);
        assert!(!egui::Popup::is_any_open(&h.ctx));
    }

    /// The Mac has a real menu bar, so no button there.
    #[test]
    fn only_linux_shows_the_button() {
        let h = harness(theme::MOONLIT_LIGHT);
        assert_eq!(h.state().menu_button, cfg!(target_os = "linux"));
    }
}
