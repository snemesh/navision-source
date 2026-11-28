// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A frame's scene kept for the next frames, and bringing it up to date in
//! place when little of it changed: a window that only drew a new buffer
//! (a terminal printing, a video) has its elements made anew where they
//! stand, the wallpaper that only twinkled or drifted is drawn again under
//! the rest; the glass over either is made again where it shows the change.
//! The shell's own elements and hit areas stay those of the last build:
//! that is what costs, and none of it changed.

use super::{content::content_elements, wallpaper::{wallpaper_elements, WallOf}, windows::window_info, x11_overlays, Chrome, NovaElement};
use crate::{
    frame::profile::steps::{time, Step},
    state::NovaState,
};
use nova_core::{OutputId, WindowId};
use nova_shell_ui::WinInfo;
use smithay::backend::renderer::gles::GlesRenderer;
use std::ops::Range;

/// Why a kept scene could not be brought up to date in place: it must be
/// built again (`NOVA_PROFILE` counts these, [`crate::frame::profile::Why`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The desktop is locked: the lock's scene is built every time.
    Locked,
    /// A changed window is not in the kept scene (it came on screen since).
    Missing,
    /// The shell lays a changed window out differently now: its frame,
    /// title, focus, glow or shadow moved with the change.
    Moved,
    /// The kept scene draws no wallpaper, or there is none to draw now.
    NoWallpaper,
    /// No scene was kept (the first frame, or a mode or a capture took it).
    NotKept,
}

impl Refused {
    pub fn name(self) -> &'static str {
        match self {
            Refused::Locked => "locked",
            Refused::Missing => "missing",
            Refused::Moved => "moved",
            Refused::NoWallpaper => "no wallpaper",
            Refused::NotKept => "not kept",
        }
    }
}

/// A scene's elements (first = topmost) and where its parts stand.
pub struct Kept {
    pub elements: Vec<NovaElement>,
    pub marks: Marks,
}

/// Where the parts of a scene stand among its elements.
#[derive(Debug, Default, Clone)]
pub struct Marks {
    /// How many elements at the end are the wallpaper, and how many of
    /// those its twinkling stars; `None`: it is not drawn.
    pub wallpaper: Option<(usize, usize)>,
    /// The windows drawn, each as the shell laid it out and the elements of
    /// what it shows.
    pub windows: Vec<Shown>,
    /// Windows whose content was let go since the scene was kept
    /// ([`Kept::let_go`]): the next frame makes it anew ([`bring`]).
    pub let_go: Vec<WindowId>,
}

/// A window of a scene: what the shell's elements of it were made from, and
/// the range of the scene's elements that shows its content; `None` when
/// the shell draws none of it (a fullscreen window covers it).
#[derive(Debug, Clone)]
pub struct Shown {
    pub info: WinInfo,
    pub range: Option<Range<usize>>,
}

impl Kept {
    /// Draw the wallpaper and its stars again as they are now, under the
    /// rest of the scene. An error leaves the scene as it was: it must be
    /// built again.
    pub fn refresh_wallpaper(&mut self, renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64) -> Result<(), Refused> {
        if state.lock.hides_desktop() {
            return Err(Refused::Locked);
        }
        let Some((count, _)) = self.marks.wallpaper.filter(|(count, _)| *count <= self.elements.len()) else {
            return Err(Refused::NoWallpaper);
        };
        let Some(fresh) = time(Step::Wallpaper, || wallpaper_elements(renderer, chrome, state, output, scale, WallOf::Desktop)) else { return Err(Refused::NoWallpaper) };
        self.elements.truncate(self.elements.len() - count);
        let (count, stars) = (fresh.elements.len(), fresh.stars);
        self.elements.extend(fresh.elements);
        self.marks.wallpaper = Some((count, stars));
        let below = self.elements.len() - count;
        // A drift step or a twinkle: the glass follows the drift some steps
        // behind ([`super::glass`]); anything else (a look dissolving in)
        // is made again over it now.
        let phase = state.shell.ambient().phase();
        // A GPU that cannot keep up keeps its glass over the drift
        // ([`crate::frame::quality`], `Frugal`).
        let follows = state.frame.quality().level().follows_drift();
        if state.shell.dissolve().alpha() < 1.0 || (follows && !chrome.glass.lags_drift(phase)) {
            time(Step::Glass, || chrome.glass.refresh(renderer, &mut self.elements, below, count, stars, scale));
            chrome.glass.saw_wallpaper(phase);
        }
        Ok(())
    }

    /// Let go of window `id`'s content, which it just replaced with a new
    /// commit: the scene keeps no element of the old one, so its buffer
    /// goes back to the program now, not on the next frame (a program with
    /// two buffers draws its next frame into it). The next frame makes the
    /// content anew where it stood ([`bring`]). `false` when the place it
    /// stood would be lost (another window shows nothing at the same
    /// place, and the order of the two would be guessed): the scene must
    /// be built again.
    pub fn let_go(&mut self, chrome: &mut Chrome, id: WindowId) -> bool {
        let Some(k) = self.marks.windows.iter().position(|s| s.info.id == id) else { return true };
        let Some(old) = self.marks.windows[k].range.clone().filter(|r| !r.is_empty()) else { return true };
        let at = old.start;
        // Emptied, it stands where an empty one above or below it stands now.
        let beside = |r: &Range<usize>| r.is_empty() && (r.start == old.start || r.start == old.end);
        if self.marks.windows.iter().enumerate().any(|(i, s)| i != k && s.range.as_ref().is_some_and(beside)) {
            return false;
        }
        let by = respan(&mut self.marks.windows, k, 0);
        chrome.glass.shift(old.end, by);
        self.elements.drain(old);
        debug_assert_eq!(self.marks.windows[k].range, Some(at..at));
        if !self.marks.let_go.contains(&id) {
            self.marks.let_go.push(id);
        }
        true
    }

    /// Make anew the content of `windows`, which alone changed; one the
    /// shell does not draw needs nothing. An error
    /// when that is not all that changed (the shell lays one of them out
    /// differently now: its shadow, shape or title moved with the commit)
    /// or one is not in this scene: it must be built again, and what was
    /// made anew so far is drawn by that build.
    pub fn refresh_windows(&mut self, renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64, windows: &[WindowId]) -> Result<(), Refused> {
        if state.lock.hides_desktop() {
            return Err(Refused::Locked);
        }
        let screen = state.wm.screen(output);
        let look = super::content::Look::of(&state.shell);
        let mut top = usize::MAX;
        for &id in windows {
            let Some(k) = self.marks.windows.iter().position(|s| s.info.id == id) else { return Err(Refused::Missing) };
            let Some(info) = window_info(state, output, id).filter(|info| *info == self.marks.windows[k].info) else { return Err(Refused::Moved) };
            let Some(old) = self.marks.windows[k].range.clone() else { continue };
            let mut fresh = Vec::new();
            time(Step::Windows, || {
                if let Some(w) = state.wm.window(id) {
                    content_elements(renderer, &mut chrome.painter, w, &info, None, look, scale, &mut fresh);
                }
                x11_overlays(renderer, state, Some(id), &[], screen, scale, &mut fresh);
            });
            fresh.reverse();
            let by = respan(&mut self.marks.windows, k, fresh.len());
            chrome.glass.shift(old.end, by);
            self.elements.splice(old.clone(), fresh);
            top = top.min(old.start);
        }
        if top < usize::MAX {
            let (count, stars) = self.marks.wallpaper.unwrap_or((0, 0));
            time(Step::Glass, || chrome.glass.refresh(renderer, &mut self.elements, top, count, stars, scale));
        }
        Ok(())
    }
}

/// What changed on an output since its scene was kept, as a frame takes it.
pub struct Changed<'a> {
    /// The scene must be built anew: it was marked (`dirty`), or a
    /// screenshot wants it whole.
    pub scene: bool,
    /// The wallpaper twinkled or drifted.
    pub wallpaper: bool,
    /// Windows that only drew new buffers.
    pub windows: &'a [WindowId],
}

/// What a frame draws from: the kept scene brought up to date, or `None`
/// to build the scene anew; and why the kept one was let go, when it was
/// refused rather than marked (`NOVA_PROFILE` counts that, a mark is
/// counted where it was made).
pub struct Brought {
    pub last: Option<Kept>,
    pub refused: Option<Refused>,
}

/// How a kept scene is brought up to date: [`Live`] on an output, a fake
/// in tests.
pub trait Refresh {
    fn wallpaper(&mut self, kept: &mut Kept) -> Result<(), Refused>;
    fn windows(&mut self, kept: &mut Kept, windows: &[WindowId]) -> Result<(), Refused>;
}

/// [`Refresh`] of one output's scene ([`Kept::refresh_wallpaper`],
/// [`Kept::refresh_windows`]).
pub struct Live<'a> {
    pub renderer: &'a mut GlesRenderer,
    pub chrome: &'a mut Chrome,
    pub state: &'a NovaState,
    pub output: OutputId,
    pub scale: f64,
}

impl Refresh for Live<'_> {
    fn wallpaper(&mut self, kept: &mut Kept) -> Result<(), Refused> {
        kept.refresh_wallpaper(self.renderer, self.chrome, self.state, self.output, self.scale)
    }

    fn windows(&mut self, kept: &mut Kept, windows: &[WindowId]) -> Result<(), Refused> {
        kept.refresh_windows(self.renderer, self.chrome, self.state, self.output, self.scale, windows)
    }
}

/// The scene a frame starts from, the same on every backend (a headless
/// check draws what a monitor draws): the kept scene `last` with what
/// `changed` made anew in place — the wallpaper under it, the windows that
/// drew among it — or `None` when it was marked, none was kept, or it could
/// not be brought up to date. A frame where only the pointer moved (or a
/// capture asked) draws the kept scene as it is.
pub fn bring(last: Option<Kept>, changed: &Changed, refresh: &mut impl Refresh) -> Brought {
    if changed.scene {
        return Brought { last: None, refused: None };
    }
    let mut last = last;
    let mut refused = None;
    // Windows let go of since the scene was kept are made anew with the ones that drew.
    let mut windows = changed.windows.to_vec();
    for id in last.as_mut().map(|kept| std::mem::take(&mut kept.marks.let_go)).unwrap_or_default() {
        if !windows.contains(&id) {
            windows.push(id);
        }
    }
    if changed.wallpaper {
        if let Err(why) = last.as_mut().map_or(Err(Refused::NotKept), |kept| refresh.wallpaper(kept)) {
            (last, refused) = (None, Some(why));
        }
    }
    if !windows.is_empty() {
        if let Err(why) = last.as_mut().map_or(Err(Refused::NotKept), |kept| refresh.windows(kept, &windows)) {
            last = None;
            refused = refused.or(Some(why));
        }
    }
    Brought { last, refused }
}

/// Lend the kept scene `last` to `serve` when a capture is `due` between
/// frames. It stays kept either way: the next frame brings it up to date
/// in place instead of building the scene again.
pub fn lend(last: &Option<Kept>, due: bool, serve: impl FnOnce(&Kept)) {
    if let Some(kept) = last.as_ref().filter(|_| due) {
        serve(kept);
    }
}

/// Window `k`'s elements are now `len` long: its range ends there, and the
/// ranges after it move with the difference, which is returned.
fn respan(windows: &mut [Shown], k: usize, len: usize) -> isize {
    let Some(old) = windows[k].range.clone() else { return 0 };
    let by = len as isize - old.len() as isize;
    windows[k].range = Some(old.start..old.start + len);
    for (i, s) in windows.iter_mut().enumerate() {
        if let Some(r) = s.range.as_mut().filter(|r| i != k && r.start >= old.end) {
            *r = r.start.saturating_add_signed(by)..r.end.saturating_add_signed(by);
        }
    }
    by
}

/// The windows' ranges in a finished scene, from where their content was
/// drawn while it was built: `spans` among the `drawn` elements, bottom
/// first, which were then turned over under `above` more.
pub fn turned(spans: Vec<(WinInfo, Option<Range<usize>>)>, drawn: usize, above: usize) -> Vec<Shown> {
    spans.into_iter().map(|(info, r)| Shown { info, range: r.map(|r| above + drawn - r.end..above + drawn - r.start) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(id: u64, range: Range<usize>) -> Shown {
        Shown { range: Some(range), ..hidden(id) }
    }

    fn hidden(id: u64) -> Shown {
        let info = WinInfo {
            id: WindowId(id),
            frame: nova_core::Rect::new(0.0, 0.0, 10.0, 10.0),
            title: String::new(),
            app_id: String::new(),
            focused: false,
            maximized: false,
            fullscreen: false,
            decorated: true,
            strip: None,
            clear: false,
            shadow: true,
            input: nova_core::Rect::new(0.0, 0.0, 10.0, 10.0),
            dialog: false,
            alpha: 1.0,
            shade: 0.0,
            scale: 1.0,
            lit: 0.0,
            picture: false,
            spark: None,
            tabs: Vec::new(),
            tab_drop: None,
        };
        Shown { info, range: None }
    }

    /// A [`Refresh`] that answers as told and counts what it was asked.
    #[derive(Default)]
    struct Fake {
        wallpaper: Option<Refused>,
        windows: Option<Refused>,
        asked: Vec<&'static str>,
    }

    impl Refresh for Fake {
        fn wallpaper(&mut self, _: &mut Kept) -> Result<(), Refused> {
            self.asked.push("wallpaper");
            self.wallpaper.map_or(Ok(()), Err)
        }

        fn windows(&mut self, _: &mut Kept, _: &[WindowId]) -> Result<(), Refused> {
            self.asked.push("windows");
            self.windows.map_or(Ok(()), Err)
        }
    }

    fn kept() -> Option<Kept> {
        Some(Kept { elements: Vec::new(), marks: Marks::default() })
    }

    #[test]
    fn a_frame_where_only_the_pointer_moved_draws_the_kept_scene() {
        let mut fake = Fake::default();
        let b = bring(kept(), &Changed { scene: false, wallpaper: false, windows: &[] }, &mut fake);
        assert!(b.last.is_some() && b.refused.is_none());
        assert!(fake.asked.is_empty(), "nothing made anew");
    }

    #[test]
    fn a_marked_scene_is_built_anew_and_not_counted_as_refused() {
        let mut fake = Fake::default();
        let b = bring(kept(), &Changed { scene: true, wallpaper: true, windows: &[WindowId(1)] }, &mut fake);
        assert!(b.last.is_none() && b.refused.is_none());
        assert!(fake.asked.is_empty());
    }

    #[test]
    fn the_wallpaper_and_windows_are_made_anew_in_the_kept_scene() {
        let mut fake = Fake::default();
        let b = bring(kept(), &Changed { scene: false, wallpaper: true, windows: &[WindowId(1)] }, &mut fake);
        assert!(b.last.is_some() && b.refused.is_none());
        assert_eq!(fake.asked, ["wallpaper", "windows"]);
    }

    #[test]
    fn the_first_refusal_lets_the_scene_go_and_is_told() {
        let mut fake = Fake { wallpaper: Some(Refused::NoWallpaper), ..Default::default() };
        let b = bring(kept(), &Changed { scene: false, wallpaper: true, windows: &[WindowId(1)] }, &mut fake);
        assert!(b.last.is_none());
        assert_eq!(b.refused, Some(Refused::NoWallpaper), "not the windows' «not kept» after it");
        assert_eq!(fake.asked, ["wallpaper"]);
        let mut fake = Fake { windows: Some(Refused::Moved), ..Default::default() };
        let b = bring(kept(), &Changed { scene: false, wallpaper: false, windows: &[WindowId(1)] }, &mut fake);
        assert_eq!((b.last.is_none(), b.refused), (true, Some(Refused::Moved)));
        let b = bring(None, &Changed { scene: false, wallpaper: false, windows: &[WindowId(1)] }, &mut Fake::default());
        assert_eq!(b.refused, Some(Refused::NotKept), "nothing kept");
    }

    #[test]
    fn a_pass_with_nothing_to_draw_keeps_the_scene() {
        let last = Some(Kept { elements: Vec::new(), marks: Marks::default() });
        let mut served = 0;
        lend(&last, false, |_| served += 1);
        assert_eq!(served, 0, "no capture due: nothing served");
        lend(&last, true, |_| served += 1);
        assert_eq!(served, 1, "a capture due is served from it");
        assert!(last.is_some(), "kept for the next frame either way");
        lend(&None, true, |_| served += 1);
        assert_eq!(served, 1, "no scene kept: nothing to serve");
    }

    #[test]
    fn a_window_drawn_bottom_first_is_found_in_the_turned_scene() {
        // Drawn bottom first: 0 [1 2] 3 [4] 5, then turned over under two
        // flying windows: the top window's content is element 2 from the
        // top, the lower one's 5 and 6.
        let spans = vec![(hidden(1).info, Some(1..3)), (hidden(2).info, Some(4..5)), (hidden(3).info, None)];
        let windows = turned(spans, 6, 2);
        assert_eq!(windows[0].range, Some(5..7));
        assert_eq!(windows[1].range, Some(3..4));
        assert_eq!(windows[2].range, None, "not drawn");
        let order: Vec<usize> = (0..6).rev().collect();
        assert_eq!(&order[5 - 2..7 - 2], &[2, 1], "the same elements, counted from the top");
    }

    #[test]
    fn content_made_anew_moves_only_what_is_under_it() {
        // Top to bottom: window 1 at 2..4, window 2 at 6..9.
        let mut windows = vec![shown(1, 2..4), hidden(3), shown(2, 6..9)];
        let ranges = |w: &[Shown]| w.iter().map(|s| s.range.clone()).collect::<Vec<_>>();
        assert_eq!(respan(&mut windows, 0, 5), 3, "a popup opened: three elements more");
        assert_eq!(ranges(&windows), [Some(2..7), None, Some(9..12)]);
        assert_eq!(respan(&mut windows, 2, 1), -2);
        assert_eq!(ranges(&windows), [Some(2..7), None, Some(9..10)], "what is above stays");
        assert_eq!(respan(&mut windows, 0, 0), -5, "a window that shows nothing now");
        assert_eq!(ranges(&windows), [Some(2..2), None, Some(4..5)]);
        assert_eq!(respan(&mut windows, 1, 4), 0, "one the shell does not draw moves nothing");
    }
}
