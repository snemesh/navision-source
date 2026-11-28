// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Parts of NovaOS's own apps that scroll: Settings' page and sidebar,
//! «Программы»' grid. A part is laid out whole, as if the window were tall
//! enough; then what was drawn for it moves up by its offset — clamped so
//! its end meets the view's — and is clipped to its view ([`Prim::Clip`]),
//! and its places to press are cut to the view too, so a row scrolled under
//! the title band takes no click. The app keeps the offset and moves it
//! with `nova_app::Scroller` (macOS's wheel, flick and rubber band): it
//! asks for an offset ([`ScrollAsk`]) and learns where the layout stopped
//! it ([`Scrolled`]), as the scroller wants.
//!
//! Nothing here knows a page: how tall a part is comes from what it drew.
//!
//! While hints are recorded ([`nova_paint::hint`]: the window goes as a
//! scene to a viewer that may scroll it itself), each part also says where
//! its content lies in the list ([`Hint::Scroll`], keyed `page` or
//! `sidebar`); the prims stay as they are.

use super::*;
use nova_paint::hint::{self, Axis, Hint};

/// Which part of a window scrolls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollPart {
    /// Settings' section page, «Программы»' grid.
    Page,
    /// Settings' sidebar of sections (or the search's results).
    Sidebar,
}

/// What the app asks of a part: its offset from the top, and how far past
/// an edge it is drawn (`nova_app::Scroller::over`, the rubber band).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScrollAsk {
    pub offset: f32,
    pub over: f32,
}

/// The asks of a window's parts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Scrolls {
    pub page: ScrollAsk,
    pub sidebar: ScrollAsk,
}

/// A part as the layout left it: where it is seen, the offset it stopped at
/// and the most it can take (0: it fits).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scrolled {
    pub part: ScrollPart,
    pub view: RectF,
    pub offset: f32,
    pub max: f32,
    /// What of it should be in sight, if anything: in the part's own
    /// lengths (a `y` of the part as it is at offset 0, less its view's
    /// top). An app scrolls it into sight when it changes.
    pub keep: Option<RectF>,
}

/// Where a part's drawing starts in the context.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mark {
    pub(super) prims: usize,
    pub(super) hits: usize,
    pub(super) names: usize,
    pub(super) fields: usize,
    pub(super) checks: usize,
}

/// The lowest edge `p` draws at; none for what has no place of its own.
/// Shadows reach past their shape and are not what the part holds.
fn bottom(p: &Prim) -> Option<f32> {
    match p {
        Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } | Prim::Icon { rect, .. } | Prim::Orb { rect, .. } | Prim::Bitmap { rect, .. } | Prim::Wallpaper { rect, .. } => Some(rect.y + rect.h),
        // A line of text is 1.3 of its size tall (`nova_paint`'s line box).
        Prim::Text { pos, style, .. } => Some(pos.1 + style.size * 1.3),
        Prim::Shadow { .. } | Prim::Content { .. } | Prim::Layers(_) | Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(_) => None,
    }
}

/// `p` drawn `dy` lower.
pub fn shift(p: &mut Prim, dy: f32) {
    match p {
        Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } | Prim::Icon { rect, .. } | Prim::Orb { rect, .. } | Prim::Bitmap { rect, .. } | Prim::Wallpaper { rect, .. } => rect.y += dy,
        Prim::Shadow { frame, .. } => frame.y += dy,
        Prim::Text { pos, .. } => pos.1 += dy,
        Prim::Content { .. } | Prim::Layers(_) | Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(_) => {}
    }
}

/// What of `rect` lies inside `view`; none when nothing does.
fn within(rect: RectF, view: RectF) -> Option<RectF> {
    let (x0, y0) = (rect.x.max(view.x), rect.y.max(view.y));
    let (x1, y1) = ((rect.x + rect.w).min(view.x + view.w), (rect.y + rect.h).min(view.y + view.h));
    if (x0, y0, x1, y1) == (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h) {
        return Some(rect);
    }
    (x1 > x0 && y1 > y0).then(|| RectF::new(x0, y0, x1 - x0, y1 - y0))
}

impl ScrollPart {
    /// What the app's scroller of the part is keyed by (`nova_app::Scroller::keyed`).
    pub fn key(self) -> &'static str {
        match self {
            ScrollPart::Page => "page",
            ScrollPart::Sidebar => "sidebar",
        }
    }
}

impl Ctx<'_, '_> {
    /// Where the next part's drawing starts.
    pub(super) fn mark(&self) -> Mark {
        Mark { prims: self.prims.len(), hits: self.hits.len(), names: self.names.len(), fields: self.fields.len(), checks: self.checks.len() }
    }

    /// What was drawn since `mark` is `part`, seen through `view`, with
    /// `pad` left under its end: moved up by `ask` and, when it does not
    /// fit, clipped to `view`. Returns where it stopped; the drawing moved
    /// by `-(offset + ask.over)`, which what is drawn over it later (a menu
    /// at a cell) follows.
    pub(super) fn scrolled(&mut self, mark: Mark, part: ScrollPart, view: RectF, pad: f32, ask: ScrollAsk) -> Scrolled {
        let end = self.prims[mark.prims..].iter().filter_map(bottom).chain(self.hits[mark.hits..].iter().map(|h| h.rect.y + h.rect.h)).fold(view.y, f32::max);
        let max = (end + pad - (view.y + view.h)).max(0.0);
        let offset = ask.offset.clamp(0.0, max);
        let dy = -(offset + ask.over);
        if max == 0.0 && dy == 0.0 {
            // It fits and is still: drawn and pressed as it was laid out.
            self.hint_scroll(part, (mark.prims, self.prims.len()), view, offset, max);
            return Scrolled { part, view, offset, max, keep: None };
        }
        self.prims[mark.prims..].iter_mut().for_each(|p| shift(p, dy));
        self.fields[mark.fields..].iter_mut().for_each(|f| {
            f.rect.y += dy;
            f.origin.1 += dy;
        });
        // Places to press are cut to the view: a row scrolled under the
        // title band or past the window's bottom takes no press.
        let hits = self.hits.split_off(mark.hits);
        self.hits.extend(hits.into_iter().filter_map(|mut h| {
            h.rect.y += dy;
            h.rect = within(h.rect, view)?;
            Some(h)
        }));
        // A switch's state is keyed by its place to press (`access::checked`):
        // it moves and is cut as that place is, or it is lost to a reader.
        let checks = self.checks.split_off(mark.checks);
        self.checks.extend(checks.into_iter().filter_map(|(mut rect, on)| {
            rect.y += dy;
            Some((within(rect, view)?, on))
        }));
        // So is a place's name (`access::describe` finds it by the place's rect).
        let names = self.names.split_off(mark.names);
        self.names.extend(names.into_iter().filter_map(|(mut rect, name)| {
            rect.y += dy;
            Some((within(rect, view)?, name))
        }));
        self.prims.insert(mark.prims, Prim::Clip(Some(view)));
        self.prims.push(Prim::Clip(None));
        // Between its clip and the clip's end.
        self.hint_scroll(part, (mark.prims + 1, self.prims.len() - 1), view, offset, max);
        Scrolled { part, view, offset, max, keep: None }
    }

    /// While hints are recorded, says the viewer may scroll `part`: its
    /// content is `range` of the prims, laid out at `offset`. Its serial is
    /// the app's scroller's, which `nova-app` puts in.
    fn hint_scroll(&self, part: ScrollPart, range: (usize, usize), view: RectF, offset: f32, max: f32) {
        if hint::recording() {
            let range = (range.0 as u32, range.1 as u32);
            hint::put(Hint::Scroll { key: part.key().into(), axis: Axis::Vertical, range, view, laid: offset, max, serial: 0, stiff: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    const VIEW: RectF = RectF { x: 0.0, y: 100.0, w: 400.0, h: 200.0 };

    #[test]
    fn a_switch_scrolled_up_still_says_whether_it_is_on() {
        // A reader (the screen reader, an agent) finds a switch's state by
        // its place to press: scrolling moved the place and not the state.
        let t = theme();
        let inp = input(&t, &[]);
        let (mut c, mark) = rows(&inp, 0);
        for i in 0..10 {
            let r = RectF::new(0.0, 100.0 + i as f32 * 50.0, 400.0, 40.0);
            c.hits.push(Hit { rect: r, action: Action::Noop });
            c.checks.push((r, i % 2 == 0));
        }
        c.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ScrollAsk { offset: 80.0, over: 0.0 });
        assert!(!c.hits.is_empty());
        for h in &c.hits {
            assert!(c.checks.iter().any(|(r, _)| *r == h.rect), "the switch at {:?} lost its state", h.rect);
        }
        assert_eq!(c.checks.len(), c.hits.len(), "a switch scrolled out of view leaves no state behind");
    }

    /// A context with a plate under the part, then `rows` rows 50 px apart from y 100.
    fn rows<'a, 'b>(inp: &'a ShellInput<'b>, rows: usize) -> (Ctx<'a, 'b>, Mark) {
        let mut c = Ctx::new(inp);
        let fill = PlateStyle::fill(0.0, Color::hex(0), Color::hex(0));
        c.plate("under", RectF::new(0.0, 0.0, 400.0, 400.0), fill);
        let mark = c.mark();
        for i in 0..rows {
            let r = RectF::new(0.0, 100.0 + i as f32 * 50.0, 400.0, 40.0);
            c.plate(format!("row-{i}"), r, fill);
            c.hits.push(Hit { rect: r, action: Action::Noop });
        }
        (c, mark)
    }

    fn y_of(c: &Ctx, id: &str) -> f32 {
        c.prims.iter().find_map(|p| matches!(p, Prim::Plate { id: i, .. } if i == id).then(|| if let Prim::Plate { rect, .. } = p { rect.y } else { 0.0 })).unwrap()
    }

    #[test]
    fn a_part_that_fits_is_drawn_as_it_is() {
        let t = theme();
        let inp = input(&t, &[]);
        let (mut c, mark) = rows(&inp, 3);
        let before = c.prims.clone();
        let s = c.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ScrollAsk { offset: 80.0, over: 0.0 });
        assert_eq!((s.offset, s.max), (0.0, 0.0), "nothing to scroll");
        assert_eq!(c.prims, before, "no clip, nothing moved");
        assert_eq!(c.hits.len(), 3);
    }

    #[test]
    fn a_taller_part_scrolls_to_its_end_and_no_further_and_is_clipped() {
        let t = theme();
        let inp = input(&t, &[]);
        let (mut c, mark) = rows(&inp, 10);
        // Ten rows end at 590; with 10 under them the view (to 300) goes 300 down at most.
        let s = c.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ScrollAsk { offset: 1000.0, over: 0.0 });
        assert_eq!((s.offset, s.max), (300.0, 300.0));
        assert_eq!(c.prims[1], Prim::Clip(Some(VIEW)), "clipped after what lies under it");
        assert_eq!(c.prims.last(), Some(&Prim::Clip(None)));
        assert_eq!(y_of(&c, "under"), 0.0, "what lies under it stays");
        assert_eq!(y_of(&c, "row-0"), -200.0, "the first row went up by the offset");
        assert!(c.hits.iter().all(|h| h.rect.y >= VIEW.y && h.rect.y + h.rect.h <= VIEW.y + VIEW.h), "only what is seen takes a press");
        assert_eq!(c.hits.len(), 4, "rows 6 to 9: {:?}", c.hits);
    }

    #[test]
    fn the_rubber_band_draws_past_the_edge() {
        let t = theme();
        let inp = input(&t, &[]);
        let (mut c, mark) = rows(&inp, 10);
        let s = c.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ScrollAsk { offset: 0.0, over: -20.0 });
        assert_eq!(s.offset, 0.0);
        assert_eq!(y_of(&c, "row-0"), 120.0, "pulled down past the start");
    }

    // T38: while hints are recorded (the window goes as a scene to Remote
    // Navision's client), a scrolled part says the client may scroll it.

    use nova_paint::hint::{self, Axis, Hint};

    fn ask(offset: f32) -> ScrollAsk {
        ScrollAsk { offset, over: 0.0 }
    }

    /// `Scroll{key, axis, range, view, laid, max, serial, stiff}` of a part
    /// as `scrolled()` puts it: keyed by the part, no serial (the app's
    /// scroller says it), never stiff.
    fn scroll(key: &str, range: (u32, u32), view: RectF, laid: f32, max: f32) -> Hint {
        Hint::Scroll { key: key.into(), axis: Axis::Vertical, range, view, laid, max, serial: 0, stiff: false }
    }

    /// Recorded, `scrolled()` puts one `Scroll` per part: keyed by the
    /// part (`page`, `sidebar`), its range the positions of what it moved
    /// in the whole list — past what lay before it, not the clips —, its
    /// view, the offset it stopped at, its most. Moving that range by `d`
    /// is the part laid out at the offset + `d`. The prims, places to
    /// press and what it returns are the same as without the recording.
    #[test]
    fn records_scroll_hint() {
        let t = theme();
        let inp = input(&t, &[]);
        let (mut local, mark) = rows(&inp, 10);
        let local_scrolled = local.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ask(100.0));
        let ((c, s), hints) = hint::record(|| {
            let (mut c, mark) = rows(&inp, 10);
            let s = c.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ask(100.0));
            (c, s)
        });
        assert_eq!(s, local_scrolled, "the part stops where it does locally");
        assert_eq!(c.prims, local.prims, "the prims do not change while recording");
        assert_eq!(c.hits.len(), local.hits.len());
        // The plate under it at 0, the clip at 1, ten rows, the clip's end.
        assert_eq!(hints, [scroll("page", (2, 12), VIEW, 100.0, 300.0)], "one Scroll for the part");

        // The range moved 50 up is the part laid out 50 further.
        let (mut further, mark) = rows(&inp, 10);
        further.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ask(150.0));
        let mut moved = c.prims.clone();
        moved[2..12].iter_mut().for_each(|p| shift(p, -50.0));
        assert_eq!(moved, further.prims, "shifting the range is laying out at the offset + d");

        // Asked past its end: the offset it stopped at.
        let (_, hints) = hint::record(|| {
            let (mut c, mark) = rows(&inp, 10);
            c.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ask(1000.0));
        });
        assert_eq!(hints, [scroll("page", (2, 12), VIEW, 300.0, 300.0)], "laid where it stopped");
    }

    /// A part drawn after another: its positions in the whole list, past
    /// what the first one left; the sidebar has its own key. A part that
    /// fits says so too (the client may pull it past an edge as NovaOS
    /// does), with its prims unclipped and unmoved.
    #[test]
    fn a_second_part_and_one_that_fits_record_their_own() {
        let t = theme();
        let inp = input(&t, &[]);
        let side = RectF { x: 400.0, y: 100.0, w: 200.0, h: 200.0 };
        let fill = PlateStyle::fill(0.0, Color::hex(0), Color::hex(0));
        let (_, hints) = hint::record(|| {
            let (mut c, mark) = rows(&inp, 10);
            c.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ask(100.0));
            assert_eq!(c.prims.len(), 13, "the page's list: under it, its clips, its rows");
            let mark = c.mark();
            for i in 0..8 {
                c.plate(format!("side-{i}"), RectF::new(400.0, 100.0 + i as f32 * 50.0, 200.0, 40.0), fill);
            }
            c.scrolled(mark, ScrollPart::Sidebar, side, 10.0, ask(60.0));
        });
        let page = scroll("page", (2, 12), VIEW, 100.0, 300.0);
        assert_eq!(hints, [page, scroll("sidebar", (14, 22), side, 60.0, 200.0)], "the sidebar after the page's 13 prims and its clip");

        let (mut local, mark) = rows(&inp, 3);
        local.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ask(80.0));
        let (prims, hints) = hint::record(|| {
            let (mut c, mark) = rows(&inp, 3);
            c.scrolled(mark, ScrollPart::Page, VIEW, 10.0, ask(80.0));
            c.prims
        });
        assert_eq!(prims, local.prims, "a part that fits is drawn as it is, recorded or not");
        assert_eq!(hints, [scroll("page", (1, 4), VIEW, 0.0, 0.0)], "its three rows after the plate under them, nothing to scroll");
    }

    /// A row half scrolled under the view's edge keeps its name: the name is cut as its place to press is, so a
    /// reader finds it by that place (#2673).
    #[test]
    fn a_row_half_scrolled_out_keeps_its_name() {
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = Ctx::new(&inp);
        let mark = c.mark();
        let fill = PlateStyle::fill(0.0, Color::hex(0), Color::hex(0));
        for i in 0..10 {
            let r = RectF::new(0.0, 100.0 + i as f32 * 50.0, 400.0, 40.0);
            c.plate(format!("row-{i}"), r, fill);
            c.hits.push(Hit { rect: r, action: Action::Noop });
            c.names.push((r, format!("Строка {i}")));
        }
        c.scrolled(mark, ScrollPart::Page, RectF::new(0.0, 100.0, 400.0, 200.0), 10.0, ScrollAsk { offset: 80.0, over: 0.0 });
        assert!(c.hits.len() >= 4 && c.hits[0].rect.h < 40.0, "the first place in sight is cut by the view: {:?}", c.hits[0].rect);
        for h in &c.hits {
            assert!(c.names.iter().any(|(r, _)| *r == h.rect), "the place at {:?} lost its name", h.rect);
        }
        assert_eq!(c.names.len(), c.hits.len(), "a row out of sight has no name left over");
    }
}
