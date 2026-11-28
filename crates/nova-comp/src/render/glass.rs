// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What lies under the shell's glass, drawn again: a glass prim
//! ([`Prim::Backdrop`]) becomes the elements drawn before it, blurred and
//! bent at its edge ([`nova_render::Backdrop`]). The panes of a scene are
//! kept, so a frame in which only the wallpaper changed brings them up to
//! date in place instead of building the scene again; twinkling stars are
//! not seen through glass, so their ticks never touch it.
//!
//! While the desktops slide ([`crate::windows::desk_slide`]) the glass of their
//! windows is not blurred again each frame, as Hyprland's
//! `blur:new_optimizations` does it: glass over nothing but the wallpaper
//! shows its part of one blur of the whole wallpaper, the same pixels a
//! blur of its own would give, and that blur is kept for the next slide
//! while the wallpaper is the same; glass over other windows of its
//! desktop moves with them, showing what it showed, and is made again
//! once the desktops stop ([`nova_render::Hold`], [`Glass::sliding`]).
//!
//! The panes follow the wallpaper's drift a few steps behind
//! ([`GLASS_DRIFT_LAG`]): a step moves the waves under half a pixel, which
//! no blur of 12 px or more shows, and a pane made again on every step
//! redrew itself and all over it — at 4K×1.5 the screen and its glass
//! five times a second, 3.3 ms of the iGPU each live, in front of the
//! frames of the apps on the same GPU. Kept, a step redraws only the
//! wallpaper that shows.
//!
//! A frame that only lays out the scene (the remote backend's, whose
//! client draws the desktop itself: [`crate::backend::headless`]) makes
//! no glass: its panes, the overlay's and those brought up to date are
//! left out, and the panes of the last drawn scene stay as they were.
//!
//! [`Prim::Backdrop`]: nova_shell_ui::Prim::Backdrop

use super::NovaElement;
use nova_anim::RectF;
use nova_render::{Backdrop, BackdropStyle, Hold};
use smithay::backend::renderer::gles::{GlesError, GlesRenderer};
use std::collections::{HashMap, HashSet};

/// How far the wallpaper drifts before the glass over it is made again:
/// five drift steps, two seconds of drift (`crate::chrome::ambient`), the waves a
/// few pixels on — under glass blurred 12 px and more (frost: 8 logical
/// px at least, ×1.5) the change of a fold hundreds of pixels wide that
/// moves this much is a shade in the last bit, and it comes as one step.
const GLASS_DRIFT_LAG: f32 = crate::chrome::ambient::DRIFT_STEP * 5.0;

/// Backdrops of the shell's glass, and the panes of the last scene.
pub struct Glass {
    backdrop: Backdrop,
    panes: Vec<Pane>,
    /// Where the last scene's panes were, by id: a pane elsewhere now moves.
    last: HashMap<String, RectF>,
    /// The last scene's panes that moved in it: one that moves again now
    /// goes on moving, and may share a blur of the whole screen.
    went_on: HashSet<String>,
    /// The wallpaper's drift phase the panes last saw it at.
    drift_seen: Option<f32>,
    /// Frames lay out the scene only: no glass is made ([`super::Chrome::makes_glass`]).
    off: bool,
}

/// What a window's glass lies over, while the desktops slide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// Only the wallpaper.
    Wallpaper,
    /// Other windows of its desktop too.
    Windows,
}

/// A pane of glass in a scene: its prim, and where its element stands.
struct Pane {
    /// While the scene is drawn, among the elements drawn so far (bottom
    /// first); once it is built, among the scene's (first = topmost).
    index: usize,
    id: String,
    rect: RectF,
    style: BackdropStyle,
    /// It stood elsewhere in the scene before.
    moved: bool,
    /// It showed its part of the blur of all of this ([`Backdrop::within`]).
    shared: Option<RectF>,
}

impl Glass {
    pub fn new(renderer: &mut GlesRenderer) -> Result<Self, GlesError> {
        Ok(Self { backdrop: Backdrop::new(renderer)?, panes: Vec::new(), last: HashMap::new(), went_on: HashSet::new(), drift_seen: None, off: false })
    }

    /// A scene is about to be built: the last one's panes are gone.
    ///
    /// While focus lights a frame up or dims one (`lighting`), glass over
    /// the windows is held while only their looks change; while the
    /// desktops are `sliding`, glass that moves with all under it is held
    /// moved; while a window comes in or a closed one goes (`posing`),
    /// glass is held over as many shapes, wherever they are drawn
    /// ([`Backdrop::hold`]).
    pub fn begin(&mut self, sliding: bool, lighting: bool, posing: bool) {
        if self.off {
            return;
        }
        self.went_on = self.panes.iter().filter(|p| p.moved).map(|p| p.id.clone()).collect();
        self.last = self.panes.drain(..).map(|p| (p.id, p.rect)).collect();
        self.backdrop.hold(Hold { looks: lighting, moves: sliding, poses: posing });
    }

    /// The scene's glass is drawn without its blur: the backdrops kept for
    /// it go ([`Backdrop::forget`]).
    pub fn plain(&mut self) {
        self.backdrop.forget();
    }

    /// The glass `id` of a window at `rect` on a sliding desktop of the
    /// screen `whole`, lying `over` the wallpaper only or other windows
    /// too. Over the wallpaper: its part of one blur of `wallpaper` (its
    /// elements first = topmost, without twinkling stars) over the whole
    /// screen. Over windows: a pane as any other ([`Glass::pane`]).
    #[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, what is under it, what, where, and the output's scale
    pub fn sliding(
        &mut self,
        renderer: &mut GlesRenderer,
        wallpaper: &[NovaElement],
        drawn: &[NovaElement],
        over: Over,
        id: &str,
        (whole, rect): (RectF, RectF),
        style: &BackdropStyle,
        scale: f64,
    ) -> Option<NovaElement> {
        if self.off {
            return None;
        }
        match over {
            Over::Wallpaper => self.backdrop.within(renderer, wallpaper.iter().rev(), whole, rect, style, scale).map(Into::into),
            Over::Windows => self.pane(renderer, wallpaper, drawn, id, (whole, rect), style, scale),
        }
    }

    /// The pane of glass `id` over `wallpaper` (its elements first =
    /// topmost, without twinkling stars) and `drawn`, the scene's elements
    /// drawn so far (bottom first); kept as the scene's next element.
    #[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, what, where, and the output's scale and opacity
    ///
    /// Glass that moves over what stands still (the control centre growing
    /// out of its pill, a window coming in over others, the dock sliding
    /// away) shows its part of one blur of all of `whole` instead of a
    /// blur of its own each frame: the same pixels, made once
    /// ([`nova_render::Backdrop::within`]), from its second frame of moving
    /// on. Once it stops it is made again as a pane of its own. Under a scene that changes elsewhere every
    /// frame the whole would be made again each frame: the pane then blurs
    /// on its own for a while ([`nova_render::Backdrop::shares_now`]).
    pub fn pane(&mut self, renderer: &mut GlesRenderer, wallpaper: &[NovaElement], drawn: &[NovaElement], id: &str, (whole, rect): (RectF, RectF), style: &BackdropStyle, scale: f64) -> Option<NovaElement> {
        if self.off {
            return None;
        }
        let under = wallpaper.iter().rev().chain(drawn);
        let moving = self.last.get(id).is_some_and(|was| *was != rect);
        // A pane that moved once (the bar's middle fitting a new title) blurs
        // on its own: a whole screen for one frame of it is 30 times the cost.
        let going_on = moving && self.went_on.contains(id);
        let shared = going_on && Backdrop::shares_well(style, scale) && self.backdrop.still_under(under.clone(), id, scale) && self.backdrop.shares_now(under.clone(), whole, style, scale);
        let element = match shared {
            true => self.backdrop.within(renderer, under, whole, rect, style, scale)?,
            false => self.backdrop.element(renderer, under, id, rect, style, scale)?,
        };
        self.panes.push(Pane { index: drawn.len(), id: id.to_owned(), rect, style: *style, moved: moving, shared: shared.then_some(whole) });
        Some(element.into())
    }

    /// Glass over a finished scene (`scene`, first = topmost) and the
    /// elements drawn over it since (`drawn`, bottom first): the overlay's.
    /// It is built every frame, so it is not kept as a pane.
    #[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, what, where, and the output's scale and opacity
    pub fn over(&mut self, renderer: &mut GlesRenderer, scene: &[NovaElement], drawn: &[NovaElement], id: &str, rect: RectF, style: &BackdropStyle, scale: f64) -> Option<NovaElement> {
        if self.off {
            return None;
        }
        let under = scene.iter().rev().chain(drawn);
        self.backdrop.element(renderer, under, id, rect, style, scale).map(Into::into)
    }

    /// The pane `id` as it was last made, drawn at `rect`: a picture of a
    /// window takes its frame's glass as it is on the screen. Glass that
    /// came to rest in the last scene still showing its part of the whole
    /// screen's blur (a window that just came in) is that part: its own
    /// backdrop is older, from where it started.
    pub fn again(&mut self, renderer: &mut GlesRenderer, id: &str, rect: RectF, style: &BackdropStyle, scale: f64) -> Option<NovaElement> {
        if let Some((whole, seen, shared)) = self.shared(id) {
            if let Some(e) = self.backdrop.again_within(renderer, whole, seen, rect, &shared, scale) {
                return Some(e.into());
            }
        }
        self.backdrop.again(renderer, id, rect, style, scale).map(Into::into)
    }

    /// Whether [`Glass::again`] can draw `id` at `rect`.
    pub fn fits(&self, id: &str, rect: RectF, scale: f64) -> bool {
        self.shared(id).is_some_and(|(whole, seen, shared)| self.backdrop.fits_within(whole, seen, rect, &shared, scale)) || self.backdrop.fits(id, rect, scale)
    }

    /// The screen whose blur pane `id` of the last scene showed a part of,
    /// if it did, where the pane stood and its style then.
    fn shared(&self, id: &str) -> Option<(RectF, RectF, BackdropStyle)> {
        self.panes.iter().find(|p| p.id == id).and_then(|p| Some((p.shared?, p.rect, p.style)))
    }

    /// The panes saw the wallpaper as it is at drift phase `phase` (a scene
    /// was built over it, or they were brought up to date with it).
    pub fn saw_wallpaper(&mut self, phase: f32) {
        self.drift_seen = Some(phase);
    }

    /// Whether the panes may go on showing the wallpaper as they saw it,
    /// now that it drifted to `phase` ([`GLASS_DRIFT_LAG`]).
    pub fn lags_drift(&self, phase: f32) -> bool {
        lags(self.drift_seen, phase)
    }

    /// The scene is built: `drawn` elements were drawn bottom first, then
    /// turned over, and `above` more went over all of them.
    pub fn settle(&mut self, drawn: usize, above: usize) {
        if self.off {
            return;
        }
        for p in &mut self.panes {
            p.index = above + drawn - 1 - p.index;
        }
    }

    /// Something of `elements` (the scene, first = topmost) above index
    /// `below` changed in place; its last `wallpaper` elements are the
    /// wallpaper, the first `stars` of them twinkling stars: the panes
    /// above `below` are made again where what is under them changed, the
    /// lowest first, since higher glass may show lower glass. The panes
    /// under it still show what they did: they are drawn finished from
    /// now on ([`Backdrop::finished`]), as a window's frame under a list
    /// that scrolls.
    #[allow(clippy::too_many_arguments)] // the scene and where its parts are
    pub fn refresh(&mut self, renderer: &mut GlesRenderer, elements: &mut [NovaElement], below: usize, wallpaper: usize, stars: usize, scale: f64) {
        if self.off {
            return;
        }
        let wall = elements.len().saturating_sub(wallpaper);
        let below = below.min(wall);
        let mut order: Vec<usize> = (0..self.panes.len()).filter(|&i| self.panes[i].index < below).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(self.panes[i].index));
        for i in order {
            let p = &self.panes[i];
            let under = elements[(wall + stars).min(elements.len())..].iter().rev().chain(elements[p.index + 1..wall].iter().rev());
            if let Some(e) = self.backdrop.element(renderer, under, &p.id, p.rect, &p.style, scale) {
                elements[p.index] = e.into();
            }
        }
        for p in self.panes.iter().filter(|p| p.index >= below && p.index < wall) {
            if let Some(e) = self.backdrop.finished(renderer, &p.id, p.rect, &p.style, scale) {
                elements[p.index] = e.into();
            }
        }
    }

    /// The scene's elements from index `from` on moved by `by` (elements
    /// before them were made anew, more or fewer): so did the panes there.
    pub fn shift(&mut self, from: usize, by: isize) {
        if self.off {
            return;
        }
        for p in self.panes.iter_mut().filter(|p| p.index >= from) {
            p.index = p.index.saturating_add_signed(by);
        }
    }

    /// Call once per rendered frame: backdrops no frame drew lately go.
    pub fn end_frame(&mut self) {
        self.backdrop.end_frame();
    }

    /// How many backdrops are kept, and how many were made anew since the
    /// last call.
    pub fn made(&mut self) -> (usize, u64) {
        self.backdrop.made()
    }

    /// How many backdrops were made again only in part since the last call.
    pub fn parts(&mut self) -> u64 {
        self.backdrop.parts()
    }

    /// Every pane is made again the next time, as if what is under it had
    /// changed (benchmarks).
    pub fn stale(&mut self) {
        self.backdrop.stale();
    }
}

impl super::Chrome {
    /// Whether the frames from now on make the shell's glass: not while
    /// they only lay out the scene ([`Glass`]); the next drawn scene is
    /// then built whole, its glass made anew.
    pub fn makes_glass(&mut self, on: bool) {
        self.glass.off = !on;
    }
}

/// Whether glass that saw the wallpaper at drift phase `seen` may go on
/// showing it at `phase`: within [`GLASS_DRIFT_LAG`] after it, never before.
fn lags(seen: Option<f32>, phase: f32) -> bool {
    seen.is_some_and(|seen| phase >= seen && phase - seen < GLASS_DRIFT_LAG)
}

#[cfg(test)]
mod tests {
    use super::{lags, GLASS_DRIFT_LAG};
    use crate::chrome::ambient::DRIFT_STEP;

    #[test]
    fn glass_follows_the_drift_some_steps_behind() {
        assert!(!lags(None, 0.0), "never seen: made");
        assert!(lags(Some(1.0), 1.0), "a twinkle: nothing drifted");
        assert!(lags(Some(1.0), 1.0 + 4.0 * DRIFT_STEP), "four steps on: still shown as seen");
        assert!(!lags(Some(1.0), 1.0 + GLASS_DRIFT_LAG), "five: made again");
        assert!(!lags(Some(1.0), 0.5), "the phase went back (a new look): made again");
    }

    #[test]
    fn panes_find_their_place_in_the_finished_scene() {
        // Drawn bottom first: 0 1 [pane at 2] 3 4, then turned over under
        // one flying window: the pane is the fourth element from the top.
        let (drawn, above, at) = (5usize, 1usize, 2usize);
        assert_eq!(above + drawn - 1 - at, 3);
        let order: Vec<usize> = (0..drawn).rev().collect();
        assert_eq!(order[3 - above], at, "the same element, counted from the top");
    }
}
