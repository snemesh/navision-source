// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What of the toolbar fits a narrow window, as in Preview on macOS: the
//! toolbar keeps «Готово» always, and what does not fit beside it goes,
//! from the least needed (copy, the history, the weight and the colour,
//! then the tools from the last), into a «»» menu at its end.

use crate::ui::{tool_icon, Act, Ui, BTN, SEP};
use crate::wells::WELL_W;
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_paint::{Icon, PlateStyle};
use nova_shot::ToolKind;

/// One part of the toolbar between its edge and «Готово».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Tool(ToolKind),
    Color,
    Width,
    Undo,
    Redo,
    /// «Вернуть исходный снимок», while an original is kept.
    Revert,
    Copy,
}

impl Part {
    /// The group it is in: a separator stands between two groups.
    pub(crate) fn group(self) -> u8 {
        match self {
            Part::Tool(_) => 0,
            Part::Color | Part::Width => 1,
            Part::Undo | Part::Redo | Part::Revert => 2,
            Part::Copy => 3,
        }
    }

    fn width(self) -> f32 {
        if matches!(self, Part::Color | Part::Width) { WELL_W } else { BTN }
    }

    /// What a click on it does, on the bar and in the menu.
    pub fn act(self) -> Act {
        match self {
            Part::Tool(t) => Act::Tool(t),
            Part::Color => Act::Colors,
            Part::Width => Act::Widths,
            Part::Undo => Act::Undo,
            Part::Redo => Act::Redo,
            Part::Revert => Act::Revert,
            Part::Copy => Act::Copy,
        }
    }

    /// Its line in the «»» menu: the icon and the words.
    fn line(self) -> (Option<Icon>, &'static str) {
        match self {
            Part::Tool(t) => (Some(tool_icon(t)), t.name()),
            Part::Color => (None, "Цвет…"),
            Part::Width => (None, "Толщина линии…"),
            Part::Undo => (Some(Icon::Undo), "Отменить"),
            Part::Redo => (Some(Icon::Redo), "Повторить"),
            Part::Revert => (Some(Icon::Restart), "Вернуть исходный снимок"),
            Part::Copy => (Some(Icon::Copy), "Копировать снимок"),
        }
    }
}

/// Every part in its place on the bar, left to right.
pub fn parts(original: bool) -> Vec<Part> {
    let mut out: Vec<Part> = ToolKind::ALL.into_iter().map(Part::Tool).collect();
    out.extend([Part::Color, Part::Width, Part::Undo, Part::Redo]);
    if original {
        out.push(Part::Revert);
    }
    out.push(Part::Copy);
    out
}

/// The order parts leave the bar in: copy and the history (their keys
/// stay), the weight and the colour, then the tools from the last.
fn tuck_order(parts: &[Part]) -> Vec<Part> {
    let mut order: Vec<Part> = parts.iter().rev().filter(|p| !matches!(p, Part::Tool(_))).copied().collect();
    order.sort_by_key(|p| match p {
        Part::Copy => 0,
        Part::Revert => 1,
        Part::Redo => 2,
        Part::Undo => 3,
        Part::Width => 4,
        _ => 5,
    });
    order.extend(parts.iter().rev().filter(|p| matches!(p, Part::Tool(_))));
    order
}

/// How wide the bar is with `shown` and, when `more`, the «»» button,
/// «Готово» `done_w` wide at its end.
pub fn bar_width(shown: &[Part], more: bool, done_w: f32) -> f32 {
    let groups = {
        let mut g: Vec<u8> = shown.iter().map(|p| p.group()).collect();
        g.dedup();
        g.len()
    };
    let seps = groups.saturating_sub(1) + usize::from(more && groups > 0);
    8.0 + shown.iter().map(|p| p.width()).sum::<f32>() + seps as f32 * SEP + if more { BTN } else { 0.0 } + 8.0 + done_w + 8.0
}

/// What fits a bar `room` wide: the parts shown, in their order, and
/// those in the «»» menu, in theirs.
pub fn fit(parts: &[Part], room: f32, done_w: f32) -> (Vec<Part>, Vec<Part>) {
    let mut shown = parts.to_vec();
    let mut tucked = Vec::new();
    for p in tuck_order(parts) {
        if bar_width(&shown, !tucked.is_empty(), done_w) <= room {
            break;
        }
        shown.retain(|s| *s != p);
        tucked.push(p);
    }
    tucked.sort_by_key(|p| parts.iter().position(|q| q == p));
    (shown, tucked)
}

const ITEM_H: f32 = 32.0;
const PAD: f32 = 6.0;
/// Room for the icon (or the tick of the tool in use) before the words.
const LEAD: f32 = 34.0;

impl Ui<'_> {
    /// «»»: two chevrons at `x`, the menu of what did not fit.
    pub(crate) fn more_button(&mut self, x: f32, mid: f32, open: bool) -> f32 {
        let b = RectF::new(x, mid - BTN / 2.0, BTN, BTN);
        if open {
            let tint = self.p.hover;
            self.plate("more-on", b, PlateStyle::fill(11.0, tint, tint));
        } else {
            self.lit(b, 11.0);
        }
        let c = 12.0;
        let ink = self.p.text_secondary;
        for dx in [-3.0, 3.0] {
            self.icon(RectF::new(b.x + (BTN - c) / 2.0 + dx, mid - c / 2.0, c, c), Icon::ChevRight, ink);
        }
        self.hit(b, Act::More);
        x + BTN
    }

    /// The «»» menu of `tucked` under `anchor`, over everything else; the
    /// tool in use `tool` ticked. A click beside it closes it.
    pub fn more_menu(&mut self, anchor: RectF, tucked: &[Part], tool: ToolKind, body: (f32, f32), m: &mut dyn Measure) {
        self.hit(RectF::new(0.0, 0.0, body.0, body.1), Act::MenuAway);
        let st = self.ts(13.5, 500, self.p.text);
        let text_w = tucked.iter().map(|p| m.text_width(p.line().1, &st)).fold(0.0, f32::max);
        let w = (2.0 * PAD + LEAD + text_w + 16.0).round();
        let h = 2.0 * PAD + tucked.len() as f32 * ITEM_H;
        let x = (anchor.x + anchor.w - w).clamp(6.0, (body.0 - w - 6.0).max(6.0));
        let r = RectF::new(x, anchor.y + anchor.h + 10.0, w, h);
        let (fill, drops) = (self.p.solid_window.with_alpha(1.0), self.glass_drops());
        let plate = PlateStyle { rim: self.p.rim, ring: self.p.hair_soft, ..PlateStyle::fill(14.0, fill, fill) };
        self.raised("more-menu", r, plate, &drops);
        self.hit(r, Act::Bar);
        let mut y = r.y + PAD;
        for &p in tucked {
            let at = RectF::new(r.x + PAD, y, r.w - 2.0 * PAD, ITEM_H);
            self.lit(at, 8.0);
            let (icon, words) = p.line();
            let on = p == Part::Tool(tool);
            let ink = if on { self.tick() } else { self.p.text_secondary };
            if let Some(icon) = icon {
                self.icon(RectF::new(at.x + 8.0, y + (ITEM_H - 18.0) / 2.0, 18.0, 18.0), icon, ink);
            }
            self.out.push(Prim::Text { pos: (at.x + LEAD, y + (ITEM_H - 13.5 * 1.3) / 2.0), text: words.into(), style: st });
            self.hit(at, p.act());
            y += ITEM_H;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::tests::{draw_with, window};
    use nova_app::{Cx, Strip};

    #[test]
    fn a_narrow_window_keeps_done_clear_of_the_controls_and_the_rest_in_the_menu() {
        let (mut w, _) = window();
        let strip = Some(Strip { height: crate::strip::STRIP as f32, controls: 110.0 });
        for width in [380.0, 480.0, 640.0, 900.0] {
            draw_with(&mut w, strip, (width, 600.0));
            let bar: Vec<_> = w.hits.iter().filter(|h| h.rect.y < 60.0 && !matches!(h.act, Act::Bar)).collect();
            let done = w.hits_for(Act::Done).expect("«Готово» is always there");
            assert!(done.x + done.w <= width - 110.0, "{width}: «Готово» under the window's buttons: {done:?}");
            for h in &bar {
                assert!(h.rect.x >= 0.0 && h.rect.x + h.rect.w <= width - 110.0 + 0.5, "{width}: {:?} at {:?}", h.act, h.rect);
            }
            assert_eq!(w.hits_for(Act::More).is_some(), width < 800.0, "{width}: what did not fit is in «»»");
        }
        // The menu: a tool from it is picked, and the menu closes.
        draw_with(&mut w, strip, (480.0, 600.0));
        let mut cx = Cx::default();
        w.act(&mut cx, Act::More);
        draw_with(&mut w, strip, (480.0, 600.0));
        let crop = w.hits_for(Act::Tool(ToolKind::Crop)).expect("the crop tool in the menu");
        assert!(crop.y > 60.0, "a line of the menu under the bar: {crop:?}");
        w.act(&mut cx, Act::Tool(ToolKind::Crop));
        assert_eq!(w.doc.as_ref().unwrap().tool, ToolKind::Crop);
        assert_eq!(w.style_menu, None, "the menu closed");
        // A wide window has no «»».
        draw_with(&mut w, strip, (1400.0, 800.0));
        assert!(w.hits_for(Act::More).is_none());
    }

    const DONE: f32 = 76.0;

    #[test]
    fn a_wide_bar_keeps_everything_and_has_no_menu() {
        let all = parts(true);
        let (shown, tucked) = fit(&all, 2000.0, DONE);
        assert_eq!(shown, all);
        assert!(tucked.is_empty());
        // The bar as drawn before: tools, three separators, the wells, history, copy, «Готово».
        let w = bar_width(&all, false, DONE);
        assert_eq!(w, 8.0 + 11.0 * BTN + SEP + 2.0 * WELL_W + SEP + 3.0 * BTN + SEP + BTN + 8.0 + DONE + 8.0);
    }

    #[test]
    fn a_narrow_bar_tucks_the_least_needed_first_and_keeps_done() {
        let all = parts(false);
        let full = bar_width(&all, false, DONE);
        let (shown, tucked) = fit(&all, full - 1.0, DONE);
        assert!(bar_width(&shown, true, DONE) <= full - 1.0);
        assert!(tucked.contains(&Part::Copy) && tucked.iter().all(|p| matches!(p, Part::Copy | Part::Redo | Part::Undo)), "copy and the history go first: {tucked:?}");
        assert!(shown.contains(&Part::Tool(ToolKind::Crop)), "the tools stay while the rest can go");
        // Narrower: the history and the wells go, then the last tools.
        let (shown, tucked) = fit(&all, 360.0, DONE);
        assert!(bar_width(&shown, true, DONE) <= 360.0, "{shown:?}");
        for p in [Part::Copy, Part::Undo, Part::Redo, Part::Color, Part::Width, Part::Tool(ToolKind::Crop)] {
            assert!(tucked.contains(&p), "{p:?} in the menu: {tucked:?}");
        }
        assert_eq!(shown.first(), Some(&Part::Tool(ToolKind::Arrow)), "the first tool stays longest");
        // In the menu in the bar's own order.
        let at = |p: &Part| all.iter().position(|q| q == p).unwrap();
        assert!(tucked.windows(2).all(|w| at(&w[0]) < at(&w[1])), "{tucked:?}");
        // However narrow, «Готово» and «»» are what is left.
        let (shown, tucked) = fit(&all, 10.0, DONE);
        assert!(shown.is_empty() && tucked.len() == all.len());
    }
}
