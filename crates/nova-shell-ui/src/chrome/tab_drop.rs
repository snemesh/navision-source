// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new tab coming into a window's tab bar (⌘T, the «+»): a drop of
//! Liquid Glass rolls out of the «+», flies in an arc to the new tab's
//! place and spreads into the plate there, as the tab makes room for
//! itself; the plate on the tab shown before fades as the drop comes. Once
//! the new terminal has drawn, its screen opens in a circle from under its
//! tab over the one before, which dims ([`TabDrop::reveal`], drawn by the
//! compositor). Times are the compositor's ([`TabDrop::at`]); how each
//! moment looks is here.

use super::*;
use super::tabs::{tab_bar_showing, TabBar};
use nova_anim::CubicBezier;
use nova_paint::Glass;

/// The drop's flight from the «+» to its tab, s.
const FLIGHT: f32 = 0.62;
/// The tabs making room for the new one, s.
const GROW: f32 = 0.38;
/// The new screen opening, s.
const REVEAL: f32 = 0.5;
/// The new tab's name coming up once the drop has spread, s.
const LABEL: f32 = 0.2;
/// The share of the flight where the drop is over its tab: the new screen
/// may open from then on.
const OVER_TAB: f32 = 0.72;
/// The shares of the flight where the plate shown before starts and ends fading.
const FADE: (f32, f32) = (0.37, 0.68);
/// The flight's timing: slow out of the «+», quick across, settling in.
const FLY: CubicBezier = CubicBezier { x1: 0.4, y1: 0.0, x2: 0.2, y2: 1.0 };
/// The circle's growth: a slow start from a point, quick, then gentle.
const OPEN: CubicBezier = CubicBezier { x1: 0.5, y1: 0.0, x2: 0.2, y2: 1.0 };

/// A new tab coming in, as the compositor times it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabDrop {
    /// The tab shown before it, by its place among the tabs.
    pub from: usize,
    /// The new tab, by its place among the tabs.
    pub to: usize,
    /// The window of the tab shown before: its screen dims as the new one opens.
    pub from_id: WindowId,
    /// Since the drop left the «+», s.
    pub at: f32,
    /// Since the new tab is shown, s; `None` while its terminal has not drawn.
    pub shown: Option<f32>,
}

impl TabDrop {
    /// The drop is over its tab: the new tab may be shown now (once its
    /// terminal has drawn).
    pub fn over_tab(&self) -> bool {
        self.at >= FLIGHT * OVER_TAB
    }

    /// Something of it moves now: the drop flies or the tabs make room,
    /// or the new screen opens. A drop resting over a tab whose terminal
    /// has not drawn yet is still.
    pub fn moving(&self) -> bool {
        self.at < FLIGHT.max(GROW) || self.shown.is_some_and(|s| s < REVEAL.max(LABEL))
    }

    /// Nothing of it moves any more.
    pub fn done(&self) -> bool {
        self.at >= FLIGHT.max(GROW) && self.shown.is_some_and(|s| s >= REVEAL.max(LABEL))
    }

    /// How far the new screen has opened, 0 to 1, and the point at the top
    /// of the window's content it opens from (x, logical): under the new
    /// tab of the window's `n` tabs in its frame at `frame`. `None` before
    /// the new tab is shown.
    pub fn reveal(&self, theme: &Theme, frame: RectF, n: usize) -> Option<(f32, f32)> {
        let s = self.shown?;
        let tab = tab_bar_showing(theme, frame, n, self.to).tabs.get(self.to).copied()?;
        Some((OPEN.at(s / REVEAL), tab.x + tab.w / 2.0))
    }

    /// The tab bar as it makes room for the new tab: each tab on its way
    /// from where it was among `n - 1` to its place among `n`, the new one
    /// growing from nothing where the bar ended.
    pub(super) fn bar(&self, theme: &Theme, frame: RectF, n: usize) -> TabBar {
        let after = tab_bar_showing(theme, frame, n, self.to);
        let k = CubicBezier::ENTER.at(self.at / GROW);
        if k >= 1.0 || n < 2 {
            return after;
        }
        let before = tab_bar_showing(theme, frame, n - 1, self.to.saturating_sub(1));
        let end = before.tabs.last().map_or(before.groove.x, |r| r.x + r.w);
        let tabs: Vec<RectF> = after
            .tabs
            .iter()
            .enumerate()
            .map(|(i, to)| {
                let from = match i.cmp(&self.to) {
                    std::cmp::Ordering::Less => before.tabs[i],
                    std::cmp::Ordering::Equal => RectF::new(end, to.y, 0.0, to.h),
                    std::cmp::Ordering::Greater => before.tabs[i - 1],
                };
                lerp(from, *to, k)
            })
            .collect();
        let closes = tabs.iter().zip(&after.closes).zip(&after.tabs).map(|((r, x), a)| RectF { x: r.x + (x.x - a.x), ..*x }).collect();
        TabBar { groove: lerp(before.groove, after.groove, k), tabs, closes, plus: after.plus, more: after.more }
    }

    /// How opaque the plate on the tab shown before still is.
    pub(super) fn old_plate(&self) -> f32 {
        let p = self.at / FLIGHT;
        1.0 - ((p - FADE.0) / (FADE.1 - FADE.0)).clamp(0.0, 1.0)
    }

    /// The drop in flight, where it is and how opaque, over a bar laid out
    /// as `bar` in the frame at `frame`; `None` once it has spread.
    pub(super) fn drop(&self, bar: &TabBar, frame: RectF) -> Option<(RectF, f32)> {
        if self.at >= FLIGHT {
            return None;
        }
        let slot = *bar.tabs.get(self.to)?;
        let plus = bar.plus;
        let cx = slot.x + slot.w / 2.0;
        let d = slot.h;
        // Out of the «+», swelling; up in an arc over the bar; down onto
        // the tab; spread along it.
        let keys = [
            (0.0, plus, 0.2),
            (0.18, RectF::new(plus.x - 6.0, plus.y - 2.0, plus.w + 4.0, plus.h + 4.0), 1.0),
            (0.55, RectF::new(cx - d / 2.0 + (plus.x - cx) * 0.35, frame.y - 6.0, d, d), 1.0),
            (0.78, RectF::new(cx - d / 2.0, slot.y, d, d), 1.0),
            (1.0, slot, 1.0),
        ];
        let p = FLY.at(self.at / FLIGHT);
        let i = keys.iter().rposition(|(t, _, _)| *t <= p).unwrap_or(0).min(keys.len() - 2);
        let ((t0, r0, a0), (t1, r1, a1)) = (keys[i], keys[i + 1]);
        let k = ((p - t0) / (t1 - t0)).clamp(0.0, 1.0);
        Some((lerp(r0, r1, k), a0 + (a1 - a0) * k))
    }

    /// How opaque the new tab's name is.
    pub(super) fn label(&self) -> f32 {
        self.shown.map_or(0.0, |s| (s / LABEL).clamp(0.0, 1.0))
    }
}

fn lerp(a: RectF, b: RectF, k: f32) -> RectF {
    RectF::new(a.x + (b.x - a.x) * k, a.y + (b.y - a.y) * k, a.w + (b.w - a.w) * k, a.h + (b.h - a.h) * k)
}

/// The plates under the tabs of a bar with a tab coming in, laid out as
/// `bar`: the one shown before as it fades, the one the drop spread into.
pub(super) fn plates(c: &mut Ctx, key: &str, d: &TabDrop, bar: &TabBar, dark: bool) {
    let h = bar.tabs[0].h;
    let old = d.old_plate();
    if let Some(r) = bar.tabs.get(d.from).filter(|_| old > 0.0) {
        let plate = c.segment_plate(h, Tint::Clear, false, dark).faded(old);
        c.lay(format!("{key}-{}", d.from), *r, &plate);
    }
    if let Some(r) = bar.tabs.get(d.to).filter(|_| d.at >= FLIGHT) {
        let plate = c.segment_plate(h, Tint::Clear, false, dark);
        c.lay(format!("{key}-{}", d.to), *r, &plate);
    }
}

/// The drop in flight over the bar laid out as `bar` in the frame at
/// `frame`, over the «+» it comes out of.
pub(super) fn flying(c: &mut Ctx, key: &str, d: &TabDrop, bar: &TabBar, frame: RectF, dark: bool) {
    if let Some((r, alpha)) = d.drop(bar, frame) {
        let g = Glass::button(r.h, Tint::Clear, &c.ground(dark)).hovered();
        c.lay(format!("{key}-drop"), r, &if alpha < 1.0 { g.faded(alpha) } else { g });
    }
}

/// Whether tab `i` has a plate under it as the new tab comes in.
pub(super) fn lit(d: &TabDrop, i: usize) -> bool {
    (i == d.from && d.old_plate() > 0.5) || (i == d.to && d.at >= FLIGHT)
}

#[cfg(test)]
mod tests {
    use super::super::testkit::theme;
    use super::*;
    use super::super::tabs::tab_bar;

    fn drop(at: f32, shown: Option<f32>) -> TabDrop {
        TabDrop { from: 0, to: 2, from_id: WindowId(1), at, shown }
    }

    const F: RectF = RectF { x: 0.0, y: 0.0, w: 1000.0, h: 600.0 };

    #[test]
    fn the_new_tab_grows_from_where_the_bar_ended() {
        let t = theme();
        let start = drop(0.0, None).bar(&t, F, 3);
        let two = tab_bar(&t, F, 2);
        assert_eq!(start.tabs[0], two.tabs[0], "the others where they were");
        assert_eq!(start.tabs[2].w, 0.0, "the new one from nothing");
        assert!((start.tabs[2].x - (two.tabs[1].x + two.tabs[1].w)).abs() < 0.01, "at the bar's end");
        assert_eq!(drop(GROW, None).bar(&t, F, 3), tab_bar(&t, F, 3), "then all in place");
    }

    #[test]
    fn the_drop_flies_from_the_plus_to_its_tab_over_the_bar() {
        let t = theme();
        let bar = tab_bar(&t, F, 3);
        let (first, a) = drop(0.0, None).drop(&bar, F).unwrap();
        assert_eq!((first, a), (bar.plus, 0.2), "out of the «+»");
        let high = (1..60).filter_map(|i| drop(FLIGHT * i as f32 / 60.0, None).drop(&bar, F)).map(|(r, _)| r.y).fold(f32::MAX, f32::min);
        assert!(high < bar.groove.y, "up in an arc over the bar: {high}");
        let (last, _) = drop(FLIGHT * 0.999, None).drop(&bar, F).unwrap();
        assert!((last.x - bar.tabs[2].x).abs() < 2.0 && (last.w - bar.tabs[2].w).abs() < 4.0, "spread over its tab: {last:?}");
        assert_eq!(drop(FLIGHT, None).drop(&bar, F), None, "then the plate");
    }

    #[test]
    fn the_old_plate_fades_as_the_drop_comes_and_the_screen_opens_once_shown() {
        let t = theme();
        assert_eq!(drop(0.0, None).old_plate(), 1.0);
        assert_eq!(drop(FLIGHT, None).old_plate(), 0.0);
        assert!(!drop(0.1, None).over_tab() && drop(FLIGHT * OVER_TAB, None).over_tab());
        assert_eq!(drop(FLIGHT, None).reveal(&t, F, 3), None, "not before its terminal drew");
        let (k, x) = drop(FLIGHT, Some(REVEAL / 2.0)).reveal(&t, F, 3).unwrap();
        let tab = tab_bar(&t, F, 3).tabs[2];
        assert!(k > 0.0 && k < 1.0 && (x - (tab.x + tab.w / 2.0)).abs() < 0.01, "from under its tab");
        assert!(!drop(FLIGHT, Some(0.1)).done() && drop(FLIGHT, Some(REVEAL)).done());
    }
}
