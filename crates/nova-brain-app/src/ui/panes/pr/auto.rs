// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «PR» merges and fixes by itself (`nova_brain::forge::autopilot`):
//! under the buttons, a section «Само» with two switches — «Влить, когда
//! проверки пройдут», «Чинить упавшие проверки и ревью» — and the word
//! that they work while the chat is open; once the pull request is merged,
//! «В архив» for the chat instead.

use crate::words::forge as w;
use super::super::{BrainAction, B};
use super::ID;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::forge::{PrState, PullRequest};
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Toggle};
use nova_theme::Color;

/// A switch's row.
const ROW: f32 = 34.0;
const LINE: f32 = 20.0;

/// How tall the section is for `pr`.
pub(super) fn height(pr: &PullRequest) -> f32 {
    match pr.state {
        PrState::Open | PrState::Draft => 32.0 + 2.0 * ROW + LINE + 6.0,
        PrState::Merged => 32.0 + LINE + 6.0 + Size::S.height() + 10.0,
        PrState::Closed => 0.0,
    }
}

/// The section at `y`, `x`..`x + w`; returns the y under it.
pub(super) fn draw(b: &mut B, app: &BrainApp, pr: &PullRequest, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    match pr.state {
        PrState::Open | PrState::Draft => {
            let mut y = super::section(b, x, y, w, w::autopilot(), m);
            let merges = app.forge.autopilot.merges(app.current);
            let fixes = app.forge.autopilot.fixes(app.current);
            y = switch(b, "auto-merge", w::auto_merge(), merges, RectF::new(x, y, w, ROW), m);
            y = switch(b, "auto-fix", w::auto_fix(), fixes, RectF::new(x, y, w, ROW), m);
            let dim = b.ts(12.0, 400, b.text2());
            b.line(x, y, LINE, m.ellipsize(w::auto_while(), w, &dim), dim);
            y + LINE + 6.0
        }
        PrState::Merged => {
            let y = super::section(b, x, y, w, w::to_archive(), m);
            let dim = b.ts(12.5, 400, b.text2());
            b.line(x, y, LINE, m.ellipsize(w::merged_archive(), w, &dim), dim);
            let by = y + LINE + 6.0;
            b.button("pr-archive", x, by, Button::new(w::to_archive(), Size::S), BrainAction::Pane(ID, "archive".into()), m);
            by + Size::S.height() + 10.0
        }
        PrState::Closed => y,
    }
}

/// A switch's row: its words at the left, the switch at the right; a press
/// anywhere on it flips it.
fn switch(b: &mut B, what: &str, label: &str, on: bool, row: RectF, m: &mut dyn Measure) -> f32 {
    let (tw, th) = nova_paint::toggle::SIZE;
    let (x, y, w) = (row.x, row.y, row.w);
    b.hit(row, BrainAction::Pane(ID, format!("{what}:{}", if on { "off" } else { "on" })));
    let st = b.ts(13.0, 500, b.text1());
    b.line(x, y, ROW, m.ellipsize(label, w - tw - 12.0, &st), st);
    let (tx, ty) = (x + w - tw, y + (ROW - th) / 2.0);
    let (id, ground) = (b.id(&format!("pr-{what}")), b.ground());
    let accent = b.theme.accent.chosen;
    b.out.extend(Toggle::new(on).prims(&id, tx, ty, accent, Color::WHITE, &ground));
    y + ROW
}
