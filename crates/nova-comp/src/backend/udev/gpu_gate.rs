// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! On a virtual GPU a frame is on screen when its flip is done *and* the
//! GPU finished drawing it. vmwgfx tells the flip as soon as the host took
//! the commit, with no vblank behind it: live under VMware the "vblanks"
//! came 1.8–10 ms apart, NovaOS drew ~100 frames a second at 4K, and the
//! host's GPU finished each 0.6–1.2 s after it was queued — every motion
//! reached the screen that late. Here a flip is held while [`DEPTH`] frames
//! are on the host's GPU, and taken once one of them is done
//! (`draw::measure_gpu`): the host's queue stays that short, and the next
//! frame is drawn when it can be shown. Real hardware flips on its vblank,
//! after the GPU is done anyway: the gate stays open there.

/// Frames the host's GPU may hold at once. One was too few: even an empty
/// frame took ~8 ms there (VMware shows the guest at the host monitor's
/// refresh, 120 Hz here), and the next was drawn only after it, so frames
/// came at 60 a second. With two the next is drawn while the host waits for
/// its refresh; the queue, and what a motion waits, is two frames at most.
const DEPTH: u8 = 2;

#[derive(Debug, Default)]
pub(super) struct GpuGate {
    /// The GPU is a virtual machine's: the gate is used at all.
    on: bool,
    /// Queued frames whose fences have not signalled yet.
    in_flight: u8,
    /// The last frame's flip came while the host was full, and waits.
    held: bool,
}

impl GpuGate {
    pub fn new(on: bool) -> Self {
        Self { on, ..Self::default() }
    }

    /// A frame was queued whose fence will be waited for.
    pub fn queued(&mut self) {
        if self.on {
            self.in_flight = self.in_flight.saturating_add(1);
        }
    }

    /// The flip of the queued frame came: true to take it as shown now,
    /// false to hold it until the host has room ([`GpuGate::done`]).
    pub fn flipped(&mut self) -> bool {
        self.held = self.in_flight >= DEPTH;
        !self.held
    }

    /// The session paused and came back (another console, the game mode):
    /// the frames queued before are not waited for any more.
    pub fn reset(&mut self) {
        self.in_flight = 0;
        self.held = false;
    }

    /// The GPU finished a frame (or its fence cannot be waited for): true
    /// when a held flip is to be taken now.
    pub fn done(&mut self) -> bool {
        self.in_flight = self.in_flight.saturating_sub(1);
        if self.held && self.in_flight < DEPTH {
            self.held = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_hardware_takes_every_flip_at_once() {
        let mut g = GpuGate::new(false);
        for _ in 0..3 {
            g.queued();
            assert!(g.flipped());
        }
        assert!(!g.done(), "nothing was held");
    }

    #[test]
    fn the_next_frame_is_drawn_while_one_is_on_the_host() {
        let mut g = GpuGate::new(true);
        g.queued();
        assert!(g.flipped(), "one frame on the host: draw the next meanwhile");
    }

    #[test]
    fn a_second_frame_waits_until_the_first_is_done() {
        let mut g = GpuGate::new(true);
        g.queued();
        assert!(g.flipped());
        g.queued();
        assert!(!g.flipped(), "two on the host: held");
        assert!(g.done(), "the first done: taken");
        assert!(!g.done(), "once");
    }

    #[test]
    fn frames_done_before_their_flips_let_them_through() {
        let mut g = GpuGate::new(true);
        g.queued();
        g.queued();
        assert!(!g.done(), "no flip held yet");
        assert!(g.flipped(), "one left on the host");
    }

    #[test]
    fn a_pause_forgets_what_was_on_the_host() {
        let mut g = GpuGate::new(true);
        g.queued();
        g.queued();
        assert!(!g.flipped());
        g.reset();
        assert!(!g.done(), "an old fence after the pause releases nothing");
        g.queued();
        assert!(g.flipped(), "the first frame after it is taken at once");
    }

    #[test]
    fn a_frame_without_a_fence_is_not_held() {
        let mut g = GpuGate::new(true);
        assert!(g.flipped(), "nothing queued with a fence");
    }
}
