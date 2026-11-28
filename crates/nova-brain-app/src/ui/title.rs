// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The title row over all three columns, as Claude Code's: the button that
//! shows or hides the sessions at its left, the chat's header in the middle
//! (`header`), the panes' buttons at its right — clear of the compositor's
//! —, □ and × when the window took the title strip ([`STRIP`]). Where the
//! row draws nothing, a press moves the window.

use super::panes::PANES;
use super::{g, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};

/// The title strip the window takes from the compositor's frame, logical px:
/// the row is the header's height.
pub const STRIP: u32 = g::HEADER as u32;

const BUTTON: f32 = 28.0;
const GAP: f32 = 4.0;
/// From the row's left edge to the sessions' button.
const SIDE_X: f32 = 12.0;
/// Where the sessions' button ends: the header starts past it even with
/// the sessions hidden, or the spark and «Остановить» would lie on it.
pub(super) const CLEAR: f32 = SIDE_X + BUTTON;

/// Draw the row `r`; `left`: the sidebar's width under it (0 when hidden),
/// `controls`: what of its right end the compositor's controls take.
/// Returns where the panes' buttons start: the header ends there.
pub(super) fn row(b: &mut B, app: &BrainApp, r: RectF, left: f32, controls: f32, m: &mut dyn Measure) -> f32 {
    let _ = m;
    let hair = b.p.line;
    b.plate("title-line", RectF::new(r.x, r.y + r.h - 1.0, r.w, 1.0), PlateStyle::fill(0.0, hair, hair));
    let y = r.y + (r.h - BUTTON) / 2.0;
    // The sessions' button stays where it is whether they show or not.
    let side = RectF::new(r.x + SIDE_X, y, BUTTON, BUTTON);
    button(b, side, Icon::Columns, app.layout.sidebar, BrainAction::ToggleSidebar);
    let mut x = r.x + r.w - controls - 10.0;
    for pane in PANES.iter().rev().filter(|p| p.listed()) {
        x -= BUTTON;
        let on = app.layout.is_open(pane.id());
        button(b, RectF::new(x, y, BUTTON, BUTTON), pane.icon(), on, BrainAction::TogglePane(pane.id()));
        x -= GAP;
    }
    let _ = left;
    x
}

fn button(b: &mut B, r: RectF, icon: Icon, on: bool, action: BrainAction) {
    if on {
        let tint = b.theme.accent.nova.with_alpha(if b.dark { 0.18 } else { 0.10 });
        b.plate("title-on", r, PlateStyle::fill(7.0, tint, tint));
    }
    let color = if on { b.theme.accent.nova } else { b.text2() };
    b.icon(RectF::new(r.x + 7.0, r.y + 7.0, 14.0, 14.0), icon, color);
    b.hit(r, action);
}
