// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One-line text fields of the «Агенты» forms and the project page: the
//! part of the text that fits (the caret always in view), the selection,
//! the caret, a hint when empty, and where the letters were drawn, so a
//! click puts the caret there. A key field draws a dot for every letter.
//! The project's instructions are lines: their view ([`DraftView`]) is
//! kept here with the rest of the page's fields.

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::profiles::{Form, FormField};
use nova_brain::Draft;
use crate::draft::DraftView;
use nova_paint::PlateStyle;

/// A field of a form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKey {
    Profile(FormField),
    Project(nova_brain::project::Field),
    /// The commit author's form in «Изменения».
    Author(nova_brain::forge::author::AuthorField),
    /// A comment on a line of «Изменения».
    Note,
    /// A chat's name in the header («Переименовать»).
    Name,
    /// «Отложить → Своё время…».
    Snooze,
    /// A field of «Настроить».
    Kit(nova_brain::kit::form::Field),
    /// A field of «Доска проекта».
    Board(nova_brain::board::Field),
}

impl From<FormField> for FieldKey {
    fn from(f: FormField) -> Self {
        FieldKey::Profile(f)
    }
}

/// Where one field's letters were drawn: byte offsets in its text and x.
#[derive(Debug, Clone)]
struct Spot {
    field: FieldKey,
    rect: RectF,
    stops: Vec<(usize, f32)>,
}

impl From<nova_brain::board::Field> for FieldKey {
    fn from(f: nova_brain::board::Field) -> Self {
        FieldKey::Board(f)
    }
}

impl From<nova_brain::project::Field> for FieldKey {
    fn from(f: nova_brain::project::Field) -> Self {
        FieldKey::Project(f)
    }
}

/// The fields as last drawn.
#[derive(Debug, Default)]
pub struct FieldSpots {
    spots: Vec<Spot>,
    /// The project's instructions as drawn, for the pointer and the arrows.
    pub notes: DraftView,
    /// The board's note being written, as drawn.
    pub board: DraftView,
}

impl FieldSpots {
    pub(super) fn clear(&mut self) {
        self.spots.clear();
    }

    /// The place in `field`'s text nearest to `x`.
    pub fn at(&self, field: impl Into<FieldKey>, x: f32) -> Option<usize> {
        let field = field.into();
        let spot = self.spots.iter().find(|s| s.field == field)?;
        spot.stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|s| s.0)
    }

    /// Where `field` is.
    pub fn rect(&self, field: impl Into<FieldKey>) -> Option<RectF> {
        let field = field.into();
        self.spots.iter().find(|s| s.field == field).map(|s| s.rect)
    }
}

pub const FIELD_H: f32 = 36.0;
const INSET: f32 = 12.0;

/// What a field shows and does.
pub(super) struct Shown<'a> {
    pub key: FieldKey,
    pub action: BrainAction,
    pub draft: &'a Draft,
    /// The text as drawn (dots for a key).
    pub shown: String,
    pub hint: &'a str,
}

/// Draw `form`'s `field` in `r`; `caret`: it has the keyboard.
pub(super) fn field(b: &mut B, spots: &mut FieldSpots, form: &Form, field: FormField, r: RectF, caret: bool, m: &mut dyn Measure) {
    let shown = Shown { key: field.into(), action: BrainAction::ProfileField(field), draft: form.field(field), shown: form.shown(field), hint: form.hint(field) };
    field_of(b, spots, shown, r, caret, m);
}

/// Draw a field in `r`; `caret`: it has the keyboard.
pub(super) fn field_of(b: &mut B, spots: &mut FieldSpots, what: Shown, r: RectF, caret: bool, m: &mut dyn Measure) {
    b.raised("pf-field", r, 10.0);
    b.hit(r, what.action.clone());
    let draft = what.draft;
    let text = draft.text();
    let shown = what.shown;
    let field = what.key;
    let st = b.ts(13.5, 400, b.text1());
    let (x0, w) = (r.x + INSET, r.w - 2.0 * INSET);
    // Every place between letters, in the text and as shown (one dot a
    // letter for a key), the shown ones measured in one go.
    let real: Vec<usize> = nova_edit::grapheme::boundaries(text).collect();
    let drawn = m.caret_stops(&shown, &st);
    let last_place = real.len().min(drawn.len()) - 1;
    let char_of = |at: usize| real.iter().position(|&p| p >= at).unwrap_or(last_place).min(last_place);
    let caret_at = char_of(draft.caret());
    // The visible letters: the caret among them, as many as fit.
    let (first, last) = nova_paint::field_span(&drawn[..=last_place], caret_at, w);
    let stops: Vec<(usize, f32)> = (first..=last).map(|k| (real[k], x0 + drawn[k].1 - drawn[first].1)).collect();
    if text.is_empty() {
        let hs = b.ts(13.5, 400, b.text2().with_alpha(0.7));
        b.line(x0, r.y, r.h, m.ellipsize(&nova_app::keys::caption(what.hint), w, &hs), hs);
    }
    if let Some(sel) = draft.selection().filter(|_| caret) {
        let (a, z) = (char_of(sel.start).clamp(first, last), char_of(sel.end).clamp(first, last));
        if a < z {
            let (xa, xz) = (stops[a - first].1, stops[z - first].1);
            b.highlight(RectF::new(xa, r.y + 8.0, xz - xa, r.h - 16.0));
        }
    }
    b.line(x0, r.y, r.h, shown[drawn[first].0..drawn[last].0].to_string(), st);
    if caret && draft.selection().is_none() {
        let c = b.theme.accent.nova;
        let x = stops[caret_at - first].1;
        b.plate("pf-caret", RectF::new(x, r.y + 9.0, 2.0, r.h - 18.0), PlateStyle::fill(1.0, c, c));
    }
    spots.spots.push(Spot { field, rect: r, stops });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_lands_on_the_nearest_place() {
        let spots = FieldSpots { spots: vec![Spot { field: FieldKey::Profile(FormField::Url), rect: RectF::new(0.0, 0.0, 100.0, 36.0), stops: vec![(0, 10.0), (1, 20.0), (2, 30.0)] }], ..FieldSpots::default() };
        assert_eq!(spots.at(FormField::Url, 24.0), Some(1));
        assert_eq!(spots.at(FormField::Url, 500.0), Some(2));
        assert_eq!(spots.at(FormField::Name, 10.0), None);
    }
}
