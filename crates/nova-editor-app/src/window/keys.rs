// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keys. The editor's own with ⌘ (Ctrl): ⌘S saves, ⌘⇧S saves as,
//! ⌘N and ⌘O open a document, ⌘W closes its tab, ⌘+ ⌘− ⌘0 size the text,
//! ⌘⇧[ ⌘⇧] and Ctrl+Tab go through the tabs, ⇧⌘I (⌥⌘L) formats. The text takes the rest as
//! every NovaOS text field does (`nova_edit`: selection, ⌘A ⌘C ⌘X ⌘V ⌘Z
//! ⌘⇧Z, ⌥ and ⌘ arrows, ⌥⌫ ⌘⌫), and as an editor of code: Enter keeps the
//! indent, Tab and Shift+Tab indent and outdent, Page Up/Down turn a page,
//! brackets and quotes come in pairs, ⌘/ comments lines out, ⌥↑ ⌥↓ move
//! them, ⇧⌥↓ doubles them, ⇧⌘K takes them out, ⌘↩ ⇧⌘↩ open a line.
//! While the question about unsaved changes is up, Enter saves, Esc
//! cancels and ⌘D does not save.

use super::EditorWindow;
use crate::doc::State;
use crate::edit::{self, lines, pairs};
use nova_syntax::Lang;
use crate::ui::Answer;
use nova_app::{Cx, Key, KeyEvent};
use nova_edit::{command, latin, Clip};

impl EditorWindow {
    pub(super) fn key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        cx.redraw();
        if self.guard.is_some() {
            match k.key {
                Key::Enter => self.answer(cx, Answer::Save),
                Key::Escape => self.answer(cx, Answer::Cancel),
                Key::Char(c) if k.mods.cmd() && latin(c) == 'd' => self.answer(cx, Answer::Discard),
                _ => {}
            }
            return;
        }
        if self.shortcut(k) || self.bar_shortcut(k) {
            return;
        }
        if self.find.focus.is_some() {
            return self.bar_key(cx, k);
        }
        if k.key == Key::Escape && self.stop_format() {
            return;
        }
        if k.key == Key::Escape && self.find.open.is_some() {
            return self.find.close();
        }
        // Format: ⇧⌘I (Zed), ⌥⌘L (JetBrains), ⇧⌥F (VS Code — where Alt+Shift
        // does not switch the layout, as it does by default).
        let fmt = match k.key {
            Key::Char(c) => {
                let (l, m) = (latin(c), k.mods);
                (l == 'i' && m.cmd() && m.shift && !m.alt) || (l == 'l' && m.cmd() && m.alt) || (l == 'f' && m.alt && m.shift && !m.cmd())
            }
            _ => false,
        };
        if fmt {
            return self.format_doc();
        }
        let glyphs = &self.glyphs;
        let Some(tab) = self.tabs.get_mut(self.active).filter(|t| t.doc.state == State::Ready) else { return };
        let (doc, view) = (&mut tab.doc, &mut tab.view);
        view.follow = true;
        let (cmd, shift, alt) = (k.mods.cmd(), k.mods.shift, k.mods.alt);
        let unit = doc.indent.unit();
        let latin_key = if let Key::Char(c) = k.key { Some(latin(c)) } else { None };
        // Whole lines.
        match (k.key, latin_key) {
            (_, Some('/')) if cmd => return lines::toggle_comment(&mut doc.buf, doc.lang),
            (_, Some('k')) if cmd && shift => return lines::delete_lines(&mut doc.buf),
            (Key::Up | Key::Down, _) if alt && shift && !cmd => return lines::duplicate_lines(&mut doc.buf),
            (Key::Up, _) if alt && !cmd => return lines::move_lines(&mut doc.buf, true),
            (Key::Down, _) if alt && !cmd => return lines::move_lines(&mut doc.buf, false),
            (Key::Enter, _) if cmd => return lines::open_line(&mut doc.buf, shift),
            (Key::Backspace, _) if !cmd && !alt && !shift && pairs::backspace(&mut doc.buf) => return,
            _ => {}
        }
        match k.key {
            Key::PageUp | Key::PageDown => {
                view.ensure(&doc.buf, glyphs);
                let at = view.paged(&view.wrap.laid(doc.buf.rope(), glyphs), doc.buf.caret(), k.key == Key::PageDown);
                doc.buf.place(at, shift);
                return;
            }
            Key::Tab if !cmd && shift => return edit::outdent(&mut doc.buf, unit.len()),
            Key::Tab if !cmd => return edit::indent(&mut doc.buf, &unit),
            Key::Enter if !cmd && !k.mods.alt => {
                let colon = matches!(doc.lang, Some(Lang::Python | Lang::Yaml));
                return edit::newline(&mut doc.buf, &unit, colon);
            }
            Key::Escape => return doc.buf.deselect(),
            _ => {}
        }
        let Some((key, mods)) = nova_app::edit_key(k) else { return };
        match command(key, mods) {
            Some(c) => {
                view.ensure(&doc.buf, glyphs);
                let mut places = vec![doc.buf.caret()];
                places.extend(doc.buf.selection().map(|s| [s.start, s.end]).into_iter().flatten());
                let near = view.wrap.near(doc.buf.rope(), glyphs, &places);
                match doc.buf.apply(&c, &near) {
                    Some(Clip::Copy(text)) => cx.copy(text),
                    Some(Clip::Paste) => cx.paste(),
                    None => {}
                }
            }
            None if !mods.cmd => {
                if let Some(text) = k.text.as_deref().filter(|t| !t.is_empty()) {
                    let mut one = text.chars();
                    let pair = matches!((one.next(), one.next()), (Some(c), None) if pairs::typed(&mut doc.buf, c));
                    if !pair {
                        doc.buf.type_text(text);
                    }
                }
            }
            None => {}
        }
    }

    /// The editor's own keys; true when `k` was one.
    fn shortcut(&mut self, k: &KeyEvent) -> bool {
        if k.key == Key::Tab && k.mods.ctrl {
            self.step_tab(if k.mods.shift { -1 } else { 1 });
            return true;
        }
        let Key::Char(c) = k.key else { return false };
        if !k.mods.cmd() {
            return false;
        }
        match (latin(c), k.mods.shift) {
            ('s', false) => self.save(self.active),
            ('s', true) => self.save_as(self.active),
            ('n', _) => self.new_doc(),
            ('o', _) => self.open_dialog(),
            ('w', _) => self.close_tab(self.active),
            ('=' | '+', _) => self.zoom(1),
            ('-' | '_', _) => self.zoom(-1),
            ('0', _) => self.zoom(0),
            (']' | '}', true) => self.step_tab(1),
            ('[' | '{', true) => self.step_tab(-1),
            _ => return false,
        }
        true
    }

    fn step_tab(&mut self, by: i32) {
        let n = self.tabs.len() as i32;
        if n > 0 {
            self.active = (self.active as i32 + by).rem_euclid(n) as usize;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::window;
    use nova_app::{Cx, Key, KeyEvent, Mods, Request};

    fn key(key: Key, mods: Mods, text: Option<&str>) -> KeyEvent {
        KeyEvent { key, mods, text: text.map(String::from), repeat: false }
    }

    const CMD: Mods = Mods { ctrl: true, shift: false, alt: false, logo: false };
    const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, logo: false };

    fn typed(w: &mut super::EditorWindow, s: &str) {
        for c in s.chars() {
            w.key(&mut Cx::default(), &key(if c == ' ' { Key::Space } else { Key::Char(c) }, NONE, Some(&c.to_string())));
        }
    }

    #[test]
    fn typing_editing_and_the_clipboard_go_as_in_every_field() {
        let mut w = window(vec![], vec![]);
        typed(&mut w, "привет мир");
        assert_eq!(w.tabs[0].doc.buf.text(), "привет мир");
        w.key(&mut Cx::default(), &key(Key::Backspace, Mods { alt: true, ..NONE }, None));
        assert_eq!(w.tabs[0].doc.buf.text(), "привет ", "⌥⌫ takes a word");
        w.key(&mut Cx::default(), &key(Key::Char('ф'), CMD, None));
        let mut cx = Cx::default();
        w.key(&mut cx, &key(Key::Char('c'), CMD, None));
        assert_eq!(cx.requests(), [Request::Copy("привет ".into())], "⌘A then ⌘C, on a Russian layout too");
        let mut cx = Cx::default();
        w.key(&mut cx, &key(Key::Char('v'), CMD, None));
        assert_eq!(cx.requests(), [Request::Paste]);
        w.key(&mut Cx::default(), &key(Key::Char('z'), CMD, None));
        assert_eq!(w.tabs[0].doc.buf.text(), "привет мир", "⌘Z");
    }

    #[test]
    fn enter_and_tab_indent_as_code_does() {
        let mut w = window(vec![], vec![]);
        typed(&mut w, "fn a() {");
        w.key(&mut Cx::default(), &key(Key::Enter, NONE, None));
        typed(&mut w, "x");
        assert_eq!(w.tabs[0].doc.buf.text(), "fn a() {\n    x\n}", "the pair closed itself and went below");
        w.key(&mut Cx::default(), &key(Key::Tab, Mods { shift: true, ..NONE }, None));
        assert_eq!(w.tabs[0].doc.buf.text(), "fn a() {\nx\n}");
        w.key(&mut Cx::default(), &key(Key::Tab, NONE, None));
        assert_eq!(w.tabs[0].doc.buf.text(), "fn a() {\nx    \n}");
        w.key(&mut Cx::default(), &key(Key::Up, Mods { alt: true, ..NONE }, None));
        assert_eq!(w.tabs[0].doc.buf.text(), "x    \nfn a() {\n}", "⌥↑ moves the line");
        w.key(&mut Cx::default(), &key(Key::Char('/'), CMD, None));
        assert_eq!(w.tabs[0].doc.buf.text(), "# x    \nfn a() {\n}", "⌘/ (no language: #)");
    }

    #[test]
    fn the_editors_own_keys() {
        let mut w = window(vec![], vec![]);
        w.key(&mut Cx::default(), &key(Key::Char('n'), CMD, None));
        assert_eq!((w.tabs.len(), w.active), (2, 1));
        w.key(&mut Cx::default(), &key(Key::Tab, CMD, None));
        assert_eq!(w.active, 0, "Ctrl+Tab goes round");
        w.key(&mut Cx::default(), &key(Key::Char('}'), Mods { shift: true, ..CMD }, None));
        assert_eq!(w.active, 1, "⌘⇧]");
        w.key(&mut Cx::default(), &key(Key::Char('='), CMD, None));
        assert_eq!(w.font, 14.0);
        w.key(&mut Cx::default(), &key(Key::Char('w'), CMD, None));
        assert_eq!(w.tabs.len(), 1, "⌘W closes the untouched tab");
        typed(&mut w, "x");
        w.key(&mut Cx::default(), &key(Key::Char('w'), CMD, None));
        assert!(w.guard.is_some(), "a changed one asks");
        w.key(&mut Cx::default(), &key(Key::Escape, NONE, None));
        assert!(w.guard.is_none() && w.tabs.len() == 1, "Esc: nothing closes");
        w.key(&mut Cx::default(), &key(Key::Char('w'), CMD, None));
        w.key(&mut Cx::default(), &key(Key::Char('d'), CMD, None));
        assert!(w.tabs.is_empty(), "⌘D: closed without saving");
    }
}
