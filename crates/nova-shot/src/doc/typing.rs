// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Typing into a text mark: a new one placed by a click (a callout by a
//! drag from what it points at), its text a `nova_edit` field — the caret
//! and a selection anywhere in it, moved, selected and edited by the keys
//! of every NovaOS field and undone step by step — presses and drags in it
//! that place the caret and select, and dictation's words shown as they
//! are heard (the input method's preedit).

use super::{Document, Gesture};
use crate::{
    callout::{self, TextFrame},
    caret::Stops,
    geom::dist,
    geom::{Pt, RectF},
    mark::{Shape, Width},
    raster::Fonts,
};
use nova_edit::{Clip, Command, Field};

/// A key for the text being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Letters typed at the caret, over the selection; typing in a row is
    /// one step of undo.
    Insert(String),
    /// Text put in at once (pasted, dictated): a step of undo of its own.
    Paste(String),
    /// Shift+Enter.
    Newline,
    /// A key of a text field ([`nova_edit::command`]): arrows, Shift to
    /// select, deletions, ⌘A, ⌘C, ⌘X, ⌘V, ⌘Z.
    Command(Command),
    /// Enter or Esc: the text is done.
    Done,
}

/// What an [`Edit`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    /// Nothing: no text is being typed, or ⌘Z (⇧⌘Z) found nothing left to
    /// undo (redo) in it, so the editor's own goes on.
    Not,
    /// It did what the key asked.
    Edited,
    /// The clipboard's part, for the window: copy this, or read and paste.
    Clip(Clip),
}

/// Lines of a text mark are this many text sizes apart (as drawn).
const LINE: f32 = 1.25;

impl Document {
    fn with_fonts<T>(&self, f: impl FnOnce(&mut Fonts) -> T) -> T {
        let mut fonts = self.fonts.lock().unwrap_or_else(|e| e.into_inner());
        f(fonts.get_or_insert_with(|| Fonts::new(&self.family)))
    }

    /// Measure text the way it is drawn (the fonts load on first use).
    pub(super) fn text_size(&self, text: &str, width: Width) -> (f32, f32) {
        let px = width.text(self.unit);
        self.with_fonts(|f| f.text_size(text, px))
    }

    fn stops(&self, text: &str, width: Width) -> Stops {
        let px = width.text(self.unit);
        self.with_fonts(|f| f.stops(text, px))
    }

    /// A press of the text tool at `p`: a new text in the style of new
    /// text, typed into at once. A callout points down and left of it,
    /// unless the press goes on into a drag ([`Self::place_callout`]).
    pub(super) fn new_text(&mut self, p: Pt) {
        self.history.record(self.state());
        let size = self.text_size("", self.width);
        let frame = self.text_frame;
        let tip = (frame == TextFrame::Callout).then(|| callout::default_tip(p, size, self.width.text(self.unit)));
        let id = self.add(Shape::Text { at: p, text: String::new(), size, frame, tip });
        self.selected = Some(id);
        self.editing = Some(id);
        self.editing_before = Some(String::new());
        self.editing_restyled = false;
        (self.typing, self.preedit) = (Field::default(), String::new());
        if frame == TextFrame::Callout {
            self.gesture = Some(Gesture::Callout { id, from: p });
        }
    }

    /// A new callout dragged from `from` to `p`: its tail points at `from`,
    /// its text is beside `p`; dragged back, it is where it was pressed.
    pub(super) fn place_callout(&mut self, id: u64, from: Pt, p: Pt) {
        let Some(Shape::Text { text, size, frame, .. }) = self.mark(id).map(|m| m.shape.clone()) else { return };
        let px = self.width.text(self.unit);
        let (at, tip) = if dist(from, p) < px {
            (from, callout::default_tip(from, size, px))
        } else {
            ((p.0, p.1 - size.1 / 2.0), from)
        };
        self.reshape(id, Shape::Text { at, text, size, frame, tip: Some(tip) });
    }

    /// Typing starts in text mark `id`, the caret where `at` points (at
    /// the end without it).
    pub(super) fn start_text(&mut self, id: u64, at: Option<Pt>) {
        let Some(Shape::Text { text, .. }) = self.mark(id).map(|m| m.shape.clone()) else { return };
        (self.typing, self.preedit) = (Field::new(&text), String::new());
        self.editing_before = Some(text);
        self.editing_restyled = false;
        self.history.record(self.state());
        self.editing = Some(id);
        self.selected = Some(id);
        if let Some(p) = at {
            self.put_caret(p, false);
        }
    }

    /// The field's text in the mark, dictation's words at its caret;
    /// `edited`: the text itself changed (the picture has changes).
    fn show_typed(&mut self, edited: bool) {
        let Some(id) = self.editing else { return };
        let Some((Shape::Text { at, frame, tip, .. }, width)) = self.mark(id).map(|m| (m.shape.clone(), m.width)) else { return };
        let mut text = self.typing.text().to_owned();
        text.insert_str(self.typing.caret(), &self.preedit);
        let size = self.text_size(&text, width);
        let shape = Shape::Text { at, text, size, frame, tip };
        if edited {
            return self.reshape(id, shape);
        }
        let rev = self.rev();
        if let Some(m) = self.mark_mut(id).filter(|m| m.shape != shape) {
            m.shape = shape;
            m.rev = rev;
        }
    }

    /// What dictation is hearing now (empty: nothing), shown at the caret
    /// until it is committed or typing ends; whether the text looks different.
    pub fn set_preedit(&mut self, heard: &str) -> bool {
        let heard = heard.replace(['\r', '\n', '\t'], " ");
        if self.editing.is_none() || heard == self.preedit {
            return false;
        }
        self.preedit = heard;
        self.show_typed(false);
        true
    }

    /// The words still being heard leave the text (before an edit, or as typing ends).
    fn drop_preedit(&mut self) {
        if !self.preedit.is_empty() {
            self.preedit.clear();
            self.show_typed(false);
        }
    }

    /// A press in the text being typed, `clicks` in a row: one puts the
    /// caret under `p` (`extend`, Shift: moves the selection's end there)
    /// and a drag from it selects; two pick a word, three a line.
    pub(super) fn press_text(&mut self, p: Pt, clicks: u32, extend: bool) {
        self.put_caret(p, extend && clicks == 1);
        let text = self.typing.text();
        match clicks {
            1 => self.gesture = Some(Gesture::Select),
            2 => self.typing.select(nova_edit::plain_word_at(text, self.typing.caret())),
            _ => self.typing.select(nova_edit::line_at(text, self.typing.caret())),
        }
    }

    /// The caret under `p` in the text being typed; `extend` keeps the
    /// selection's other end.
    pub(super) fn put_caret(&mut self, p: Pt, extend: bool) {
        self.drop_preedit();
        let Some(m) = self.editing() else { return };
        let Shape::Text { at, .. } = &m.shape else { return };
        let line_h = m.width.text(self.unit) * LINE;
        let local = (p.0 - at.0, p.1 - at.1);
        let to = self.stops(self.typing.text(), m.width).hit(local, line_h);
        self.typing.place(to, extend);
    }

    /// End typing: empty text goes, unchanged text leaves no undo step.
    pub(super) fn finish_text(&mut self) {
        self.drop_preedit();
        let Some(id) = self.editing.take() else { return };
        self.typing = Field::default();
        let before = self.editing_before.take().unwrap_or_default();
        let restyled = std::mem::take(&mut self.editing_restyled);
        let text = match self.mark(id).map(|m| &m.shape) {
            Some(Shape::Text { text, .. }) => text.clone(),
            _ => return,
        };
        if text.trim().is_empty() {
            self.marks.retain(|m| m.id != id);
            self.selected = None;
            self.changed();
            if before.is_empty() {
                // A text started and left empty: as if it never was.
                self.history.drop_last();
            }
        } else if text == before && !restyled {
            self.history.drop_last();
        } else {
            self.grow_to(id);
        }
    }

    /// A key while typing.
    pub fn edit(&mut self, edit: Edit) -> Typed {
        let Some(width) = self.editing().map(|m| m.width) else { return Typed::Not };
        self.drop_preedit();
        let before = self.typing.revision();
        let clean = |s: &str| s.replace("\r\n", "\n").replace(['\r', '\t'], " ");
        let mut done = Typed::Edited;
        match edit {
            Edit::Done => {
                self.finish_text();
                return done;
            }
            Edit::Insert(s) => self.typing.type_text(&clean(&s)),
            Edit::Paste(s) => self.typing.paste(&clean(&s)),
            Edit::Newline => self.typing.type_text("\n"),
            Edit::Command(Command::Undo) if !self.typing.undo() => return Typed::Not,
            Edit::Command(Command::Redo) if !self.typing.redo() => return Typed::Not,
            Edit::Command(Command::Undo | Command::Redo) => {}
            Edit::Command(c) => {
                let lines = self.stops(self.typing.text(), width).lines();
                if let Some(clip) = self.typing.apply(&c, &lines) {
                    done = Typed::Clip(clip);
                }
            }
        }
        if self.typing.revision() != before {
            self.show_typed(true);
        }
        done
    }

    /// Typing ends, as Enter would end it (before saving).
    pub fn end_typing(&mut self) {
        self.finish_text();
    }

    /// The caret of the text being typed, in picture px.
    pub fn caret(&self) -> Option<RectF> {
        let m = self.editing()?;
        let Shape::Text { at, text, .. } = &m.shape else { return None };
        let px = m.width.text(self.unit);
        // After the words still being heard.
        let (line, x) = self.stops(text, m.width).place((self.typing.caret() + self.preedit.len()).min(text.len()));
        Some(RectF::new(at.0 + x + px * 0.06, at.1 + line as f32 * px * LINE + px * 0.12, (px * 0.07).max(1.5), px))
    }

    /// What is selected in the text being typed, a box a line, in picture
    /// px; a selection that goes on past a line's break reaches a little
    /// beyond its end. None while dictation's words show.
    pub fn text_selection(&self) -> Vec<RectF> {
        let (Some(m), Some(sel)) = (self.editing(), self.typing.selection()) else { return Vec::new() };
        let Shape::Text { at, text, .. } = &m.shape else { return Vec::new() };
        if !self.preedit.is_empty() {
            return Vec::new();
        }
        let px = m.width.text(self.unit);
        let stops = self.stops(text, m.width);
        let count = stops.0.len();
        let mut out = Vec::new();
        for (n, line) in stops.0.iter().enumerate() {
            let (Some(first), Some(last)) = (line.first(), line.last()) else { continue };
            let (a, z) = (sel.start.max(first.0), sel.end.min(last.0));
            let on = sel.end > last.0 && n + 1 < count;
            if a < z || (on && sel.start <= last.0) {
                let (x0, x1) = (stops.place(a).1, stops.place(z).1 + if on { px * 0.3 } else { 0.0 });
                out.push(RectF::new(at.0 + x0 + px * 0.06, at.1 + n as f32 * px * LINE + px * 0.12, x1 - x0, px));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{image::Image, tool::ToolKind};
    use nova_edit::Motion;

    fn key(d: &mut Document, c: Command) -> Typed {
        d.edit(Edit::Command(c))
    }

    fn typed(text: &str) -> Document {
        let mut d = Document::new(Image { width: 400, height: 300, rgba: vec![255; 400 * 300 * 4] }, "Inter");
        d.set_tool(ToolKind::Text);
        d.press((20.0, 20.0), 4.0, 1);
        d.edit(Edit::Insert(text.into()));
        d
    }

    fn text(d: &Document) -> String {
        match &d.marks()[0].shape {
            Shape::Text { text, .. } => text.clone(),
            _ => panic!("not a text"),
        }
    }

    #[test]
    fn typing_goes_in_where_the_caret_is() {
        let mut d = typed("Тут шибка");
        let end = d.caret().unwrap();
        for _ in 0.."шибка".chars().count() {
            key(&mut d, Command::Move(Motion::Left));
        }
        let mid = d.caret().unwrap();
        assert!(mid.x < end.x, "the caret went left: {mid:?} {end:?}");
        d.edit(Edit::Insert("о".into()));
        assert_eq!(text(&d), "Тут ошибка");
        key(&mut d, Command::Delete(Motion::Left));
        key(&mut d, Command::Delete(Motion::Left));
        assert_eq!(text(&d), "Тутшибка");
        key(&mut d, Command::Delete(Motion::Right));
        assert_eq!(text(&d), "Тутибка");
        key(&mut d, Command::Move(Motion::LineStart));
        d.edit(Edit::Newline);
        assert_eq!(text(&d), "\nТутибка");
        assert!(d.caret().unwrap().y > mid.y, "the caret is on the second line");
        key(&mut d, Command::Move(Motion::LineEnd));
        d.edit(Edit::Insert("!".into()));
        assert_eq!(text(&d), "\nТутибка!");
    }

    #[test]
    fn dictation_shows_its_words_as_they_are_heard() {
        let mut d = typed("Тут ");
        let before = d.caret().unwrap();
        assert!(d.set_preedit("ошиб"));
        assert_eq!(text(&d), "Тут ошиб", "heard words show at once");
        assert!(d.caret().unwrap().x > before.x, "the caret after them");
        assert!(!d.set_preedit("ошиб"), "the same words: nothing to draw");
        d.set_preedit("ошибка в");
        assert_eq!(text(&d), "Тут ошибка в");
        // The input method commits what it heard, then hears on.
        d.edit(Edit::Insert("ошибка ".into()));
        d.set_preedit("вёрстке");
        assert_eq!(text(&d), "Тут ошибка вёрстке");
        d.edit(Edit::Insert("вёрстки".into()));
        d.set_preedit("");
        assert_eq!(text(&d), "Тут ошибка вёрстки");
        // Words still heard when typing ends are not kept.
        d.set_preedit(" и ещё");
        d.edit(Edit::Done);
        assert_eq!(text(&d), "Тут ошибка вёрстки");
        assert!(!d.set_preedit("поздно"), "not typing: nowhere to show it");
    }

    #[test]
    fn a_callout_points_where_the_drag_began_and_a_click_points_down_left() {
        let mut d = Document::new(Image { width: 400, height: 300, rgba: vec![255; 400 * 300 * 4] }, "Inter");
        d.set_tool(ToolKind::Text);
        d.text_frame = TextFrame::Callout;
        d.press((100.0, 250.0), 4.0, 1);
        d.drag((200.0, 120.0), false);
        d.release();
        d.edit(Edit::Insert("Сюда".into()));
        let Shape::Text { at, tip, frame, .. } = d.marks()[0].shape else { panic!() };
        assert_eq!((frame, tip), (TextFrame::Callout, Some((100.0, 250.0))));
        assert!((at.0 - 200.0).abs() < 0.01 && at.1 < 120.0, "the text beside where it was let go: {at:?}");
        d.edit(Edit::Done);
        d.press((300.0, 40.0), 4.0, 1);
        d.release();
        let Shape::Text { at, tip: Some(tip), .. } = d.marks()[1].shape else { panic!() };
        assert!(at == (300.0, 40.0) && tip.0 < 300.0 && tip.1 > 40.0, "{tip:?}");
        // Plain text has no tail.
        d.edit(Edit::Done);
        d.text_frame = TextFrame::Plain;
        d.press((20.0, 20.0), 4.0, 1);
        assert!(matches!(d.marks().last().unwrap().shape, Shape::Text { tip: None, frame: TextFrame::Plain, .. }));
    }

    #[test]
    fn a_click_in_the_text_puts_the_caret_there() {
        let mut d = typed("один два");
        d.edit(Edit::Done);
        let Shape::Text { size, .. } = d.marks()[0].shape else { panic!() };
        // A double click near the start of the text: typing goes in there.
        d.press((21.0, 20.0 + size.1 / 2.0), 4.0, 1);
        d.release();
        d.press((21.0, 20.0 + size.1 / 2.0), 4.0, 2);
        assert!(d.editing().is_some());
        d.edit(Edit::Insert("[".into()));
        assert_eq!(text(&d), "[один два");
        // A click at its right end while typing moves the caret, typing goes on.
        let Shape::Text { size, .. } = d.marks()[0].shape else { panic!() };
        d.press((20.0 + size.0 - 1.0, 20.0 + size.1 / 2.0), 4.0, 1);
        assert!(d.editing().is_some(), "still typing");
        d.edit(Edit::Insert("]".into()));
        assert_eq!(text(&d), "[один два]");
        // One undo step for the whole typing.
        d.edit(Edit::Done);
        assert!(d.undo());
        assert_eq!(text(&d), "один два");
    }

    #[test]
    fn backspace_takes_whole_letters() {
        let mut d = typed("ok👍🏽🇷🇺👨‍👩‍👧и\u{306}");
        for left in ["ok👍🏽🇷🇺👨‍👩‍👧", "ok👍🏽🇷🇺", "ok👍🏽", "ok"] {
            key(&mut d, Command::Delete(Motion::Left));
            assert_eq!(text(&d), left);
        }
        // ⌥← over «йод» typed as и and a breve stops at the word's start.
        let mut d = typed("бои\u{306} и\u{306}од");
        key(&mut d, Command::Move(Motion::WordLeft));
        d.edit(Edit::Insert("[".into()));
        assert_eq!(text(&d), "бои\u{306} [и\u{306}од");
    }

    #[test]
    fn shift_selects_and_the_clipboard_and_undo_work_while_typing() {
        let mut d = typed("один два");
        key(&mut d, Command::Select(Motion::WordLeft));
        assert_eq!(d.text_selection().len(), 1, "«два» is lit");
        let caret = d.caret();
        assert_eq!(key(&mut d, Command::Copy), Typed::Clip(Clip::Copy("два".into())));
        assert_eq!(key(&mut d, Command::Cut), Typed::Clip(Clip::Copy("два".into())));
        assert_eq!(text(&d), "один ");
        assert!(d.caret().unwrap().x < caret.unwrap().x + 1.0);
        assert_eq!(key(&mut d, Command::Paste), Typed::Clip(Clip::Paste), "the window reads the clipboard");
        d.edit(Edit::Paste("три".into()));
        assert_eq!(text(&d), "один три");
        key(&mut d, Command::SelectAll);
        d.edit(Edit::Insert("Всё".into()));
        assert_eq!(text(&d), "Всё");
        assert_eq!(key(&mut d, Command::Undo), Typed::Edited);
        assert_eq!(text(&d), "один три");
        assert_eq!(key(&mut d, Command::Redo), Typed::Edited);
        while key(&mut d, Command::Undo) == Typed::Edited {}
        assert_eq!(text(&d), "", "the typing is undone step by step");
        assert_eq!(key(&mut d, Command::Undo), Typed::Not, "then ⌘Z is the editor's");
        d.edit(Edit::Done);
        assert_eq!(d.edit(Edit::Insert("x".into())), Typed::Not, "nothing is being typed");
    }

    #[test]
    fn a_drag_in_the_text_selects_and_a_double_click_picks_a_word() {
        let mut d = typed("один два");
        let Shape::Text { size, .. } = d.marks()[0].shape else { panic!() };
        let y = 20.0 + size.1 / 2.0;
        d.press((21.0, y), 4.0, 1);
        d.drag((20.0 + size.0 - 1.0, y), false);
        d.release();
        assert_eq!(d.typing.selected(), Some("один два"), "dragged across");
        assert!(d.editing().is_some(), "still typing");
        d.press((20.0 + size.0 - 3.0, y), 4.0, 2);
        assert_eq!(d.typing.selected(), Some("два"));
        d.press((21.0, y), 4.0, 1);
        d.press_with((20.0 + size.0 * 0.3, y), 4.0, 1, true);
        assert!(d.typing.selected().is_some_and(|s| "один".starts_with(s) && !s.is_empty()), "Shift+click selects from the caret");
        d.press((21.0, y), 4.0, 3);
        assert_eq!(d.typing.selected(), Some("один два"), "a triple click: the line");
    }

    /// A style changed while typing into an existing text, the text left as
    /// it was, is an undo step of its own.
    #[test]
    fn a_style_changed_while_typing_can_be_undone() {
        let mut d = typed("Сюда");
        d.edit(Edit::Done);
        let at = match &d.marks()[0].shape {
            Shape::Text { at, size, .. } => (at.0 + size.0 / 2.0, at.1 + size.1 / 2.0),
            _ => unreachable!(),
        };
        d.set_tool(ToolKind::Arrow);
        d.press(at, 4.0, 2);
        d.release();
        assert!(d.editing().is_some(), "typing again");
        d.set_width(Width::Thick);
        d.edit(Edit::Done);
        assert_eq!(d.marks()[0].width, Width::Thick);
        assert!(d.undo());
        assert_eq!(d.marks().len(), 1, "the undo takes the weight back, not the text");
        assert_eq!(d.marks()[0].width, Width::Medium);
    }
}
