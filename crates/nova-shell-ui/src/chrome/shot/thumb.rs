// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The card a capture leaves in the corner: where it stands, the glass
//! under the picture, and over it, while hovered, the close button and the
//! buttons for what comes next («Пометить», «Копировать», ✦), the hovered
//! one named over it. They are Liquid Glass over content: the picture
//! under them, and the desktop under the close button, bend at their edge.
//! A right click opens its menu ([`super::menu`]).

use super::{menu, tip, ShotHit, ThumbView};
use crate::chrome::{window_drops, Ctx};
use crate::Measure;
use nova_anim::RectF;
use nova_paint::{Glass, Icon, PlateStyle, Tint};
use nova_theme::Color;
use std::time::Duration;

/// Largest picture of the thumbnail, logical px.
const THUMB_MAX: (f32, f32) = (224.0, 168.0);
/// Glass around the picture: a thin rim, as macOS leaves one.
const THUMB_PAD: f32 = 3.0;
const THUMB_RADIUS: f32 = 12.0;
/// The picture's own corners, inside the card's: the compositor rounds its pixels.
pub const THUMB_PICTURE_RADIUS: f32 = THUMB_RADIUS - THUMB_PAD;
/// From the corner of the free zone.
const THUMB_MARGIN: f32 = 20.0;
/// The round buttons over the picture.
const BUTTON: f32 = 30.0;

/// The thumbnail card at rest in the corner of `zone` for a picture of
/// `px` pixels: fitted into [`THUMB_MAX`], its aspect kept.
pub fn thumb_card(zone: RectF, (w, h): (u32, u32)) -> RectF {
    let aspect = w.max(1) as f32 / h.max(1) as f32;
    let (mw, mh) = THUMB_MAX;
    let (pw, ph) = if aspect >= mw / mh { (mw, (mw / aspect).max(40.0)) } else { ((mh * aspect).max(40.0), mh) };
    let (cw, ch) = (pw + 2.0 * THUMB_PAD, ph + 2.0 * THUMB_PAD);
    RectF::new(zone.x + zone.w - THUMB_MARGIN - cw, zone.y + zone.h - THUMB_MARGIN - ch, cw, ch)
}

/// Where the picture goes in a thumbnail card.
pub fn thumb_picture(card: RectF) -> RectF {
    RectF::new(card.x + THUMB_PAD, card.y + THUMB_PAD, card.w - 2.0 * THUMB_PAD, card.h - 2.0 * THUMB_PAD)
}

/// How far right of its place the card starts and leaves to: off the edge.
pub fn thumb_travel(card: RectF) -> f32 {
    card.w + THUMB_MARGIN + 24.0
}

/// How long the card takes to slide in, and out.
pub const THUMB_IN: Duration = Duration::from_millis(260);
pub const THUMB_OUT: Duration = Duration::from_millis(220);

/// Where the card is on its way: `In(t)` seconds of motion since it was
/// shown, `Out(t)` since it began to leave. The caller's clock gives them,
/// slowed down as its motion is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ThumbMotion {
    In(f32),
    Out(f32),
}

impl ThumbMotion {
    /// How far right of `card`, its place at rest, the card is now: all of
    /// [`thumb_travel`] as it starts to come in and when it has left,
    /// none at rest. In fast, then slow; out slow, then fast.
    pub fn offset(self, card: RectF) -> f32 {
        let travel = thumb_travel(card);
        match self {
            ThumbMotion::In(t) => travel * (1.0 - ease_out(t / THUMB_IN.as_secs_f32())),
            ThumbMotion::Out(t) => travel * ease_in(t / THUMB_OUT.as_secs_f32()),
        }
    }

    /// The card where it is now.
    pub fn rect(self, card: RectF) -> RectF {
        RectF::new(card.x + self.offset(card), card.y, card.w, card.h)
    }

    /// It needs frames: it still slides in, or it leaves.
    pub fn moving(self) -> bool {
        match self {
            ThumbMotion::In(t) => t < THUMB_IN.as_secs_f32(),
            ThumbMotion::Out(_) => true,
        }
    }

    /// It has left.
    pub fn gone(self) -> bool {
        matches!(self, ThumbMotion::Out(t) if t >= THUMB_OUT.as_secs_f32())
    }
}

/// Fast first, then slow.
fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Slow first, then fast.
fn ease_in(t: f32) -> f32 {
    t.clamp(0.0, 1.0).powi(2)
}

/// The glass under the picture; returns where the picture goes.
pub(super) fn card(c: &mut Ctx, t: &ThumbView, hits: &mut Vec<(RectF, ShotHit)>) -> RectF {
    let p = c.pal().clone();
    c.shadows("shot-thumb", t.rect, THUMB_RADIUS, &window_drops(&p, true));
    // Frosted glass, not a white mat: the desktop shows through its rim.
    c.plate("shot-thumb", t.rect, c.glass(THUMB_RADIUS));
    if !t.ghost {
        hits.push((t.rect, ShotHit::Thumb));
    }
    thumb_picture(t.rect)
}

/// Over the picture, while hovered: the buttons, the close button, the
/// hovered button's name; and the menu when it is open.
pub(super) fn over(c: &mut Ctx, t: &ThumbView, hits: &mut Vec<(RectF, ShotHit)>, m: &mut dyn Measure) {
    if t.ghost || !(t.hover || t.menu) {
        return;
    }
    let buttons = buttons(c, t, hits);
    // A close button on the corner, as notifications have: half over the
    // card, half over whatever is beside it.
    let r = RectF::new(t.rect.x - 9.0, t.rect.y - 9.0, 24.0, 24.0);
    let close = RectF::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0);
    let glass = over_content(c, Glass::button(r.h, Tint::Clear, &c.ground(false)), t.hot == Some(ShotHit::ThumbClose));
    c.lay("shot-thumb-close", r, &glass);
    c.icon(RectF::new(r.x + 6.0, r.y + 6.0, 12.0, 12.0), Icon::Close, c.text_color());
    hits.push((close, ShotHit::ThumbClose));
    if t.menu {
        menu::menu(c, t, hits, m);
    } else if let Some((at, words)) = t.hot.and_then(|h| buttons.iter().find(|(_, b)| *b == h).map(|(r, b)| (*r, name(*b, t.copied)))) {
        tip::caption(c, "shot-thumb-tip", words, at, m);
    } else if t.hot == Some(ShotHit::ThumbClose) {
        tip::caption(c, "shot-thumb-tip", "Убрать", close, m);
    }
}

/// `glass` floating over the picture or the desktop, lit while `hot`.
fn over_content(c: &Ctx, glass: Glass, hot: bool) -> Glass {
    let glass = if hot { glass.hovered() } else { glass };
    c.lensed(glass.over_content(c.pal().wallpaper_base))
}

/// What a thumbnail button does, in words.
fn name(hit: ShotHit, copied: bool) -> &'static str {
    match hit {
        ShotHit::ThumbEdit => "Пометить",
        ShotHit::ThumbCopy if copied => "Скопировано",
        ShotHit::ThumbCopy => "Копировать",
        ShotHit::ThumbAi => "Спросить AI",
        _ => "",
    }
}

/// Over a hovered thumbnail's picture, on a darkened band at its bottom:
/// «Пометить», «Копировать» (a tick once copied) and ✦ — what the user
/// most likely does next, as CleanShot offers it. Returns where each is.
fn buttons(c: &mut Ctx, t: &ThumbView, hits: &mut Vec<(RectF, ShotHit)>) -> Vec<(RectF, ShotHit)> {
    let pic = thumb_picture(t.rect);
    let band_h = (BUTTON + 14.0).min(pic.h);
    let band = RectF::new(pic.x, pic.y + pic.h - band_h, pic.w, band_h);
    let corner = THUMB_PICTURE_RADIUS;
    c.plate("shot-thumb-band", band, PlateStyle::fill(corner, Color::rgba(0.03, 0.04, 0.10, 0.0), Color::rgba(0.03, 0.04, 0.10, 0.62)));
    let violet = c.violet();
    let list = [
        (ShotHit::ThumbEdit, Icon::MarkPen, false),
        (ShotHit::ThumbCopy, if t.copied { Icon::Check } else { Icon::Copy }, false),
        (ShotHit::ThumbAi, Icon::Spark, true),
    ];
    let gap = 8.0;
    let total = list.len() as f32 * BUTTON + (list.len() - 1) as f32 * gap;
    let mut x = (pic.x + (pic.w - total) / 2.0).round();
    let y = (band.y + band.h - BUTTON - 7.0).round();
    let mut out = Vec::new();
    for (i, (hit, icon, ai)) in list.into_iter().enumerate() {
        let r = RectF::new(x, y, BUTTON, BUTTON);
        // On the darkened band: glass of a dark ground, white glyphs.
        let tint = if ai { Tint::Accent(violet[1]) } else { Tint::Clear };
        let glass = over_content(c, Glass::button(BUTTON, tint, &c.ground(true)), t.hot == Some(hit));
        c.lay(format!("shot-thumb-btn-{i}"), r, &glass);
        c.icon(RectF::new(r.x + 8.0, r.y + 8.0, 14.0, 14.0), icon, Color::WHITE);
        hits.push((r, hit));
        out.push((r, hit));
        x += BUTTON + gap;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;
    use super::*;

    /// The card at rest for a screenshot of the whole of a 1920×1080 screen.
    fn card_at_rest() -> RectF {
        thumb_card(RectF::new(0.0, 0.0, 1920.0, 1080.0), (1920, 1080))
    }

    /// How far right the compositor drew the card before the automaton
    /// moved here (nova-comp screen/shot/view.rs), spelt out.
    fn old_offset(card: RectF, m: ThumbMotion) -> f32 {
        let ease_out = |t: f32| 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3);
        let ease_in = |t: f32| t.clamp(0.0, 1.0).powi(2);
        let travel = thumb_travel(card);
        match m {
            ThumbMotion::Out(t) => travel * ease_in(t / Duration::from_millis(220).as_secs_f32()),
            ThumbMotion::In(t) => travel * (1.0 - ease_out(t / Duration::from_millis(260).as_secs_f32())),
        }
    }

    #[test]
    fn shot_the_thumbnail_slides_in_in_260_ms_fast_then_slow() {
        assert_eq!(THUMB_IN, Duration::from_millis(260));
        let card = card_at_rest();
        let travel = thumb_travel(card);
        assert_eq!(travel, 274.0);
        for t in [-0.1, 0.0, 0.05, 0.13, 0.2, 0.2599, 0.26, 1.0] {
            assert_eq!(ThumbMotion::In(t).offset(card), old_offset(card, ThumbMotion::In(t)), "{t}");
        }
        assert_eq!(ThumbMotion::In(0.0).offset(card), travel, "it comes from off the edge");
        assert!((ThumbMotion::In(0.13).offset(card) - 0.125 * travel).abs() < 1e-3, "half the time, seven eighths of the way");
        assert_eq!(ThumbMotion::In(0.26).offset(card), 0.0);
        assert_eq!(ThumbMotion::In(5.0).offset(card), 0.0, "and stays");
    }

    #[test]
    fn shot_the_thumbnail_slides_out_in_220_ms_slow_then_fast() {
        assert_eq!(THUMB_OUT, Duration::from_millis(220));
        let card = card_at_rest();
        let travel = thumb_travel(card);
        for t in [-0.1, 0.0, 0.05, 0.11, 0.2, 0.2199, 0.22, 1.0] {
            assert_eq!(ThumbMotion::Out(t).offset(card), old_offset(card, ThumbMotion::Out(t)), "{t}");
        }
        assert_eq!(ThumbMotion::Out(0.0).offset(card), 0.0);
        assert!((ThumbMotion::Out(0.11).offset(card) - 0.25 * travel).abs() < 1e-3, "half the time, a quarter of the way");
        assert_eq!(ThumbMotion::Out(0.22).offset(card), travel, "off the edge");
    }

    #[test]
    fn shot_the_card_moves_only_sideways() {
        let card = card_at_rest();
        assert_eq!(card, RectF::new(1670.0, 928.0, 230.0, 132.0));
        for m in [ThumbMotion::In(0.0), ThumbMotion::In(0.13), ThumbMotion::In(0.26), ThumbMotion::Out(0.11)] {
            assert_eq!(m.rect(card), RectF::new(card.x + old_offset(card, m), card.y, card.w, card.h), "{m:?}");
        }
    }

    #[test]
    fn shot_the_thumbnail_wants_frames_until_it_rests_and_while_it_leaves() {
        assert!(ThumbMotion::In(0.0).moving() && ThumbMotion::In(0.2599).moving());
        assert!(!ThumbMotion::In(THUMB_IN.as_secs_f32()).moving() && !ThumbMotion::In(3.0).moving(), "at rest it waits for nothing");
        assert!(ThumbMotion::Out(0.0).moving() && ThumbMotion::Out(0.3).moving(), "leaving, to the end");
        assert!(!ThumbMotion::In(0.0).gone() && !ThumbMotion::In(9.0).gone());
        assert!(!ThumbMotion::Out(0.0).gone() && !ThumbMotion::Out(0.2199).gone());
        assert!(ThumbMotion::Out(THUMB_OUT.as_secs_f32()).gone() && ThumbMotion::Out(1.0).gone());
    }

    #[test]
    fn the_thumbnail_sits_in_the_corner_with_its_picture_inside() {
        let zone = RectF::new(0.0, 32.0, 1920.0, 1048.0);
        let card = thumb_card(zone, (3840, 2160));
        assert_eq!(card.w, THUMB_MAX.0 + 2.0 * THUMB_PAD);
        assert!((card.x + card.w - (1920.0 - THUMB_MARGIN)).abs() < 0.01 && (card.y + card.h - (1080.0 - THUMB_MARGIN)).abs() < 0.01);
        let tall = thumb_card(zone, (600, 1600));
        assert_eq!(tall.h, THUMB_MAX.1 + 2.0 * THUMB_PAD);
        let theme = theme();
        let input = input(&theme);
        let scene = build_shot(&input, &ShotView { thumb: Some(thumb(card)), ..Default::default() }, &mut Mono);
        let pic = scene.picture.unwrap();
        assert!(pic.x > card.x && pic.x + pic.w < card.x + card.w);
        assert_eq!(scene.hit(card.x + 40.0, card.y + 40.0), Some(ShotHit::Thumb));
        assert_eq!(scene.hit(card.x - 2.0, card.y - 2.0), Some(ShotHit::ThumbClose));
        assert!(!scene.above.is_empty(), "the close button is drawn over the picture");
        // The buttons sit along the picture's bottom, over the card.
        for b in [ShotHit::ThumbEdit, ShotHit::ThumbCopy, ShotHit::ThumbAi] {
            let (r, _) = scene.hits.iter().find(|(_, h)| *h == b).unwrap();
            assert_eq!(scene.hit(r.x + r.w / 2.0, r.y + r.h / 2.0), Some(b));
            assert!(r.y + r.h <= pic.y + pic.h);
        }
        // Not hovered: the picture alone.
        let calm = build_shot(&input, &ShotView { thumb: Some(ThumbView { hover: false, ..thumb(card) }), ..Default::default() }, &mut Mono);
        assert!(!calm.hits.iter().any(|(_, h)| *h == ShotHit::ThumbCopy));
        // Dragged: drawn, but the pointer goes through to the app under it.
        let ghost = build_shot(&input, &ShotView { thumb: Some(ThumbView { ghost: true, ..thumb(card) }), ..Default::default() }, &mut Mono);
        assert!(ghost.hits.is_empty() && ghost.picture.is_some());
    }

    #[test]
    fn a_hovered_button_says_what_it_does() {
        let theme = theme();
        let input = input(&theme);
        let card = thumb_card(RectF::new(0.0, 32.0, 1920.0, 1048.0), (3840, 2160));
        let named = |hot, copied| {
            let s = build_shot(&input, &ShotView { thumb: Some(ThumbView { hot: Some(hot), copied, ..thumb(card) }), ..Default::default() }, &mut Mono);
            texts(&s)
        };
        assert_eq!(named(ShotHit::ThumbEdit, false), ["Пометить"]);
        assert_eq!(named(ShotHit::ThumbCopy, true), ["Скопировано"]);
        assert_eq!(named(ShotHit::ThumbAi, false), ["Спросить AI"]);
        assert!(named(ShotHit::Thumb, false).is_empty(), "the picture itself needs no words");
    }

    #[test]
    fn its_buttons_are_liquid_glass_bending_what_is_under_them() {
        let theme = theme();
        // Where the renderer blurs: without it the buttons bend nothing (`Ctx::lensed`).
        let input = ShellInput { blur: true, ..input(&theme) };
        let card = thumb_card(RectF::new(0.0, 32.0, 1920.0, 1048.0), (3840, 2160));
        let s = build_shot(&input, &ShotView { thumb: Some(thumb(card)), ..Default::default() }, &mut Mono);
        let lenses: Vec<&str> = s.above.iter().filter_map(|p| match p { Prim::Backdrop { id, style, .. } if style.lens > 0.0 => Some(id.as_str()), _ => None }).collect();
        assert_eq!(lenses, ["shot-thumb-btn-0-lens", "shot-thumb-btn-1-lens", "shot-thumb-btn-2-lens", "shot-thumb-close-lens"]);
        assert!(s.below.iter().all(|p| !matches!(p, Prim::Backdrop { style, .. } if style.lens > 0.0)), "the card under the picture bends nothing");
    }
}
