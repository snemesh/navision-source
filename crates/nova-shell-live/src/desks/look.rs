// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How desktops look on their way from one to the next: side by side as a
//! strip ([`Look::Slide`]), drawn back into the screen as cards that pass
//! each other and come forward again ([`Look::Depth`]), or all the way back
//! to a row of small cards, the ones not chosen dimmed, as an overview of
//! the desktops ([`Look::Overview`]), or in place, one melting into the
//! other as it grows a little nearer ([`Look::Melt`]). The strip's
//! place and spring are the same for both; a look only turns what the
//! strip shows into where and how large each desktop is drawn. Pure.

use super::strip::Shown;
use nova_anim::Spring;
use serde::{Deserialize, Serialize};

/// How a look draws desktops back half-way between two.
struct Back {
    /// How far back, as a part of their size.
    depth: f32,
    /// How far apart they stand, in their own widths: wallpaper between.
    gap: f32,
    /// How much a desktop half a screen off is dimmed.
    dim: f32,
}

/// Far enough to read as depth, near enough that the windows stay legible
/// as they pass.
const DEPTH: Back = Back { depth: 0.2, gap: 1.06, dim: 0.0 };
/// `.smooth` at 0.8 s, no bounce: about a second from one desktop to the
/// next, the cards small for a good part of it.
const OVERVIEW_SPRING: Spring = Spring::new(0.8, 0.0);

/// Down to cards of about a third of the screen, three in a row, as the
/// overview of desktops in the launch video NovaOS's look follows.
const OVERVIEW: Back = Back { depth: 0.62, gap: 1.12, dim: 0.5 };

/// Settings → Оформление → «Смена стола» (`settings.json` → `desk_look`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// The strip slides sideways, as macOS Spaces.
    #[default]
    Slide,
    /// The desktops step back as they go and come forward as they settle.
    Depth,
    /// The desktop shrinks to a card in a row of them, the row moves, the
    /// chosen card grows back to the screen.
    Overview,
    /// In place: the old desktop fades as it comes a little nearer, the new
    /// one fades in from a little farther.
    Melt,
}

impl Look {
    /// In the order Settings → Стол и Док → «Смена стола» shows them.
    pub const ALL: &'static [Look] = &[Look::Slide, Look::Depth, Look::Overview, Look::Melt];

    /// The strip's spring for a switch in this look (fingers keep theirs).
    /// The overview takes its time, as in the launch video (about a second
    /// out and back): on the quick strip its cards would only flash by.
    pub fn spring(self) -> Spring {
        match self {
            Look::Overview => OVERVIEW_SPRING,
            _ => Spring::DESK,
        }
    }

    /// `shown` (the strip's, [`super::strip::Strip::shown`]) as this look
    /// draws it. A dissolve («Меньше движения») stays in place either way.
    pub fn pose(self, mut shown: Vec<Shown>) -> Vec<Shown> {
        if shown.iter().any(|s| s.alpha < 1.0) {
            return shown;
        }
        let back = match self {
            Look::Slide => return shown,
            Look::Depth => DEPTH,
            Look::Overview => OVERVIEW,
            Look::Melt => return melt(shown),
        };
        // How far the screen is from showing one desktop whole: 0 at rest,
        // ½ half-way between two.
        let off = shown.iter().map(|s| s.shift.abs()).fold(f32::MAX, f32::min).min(0.5);
        let scale = 1.0 - back.depth * (1.0 - (std::f32::consts::TAU * off).cos()) / 2.0;
        for s in &mut shown {
            s.scale = scale;
            s.alpha = 1.0 - back.dim * (2.0 * s.shift.abs()).min(1.0) * (1.0 - scale) / back.depth;
            s.shift *= if scale < 1.0 { scale * back.gap } else { 1.0 };
        }
        shown
    }
}

/// How much nearer the desktop going out comes, and how much farther the
/// one coming in starts, as a part of its size.
const MELT_ZOOM: f32 = 0.05;

/// [`Look::Melt`]: each desktop in place, as much of it as the strip has
/// of it on the screen, a little larger the farther it is to the left of
/// the screen (on its way out to the right), smaller to the right.
fn melt(mut shown: Vec<Shown>) -> Vec<Shown> {
    for s in &mut shown {
        let off = s.shift.abs().min(1.0);
        s.alpha = 1.0 - off;
        s.scale = 1.0 - MELT_ZOOM * s.shift.clamp(-1.0, 1.0);
        s.shift = 0.0;
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(shift: f32) -> Shown {
        Shown { workspace: 0, shift, alpha: 1.0, scale: 1.0 }
    }

    #[test]
    fn the_slide_is_left_as_the_strip_has_it() {
        let shown = vec![at(-0.3), Shown { workspace: 1, ..at(0.7) }];
        assert_eq!(Look::Slide.pose(shown.clone()), shown);
    }

    #[test]
    fn depth_draws_desktops_back_most_half_way_and_whole_at_rest() {
        assert_eq!(Look::Depth.pose(vec![at(0.0)]), vec![at(0.0)], "at rest the desktop fills the screen");
        let half = Look::Depth.pose(vec![at(-0.5), Shown { workspace: 1, ..at(0.5) }]);
        assert!((half[0].scale - (1.0 - DEPTH.depth)).abs() < 1e-6, "{half:?}");
        assert!((half[1].shift - 0.5 * (1.0 - DEPTH.depth) * DEPTH.gap).abs() < 1e-6, "the cards stand apart: {half:?}");
        let near = Look::Depth.pose(vec![at(-0.1), Shown { workspace: 1, ..at(0.9) }]);
        assert!(near[0].scale > half[0].scale && near[0].scale < 1.0, "it steps back gradually: {near:?}");
        assert_eq!(near[0].scale, near[1].scale, "both desktops at one depth");
    }

    #[test]
    fn the_overview_goes_down_to_a_third_and_dims_the_card_not_chosen() {
        let half = Look::Overview.pose(vec![at(-0.5), Shown { workspace: 1, ..at(0.5) }]);
        assert!(half[0].scale < 0.4, "{half:?}");
        assert!(half[0].alpha < 0.6 && half[0].alpha == half[1].alpha, "both off the screen's middle: {half:?}");
        let near = Look::Overview.pose(vec![at(-0.95), Shown { workspace: 1, ..at(0.05) }]);
        assert!(near[1].alpha > 0.95 && near[0].alpha < near[1].alpha, "the one arriving is lit: {near:?}");
        assert_eq!(Look::Overview.pose(vec![at(0.0)]), vec![at(0.0)]);
    }

    #[test]
    fn melting_stays_in_place_and_shares_the_screen_between_the_two() {
        let m = Look::Melt.pose(vec![at(-0.25), Shown { workspace: 1, ..at(0.75) }]);
        assert!(m.iter().all(|s| s.shift == 0.0), "{m:?}");
        assert!((m[0].alpha - 0.75).abs() < 1e-6 && (m[1].alpha - 0.25).abs() < 1e-6, "{m:?}");
        assert!(m[0].scale > 1.0 && m[1].scale < 1.0, "the old one nearer, the new one farther: {m:?}");
        assert_eq!(Look::Melt.pose(vec![at(0.0)]), vec![at(0.0)]);
    }

    #[test]
    fn a_dissolve_stays_in_place() {
        let shown = vec![Shown { alpha: 0.4, ..at(0.0) }, Shown { workspace: 1, alpha: 0.6, ..at(0.0) }];
        assert_eq!(Look::Depth.pose(shown.clone()), shown);
    }
}
