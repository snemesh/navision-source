// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pop-up button of Settings and its menu, as macOS has them: the choice
//! in a capsule with a chevron, as wide as its longest choice so it does not
//! jump when the choice changes; open, a frosted list of the choices under
//! it (over it when there is no room below), the chosen one ticked. A click
//! outside the list closes it.

use super::*;
use crate::chrome::hover::is_hit;

/// Geometry of the button and the list.
pub(super) mod pk {
    pub const H: f32 = 28.0;
    /// Text inset at the left, the chevron's room at the right.
    pub const PAD: f32 = 12.0;
    pub const CHEVRON: f32 = 12.0;
    pub const CHEVRON_GAP: f32 = 8.0;
    pub const LIST_PAD: f32 = 5.0;
    pub const ROW: f32 = 30.0;
    pub const ROW_GAP: f32 = 2.0;
    pub const ROW_R: f32 = 9.0;
    pub const TICK: f32 = 14.0;
    pub const TICK_GAP: f32 = 8.0;
    pub const RADIUS: f32 = 14.0;
    /// Between the button and the list.
    pub const DROP: f32 = 6.0;
    /// The widest a button or a column of its list gets: a longer choice
    /// (a sound file's name) is cut short with «…».
    pub const MAX_W: f32 = 260.0;
    /// The narrowest a column gets when many must fit side by side.
    pub const MIN_COL: f32 = 120.0;
    /// From the view's edges, a list keeps this far.
    pub const EDGE: f32 = 8.0;
}

/// The label's style: 13/500.
fn label_style(c: &Ctx) -> TextStyle {
    c.ts(13.0, 500, c.text_color())
}

/// The width of a button over `labels`: its longest one with the chevron,
/// or its list's when wider — so the list opens as wide as the button,
/// edge on edge, and buttons over different labels are alike.
pub(super) fn width(c: &Ctx, labels: &[String], m: &mut dyn Measure) -> f32 {
    let st = label_style(c);
    let text = labels.iter().map(|l| m.text_width(l, &st)).fold(0.0, f32::max);
    let button = pk::PAD + text + pk::CHEVRON_GAP + pk::CHEVRON + pk::PAD - 2.0;
    button.max(list_width(c, labels, m)).min(pk::MAX_W).ceil()
}

/// The style of a row of the list: 13/400.
fn row_style(c: &Ctx) -> TextStyle {
    c.ts(13.0, 400, c.text_color())
}

/// How wide the list of `labels` needs to be: tick, gap, the longest one.
fn list_width(c: &Ctx, labels: &[String], m: &mut dyn Measure) -> f32 {
    let st = row_style(c);
    let text = labels.iter().map(|l| m.text_width(l, &st)).fold(0.0, f32::max);
    (2.0 * pk::LIST_PAD + 10.0 + pk::TICK + pk::TICK_GAP + text + 16.0).ceil()
}

/// The button at `r` showing `label`; `open` while its list is shown.
pub(super) fn button(c: &mut Ctx, id: &str, r: RectF, label: &str, open: bool, action: Action, m: &mut dyn Measure) {
    let hover = c.input.hover.is_some_and(|h| is_hit(h, r, &action));
    let fill = if open {
        c.accent()[1].with_alpha(if c.dark() { 0.34 } else { 0.16 })
    } else if hover {
        c.pal().line
    } else {
        c.pal().track
    };
    c.plate(id.to_string(), r, PlateStyle::fill(r.h / 2.0, fill, fill));
    let st = label_style(c);
    let room = r.w - pk::PAD - pk::CHEVRON_GAP - pk::CHEVRON - pk::PAD + 2.0;
    c.text((r.x + pk::PAD, r.y + (r.h - 13.0 * 1.3) / 2.0), m.ellipsize(label, room, &st), st);
    let ch = RectF::new(r.x + r.w - pk::PAD + 2.0 - pk::CHEVRON, r.y + (r.h - pk::CHEVRON) / 2.0, pk::CHEVRON, pk::CHEVRON);
    let tint = c.text2();
    c.icon(ch, if open { Icon::ChevronUp } else { Icon::ChevronDown }, tint);
    c.hits.push(Hit { rect: r, action });
}

/// Where the list of `n` choices goes for a button at `anchor`, `w` wide:
/// under it, else over it, kept on the output.
pub(super) fn list_rect(anchor: RectF, n: usize, w: f32, output: (f32, f32)) -> RectF {
    let h = 2.0 * pk::LIST_PAD + n as f32 * pk::ROW + n.saturating_sub(1) as f32 * pk::ROW_GAP;
    let below = anchor.y + anchor.h + pk::DROP;
    let y = if below + h <= output.1 - 8.0 { below } else { (anchor.y - pk::DROP - h).max(8.0) };
    let x = (anchor.x + anchor.w - w).clamp(8.0, (output.0 - w - 8.0).max(8.0));
    RectF::new(x, y, w, h)
}

/// How many rows of a list go in a column `room` tall: at least one.
fn rows_in(room: f32) -> usize {
    (((room - 2.0 * pk::LIST_PAD + pk::ROW_GAP) / (pk::ROW + pk::ROW_GAP)).floor() as usize).max(1)
}

/// How tall a list for the button at `anchor` may be: the room under the
/// button or over it, whichever is more, where the page has scrolled it
/// to (`chrome::popup` puts it there), and no taller than the view; on
/// the whole output when it is not on a page.
fn room(c: &Ctx, anchor: RectF) -> f32 {
    let view = seen(c);
    let Some((_, scrolled)) = c.seen else { return view.h - 2.0 * pk::EDGE };
    let y = anchor.y - scrolled;
    let below = view.y + view.h - pk::EDGE - (y + anchor.h + pk::DROP);
    let above = y - pk::DROP - (view.y + pk::EDGE);
    // A button scrolled out of sight: the list is kept in the view.
    below.max(above).min(view.h - 2.0 * pk::EDGE)
}

/// Where a list is seen: the part that scrolls, else the whole output.
fn seen(c: &Ctx) -> RectF {
    c.seen.map_or(RectF::new(0.0, 0.0, c.input.output.0, c.input.output.1), |(view, _)| view)
}

/// How a list of `n` goes into columns: rows in each, how many, and how
/// wide each is (`col`, or narrower so they fit side by side in the view).
/// Beside its button when it can; when that takes more columns than the
/// view is wide, as tall as the view (over its button, then), so every
/// choice is still seen and can be pressed.
fn columns(c: &Ctx, anchor: RectF, n: usize, col: f32) -> (usize, usize, f32) {
    let view = seen(c);
    let wide = view.w - 2.0 * pk::EDGE - 2.0 * pk::LIST_PAD;
    let lay = |room: f32| {
        let per = rows_in(room).min(n.max(1));
        (per, n.div_ceil(per).max(1))
    };
    let (mut per, mut cols) = lay(room(c, anchor));
    if cols as f32 * col > wide {
        (per, cols) = lay(view.h - 2.0 * pk::EDGE);
    }
    let col = col.min((wide / cols as f32).max(pk::MIN_COL));
    (per, cols, col)
}

/// The list of `labels` for the button at `anchor`, `chosen` ticked
/// (`items`: both): a click on a row is `pick(i)`, anywhere else `close`.
/// A list longer than there is room for under its button or over it goes
/// on in a second column beside the first, and a third: every choice is
/// seen at once, nothing to scroll in a menu, and the button stays in sight.
pub(super) fn list(c: &mut Ctx, id: &str, anchor: RectF, items: (&[String], usize), pick: &dyn Fn(usize) -> Action, close: Action, m: &mut dyn Measure) {
    let (labels, chosen) = items;
    let (ow, oh) = c.input.output;
    // Laid out with the page, put where it is seen once the page has
    // scrolled (`chrome::popup`), with a click off it closing it.
    let from = c.mark();
    let st = row_style(c);
    let col_w = (list_width(c, labels, m) - 2.0 * pk::LIST_PAD).min(pk::MAX_W);
    let (per, cols, col_w) = columns(c, anchor, labels.len(), col_w);
    let w = (cols as f32 * col_w + 2.0 * pk::LIST_PAD).max(anchor.w);
    let col_w = (w - 2.0 * pk::LIST_PAD) / cols as f32;
    let mut r = list_rect(anchor, per, w, (ow, oh));
    // Inside the view it is seen in, not only the output.
    let view = seen(c);
    r.x = r.x.clamp(view.x + pk::EDGE, (view.x + view.w - w - pk::EDGE).max(view.x + pk::EDGE));
    c.popup = Some(Popup { from, anchor, rect: r, gap: pk::DROP, close });
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode).clone();
    c.frost_under(&format!("{id}-frost"), r, pk::RADIUS);
    c.shadows(&format!("{id}-shadow"), r, pk::RADIUS, &window_drops(&p, true));
    let fill = c.frosted(if c.input.solid { p.solid_window } else { p.window });
    c.plate(id.to_string(), r, PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(pk::RADIUS, fill, fill) });
    c.hits.push(Hit { rect: r, action: Action::Noop });
    for (i, label) in labels.iter().enumerate() {
        let (col, at) = (i / per, i % per);
        let rx = r.x + pk::LIST_PAD + col as f32 * col_w;
        let rr = RectF::new(rx, r.y + pk::LIST_PAD + at as f32 * (pk::ROW + pk::ROW_GAP), col_w, pk::ROW);
        let action = pick(i);
        if c.input.hover.is_some_and(|h| is_hit(h, rr, &action)) {
            let hl = c.accent()[1].with_alpha(if c.dark() { 0.34 } else { 0.16 });
            c.plate(format!("{id}-hover"), rr, PlateStyle::fill(pk::ROW_R, hl, hl));
        }
        let tx = rr.x + 10.0;
        if i == chosen {
            let tick = c.tick();
            c.icon(RectF::new(tx, rr.y + (pk::ROW - pk::TICK) / 2.0, pk::TICK, pk::TICK), Icon::Check, tick);
        }
        let lx = tx + pk::TICK + pk::TICK_GAP;
        c.text((lx, rr.y + (pk::ROW - 13.0 * 1.3) / 2.0), m.ellipsize(label, rr.x + rr.w - 8.0 - lx, &st), st);
        c.hits.push(Hit { rect: rr, action });
        // Named by its own label, whole: the words in its place include the
        // page's under the menu, which a screen reader would say too (#651).
        c.names.push((rr, label.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_drops_below_and_turns_up_at_the_bottom() {
        let anchor = RectF::new(500.0, 300.0, 140.0, pk::H);
        let below = list_rect(anchor, 4, 180.0, (1200.0, 800.0));
        assert_eq!((below.y, below.x + below.w), (anchor.y + anchor.h + pk::DROP, anchor.x + anchor.w), "under it, right edges lined up");
        let low = RectF::new(500.0, 760.0, 140.0, pk::H);
        let above = list_rect(low, 4, 180.0, (1200.0, 800.0));
        assert!(above.y + above.h <= low.y, "over it when there is no room below");
        let edge = list_rect(RectF::new(0.0, 100.0, 40.0, pk::H), 2, 180.0, (1200.0, 800.0));
        assert_eq!(edge.x, 8.0, "kept on the output");
    }
}
