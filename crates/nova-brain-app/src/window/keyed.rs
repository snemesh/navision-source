// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keys of a control that has them (`ui::keyed`): Tab and Shift+Tab go
//! round the reaction bar over a selection, the composer's chips, the
//! sidebar and the message; the arrows
//! move within the chips or the sidebar; Enter and Space do what a click
//! does (a chip opens its menu, whose keys are `menu`'s); Esc, a letter or
//! a press gives the keys back to the message (#729).

use super::BrainWindow;
use crate::ui::keyed::{self, Stop};
use nova_app::{Cx, Key, KeyEvent};

impl BrainWindow {
    /// Where Tab stops as last drawn; the chips only while the chat is shown.
    fn stops(&self) -> Vec<Stop> {
        let chat = !self.app.tasks.open && !self.app.profiles.open && !self.app.projects.open;
        keyed::stops(&self.hits, self.field.filter(|_| chat))
    }

    /// Tab from the message (or the transcript): the first stop, or the
    /// last with Shift. True when it took the key.
    pub(super) fn tab_away(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if k.key != Key::Tab || k.mods.ctrl || k.mods.alt || k.mods.logo {
            return false;
        }
        self.stop = keyed::tab(&self.stops(), None, k.mods.shift);
        if self.stop.is_none() {
            return false;
        }
        // The reaction bar acts on the selection: it stays while the bar has the keys.
        if !matches!(self.stop, Some(crate::ui::BrainAction::React(_))) {
            self.selection.clear();
        }
        cx.redraw();
        true
    }

    /// A key while a control has the keys: true when it took it; a key it
    /// does not take goes on to the message, which has the keys again.
    pub(super) fn keyed_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        let Some(at) = self.stop.clone() else { return false };
        let stops = self.stops();
        let Some(rect) = stops.iter().find(|s| s.action == at).map(|s| s.rect) else {
            // Gone from the window (another chat, a page): the message has the keys.
            self.stop = None;
            return false;
        };
        let plain = !k.mods.ctrl && !k.mods.alt && !k.mods.logo;
        match k.key {
            Key::Tab if plain => self.stop = keyed::tab(&stops, Some(&at), k.mods.shift),
            Key::Up | Key::Left if plain => self.stop = keyed::arrow(&stops, &at, true).or(Some(at)),
            Key::Down | Key::Right if plain => self.stop = keyed::arrow(&stops, &at, false).or(Some(at)),
            Key::Enter | Key::Space if plain && !k.mods.shift => {
                let centre = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
                self.act(cx, at, centre, 1, false);
            }
            Key::Escape => self.stop = None,
            // Shift or Ctrl alone, on its way to Shift+Tab: the keys stay where they are.
            Key::Other => return false,
            _ => {
                self.stop = None;
                return false;
            }
        }
        cx.redraw();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::draw, tests::window, Launch};
    use crate::ui::BrainAction;
    use nova_app::{access::{Node, Role}, App, Cx, Event, Key, KeyEvent, Mods};
    use nova_brain::models::Chip;

    fn press(w: &mut super::BrainWindow, key: Key, shift: bool) {
        let text = if let Key::Char(c) = key { Some(c.to_string()) } else { None };
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key, mods: Mods { shift, ..Mods::default() }, text, repeat: false }));
    }

    /// #729: Tab in the message did nothing; the chips took the mouse alone.
    #[test]
    fn tab_goes_to_the_chips_and_enter_opens_their_menus() {
        let (mut w, f) = window("keyed-tab", &Launch::default());
        draw(&mut w, &f);
        press(&mut w, Key::Tab, false);
        assert_eq!(w.stop, Some(BrainAction::ChipMenu(Chip::Folder)), "the first chip: the folder");
        let prims = draw(&mut w, &f);
        let nodes = w.access(&prims);
        let focused: Vec<&Node> = nodes.iter().filter(|n| n.focused).collect();
        assert!(focused.len() == 1 && focused[0].role == Role::Button, "the chip has the keys, the message does not: {focused:?}");
        // On to the mode, and Enter opens its menu: its keys are the menu's.
        while w.stop != Some(BrainAction::ChipMenu(Chip::Mode)) {
            press(&mut w, Key::Tab, false);
            draw(&mut w, &f);
            assert!(w.stop.is_some(), "the mode is a stop");
        }
        press(&mut w, Key::Enter, false);
        assert!(w.app.menu.open && w.app.menu.chip == Chip::Mode, "Enter opens the mode's menu");
        draw(&mut w, &f);
        press(&mut w, Key::Escape, false);
        assert!(!w.app.menu.open, "Esc closes the menu");
        assert_eq!(w.stop, Some(BrainAction::ChipMenu(Chip::Mode)), "and the chip keeps the keys");
        draw(&mut w, &f);
        // A letter goes to the message, which has the keys again.
        press(&mut w, Key::Char('п'), false);
        assert_eq!((w.stop.clone(), w.app.composer.draft.text()), (None, "п"));
    }

    #[test]
    fn shift_tab_goes_back_and_a_press_gives_the_keys_back() {
        let (mut w, f) = window("keyed-back", &Launch::default());
        draw(&mut w, &f);
        press(&mut w, Key::Tab, true);
        let last = w.stop.clone().expect("Shift+Tab: the last stop");
        let prims = draw(&mut w, &f);
        assert!(w.access(&prims).iter().any(|n| n.focused && n.role != Role::TextField), "{last:?} has the keys");
        press(&mut w, Key::Tab, false);
        assert_eq!(w.stop, None, "past the last: the message");
        // Two stops on, then back one: Shift pressed alone first, as a keyboard sends it.
        press(&mut w, Key::Tab, false);
        draw(&mut w, &f);
        let first = w.stop.clone().expect("the first stop");
        press(&mut w, Key::Tab, false);
        draw(&mut w, &f);
        press(&mut w, Key::Other, false);
        assert!(w.stop.is_some() && w.stop != Some(first.clone()), "Shift alone keeps the keys where they are");
        press(&mut w, Key::Tab, true);
        assert_eq!(w.stop, Some(first), "Shift+Tab: one stop back, not the last one");
        press(&mut w, Key::Escape, false);
        assert_eq!(w.stop, None, "Esc: the message");
        press(&mut w, Key::Tab, false);
        draw(&mut w, &f);
        w.event(&mut Cx::default(), Event::Press { pos: (5.0, 5.0), button: nova_app::Button::Left, clicks: 1, mods: Mods::default() });
        assert_eq!(w.stop, None, "a press: the pointer's again");
    }
}
