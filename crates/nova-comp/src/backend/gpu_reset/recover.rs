// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A pass of frames and a lost renderer: whether to draw, when to make the
//! renderer anew, and what follows a new one — the core lets go of what it
//! keeps drawn on the old ([`Port::gpu_remade`]) and a dispatch comes
//! to draw on the new; one that could not be made is tried again at the
//! time [`Watch`] says, by a timer armed only while the GPU is lost. The
//! state is reached through [`Port`], so the order of it is tested without
//! a compositor or a GPU.

use super::{Now, Probe, Watch};
use crate::render::Chrome;
use smithay::backend::renderer::gles::GlesRenderer;
use std::time::Instant;

/// What recovering needs of the compositor.
pub(crate) trait Port {
    /// The renderer was made anew: what was kept drawn on the old one goes,
    /// and the whole scene is drawn again.
    fn gpu_remade(&mut self);
    /// A dispatch at `at`: backends draw after each, and try then.
    fn wake_at(&self, at: Instant);
    /// A monitor's canvas (shaders, glass, text) on `renderer`.
    fn chrome(&self, renderer: &mut GlesRenderer) -> anyhow::Result<Chrome>;
}

/// What a backend does to make its renderer anew: a new renderer and all
/// it drew with on it, or why not (nothing changed then); the new one's
/// question about resets comes back.
pub(crate) type Remake<'a, S> = &'a mut dyn FnMut(&mut S) -> anyhow::Result<Box<dyn Probe>>;

/// Before a pass of frames at `now`: whether they may be drawn. A
/// renderer lost earlier is made anew first when its try is due.
pub(crate) fn ready<S: Port>(watch: &mut Watch, state: &mut S, now: Instant, remake: Remake<S>) -> bool {
    match watch.now(now) {
        Now::Draw => true,
        Now::Remake => remade(watch, state, now, remake),
        Now::Wait(_) => false,
    }
}

/// The context said after a pass that it was lost ([`Watch::after_pass`]):
/// the renderer is made anew, and as the frames of the pass went to the
/// lost context, the new one draws them again on the next dispatch.
pub(crate) fn recover<S: Port>(watch: &mut Watch, state: &mut S, now: Instant, remake: Remake<S>) {
    if remade(watch, state, now, remake) {
        state.wake_at(now);
    }
}

/// Try to make the renderer anew: whether it was.
fn remade<S: Port>(watch: &mut Watch, state: &mut S, now: Instant, remake: Remake<S>) -> bool {
    match remake(state) {
        Ok(probe) => {
            watch.remade(probe, now);
            state.gpu_remade();
            true
        }
        Err(err) => {
            if let Some(at) = watch.not_remade(&err, now) {
                state.wake_at(at);
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::gpu_reset::Loss;

    /// A context that is fine; the loss is staged on the watch itself.
    struct Fine;
    impl Probe for Fine {
        fn lost(&mut self, _: &mut GlesRenderer) -> Option<Loss> {
            None
        }
        fn hears(&self) -> bool {
            true
        }
    }

    /// The compositor as recovering sees it: the renderers made, the times
    /// the core was told, the wakes armed (`wake_at` takes `&self`).
    #[derive(Default)]
    struct Compositor {
        renderer: u32,
        remade: u32,
        wakes: std::cell::RefCell<Vec<Instant>>,
    }
    impl Port for Compositor {
        fn gpu_remade(&mut self) {
            self.remade += 1;
        }
        fn wake_at(&self, at: Instant) {
            self.wakes.borrow_mut().push(at);
        }
        fn chrome(&self, _: &mut GlesRenderer) -> anyhow::Result<Chrome> {
            unreachable!("the backends make canvases, not this order")
        }
    }

    #[test]
    fn a_lost_renderer_is_made_anew_and_the_scene_drawn_again() {
        // #998: a lost context was never noticed nor replaced; the frames
        // went on into it and the screen froze.
        let t0 = Instant::now();
        let mut watch = Watch::new(Box::new(Fine));
        let mut state = Compositor::default();
        assert!(ready(&mut watch, &mut state, t0, &mut |_| unreachable!("nothing lost, nothing made")));
        watch.heard_for_test(Loss::Guilty, t0);
        recover(&mut watch, &mut state, t0, &mut |s| {
            s.renderer += 1;
            Ok(Box::new(Fine))
        });
        assert_eq!((state.renderer, state.remade), (1, 1), "one renderer made, the core told once");
        assert_eq!(state.wakes.borrow().len(), 1, "a dispatch comes to draw on the new renderer");
        assert!(ready(&mut watch, &mut state, t0, &mut |_| unreachable!("the new one is fine")));
    }

    #[test]
    fn a_renderer_that_cannot_be_made_yet_draws_nothing_and_is_tried_again() {
        let t0 = Instant::now();
        let mut watch = Watch::new(Box::new(Fine));
        let mut state = Compositor::default();
        watch.heard_for_test(Loss::Unknown, t0);
        let mut tries = 0;
        recover(&mut watch, &mut state, t0, &mut |_| {
            tries += 1;
            Err(anyhow::anyhow!("the GPU is still resetting"))
        });
        assert_eq!((tries, state.remade), (1, 0), "nothing changed");
        assert_eq!(state.wakes.borrow().len(), 1, "the next try is armed");
        // Before its time no frame is drawn and nothing is tried.
        assert!(!ready(&mut watch, &mut state, t0, &mut |_| unreachable!("not due yet")));
        // At its time the try is made before the pass, and the pass draws.
        let at = state.wakes.borrow()[0];
        assert!(at > t0);
        assert!(ready(&mut watch, &mut state, at, &mut |s| {
            s.renderer += 1;
            Ok(Box::new(Fine))
        }));
        assert_eq!((state.renderer, state.remade), (1, 1));
    }
}
