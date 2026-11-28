// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How full the chat's context is, as a chip under the composer beside
//! the account's limit (Claude Code keeps its ring there): a ring filled as
//! far as the context is, and «62%» — calm while there is room, amber from
//! [`WARN`] (the CLI compacts soon), red from [`FULL`]. A press opens its
//! menu (`menu::context`): how many tokens of how many, and «Сжать сейчас».

use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::context::{share, Context, FULL, WARN};
use nova_brain::models::Chip;
use nova_paint::{Icon, PlateStyle};

/// The ring, and the room around it and the share.
const RING: f32 = 15.0;
const GAP: f32 = 6.0;
const PAD: f32 = 8.0;

fn style(b: &B, c: &Context) -> nova_paint::TextStyle {
    let p = share(c);
    let color = match p {
        p if p >= FULL => b.theme.accent.danger,
        p if p >= WARN => b.theme.accent.warning,
        _ => b.text2(),
    };
    b.ts(13.0, if p >= WARN { 600 } else { 400 }, color)
}

fn label(c: &Context) -> String {
    format!("{:.0}%", share(c))
}

/// How wide the chip is.
pub(super) fn width(b: &B, c: &Context, m: &mut dyn Measure) -> f32 {
    PAD + RING + GAP + m.text_width(&label(c), &style(b, c)) + PAD
}

/// The chip ending at `right` on the row at `y`, `h` high; `open`: its
/// menu is. Returns where it is.
pub(super) fn chip(b: &mut B, c: &Context, right: f32, y: f32, h: f32, open: bool, m: &mut dyn Measure) -> RectF {
    let w = width(b, c, m);
    let r = RectF::new(right - w, y, w, h);
    if open {
        let tint = b.p.hover;
        b.plate("context-open", r, PlateStyle::fill(8.0, tint, tint));
    }
    let st = style(b, c);
    let ring = RectF::new(r.x + PAD, y + (h - RING) / 2.0, RING, RING);
    b.icon(ring, Icon::Ring, b.p.track);
    let p = share(c);
    let color = if p >= WARN { st.color } else { b.theme.accent.nova };
    let deg = (p / 100.0 * 360.0).round() as u16;
    if deg > 0 {
        b.icon(ring, Icon::Sweep(deg.max(8)), color);
    }
    b.line(ring.x + RING + GAP, y, h, label(c), st);
    b.hit(r, BrainAction::ChipMenu(Chip::Context));
    r
}
