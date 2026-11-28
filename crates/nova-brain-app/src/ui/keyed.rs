// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keyboard outside the message field: which controls Tab stops on
//! and the ring around the one that has the keys (#729: Tab did nothing,
//! the model, the mode and the folder took the mouse alone). The stops are
//! the reaction bar's emoji over a selection in an answer, when it shows,
//! then the composer's chips, left to right, then the sidebar, top to
//! bottom; past the last one Tab comes back to the message.

use super::{BrainAction, BrainHit, B};
use nova_anim::RectF;
use nova_paint::PlateStyle;
use nova_theme::Color;

/// The part of the window a stop is in: the arrows move within it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// The reaction bar over the selected text ([`super::react`]).
    React,
    Chips,
    Sidebar,
}

/// A control Tab stops on: where it is drawn, what it does, its part.
#[derive(Debug, Clone, PartialEq)]
pub struct Stop {
    pub rect: RectF,
    pub action: BrainAction,
    pub zone: Zone,
}

/// The tallest a chip's region is: a chip, not the composer's box.
const CHIP_MOST: f32 = super::chips::H + 1.0;
/// From the composer's box down to its chips, and a little more.
const CHIPS_BELOW: f32 = 24.0;

/// The stops of `hits` (as drawn, either order) with the composer's box at
/// `field`, `None` when the chat is not shown (a page has its own keys),
/// in Tab's order. A control drawn only under the pointer (a row's «×»,
/// a group's «···») is not a stop.
pub fn stops(hits: &[BrainHit], field: Option<RectF>) -> Vec<Stop> {
    let below = field.map(|f| f.y + f.h);
    let chip = |h: &BrainHit| {
        let Some(top) = below else { return false };
        let f = field.unwrap_or_default();
        h.rect.y >= top && h.rect.y <= top + CHIPS_BELOW && h.rect.h <= CHIP_MOST && h.rect.x >= f.x - 1.0 && h.rect.x < f.x + f.w && chip_action(&h.action)
    };
    let edge = hits.iter().find(|h| h.action == BrainAction::Sidebar).map_or(nova_brain::layout::SIDEBAR_WIDTH as f32, |h| h.rect.x + h.rect.w);
    let side = |h: &BrainHit| h.rect.x + h.rect.w <= edge + 0.5 && side_action(&h.action);
    let mut react: Vec<Stop> = Vec::new();
    let mut chips: Vec<Stop> = Vec::new();
    let mut sidebar: Vec<Stop> = Vec::new();
    for h in hits {
        let (list, zone) = if matches!(h.action, BrainAction::React(_)) {
            (&mut react, Zone::React)
        } else if chip(h) {
            (&mut chips, Zone::Chips)
        } else if side(h) {
            (&mut sidebar, Zone::Sidebar)
        } else {
            continue;
        };
        // A control drawn twice (its words and its glyph) is one stop.
        if !list.iter().any(|s| s.action == h.action) {
            list.push(Stop { rect: h.rect, action: h.action.clone(), zone });
        }
    }
    chips.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
    sidebar.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y).then(a.rect.x.total_cmp(&b.rect.x)));
    react.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
    react.into_iter().chain(chips).chain(sidebar).collect()
}

/// What the chips under the composer do: their menus, the folder shown in
/// Files, «Рабочее дерево». The limit only has a tooltip.
fn chip_action(a: &BrainAction) -> bool {
    matches!(a, BrainAction::ChipMenu(_) | BrainAction::ModelMenu | BrainAction::OpenLink(_) | BrainAction::History(_))
}

/// What the sidebar's own rows do: its top items, a chat, a group's head,
/// a past session, the settings at its foot.
fn side_action(a: &BrainAction) -> bool {
    matches!(
        a,
        BrainAction::NewChat
            | BrainAction::Search
            | BrainAction::Dispatcher
            | BrainAction::Select(_)
            | BrainAction::ShowArchived(_)
            | BrainAction::Fold(_)
            | BrainAction::History(_)
            | BrainAction::AssistantSettings
    )
}

/// Where Tab (`back`: Shift+Tab) goes from `at` (`None`: the message):
/// the next stop, or the message again past either end.
pub fn tab(stops: &[Stop], at: Option<&BrainAction>, back: bool) -> Option<BrainAction> {
    let i = at.and_then(|a| stops.iter().position(|s| s.action == *a));
    let next = match (i, back) {
        (None, false) => 0,
        (None, true) => stops.len().checked_sub(1)?,
        (Some(i), false) => i + 1,
        (Some(i), true) => i.checked_sub(1)?,
    };
    stops.get(next).map(|s| s.action.clone())
}

/// Where an arrow (`back`: up or left) goes from `at`: the next stop of its
/// part of the window; it stays at either end.
pub fn arrow(stops: &[Stop], at: &BrainAction, back: bool) -> Option<BrainAction> {
    let i = stops.iter().position(|s| s.action == *at)?;
    let zone = stops[i].zone;
    let next = if back { i.checked_sub(1)? } else { i + 1 };
    stops.get(next).filter(|s| s.zone == zone).map(|s| s.action.clone())
}

/// The ring around the control that has the keys, over everything under it:
/// the accent's line and a soft halo, as the shell's controls have.
pub(super) fn ring(b: &mut B, r: RectF) {
    let accent = if b.dark { b.theme.accent.chosen[0] } else { b.theme.accent.chosen[1] };
    let grow = |r: RectF, by: f32| RectF::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by);
    let radius = (r.h / 2.0).min(10.0);
    let halo = PlateStyle { ring: accent.with_alpha(0.18), ring_w: 3.0, ..PlateStyle::fill(radius + 4.0, Color::TRANSPARENT, Color::TRANSPARENT) };
    b.plate("key-halo", grow(r, 3.0), halo);
    let line = PlateStyle { ring: accent, ring_w: 2.0, ..PlateStyle::fill(radius + 1.0, Color::TRANSPARENT, Color::TRANSPARENT) };
    b.plate("key-ring", grow(r, 1.0), line);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::models::Chip;

    fn hit(x: f32, y: f32, w: f32, h: f32, action: BrainAction) -> BrainHit {
        BrainHit { rect: RectF::new(x, y, w, h), action, glass: false }
    }

    fn drawn() -> Vec<BrainHit> {
        vec![
            hit(0.0, 50.0, 272.0, 650.0, BrainAction::Sidebar),
            hit(8.0, 60.0, 256.0, 32.0, BrainAction::NewChat),
            hit(8.0, 140.0, 256.0, 30.0, BrainAction::Select(7)),
            hit(240.0, 144.0, 20.0, 20.0, BrainAction::Close(7)),
            hit(8.0, 100.0, 256.0, 32.0, BrainAction::Search),
            hit(272.0, 50.0, 700.0, 500.0, BrainAction::Transcript),
            hit(300.0, 560.0, 640.0, 80.0, BrainAction::Composer),
            hit(900.0, 600.0, 32.0, 32.0, BrainAction::Send),
            hit(820.0, 648.0, 120.0, 26.0, BrainAction::ModelMenu),
            hit(304.0, 648.0, 100.0, 26.0, BrainAction::ChipMenu(Chip::Folder)),
            hit(410.0, 648.0, 80.0, 26.0, BrainAction::ChipMenu(Chip::Mode)),
            hit(500.0, 300.0, 80.0, 18.0, BrainAction::OpenLink(nova_brain::markdown::Link::Url("https://x".into()))),
        ]
    }

    fn field() -> Option<RectF> {
        Some(RectF::new(300.0, 560.0, 640.0, 80.0))
    }

    #[test]
    fn the_chips_left_to_right_then_the_sidebar_top_down() {
        let s: Vec<BrainAction> = stops(&drawn(), field()).into_iter().map(|s| s.action).collect();
        assert_eq!(
            s,
            [BrainAction::ChipMenu(Chip::Folder), BrainAction::ChipMenu(Chip::Mode), BrainAction::ModelMenu, BrainAction::NewChat, BrainAction::Search, BrainAction::Select(7)],
            "not the composer's buttons, a link in the answer, a row's «×» or the backgrounds"
        );
        assert!(stops(&drawn(), None).iter().all(|s| s.zone == Zone::Sidebar), "a page: the sidebar alone");
    }

    #[test]
    fn the_reaction_bar_comes_first_left_to_right_and_its_arrows_stay_in_it() {
        let mut hits = drawn();
        hits.push(hit(560.0, 250.0, 36.0, 44.0, BrainAction::React(1)));
        hits.push(hit(520.0, 250.0, 40.0, 44.0, BrainAction::React(0)));
        let s = stops(&hits, field());
        assert_eq!(tab(&s, None, false), Some(BrainAction::React(0)), "from the message: the bar's first emoji");
        assert_eq!(arrow(&s, &BrainAction::React(0), false), Some(BrainAction::React(1)));
        assert_eq!(arrow(&s, &BrainAction::React(1), false), None, "the bar's last: not on to the chips");
        assert_eq!(tab(&s, Some(&BrainAction::React(1)), false), Some(BrainAction::ChipMenu(Chip::Folder)));
    }

    #[test]
    fn tab_goes_round_through_the_message() {
        let s = stops(&drawn(), field());
        let folder = BrainAction::ChipMenu(Chip::Folder);
        assert_eq!(tab(&s, None, false), Some(folder.clone()), "from the message: the first chip");
        assert_eq!(tab(&s, Some(&folder), false), Some(BrainAction::ChipMenu(Chip::Mode)));
        assert_eq!(tab(&s, Some(&folder), true), None, "Shift+Tab before the first: the message");
        assert_eq!(tab(&s, None, true), Some(BrainAction::Select(7)), "Shift+Tab from the message: the last");
        assert_eq!(tab(&s, Some(&BrainAction::Select(7)), false), None, "past the last: the message");
        assert_eq!(tab(&[], None, false), None);
        assert_eq!(tab(&s, Some(&BrainAction::Select(99)), false), Some(folder), "what is gone starts again");
    }

    #[test]
    fn the_arrows_stay_in_their_part() {
        let s = stops(&drawn(), field());
        assert_eq!(arrow(&s, &BrainAction::NewChat, false), Some(BrainAction::Search));
        assert_eq!(arrow(&s, &BrainAction::NewChat, true), None, "the first of the sidebar: not over to the model");
        assert_eq!(arrow(&s, &BrainAction::ModelMenu, false), None, "the last chip: not down into the sidebar");
        assert_eq!(arrow(&s, &BrainAction::ModelMenu, true), Some(BrainAction::ChipMenu(Chip::Mode)));
    }
}
