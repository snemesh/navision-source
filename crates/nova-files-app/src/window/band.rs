// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Selecting with a band, as Finder's: the button pressed on a pane's
//! empty space and dragged draws a rectangle, and the items it meets are
//! selected — ⌘ flips them in the selection, Shift adds them to it. Held
//! past the pane's top or bottom edge, the pane scrolls on under it, only
//! while there is more to show.

use super::FilesWindow;
use crate::ui::Places;
use nova_app::{input::near, Look, Prim, RectF};
use nova_paint::PlateStyle;
use std::{path::PathBuf, time::Instant};

/// How fast a band held past the pane's edge scrolls it: this many px a
/// second for each px the pointer is past the edge, between the bounds.
const ROLL_PER_PX: f32 = 12.0;
const ROLL_MIN: f32 = 120.0;
const ROLL_MAX: f32 = 3000.0;

/// A band being dragged.
pub struct Band {
    pane: usize,
    /// Where it began, in content coordinates (window y plus the pane's
    /// scroll), so scrolling leaves its start on the same items.
    from: (f32, f32),
    /// Where the button went down, on screen.
    at: (f32, f32),
    /// ⌘ held: flip what it meets.
    flip: bool,
    /// The pointer went far enough to be a band, not a click.
    moved: bool,
    /// Held past the edge and the pane still scrolls: frames keep coming.
    rolling: bool,
    /// The last frame's time, for the scrolling.
    last: Option<Instant>,
    /// Begun on a list row past its name (row, path), with these keys:
    /// let go there without moving, it is a click on the item.
    click: Option<(usize, PathBuf, nova_files::Mods)>,
}

impl FilesWindow {
    /// The pane's items as last laid out.
    fn places(&self, pane: usize) -> Option<&Places> {
        self.places.iter().find(|p| p.pane == pane)
    }

    /// A band may start on pane `pane`'s empty space: its items were laid
    /// out (not in the columns view), and a picker picks several.
    pub(super) fn may_band(&self, pane: usize) -> bool {
        self.places(pane).is_some() && self.app.picker.as_ref().is_none_or(|p| p.multiple)
    }

    /// The button went down at `pos` on pane `pane`'s empty space, or on
    /// a row past its name (`row`: its row and path).
    pub(super) fn begin_band(&mut self, pane: usize, pos: (f32, f32), mods: nova_files::Mods, row: Option<(usize, PathBuf)>) {
        self.app.begin_band(pane, mods);
        let from = (pos.0, pos.1 + self.app.scroll[pane]);
        let click = row.map(|(index, path)| (index, path, mods));
        self.gesture.band = Some(Band { pane, from, at: pos, flip: mods.cmd, moved: false, rolling: false, last: None, click });
    }

    /// The pointer moved with the band held: it selects what it meets now.
    /// Returns whether there is a band.
    pub(super) fn band_moved(&mut self, pos: (f32, f32)) -> bool {
        let Some(band) = &mut self.gesture.band else { return false };
        band.moved |= !near(band.at, pos);
        self.band_follow();
        true
    }

    /// The band in content coordinates, once it is one.
    fn band_rect(&self) -> Option<(usize, RectF, bool)> {
        let band = self.gesture.band.as_ref().filter(|b| b.moved)?;
        let view = self.places(band.pane)?.view;
        let y = self.pointer.1.clamp(view.y, view.y + view.h) + self.app.scroll[band.pane];
        let x = self.pointer.0;
        let r = RectF::new(band.from.0.min(x), band.from.1.min(y), (band.from.0 - x).abs(), (band.from.1 - y).abs());
        Some((band.pane, r, band.flip))
    }

    /// The items under the band are selected.
    fn band_follow(&mut self) {
        let Some((pane, r, flip)) = self.band_rect() else { return };
        let rows = self.places(pane).map(|p| p.under(r)).unwrap_or_default();
        self.app.panes[pane].band_over(rows, flip);
    }

    /// The button went up: the band is over, what it selected stays. Let
    /// go where it began on a row, it was a click on the row's item.
    pub(super) fn end_band(&mut self) -> bool {
        let Some(band) = self.gesture.band.take() else { return false };
        self.app.panes[band.pane].end_band();
        if let Some((index, path, mods)) = band.click.filter(|_| !band.moved) {
            if let Some(i) = self.app.panes[band.pane].locate(index, &path) {
                self.app.click(band.pane, i, mods);
                self.app.pick_clicked();
            }
        }
        true
    }

    /// Before the layout: a band held past the pane's edge scrolls it on,
    /// and selects what comes under it.
    pub(super) fn band_frame(&mut self, look: &Look<'_>) {
        let Some(band) = self.gesture.band.as_ref().filter(|b| b.moved) else { return };
        let pane = band.pane;
        let Some(view) = self.places(pane).map(|p| p.view) else { return };
        let y = self.pointer.1;
        let past = if y < view.y { y - view.y } else { (y - (view.y + view.h)).max(0.0) };
        let dt = nova_anim::clock::since(band.last, look.now);
        let before = self.app.scroll[pane];
        let step = past.signum() * (past.abs() * ROLL_PER_PX).clamp(ROLL_MIN, ROLL_MAX) * dt;
        if past != 0.0 {
            self.app.scroll[pane] = (before + step.clamp(-view.h, view.h)).max(0.0);
        }
        let can = if past < 0.0 { before > 0.0 } else { past > 0.0 };
        if let Some(band) = &mut self.gesture.band {
            band.rolling = can;
            band.last = can.then_some(look.now);
        }
        self.band_follow();
    }

    /// After the layout: a pane at its end scrolls no further, and the
    /// frames stop until the pointer moves.
    pub(super) fn band_laid(&mut self, wanted: f32) {
        let Some(band) = self.gesture.band.as_mut().filter(|b| b.rolling) else { return };
        if (self.app.scroll[band.pane] - wanted).abs() > 0.5 {
            band.rolling = false;
            band.last = None;
        }
        self.band_follow();
    }

    /// The scroll the band asked for this frame, to tell after the layout
    /// whether the pane went there.
    pub(super) fn band_scroll(&self) -> Option<f32> {
        self.gesture.band.as_ref().filter(|b| b.rolling).map(|b| self.app.scroll[b.pane])
    }

    /// A band held past an edge scrolls the pane by itself.
    pub(super) fn band_rolling(&self) -> bool {
        self.gesture.band.as_ref().is_some_and(|b| b.rolling)
    }

    /// The band, cut to its pane: Finder's grey veil with a hairline.
    pub(super) fn draw_band(&self, look: &Look<'_>, out: &mut Vec<Prim>) {
        let Some((pane, r, _)) = self.band_rect() else { return };
        let Some(view) = self.places(pane).map(|p| p.view) else { return };
        let on_screen = RectF::new(r.x, r.y - self.app.scroll[pane], r.w, r.h);
        let ink = look.theme.palette(look.mode).text;
        let fill = ink.with_alpha(0.08);
        out.push(Prim::Clip(Some(view)));
        out.push(Prim::Plate { id: "f-band".into(), rect: on_screen, style: PlateStyle { ring: ink.with_alpha(0.35), ..PlateStyle::fill(0.0, fill, fill) } });
        out.push(Prim::Clip(None));
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::tests::{many, Mono};
    use crate::ui::FileAction;
    use crate::window::{under, FilesWindow};
    use nova_app::{App, Button, Cx, Event, Look, Mode, Mods, Prim, Theme};
    use nova_files::View;
    use std::{
        path::PathBuf,
        sync::Arc,
        time::{Duration, Instant},
    };

    const SIZE: (f32, f32) = (1018.0, 604.0);

    fn window(name: &str, n: usize, view: View) -> (FilesWindow, PathBuf, Theme) {
        let d = many(name, n);
        let mut w = FilesWindow::new(&d, Arc::new(|| {}));
        w.app.wait_idle();
        w.app.set_view(view);
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        draw(&mut w, &theme, Instant::now());
        (w, d, theme)
    }

    fn draw(w: &mut FilesWindow, theme: &Theme, now: Instant) -> Vec<Prim> {
        let look = Look { size: SIZE, theme, mode: Mode::Light, focused: true, scale: 1.0, now, motion: true, strip: None };
        let mut out = Vec::new();
        w.draw(&look, &mut Mono, &mut out);
        out
    }

    /// A point of the blank part of row `row`.
    fn blank(w: &FilesWindow, row: usize) -> (f32, f32) {
        let h = w.hits.iter().find(|h| matches!(h.action, FileAction::Blank { index, .. } if index == row)).expect("a blank part");
        (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0)
    }

    fn item(w: &FilesWindow, row: usize) -> (f32, f32) {
        let h = w.hits.iter().find(|h| matches!(h.action, FileAction::Item { index, .. } if index == row)).expect("the item");
        (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0)
    }

    fn press(w: &mut FilesWindow, pos: (f32, f32), mods: Mods) {
        w.event(&mut Cx::default(), Event::Press { pos, button: Button::Left, clicks: 1, mods });
    }

    fn release(w: &mut FilesWindow, pos: (f32, f32)) {
        w.event(&mut Cx::default(), Event::Release { pos, button: Button::Left, mods: Mods::default() });
    }

    fn moved(w: &mut FilesWindow, pos: (f32, f32)) {
        w.event(&mut Cx::default(), Event::Motion { pos, mods: Mods::default() });
    }

    #[test]
    fn a_band_from_past_the_names_selects_the_rows_it_meets() {
        let (mut w, d, theme) = window("band-list", 30, View::List);
        let (from, to) = (blank(&w, 2), blank(&w, 6));
        press(&mut w, from, Mods::default());
        moved(&mut w, (to.0 - 40.0, to.1));
        let prims = draw(&mut w, &theme, Instant::now());
        assert!(prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "f-band")), "the band is drawn");
        release(&mut w, to);
        assert_eq!(w.app.panes[0].selected_rows(), [2, 3, 4, 5, 6]);
        assert!(!draw(&mut w, &theme, Instant::now()).iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "f-band")), "let go: gone");
        let ctrl = Mods { ctrl: true, ..Mods::default() };
        let (from, to) = (blank(&w, 5), blank(&w, 9));
        press(&mut w, from, ctrl);
        moved(&mut w, to);
        release(&mut w, to);
        assert_eq!(w.app.panes[0].selected_rows(), [2, 3, 4, 7, 8, 9], "with Ctrl it flips what it meets");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_click_past_a_name_selects_the_row() {
        let (mut w, d, _) = window("band-click", 10, View::List);
        let at = blank(&w, 3);
        press(&mut w, at, Mods::default());
        release(&mut w, at);
        assert_eq!(w.app.panes[0].selected_rows(), [3]);
        let at = blank(&w, 5);
        press(&mut w, at, Mods { shift: true, ..Mods::default() });
        release(&mut w, at);
        assert_eq!(w.app.panes[0].selected_rows(), [3, 4, 5], "Shift extends");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_click_on_one_of_several_selected_leaves_only_it() {
        let (mut w, d, _) = window("band-narrow", 10, View::List);
        w.app.click(0, 1, nova_files::Mods::default());
        w.app.click(0, 4, nova_files::Mods { shift: true, ..Default::default() });
        let at = item(&w, 2);
        press(&mut w, at, Mods::default());
        assert_eq!(w.app.panes[0].selected_count(), 4, "pressed: kept for a drag");
        release(&mut w, at);
        assert_eq!(w.app.panes[0].selected_rows(), [2], "let go without dragging: only it");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_band_over_the_icons_selects_the_cells_it_meets() {
        let (mut w, d, theme) = window("band-icons", 12, View::Icons);
        // The empty space at the left of the first cell's art.
        let first = w.hits.iter().find(|h| matches!(h.action, FileAction::Item { index: 0, .. })).unwrap().rect;
        let from = (first.x - 6.0, first.y + 10.0);
        assert!(matches!(under(&w.hits, from).map(|h| &h.action), Some(FileAction::Background { .. })), "beside the art is empty space");
        let to = item(&w, 9);
        press(&mut w, from, Mods::default());
        moved(&mut w, to);
        draw(&mut w, &theme, Instant::now());
        release(&mut w, to);
        let cols = w.app.grid_cols.get();
        let rows = w.app.panes[0].selected_rows();
        assert!(rows.contains(&0) && rows.contains(&(cols + 1)) && rows.len() > 2, "{cols} columns: {rows:?}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_long_caption_does_not_make_the_space_beside_a_thumbnail_draggable() {
        let (mut w, d, theme) = window("band-caption", 7, View::Icons);
        let name = "000 Screenshot from the desktop with a long caption.png";
        std::fs::write(d.join(name), []).unwrap();
        w.app.reload();
        w.app.wait_idle();
        draw(&mut w, &theme, Instant::now());
        let first = w.hits.iter().find(|h| matches!(&h.action, FileAction::Item { path, .. } if path.ends_with(name))).unwrap();
        let art = first.rect;
        let x = art.x - 4.0;
        let from = (x, art.y + 12.0);
        let caption = (x, art.y + 76.0);
        assert!(matches!(w.hit(caption), Some(FileAction::Item { index: 0, .. })), "the visible caption takes the click");
        assert!(matches!(w.hit(from), Some(FileAction::Background { .. })), "the space above the caption starts a band");
        // Neither end is over the thumbnail. The last two pixels reach the
        // projecting caption and select exactly its file.
        press(&mut w, from, Mods::default());
        moved(&mut w, caption);
        release(&mut w, caption);
        assert_eq!(w.app.pane().selected_rows(), [0]);
        let to = item(&w, w.app.grid_cols.get() + 1);
        press(&mut w, from, Mods::default());
        moved(&mut w, to);
        release(&mut w, to);
        assert_eq!(w.app.pane().selected_count(), 4);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_band_held_under_the_list_scrolls_it_until_its_end() {
        let (mut w, d, theme) = window("band-roll", 300, View::List);
        let view = w.places[0].view;
        let from = blank(&w, 0);
        press(&mut w, from, Mods::default());
        moved(&mut w, (from.0, view.y + view.h + 60.0));
        let mut now = Instant::now();
        draw(&mut w, &theme, now);
        assert!(w.animating(), "held past the edge: it scrolls");
        let mut frames = 0;
        while w.animating() {
            now += Duration::from_millis(16);
            draw(&mut w, &theme, now);
            frames += 1;
            assert!(frames < 2000, "it stops at the end");
        }
        assert!(w.app.scroll[0] > 0.0);
        assert_eq!(w.app.panes[0].selected_count(), 300, "down to the last row");
        release(&mut w, (from.0, view.y + view.h + 60.0));
        assert!(!w.animating());
        std::fs::remove_dir_all(d).unwrap();
    }
}
