// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pointer, as in every NovaOS text place: a click puts the caret, a
//! drag selects (past the top or the bottom the text scrolls along), a
//! double click picks a word, a triple click the line, Shift+click
//! extends the selection; a line number picks its line, and lines with a
//! drag; a drag after a double click goes by words, after a triple click
//! by lines, as on a Mac. Tabs switch on a press and close on their ×, the middle button
//! closes a tab too; the scroll bar's thumb drags the text.

use super::{Drag, EditorWindow};
use crate::doc::State;
use crate::ui::Act;
use nova_app::{Button, Cx};

impl EditorWindow {
    pub(super) fn press(&mut self, cx: &mut Cx, pos: (f32, f32), button: Button, clicks: u32, shift: bool) {
        let Some(act) = self.act(pos) else { return };
        cx.redraw();
        // A glass button goes in and waits for the release ([`Self::release`]).
        if button == Button::Left && crate::ui::glass(act) {
            if let Some(hit) = self.hits.iter().rev().find(|h| h.rect.contains(pos)) {
                self.buttons.press(act, hit.rect, pos);
            }
            return;
        }
        match (act, button) {
            (Act::Tab(i), Button::Middle) | (Act::CloseTab(i), Button::Left) => self.close_tab(i),
            (Act::Tab(i), Button::Left) => self.active = i,
            (Act::Field(which), Button::Left) => self.press_field(which, pos.0, clicks, shift),
            (Act::Bar(b), Button::Left) => self.press_bar(b),
            (Act::Text, Button::Left) => {
                self.find.focus = None;
                self.press_text(pos, clicks, shift);
            }
            (Act::Gutter, Button::Left) => {
                self.find.focus = None;
                self.press_gutter(pos, shift);
            }
            (Act::Scrollbar, Button::Left) => self.press_thumb(pos),
            _ => {}
        }
    }

    /// The left button went up at `pos`: the glass button held springs
    /// back, and acts when the pointer is still on it.
    pub(super) fn release(&mut self, cx: &mut Cx, pos: (f32, f32)) {
        let over = self.act(pos);
        match self.buttons.release(over.as_ref()) {
            Some(Act::Sheet(a)) => self.answer(cx, a),
            Some(Act::New) => self.new_doc(),
            Some(Act::Open) => self.open_dialog(),
            _ => {}
        }
        if self.buttons.moving() {
            cx.redraw();
        }
    }

    pub(super) fn motion(&mut self, cx: &mut Cx, pos: (f32, f32)) {
        let under = self.hits.iter().rev().find(|h| h.rect.contains(pos)).map(|h| (&h.act, h.rect));
        if self.buttons.follow(under, pos) {
            cx.redraw();
        }
        if self.hover.is_none_or(|h| (h.0 - pos.0).abs() + (h.1 - pos.1).abs() > 0.5) {
            self.hover = Some(pos);
            cx.redraw();
        }
        let Some(drag) = self.drag else { return };
        let glyphs = &self.glyphs;
        let Some(tab) = self.tabs.get_mut(self.active).filter(|t| t.doc.state == State::Ready) else { return };
        let (doc, view) = (&mut tab.doc, &mut tab.view);
        view.ensure(&doc.buf, glyphs);
        match drag {
            Drag::Thumb(scroll, y) => {
                let track = view.area.h - 4.0;
                let thumb = (track * view.area.h / (view.max_scroll() + view.area.h)).clamp(28.0, track);
                let per_px = view.max_scroll() / (track - thumb).max(1.0);
                view.scroll = (scroll + (pos.1 - y) * per_px).clamp(0.0, view.max_scroll());
            }
            Drag::Text | Drag::Words(..) | Drag::Lines(..) => {
                // Past the edges the text scrolls with the pointer.
                let (top, bottom) = (view.area.y, view.area.y + view.area.h);
                if pos.1 < top {
                    view.scroll_by(pos.1 - top);
                } else if pos.1 > bottom {
                    view.scroll_by(pos.1 - bottom);
                }
                let at = view.place_at(&view.wrap.laid(doc.buf.rope(), glyphs), pos);
                // From the word or line first picked to the one under the pointer.
                let unit = match drag {
                    Drag::Words(start, end) => Some((start, end, doc.buf.word_at(at))),
                    Drag::Lines(start, end) => Some((start, end, doc.buf.line_at(at))),
                    _ => None,
                };
                match unit {
                    Some((start, end, under)) if under.start < start => doc.buf.select(end..under.start),
                    Some((start, end, under)) => doc.buf.select(start..under.end.max(end)),
                    None => doc.buf.place(at, true),
                }
            }
        }
        cx.redraw();
    }

    fn press_text(&mut self, pos: (f32, f32), clicks: u32, shift: bool) {
        let glyphs = &self.glyphs;
        let Some(tab) = self.tabs.get_mut(self.active).filter(|t| t.doc.state == State::Ready) else { return };
        let (doc, view) = (&mut tab.doc, &mut tab.view);
        view.ensure(&doc.buf, glyphs);
        let at = view.place_at(&view.wrap.laid(doc.buf.rope(), glyphs), pos);
        match clicks {
            1 => {
                doc.buf.place(at, shift);
                self.drag = Some(Drag::Text);
            }
            2 => {
                let word = doc.buf.word_at(at);
                doc.buf.select(word.clone());
                self.drag = Some(Drag::Words(word.start, word.end));
            }
            _ => {
                let line = doc.buf.line_at(at);
                doc.buf.select(line.clone());
                self.drag = Some(Drag::Lines(line.start, line.end));
            }
        }
    }

    fn press_gutter(&mut self, pos: (f32, f32), shift: bool) {
        let glyphs = &self.glyphs;
        let Some(tab) = self.tabs.get_mut(self.active).filter(|t| t.doc.state == State::Ready) else { return };
        let (doc, view) = (&mut tab.doc, &mut tab.view);
        view.ensure(&doc.buf, glyphs);
        let at = view.place_at(&view.wrap.laid(doc.buf.rope(), glyphs), (view.text_x, pos.1));
        let line = doc.buf.line_at(at);
        let end = line.end;
        match doc.buf.selection().filter(|_| shift) {
            Some(sel) => doc.buf.select(sel.start.min(line.start)..end.max(sel.end)),
            None => doc.buf.select(line.start..end),
        }
        self.drag = Some(Drag::Lines(line.start, end));
    }

    fn press_thumb(&mut self, pos: (f32, f32)) {
        if let Some(t) = self.tabs.get(self.active) {
            self.drag = Some(Drag::Thumb(t.view.scroll, pos.1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{settle, window};
    use crate::launch::Open;
    use crate::ui::tests::Mono;
    use nova_app::{App, Button, Cx, Look, Mode};
    use std::time::Instant;

    fn draw(w: &mut super::EditorWindow) {
        let theme = crate::ui::tests::theme();
        let look = Look { size: (800.0, 500.0), theme: &theme, mode: Mode::Light, focused: true, scale: 1.0, now: Instant::now(), motion: true, strip: None };
        w.draw(&look, &mut Mono, &mut Vec::new());
    }

    /// A glass button is a button as in every NovaOS app: it goes in under
    /// the press and acts when let go over it, not when let go off it.
    #[test]
    fn a_glass_button_acts_when_it_is_let_go_over_it() {
        use crate::ui::Act;
        use nova_app::Event;
        let mut w = window(Vec::new(), Vec::new());
        let mut cx = Cx::default();
        // The blank document it starts with is closed: no tab is left.
        w.close_tab(0);
        draw(&mut w);
        let new = w.hits.iter().find(|h| h.act == Act::New).expect("no tab: «Новый файл»").rect;
        let at = (new.x + new.w / 2.0, new.y + new.h / 2.0);
        w.event(&mut cx, Event::Press { pos: at, button: Button::Left, clicks: 1, mods: Default::default() });
        assert!(w.tabs.is_empty() && w.buttons.held() == Some(&Act::New), "pressed: it waits for the release");
        w.event(&mut cx, Event::Release { pos: (at.0, at.1 + 200.0), button: Button::Left, mods: Default::default() });
        assert!(w.tabs.is_empty() && w.buttons.held().is_none(), "let go off it: nothing");
        w.event(&mut cx, Event::Press { pos: at, button: Button::Left, clicks: 1, mods: Default::default() });
        w.event(&mut cx, Event::Release { pos: at, button: Button::Left, mods: Default::default() });
        assert_eq!(w.tabs.len(), 1, "let go over it: a new file");
    }

    #[test]
    fn clicks_place_pick_words_and_lines_and_drags_select() {
        let d = super::super::tests::dir("pointer");
        let file = d.join("a.txt");
        std::fs::write(&file, "alpha beta\ngamma\n").unwrap();
        let mut w = window(vec![Open { path: file, line: None }], vec![]);
        settle(&mut w);
        draw(&mut w);
        let v = &w.tabs[0].view;
        let adv = w.glyphs.advance();
        let (x0, y0, lh) = (v.text_x, v.row_y(0), v.line_h);
        let at = |col: f32, row: f32| (x0 + col * adv + 1.0, y0 + row * lh + lh / 2.0);
        w.press(&mut Cx::default(), at(7.0, 0.0), Button::Left, 1, false);
        assert_eq!(w.tabs[0].doc.buf.caret(), 7);
        w.motion(&mut Cx::default(), at(3.0, 1.0));
        assert_eq!(w.tabs[0].doc.buf.selected().as_deref(), Some("eta\ngam"));
        w.event(&mut Cx::default(), nova_app::Event::Release { pos: at(3.0, 1.0), button: Button::Left, mods: Default::default() });
        w.press(&mut Cx::default(), at(7.0, 0.0), Button::Left, 2, false);
        assert_eq!(w.tabs[0].doc.buf.selected().as_deref(), Some("beta"));
        w.motion(&mut Cx::default(), at(1.0, 1.0));
        assert_eq!(w.tabs[0].doc.buf.selected().as_deref(), Some("beta\ngamma"), "a double click's drag goes by words");
        w.motion(&mut Cx::default(), at(1.0, 0.0));
        let b = &w.tabs[0].doc.buf;
        assert_eq!((b.selected().as_deref(), b.caret()), (Some("alpha beta"), 0), "and back past where it began");
        w.press(&mut Cx::default(), at(2.0, 1.0), Button::Left, 3, false);
        assert_eq!(w.tabs[0].doc.buf.selected().as_deref(), Some("gamma\n"));
        w.motion(&mut Cx::default(), at(2.0, 0.0));
        assert_eq!(w.tabs[0].doc.buf.selected().as_deref(), Some("alpha beta\ngamma\n"), "a triple click's drag goes by lines");
        w.event(&mut Cx::default(), nova_app::Event::Release { pos: at(2.0, 0.0), button: Button::Left, mods: Default::default() });
        w.press(&mut Cx::default(), (4.0, y0 + lh / 2.0), Button::Left, 1, false);
        assert_eq!(w.tabs[0].doc.buf.selected().as_deref(), Some("alpha beta\n"), "a line number picks its line");
        std::fs::remove_dir_all(d).unwrap();
    }
}
