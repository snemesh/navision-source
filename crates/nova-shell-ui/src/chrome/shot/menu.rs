// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The thumbnail's menu (a right click on it): the picture's text to the
//! clipboard, the file in Files, the file into the trash, or the thumbnail away. It stands over the card's
//! corner, opening upward.

use super::{ShotHit, ThumbView};
use crate::chrome::Ctx;
use crate::Measure;
use nova_anim::RectF;
use nova_paint::{Icon, PlateStyle, TextStyle};

const ROW_H: f32 = 32.0;
const PAD: f32 = 6.0;
const W: f32 = 210.0;

/// The menu's lines: icon, words, what a click does, whether it destroys.
pub(super) fn items() -> [(Icon, &'static str, ShotHit, bool); 4] {
    [(Icon::MarkText, "Скопировать текст", ShotHit::ThumbText, false), (Icon::Folder, "Показать в Файлах", ShotHit::ThumbReveal, false), (Icon::Trash, "Удалить", ShotHit::ThumbTrash, true), (Icon::Close, "Убрать миниатюру", ShotHit::ThumbClose, false)]
}

/// Where the menu stands for the card `card` on an output `output` wide:
/// over the card, its right edge on the card's, kept on the output.
pub(super) fn place(card: RectF, output: (f32, f32)) -> RectF {
    let h = 2.0 * PAD + items().len() as f32 * ROW_H;
    let x = (card.x + card.w - W).clamp(4.0, (output.0 - W - 4.0).max(4.0));
    let above = card.y - 8.0 - h;
    let y = if above >= 4.0 { above } else { (card.y + card.h + 8.0).min(output.1 - h - 4.0) };
    RectF::new(x, y, W, h)
}

pub(super) fn menu(c: &mut Ctx, t: &ThumbView, hits: &mut Vec<(RectF, ShotHit)>, m: &mut dyn Measure) {
    let r = place(t.rect, c.input.output);
    // Solid, not glass: the screen behind must not show through the words.
    let fill = c.pal().solid_window.with_alpha(1.0);
    let style = PlateStyle { rim: c.pal().rim, ring: c.pal().hair_soft, ..PlateStyle::fill(12.0, fill, fill) };
    c.raised("shot-menu", r, style, &c.glass_drops());
    hits.push((r, ShotHit::ThumbMenu));
    let st = c.ts(13.5, 500, c.text_color());
    let danger = c.input.theme.accent.danger;
    let mut y = r.y + PAD;
    for (i, (icon, words, hit, destroys)) in items().into_iter().enumerate() {
        let row = RectF::new(r.x + PAD, y, r.w - 2.0 * PAD, ROW_H);
        if t.hot == Some(hit) {
            let tint = c.pal().hover;
            c.plate(format!("shot-menu-lit-{i}"), row, PlateStyle::fill(8.0, tint, tint));
        }
        let ink = if destroys { danger } else { c.text_color() };
        c.icon(RectF::new(row.x + 10.0, y + (ROW_H - 16.0) / 2.0, 16.0, 16.0), icon, if destroys { danger } else { c.text2() });
        let words = m.ellipsize(words, row.w - 46.0, &st);
        c.text((row.x + 36.0, y + (ROW_H - 13.5 * 1.3) / 2.0), words, TextStyle { color: ink, ..st });
        hits.push((row, hit));
        y += ROW_H;
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;
    use super::*;

    #[test]
    fn the_menu_opens_over_the_card_and_offers_the_trash() {
        let card = RectF::new(1666.0, 870.0, 234.0, 136.0);
        let r = place(card, (1920.0, 1080.0));
        assert!(r.y + r.h <= card.y && (r.x + r.w - (card.x + card.w)).abs() < 0.01, "{r:?}");
        let theme = theme();
        let input = input(&theme);
        let scene = build_shot(&input, &ShotView { thumb: Some(ThumbView { menu: true, hover: false, ..thumb(card) }), ..Default::default() }, &mut Mono);
        for hit in [ShotHit::ThumbText, ShotHit::ThumbReveal, ShotHit::ThumbTrash, ShotHit::ThumbClose] {
            let (row, _) = scene.hits.iter().find(|(r, h)| *h == hit && r.y < card.y).unwrap();
            assert_eq!(scene.hit(row.x + 20.0, row.y + 10.0), Some(hit));
        }
        assert!(texts(&scene).iter().any(|t| t == "Удалить"));
        // A card at the top of the screen opens it downward.
        let low = place(RectF::new(1666.0, 10.0, 234.0, 136.0), (1920.0, 1080.0));
        assert!(low.y > 146.0);
    }
}
