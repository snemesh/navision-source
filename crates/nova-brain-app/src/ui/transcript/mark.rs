// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A mark between hairlines in the transcript («Запуск 7 · 22:00»,
//! «Автопилот · «задача»: ответил …»): its words wrapped to stay inside the
//! column, the hairlines beside them, and how it is drawn.

use super::super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::{Icon, PlateStyle, TextStyle};

/// A mark of one line.
pub(super) const ONE: f32 = 24.0;
/// Each line of a mark after its first.
const LINE: f32 = 16.0;
/// The glyph and the gap after it, before the words.
const GLYPH: f32 = 18.0;
/// Between the words and a hairline.
const BESIDE: f32 = 10.0;
/// The hairline each side keeps at least, as a share of the column: a long
/// mark («Автопилот» quoting the question it answered) wraps rather than
/// run past the column's edges.
const SIDE: f32 = 0.08;

/// The words of a mark, as they are drawn.
pub(super) fn style(b: &B) -> TextStyle {
    b.ts(11.5, 600, b.text2())
}

/// How wide the words may be in a column `width` wide.
pub(super) fn room(width: f32) -> f32 {
    (width * (1.0 - 2.0 * SIDE) - 2.0 * BESIDE - GLYPH).max(40.0)
}

/// The height of a mark of `lines` lines.
pub(super) fn height(lines: usize) -> f32 {
    ONE + LINE * lines.saturating_sub(1) as f32
}

/// Draws the mark `lines` (the words of `label`, wrapped) with its `icon`
/// in `r`; `view`: the transcript's, for the screen readers' hit.
pub(super) fn draw(b: &mut B, label: &str, lines: &[String], icon: Icon, r: RectF, view: RectF, m: &mut dyn Measure) {
    let st = style(b);
    let words = lines.iter().map(|l| m.text_width(l, &st)).fold(0.0, f32::max);
    let w = (words + GLYPH).min(r.w);
    let mid = r.x + r.w / 2.0;
    let left = mid - w / 2.0;
    let c = b.p.line;
    let y = r.y + r.h / 2.0 - 0.5;
    b.plate("run-line", RectF::new(r.x, y, (left - BESIDE - r.x).max(0.0), 1.0), PlateStyle::fill(0.0, c, c));
    b.plate("run-line", RectF::new(mid + w / 2.0 + BESIDE, y, (r.x + r.w - mid - w / 2.0 - BESIDE).max(0.0), 1.0), PlateStyle::fill(0.0, c, c));
    b.icon(RectF::new(left, r.y + (ONE - 11.0) / 2.0, 11.0, 11.0), icon, b.text2());
    b.hit(RectF::new(left, r.y, w, r.h), BrainAction::Said(label.to_string()));
    for (k, line) in lines.iter().enumerate() {
        b.line(left + GLYPH, r.y + k as f32 * LINE, ONE, line.as_str(), st);
    }
    // For screen readers: a label, over the transcript's own hit (#847).
    let (top, bottom) = (r.y.max(view.y), (r.y + r.h).min(view.y + view.h));
    if bottom > top {
        b.hit(RectF::new(r.x, top, r.w, bottom - top), BrainAction::RunMark(label.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_leaves_its_hairlines_room() {
        let width = 600.0;
        let words = room(width);
        assert!(words + GLYPH + 2.0 * BESIDE <= width * (1.0 - 2.0 * SIDE) + 0.01);
        assert!(words > width / 2.0, "a short mark still fits on one line");
        assert!(room(10.0) >= 40.0, "a narrow column still wraps to some width");
    }

    #[test]
    fn each_line_after_the_first_adds_its_height() {
        assert_eq!(height(1), ONE);
        assert_eq!(height(0), ONE);
        assert_eq!(height(3), ONE + 2.0 * LINE);
    }
}
