// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The caption of a hovered overlay button: what it does, in a small chip
//! over it, kept on the output. The panel's buttons and the thumbnail's
//! use it.

use crate::chrome::Ctx;
use crate::Measure;
use nova_anim::RectF;

/// `text` over the button `at`, centred on it.
pub(super) fn caption(c: &mut Ctx, id: &str, text: &str, at: RectF, m: &mut dyn Measure) {
    let st = c.ts(12.0, 500, c.text_color());
    let (w, h) = ((m.text_width(text, &st) + 20.0).round(), 26.0);
    let (ow, _) = c.input.output;
    let x = (at.x + at.w / 2.0 - w / 2.0).round().clamp(4.0, (ow - w - 4.0).max(4.0));
    let r = RectF::new(x, (at.y - 8.0 - h).max(4.0), w, h);
    let plate = if c.dark() { c.glass_strong(9.0) } else { c.chip(9.0) };
    c.raised(id, r, plate, &c.chip_drops());
    c.text((r.x + 10.0, r.y + (h - 12.0 * 1.3) / 2.0), text, st);
}
