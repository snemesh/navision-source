// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pop-up menu over a part that scrolls (a Settings page): drawn with the
//! part, lifted out of it before it scrolls and clips, and put back over it
//! where it is seen whole — under its button, over it, or as much inside
//! the view as it goes — so a scrolled page neither cuts it nor runs on
//! under it.

use super::scrolled::{shift, Mark};
use super::*;

/// From the window's edges, a menu keeps this far.
const EDGE: f32 = 8.0;

/// A menu drawn from `from` on, laid out as `rect` for its button at
/// `anchor`, `gap` from it; a click anywhere else is `close`.
pub(super) struct Popup {
    pub(super) from: Mark,
    pub(super) anchor: RectF,
    pub(super) rect: RectF,
    pub(super) gap: f32,
    pub(super) close: Action,
}

/// What the menu drew, out of its part.
pub(super) struct Lifted {
    popup: Popup,
    prims: Vec<Prim>,
    hits: Vec<Hit>,
    names: Vec<(RectF, String)>,
}

impl Ctx<'_, '_> {
    /// Takes the menu drawn over the part out of it, if one was.
    pub(super) fn lift_popup(&mut self) -> Option<Lifted> {
        let popup = self.popup.take()?;
        let m = popup.from;
        Some(Lifted { prims: self.prims.split_off(m.prims), hits: self.hits.split_off(m.hits), names: self.names.split_off(m.names), popup })
    }

    /// Puts `lifted` back over its part, which moved by `dy` and is seen
    /// through `view`; a click off it closes it.
    pub(super) fn drop_popup(&mut self, lifted: Lifted, view: RectF, dy: f32) {
        let Lifted { popup: p, mut prims, mut hits, mut names } = lifted;
        let anchor = RectF::new(p.anchor.x, p.anchor.y + dy, p.anchor.w, p.anchor.h);
        let delta = place(anchor, p.rect.h, p.gap, view) - p.rect.y;
        prims.iter_mut().for_each(|q| shift(q, delta));
        hits.iter_mut().for_each(|h| h.rect.y += delta);
        names.iter_mut().for_each(|(r, _)| r.y += delta);
        let (w, h) = self.input.output;
        self.hits.push(Hit { rect: RectF::new(0.0, 0.0, w, h), action: p.close });
        self.prims.extend(prims);
        self.hits.extend(hits);
        self.names.extend(names);
    }
}

/// Where a menu `h` tall goes for its button at `anchor` in `view`: `gap`
/// under it when it fits, else over it, else centred on it; always kept
/// inside (at the top when it is taller than the view), even for a button
/// the page has since scrolled away.
fn place(anchor: RectF, h: f32, gap: f32, view: RectF) -> f32 {
    let (lo, hi) = (view.y + EDGE, view.y + view.h - EDGE);
    let below = anchor.y + anchor.h + gap;
    let above = anchor.y - gap - h;
    let y = if below + h <= hi {
        below
    } else if above >= lo {
        above
    } else {
        anchor.y + anchor.h / 2.0 - h / 2.0
    };
    y.clamp(lo, (hi - h).max(lo))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: RectF = RectF { x: 0.0, y: 100.0, w: 600.0, h: 600.0 };
    const BUTTON: f32 = 28.0;

    fn at(y: f32) -> RectF {
        RectF::new(300.0, y, 140.0, BUTTON)
    }

    #[test]
    fn under_its_button_when_it_fits_else_over_it() {
        assert_eq!(place(at(200.0), 300.0, 6.0, VIEW), 234.0, "under");
        assert_eq!(place(at(600.0), 300.0, 6.0, VIEW), 294.0, "over: no room under");
    }

    #[test]
    fn with_room_on_neither_side_it_stays_whole_in_the_view() {
        let y = place(at(380.0), 450.0, 6.0, VIEW);
        assert!(y >= VIEW.y + EDGE && y + 450.0 <= VIEW.y + VIEW.h - EDGE, "{y}");
        assert_eq!(place(at(380.0), 900.0, 6.0, VIEW), VIEW.y + EDGE, "taller than the view: from its top");
        let gone = place(at(900.0), 300.0, 6.0, VIEW);
        assert!(gone + 300.0 <= VIEW.y + VIEW.h - EDGE, "a button scrolled out of sight: {gone}");
    }
}
