// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Заметки»: the field the user writes a note in, what it is (a chip per
//! kind) and who it is for (all, or works), «Записать» and the line that
//! says who hears it and when; then the notes that stand, the latest
//! first, each with its author, its kind, whom it is for, when, and
//! «Убрать», which asks why in place.

use super::{act, toggle_chip, BoardAct, CARD_PAD};
use crate::ui::field::{field_of, FieldKey, FieldSpots, Shown, FIELD_H};
use crate::ui::project::{lined, lines_height, Lined};
use crate::ui::B;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::board::{Field, Kind, Told};
use nova_brain::words::board as w;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, PlateStyle, Tint};

/// The note's field: this many lines at least, and grows up to…
const LINES: (usize, usize) = (2, 8);
const CHIPS: f32 = 28.0;

fn text_w(w: f32) -> f32 {
    w - 2.0 * CARD_PAD
}

/// The card's height at inside width `inner`.
pub(super) fn height(b: &B, app: &BrainApp, inner: f32, m: &mut dyn Measure) -> f32 {
    let page = app.board();
    let field = lines_height(b, &page.note.text, inner, LINES, m);
    let sees = said_h(b, &app.board_sees(), inner, m);
    let mut h = 56.0 + field + 10.0 + CHIPS + 8.0 + sees + 14.0;
    for told in standing(app) {
        h += note_h(b, app, told, inner, m);
    }
    h
}

fn said_h(b: &B, text: &str, w: f32, m: &mut dyn Measure) -> f32 {
    let st = b.ts(12.0, 400, b.text2());
    nova_paint::wrap::ranges(text, w, &st, m).len() as f32 * 17.0
}

/// The notes that stand, the latest first.
fn standing(app: &BrainApp) -> Vec<&Told> {
    app.board().view.as_ref().map_or(Vec::new(), |v| v.notes.iter().rev().collect())
}

fn note_h(b: &B, app: &BrainApp, told: &Told, inner: f32, m: &mut dyn Measure) -> f32 {
    let st = b.ts(14.0, 400, b.text1());
    let lines = nova_paint::wrap::ranges(&told.note.text, inner, &st, m).len().max(1) as f32 * 20.0;
    let removing = app.board().removing.as_ref().is_some_and(|(id, _)| *id == told.note.id);
    24.0 + 6.0 + lines + 14.0 + if removing { FIELD_H + 24.0 + 12.0 + Size::M.height() } else { 0.0 }
}

/// The card in `r`.
pub(super) fn card(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, r: RectF, focused: bool, m: &mut dyn Measure) {
    let page = app.board();
    b.frost("bd-notes", r, 14.0);
    let (x, inner) = (r.x + CARD_PAD, text_w(r.w));
    let hs = b.ts(15.0, 600, b.text1());
    b.line(x, r.y + 12.0, 24.0, w::notes(), hs);
    let ss = b.ts(12.0, 400, b.text2());
    b.line(x, r.y + 34.0, 16.0, m.ellipsize(w::notes_sub(), inner, &ss), ss);
    let mut y = r.y + 56.0;
    let fh = lines_height(b, &page.note.text, inner, LINES, m);
    let field = Lined { draft: &page.note.text, hint: w::note_hint(), action: act(BoardAct::Field(Field::Note)) };
    lined(b, &mut spots.board, field, RectF::new(x, y, inner, fh), focused && page.focus == Some(Field::Note), m);
    y += fh + 10.0;
    // What it is, who it is for, «Записать».
    let ls = b.ts(12.5, 400, b.text2());
    let mut cx = x;
    b.line(cx, y, CHIPS, w::it_is(), ls);
    cx += m.text_width(w::it_is(), &ls) + 8.0;
    for (kind, label) in [(Kind::Decision, w::decision()), (Kind::Contract, w::contract()), (Kind::Finding, w::finding())] {
        let tag = format!("bd-kind-{}", kind.word());
        cx += toggle_chip(b, &tag, (cx, y), label, page.note.kind == kind, act(BoardAct::Kind(kind)), m) + 6.0;
    }
    cx += 10.0;
    b.line(cx, y, CHIPS, w::for_works(), ls);
    cx += m.text_width(w::for_works(), &ls) + 8.0;
    cx += toggle_chip(b, "bd-for-all", (cx, y), w::for_all(), page.note.for_items.is_empty(), act(BoardAct::For(None)), m) + 6.0;
    let write = Button::new(w::write(), Size::M).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(page.busy() || page.note.text.is_blank());
    let ww = write.width(m);
    let right = x + inner - ww;
    for work in page.open_works() {
        let id = &work.item.id;
        let on = page.note.for_items.contains(id);
        let st = b.ts(12.5, 500, b.text2());
        if cx + m.text_width(id, &st) + 22.0 > right - 8.0 {
            break;
        }
        cx += toggle_chip(b, &format!("bd-for-{id}"), (cx, y), id, on, act(BoardAct::For(Some(id.clone()))), m) + 6.0;
    }
    b.button("bd-write", right, y - 2.0, write, act(BoardAct::Write), m);
    y += CHIPS + 8.0;
    let sees = app.board_sees();
    let st = b.ts(12.0, 400, b.text2());
    for range in nova_paint::wrap::ranges(&sees, inner, &st, m) {
        b.line(x, y, 17.0, sees[range].trim().to_string(), st);
        y += 17.0;
    }
    y += 14.0;
    for told in standing(app) {
        let h = note_h(b, app, told, inner, m);
        note(b, app, spots, told, RectF::new(x, y, inner, h), focused, m);
        y += h;
    }
}

/// One note in `r`: who wrote it, its kind, whom it is for and when, «Убрать»; its words.
fn note(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, told: &Told, r: RectF, focused: bool, m: &mut dyn Measure) {
    let page = app.board();
    let n = &told.note;
    b.ids.item(Some(nova_paint::Ids::key(&format!("note-{}", n.id))));
    let hair = b.p.hair_soft;
    b.plate("bd-note-line", RectF::new(r.x, r.y, r.w, 1.0), PlateStyle::fill(0.0, hair, hair));
    let y = r.y + 10.0;
    let author = app.board_author(told);
    let als = b.ts(12.5, 600, b.text1());
    b.line(r.x, y, 20.0, author.clone(), als);
    let mut x = r.x + m.text_width(&author, &als) + 8.0;
    let (label, color) = match n.kind {
        Kind::Contract => (w::contract(), b.theme.accent.nova),
        Kind::Finding => (w::finding(), b.theme.accent.warning),
        Kind::Decision | Kind::Unknown => (w::decision(), b.text2()),
    };
    let ks = b.ts(11.5, 500, color);
    let kw = m.text_width(label, &ks) + 14.0;
    let tint = color.with_alpha(if b.dark { 0.16 } else { 0.11 });
    b.plate("bd-note-kind", RectF::new(x, y + 1.0, kw, 18.0), PlateStyle::fill(6.0, tint, tint));
    b.line(x + 7.0, y + 1.0, 18.0, label, ks);
    x += kw + 8.0;
    let qs = b.ts(12.0, 400, b.p.text_tertiary);
    if !n.for_items.is_empty() {
        let fw = format!("{} {}", w::for_works(), n.for_items.join(", "));
        b.line(x, y, 20.0, fw.clone(), qs);
    }
    let removing = page.removing.as_ref().filter(|(id, _)| *id == n.id);
    if removing.is_none() {
        let remove = Button::new(w::remove(), Size::S);
        let rw = remove.width(m);
        b.button(&format!("bd-remove-{}", n.id), r.x + r.w - rw, y - 1.0, remove, act(BoardAct::Remove(n.id)), m);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let when = nova_brain::tasks::board::ago(now, n.at);
        let ww = m.text_width(&when, &qs);
        b.line(r.x + r.w - rw - 10.0 - ww, y, 20.0, when, qs);
    }
    let ts = b.ts(14.0, 400, b.text1());
    let mut ty = y + 26.0;
    for range in nova_paint::wrap::ranges(&n.text, r.w, &ts, m) {
        b.line(r.x, ty, 20.0, n.text[range].trim().to_string(), ts);
        ty += 20.0;
    }
    if let Some((_, draft)) = removing {
        ty += 6.0;
        let ls = b.ts(12.0, 500, b.text2());
        b.line(r.x, ty, 18.0, w::why_remove(), ls);
        ty += 22.0;
        let shown = Shown { key: FieldKey::Board(Field::Removal), action: act(BoardAct::Field(Field::Removal)), draft,
            shown: draft.text().to_string(), hint: w::why_remove_hint() };
        field_of(b, spots, shown, RectF::new(r.x, ty, r.w, FIELD_H), focused && page.focus == Some(Field::Removal), m);
        ty += FIELD_H + 10.0;
        let yes = Button::new(w::remove(), Size::M).tint(Tint::Accent(b.theme.accent.danger)).disabled(page.busy());
        let yw = b.button("bd-remove-yes", r.x, ty, yes, act(BoardAct::RemoveYes), m);
        b.button("bd-remove-no", r.x + yw + 8.0, ty, Button::new(w::cancel(), Size::M), act(BoardAct::RemoveNo), m);
    }
    b.ids.item(None);
}
