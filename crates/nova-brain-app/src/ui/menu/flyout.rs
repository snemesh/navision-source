// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A menu's flyout: a row that opens a menu of its own beside the card
//! («Усилие ›»), as macOS's and Claude Code's. The row says which flyout
//! it opens ([`BrainAction::Flyout`]); what that lists is [`lines`]; where
//! it goes is [`place`], on the side [`side_of`] picks — the window's
//! pointer and arrows use the same side (`window/menu_aim.rs`).

use super::{model, Line};
use crate::ui::BrainAction;
use nova_anim::RectF;
use nova_brain::{models::Flyout, BrainApp};

/// Between the menu and its flyout.
const GAP: f32 = 4.0;
/// The flyout keeps this far inside the window.
const MARGIN: f32 = 8.0;

/// The side of its menu a flyout opens on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
}

/// The side with more room beside `card` in `body`: a menu at the
/// window's right (the model chip's) opens its flyouts at its left.
pub(crate) fn side_of(card: RectF, body: RectF) -> Side {
    let left = card.x - body.x;
    let right = body.x + body.w - (card.x + card.w);
    if left >= right {
        Side::Left
    } else {
        Side::Right
    }
}

/// What `flyout` lists for the shown chat.
pub(super) fn lines(app: &BrainApp, flyout: Flyout) -> Vec<Line> {
    match flyout {
        Flyout::Effort => model::efforts(app),
    }
}

/// Where a flyout `w`×`h` goes beside `card` on `side`: its foot on the
/// card's, as Claude Code's, kept inside `body`.
pub(super) fn place(card: RectF, side: Side, w: f32, h: f32, body: RectF) -> RectF {
    let x = match side {
        Side::Left => card.x - GAP - w,
        Side::Right => card.x + card.w + GAP,
    };
    let x = x.clamp(body.x + MARGIN, (body.x + body.w - w - MARGIN).max(body.x + MARGIN));
    let foot = card.y + card.h;
    let h = h.min(foot - body.y - MARGIN);
    RectF::new(x, (foot - h).max(body.y + MARGIN), w, h)
}

/// The actions of `lines` a press or Enter can pick, in order: the rows
/// the window lights and the arrows walk.
pub(super) fn rows(lines: &[Line]) -> Vec<BrainAction> {
    lines
        .iter()
        .filter_map(|l| match l {
            Line::Item { action, .. } | Line::Two { action, .. } | Line::Keyed { action, .. } | Line::Badged { action, .. } => Some(action.clone()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_at_the_right_opens_its_flyout_at_its_left_foot_to_foot() {
        let body = RectF::new(0.0, 0.0, 1000.0, 700.0);
        let card = RectF::new(700.0, 300.0, 260.0, 300.0);
        assert_eq!(side_of(card, body), Side::Left);
        assert_eq!(place(card, Side::Left, 240.0, 200.0, body), RectF::new(456.0, 400.0, 240.0, 200.0));
        let card = RectF::new(40.0, 300.0, 260.0, 300.0);
        assert_eq!(side_of(card, body), Side::Right);
        assert_eq!(place(card, Side::Right, 240.0, 200.0, body).x, 304.0);
    }

    #[test]
    fn a_flyout_keeps_inside_the_window() {
        let body = RectF::new(0.0, 0.0, 500.0, 400.0);
        let r = place(RectF::new(100.0, 100.0, 260.0, 280.0), Side::Left, 240.0, 600.0, body);
        assert_eq!((r.x, r.y, r.h), (8.0, 8.0, 372.0), "pressed to the edge, cut to the window");
    }
}
