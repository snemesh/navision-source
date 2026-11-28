// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a backend does about its renderer's context: draw, make a new
//! renderer now, or wait for the next try. A loss is remembered until a
//! renderer is made: a context lost to a reset stays lost, while the
//! driver's answer turns back to «no error» once the reset is over.
//! A try that fails (the GPU still resetting) is followed by others,
//! 50 ms, 100 ms… apart, up to once a second, and the log hears of the
//! run at its start and then every ten seconds. Nothing is given up: a
//! compositor that exits loses every window, and one that keeps trying
//! shows the desktop again the moment the GPU takes a context.

use super::Probe;
use smithay::backend::renderer::gles::GlesRenderer;
use std::time::{Duration, Instant};

/// Why the context was lost, as the driver says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Loss {
    /// Our own work hung the GPU.
    Guilty,
    /// Another program's did.
    Innocent,
    Unknown,
}

impl Loss {
    fn name(self) -> &'static str {
        match self {
            Loss::Guilty => "guilty",
            Loss::Innocent => "innocent",
            Loss::Unknown => "unknown",
        }
    }
}

/// The wait after the first failed try: the GPU's rings come back within
/// tens of milliseconds of a queue reset (amdgpu, 2026-11-13: 2 s from the
/// fault to «reset succeeded» on every ring, then at once).
const FIRST_WAIT: Duration = Duration::from_millis(50);
/// The longest wait between tries: one costs a context and its shaders,
/// and a GPU that comes back shows the desktop within a second.
const SLOWLY: Duration = Duration::from_secs(1);
/// A run of failed tries is told of at its start, then this often.
const TELL_EVERY: Duration = Duration::from_secs(10);

/// What to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Now {
    /// The context is fine: draw.
    Draw,
    /// It was lost: make a new renderer before drawing.
    Remake,
    /// A try failed: draw nothing until then, when the next is due.
    Wait(Instant),
}

#[derive(Debug)]
struct Lost {
    loss: Loss,
    since: Instant,
    tries: u32,
    next: Instant,
    told: Instant,
}

/// The renderer's question about resets, and the loss being recovered from.
pub(crate) struct Watch {
    probe: Box<dyn Probe>,
    lost: Option<Lost>,
}

impl Watch {
    pub(crate) fn new(probe: Box<dyn Probe>) -> Self {
        if probe.hears() {
            tracing::info!("the GPU context hears of resets: a reset makes a new renderer");
        } else {
            tracing::warn!("the GPU context cannot tell of resets (no EGL_EXT_create_context_robustness): a reset may freeze the screen");
        }
        Self { probe, lost: None }
    }

    /// After a pass of frames: the context is asked (a flag on the CPU, no
    /// wait for the GPU), and what to do comes back.
    pub(crate) fn after_pass(&mut self, renderer: &mut GlesRenderer, now: Instant) -> Now {
        if self.lost.is_none() {
            match self.probe.lost(renderer) {
                Some(loss) => self.heard(loss, now),
                None => return Now::Draw,
            }
        }
        self.now(now)
    }

    /// The context said it was lost at `now`.
    fn heard(&mut self, loss: Loss, now: Instant) {
        tracing::warn!(loss = loss.name(), "the GPU was reset and the renderer's context lost: making a new renderer");
        self.lost = Some(Lost { loss, since: now, tries: 0, next: now, told: now });
    }

    /// Whether frames may be drawn now, without asking the context.
    pub(crate) fn now(&self, now: Instant) -> Now {
        match &self.lost {
            None => Now::Draw,
            Some(l) if now >= l.next => Now::Remake,
            Some(l) => Now::Wait(l.next),
        }
    }

    /// A new renderer was made, which `probe` asks about.
    pub(crate) fn remade(&mut self, probe: Box<dyn Probe>, now: Instant) {
        if let Some(l) = self.lost.take() {
            let ms = now.saturating_duration_since(l.since).as_millis() as u64;
            tracing::info!(loss = l.loss.name(), failed_tries = l.tries, ms, "a new renderer draws after the GPU reset");
        }
        self.probe = probe;
    }

    /// Making a renderer failed at `now`: when to try again.
    pub(crate) fn not_remade(&mut self, err: &anyhow::Error, now: Instant) -> Option<Instant> {
        let l = self.lost.as_mut()?;
        l.tries += 1;
        let wait = FIRST_WAIT.saturating_mul(1 << (l.tries - 1).min(16)).min(SLOWLY);
        l.next = now + wait;
        if l.tries == 1 || now.saturating_duration_since(l.told) >= TELL_EVERY {
            l.told = now;
            tracing::warn!(err = %format!("{err:#}"), tries = l.tries, wait_ms = wait.as_millis() as u64, "cannot make a renderer after the GPU reset yet");
        }
        Some(l.next)
    }

    /// A loss as the context would say it (tests of [`super::recover`]).
    #[cfg(test)]
    pub(crate) fn heard_for_test(&mut self, loss: Loss, now: Instant) {
        self.heard(loss, now);
    }

    /// The context is being recovered from a loss.
    #[cfg(test)]
    fn is_lost(&self) -> bool {
        self.lost.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ears;
    impl Probe for Ears {
        fn lost(&mut self, _: &mut GlesRenderer) -> Option<Loss> {
            None
        }
        fn hears(&self) -> bool {
            true
        }
    }

    #[test]
    fn a_lost_context_is_remade_at_once_and_draws_again() {
        let t0 = Instant::now();
        let mut w = Watch::new(Box::new(Ears));
        assert_eq!(w.now(t0), Now::Draw);
        w.heard(Loss::Guilty, t0);
        assert!(w.is_lost());
        assert_eq!(w.now(t0), Now::Remake, "no wait before the first try");
        w.remade(Box::new(Ears), t0 + Duration::from_millis(3));
        assert!(!w.is_lost());
        assert_eq!(w.now(t0), Now::Draw);
    }

    #[test]
    fn failed_tries_back_off_to_a_second_and_never_give_up() {
        // The issue (#998): a context lost to a reset was never made again,
        // and the screen stayed frozen. Now the tries go on until one works.
        let t0 = Instant::now();
        let mut w = Watch::new(Box::new(Ears));
        w.heard(Loss::Unknown, t0);
        let err = anyhow::anyhow!("EGL_BAD_ALLOC");
        let mut now = t0;
        let mut waits = Vec::new();
        for _ in 0..40 {
            assert_eq!(w.now(now), Now::Remake);
            let next = w.not_remade(&err, now).expect("a try is armed");
            assert_eq!(w.now(now), Now::Wait(next), "nothing drawn on a lost context meanwhile");
            waits.push((next - now).as_millis() as u64);
            now = next;
        }
        assert_eq!(&waits[..6], [50, 100, 200, 400, 800, 1000]);
        assert!(waits[6..].iter().all(|&ms| ms == 1000), "{waits:?}");
        assert!(w.is_lost());
        w.remade(Box::new(Ears), now);
        assert_eq!(w.now(now), Now::Draw);
    }

    #[test]
    fn a_failed_make_without_a_loss_arms_nothing() {
        let mut w = Watch::new(Box::new(Ears));
        assert_eq!(w.not_remade(&anyhow::anyhow!("x"), Instant::now()), None);
    }
}
