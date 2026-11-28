// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether glass moving over what stands still shows its part of the one
//! blur of the whole screen now ([`Backdrop::within`]) or a blur of its
//! own. The whole blur pays while what is under it holds still: made once,
//! every frame of the move is a copy. Under a scene that changes somewhere
//! every frame (an agent's light round its window, a window redrawing far
//! from the dock, the dock's own shadow going along with it) it was made
//! again every frame instead: live, the dock sliding after a focus change
//! blurred all of a 4K screen in 473 frames of 599, 2.9 ms a frame against
//! 1.2 (`docs/FRAME-PACING.md` 6g). Such glass blurs on its own for a
//! while, and tries the whole again after it; a whole that went stale
//! without once being shared waits twice as long the next time (6h).

use super::{hold, shown, whole_of, Backdrop, BackdropElement, Sig, Underlay, EVICT_AFTER_FRAMES};
use crate::snap_rect;
use nova_anim::RectF;
use nova_paint::BackdropStyle;
use smithay::{backend::renderer::gles::GlesRenderer, utils::Scale};

/// How many frames after the whole blur was last made a stale one is made
/// again for glass that moves, at first: a whole 4K screen drawn again
/// costs what some 15–20 blurs of a dock-sized pane do, so twelve frames of
/// the pane's own blurs cost less than one whole that would go stale at
/// once, and a scene that stopped changing gets its shared blur back
/// within a fifth of a second at 60 Hz.
const RESHARE_AFTER_FRAMES: u64 = 12;

/// The longest a stale whole waits: as long as a backdrop nobody draws is
/// kept ([`EVICT_AFTER_FRAMES`]), after which it is gone and made anew on
/// the next move anyway.
const MAX_RESHARE_FRAMES: u64 = EVICT_AFTER_FRAMES;

/// How long a whole blur gone stale waits to be made again, and whether it
/// was shared since its last make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Wait {
    frames: u64,
    shared: bool,
}

impl Default for Wait {
    fn default() -> Self {
        Self { frames: RESHARE_AFTER_FRAMES, shared: true }
    }
}

impl Wait {
    /// Whether a whole made in frame `made` is shared in frame `now`, being
    /// `still` as it was; a stale one made again counts what its last make
    /// bought: shared at least once, the wait starts over, never, it doubles.
    fn ask(&mut self, still: bool, made: u64, now: u64) -> bool {
        if still {
            *self = Self { frames: RESHARE_AFTER_FRAMES, shared: true };
            return true;
        }
        if now.saturating_sub(made) < self.frames {
            return false;
        }
        self.frames = if self.shared { RESHARE_AFTER_FRAMES } else { (self.frames * 2).min(MAX_RESHARE_FRAMES) };
        self.shared = false;
        true
    }
}

impl Backdrop {
    /// Whether glass of `style` moving over `under` (back to front) shows
    /// its part of the blur of all of `whole` this frame: none is kept
    /// yet, the kept one still shows what is under it, or it was made long
    /// enough ago ([`Wait`]) to be made again.
    pub fn shares_now<'a, E: Underlay + 'a>(&mut self, under: impl IntoIterator<Item = &'a E>, whole: RectF, style: &BackdropStyle, scale: f64) -> bool {
        let (id, shared) = whole_of(whole, style);
        let (hold, frame) = (self.hold, self.frame);
        let Some(k) = self.kept.get_mut(&id) else { return true };
        let s = Scale::from(scale);
        let (under, now) = Sig::of(under, whole, &shared, s);
        let still = !k.moved
            && (hold::held(hold, &k.sig, &now) != hold::Held::No
                || k.sig.changed(&now, &under, s).is_some_and(|d| d.iter().all(|d| !d.overlaps(now.plan.area))));
        k.reshare.ask(still, k.made, frame)
    }

    /// The glass that showed its part `seen` of the blur of all of `whole`
    /// ([`Backdrop::within`]) as it was, drawn again at `rect`: a picture of
    /// a window whose glass came to rest still shared takes it as the
    /// screen shows it. `None` when that blur is gone or `rect` is not as
    /// big as `seen`.
    #[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, what was shared, where it was and is, and the output's scale
    pub fn again_within(&mut self, renderer: &mut GlesRenderer, whole: RectF, seen: RectF, rect: RectF, style: &BackdropStyle, scale: f64) -> Option<BackdropElement> {
        if !self.fits_within(whole, seen, rect, style, scale) {
            return None;
        }
        let (id, _) = whole_of(whole, style);
        let frame = self.frame;
        let kept = self.kept.get_mut(&id)?;
        kept.used = frame;
        let src = kept.sig.plan.src_of(snap_rect(seen, scale));
        Some(shown(renderer, &self.finish, kept, src, rect, style, scale))
    }

    /// Whether [`Backdrop::again_within`] can draw it.
    pub fn fits_within(&self, whole: RectF, seen: RectF, rect: RectF, style: &BackdropStyle, scale: f64) -> bool {
        let seen = snap_rect(seen, scale);
        seen.size == snap_rect(rect, scale).size && self.kept.get(&whole_of(whole, style).0).is_some_and(|k| k.sig.plan.area.contains_rect(seen))
    }
}

#[cfg(test)]
mod tests {
    use super::{Wait, MAX_RESHARE_FRAMES, RESHARE_AFTER_FRAMES};

    #[test]
    fn a_whole_blur_that_holds_is_shared() {
        let mut w = Wait::default();
        assert!(w.ask(true, 10, 11), "made a frame ago and still: a copy");
        assert!(w.ask(true, 0, 1000), "made long ago and still");
    }

    #[test]
    fn a_whole_blur_gone_stale_is_made_again_only_after_a_while() {
        let mut w = Wait::default();
        assert!(!w.ask(false, 10, 11), "stale the frame after: the pane blurs on its own");
        assert!(!w.ask(false, 10, 10 + RESHARE_AFTER_FRAMES - 1));
        assert!(w.ask(false, 10, 10 + RESHARE_AFTER_FRAMES), "tried again");
        assert!(Wait::default().ask(false, 0, 1000), "stale from long ago: made at once, as before");
    }

    #[test]
    fn a_whole_never_shared_waits_longer_each_time() {
        // Each frame the whole goes stale (the dock's shadow moves with it).
        let (mut w, mut made, mut makes) = (Wait::default(), 0u64, Vec::new());
        for frame in 1..=600u64 {
            if w.ask(false, made, frame) {
                made = frame;
                makes.push(frame);
            }
        }
        assert_eq!(makes[..5], [12, 24, 48, 96, 192], "each wait twice the last");
        assert!(makes.windows(2).all(|p| p[1] - p[0] <= MAX_RESHARE_FRAMES), "{makes:?}");
        assert!(makes.len() <= 6, "a handful in ten seconds, not one in twelve frames: {makes:?}");
    }

    #[test]
    fn a_whole_shared_once_starts_its_wait_over() {
        let mut w = Wait::default();
        assert!(w.ask(false, 0, 12), "made");
        assert!(w.ask(false, 12, 24), "stale, made again: it was never shared");
        assert!(!w.ask(false, 24, 40), "so now it waits 24");
        assert!(w.ask(true, 24, 41), "it holds: shared");
        assert!(w.ask(false, 24, 24 + RESHARE_AFTER_FRAMES), "12 again, not 48");
    }
}
