// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Comments on the diff's lines (`nova_brain::changes::notes`), as Claude
//! Code's review of its diff: a «+» at the gutter of the line under the
//! pointer starts one; the one being written is a field under its line
//! with «Добавить» and «Отмена»; kept ones stand under their lines with
//! an accent mark and ×; while there are any, the pane's foot says how
//! many, with «Сбросить» and «Отправить агенту». A finding of the agent's
//! review is one too, its mark and head in the colour of how much it
//! matters; one on a line the diff does not show stands under the card's
//! head, with its line named.

use super::super::super::field::{field_of, FieldKey, FieldSpots, Shown, FIELD_H};
use super::super::super::{BrainAction, B};
use super::super::super::diff::Kind;
use super::{rows::Row, ID};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::changes::notes::Note;
use nova_brain::changes::review::Severity;
use nova_brain::words::forge as w;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint};

/// The comment being written: its head, its field, its buttons.
const EDIT: f32 = 26.0 + FIELD_H + 44.0;
/// A kept comment: a line of words and the room around it.
const NOTE_LINE: f32 = 18.0;
const NOTE_PAD: f32 = 9.0;
/// Between the card and the lines above and below it.
const AROUND: f32 = 6.0;
/// The pane's foot while there are comments.
pub(super) const FOOT: f32 = 52.0;
const PLUS: f32 = 18.0;

fn note_style(b: &B) -> nova_paint::TextStyle {
    b.ts(13.0, 400, b.text1())
}

fn wrapped(b: &B, text: &str, w: f32, m: &mut dyn Measure) -> Vec<String> {
    nova_paint::wrap::ranges(text, w, &note_style(b), m).into_iter().map(|r| text[r].trim_end().to_string()).collect()
}

/// How much room `row` (of the file `path`) needs under it, `w` wide.
pub(super) fn under_height(b: &B, app: &BrainApp, path: &str, row: &Row, w: f32, m: &mut dyn Measure) -> f32 {
    let Some(line) = row.number else { return 0.0 };
    let old = row.kind == Kind::Removed;
    let notes = &app.changes.notes;
    if notes.editing.as_ref().is_some_and(|e| e.path == path && e.line == line && e.old() == old) {
        return EDIT + 2.0 * AROUND;
    }
    notes.on(path, line, old).map_or(0.0, |(_, n)| note_height(b, n, false, w, m))
}

/// A kept comment's height, `w` wide, with the room around it; `named`:
/// its head names its line.
pub(super) fn note_height(b: &B, n: &Note, named: bool, w: f32, m: &mut dyn Measure) -> f32 {
    let head = if n.found.is_some() || named { NOTE_LINE } else { 0.0 };
    head + wrapped(b, &n.text, w - 2.0 * NOTE_PAD - 30.0, m).len() as f32 * NOTE_LINE + 2.0 * NOTE_PAD + 2.0 * AROUND
}

/// The colour of how much a finding matters; the person's own: the accent.
fn ink(b: &B, found: Option<Severity>) -> nova_theme::Color {
    match found {
        Some(Severity::Bug) => b.theme.accent.danger,
        Some(Severity::Risk) => b.theme.accent.warning,
        Some(Severity::Nit) => b.text2(),
        None => b.theme.accent.nova,
    }
}

/// The «+» of the line `k` at the gutter of `r`, while the pointer is on it.
pub(super) fn plus(b: &mut B, k: usize, r: RectF) {
    let on = b.hover.is_some_and(|(x, y)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
    b.hit(r, BrainAction::Pane(ID, format!("line:{k}")));
    if !on {
        return;
    }
    let s = RectF::new(r.x + 4.0, r.y + (r.h - PLUS) / 2.0, PLUS, PLUS);
    let accent = b.theme.accent.nova;
    b.plate("note-plus", s, PlateStyle::fill(5.0, accent, accent));
    b.icon(RectF::new(s.x + 3.0, s.y + 3.0, PLUS - 6.0, PLUS - 6.0), Icon::Plus, nova_theme::Color::WHITE);
    b.hit(s, BrainAction::Pane(ID, format!("note:{k}")));
}

/// What stands under `row` in `r` (as wide as the card's lines, from `y`).
pub(super) fn under(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, path: &str, row: &Row, r: RectF, m: &mut dyn Measure) {
    let Some(line) = row.number else { return };
    let old = row.kind == Kind::Removed;
    let notes = &app.changes.notes;
    let c = RectF::new(r.x, r.y + AROUND, r.w, r.h - 2.0 * AROUND);
    if let Some(e) = notes.editing.as_ref().filter(|e| e.path == path && e.line == line && e.old() == old) {
        b.frost("note-edit", c, 10.0);
        let head = b.ts(11.5, 600, b.text2());
        b.line(c.x + 12.0, c.y + 4.0, 22.0, w::note_on(line), head);
        let action = BrainAction::Pane(ID, "note-text".into());
        let shown = Shown { key: FieldKey::Note, action, draft: &e.draft, shown: e.draft.text().to_string(), hint: w::note_hint() };
        field_of(b, spots, shown, RectF::new(c.x + 12.0, c.y + 26.0, c.w - 24.0, FIELD_H), e.typing, m);
        let by = c.y + 26.0 + FIELD_H + (44.0 - Size::S.height()) / 2.0;
        let add = Button::new(w::note_add(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(e.draft.text().trim().is_empty());
        let aw = b.button("note-add", c.x + 12.0, by, add, BrainAction::Pane(ID, "note-save".into()), m);
        b.button("note-cancel", c.x + 12.0 + aw + 8.0, by, Button::new(w::note_cancel(), Size::S), BrainAction::Pane(ID, "note-cancel".into()), m);
        return;
    }
    let Some((i, n)) = notes.on(path, line, old) else { return };
    kept(b, i, n, None, r, m);
}

/// The kept comment `i` in `r` (with the room around it); `line` named in
/// its head when the diff does not show it.
pub(super) fn kept(b: &mut B, i: usize, n: &Note, line: Option<u32>, r: RectF, m: &mut dyn Measure) {
    let c = RectF::new(r.x, r.y + AROUND, r.w, r.h - 2.0 * AROUND);
    b.selfrost("note", c, 10.0);
    let accent = ink(b, n.found);
    b.plate("note-mark", RectF::new(c.x, c.y + 6.0, 3.0, c.h - 12.0), PlateStyle::fill(1.5, accent, accent));
    let mut y = c.y + NOTE_PAD;
    let head = match (n.found, line) {
        (Some(f), Some(l)) => Some(crate::words::forge::found_on(l, f.word())),
        (Some(f), None) => Some(f.word().to_string()),
        (None, Some(l)) => Some(w::note_on(l)),
        (None, None) => None,
    };
    if let Some(head) = head {
        let hs = b.ts(11.5, 600, accent);
        b.line(c.x + NOTE_PAD + 4.0, y, NOTE_LINE, head, hs);
        y += NOTE_LINE;
    }
    let st = note_style(b);
    for (k, l) in wrapped(b, &n.text, c.w - 2.0 * NOTE_PAD - 30.0, m).into_iter().enumerate() {
        b.line(c.x + NOTE_PAD + 4.0, y + k as f32 * NOTE_LINE, NOTE_LINE, l, st);
    }
    let x = RectF::new(c.x + c.w - 26.0, c.y + 6.0, 20.0, 20.0);
    b.icon(RectF::new(x.x + 4.0, x.y + 4.0, 12.0, 12.0), Icon::Close, b.text2());
    b.hit(x, BrainAction::Pane(ID, format!("note-del:{i}")));
    b.hit(RectF::new(c.x, c.y, c.w - 30.0, c.h), BrainAction::Pane(ID, format!("note-edit:{i}")));
}

/// The pane's foot in `r` while there are comments.
pub(super) fn foot(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let n = app.changes.notes.list.len();
    let f = RectF::new(r.x + 8.0, r.y + r.h - FOOT + 4.0, r.w - 16.0, FOOT - 10.0);
    b.raised("notes-foot", f, 12.0);
    let st = b.ts(13.0, 500, b.text1());
    let busy = app.working();
    let words = if busy { format!("{} · {}", w::notes_count(n), w::notes_wait()) } else { w::notes_count(n) };
    let by = f.y + (f.h - Size::S.height()) / 2.0;
    let send = Button::new(w::notes_send(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(busy);
    let sx = f.x + f.w - 10.0 - send.width(m);
    b.button("notes-send", sx, by, send, BrainAction::Pane(ID, "notes-send".into()), m);
    let clear = Button::new(w::notes_clear(), Size::S);
    let cw = clear.width(m);
    b.button("notes-clear", sx - 8.0 - cw, by, clear, BrainAction::Pane(ID, "notes-clear".into()), m);
    b.line(f.x + 14.0, f.y, f.h, m.ellipsize(&words, sx - 8.0 - cw - f.x - 24.0, &st), st);
}
