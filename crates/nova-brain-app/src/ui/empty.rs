// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new chat with nothing in it yet: the orb, the window's name, what the
//! composer can do, and hints from the machine as chips. A short window
//! keeps what fits above the composer: the orb goes first, then the line
//! under the name, so nothing is drawn over the composer's own lines (#814).

use super::{cloud, g, BrainAction, B, VIOLET};
use crate::words::ui as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::Icon;
use nova_theme::Color;

/// The orb and the room under it.
const ORB: f32 = 64.0 + 18.0;
/// The name's line and the room under it.
const TITLE: f32 = 34.0;
/// The line under the name.
const SUB: f32 = 20.0;
/// The least room kept over the block and under it.
const EDGE: f32 = 8.0;

/// What of the block fits a view `h` high: the orb, the line under the
/// name, and where the block starts below the view's top.
fn fit(h: f32) -> (bool, bool, f32) {
    let full = ORB + TITLE + SUB;
    let (orb, sub) = if h >= full + 2.0 * EDGE {
        (true, true)
    } else if h >= TITLE + SUB + 2.0 * EDGE {
        (false, true)
    } else {
        (false, false)
    };
    let block = if orb { ORB } else { 0.0 } + TITLE + if sub { SUB } else { 0.0 };
    // As high as a fifth of the window, as before; lower only to fit.
    let top = (h * 0.22).max(24.0).min(((h - block) / 2.0).max(0.0));
    (orb, sub, top)
}

pub(super) fn empty(b: &mut B, app: &mut BrainApp, view: RectF, m: &mut dyn Measure) {
    b.hit(view, BrainAction::Transcript);
    let (show_orb, show_sub, top) = fit(view.h);
    if view.h < TITLE {
        return;
    }
    let cx = view.x + view.w / 2.0;
    let mut y = view.y + top;
    // The next chat goes to the cloud: its sky, what it does there, no hints of this machine.
    let cloud = app.cloud().next;
    if show_orb {
        let orb = RectF::new(cx - 32.0, y, 64.0, 64.0);
        let (sky, glyph) = if cloud { (cloud::page::SKY, Icon::Cloud) } else { (VIOLET, Icon::Spark) };
        b.gradient("empty-orb", orb, sky);
        b.icon(RectF::new(orb.x + 18.0, orb.y + 18.0, 28.0, 28.0), glyph, Color::WHITE);
        y += ORB;
    }
    let ts = b.ts(22.0, 600, b.text1());
    let t = if cloud { nova_brain::words::cloud::choice() } else { w::app_name() };
    let tw = m.text_width(t, &ts);
    b.line(cx - tw / 2.0, y, 30.0, t, ts);
    y += TITLE;
    if !show_sub {
        return;
    }
    // Where the chat runs is in the composer's chips; here, what it can do.
    let sub = if cloud { nova_brain::words::cloud::new_about() } else { w::composer_keys() };
    let ss = b.ts(13.0, 400, b.text2());
    let sw = m.text_width(sub, &ss).min(view.w - 40.0);
    b.line(cx - sw / 2.0, y, SUB, m.ellipsize(sub, view.w - 40.0, &ss), ss);
    y += 30.0;
    if cloud {
        return;
    }
    hints(b, app, view, y + 14.0, m);
}

/// Hints from the machine, wrapped into rows of chips from `y` down, as
/// many rows as fit the view.
fn hints(b: &mut B, app: &mut BrainApp, view: RectF, mut y: f32, m: &mut dyn Measure) {
    // The transcript's column: the choice and the hints are as wide as it.
    let max_w = (view.w - 2.0 * g::PAD).min(g::MAX_TEXT);
    let cx = view.x + view.w / 2.0;
    let st = b.ts(13.0, 500, b.text1());
    let labels: Vec<String> = app.hints().iter().map(|h| m.ellipsize(&h.label, max_w - 28.0, &st)).collect();
    let mut rows: Vec<Vec<(usize, f32)>> = vec![Vec::new()];
    let mut used = 0.0;
    for (i, s) in labels.iter().enumerate() {
        let w = m.text_width(s, &st) + 28.0;
        if used > 0.0 && used + 8.0 + w > max_w {
            rows.push(Vec::new());
            used = 0.0;
        }
        used += if used > 0.0 { 8.0 } else { 0.0 } + w;
        if let Some(r) = rows.last_mut() {
            r.push((i, w));
        }
    }
    for row in rows {
        let total: f32 = row.iter().map(|(_, w)| w).sum::<f32>() + 8.0 * (row.len().saturating_sub(1)) as f32;
        let mut x = cx - total / 2.0;
        if y + 34.0 > view.y + view.h {
            break;
        }
        for (i, w) in row {
            b.chip("suggest", x, y, 34.0, &labels[i], st, BrainAction::Suggest(i), m);
            x += w + 8.0;
        }
        y += 42.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The block's bottom below the view's top.
    fn bottom(h: f32) -> f32 {
        let (orb, sub, top) = fit(h);
        top + if orb { ORB } else { 0.0 } + TITLE + if sub { SUB } else { 0.0 }
    }

    #[test]
    fn a_tall_view_keeps_everything_where_it_was() {
        for h in [600.0, 841.0, 1200.0] {
            let (orb, sub, top) = fit(h);
            assert!(orb && sub, "{h}");
            assert_eq!(top, (h * 0.22).max(24.0), "{h}: as before");
        }
    }

    #[test]
    fn a_short_view_drops_the_orb_then_the_line_and_never_runs_past_its_bottom() {
        let mut h = 300.0;
        while h >= TITLE {
            assert!(bottom(h) <= h + 0.01, "the block ends inside a view {h} high: {:?}", fit(h));
            h -= 1.0;
        }
        // 420×320's view above the composer (#814): the line under the name is kept, the orb gone.
        assert!(!fit(100.0).0);
        assert!(fit(100.0).1);
        assert!(!fit(40.0).1, "too short for the line under the name");
    }
}
