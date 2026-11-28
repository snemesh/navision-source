// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The own prompt being written in its sheet: a `nova_edit` field with the
//! keys, clipboard and undo of every NovaOS field, its lines as last drawn
//! (for ↑ ↓, the ends of lines and the pointer), and the window's keys and
//! presses while the sheet is open. The sheet is drawn by `card::sheet`.

use crate::window::ShotWindow;
use nova_app::{Cx, Key, KeyEvent};
use nova_edit::{Clip, Field, Layout, Lines};
use std::{ops::Range, time::Instant};

#[derive(Debug, Default)]
pub(crate) struct Sheet {
    pub field: Field,
    /// The lines as drawn and the field's revision they were drawn for.
    lines: Lines,
    revision: Option<u64>,
    /// Where the first shown line's text starts, and the line height.
    origin: (f32, f32),
    line_h: f32,
    /// The first line shown.
    first: usize,
    /// A single press is held: moving selects.
    held: bool,
}

impl Sheet {
    /// The sheet with `text`, the caret at its end.
    pub fn new(text: &str) -> Self {
        Self { field: Field::new(text), ..Self::default() }
    }

    pub fn text(&self) -> &str {
        self.field.text()
    }

    /// The lines for the keys: as drawn, or the text's own when the
    /// drawing is out of date.
    fn layout(&self) -> Lines {
        if self.revision == Some(self.field.revision()) {
            self.lines.clone()
        } else {
            Lines::plain(self.field.text())
        }
    }

    /// A press on the field, `clicks` in a row: one places the caret
    /// (`extend`, Shift: moves the selection's end) and a drag selects, two
    /// pick a word, three a line.
    pub fn press(&mut self, pos: (f32, f32), clicks: u32, extend: bool) {
        self.held = false;
        let Some(at) = self.place(pos) else { return };
        match clicks {
            1 => {
                self.field.place(at, extend);
                self.held = true;
            }
            2 => self.field.select(nova_edit::plain_word_at(self.field.text(), at)),
            _ => self.field.select(nova_edit::line_at(self.field.text(), at)),
        }
    }

    pub fn held(&self) -> bool {
        self.held
    }

    /// The pointer moved with the button held: the selection follows.
    pub fn drag_to(&mut self, pos: (f32, f32)) {
        if let Some(at) = self.place(pos).filter(|_| self.held) {
            self.field.place(at, true);
        }
    }

    pub fn release(&mut self) {
        self.held = false;
    }

    /// For the drawing: the first line to show of `count`, `shown` at a
    /// time, the caret's line `caret_line` among them.
    pub(crate) fn first_line(&mut self, caret_line: usize, count: usize, shown: usize) -> usize {
        self.first = self.first.min(caret_line).max((caret_line + 1).saturating_sub(shown)).min(count.saturating_sub(shown));
        self.first
    }

    /// For the drawing: the lines it drew (with dictation's words in them
    /// or not: `own`), their text from `origin`, `line_h` apart.
    pub(crate) fn laid(&mut self, lines: Lines, own: bool, origin: (f32, f32), line_h: f32) {
        self.revision = own.then(|| self.field.revision());
        (self.lines, self.origin, self.line_h) = (lines, origin, line_h);
    }

    /// The place under `pos`, on the shown line under it or the nearest.
    fn place(&self, (x, y): (f32, f32)) -> Option<usize> {
        let count = self.lines.lines().len();
        if count == 0 || self.revision != Some(self.field.revision()) {
            return None;
        }
        let row = ((y - self.origin.1) / self.line_h.max(1.0)).floor().max(0.0) as usize;
        Some(self.lines.at((self.first + row).min(count - 1), x - self.origin.0))
    }
}

/// Lines as byte ranges, and the places on each: (byte, x from its start).
pub(crate) type Wrapped = (Vec<Range<usize>>, Vec<Vec<(usize, f32)>>);

/// `text` wrapped at `max`, each paragraph measured once (`stops`: its
/// places between letters and their x, `Measure::caret_stops`): the lines
/// as byte ranges, broken after a space where one is (a word longer than
/// a line between letters), and the places on each line from its start. A
/// wrapped line ends where the next begins, its last place left to it.
pub(crate) fn wrap(text: &str, max: f32, mut stops: impl FnMut(&str) -> Vec<(usize, f32)>) -> Wrapped {
    let (mut ranges, mut places) = (Vec::new(), Vec::new());
    let mut base = 0;
    for para in text.split('\n') {
        let s = stops(para);
        let mut push = |from: usize, to: usize, wrapped: bool| {
            let x0 = s[from].1;
            let end = if wrapped { to } else { to + 1 };
            ranges.push(base + s[from].0..base + s[to].0);
            places.push(s[from..end].iter().map(|&(i, x)| (base + i, x - x0)).collect());
        };
        let (mut start, mut space) = (0, None);
        for k in 1..s.len() {
            // A space may hang past the edge; the line breaks after it.
            if &para[s[k - 1].0..s[k].0] == " " {
                space = Some(k);
                continue;
            }
            while s[k].1 - s[start].1 > max && k - 1 > start {
                let at = space.filter(|&b| b > start && b < k).unwrap_or(k - 1);
                push(start, at, true);
                (start, space) = (at, None);
            }
        }
        push(start, s.len() - 1, false);
        base += para.len() + 1;
    }
    (ranges, places)
}

impl ShotWindow {
    /// A key while the sheet is open (it takes them all): the keys of a
    /// field, Enter a new line, ⌘S or ⌘Enter saves, Esc leaves it as it was.
    pub(crate) fn sheet_key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        let Some(sheet) = self.sheet.as_mut() else { return };
        let save = k.mods.cmd() && (k.key == Key::Enter || matches!(k.key, Key::Char(c) if nova_edit::latin(c) == 's'));
        if k.key == Key::Escape {
            self.sheet = None;
        } else if save {
            self.save_sheet(Instant::now());
        } else if k.key == Key::Enter {
            sheet.field.type_text("\n");
        } else if let Some(command) = nova_app::edit_key(k).and_then(|(key, mods)| nova_edit::command(key, mods)) {
            match sheet.field.apply(&command, &sheet.layout()) {
                Some(Clip::Copy(text)) => cx.copy(text),
                Some(Clip::Paste) => cx.paste(),
                None => {}
            }
        } else if k.mods.cmd() {
            return;
        } else if let Some(t) = k.text.as_ref().filter(|t| !t.chars().any(char::is_control)) {
            sheet.field.type_text(t);
        } else {
            return;
        }
        cx.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter 10 wide.
    fn mono(s: &str) -> Vec<(usize, f32)> {
        nova_edit::grapheme::boundaries(s).enumerate().map(|(n, i)| (i, n as f32 * 10.0)).collect()
    }

    #[test]
    fn wrapping_breaks_after_spaces_and_between_letters() {
        let text = "one two three\nfour";
        let (ranges, places) = wrap(text, 80.0, mono);
        assert_eq!(ranges, [0..8, 8..13, 14..18], "«one two », «three», «four»");
        assert_eq!(places[0].last(), Some(&(7, 70.0)), "the wrap point is left to the next line");
        assert_eq!(places[1][0], (8, 0.0), "each line's x from its start");
        assert_eq!(places[2].last(), Some(&(18, 40.0)));
        let thumbs = "👍🏽".repeat(12);
        let (ranges, _) = wrap(&thumbs, 50.0, mono);
        assert!(ranges.len() > 2 && ranges.iter().all(|r| thumbs.is_char_boundary(r.start) && (r.end - r.start) % "👍🏽".len() == 0), "{ranges:?}");
        assert_eq!(wrap("", 50.0, mono).0.first(), Some(&(0..0)));
        assert_eq!(wrap("aaaa bbbb", 45.0, mono).0, [0..5, 5..9], "the space stays on the first line");
    }

    #[test]
    fn wrapping_measures_each_paragraph_once() {
        let mut calls = 0;
        let text = "слово ".repeat(400) + "\nещё";
        let (ranges, _) = wrap(&text, 120.0, |s| {
            calls += 1;
            mono(s)
        });
        assert_eq!(calls, 2);
        assert!(ranges.len() > 100);
    }

    /// The sheet drawn 10 px a letter from (100, 50), lines 20 apart.
    fn drawn(sheet: &mut Sheet) {
        let (ranges, places) = wrap(sheet.text(), 80.0, mono);
        sheet.laid(Lines::new(ranges, places), true, (100.0, 50.0), 20.0);
    }

    #[test]
    fn presses_place_the_caret_and_drags_select() {
        let mut s = Sheet::new("one two three");
        drawn(&mut s);
        s.press((111.0, 55.0), 1, false);
        assert_eq!(s.field.caret(), 1);
        s.drag_to((133.0, 75.0));
        s.release();
        assert_eq!(s.field.selected(), Some("ne two thr"), "down onto the second line");
        s.drag_to((100.0, 50.0));
        assert_eq!(s.field.selected(), Some("ne two thr"), "let go: no more selecting");
        s.press((145.0, 55.0), 2, false);
        assert_eq!(s.field.selected(), Some("two"));
        s.press((125.0, 55.0), 3, false);
        assert_eq!(s.field.selected(), Some("one two three"));
        s.field.type_text("x");
        s.press((100.0, 50.0), 1, false);
        assert_eq!(s.field.caret(), 1, "an old drawing places nothing");
    }

    #[test]
    fn the_shown_lines_follow_the_caret() {
        let mut s = Sheet::default();
        assert_eq!(s.first_line(20, 30, 14), 7, "down to the caret");
        assert_eq!(s.first_line(10, 30, 14), 7, "it stays while the caret is in view");
        assert_eq!(s.first_line(2, 30, 14), 2, "up to it");
        assert_eq!(s.first_line(2, 5, 14), 0, "all fit");
    }

    mod window {
        use crate::{
            ui::Act,
            window::tests::{draw, hit_rect, window},
        };
        use nova_app::{App, Button, Cx, Event, Key, KeyEvent, Mods, Prim, Request};

        const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, logo: false };
        const CMD: Mods = Mods { ctrl: true, ..NONE };
        const ALT_SHIFT: Mods = Mods { alt: true, shift: true, ..NONE };

        fn key(w: &mut crate::window::ShotWindow, key: Key, mods: Mods, text: Option<&str>) -> Vec<Request> {
            let mut cx = Cx::default();
            w.event(&mut cx, Event::Key(KeyEvent { key, mods, text: text.map(Into::into), repeat: false }));
            cx.requests().to_vec()
        }

        fn typed(w: &mut crate::window::ShotWindow, text: &str) {
            for c in text.chars() {
                key(w, Key::Char(c), NONE, Some(&c.to_string()));
            }
        }

        fn sheet_text(w: &crate::window::ShotWindow) -> &str {
            w.sheet.as_ref().unwrap().text()
        }

        #[test]
        fn the_own_prompt_edits_like_every_field() {
            let (mut w, path) = window();
            w.prompts.own = "Найди ошибки".into();
            w.act(&mut Cx::default(), Act::EditPrompt);
            typed(&mut w, " вёрстки");
            key(&mut w, Key::Left, ALT_SHIFT, None);
            assert_eq!(w.sheet.as_ref().unwrap().field.selected(), Some("вёрстки"), "⌥⇧← selects a word");
            // ⌘C and ⌘X by the key: «с» and «ч» on a Russian layout.
            assert_eq!(key(&mut w, Key::Char('с'), CMD, Some("с")), [Request::Copy("вёрстки".into())]);
            assert_eq!(key(&mut w, Key::Char('ч'), CMD, Some("ч")), [Request::Copy("вёрстки".into())]);
            assert_eq!(sheet_text(&w), "Найди ошибки ");
            assert_eq!(key(&mut w, Key::Char('v'), CMD, Some("v")), [Request::Paste], "⌘V reads the clipboard…");
            w.event(&mut Cx::default(), Event::Paste("👍🏽".into()));
            assert_eq!(sheet_text(&w), "Найди ошибки 👍🏽", "…and it goes in at the caret");
            key(&mut w, Key::Backspace, NONE, None);
            assert_eq!(sheet_text(&w), "Найди ошибки ", "Backspace takes the whole emoji");
            key(&mut w, Key::Home, NONE, None);
            typed(&mut w, "> ");
            key(&mut w, Key::Enter, NONE, None);
            assert_eq!(sheet_text(&w), "> \nНайди ошибки ", "typing at the caret, Enter a new line");
            key(&mut w, Key::Char('я'), CMD, Some("я"));
            assert_eq!(sheet_text(&w), "Найди ошибки ", "⌘Z by the key undoes the typing");
            key(&mut w, Key::Char('Я'), Mods { shift: true, ..CMD }, Some("Я"));
            assert_eq!(sheet_text(&w), "> \nНайди ошибки ", "⇧⌘Z brings it back");
            key(&mut w, Key::Char('a'), CMD, Some("a"));
            typed(&mut w, "Опиши");
            assert_eq!(sheet_text(&w), "Опиши");
            // ⌘S on a Russian layout saves.
            key(&mut w, Key::Char('ы'), CMD, Some("ы"));
            assert!(w.sheet.is_none());
            assert_eq!(w.prompts.own, "Опиши");
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }

        #[test]
        fn the_sheet_draws_its_caret_and_selection_and_takes_the_pointer() {
            let (mut w, path) = window();
            w.prompts.own = "один два три".into();
            w.act(&mut Cx::default(), Act::EditPrompt);
            let plates = |out: &[Prim], id: &str| out.iter().filter(|p| matches!(p, Prim::Plate { id: i, .. } if i.contains(id))).count();
            let out = draw(&mut w);
            assert_eq!((plates(&out, "sheet-caret"), plates(&out, "sheet-sel")), (1, 0));
            let field = hit_rect(&w, Act::SheetField).expect("the field takes presses");
            let (x, y) = (field.x + 14.0, field.y + 20.0);
            let mut cx = Cx::default();
            w.event(&mut cx, Event::Press { pos: (x + 1.0, y), button: Button::Left, clicks: 1, mods: NONE });
            assert_eq!(w.sheet.as_ref().unwrap().field.caret(), 0, "a press at the start");
            w.event(&mut cx, Event::Motion { pos: (field.x + field.w - 20.0, y), mods: NONE });
            w.event(&mut cx, Event::Release { pos: (field.x + field.w - 20.0, y), button: Button::Left, mods: NONE });
            assert_eq!(w.sheet.as_ref().unwrap().field.selected(), Some("один два три"), "a drag selects");
            let out = draw(&mut w);
            assert_eq!((plates(&out, "sheet-caret"), plates(&out, "sheet-sel")), (0, 1), "the selection stands in for the caret");
            w.event(&mut cx, Event::Press { pos: (x + 3.0, y), button: Button::Left, clicks: 2, mods: NONE });
            assert_eq!(w.sheet.as_ref().unwrap().field.selected(), Some("один"), "a double click picks a word");
            key(&mut w, Key::Escape, NONE, None);
            assert!(w.sheet.is_none() && w.prompts.own == "один два три", "Esc leaves it as it was");
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }
}
