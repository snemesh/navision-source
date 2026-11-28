// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The find bar's side of the window: ⌘F, ⌥⌘F, ⌘G ⇧⌘G, ⌘E and ⌘L; the
//! keys while one of its fields has them (they edit as every NovaOS field
//! does; Enter finds the next match — ⇧ the one before —, replaces in the
//! replace field, ⌘↩ replaces all; Tab goes between the fields; Esc
//! closes the bar); clicks on its fields and buttons; text pasted or
//! dictated into a field.

use super::EditorWindow;
use crate::doc::State;
use crate::find::{Focus, Mode};
use crate::ui::{Bar, Spot};
use nova_app::{Cx, Key, KeyEvent};
use nova_edit::{command, latin, Clip, Lines};

impl EditorWindow {
    /// The bar's shortcuts; true when `k` was one.
    pub(super) fn bar_shortcut(&mut self, k: &KeyEvent) -> bool {
        let Key::Char(c) = k.key else { return false };
        if !k.mods.cmd() || self.tabs.get(self.active).is_none_or(|t| t.doc.state != State::Ready) {
            return false;
        }
        let id = self.tabs[self.active].doc.id;
        let buf = &mut self.tabs[self.active].doc.buf;
        match (latin(c), k.mods.shift, k.mods.alt) {
            ('f', _, alt) => self.find.show(alt, buf.selected(), buf.caret()),
            ('e', false, false) => {
                if let Some(s) = buf.selected().filter(|s| !s.contains('\n')) {
                    self.find.query = nova_edit::Field::new(&s);
                }
            }
            ('g', back, false) => {
                if self.find.open != Some(Mode::Find) {
                    self.find.show(false, None, buf.caret());
                    self.find.focus = None;
                }
                self.find.step(id, buf, back);
            }
            ('l', false, false) => self.find.go_to(),
            _ => return false,
        }
        self.tabs[self.active].view.follow = true;
        true
    }

    /// A key while a field of the bar has the keys.
    pub(super) fn bar_key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let (id, buf) = (tab.doc.id, &mut tab.doc.buf);
        tab.view.follow = true;
        let f = &mut self.find;
        match k.key {
            Key::Escape => return f.close(),
            Key::Tab if f.open == Some(Mode::Find) && f.replace => {
                f.focus = Some(if f.focus == Some(Focus::Query) { Focus::With } else { Focus::Query });
                return;
            }
            Key::Enter => {
                match (f.open, f.focus) {
                    (Some(Mode::Line), _) => {
                        if let Some((line, col)) = f.line() {
                            tab.doc.go_to_line(line);
                            if let Some(col) = col {
                                let start = tab.doc.buf.caret();
                                let end = tab.doc.buf.line_range(tab.doc.buf.line_of(start)).end;
                                let at = tab.doc.buf.rope().byte_slice(start..end).chars().take(col.saturating_sub(1) as usize).map(char::len_utf8).sum::<usize>();
                                tab.doc.buf.place(start + at, false);
                            }
                            f.close();
                        }
                    }
                    (_, Some(Focus::With)) if k.mods.cmd() || k.mods.alt => {
                        f.replace_all(id, buf);
                    }
                    (_, Some(Focus::With)) => f.replace_one(id, buf),
                    _ => {
                        f.step(id, buf, k.mods.shift);
                    }
                }
                return;
            }
            _ => {}
        }
        let Some(field) = f.field() else { return };
        let before = field.text().to_string();
        let Some((key, mods)) = nova_app::edit_key(k) else { return };
        match command(key, mods) {
            Some(c) => match field.apply(&c, &Lines::plain(&before)) {
                Some(Clip::Copy(t)) => cx.copy(t),
                Some(Clip::Paste) => cx.paste(),
                None => {}
            },
            None if !mods.cmd => {
                if let Some(t) = k.text.as_deref().filter(|t| !t.is_empty()) {
                    field.type_text(t);
                }
            }
            None => {}
        }
        if f.field().is_some_and(|x| x.text() != before) && f.focus == Some(Focus::Query) && f.open == Some(Mode::Find) {
            f.retarget(id, buf);
        }
    }

    /// Text pasted or dictated into the bar's field (one line of it).
    pub(super) fn bar_paste(&mut self, cx: &mut Cx, text: &str) {
        let line = text.replace(['\n', '\r'], " ");
        if let Some(field) = self.find.field() {
            field.paste(line.trim_end());
        }
        if self.find.focus == Some(Focus::Query) && self.find.open == Some(Mode::Find) {
            if let Some(tab) = self.tabs.get_mut(self.active) {
                self.find.retarget(tab.doc.id, &mut tab.doc.buf);
                tab.view.follow = true;
            }
        }
        cx.redraw();
    }

    /// A press on a field of the bar: it takes the keys, the caret goes
    /// there (two clicks: a word, three: all of it).
    pub(super) fn press_field(&mut self, which: Focus, x: f32, clicks: u32, shift: bool) {
        self.find.focus = Some(which);
        let Some(spot) = self.spots.iter().find(|s| s.focus == which).map(Spot::place_fn) else { return };
        let at = spot(x);
        let Some(field) = self.find.field() else { return };
        match clicks {
            1 => field.place(at, shift),
            2 => field.select(nova_edit::plain_word_at(field.text(), at)),
            _ => field.select_all(),
        }
    }

    /// A press on a toggle or a button of the bar.
    pub(super) fn press_bar(&mut self, b: Bar) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let (id, buf) = (tab.doc.id, &mut tab.doc.buf);
        tab.view.follow = true;
        let f = &mut self.find;
        match b {
            Bar::Case => f.case = !f.case,
            Bar::Word => f.word = !f.word,
            Bar::Regex => f.regex = !f.regex,
            Bar::Replace => {
                f.replace = !f.replace;
                return;
            }
            Bar::Next | Bar::Prev => {
                f.step(id, buf, b == Bar::Prev);
                return;
            }
            Bar::Close => return f.close(),
            Bar::ReplaceOne => return f.replace_one(id, buf),
            Bar::ReplaceAll => {
                f.replace_all(id, buf);
                return;
            }
        }
        // An option changed: the matches are other ones.
        f.retarget(id, buf);
    }
}

impl Spot {
    /// Where a press at x goes in this field.
    fn place_fn(&self) -> impl Fn(f32) -> usize + '_ {
        move |x| self.place(x)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::window;
    use crate::find::{Focus, Mode};
    use nova_app::{Cx, Key, KeyEvent, Mods};

    fn key(key: Key, mods: Mods, text: Option<&str>) -> KeyEvent {
        KeyEvent { key, mods, text: text.map(String::from), repeat: false }
    }

    const CMD: Mods = Mods { ctrl: true, shift: false, alt: false, logo: false };
    const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, logo: false };

    #[test]
    fn find_typing_steps_and_replaces_from_the_keys() {
        let mut w = window(vec![], vec![]);
        w.tabs[0].doc.buf.paste("alpha beta alpha\ngamma alpha");
        w.tabs[0].doc.buf.place(0, false);
        w.key(&mut Cx::default(), &key(Key::Char('f'), CMD, None));
        assert_eq!((w.find.open, w.find.focus), (Some(Mode::Find), Some(Focus::Query)));
        for c in "alpha".chars() {
            w.key(&mut Cx::default(), &key(Key::Char(c), NONE, Some(&c.to_string())));
        }
        assert_eq!(w.tabs[0].doc.buf.selection(), Some(0..5), "typing finds as it goes");
        w.key(&mut Cx::default(), &key(Key::Enter, NONE, None));
        assert_eq!(w.tabs[0].doc.buf.selection(), Some(11..16));
        w.key(&mut Cx::default(), &key(Key::Enter, Mods { shift: true, ..NONE }, None));
        assert_eq!(w.tabs[0].doc.buf.selection(), Some(0..5));
        w.key(&mut Cx::default(), &key(Key::Char('f'), Mods { alt: true, ..CMD }, None));
        assert!(w.find.replace, "⌥⌘F shows the replace row");
        assert_eq!(w.find.focus, Some(Focus::With), "with a query from the selection, replace has the keys");
        w.key(&mut Cx::default(), &key(Key::Tab, NONE, None));
        assert_eq!(w.find.focus, Some(Focus::Query), "Tab goes between the fields");
        w.key(&mut Cx::default(), &key(Key::Tab, NONE, None));
        for c in "Ω".chars() {
            w.key(&mut Cx::default(), &key(Key::Char(c), NONE, Some(&c.to_string())));
        }
        w.key(&mut Cx::default(), &key(Key::Enter, CMD, None));
        assert_eq!(w.tabs[0].doc.buf.text(), "Ω beta Ω\ngamma Ω", "⌘↩ replaces all");
        w.key(&mut Cx::default(), &key(Key::Escape, NONE, None));
        assert_eq!(w.find.open, None);
    }

    #[test]
    fn go_to_a_line_and_column() {
        let mut w = window(vec![], vec![]);
        w.tabs[0].doc.buf.paste("one\ntwo\nthree");
        w.key(&mut Cx::default(), &key(Key::Char('l'), CMD, None));
        for c in "3:4".chars() {
            w.key(&mut Cx::default(), &key(Key::Char(c), NONE, Some(&c.to_string())));
        }
        w.key(&mut Cx::default(), &key(Key::Enter, NONE, None));
        assert_eq!((w.tabs[0].doc.buf.caret(), w.find.open), (11, None));
    }
}
