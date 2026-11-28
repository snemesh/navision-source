// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The panes', the sidebar's and «Свойства»' scrolling: the wheel or the
//! touchpad over a pane (or the sidebar, or «Свойства») moves its
//! [`Scroller`], which moves its offset on
//! in each frame before the layout clamps it, and learns its edges from the
//! clamping after.

use super::FilesWindow;
use nova_app::{Look, ScrollSource, Scroller};
use nova_paint::hint::Axis;
use crate::ui::{FileAction, Part, Scrolled};

/// The scroller of the sidebar, after the two panes'.
pub(super) const SIDEBAR: usize = 2;
/// The scroller of «Свойства», after the sidebar's.
pub(super) const PROPS: usize = 3;

/// The scrollers, each under the key the window's viewer names it by.
pub(super) fn keyed() -> [Scroller; 4] {
    ["pane-0", "pane-1", "sidebar", "props"].map(|key| Scroller::default().keyed(key))
}

impl FilesWindow {
    /// The wheel or the touchpad moved `dy` over `pos`: the pane there scrolls.
    pub(super) fn scroll(&mut self, pos: (f32, f32), dy: f32, source: ScrollSource, time: u32, stop: bool) {
        let over = |what: FileAction| self.hits.iter().any(|h| h.action == what && super::under(std::slice::from_ref(h), pos).is_some());
        let (side, props) = (over(FileAction::Sidebar), over(FileAction::PropsBody));
        let which = match self.hit(pos) {
            _ if props => PROPS,
            _ if side => SIDEBAR,
            Some(FileAction::Item { pane, .. } | FileAction::Blank { pane, .. } | FileAction::Background { pane } | FileAction::Up { pane }) => pane,
            _ => 0,
        };
        self.scrollers[which].scroll(dy, source, time, stop);
    }

    /// Before the layout: each offset moved on to where it is now.
    pub(super) fn scroll_frame(&mut self, look: &Look<'_>) {
        for (pane, s) in self.scrollers.iter_mut().enumerate() {
            if pane == PROPS {
                self.app.props_scroll = s.frame(look, self.app.props_scroll);
            } else if pane == SIDEBAR {
                self.app.side_scroll = s.frame(look, self.app.side_scroll);
                self.app.side_over = s.over();
            } else {
                self.app.scroll[pane] = s.frame(look, self.app.scroll[pane]);
                self.app.over[pane] = s.over();
            }
        }
    }

    /// After the layout: the offsets as it clamped them.
    pub(super) fn scroll_laid(&mut self) {
        for (pane, s) in self.scrollers.iter_mut().enumerate() {
            s.laid(match pane {
                PROPS => self.app.props_scroll,
                SIDEBAR => self.app.side_scroll,
                _ => self.app.scroll[pane],
            });
        }
    }

    /// While hints are recorded: the window's viewer may scroll the panes
    /// whose items the body drew, and its other scrolled parts (`scrolled`),
    /// its prims from `base` on in the frame's.
    pub(super) fn scroll_hint(&self, base: u32, scrolled: &[Scrolled]) {
        for p in self.places.iter().filter(|p| p.prims.0 < p.prims.1) {
            self.scrollers[p.pane].hint(Axis::Vertical, (base + p.prims.0, base + p.prims.1), p.view, p.max);
        }
        for s in scrolled.iter().filter(|s| s.prims.0 < s.prims.1) {
            let which = match s.part {
                Part::Column => 0,
                Part::Sidebar => SIDEBAR,
                Part::Props => PROPS,
            };
            self.scrollers[which].hint(Axis::Vertical, (base + s.prims.0, base + s.prims.1), s.view, s.max);
        }
    }

    /// A pane scrolls on by itself.
    pub(super) fn scrolling(&self) -> bool {
        self.scrollers.iter().any(Scroller::moving)
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::tests::{many, Mono};
    use crate::window::FilesWindow;
    use nova_app::{App, Cx, Event, Look, Mode, Prim, ScrollSource, Theme};
    use crate::ui::FileAction;
    use nova_files::View;
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    fn draw(w: &mut FilesWindow, theme: &Theme, now: Instant) -> Vec<Prim> {
        let look = Look { size: (1018.0, 604.0), theme, mode: Mode::Light, focused: true, scale: 1.0, now, motion: true, strip: None };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        out
    }

    #[test]
    fn the_wheel_over_the_sidebar_scrolls_it_and_not_the_list() {
        let d = many("side-wheel", 300);
        let mut w = FilesWindow::new(&d, Arc::new(|| {}));
        w.app.wait_idle();
        w.app.set_view(View::List);
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let mut now = Instant::now();
        let short = |w: &mut FilesWindow, now: Instant| {
            let look = Look { size: (900.0, 300.0), theme: &theme, mode: Mode::Light, focused: true, scale: 1.0, now, motion: false, strip: None };
            w.draw(&look, &mut Mono, &mut Vec::new());
        };
        short(&mut w, now);
        let side = w.hits.iter().find(|h| h.action == FileAction::Sidebar).map(|h| (h.rect.x + 20.0, h.rect.y + h.rect.h - 10.0)).unwrap();
        w.event(&mut Cx::default(), Event::Scroll { pos: side, dx: 0.0, dy: 45.0, mods: Default::default(), source: ScrollSource::Wheel, time: 1000, stop: false });
        for _ in 0..5 {
            now += Duration::from_millis(17);
            short(&mut w, now);
        }
        assert!(w.app.side_scroll > 0.0, "the sidebar moved: {}", w.app.side_scroll);
        assert_eq!(w.app.scroll[0], 0.0, "the list stayed");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_notch_glides_the_list_over_a_few_frames_cutting_the_rows_at_its_edges() {
        let d = many("glide", 300);
        let mut w = FilesWindow::new(&d, Arc::new(|| {}));
        w.app.wait_idle();
        w.app.set_view(View::List);
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let mut now = Instant::now();
        draw(&mut w, &theme, now);
        let over = w.hits.iter().find(|h| matches!(h.action, FileAction::Item { .. })).map(|h| (h.rect.x + 10.0, h.rect.y + 10.0)).unwrap();
        w.event(&mut Cx::default(), Event::Scroll { pos: over, dx: 0.0, dy: 15.0, mods: Default::default(), source: ScrollSource::Wheel, time: 1000, stop: false });
        assert!(w.animating(), "the frames come");
        let mut seen = Vec::new();
        let mut prims = Vec::new();
        while w.animating() {
            now += Duration::from_micros(16_667);
            prims = draw(&mut w, &theme, now);
            seen.push(w.app.scroll[0]);
            assert!(seen.len() < 30, "it comes to rest");
        }
        assert!(seen.len() >= 5, "over a few frames: {seen:?}");
        assert!(seen.windows(2).all(|s| s[1] > s[0]), "each frame moves it on: {seen:?}");
        assert!(seen.iter().any(|s| s.fract() != 0.0), "by fractions of a pixel: {seen:?}");
        assert!((w.app.scroll[0] - 15.0).abs() < 1e-3, "one notch: {}", w.app.scroll[0]);
        let clips: Vec<_> = prims.iter().filter(|p| matches!(p, Prim::Clip(_))).collect();
        assert!(clips.len() >= 2 && matches!(clips[0], Prim::Clip(Some(_))), "the rows are cut at the list's edges");
        now += Duration::from_secs(1);
        draw(&mut w, &theme, now);
        assert!(!w.animating(), "at rest no frames");
        std::fs::remove_dir_all(d).unwrap();
    }
}

/// T47: while the window's viewer scrolls it (Remote Navision's Mac), each
/// scroller has a key of its own, and the list lays out its rows over
/// `nova_app::reach(view)`, clipped to the view: the viewer moves the
/// list's prims by up to a window's height before the next frame and
/// shows what that frame will.
#[cfg(test)]
mod scroll_reach {
    use crate::ui::tests::many;
    use crate::window::FilesWindow;
    use nova_app::prints::{assert_seen_alike, beyond, seen, Frames};
    use nova_app::{Prim, RectF};
    use nova_files::View;
    use nova_paint::hint::Hint;
    use std::collections::HashSet;
    use std::sync::Arc;

    const SIZE: (f32, f32) = (1018.0, 604.0);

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

    /// The window over 300 files, as a list, at rest.
    fn shown(tag: &str) -> (FilesWindow, Frames, std::path::PathBuf) {
        let d = many(tag, 300);
        let mut w = FilesWindow::new(&d, Arc::new(|| {}));
        w.app.wait_idle();
        w.app.set_view(View::List);
        let mut f = Frames::new(SIZE, None);
        f.settled(&mut w);
        (w, f, d)
    }

    #[test]
    fn each_scroller_has_a_key_of_its_own() {
        let (mut w, mut f, d) = shown("reach-keys");
        let keys: Vec<Option<String>> = w.scrollers.iter().map(|s| s.key().map(str::to_owned)).collect();
        assert!(keys.iter().all(Option::is_some), "every scroller is keyed: {keys:?}");
        let distinct: HashSet<_> = keys.iter().flatten().collect();
        assert_eq!(distinct.len(), w.scrollers.len(), "no two share a key: {keys:?}");
        let drawn = f.viewed(&mut w, 16, &[]);
        let worked: HashSet<_> = keys.iter().flatten().cloned().collect();
        assert_eq!(drawn.worked, worked, "each is laid out in a frame under its key");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The list moved by `d` within the reach is what the window lays out
    /// at its offset plus `d`, to 1/256 px; its clip is the view.
    #[test]
    fn a_shift_within_the_reach_is_the_layout_at_the_offset_moved_on() {
        let (mut w, mut f, d) = shown("reach-shift");
        let far = SIZE.1;
        let first = f.viewed(&mut w, 16, &[]);
        let list = scrolls(&first.hints).into_iter().max_by(|a, b| a.4.total_cmp(&b.4));
        assert!(list.is_some(), "the list says the viewer may scroll it (Hint::Scroll), it put: {:?}", first.hints.iter().map(Hint::kind).collect::<Vec<_>>());
        let (key, _, _, _, max) = list.unwrap_or_default();
        let at = 2.0 * far;
        assert!(max >= at + far, "300 rows scroll farther than two windows and the reach: max {max}");

        let laid = |f: &mut Frames, w: &mut FilesWindow, to: f32| {
            let drawn = f.viewed(w, 0, &[(key.as_str(), to)]);
            let hint = scrolls(&drawn.hints).into_iter().find(|s| s.0 == key);
            assert!(hint.is_some(), "the list's hint keyed «{key}» at {to}");
            let hint = hint.unwrap_or_default();
            assert!(drawn.taken.contains(&key) && drawn.moved.is_empty(), "the list took the viewer's offset {to}");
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
            assert_seen_alike(&shifted, &wanted, &format!("the list at {at} moved by {dy}"));
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}

/// T47b: the sidebar, «Свойства» and «Колонки» scrolled by the viewer.
#[cfg(test)]
mod t47b;
