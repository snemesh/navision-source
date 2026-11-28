// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The providers as cards side by side: a mark in the provider's colours
//! with its letter, its name, one line about it, and how its key is doing
//! — a dot and words. The chosen card is ringed with the accent, as the
//! chosen theme is; the one under the pointer is shaded.

use super::*;

/// Geometry of the cards.
mod geo {
    pub const H: f32 = 84.0;
    /// Low windows: no line about the provider.
    pub const H_LOW: f32 = 64.0;
    pub const GAP: f32 = 12.0;
    pub const PAD: f32 = 14.0;
    pub const MARK: f32 = 34.0;
    pub const R: f32 = 14.0;
}

/// The cards from the top of `area`; returns where they end.
pub(super) fn cards(c: &mut Ctx, v: &SpeechView, area: RectF, m: &mut dyn Measure) -> f32 {
    let n = v.providers.len().max(1) as f32;
    let w = ((area.w - (n - 1.0) * geo::GAP) / n).floor();
    let low = area.h < 470.0 || w < 170.0;
    let h = if low { geo::H_LOW } else { geo::H };
    for (i, p) in v.providers.iter().enumerate() {
        let r = RectF::new(area.x + i as f32 * (w + geo::GAP), area.y, w, h);
        card(c, i, p, i == v.provider, r, low, m);
    }
    area.y + h
}

fn card(c: &mut Ctx, i: usize, p: &ProviderCard, chosen: bool, r: RectF, low: bool, m: &mut dyn Measure) {
    let id = format!("set-speech-card-{i}");
    let action = Action::from(SpeechAction::Provider(i));
    let pal = c.pal().clone();
    if chosen {
        c.shadows(&format!("{id}-ring"), r, geo::R, &[(0.0, 0.0, 2.0, pal.ring_gap), (0.0, 0.0, 4.0, c.accent()[1])]);
    }
    let fill = if chosen {
        c.accent()[1].with_alpha(if c.dark() { 0.22 } else { 0.08 })
    } else if c.hovered(r, &action) {
        pal.line
    } else {
        c.group_fill()
    };
    let base = c.group_fill();
    c.plate(id.clone(), r, PlateStyle { ring: pal.hair_soft, ..PlateStyle::fill(geo::R, base, base) });
    if fill != base {
        c.plate(format!("{id}-tint"), r, PlateStyle::fill(geo::R, fill, fill));
    }
    // The mark: the provider's gradient, its letter in white.
    let mark = RectF::new(r.x + geo::PAD, r.y + geo::PAD, geo::MARK, geo::MARK);
    let style = PlateStyle { ring: pal.hair_soft, ..c.gradient(9.0, p.colors) };
    c.raised(format!("{id}-mark"), mark, style, &[(1.0, 3.0, 0.0, pal.shadow_soft)]);
    let gs = TextStyle { size: 17.0, weight: 700, color: c.on_accent(), mono: false, read: 0, tracking: 0.0, italic: false };
    let gw = m.text_width(p.glyph, &gs);
    c.text((mark.x + (mark.w - gw) / 2.0, mark.y + (mark.h - 17.0 * 1.3) / 2.0), p.glyph, gs);

    let tx = mark.x + geo::MARK + 12.0;
    let tw = r.x + r.w - geo::PAD - tx;
    // The name gives way to the tick; the line under it has the whole width.
    let nw = tw - if chosen { 22.0 } else { 0.0 };
    let ns = c.ts(15.0, 600, c.text_color());
    if low {
        c.text((tx, mark.y + (mark.h / 2.0 - 15.0 * 1.3) / 2.0 - 1.0), m.ellipsize(p.name, nw, &ns), ns);
        status(c, &id, tx, mark.y + mark.h * 0.75, tw, p.status, p.tone, m);
    } else {
        c.text((tx, mark.y - 1.0), m.ellipsize(p.name, nw, &ns), ns);
        let ls = c.ts(12.0, 400, c.text2());
        c.text((tx, mark.y + 19.0), m.ellipsize(p.tagline, tw, &ls), ls);
        status(c, &id, r.x + geo::PAD, r.y + r.h - geo::PAD - 6.0, r.w - 2.0 * geo::PAD, p.status, p.tone, m);
    }
    if chosen {
        let tick = c.accent()[1];
        c.icon(RectF::new(r.x + r.w - geo::PAD - 16.0, r.y + geo::PAD, 16.0, 16.0), Icon::Check, tick);
    }
    c.hits.push(Hit { rect: r, action });
}

#[cfg(test)]
mod tests {
    use super::super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    #[test]
    fn each_card_shows_its_name_status_and_mark_and_the_chosen_one_a_tick() {
        let s = scene_of(SpeechView { providers: providers(), provider: 0, tabs: TABS, ..Default::default() }, (1920.0, 1080.0));
        for i in 0..3 {
            let card = plate(&s, &format!("set-speech-card-{i}")).unwrap();
            let mark = plate(&s, &format!("set-speech-card-{i}-mark")).unwrap();
            assert!(mark.x > card.x && mark.y > card.y && mark.x + mark.w < card.x + card.w, "{i}: the mark inside");
            assert!(plate(&s, &format!("set-speech-card-{i}-dot")).is_some(), "{i}: a status dot");
        }
        let t = texts(&s);
        assert!(t.contains(&"S") && t.contains(&"O") && t.contains(&"X") && t.contains(&"Строка о нём"), "{t:?}");
        assert_eq!(plate_style(&s, "set-speech-card-1-dot").top, theme().accent.warning, "a missing key is a warning");
        assert_eq!(plate_style(&s, "set-speech-card-0-dot").top, theme().accent.success);
    }
}
