// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reactions in the transcript ([`nova_brain::react`]), as Slack's and
//! Telegram's: over text selected in an answer a glass bar of emoji stands
//! — the way Medium's and ChatGPT's bar stands over a selection — and a
//! click puts one on the fragment. What stays: chips of the emoji under the
//! answer reacted to, and the user's turn as a compact line «👍 «…»» at the
//! right instead of a bubble of the words the agent heard. The emoji are
//! the colour font's (`nova_raster::text`, Noto Color Emoji).

use super::{BrainAction, B};
use crate::select::{LineKey, Selection};
use crate::words::react as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::react::{Reaction, SET};
use nova_brain::Entry;
use nova_paint::{recipe, PlateStyle};
use std::time::{Duration, Instant};

/// How long the bar takes to appear: quick, as a menu's opening.
const APPEAR: Duration = Duration::from_millis(160);

/// The bar as shown: over which selection, since when; `now`: the frame
/// being drawn (the window sets it).
#[derive(Debug)]
pub struct Bar {
    shown: Option<((LineKey, LineKey), Instant)>,
    pub now: Instant,
}

impl Default for Bar {
    fn default() -> Self {
        Bar { shown: None, now: Instant::now() }
    }
}

impl Bar {
    /// It is still appearing.
    pub fn moving(&self, now: Instant) -> bool {
        self.shown.is_some_and(|(_, since)| nova_anim::clock::between(since, now) < APPEAR.as_secs_f32())
    }

    /// Nothing shown: the next bar appears anew.
    pub fn hide(&mut self) {
        self.shown = None;
    }

    /// The bar for the selection `keys` (`None`: no bar): how far in it
    /// is, 0–1; a selection of other lines starts it again.
    fn appear(&mut self, keys: Option<(LineKey, LineKey)>) -> Option<f32> {
        let Some(keys) = keys else {
            self.shown = None;
            return None;
        };
        let since = match self.shown {
            Some((was, since)) if was == keys => since,
            _ => self.now,
        };
        self.shown = Some((keys, since));
        Some((nova_anim::clock::between(since, self.now) / APPEAR.as_secs_f32()).min(1.0))
    }
}

/// The answer a reaction on `sel` would be on: the first answer of
/// `transcript` it takes letters of; `None` with nothing of an answer
/// selected, or while the selection is being made.
pub fn target(sel: &Selection, transcript: &[Entry]) -> Option<u64> {
    let ((from, _), (to, _)) = sel.keys().filter(|_| !sel.held())?;
    transcript.iter().filter(|e| e.seq >= from && e.seq <= to).find(|e| nova_brain::react::reactable(e)).map(|e| e.seq)
}

/// How far in the bar over `sel` is this frame; `None`: no bar.
pub(super) fn frame(bar: &mut Bar, sel: &Selection, transcript: &[Entry]) -> Option<f32> {
    let keys = target(sel, transcript).and(sel.keys());
    bar.appear(keys)
}

/// A cell of the bar: an emoji and the room round it.
const CELL: f32 = 36.0;
/// The bar's padding round its cells.
const PAD: f32 = 4.0;
/// The emoji's size in the bar; under the pointer it grows.
const EMOJI: f32 = 20.0;
const EMOJI_LIT: f32 = 24.0;
/// Between the bar and the selected line it stands over.
const GAP: f32 = 8.0;
/// How far the bar rises as it appears.
const RISE: f32 = 6.0;

/// A row of chips under an answer reacted to, and its chips.
pub(super) const CHIPS_ROW: f32 = 30.0;
const CHIP_H: f32 = 24.0;
const CHIP_EMOJI: f32 = 14.0;
/// The user's turn that is a reaction: its line at the right.
pub(super) const REACTED_ROW: f32 = 32.0;
const REACTED_MOST: f32 = 360.0;

/// The bar's size.
fn size() -> (f32, f32) {
    (SET.len() as f32 * CELL + 2.0 * PAD, CELL + 2.0 * PAD)
}

/// Where the bar stands for the selected text lit at `lit` (the visible
/// highlights, in the window), inside `view`: over the first line, across
/// its middle; under the last one when there is no room over it. `None`:
/// nothing selected is in sight.
pub(super) fn place(lit: &[RectF], view: RectF) -> Option<RectF> {
    let top = lit.iter().map(|r| r.y).fold(f32::INFINITY, f32::min);
    let bottom = lit.iter().map(|r| r.y + r.h).fold(f32::NEG_INFINITY, f32::max);
    if !top.is_finite() {
        return None;
    }
    let first: Vec<&RectF> = lit.iter().filter(|r| (r.y - top).abs() < 0.5).collect();
    let (left, right) = (first.iter().map(|r| r.x).fold(f32::INFINITY, f32::min), first.iter().map(|r| r.x + r.w).fold(f32::NEG_INFINITY, f32::max));
    let (w, h) = size();
    let over = top - GAP - h;
    let y = if over >= view.y + 4.0 { over } else { (bottom + GAP).min(view.y + view.h - h - 4.0) };
    let x = ((left + right) / 2.0 - w / 2.0).clamp(view.x + 8.0, (view.x + view.w - w - 8.0).max(view.x + 8.0));
    Some(RectF::new(x, y, w, h))
}

/// The bar at `r`, `appear` of the way in (0–1, eased here): its emoji
/// buttons, the one under the pointer lit and larger.
pub(super) fn bar(b: &mut B, r: RectF, appear: f32, m: &mut dyn Measure) {
    // Ease out: fast at first, settling.
    let e = 1.0 - (1.0 - appear.clamp(0.0, 1.0)).powi(3);
    let r = RectF::new(r.x, r.y + (1.0 - e) * RISE, r.w, r.h);
    let (style, drops) = recipe::dense_glass(b.p, b.dark, r.h / 2.0, (0.94 * e, 0.88 * e));
    let drops: Vec<_> = drops.iter().map(|&(blur, y, spread, c)| (blur, y, spread, c.with_alpha(c.a * e))).collect();
    b.drops("react-bar", r, r.h / 2.0, &drops);
    b.plate("react-bar", r, PlateStyle { rim: style.rim.with_alpha(style.rim.a * e), outline: style.outline.with_alpha(style.outline.a * e), ..style });
    for (i, (emoji, _)) in SET.iter().enumerate() {
        let cell = RectF::new(r.x + PAD + i as f32 * CELL, r.y + PAD, CELL, CELL);
        let lit = b.hover.is_some_and(|(x, y)| x >= cell.x && x < cell.x + cell.w && y >= r.y && y < r.y + r.h);
        if lit {
            let tint = b.p.hover;
            b.plate("react-lit", RectF::new(cell.x + 2.0, cell.y + 2.0, cell.w - 4.0, cell.h - 4.0), PlateStyle::fill(10.0, tint, tint));
        }
        emoji_at(b, cell, emoji, if lit { EMOJI_LIT } else { EMOJI }, e, m);
        // The cells take the whole bar: a click between two emoji does not fall through and drop the selection.
        let left = if i == 0 { r.x } else { cell.x };
        let right = if i + 1 == SET.len() { r.x + r.w } else { cell.x + cell.w };
        let hit = RectF::new(left, r.y, right - left, r.h);
        b.hit(hit, BrainAction::React(i));
    }
}

/// `emoji` `size` px, centred in `cell`, `alpha` opaque.
fn emoji_at(b: &mut B, cell: RectF, emoji: &str, size: f32, alpha: f32, m: &mut dyn Measure) {
    let st = b.ts(size, 400, b.text1().with_alpha(alpha));
    let wd = m.text_width(emoji, &st);
    b.line(cell.x + (cell.w - wd) / 2.0, cell.y, cell.h, emoji, st);
}

/// The chips of `emoji` under an answer, in `r` (a row [`CHIPS_ROW`] tall):
/// one per emoji, with a count when it was put more than once.
pub(super) fn chips(b: &mut B, r: RectF, emoji: &[String], m: &mut dyn Measure) {
    let mut counted: Vec<(&str, usize)> = Vec::new();
    for e in emoji {
        match counted.iter_mut().find(|(c, _)| c == e) {
            Some((_, n)) => *n += 1,
            None => counted.push((e, 1)),
        }
    }
    let count = b.ts(12.0, 600, b.text2());
    let mut x = r.x;
    let y = r.y + (r.h - CHIP_H) / 2.0;
    for (e, n) in &counted {
        let st = b.ts(CHIP_EMOJI, 400, b.text1());
        let n_text = (*n > 1).then(|| n.to_string());
        let wd = m.text_width(e, &st) + n_text.as_ref().map_or(0.0, |t| 4.0 + m.text_width(t, &count)) + 20.0;
        let chip = RectF::new(x, y, wd, CHIP_H);
        b.raised("react-chip", chip, CHIP_H / 2.0);
        b.line(x + 10.0, y, CHIP_H, *e, st);
        if let Some(t) = n_text {
            b.line(x + 10.0 + m.text_width(e, &st) + 4.0, y, CHIP_H, t, count);
        }
        x += wd + 6.0;
    }
    let all: Vec<&str> = emoji.iter().map(String::as_str).collect();
    b.tell(RectF::new(r.x, y, (x - r.x).max(0.0), CHIP_H), w::reactions(&all.join(" ")));
}

/// The user's turn that is reaction `re`: «👍 «fragment…»» on a soft plate
/// at the right of `r`, where their bubble would be.
pub(super) fn reacted(b: &mut B, r: RectF, re: &Reaction, m: &mut dyn Measure) {
    let st = b.ts(16.0, 400, b.text1());
    let quote_st = b.ts(12.5, 400, b.text2());
    let quote_room = REACTED_MOST - 44.0;
    let quote = m.ellipsize(&format!("«{}»", one_line(&re.quote)), quote_room, &quote_st);
    let wd = 12.0 + m.text_width(&re.emoji, &st) + 8.0 + m.text_width(&quote, &quote_st) + 14.0;
    let h = REACTED_ROW - 6.0;
    let plate = RectF::new(r.x + r.w - wd, r.y + 3.0, wd, h);
    let tint = b.theme.accent.agent_from.with_alpha(if b.dark { 0.16 } else { 0.07 });
    b.plate("reacted", plate, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(h / 2.0, tint, tint) });
    b.line(plate.x + 12.0, plate.y, h, re.emoji.as_str(), st);
    let qx = plate.x + 12.0 + m.text_width(&re.emoji, &st) + 8.0;
    b.line(qx, plate.y, h, quote, quote_st);
    b.tell(plate, w::reacted(&re.emoji, &one_line(&re.quote)));
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_moves_only_while_it_appears() {
        let t0 = Instant::now();
        let mut bar = Bar { shown: None, now: t0 };
        assert!(!bar.moving(t0), "no bar: nothing moves");
        assert_eq!(bar.appear(Some(((1, 0), (1, 2)))), Some(0.0), "it sets off");
        bar.now = t0 + Duration::from_millis(80);
        assert!(bar.appear(Some(((1, 0), (1, 2)))).is_some_and(|a| a > 0.0 && a < 1.0));
        assert!(bar.moving(bar.now));
        assert!(!bar.moving(t0 + APPEAR * 30), "in: it rests");
        assert_eq!(bar.appear(None), None);
        assert!(!bar.moving(bar.now), "gone: nothing moves");
    }

    const VIEW: RectF = RectF { x: 300.0, y: 50.0, w: 700.0, h: 600.0 };

    #[test]
    fn the_bar_stands_over_the_first_selected_line_across_its_middle() {
        let lit = [RectF::new(400.0, 300.0, 200.0, 20.0), RectF::new(350.0, 320.0, 500.0, 20.0)];
        let r = place(&lit, VIEW).unwrap();
        let (w, h) = size();
        assert_eq!((r.w, r.h), (w, h));
        assert_eq!(r.y, 300.0 - GAP - h, "over the first line");
        assert_eq!(r.x + r.w / 2.0, 500.0, "across its middle");
    }

    #[test]
    fn with_no_room_over_it_the_bar_goes_under_and_stays_in_the_view() {
        let lit = [RectF::new(310.0, 60.0, 40.0, 20.0)];
        let r = place(&lit, VIEW).unwrap();
        assert_eq!(r.y, 80.0 + GAP, "under the line");
        assert_eq!(r.x, VIEW.x + 8.0, "not past the view's left edge");
        assert!(place(&[], VIEW).is_none(), "nothing in sight: no bar");
    }
}
