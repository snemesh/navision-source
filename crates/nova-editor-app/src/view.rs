// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A document as its tab shows it: how far it is scrolled, its rows
//! (`wrap`) and the highlighter's runs, and where the drawing put things —
//! which the pointer and the keys that go by rows (↑ ↓, Page Up/Down)
//! use between frames. A text changed since the frame is laid out again
//! with the width and the letters' widths that frame had (`layout`).

use crate::doc::Doc;
use crate::wrap::{Laid, Size, Wrap};
use nova_anim::RectF;
use nova_edit::Layout;
use nova_syntax::Highlights;
use nova_text::Buffer;
use std::sync::Arc;

/// The revision and the caret a bracket's pair was found for, and the pair.
pub type Paired = (u64, usize, Option<(usize, usize)>);

/// Room above the first row and below the last.
pub const PAD: f32 = 8.0;

/// A tab: a document and how it is shown.
#[derive(Debug)]
pub struct Tab {
    pub doc: Doc,
    pub view: View,
}

impl Tab {
    pub fn new(doc: Doc) -> Self {
        // Keyed by its document: each tab of a window its own key.
        let scroller = nova_app::Scroller::default().keyed(format!("text-{}", doc.id));
        Self { doc, view: View { follow: true, scroller, ..View::default() } }
    }
}

#[derive(Debug, Default)]
pub struct View {
    pub wrap: Wrap,
    /// How far the text is scrolled down, logical px.
    pub scroll: f32,
    /// The wheel gliding, a flick coasting on.
    pub scroller: nova_app::Scroller,
    /// How far past an edge the text is drawn (a touchpad's pull): the
    /// rows are drawn, and found, at `scroll + over`.
    pub over: f32,
    /// The next frame scrolls the caret into sight (it moved by a key).
    pub follow: bool,
    /// The highlighter's runs and the revision they are of.
    pub runs: Option<(u64, Arc<Highlights>)>,
    /// What the highlighter was last asked for: the revision and the lines.
    pub asked: Option<(u64, std::ops::Range<usize>)>,
    /// The revision of the tree the highlighter keeps for a big text.
    pub tree: Option<u64>,
    /// Where the text was drawn: the scrolled area.
    pub area: RectF,
    /// The prims of the rows the last drawing put out, of its body's list:
    /// what the window's viewer moves when it scrolls the text itself.
    pub rows: Option<(u32, u32)>,
    /// The x of a row's text (before its hang).
    pub text_x: f32,
    /// The width rows are wrapped to.
    pub width: f32,
    pub line_h: f32,
    /// The caret as drawn, for the input method.
    pub caret: Option<RectF>,
    /// The bracket at the caret and its pair, for the revision and the
    /// caret they were found for: a walk of up to 200 000 letters is not
    /// made again each frame.
    pub pair: Option<Paired>,
    /// The size a whole layout was asked of the worker for, until it comes
    /// (`layout`), and the job not yet handed to it.
    pub laying: Option<Size>,
    pub job: Option<crate::layout::Job>,
}

impl View {
    /// The bracket at `caret` and its pair in `buf`.
    pub fn pair(&mut self, buf: &Buffer, caret: usize) -> Option<(usize, usize)> {
        let rev = buf.revision();
        match self.pair {
            Some((r, c, p)) if r == rev && c == caret => p,
            _ => {
                let p = nova_text::matching(buf.rope(), caret);
                self.pair = Some((rev, caret, p));
                p
            }
        }
    }
}

impl View {
    /// The lines (from 0) of the rows on screen.
    pub fn lines_shown(&self) -> std::ops::Range<usize> {
        let lh = self.line_h.max(1.0);
        let first = ((self.shown() - PAD) / lh).floor().max(0.0) as usize;
        let last = ((self.shown() + self.area.h) / lh).ceil().max(0.0) as usize;
        let rows = self.wrap.rows();
        if rows == 0 {
            return 0..1;
        }
        self.wrap.line_of_row(first.min(rows - 1))..self.wrap.line_of_row(last.min(rows - 1)) + 1
    }

    /// Where the text is drawn scrolled to: past an edge while pulled.
    pub fn shown(&self) -> f32 {
        self.scroll + self.over
    }

    /// The y of row `n` on screen.
    ///
    /// Counted in f64: a million rows down `n · line_h` is ~2·10⁷ px, where
    /// f32s stand 2 px apart, and the rows came out 20, 20, 22, 22 px apart
    /// (#612). Only the difference, a few hundred px, goes back to f32.
    pub fn row_y(&self, n: usize) -> f32 {
        let down = f64::from(PAD) + n as f64 * f64::from(self.line_h) - f64::from(self.shown());
        self.area.y + down as f32
    }

    /// The row at `y` on screen, within the rows there are (in f64, as [`Self::row_y`]).
    pub fn row_at(&self, y: f32) -> usize {
        let down = f64::from(y - self.area.y - PAD) + f64::from(self.shown());
        let n = (down / f64::from(self.line_h.max(1.0))).floor().max(0.0) as usize;
        n.min(self.wrap.rows().saturating_sub(1))
    }

    /// The place nearest to `pos` on screen.
    pub fn place_at(&self, laid: &Laid, pos: (f32, f32)) -> usize {
        let n = self.row_at(pos.1);
        laid.at(n, pos.0 - self.text_x)
    }

    /// How tall all rows are, with the room around them.
    pub fn content_h(&self) -> f32 {
        self.wrap.rows() as f32 * self.line_h + 2.0 * PAD
    }

    /// The farthest scroll: a text taller than the area may bring its
    /// last row up to the middle; a shorter one does not scroll.
    pub fn max_scroll(&self) -> f32 {
        let h = self.content_h();
        if h <= self.area.h { 0.0 } else { h - self.area.h * 0.5 }
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).clamp(0.0, self.max_scroll());
        self.follow = false;
    }

    /// Scroll as little as needed for row `n` to be in sight.
    pub fn show_row(&mut self, n: usize) {
        let y = PAD + n as f32 * self.line_h;
        let h = self.area.h;
        if y < self.scroll + self.line_h * 0.5 {
            self.scroll = (y - PAD).max(0.0);
        } else if y + self.line_h > self.scroll + h - PAD {
            self.scroll = y + self.line_h + PAD - h;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Rows that fit a page, less one kept for context.
    pub fn page_rows(&self) -> usize {
        ((self.area.h - 2.0 * PAD) / self.line_h.max(1.0)).floor().max(2.0) as usize - 1
    }

    /// The place a page up (`down` false) or down from `at` lands on,
    /// keeping its x.
    pub fn paged(&self, laid: &Laid, at: usize, down: bool) -> usize {
        let n = self.wrap.row_of(at);
        let x = laid.x(n, at);
        let last = self.wrap.rows().saturating_sub(1);
        let to = if down { (n + self.page_rows()).min(last) } else { n.saturating_sub(self.page_rows()) };
        if to == n {
            return if down { laid.lines().get(last).map_or(at, |r| r.end) } else { 0 };
        }
        laid.at(to, x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wrap::Glyphs;

    fn view(text: &str, g: &Glyphs) -> (View, Buffer) {
        let mut v = View { area: RectF::new(0.0, 40.0, 400.0, 116.0), text_x: 50.0, width: 300.0, line_h: 20.0, ..View::default() };
        let b = Buffer::new(text);
        v.ensure(&b, g);
        (v, b)
    }

    #[test]
    fn the_pointer_finds_rows_and_places() {
        let g = Glyphs::new(10.0);
        let text = "one\ntwo\nthree";
        let (v, b) = view(text, &g);
        let laid = v.wrap.laid(b.rope(), &g);
        assert_eq!(v.row_at(40.0 + 8.0 + 25.0), 1);
        assert_eq!(v.place_at(&laid, (50.0 + 21.0, 48.0 + 25.0)), 6, "the «o» of two");
        assert_eq!(v.place_at(&laid, (0.0, 1000.0)), 8, "below everything: the last row");
        assert_eq!(v.row_y(2), 40.0 + 8.0 + 40.0);
    }

    #[test]
    fn the_caret_is_kept_in_sight_and_pages_turn() {
        let g = Glyphs::new(10.0);
        let text: String = (0..40).map(|i| format!("line {i}\n")).collect();
        let (mut v, b) = view(&text, &g);
        v.show_row(20);
        assert!(v.row_y(20) >= v.area.y && v.row_y(20) + 20.0 <= v.area.y + v.area.h, "row 20 in sight: {}", v.scroll);
        let s = v.scroll;
        v.show_row(19);
        assert_eq!(v.scroll, s, "already in sight: no scroll");
        v.show_row(0);
        assert_eq!(v.scroll, 0.0);
        assert_eq!(v.page_rows(), 4);
        let laid = v.wrap.laid(b.rope(), &g);
        assert_eq!(v.paged(&laid, 2, true), 4 * 7 + 2, "four rows down, same column");
        assert_eq!(v.paged(&laid, 2, false), 0, "on the first page: the start");
        v.scroll_by(1e9);
        assert_eq!(v.scroll, v.max_scroll());
    }

    #[test]
    fn rows_a_million_down_stay_evenly_spaced() {
        // The end of a file of a million lines, as Ctrl+End shows it (#612).
        let mut v = View { area: RectF::new(0.0, 60.0, 800.0, 1000.0), line_h: 21.0, ..View::default() };
        v.scroll = 1_000_000.0 * 21.0 + 2.0 * PAD - 500.0;
        let ys: Vec<f32> = (999_990..1_000_000).map(|n| v.row_y(n)).collect();
        let steps: Vec<f32> = ys.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(steps.iter().all(|&d| d == 21.0), "one line height apart: {steps:?}");
        assert!(ys.iter().all(|&y| (v.area.y..v.area.y + v.area.h).contains(&y)), "on screen: {ys:?}");
    }
}

/// T47: while the window's viewer scrolls it (Remote Navision's Mac), each
/// tab's scroller has a key of its own, and the text lays out its rows
/// over `nova_app::reach(view)`, clipped to the view: the viewer moves its
/// prims by up to a window's height before the next frame and shows what
/// that frame will.
#[cfg(test)]
mod scroll_reach {
    use super::Tab;
    use crate::doc::Doc;
    use crate::launch::Open;
    use crate::window::tests::{settle, window};
    use crate::window::EditorWindow;
    use nova_app::prints::{assert_seen_alike, beyond, print, seen, Frames};
    use nova_app::{App, Prim, RectF};
    use nova_paint::hint::Hint;
    use std::path::PathBuf;

    const SIZE: (f32, f32) = (960.0, 680.0);

    /// A `Scroll` hint: key, range, view, laid, max.
    type Scroll = (String, (u32, u32), RectF, f32, f32);

    fn scrolls(hints: &[Hint]) -> Vec<Scroll> {
        hints
            .iter()
            .filter_map(|h| match h {
                Hint::Scroll { key, range, view, laid, max, .. } => Some((key.clone(), *range, *view, *laid, *max)),
                _ => None,
            })
            .collect()
    }

    /// A Rust file of 360 lines, many windows long.
    fn long_file() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-editor-reach-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut code = String::new();
        for i in 0..60 {
            code.push_str(&format!("/// Шаг {i}.\nfn step_{i}(map: &mut HashMap<u32, String>) -> usize {{\n"));
            code.push_str(&format!("    map.insert({i}, \"шаг {i}\".to_string());\n    map.len() * {i}\n}}\n\n"));
        }
        let path = dir.join("main.rs");
        std::fs::write(&path, code).unwrap();
        path
    }

    /// Frames, each followed by the workers' answers, until one changes
    /// nothing more and nothing moves.
    fn quiet(w: &mut EditorWindow, f: &mut Frames) {
        let mut last = f.frame(w, 16);
        for _ in 0..600 {
            settle(w);
            let prims = f.frame(w, 16);
            if !w.animating() && print(&prims) == print(&last) {
                return;
            }
            last = prims;
        }
        panic!("the window never comes to rest");
    }

    #[test]
    fn each_tab_has_a_scroller_of_its_own_key() {
        let (a, b) = (Tab::new(Doc::untitled(1, 1)), Tab::new(Doc::untitled(2, 2)));
        let keys = [a.view.scroller.key().map(str::to_owned), b.view.scroller.key().map(str::to_owned)];
        assert!(keys.iter().all(Option::is_some), "every tab's scroller is keyed: {keys:?}");
        assert_ne!(keys[0], keys[1], "two tabs of a window do not share a key");
    }

    /// The text moved by `d` within the reach is what the window lays out
    /// at its offset plus `d`, to 1/256 px; its clip is the view.
    #[test]
    fn a_shift_within_the_reach_is_the_layout_at_the_offset_moved_on() {
        let path = long_file();
        let mut w = window(vec![Open { path: path.clone(), line: None }], vec![]);
        let mut f = Frames::new(SIZE, None);
        quiet(&mut w, &mut f);
        // The wheel: the view no longer follows the caret.
        f.wheel(&mut w, (480.0, 340.0), 0.0, 60.0);
        quiet(&mut w, &mut f);
        let far = SIZE.1;
        let first = f.viewed(&mut w, 16, &[]);
        let text = scrolls(&first.hints).into_iter().max_by(|a, b| a.4.total_cmp(&b.4));
        assert!(text.is_some(), "the text says the viewer may scroll it (Hint::Scroll), it put: {:?}", first.hints.iter().map(Hint::kind).collect::<Vec<_>>());
        let (key, _, _, _, max) = text.unwrap_or_default();
        let at = 2.0 * far;
        assert!(max >= at + far, "360 lines scroll farther than two windows and the reach: max {max}");

        let laid = |f: &mut Frames, w: &mut EditorWindow, to: f32| {
            let drawn = f.viewed(w, 0, &[(key.as_str(), to)]);
            let hint = scrolls(&drawn.hints).into_iter().find(|s| s.0 == key);
            assert!(hint.is_some(), "the text's hint keyed «{key}» at {to}");
            let hint = hint.unwrap_or_default();
            assert!(drawn.taken.contains(&key) && drawn.moved.is_empty(), "the text took the viewer's offset {to}");
            assert!((hint.3 - to).abs() < 1.0, "laid out where the viewer put it, {to}: {}", hint.3);
            (drawn.prims, hint)
        };
        let (prims, (_, range, view, from, _)) = laid(&mut f, &mut w, at);
        assert!(view.h <= SIZE.1, "the view is what is seen, not the reach: {view:?}");
        assert!(prims.contains(&Prim::Clip(Some(view))), "the rows are clipped to the view {view:?}, not to the reach");
        assert!(beyond(&prims, range, view) > 0, "rows past the view are laid out: the reach");
        for dy in [0.37 * far, 0.99 * far, -0.71 * far] {
            let (moved, (_, moved_range, moved_view, to, _)) = laid(&mut f, &mut w, at + dy);
            // What the viewer moves the prims by: from one laid offset to the other.
            let dy = to - from;
            assert_eq!(moved_view, view, "the view stays");
            let shifted = seen(&prims, range, view, -dy);
            let wanted = seen(&moved, moved_range, view, 0.0);
            assert!(!wanted.is_empty(), "rows show at {}", at + dy);
            assert_seen_alike(&shifted, &wanted, &format!("the text at {at} moved by {dy}"));
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap_or(&path));
    }
}
