// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A frame of Settings turning to another section: the page left (its
//! title with it) fades out in [`OUT`], and the new one fades in over
//! [`IN`] rising [`RISE`] px from the side its row is on in the sidebar.
//! The Settings app draws it on its own frames, the Mac on its own from
//! the same [`at`], so the two move alike.

use nova_anim::{CubicBezier, RectF};
use nova_paint::Prim;
use std::ops::Range;
use std::time::Duration;

/// The page left fades out: quickly, before the new one is mostly there.
pub const OUT: Duration = Duration::from_millis(140);
/// The new page fades in and comes to its place.
pub const IN: Duration = Duration::from_millis(300);
/// How far the new page comes from.
pub const RISE: f32 = 14.0;

/// `drawn` (a frame of Settings, its page at `page`, `area` the window
/// right of the sidebar) `t` seconds into a turn from `leaving` (the page
/// left, [`renamed`]), the new page coming from below (`side` +1), above
/// (−1) or in place (0, less motion); from [`IN`] on, `drawn` as it is.
pub fn at(t: f32, leaving: &[Prim], drawn: &[Prim], page: Range<usize>, area: RectF, side: f32) -> Vec<Prim> {
    if t >= IN.as_secs_f32() {
        return drawn.to_vec();
    }
    let out = 1.0 - CubicBezier::LEAVE.at(part(t, OUT));
    let come = CubicBezier::ENTER.at(part(t, IN));
    let mut prims = Vec::with_capacity(drawn.len() + leaving.len() + 6);
    prims.extend_from_slice(&drawn[..page.start]);
    if out > 0.0 {
        prims.push(Prim::Clip(Some(area)));
        faded(&mut prims, leaving, out, 0.0);
    }
    prims.push(Prim::Clip(Some(area)));
    faded(&mut prims, &drawn[page.clone()], come, side * RISE * (1.0 - come));
    prims.push(Prim::Opacity(1.0));
    prims.push(Prim::Clip(None));
    prims.extend_from_slice(&drawn[page.end..]);
    prims
}

/// How far `t` seconds are into `of`, 0 to 1.
fn part(t: f32, of: Duration) -> f32 {
    (t / of.as_secs_f32()).clamp(0.0, 1.0)
}

/// `from` onto `out`, drawn at `alpha` and `dy` lower: an opacity of its
/// own inside is drawn at that much less.
fn faded(out: &mut Vec<Prim>, from: &[Prim], alpha: f32, dy: f32) {
    out.push(Prim::Opacity(alpha));
    out.extend(from.iter().cloned().map(|mut p| {
        match &mut p {
            Prim::Opacity(a) => *a *= alpha,
            _ => crate::shift_prim(&mut p, dy),
        }
        p
    }));
}

/// The page left with ids of its own: a plate is drawn by its id, and the
/// new page has plates with the same ids.
pub fn renamed(prims: Vec<Prim>) -> Vec<Prim> {
    prims
        .into_iter()
        .map(|mut p| {
            if let Prim::Plate { id, .. } | Prim::Shadow { id, .. } | Prim::Backdrop { id, .. } | Prim::Wallpaper { id, .. } = &mut p {
                id.insert_str(0, "left-");
            }
            p
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::CubicBezier;
    use nova_paint::{PlateStyle, ShadowStyle, TextStyle};
    use nova_theme::Color;

    const AREA: RectF = RectF { x: 200.0, y: 0.0, w: 600.0, h: 500.0 };
    /// Where the page's row is drawn when it is in its place.
    const Y: f32 = 100.0;

    fn plate(id: &str, y: f32) -> Prim {
        let c = Color::hex(0x336699);
        Prim::Plate { id: id.into(), rect: RectF::new(220.0, y, 100.0, 30.0), style: PlateStyle::fill(4.0, c, c) }
    }

    fn text(words: &str, y: f32) -> Prim {
        let style = TextStyle { size: 13.0, weight: 400, color: Color::hex(0x000000), mono: false, read: 0, tracking: 0.0, italic: false };
        Prim::Text { pos: (220.0, y), text: words.into(), style }
    }

    /// The sidebar's plate, then a page of a faint row and a line at `Y`
    /// (at 1..4), then the toolbar's plate over it all.
    fn drawn() -> Vec<Prim> {
        vec![plate("side", 0.0), Prim::Opacity(0.5), plate("row", Y), text("Акцент", Y), plate("bar", 0.0)]
    }

    const PAGE: Range<usize> = 1..4;

    /// The page left, as a turn keeps it: renamed by hand, so that the
    /// frame is seen apart from [`renamed`].
    fn leaving() -> Vec<Prim> {
        vec![plate("left-row", Y), text("Увеличение", Y)]
    }

    fn ms(n: u64) -> f32 {
        Duration::from_millis(n).as_secs_f32()
    }

    /// How far `t` seconds are into `of`, 0 to 1.
    fn part(t: f32, of: Duration) -> f32 {
        (t / of.as_secs_f32()).clamp(0.0, 1.0)
    }

    /// The frame of the old `Turn::frame` of Settings `t` seconds in, spelt
    /// out: what the prints of Settings were taken from.
    fn old_frame(t: f32, side: f32) -> Vec<Prim> {
        let out = 1.0 - CubicBezier::LEAVE.at(part(t, OUT));
        let come = CubicBezier::ENTER.at(part(t, IN));
        let dy = side * RISE * (1.0 - come);
        let mut prims = vec![plate("side", 0.0)];
        if out > 0.0 {
            prims.extend([Prim::Clip(Some(AREA)), Prim::Opacity(out), plate("left-row", Y), text("Увеличение", Y)]);
        }
        prims.extend([Prim::Clip(Some(AREA)), Prim::Opacity(come), Prim::Opacity(0.5 * come), plate("row", Y + dy), text("Акцент", Y + dy)]);
        prims.extend([Prim::Opacity(1.0), Prim::Clip(None), plate("bar", 0.0)]);
        prims
    }

    fn row_y(prims: &[Prim], id: &str) -> Option<f32> {
        prims.iter().find_map(|p| match p {
            Prim::Plate { id: i, rect, .. } if i == id => Some(rect.y),
            _ => None,
        })
    }

    /// The opacity the plate `id` is drawn at: the last [`Prim::Opacity`]
    /// before it, 1 before any.
    fn alpha_of(prims: &[Prim], id: &str) -> Option<f32> {
        let mut now = 1.0;
        for p in prims {
            match p {
                Prim::Opacity(a) => now = *a,
                Prim::Plate { id: i, .. } if i == id => return Some(now),
                _ => {}
            }
        }
        None
    }

    #[test]
    fn the_timings_are_those_settings_were_printed_with() {
        assert_eq!((OUT, IN, RISE), (Duration::from_millis(140), Duration::from_millis(300), 14.0));
    }

    #[test]
    fn at_the_start_the_page_left_is_whole_and_the_new_one_unseen_below() {
        let f = at(0.0, &leaving(), &drawn(), PAGE, AREA, 1.0);
        assert_eq!(f, old_frame(0.0, 1.0));
        assert_eq!(alpha_of(&f, "left-row"), Some(1.0), "{f:?}");
        assert_eq!(alpha_of(&f, "row"), Some(0.0), "{f:?}");
        assert_eq!(row_y(&f, "left-row"), Some(Y), "the page left stays where it was");
        assert_eq!(row_y(&f, "row"), Some(Y + RISE), "the new one starts below its place");
    }

    #[test]
    fn before_the_start_it_is_drawn_as_at_the_start() {
        assert_eq!(at(-0.05, &leaving(), &drawn(), PAGE, AREA, 1.0), at(0.0, &leaving(), &drawn(), PAGE, AREA, 1.0));
    }

    /// The scene «смена раздела на 70 мс» of the prints of Settings.
    #[test]
    fn at_70_ms_both_pages_are_on_their_way() {
        let f = at(ms(70), &leaving(), &drawn(), PAGE, AREA, 1.0);
        assert_eq!(f, old_frame(ms(70), 1.0));
        let (left, new) = (alpha_of(&f, "left-row").unwrap(), alpha_of(&f, "row").unwrap());
        assert!(left > 0.0 && left < 1.0, "the page left fades out: {left}");
        assert!(new > 0.0 && new < 0.5, "the new one fades in, its own opacity with it: {new}");
        let y = row_y(&f, "row").unwrap();
        assert!(y > Y && y < Y + RISE, "on its way up: {y}");
    }

    /// The old scene «середина смены раздела»: the page left is gone, the
    /// new one is still on its way.
    #[test]
    fn past_out_the_page_left_is_gone_and_the_new_one_still_comes_from_below() {
        for t in [ms(150), ms(200)] {
            let f = at(t, &leaving(), &drawn(), PAGE, AREA, 1.0);
            assert_eq!(f, old_frame(t, 1.0));
            assert!(row_y(&f, "left-row").is_none(), "{t}: the page left is gone by then: {f:?}");
            assert_eq!(f.iter().filter(|p| **p == Prim::Clip(Some(AREA))).count(), 1, "{t}: one page clipped: {f:?}");
            let y = row_y(&f, "row").unwrap();
            assert!(y > Y && y < Y + RISE, "{t}: on its way up: {y}");
        }
    }

    #[test]
    fn from_in_on_the_frame_is_drawn_as_it_is() {
        for t in [IN.as_secs_f32(), ms(450), 5.0] {
            assert_eq!(at(t, &leaving(), &drawn(), PAGE, AREA, 1.0), drawn(), "{t}");
            assert_eq!(at(t, &leaving(), &drawn(), PAGE, AREA, -1.0), drawn(), "{t}");
            assert_eq!(at(t, &leaving(), &drawn(), PAGE, AREA, 0.0), drawn(), "{t}");
        }
    }

    #[test]
    fn a_row_higher_up_brings_its_page_from_above() {
        for t in [0.0, ms(70), ms(200)] {
            assert_eq!(at(t, &leaving(), &drawn(), PAGE, AREA, -1.0), old_frame(t, -1.0), "{t}");
        }
        let f = at(0.0, &leaving(), &drawn(), PAGE, AREA, -1.0);
        assert_eq!(row_y(&f, "row"), Some(Y - RISE));
        let y = row_y(&at(ms(70), &leaving(), &drawn(), PAGE, AREA, -1.0), "row").unwrap();
        assert!(y < Y && y > Y - RISE, "on its way down: {y}");
    }

    /// The scene «меньше движения: смена раздела на 70 мс»: the pages only
    /// cross-dissolve.
    #[test]
    fn with_less_motion_the_pages_only_dissolve_in_place() {
        for t in [0.0, ms(70), ms(200)] {
            let f = at(t, &leaving(), &drawn(), PAGE, AREA, 0.0);
            assert_eq!(f, old_frame(t, 0.0), "{t}");
            assert_eq!(row_y(&f, "row"), Some(Y), "{t}: in place");
        }
        let f = at(ms(70), &leaving(), &drawn(), PAGE, AREA, 0.0);
        let (left, new) = (alpha_of(&f, "left-row").unwrap(), alpha_of(&f, "row").unwrap());
        assert!(left > 0.0 && left < 1.0 && new > 0.0 && new < 0.5, "both on their way: {left} {new}");
        assert!(at(0.0, &leaving(), &drawn(), PAGE, AREA, 0.0).contains(&Prim::Opacity(0.0)), "fading in from nothing");
    }

    #[test]
    fn what_is_drawn_before_and_after_the_page_is_left_as_it_is() {
        for t in [0.0, ms(70), ms(200)] {
            let f = at(t, &leaving(), &drawn(), PAGE, AREA, 1.0);
            assert_eq!(f.first(), Some(&plate("side", 0.0)), "{t}");
            assert_eq!(f[f.len() - 3..], [Prim::Opacity(1.0), Prim::Clip(None), plate("bar", 0.0)], "{t}: opacity and clip undone before the rest");
        }
    }

    #[test]
    fn an_opacity_inside_the_page_is_drawn_that_much_fainter() {
        let mut out = Vec::new();
        faded(&mut out, &[Prim::Opacity(0.5), plate("row", 10.0)], 0.5, 4.0);
        assert_eq!(out[..2], [Prim::Opacity(0.5), Prim::Opacity(0.25)]);
        assert_eq!(row_y(&out, "row"), Some(14.0));
    }

    #[test]
    fn the_page_left_is_renamed_where_it_is_drawn_by_id() {
        let shadow = ShadowStyle { radius: 4.0, offset_y: 2.0, blur: 8.0, spread: 0.0, color: Color::hex(0x000000) };
        let page = vec![plate("row", Y), Prim::Shadow { id: "row-sh0".into(), frame: RectF::new(220.0, Y, 100.0, 30.0), style: shadow }, text("row", Y), Prim::Opacity(0.5)];
        let left = renamed(page);
        assert_eq!(row_y(&left, "left-row"), Some(Y), "{left:?}");
        assert!(left.iter().any(|p| matches!(p, Prim::Shadow { id, .. } if id == "left-row-sh0")), "{left:?}");
        assert_eq!(left[2..], [text("row", Y), Prim::Opacity(0.5)], "what has no id is left as it is");
    }
}
