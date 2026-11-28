// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The kit's controls inside sheets: a toggle (`nova_paint`'s, dead with a reason),
//! segments as wide as their row (`.seg.wide`, the plate sliding to a new
//! choice as `nova_app::slide` has it) and one-line text fields (`.fld`) on `nova-edit`,
//! remembering where their letters were drawn so a click puts the caret.

use super::{Act, D};
use crate::sheet::FieldId;
use nova_anim::RectF;
use nova_app::Measure;
use nova_edit::Field;
use nova_paint::{Glass, PlateStyle, Thin, Tint, Toggle, GROOVE_INSET};

pub const TOGGLE: (f32, f32) = nova_paint::toggle::SIZE;
pub const SEG_H: f32 = 32.0;
pub const FIELD_H: f32 = 36.0;
const FIELD_PAD: f32 = 14.0;

/// Where one field's letters were drawn: byte offsets in its text and x.
#[derive(Debug, Clone)]
struct Spot {
    field: FieldId,
    stops: Vec<(usize, f32)>,
}

/// The fields as last drawn.
#[derive(Debug, Default)]
pub struct FieldSpots(Vec<Spot>);

impl FieldSpots {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// The place in `field`'s text nearest to `x`.
    pub fn at(&self, field: FieldId, x: f32) -> Option<usize> {
        let spot = self.0.iter().find(|s| s.field == field)?;
        spot.stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|s| s.0)
    }
}

/// A toggle with its top-left at (`x`, `y`); dead for the reason `dead`,
/// which a click on it says.
pub(super) fn toggle(d: &mut D, x: f32, y: f32, on: bool, act: Act, dead: Option<&str>) {
    let ground = d.ground();
    let t = Toggle::new(on).disabled(dead.is_some());
    d.out.extend(t.prims(&format!("tg-{x}-{y}"), x, y, d.acc, d.theme.chrome.knob, &ground));
    d.hit(Toggle::rect(x, y), dead.map_or(act, |why| Act::Why(why.to_string())));
}

/// Segments `key` filling `r` (32 high), one per label, `chosen` chosen:
/// the glass plate under the labels where it is on its way there; `act`
/// for each.
pub(super) fn segments(d: &mut D, key: &'static str, r: RectF, labels: &[&str], chosen: usize, act: impl Fn(usize) -> Act, m: &mut dyn Measure) {
    let ground = d.ground();
    d.out.extend(Thin::groove(SEG_H, None, &ground).prims(&format!("seg-{key}"), RectF::new(r.x, r.y, r.w, SEG_H)));
    let n = labels.len().max(1) as f32;
    let ph = SEG_H - 2.0 * GROOVE_INSET;
    let sw = (r.w - 2.0 * GROOVE_INSET) / n;
    let segs: Vec<RectF> = (0..labels.len()).map(|i| RectF::new(r.x + GROOVE_INSET + i as f32 * sw, r.y + GROOVE_INSET, sw, ph)).collect();
    let plate = d.plates.lay(key, chosen, &segs);
    d.out.extend(plate.prims(&format!("seg-{key}-on"), Glass::in_groove(ph, Tint::Clear, &ground)));
    for ((i, label), &s) in labels.iter().enumerate().zip(&segs) {
        let st = d.ts(13.0, 600, if i == chosen { d.ink() } else { d.ink2() });
        let tw = m.text_width(label, &st);
        d.line(s.x + (s.w - tw) / 2.0, s.y - 0.5, ph, *label, st);
        d.hit(s, act(i));
    }
}

/// A text field in `r`: `focused` shows its caret and ring, `bad` a red
/// ring, `secret` a dot per letter, `hint` when empty.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
pub(super) fn field(d: &mut D, r: RectF, id: FieldId, f: &Field, focused: bool, bad: bool, secret: bool, hint: &str, m: &mut dyn Measure) {
    let ground = d.ground();
    if bad || focused {
        let c = if bad { d.danger() } else { d.acc[1] };
        let mut drops = vec![(0.0, 0.0, 2.0, c)];
        if !bad {
            drops.insert(0, (0.0, 0.0, 5.0, c.with_alpha(0.2)));
        }
        d.drops("fld-ring", r, 12.0, &drops);
    }
    let groove = Thin::groove(FIELD_H, None, &ground);
    let style = PlateStyle { radius: 12.0, ..groove.plate };
    d.plate("fld", r, style);
    d.hit(r, Act::Field(id));
    let text = f.text();
    // A dot a letter, as a reader counts them (👍🏽 is one).
    let real: Vec<usize> = nova_edit::grapheme::boundaries(text).collect();
    let shown: String = if secret { "•".repeat(real.len() - 1) } else { text.to_string() };
    let st = d.ts(14.0, 500, d.ink());
    let (x0, w) = (r.x + FIELD_PAD, r.w - 2.0 * FIELD_PAD);
    // Every place between letters as shown, measured in one go.
    let drawn = m.caret_stops(&shown, &st);
    let last_place = real.len().min(drawn.len()) - 1;
    let char_of = |at: usize| real.iter().position(|&p| p >= at).unwrap_or(last_place).min(last_place);
    let caret = char_of(f.caret());
    // The letters that fit, the caret among them.
    let (first, last) = nova_paint::field_span(&drawn[..=last_place], caret, w);
    let stops: Vec<(usize, f32)> = (first..=last).map(|k| (real[k], x0 + drawn[k].1 - drawn[first].1)).collect();
    if text.is_empty() {
        let hs = d.ts(14.0, 500, d.ink3());
        d.line(x0, r.y, r.h, hint, hs);
    }
    if let Some(sel) = f.selection().filter(|_| focused) {
        let (a, z) = (char_of(sel.start).clamp(first, last), char_of(sel.end).clamp(first, last));
        if a < z {
            let (xa, xz) = (stops[a - first].1, stops[z - first].1);
            let c = d.acc[1].with_alpha(if d.dark { 0.55 } else { 0.28 });
            d.fill("fld-sel", RectF::new(xa, r.y + 8.0, xz - xa, r.h - 16.0), 3.0, c);
        }
    }
    d.line(x0, r.y, r.h, shown[drawn[first].0..drawn[last].0].to_string(), st);
    if focused {
        d.field = Some(r);
        if d.focused && f.selection().is_none() {
            let x = stops[caret - first].1;
            let c = d.acc[1];
            d.fill("fld-caret", RectF::new(x, r.y + 9.0, 2.0, r.h - 18.0), 1.0, c);
        }
    }
    d.fields.0.push(Spot { field: id, stops });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_land_on_the_nearest_place() {
        let spots = FieldSpots(vec![Spot { field: FieldId::Name, stops: vec![(0, 10.0), (1, 20.0), (2, 30.0)] }]);
        assert_eq!(spots.at(FieldId::Name, 24.0), Some(1));
        assert_eq!(spots.at(FieldId::Name, 500.0), Some(2));
        assert_eq!(spots.at(FieldId::Pass, 10.0), None);
    }
}
