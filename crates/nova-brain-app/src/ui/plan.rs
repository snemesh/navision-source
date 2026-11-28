// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's plan at the top of its turn, as Claude Code's task card: a
//! solid card of rows, each a ring and its words — done, the focus gradient
//! with a tick; in progress, a spinner in the agent's colours (it moves on
//! with the seconds the live line already redraws at, never a frame of its
//! own); to do, a dashed ring. While the agent works and the card of the
//! last turn has scrolled away, a strip pinned to the top of the transcript
//! keeps the count («План · 3/7») and the step in progress.

use crate::words::ui as w;
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{PlanItem, PlanStatus, Progress};
use nova_paint::{Icon, PlateStyle};
use nova_theme::Color;

/// Inside the card, round its rows (the mockup's `.card` padding).
const PAD: f32 = 6.0;
/// A step's row, as Claude Code's 32 px rows.
pub(super) const STEP: f32 = 32.0;
/// A step's ring.
const RING: f32 = 15.0;
/// Height of the pinned strip.
pub(super) const PINNED: f32 = 32.0;

/// The card's height for `items`.
pub(super) fn height(items: &[PlanItem]) -> f32 {
    2.0 * PAD + items.len() as f32 * STEP
}

/// "План · 3/7".
fn title(p: Progress) -> String {
    w::plan(p.done, p.total)
}

/// The progress bar in `r`: done of all, in the accent.
fn bar(b: &mut B, p: Progress, r: RectF) {
    let track = b.text2().with_alpha(0.18);
    b.plate("plan-track", r, PlateStyle::fill(r.h / 2.0, track, track));
    if p.total > 0 && p.done > 0 {
        let c = b.theme.accent.success;
        let w = (r.w * p.done as f32 / p.total as f32).max(r.h);
        b.plate("plan-done", RectF::new(r.x, r.y, w, r.h), PlateStyle::fill(r.h / 2.0, c, c));
    }
}

/// The card in `r`.
pub(super) fn card(b: &mut B, items: &[PlanItem], r: RectF, m: &mut dyn Measure) {
    b.drops("plan", r, 14.0, &[(0.0, 0.0, 1.0, b.p.hair_soft), (6.0, 18.0, 0.0, b.p.shadow_soft)]);
    // The composer's ground: solid as the mockup's `--solid` in both themes.
    let style = b.strong(14.0);
    b.plate("plan", r, style);
    let turn = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut y = r.y + PAD;
    for item in items {
        step(b, item, RectF::new(r.x + PAD + 10.0, y, r.w - 2.0 * PAD - 20.0, STEP), turn, m);
        y += STEP;
    }
    b.hit(r, BrainAction::Plan);
}

/// One step in `r`: its ring and its words; `turn`: the spinner's place
/// (the wall clock's seconds).
fn step(b: &mut B, item: &PlanItem, r: RectF, turn: u64, m: &mut dyn Measure) {
    let ring = RectF::new(r.x, r.y + (r.h - RING) / 2.0, RING, RING);
    let style = match item.status {
        PlanStatus::Done => {
            let [top, bottom] = b.theme.accent.focus_on;
            b.plate("plan-done", ring, PlateStyle::fill(RING / 2.0, top, bottom));
            b.icon(RectF::new(ring.x + 3.0, ring.y + 3.0, RING - 6.0, RING - 6.0), Icon::Check, Color::WHITE);
            b.ts(14.0, 400, b.p.text_tertiary)
        }
        PlanStatus::InProgress => {
            spinner(b, ring, turn);
            b.ts(14.0, 500, b.text1())
        }
        PlanStatus::Pending => {
            dashed(b, ring, b.text2().with_alpha(0.45));
            b.ts(14.0, 400, b.text1())
        }
    };
    let x = ring.x + RING + 10.0;
    b.line(x, r.y, r.h, m.ellipsize(&item.text, r.x + r.w - x, &style), style);
}

/// The spinner in `r`: three quarters of a ring of beads, violet fading to
/// cyan and out (the mockup's conic gradient), turned an eighth a second.
pub(super) fn spinner(b: &mut B, r: RectF, turn: u64) {
    const BEADS: usize = 14;
    let (from, to) = (b.theme.accent.agent_from, b.theme.accent.agent_to);
    let (cx, cy, radius, d) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0 - 1.4, 2.8);
    let start = (turn % 8) as f32 / 8.0 * std::f32::consts::TAU;
    for k in 0..BEADS {
        let t = k as f32 / BEADS as f32;
        let a = start - t * 0.75 * std::f32::consts::TAU;
        let c = from.mix(to, t).with_alpha(1.0 - 0.8 * t);
        let at = RectF::new(cx + radius * a.cos() - d / 2.0, cy + radius * a.sin() - d / 2.0, d, d);
        b.plate("plan-spin", at, PlateStyle::fill(d / 2.0, c, c));
    }
}

/// A dashed ring in `r`: dots round its edge (the mockup's `dashed` border).
pub(super) fn dashed(b: &mut B, r: RectF, c: Color) {
    const DASHES: usize = 10;
    let (cx, cy, radius, d) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0 - 0.75, 1.6);
    for k in 0..DASHES {
        let a = k as f32 / DASHES as f32 * std::f32::consts::TAU;
        let at = RectF::new(cx + radius * a.cos() - d / 2.0, cy + radius * a.sin() - d / 2.0, d, d);
        b.plate("plan-dash", at, PlateStyle::fill(d / 2.0, c, c));
    }
}

/// The strip pinned to the top of `view` (the transcript): the count, the
/// bar and the step in progress (else the next to do).
pub(super) fn pinned(b: &mut B, items: &[PlanItem], view: RectF, width: f32, m: &mut dyn Measure) {
    let r = RectF::new(view.x + (view.w - width) / 2.0, view.y + 6.0, width, PINNED);
    // Solid: the transcript scrolls under it.
    let fill = b.p.solid_window.with_alpha(1.0);
    b.drops("plan-pin", r, PINNED / 2.0, &nova_paint::recipe::chip_drops(b.p));
    b.plate("plan-pin", r, PlateStyle { rim: b.p.rim, ring: b.p.hair_soft, ..PlateStyle::fill(PINNED / 2.0, fill, fill) });
    let p = Progress::of(items);
    let hs = b.ts(12.5, 600, b.text1());
    let label = title(p);
    let x = r.x + 14.0;
    b.icon(RectF::new(x, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0), Icon::List, b.text2());
    let tw = m.text_width(&label, &hs);
    b.line(x + 20.0, r.y, r.h, label, hs);
    let bx = x + 20.0 + tw + 10.0;
    bar(b, p, RectF::new(bx, r.y + r.h / 2.0 - 2.0, 48.0, 4.0));
    let now = items.iter().find(|i| i.status == PlanStatus::InProgress).or_else(|| items.iter().find(|i| i.status == PlanStatus::Pending));
    if let Some(now) = now {
        let st = b.ts(12.5, 400, b.text2());
        let tx = bx + 48.0 + 12.0;
        b.line(tx, r.y, r.h, m.ellipsize(&now.text, r.x + r.w - 14.0 - tx, &st), st);
    }
    b.hit(r, BrainAction::Plan);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_grows_with_its_steps() {
        let item = |t: &str| PlanItem { text: t.into(), status: PlanStatus::Pending };
        assert_eq!(height(&[item("a"), item("b")]) - height(&[item("a")]), STEP);
        assert_eq!(height(&[item("a")]), STEP + 2.0 * PAD);
        assert_eq!(title(Progress { done: 3, total: 7 }), "План · 3/7");
    }
}
