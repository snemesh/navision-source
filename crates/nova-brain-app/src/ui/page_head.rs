// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A page's head in place of the chat («Серверы моделей», «Задачи»,
//! «Освободить место»): its title at the left, its buttons at the right
//! on the same line while both fit; in a narrow window the buttons go
//! under the title, wrapping, so none lies on the title or past the edge
//! (#2121, the lesson of #814).

use super::{BrainAction, B};
use nova_app::Measure;
use nova_paint::Button;

/// The title's line, and the step from it to what is under it.
const TITLE: f32 = 30.0;
const STEP: f32 = 38.0;
/// Between the title and the buttons, and between two buttons.
const GAP: f32 = 16.0;
const BETWEEN: f32 = 8.0;

/// One of the head's buttons: its tag, the button, what a press does.
pub(super) type HeadButton<'a> = (&'a str, Button<'a>, BrainAction);

/// The head `w` wide at `x`, `y`: `title`, then `buttons` in reading order
/// (the last at the right edge); returns the y under it.
pub(super) fn head(b: &mut B, title: &str, buttons: Vec<HeadButton>, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let ts = b.ts(18.0, 600, b.text1());
    let widths: Vec<f32> = buttons.iter().map(|(_, button, _)| button.width(m)).collect();
    let all = widths.iter().sum::<f32>() + BETWEEN * widths.len().saturating_sub(1) as f32;
    let tw = m.text_width(title, &ts);
    if tw + GAP + all <= w {
        b.line(x, y, TITLE, title, ts);
        let mut bx = x + w - all;
        for ((tag, button, action), bw) in buttons.into_iter().zip(widths) {
            b.button(tag, bx, y - 1.0, button, action, m);
            bx += bw + BETWEEN;
        }
        return y + STEP;
    }
    // Narrow: the title on its own line, the buttons under it from the left.
    b.line(x, y, TITLE, m.ellipsize(title, w, &ts), ts);
    let mut by = y + STEP;
    let mut bx = x;
    let mut h = 0.0_f32;
    for ((tag, button, action), bw) in buttons.into_iter().zip(widths) {
        if bx > x && bx + bw > x + w {
            bx = x;
            by += h + BETWEEN;
        }
        h = h.max(button.size.height());
        b.button(tag, bx, by, button, action, m);
        bx += bw + BETWEEN;
    }
    by + h + STEP - TITLE
}
