// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The editor's keys: typing into a text mark (the keys of every NovaOS
//! field), shortcuts with ⌘ by the key whatever the layout, plain keys for
//! tools, colours and nudging the selected mark. The sheet of the user's
//! own prompt takes every key while it is open (`crate::sheet`).

use crate::window::ShotWindow;
use nova_app::{Cx, Key, KeyEvent};
use nova_edit::{Clip, Key as EditKey};
use nova_shot::{Edit, ToolKind, Typed, PALETTE};
use std::time::Instant;

/// An arrow moves the selected mark this many points; with Shift, ten times.
const NUDGE: f32 = 1.0;
/// An arrow moves a zoomed picture with nothing selected this many points.
const PAN_STEP: f32 = 60.0;

impl ShotWindow {
    pub(crate) fn key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        if self.sheet.is_some() {
            return self.sheet_key(cx, k);
        }
        // Esc closes a menu first.
        if (self.menu || self.style_menu.is_some()) && k.key == Key::Escape {
            (self.menu, self.style_menu) = (false, None);
            cx.redraw();
            return;
        }
        if self.typing_key(cx, k) {
            cx.redraw();
            return;
        }
        let done = if k.mods.cmd() { self.command_key(cx, k) } else { self.plain_key(k) };
        if done {
            self.changed(Instant::now());
            cx.redraw();
        }
    }

    /// A key while a text mark is being typed into; whether it was one.
    /// The keys of every NovaOS field ([`nova_edit::command`]) move,
    /// select, delete, copy, paste and undo in it; Enter or Esc ends it,
    /// Shift+Enter starts a new line. ⌘ keys a field has no use for (⌘S,
    /// ⌘+) and ⌘Z with nothing left to undo in the text end the typing
    /// and do their own.
    fn typing_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        let Some(doc) = self.doc.as_mut().filter(|d| d.editing().is_some()) else { return false };
        let edit = match nova_app::edit_key(k) {
            Some((EditKey::Enter, mods)) if mods.shift => Edit::Newline,
            Some((EditKey::Enter | EditKey::Escape, _)) => Edit::Done,
            Some((key, mods)) => match nova_edit::command(key, mods) {
                Some(command) => Edit::Command(command),
                None if mods.cmd => return false,
                None => match k.text.as_ref().filter(|t| !t.chars().any(char::is_control)) {
                    Some(t) => Edit::Insert(t.clone()),
                    None => return true,
                },
            },
            None => return !k.mods.cmd(),
        };
        let done = edit == Edit::Done;
        match doc.edit(edit) {
            Typed::Not => return false,
            Typed::Clip(Clip::Copy(text)) => cx.copy(text),
            Typed::Clip(Clip::Paste) => cx.paste(),
            Typed::Edited => {}
        }
        if done {
            self.changed(Instant::now());
        }
        true
    }

    /// ⌘ and a key (by the key, whatever the layout): undo, redo, copy
    /// (the selected mark, else the picture), paste, duplicate, save, zoom.
    fn command_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        let Key::Char(c) = k.key else { return false };
        match nova_edit::latin(c) {
            '=' | '+' => self.zoom_step(true),
            '-' | '_' => self.zoom_step(false),
            '0' => self.zoom_fit(),
            '1' => self.zoom_to(1.0, None),
            's' => self.save(true, false, false),
            // ⇧⌘C: the picture's text, not the picture.
            'c' if k.mods.shift => self.copy_text(),
            'c' => {
                let Some(doc) = self.doc.as_mut() else { return false };
                if doc.copy_selected() {
                    self.say(nova_app::keys::caption("Пометка скопирована: ⌘V вставит её"));
                } else {
                    self.save(false, true, false);
                }
            }
            letter => {
                let Some(doc) = self.doc.as_mut() else { return false };
                let done = match letter {
                    'z' if k.mods.shift => doc.redo(),
                    'z' => doc.undo(),
                    'y' => doc.redo(),
                    'v' => doc.paste(),
                    'd' => doc.duplicate(),
                    _ => return false,
                };
                if !done {
                    return false;
                }
            }
        }
        cx.redraw();
        true
    }

    /// A key without ⌘: Enter is «Готово», Esc lets go, Delete deletes,
    /// arrows nudge the selected mark (or move a zoomed picture), 1–6 pick
    /// colours, letters tools.
    fn plain_key(&mut self, k: &KeyEvent) -> bool {
        if matches!(k.key, Key::Left | Key::Right | Key::Up | Key::Down) {
            return self.arrow(k);
        }
        let Some(doc) = self.doc.as_mut() else { return false };
        match k.key {
            Key::Enter => self.save(true, true, true),
            Key::Escape => doc.escape(),
            Key::Delete | Key::Backspace => {
                doc.delete_selected();
            }
            Key::Char(c @ '1'..='6') => doc.set_color(PALETTE[c as usize - '1' as usize].1),
            Key::Char(c) => match ToolKind::of_key(c) {
                Some(t) => doc.set_tool(t),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    fn arrow(&mut self, k: &KeyEvent) -> bool {
        let (Some(doc), Some(view)) = (self.doc.as_mut(), self.view) else { return false };
        let (x, y) = match k.key {
            Key::Left => (-1.0, 0.0),
            Key::Right => (1.0, 0.0),
            Key::Up => (0.0, -1.0),
            _ => (0.0, 1.0),
        };
        let step = if k.mods.shift { NUDGE * 10.0 } else { NUDGE } / view.k;
        doc.nudge(x * step, y * step) || self.pan(x * PAN_STEP, y * PAN_STEP)
    }
}

#[cfg(test)]
mod tests {
    use crate::window::tests::{drag, draw, window};
    use nova_app::{App, Cx, Event, Key, KeyEvent, Mods};
    use nova_shot::Shape;

    fn press(w: &mut crate::window::ShotWindow, key: Key, mods: Mods, text: Option<&str>) {
        w.event(&mut Cx::default(), Event::Key(KeyEvent { key, mods, text: text.map(Into::into), repeat: false }));
    }

    const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false, logo: false };
    const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false, logo: false };

    #[test]
    fn arrows_nudge_and_command_keys_copy_paste_and_duplicate_marks() {
        let (mut w, path) = window();
        draw(&mut w);
        let v = w.view.unwrap();
        drag(&mut w, (v.rect.x + 50.0, v.rect.y + 50.0), (v.rect.x + 300.0, v.rect.y + 200.0));
        let first = w.doc.as_ref().unwrap().marks()[0].shape.clone();
        press(&mut w, Key::Right, Mods::default(), None);
        press(&mut w, Key::Down, SHIFT, None);
        let Shape::Arrow { from, .. } = w.doc.as_ref().unwrap().marks()[0].shape else { panic!() };
        let Shape::Arrow { from: was, .. } = first else { panic!() };
        assert_eq!((from.0 - was.0, from.1 - was.1), (1.0 / v.k, 10.0 / v.k), "a point right, ten down");
        press(&mut w, Key::Char('c'), CTRL, Some("c"));
        press(&mut w, Key::Char('м'), CTRL, Some("м"));
        press(&mut w, Key::Char('d'), CTRL, Some("d"));
        assert_eq!(w.doc.as_ref().unwrap().marks().len(), 3, "the mark, its paste, a duplicate");
        // Nothing selected: ⌘C copies the picture, not a mark.
        press(&mut w, Key::Escape, Mods::default(), None);
        press(&mut w, Key::Char('c'), CTRL, Some("c"));
        assert!(w.busy(), "the picture is being copied");
        crate::window::tests::settle(&mut w);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn typing_goes_where_the_arrows_put_the_caret() {
        let (mut w, path) = window();
        draw(&mut w);
        press(&mut w, Key::Char('t'), Mods::default(), Some("t"));
        let v = w.view.unwrap();
        drag(&mut w, (v.rect.x + 40.0, v.rect.y + 40.0), (v.rect.x + 40.0, v.rect.y + 40.0));
        for c in ["О", "к"] {
            press(&mut w, Key::Char(c.chars().next().unwrap()), Mods::default(), Some(c));
        }
        press(&mut w, Key::Left, Mods::default(), None);
        press(&mut w, Key::Char('о'), Mods::default(), Some("о"));
        press(&mut w, Key::Home, Mods::default(), None);
        press(&mut w, Key::Delete, Mods::default(), None);
        press(&mut w, Key::Char('Т'), Mods::default(), Some("Т"));
        press(&mut w, Key::Enter, Mods::default(), None);
        let doc = w.doc.as_ref().unwrap();
        assert!(matches!(&doc.marks()[0].shape, Shape::Text { text, .. } if text == "Ток"), "{:?}", doc.marks()[0].shape);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_text_mark_selects_copies_and_undoes_like_a_field() {
        let (mut w, path) = window();
        draw(&mut w);
        press(&mut w, Key::Char('е'), Mods::default(), Some("е"));
        assert_eq!(w.doc.as_ref().unwrap().tool, nova_shot::ToolKind::Text, "«е» is the key of T");
        let v = w.view.unwrap();
        drag(&mut w, (v.rect.x + 40.0, v.rect.y + 40.0), (v.rect.x + 40.0, v.rect.y + 40.0));
        for c in ["О", "к", " ", "👍🏽"] {
            press(&mut w, Key::Char(c.chars().next().unwrap()), Mods::default(), Some(c));
        }
        let text = |w: &crate::window::ShotWindow| match &w.doc.as_ref().unwrap().marks()[0].shape {
            Shape::Text { text, .. } => text.clone(),
            _ => panic!(),
        };
        press(&mut w, Key::Backspace, Mods::default(), None);
        assert_eq!(text(&w), "Ок ", "Backspace takes the whole emoji");
        press(&mut w, Key::Home, SHIFT, None);
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Key(KeyEvent { key: Key::Char('x'), mods: CTRL, text: Some("x".into()), repeat: false }));
        assert_eq!(cx.requests(), [nova_app::Request::Copy("Ок ".into())], "⇧Home then ⌘X");
        assert_eq!(text(&w), "");
        press(&mut w, Key::Char('z'), CTRL, Some("z"));
        assert_eq!(text(&w), "Ок ", "⌘Z undoes the cut while typing");
        assert!(w.doc.as_ref().unwrap().editing().is_some(), "and typing goes on");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn command_keys_zoom_in_and_back() {
        let (mut w, path) = window();
        draw(&mut w);
        let fit = w.view.unwrap();
        press(&mut w, Key::Char('='), CTRL, Some("="));
        draw(&mut w);
        assert!(w.view.unwrap().k > fit.k);
        // Arrows with nothing selected move the zoomed picture.
        let before = w.view.unwrap().region;
        press(&mut w, Key::Right, Mods::default(), None);
        draw(&mut w);
        assert!(w.view.unwrap().region.x > before.x);
        press(&mut w, Key::Char('0'), CTRL, Some("0"));
        draw(&mut w);
        assert_eq!(w.view.unwrap(), fit);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
