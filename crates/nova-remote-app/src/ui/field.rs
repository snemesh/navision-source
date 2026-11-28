// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A text field of the app's sheets, drawn one way everywhere: its well, the
//! focus ring, the selection behind the text, the caret, a hint while empty
//! and dots instead of a password. Where a press lands in it ([`caret_at`])
//! is measured with the same style it is drawn with.

use super::{text, Act, Look, Page};
use nova_anim::RectF;
use nova_edit::Field;
use nova_paint::{Measure, PlateStyle, Prim, TextStyle};

/// How far the text sits from the well's left edge.
pub const INSET: f32 = 12.0;
/// The well's height.
pub const H: f32 = 36.0;

/// How a field shows.
pub struct How<'a> {
    pub hint: &'a str,
    pub mono: bool,
    /// A password: dots, never the text.
    pub secret: bool,
}

/// What the field shows: its text, or a dot for each letter of a secret.
pub fn shown(field: &Field, secret: bool) -> String {
    if secret {
        "•".repeat(field.text().chars().count())
    } else {
        field.text().to_owned()
    }
}

/// `field`'s byte offset `at` as an offset in [`shown`].
fn shown_at(field: &Field, secret: bool, at: usize) -> usize {
    if secret {
        field.text()[..at].chars().count() * '•'.len_utf8()
    } else {
        at
    }
}

fn style(look: &Look, how: &How) -> TextStyle {
    let p = look.p();
    if how.mono || how.secret {
        look.mono(13.0, p.text)
    } else {
        look.text(13.0, 400, p.text)
    }
}

/// The field in the well `r`; a press on it does `act`.
#[allow(clippy::too_many_arguments)] // the field, its place, its look and its deed, each needed
pub fn draw(look: &Look, page: &mut Page, id: &str, field: &Field, focused: bool, how: &How, r: RectF, act: Act, m: &mut dyn Measure) {
    let p = look.p();
    if focused {
        look.fill(&mut page.prims, &format!("{id}-ring"), RectF::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0), 12.0, look.accent());
    }
    look.fill(&mut page.prims, id, r, 10.0, p.sheet);
    let style = style(look, how);
    let (tx, ty) = (r.x + INSET, r.y + (r.h - 17.0) / 2.0);
    let shown = shown(field, how.secret);
    if shown.is_empty() {
        text(&mut page.prims, tx, ty, how.hint, TextStyle { color: p.text_tertiary, ..style });
    } else {
        if let Some(sel) = field.selection().filter(|_| focused) {
            let (a, b) = (shown_at(field, how.secret, sel.start), shown_at(field, how.secret, sel.end));
            let x0 = tx + m.text_width(&shown[..a], &style);
            let x1 = tx + m.text_width(&shown[..b], &style);
            let tint = look.accent().with_alpha(0.28);
            page.prims.push(Prim::Plate { id: format!("{id}-sel"), rect: RectF::new(x0, ty - 1.0, x1 - x0, 19.0), style: PlateStyle::fill(3.0, tint, tint) });
        }
        text(&mut page.prims, tx, ty, &shown, style);
    }
    if focused && field.selection().is_none() {
        // A still caret: nothing blinks, so nothing wakes the app while the person looks.
        let cx = tx + m.text_width(&shown[..shown_at(field, how.secret, field.caret())], &style);
        let caret = PlateStyle::fill(0.0, style.color, style.color);
        page.prims.push(Prim::Plate { id: format!("{id}-caret"), rect: RectF::new(cx, ty, 1.5, 17.0), style: caret });
    }
    page.hits.push((r, act));
}

/// The place in `field` nearest to `x`, a press in the well `r`.
pub fn caret_at(look: &Look, field: &Field, how: &How, r: RectF, x: f32, m: &mut dyn Measure) -> usize {
    let style = style(look, how);
    let want = x - (r.x + INSET);
    let text = field.text();
    let shown = shown(field, how.secret);
    let mut best = (0usize, f32::MAX);
    for (at, _) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
        let w = m.text_width(&shown[..shown_at(field, how.secret, at)], &style);
        let d = (w - want).abs();
        if d < best.1 {
            best = (at, d);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_theme::Mode;

    #[test]
    fn a_press_puts_the_caret_between_the_nearest_letters() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Light };
        let how = How { hint: "", mono: true, secret: false };
        let field = Field::new("abcd");
        let r = RectF::new(100.0, 0.0, 300.0, H);
        // Mono: 13 × 0.55 ≈ 7.15 a letter.
        assert_eq!(caret_at(&look, &field, &how, r, 100.0 + INSET + 15.0, &mut Mono), 2);
        assert_eq!(caret_at(&look, &field, &how, r, 0.0, &mut Mono), 0);
        assert_eq!(caret_at(&look, &field, &how, r, 1000.0, &mut Mono), 4);
    }

    #[test]
    fn a_secret_shows_dots_and_its_selection() {
        let theme = theme();
        let look = Look { theme: &theme, mode: Mode::Light };
        let mut field = Field::new("pw!");
        field.select_all();
        let mut page = Page::default();
        let how = How { hint: "", mono: false, secret: true };
        draw(&look, &mut page, "f", &field, true, &how, RectF::new(0.0, 0.0, 200.0, H), Act::StartDeploy, &mut Mono);
        assert_eq!(texts(&page), ["•••"]);
        assert!(page.prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "f-sel")), "the selection shows");
    }
}
