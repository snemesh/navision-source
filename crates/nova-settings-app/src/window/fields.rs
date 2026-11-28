// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pointer in the window's text fields, as macOS fields take it: a
//! press puts the caret, a held drag selects (on past the field's edge, a
//! line a move), Shift+press extends, a double press picks a word and a
//! triple a line; the wheel over a long field scrolls its lines; ↑ ↓ go by
//! the lines as drawn; the right button opens the field's menu (cut, copy,
//! paste, select all, undo). It reads where the fields' lines were laid
//! out ([`nova_shell_ui::FieldLaid`]) and moves the field of whoever keeps
//! it: the Dispatcher's form or the search. Fields the compositor keeps
//! take a plain press only, as before.

use super::SettingsWindow;
use nova_app::{Button, Cx, Mods};
use nova_edit::{Clip, Command, Gesture};
use nova_ipc::{SectionModel, SettingsAction};
use nova_settings::dispatcher::{DispatcherAction, Input};
use nova_shell_ui::settings::NavAction;
use nova_shell_ui::{Action, FieldLaid, FieldTop, Scene};

/// Whose field a press is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Owner {
    Dispatcher(Input),
    Search,
}

impl Owner {
    /// The field `action` is a press in, when the window keeps it.
    pub(super) fn of(action: &Action) -> Option<Owner> {
        match action {
            Action::Settings(SettingsAction::Dispatcher(DispatcherAction::Caret(input, _))) => Some(Owner::Dispatcher(*input)),
            Action::SettingsNav(NavAction::Search(_)) => Some(Owner::Search),
            _ => None,
        }
    }

    /// The byte a press in this field is at.
    fn byte(action: &Action) -> usize {
        match action {
            Action::Settings(SettingsAction::Dispatcher(DispatcherAction::Caret(_, at))) | Action::SettingsNav(NavAction::Search(at)) => *at,
            _ => 0,
        }
    }
}

/// The window's part of its fields: the one a held button drags in, the
/// first line each long field shows, the open menu.
#[derive(Default)]
pub(super) struct Fields {
    held: Option<(String, Owner)>,
    pub(super) tops: Vec<(String, FieldTop)>,
    /// The menu's place and the field it is for; its scene, as last drawn.
    pub(super) menu: Option<(f32, f32, Owner)>,
    pub(super) menu_scene: Scene,
    /// What the wheel moved short of a line.
    wheel: f32,
}

/// Pixels of wheel to a line of a field.
const WHEEL_LINE: f32 = 18.0;

impl Fields {
    /// The frame laid the fields out: each keeps showing from where it was.
    pub(super) fn laid(&mut self, scene: &Scene) {
        for f in &scene.fields {
            match self.tops.iter_mut().find(|(id, _)| *id == f.id) {
                Some((_, top)) => top.top = f.first,
                None => self.tops.push((f.id.clone(), FieldTop { top: f.first, follow: true })),
            }
        }
        self.tops.retain(|(id, _)| scene.fields.iter().any(|f| f.id == *id));
    }

    /// The caret moved: every field shows its caret again.
    pub(super) fn follow(&mut self) {
        self.tops.iter_mut().for_each(|(_, t)| t.follow = true);
    }
}

/// The field laid out under `pos` whose presses are `owner`'s.
fn laid_at(scene: &Scene, pos: (f32, f32), owner: Owner) -> Option<&FieldLaid> {
    scene.fields.iter().find(|f| f.contains(pos) && Owner::of(&f.action) == Some(owner))
}

impl SettingsWindow {
    /// A press of `button` on a field's place `action`; true when it was
    /// taken here.
    pub(super) fn field_press(&mut self, cx: &mut Cx, action: &Action, pos: (f32, f32), button: Button, (clicks, mods): (u32, Mods)) -> bool {
        let Some(owner) = Owner::of(action) else { return false };
        let at = Owner::byte(action);
        self.nav.highlight = None;
        if owner != Owner::Search {
            self.nav.searching = false;
        }
        if button == Button::Right {
            // Inside the selection it stays (to copy it); elsewhere the caret goes there.
            if !self.field_selected(owner).is_some_and(|r| r.contains(&at)) {
                self.field_gesture(owner, at, Gesture::Place);
            }
            self.fields.menu = Some((pos.0, pos.1, owner));
        } else {
            self.field_gesture(owner, at, Gesture::of_press(clicks, mods.shift));
            self.fields.held = laid_at(&self.scene, pos, owner).map(|f| (f.id.clone(), owner));
        }
        self.fields.follow();
        cx.redraw();
        true
    }

    /// The pointer moved; true when it drags a selection.
    pub(super) fn field_drag(&mut self, cx: &mut Cx, pos: (f32, f32)) -> bool {
        let Some((id, owner)) = self.fields.held.clone() else { return false };
        let Some(at) = self.scene.fields.iter().find(|f| f.id == id).map(|f| f.byte_at(pos)) else { return false };
        self.field_gesture(owner, at, Gesture::Drag);
        self.fields.follow();
        cx.redraw();
        true
    }

    /// The button is let go: the drag ends.
    pub(super) fn field_release(&mut self) -> bool {
        self.fields.held.take().is_some()
    }

    /// The wheel at `pos`: a long field under it scrolls its lines; false
    /// when none can (the page scrolls).
    pub(super) fn field_wheel(&mut self, cx: &mut Cx, pos: (f32, f32), dy: f32) -> bool {
        let Some(f) = self.scene.fields.iter().find(|f| f.contains(pos) && f.lines.len() > f.shown) else { return false };
        let wheel = self.fields.wheel + dy;
        let lines = (wheel / WHEEL_LINE).trunc() as i32;
        let Some(to) = f.scrolled(if lines == 0 { dy.signum() as i32 } else { lines }) else {
            self.fields.wheel = 0.0;
            return false;
        };
        if lines == 0 {
            // Less than a line yet: kept, and the page does not move under it.
            self.fields.wheel = wheel;
            return true;
        }
        self.fields.wheel = wheel - lines as f32 * WHEEL_LINE;
        let id = f.id.clone();
        if let Some((_, top)) = self.fields.tops.iter_mut().find(|(t, _)| *t == id) {
            *top = FieldTop { top: to, follow: false };
        }
        cx.redraw();
        true
    }

    /// A press while the field's menu is open: a line does its command,
    /// anywhere else closes it.
    pub(super) fn field_menu_press(&mut self, cx: &mut Cx, pos: (f32, f32)) -> bool {
        let Some((_, _, owner)) = self.fields.menu else { return false };
        let line = match self.fields.menu_scene.hit_test(pos.0, pos.1) {
            Some(Action::FieldMenu(i)) => Some(*i),
            _ => None,
        };
        self.fields.menu = None;
        let command = line.and_then(|i| [Command::Cut, Command::Copy, Command::Paste, Command::SelectAll, Command::Undo].get(i).copied());
        if let Some(command) = command {
            match self.field_edit(owner, command) {
                Some(Clip::Copy(text)) => cx.copy(text),
                Some(Clip::Paste) => cx.paste(),
                None => {}
            }
        }
        cx.redraw();
        true
    }

    fn field_gesture(&mut self, owner: Owner, at: usize, gesture: Gesture) {
        match owner {
            Owner::Search => self.nav.search_gesture(at, gesture),
            Owner::Dispatcher(input) => {
                if let Some(local) = &mut self.dispatcher {
                    local.page.pointer(input, at, gesture);
                    self.model = Some(SectionModel::Dispatcher(local.page.model()));
                }
            }
        }
    }

    fn field_selected(&self, owner: Owner) -> Option<std::ops::Range<usize>> {
        match owner {
            Owner::Search => self.nav.search_selection(),
            Owner::Dispatcher(input) => self.dispatcher.as_ref()?.page.draft().fields[input.index()].selection(),
        }
    }

    fn field_edit(&mut self, owner: Owner, command: Command) -> Option<Clip> {
        match owner {
            Owner::Search => match self.nav.search_edit(command) {
                crate::nav::Typed::Copy(t) => Some(Clip::Copy(t)),
                crate::nav::Typed::Paste => Some(Clip::Paste),
                crate::nav::Typed::Nothing => None,
            },
            Owner::Dispatcher(_) => {
                let local = self.dispatcher.as_mut()?;
                let clip = local.page.edit(command);
                local.flush();
                self.model = Some(SectionModel::Dispatcher(local.page.model()));
                clip
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{Heard, Link};
    use nova_app::{App, Event, Request as Asked};
    use nova_ipc::{Request, SectionId};

    struct Quiet;
    impl Link for Quiet {
        fn send(&mut self, _: &Request) -> bool { true }
        fn heard(&mut self) -> Vec<Heard> { Vec::new() }
    }

    /// The Помощник's settings on the Dispatcher's page, its rules holding
    /// `text`, laid out: nothing asks the service (the form never opened).
    fn window(text: &str) -> (SettingsWindow, nova_app::prints::Frames) {
        let mut w = SettingsWindow::assistant(Box::new(Quiet), SectionId::Dispatcher);
        let mut local = crate::dispatcher::Local::new(nova_app::prints::waker());
        local.page = nova_brain::dispatcher_page::Page::with_saved(text);
        // The caret at the end, as after typing the text in.
        let end = local.page.draft().text(Input::Rules).len();
        local.page.pointer(Input::Rules, end, Gesture::Place);
        w.model = Some(SectionModel::Dispatcher(local.page.model()));
        w.dispatcher = Some(local);
        let mut frames = nova_app::prints::Frames::new((1100.0, 1400.0), None);
        frames.settled(&mut w);
        (w, frames)
    }

    fn rules(w: &SettingsWindow) -> FieldLaid {
        let caret = Action::from(SettingsAction::Dispatcher(DispatcherAction::Caret(Input::Rules, 0)));
        w.scene.fields.iter().find(|f| f.action == caret).cloned().expect("the rules field is laid out")
    }

    fn draft(w: &SettingsWindow) -> &nova_edit::Field { &w.dispatcher.as_ref().unwrap().page.draft().fields[Input::Rules.index()] }

    /// Where byte `b` of line `n` of the field is on screen.
    fn spot(f: &FieldLaid, n: usize, b: usize) -> (f32, f32) {
        let x = f.lines[n].1.iter().find(|(s, _)| *s == b).map(|(_, x)| *x).unwrap();
        (f.origin.0 + x + 0.5, f.origin.1 + (n - f.first) as f32 * 18.0 + 9.0)
    }

    fn press(w: &mut SettingsWindow, pos: (f32, f32), button: Button, clicks: u32, shift: bool) -> Cx {
        let mut cx = Cx::default();
        let mods = Mods { shift, ..Mods::default() };
        w.event(&mut cx, Event::Press { pos, button, clicks, mods });
        cx
    }

    fn moved(w: &mut SettingsWindow, pos: (f32, f32)) {
        w.event(&mut Cx::default(), Event::Motion { pos, mods: Mods::default() });
    }

    #[test]
    fn a_held_drag_selects_on_past_the_fields_edge_and_shift_extends() {
        let (mut w, _) = window("первая строка правил\nвторая строка\nтретья");
        let f = rules(&w);
        press(&mut w, spot(&f, 0, 0), Button::Left, 1, false);
        moved(&mut w, spot(&f, 0, "первая".len()));
        assert_eq!(draft(&w).selected(), Some("первая"), "the drag selects");
        moved(&mut w, (f.rect.x + f.rect.w + 300.0, f.origin.1 + 9.0));
        assert_eq!(draft(&w).selected(), Some("первая строка правил"), "past the right edge: to the line's end");
        w.event(&mut Cx::default(), Event::Release { pos: (0.0, 0.0), button: Button::Left, mods: Mods::default() });
        moved(&mut w, spot(&f, 1, f.lines[1].0.start));
        assert_eq!(draft(&w).selected(), Some("первая строка правил"), "let go: moving selects nothing more");
        press(&mut w, spot(&f, 1, f.lines[1].0.start + "вторая".len()), Button::Left, 1, true);
        assert_eq!(draft(&w).selected(), Some("первая строка правил\nвторая"), "Shift+press extends from the anchor");
    }

    #[test]
    fn double_and_triple_presses_pick_a_word_and_a_line() {
        let (mut w, _) = window("проверять критерий готовности\nвторая");
        let f = rules(&w);
        press(&mut w, spot(&f, 0, "проверять кр".len()), Button::Left, 2, false);
        assert_eq!(draft(&w).selected(), Some("критерий"));
        press(&mut w, spot(&f, 0, 2), Button::Left, 3, false);
        assert_eq!(draft(&w).selected(), Some("проверять критерий готовности"));
    }

    #[test]
    fn a_long_rule_grows_the_field_to_sixteen_lines_and_the_wheel_scrolls_it() {
        let text: String = (0..30).map(|i| format!("правило {i}\n")).collect();
        let (mut w, mut frames) = window(&text);
        let f = rules(&w);
        assert_eq!(f.shown, 16, "grown to sixteen lines");
        assert!(f.lines.len() >= 30);
        assert!(f.rect.h >= 16.0 * 18.0, "{:?}", f.rect);
        assert!(f.first > 0, "the caret at the end is in view");
        let mut cx = Cx::default();
        let middle = (f.rect.x + 40.0, f.rect.y + 40.0);
        w.event(&mut cx, Event::Scroll { pos: middle, dx: 0.0, dy: -3.0 * 18.0, mods: Mods::default(),
            source: nova_app::ScrollSource::Wheel, time: 0, stop: false });
        frames.settled(&mut w);
        assert_eq!(rules(&w).first, f.first.saturating_sub(3), "up three lines, inside the field");
        assert_eq!(w.page.at, 0.0, "the page did not move");
    }

    #[test]
    fn the_right_button_opens_the_menu_and_its_lines_copy_and_select_all() {
        let (mut w, mut frames) = window("одно правило");
        let f = rules(&w);
        press(&mut w, spot(&f, 0, 2), Button::Left, 2, false);
        press(&mut w, spot(&f, 0, 2), Button::Right, 1, false);
        assert_eq!(draft(&w).selected(), Some("одно"), "a right press inside the selection keeps it");
        let prims = frames.settled(&mut w);
        let texts: Vec<_> = prims.iter().filter_map(|p| if let nova_app::Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect();
        assert!(texts.iter().any(|t| t.starts_with("Копировать")), "the menu is drawn: {texts:?}");
        let line = |w: &SettingsWindow, i: usize| {
            let hit = w.fields.menu_scene.hits.iter().find(|h| h.action == Action::FieldMenu(i)).unwrap().rect;
            (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0)
        };
        let at = line(&w, 1);
        let cx = press(&mut w, at, Button::Left, 1, false);
        assert_eq!(cx.requests(), [Asked::Copy("одно".into())]);
        assert!(w.fields.menu.is_none(), "a line closes the menu");
        press(&mut w, spot(&f, 0, 2), Button::Right, 1, false);
        frames.settled(&mut w);
        let at = line(&w, 3);
        press(&mut w, at, Button::Left, 1, false);
        assert_eq!(draft(&w).selected(), Some("одно правило"), "«Выделить всё»");
        press(&mut w, spot(&f, 0, 2), Button::Right, 1, false);
        frames.settled(&mut w);
        let escape = nova_app::KeyEvent { key: nova_app::Key::Escape, mods: Mods::default(), text: None, repeat: false };
        w.event(&mut Cx::default(), Event::Key(escape));
        assert!(w.fields.menu.is_none(), "Esc closes it");
    }

    /// A right press inside the search field's selection keeps it, as in any field: the menu's «Копировать»
    /// copies the word that was selected (#2669).
    #[test]
    fn a_right_press_in_the_search_selection_keeps_it_for_copy() {
        let mut w = SettingsWindow::new(Box::new(Quiet), SectionId::Mouse);
        w.nav.focus_search(0);
        w.nav.paste("wifi");
        w.nav.search_gesture(1, Gesture::Word);
        let mut cx = Cx::default();
        let at = Action::SettingsNav(NavAction::Search(2));
        assert!(w.field_press(&mut cx, &at, (0.0, 0.0), Button::Right, (1, Mods::default())));
        assert_eq!(w.field_edit(Owner::Search, Command::Copy), Some(Clip::Copy("wifi".into())));
        // Outside the selection the caret goes there, as before.
        w.nav.search_edit(Command::SelectAll);
        w.nav.paste("звук wifi");
        w.nav.search_gesture(1, Gesture::Word);
        let outside = Action::SettingsNav(NavAction::Search(12));
        assert!(w.field_press(&mut cx, &outside, (0.0, 0.0), Button::Right, (1, Mods::default())));
        assert_eq!(w.field_edit(Owner::Search, Command::Copy), None, "nothing is selected there");
    }
}
