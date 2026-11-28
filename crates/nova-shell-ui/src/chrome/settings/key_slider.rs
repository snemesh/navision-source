// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A slider row of the keyboard's pages, as macOS «Клавиатура» draws its
//! repeat sliders: the track at the right, what each end means under it
//! («Медленно» … «Быстро»), the value now in the row's subtitle.

use super::*;
use nova_paint::{slider, Slider};
use nova_settings::KeySlider;

/// The width of a slider.
const SLIDER_W: f32 = 240.0;
/// The captions of the ends under the track: their line and size.
const ENDS: (f32, f32) = (15.0, 11.0);

/// What each end of `k` means.
pub(super) fn ends(k: KeySlider) -> (&'static str, &'static str) {
    match k {
        KeySlider::RepeatRate => ("Медленно", "Быстро"),
        KeySlider::RepeatDelay => ("Долго", "Коротко"),
        KeySlider::SlowDelay => ("Коротко", "Долго"),
        KeySlider::BounceInterval => ("0,1 с", "1 с"),
    }
}

/// A row `id`, `title` with the slider of `k` at `value`; `sub` before the
/// value in words («Как быстро повторяется зажатая клавиша · 25 в секунду»).
pub(super) fn row(c: &mut Ctx, g: &mut Group, (id, title, sub): (&str, &str, &str), k: KeySlider, value: u32, m: &mut dyn Measure) {
    let sw = SLIDER_W.min(g.width() * 0.45);
    let words = k.words(value);
    let sub = if sub.is_empty() { words } else { format!("{sub} · {words}") };
    let placed = g.row(c, Row::new(id, title, &sub, Trail::Space(sw, slider::HEIGHT + ENDS.0)), m);
    let track = RectF::new(placed.control.x, placed.control.y, placed.control.w, slider::HEIGHT);
    let s = Slider { value: k.place(value), accent: c.accent(), tip: None, disabled: false };
    let ground = c.ground(false);
    c.prims.extend(s.prims(&format!("{id}-slider"), track, &ground, c.pal().track, c.input.theme.chrome.knob, m));
    let st = c.ts(ENDS.1, 500, c.text2());
    let (lo, hi) = ends(k);
    let y = track.y + track.h + (ENDS.0 - ENDS.1 * 1.3) / 2.0;
    c.text((track.x, y), lo, st);
    let hw = m.text_width(hi, &st);
    c.text((track.x + track.w - hw, y), hi, st);
    let hit = RectF::new(track.x - slider::KNOB / 2.0, track.y - 4.0, track.w + slider::KNOB, track.h + 8.0);
    c.hits.push(Hit { rect: hit, action: Action::Slide(SliderKey::Key(k), track) });
}
