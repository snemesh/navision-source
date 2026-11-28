// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sheet where the user writes the AI arrow's own prompt, over the
//! whole window: its field wrapped, measured a paragraph at a time, with
//! the selection, the caret and the lines in view (`crate::sheet`).

use super::{layout::LINE, text_style};
use crate::{
    sheet::{self, Sheet},
    ui::{Act, Ui},
    view::PAD,
};
use nova_edit::{Layout, Lines};
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_paint::button::{self, Size};
use nova_paint::{Button, PlateStyle, Tint};
use nova_theme::Color;

impl Ui<'_> {
    /// The user's own prompt being written, over everything.
    pub fn sheet(&mut self, draft: &mut Sheet, body: (f32, f32), m: &mut dyn Measure) {
        let dim = Color::rgba(0.03, 0.04, 0.10, 0.35);
        self.plate("sheet-dim", RectF::new(0.0, 0.0, body.0, body.1), PlateStyle::fill(0.0, dim, dim));
        self.hit(RectF::new(0.0, 0.0, body.0, body.1), Act::Sheet);
        let w = (body.0 - 2.0 * PAD).min(600.0);
        let st = text_style(self.p.text);
        let (ranges, places) = sheet::wrap(draft.text(), w - 64.0, |s| m.caret_stops(s, &st));
        let lines = Lines::new(ranges, places);
        let count = lines.lines().len();
        let shown = count.clamp(4, 14);
        let field_h = shown as f32 * LINE + 24.0;
        let h = 22.0 + 24.0 + 22.0 + 14.0 + field_h + 12.0 + 18.0 + 16.0 + Size::L.height() + 20.0;
        let r = RectF::new(((body.0 - w) / 2.0).round(), ((body.1 - h) / 2.0).round().max(12.0), w, h);
        let (style, drops) = (self.glass(22.0), self.glass_drops());
        self.raised("sheet", r, style, &drops);
        self.hit(r, Act::Sheet);
        let title = self.ts(16.0, 600, self.p.text);
        self.out.push(Prim::Text { pos: (r.x + 22.0, r.y + 22.0), text: "Свой промт AI-стрелки".into(), style: title });
        let sub = self.ts(12.5, 400, self.p.text_secondary);
        self.out.push(Prim::Text { pos: (r.x + 22.0, r.y + 48.0), text: "Его получит агент вместе со снимком и местами стрелок.".into(), style: sub });
        let field = RectF::new(r.x + 18.0, r.y + 82.0, w - 36.0, field_h);
        let (fs, fd) = (self.chip(14.0), self.chip_drops());
        self.raised("sheet-field", field, fs, &fd);
        self.hit(field, Act::SheetField);
        let (tx, ty) = (field.x + 14.0, field.y + 12.0);
        let caret = draft.field.caret();
        let caret_line = lines.lines().iter().rposition(|l| l.start <= caret).unwrap_or(0);
        let first = draft.first_line(caret_line, count, shown);
        let selection = draft.field.selection();
        let ranges = lines.lines();
        for k in first..(first + shown).min(count) {
            let (range, y) = (ranges[k].clone(), ty + (k - first) as f32 * LINE);
            if let Some(sel) = &selection {
                // A selection that goes on past a line break reaches past the line's end.
                let (from, to) = (sel.start.max(range.start), sel.end.min(range.end));
                let on = sel.end > range.end && k + 1 < count && ranges[k + 1].start > range.end;
                if from < to || (on && sel.start <= range.end) {
                    let (x0, x1) = (lines.x(k, from), lines.x(k, to) + if on { 5.0 } else { 0.0 });
                    let c = self.theme.accent.chosen[1].with_alpha(if self.dark { 0.42 } else { 0.28 });
                    self.plate("sheet-sel", RectF::new(tx + x0, y, x1 - x0, LINE), PlateStyle::fill(2.0, c, c));
                }
            }
            self.out.push(Prim::Text { pos: (tx, y), text: draft.text()[range].to_owned(), style: st });
        }
        // As on macOS, a selection stands in for the caret.
        if selection.is_none() {
            let cx = tx + lines.x(caret_line, caret);
            let cy = ty + caret_line.saturating_sub(first) as f32 * LINE + 2.0;
            let nova = self.theme.accent.nova;
            self.plate("sheet-caret", RectF::new(cx, cy, 2.0, LINE - 4.0), PlateStyle::fill(1.0, nova, nova));
        }
        draft.laid(lines, true, (tx, ty), LINE);
        let hint = self.ts(12.0, 400, self.p.text_secondary);
        self.out.push(Prim::Text { pos: (r.x + 22.0, field.y + field_h + 12.0), text: nova_app::keys::caption("Enter — новая строка · ⌘Z — отменить · ⌘S — сохранить · Esc — отмена").into_owned(), style: hint });
        // The footer: «Отмена» and «Сохранить» of size L at the right, as in the shell's dialogs.
        let by = r.y + r.h - 20.0 - Size::L.height();
        let row = [Button::new("Отмена", Size::L).pressed(self.press(Act::SheetCancel)), Button::new("Сохранить", Size::L).tint(Tint::Accent(self.theme.accent.chosen[1])).pressed(self.press(Act::SheetSave))];
        let ground = self.ground();
        let id = self.id("sheet-btn");
        let rects = button::row(self.out, &id, r.x + r.w - 18.0, by, &row, &ground, m);
        self.hit(rects[0], Act::SheetCancel);
        self.hit(rects[1], Act::SheetSave);
    }
}
