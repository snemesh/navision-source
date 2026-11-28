// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keycaps: the white capsules of Settings › Сочетания and the power menu.

use super::*;
use nova_paint::Thin;

/// Keycap padding; a single glyph still makes a 28 × 28 circle.
pub(super) const KEY_PAD: f32 = 8.0;

/// Width of a keycap: its label plus [`KEY_PAD`] on each side, at least round.
pub(super) fn kbd_width(c: &Ctx, label: &str, m: &mut dyn Measure) -> f32 {
    (m.text_width(label, &c.ts(12.0, 500, c.text_color())) + 2.0 * KEY_PAD).max(Size::S.height())
}

/// A keycap: a hint, not a button, so thinner glass, 28 high. Returns its width.
pub(super) fn kbd(c: &mut Ctx, id: String, x: f32, y: f32, label: &str, m: &mut dyn Measure) -> f32 {
    let color = c.text_color();
    kbd_in(c, id, x, y, label, color, m)
}

/// A keycap with its label in `color` (menus dim theirs).
pub(super) fn kbd_in(c: &mut Ctx, id: String, x: f32, y: f32, label: &str, color: Color, m: &mut dyn Measure) -> f32 {
    const H: f32 = Size::S.height();
    let style = c.ts(12.0, 500, color);
    let tw = m.text_width(label, &style);
    let w = kbd_width(c, label, m);
    let key = Thin::keycap(H, &c.ground(false));
    c.prims.extend(key.prims(&id, RectF::new(x, y, w, H)));
    c.text((x + (w - tw) / 2.0, y + (H - 12.0 * 1.3) / 2.0 - 0.5), label, style);
    w
}
