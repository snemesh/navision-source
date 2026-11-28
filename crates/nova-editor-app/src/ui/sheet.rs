// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A question before changes would be lost — a tab or the window closed
//! with a document changed («Сохранить», «Не сохранять», «Отменить»), a
//! save over a file changed on the disk («Перезаписать», «Перечитать»,
//! «Отменить») — on a glass sheet over a dimmed body, as macOS asks it.
//! Enter takes the main answer, Esc cancels (the window's keys).

use super::{Act, D};
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::Tint;
use nova_theme::Color;

/// What the user answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Save,
    Discard,
    Cancel,
}

/// The question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    pub title: String,
    pub text: String,
    /// The main button's label («Сохранить», «Сохранить все»).
    pub save: &'static str,
    /// The label of the answer that lets the changes go («Не сохранять»).
    pub discard: &'static str,
}

impl Sheet {
    /// The label of an answer's button.
    pub fn label(&self, a: Answer) -> &'static str {
        match a {
            Answer::Save => self.save,
            Answer::Discard => self.discard,
            Answer::Cancel => "Отменить",
        }
    }
}

const W: f32 = 420.0;
const PAD: f32 = 22.0;

pub(super) fn sheet(d: &mut D, s: &Sheet, body: RectF, m: &mut dyn Measure) {
    let dim = if d.dark { Color::rgba(0.0, 0.0, 0.0, 0.35) } else { Color::rgba(20.0 / 255.0, 20.0 / 255.0, 60.0 / 255.0, 0.12) };
    d.fill("scrim", body, 0.0, dim);
    d.hit(body, Act::Nothing);
    let w = W.min(body.w - 24.0);
    let title = d.ts(15.0, 600, d.ink());
    let text = d.ts(12.5, 400, d.ink2());
    let h = PAD + 22.0 + 6.0 + 18.0 + 22.0 + 32.0 + PAD;
    let r = RectF::new(body.x + (body.w - w) / 2.0, body.y + (body.h - h) / 2.0 - 20.0, w, h);
    d.glass("sheet", r, 18.0);
    d.hit(r, Act::Nothing);
    let t = m.ellipsize(&s.title, w - 2.0 * PAD, &title);
    d.line(r.x + PAD, r.y + PAD, 22.0, t, title);
    let b = m.ellipsize(&s.text, w - 2.0 * PAD, &text);
    d.line(r.x + PAD, r.y + PAD + 28.0, 18.0, b, text);
    let y = r.y + r.h - PAD - 32.0;
    let save_w = d.button_w(s.save, m);
    let cancel_w = d.button_w(s.label(Answer::Cancel), m);
    let mut x = r.x + r.w - PAD - save_w;
    d.button(x, y, s.save, Tint::Accent(d.acc()), Act::Sheet(Answer::Save), m);
    x -= 10.0 + cancel_w;
    d.button(x, y, s.label(Answer::Cancel), Tint::Clear, Act::Sheet(Answer::Cancel), m);
    d.button(r.x + PAD, y, s.discard, Tint::Clear, Act::Sheet(Answer::Discard), m);
}

#[cfg(test)]
mod tests {
    use super::super::tests::{frame, tab, texts, Mono};
    use super::super::{body, Act};
    use super::*;
    use crate::wrap::Glyphs;
    use nova_theme::Mode;

    #[test]
    fn the_question_takes_every_click_and_has_three_answers() {
        let theme = crate::ui::tests::theme();
        let mut tabs = vec![tab("/p/a.rs", "a")];
        let s = Sheet { title: "Сохранить изменения в «a.rs»?".into(), text: "Если не сохранить, изменения пропадут.".into(), save: "Сохранить", discard: "Не сохранять" };
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut tabs, &mut g, Some(&s)), (800.0, 500.0), &theme, Mode::Light, &mut Mono);
        for a in [Answer::Save, Answer::Discard, Answer::Cancel] {
            assert!(b.hits.iter().any(|h| h.act == Act::Sheet(a)), "{a:?}");
        }
        assert!(texts(&b.prims).contains(&s.title));
        assert!(b.field.is_none(), "no caret under the question");
        let scrim = b.hits.iter().position(|h| h.act == Act::Nothing).unwrap();
        assert!(b.hits.iter().position(|h| h.act == Act::Text).unwrap() < scrim, "the text lies under it");
    }
}
