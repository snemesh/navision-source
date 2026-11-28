// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Размер интерфейса» as macOS's Displays offers it (the kit's `.scales`):
//! the scales as cards from «Крупнее текст» to «Больше места», each with
//! «Aa» as large as text will look, the one NovaOS picks by itself named
//! «По умолчанию», and under them what the desktop looks like — now, or at
//! the card under the pointer.

use super::*;

/// Geometry after the kit's `.scales`.
mod sc {
    /// Inside the group, and between two cards.
    pub const PAD: f32 = 14.0;
    pub const GAP: f32 = 12.0;
    /// A card's tile is 16 : 10.
    pub const ASPECT: f32 = 10.0 / 16.0;
    /// The tallest tile, when the page is wide.
    pub const MAX_H: f32 = 84.0;
    pub const RADIUS: f32 = 10.0;
    /// Tile to its name, the name's line and the percent's.
    pub const LABEL_GAP: f32 = 8.0;
    pub const NAME: f32 = 18.0;
    pub const PERCENT: f32 = 16.0;
    /// «Aa» from the smallest scale to the largest, px.
    pub const AA: (f32, f32) = (13.0, 30.0);
    /// The ring of the chosen card: 2 px of the accent, then 5 px of it at 20 %.
    pub const RING: (f32, f32, f32) = (2.0, 5.0, 0.2);
}

/// The scale shown by card `k`: the largest first.
fn at(n: usize, k: usize) -> usize {
    n - 1 - k
}

/// The card's name: the ends say what they give, the automatic one says so.
fn name(d: &DisplaysModel, k: usize) -> &'static str {
    let n = d.scales.len();
    if d.scale_auto == Some(at(n, k)) {
        "По умолчанию"
    } else if k == 0 {
        "Крупнее текст"
    } else if k + 1 == n {
        "Больше места"
    } else {
        ""
    }
}

/// The cards in a row of `g`; returns the note under them.
pub(super) fn draw(c: &mut Ctx, g: &mut Group, d: &DisplaysModel, m: &mut dyn Measure) -> String {
    let n = d.scales.len();
    if n == 0 {
        return String::new();
    }
    let cw = (g.width() - 2.0 * sc::PAD - sc::GAP * (n - 1) as f32) / n as f32;
    let th = (cw * sc::ASPECT).min(sc::MAX_H).round();
    let tile = g.custom(c, 2.0 * sc::PAD + th + sc::LABEL_GAP + sc::NAME + sc::PERCENT, 0.0);
    let percents: Vec<f32> = d.scales.iter().filter_map(|s| s.parse::<f32>().ok()).collect();
    let (lo, hi) = (percents.iter().copied().fold(f32::MAX, f32::min), percents.iter().copied().fold(0.0, f32::max));
    let p = c.pal().clone();
    let accent = c.accent()[1];
    let mut pointed = None;
    for k in 0..n {
        let i = at(n, k);
        let b = RectF::new(tile.x + sc::PAD + k as f32 * (cw + sc::GAP), tile.y + sc::PAD, cw, tile.h - 2.0 * sc::PAD);
        let pic = RectF::new(b.x, b.y, cw, th);
        let action: Action = MonitorAction::Scale(i).into();
        let on = i == d.scale;
        let hovered = c.hovered(b, &action);
        if hovered && !on {
            pointed = Some(i);
        }
        let (ring, outer, alpha) = sc::RING;
        let drops = if on { vec![(0.0, 0.0, ring, accent), (0.0, 0.0, outer, accent.with_alpha(alpha))] } else { vec![(0.0, 0.0, 0.5, p.edge)] };
        c.shadows(&format!("set-mon-scale-{i}"), pic, sc::RADIUS, &drops);
        let fill = if hovered { p.tile_strong_top.mix(p.line, 0.2) } else { p.tile_strong_top };
        c.plate(format!("set-mon-scale-{i}"), pic, PlateStyle { rim: p.rim, ..PlateStyle::fill(sc::RADIUS, fill, p.tile_strong_bottom) });
        // «Aa» grows with the scale, as text will.
        let percent = percents.get(i).copied().unwrap_or(lo);
        let size = if hi > lo { sc::AA.0 + (percent - lo) / (hi - lo) * (sc::AA.1 - sc::AA.0) } else { sc::AA.0 };
        let st = c.ts(size.round(), 600, c.text_color());
        let w = m.text_width("Aa", &st);
        c.text((pic.x + (pic.w - w) / 2.0, pic.y + (pic.h - size * 1.3) / 2.0), "Aa", st);
        let top = pic.y + th + sc::LABEL_GAP;
        let label = name(d, k);
        if !label.is_empty() {
            c.choice_label(RectF::new(b.x, top, b.w, sc::NAME), top - (set::CHOICE_LABEL_H - sc::NAME) / 2.0, label, on || hovered, m);
        }
        let pst = c.ts(12.0, 400, c.text2());
        let pct = format!("{} %", d.scales[i]);
        let pw = m.text_width(&pct, &pst);
        c.text((b.x + (b.w - pw) / 2.0, top + sc::NAME + (sc::PERCENT - 12.0 * 1.3) / 2.0), pct, pst);
        c.hits.push(Hit { rect: b, action });
    }
    match (pointed, d.looks_like.get(d.scale)) {
        (Some(i), _) if d.looks_like.get(i).is_some() => format!("{} % — будет выглядеть как {}", d.scales[i], d.looks_like[i]),
        (_, Some(now)) => format!("Сейчас выглядит как {now}"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    #[test]
    fn the_cards_go_from_larger_text_to_more_room() {
        let s = scene_of(model(Some(g8(None, None))));
        let card = |i: usize| s.hits.iter().find(|h| h.action == MonitorAction::Scale(i).into()).unwrap().rect;
        assert!(card(4).x < card(2).x && card(2).x < card(0).x, "200 % at the left, 100 % at the right");
        assert!(has_text(&s, "Крупнее текст") && has_text(&s, "По умолчанию") && has_text(&s, "Больше места"));
        let aa: Vec<f32> = s.prims.iter().filter_map(|p| match p { Prim::Text { text, style, .. } if text == "Aa" => Some(style.size), _ => None }).collect();
        assert_eq!(aa.len(), 5);
        assert!(aa.windows(2).all(|w| w[0] > w[1]), "«Aa» shrinks towards more room: {aa:?}");
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if Prim::shadow_group(id) == "set-mon-scale-2")));
    }

    #[test]
    fn the_automatic_scale_is_named_and_a_card_under_the_pointer_says_what_it_gives() {
        let mut d = g8(None, None);
        d.scale_auto = Some(4);
        assert_eq!(name(&d, 0), "По умолчанию", "the automatic one wins over «Крупнее текст»");
        assert_eq!(name(&d, 4), "Больше места");
        let t = theme();
        let base = scene_of(model(Some(g8(None, None))));
        let card = base.hits.iter().find(|h| h.action == MonitorAction::Scale(3).into()).unwrap().rect;
        let mut inp = input(&t, &[]);
        let view: SettingsView = model(Some(g8(None, None))).into();
        inp.settings = Some(&view);
        inp.pointer = (card.x + card.w / 2.0, card.y + 10.0);
        let hit = Hit { rect: card, action: MonitorAction::Scale(3).into() };
        inp.hover = Some(&hit);
        let s = build(&inp, &mut Mono);
        assert!(has_text(&s, "175 % — будет выглядеть как 2194 × 1234"), "{:?}", texts(&s).iter().filter(|t| t.contains("выглядеть")).collect::<Vec<_>>());
    }
}
