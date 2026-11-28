// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A page flip the kernel never answers. A monitor draws its next frame
//! when the flip of the one before came back; if that event is lost — the
//! machine slept with a flip in flight (logind pauses no session for a
//! sleep), the GPU was reset, a driver dropped it — the monitor waited for
//! good: the pointer moved on its plane over a picture that stood still.
//! After a console switch [`super::resumed`] gives such a flip up (#994);
//! this does the same for one that is overdue with no switch at all.
//!
//! One timer ([`super::watch_flips`]), armed when a frame is queued and none is armed: at its time
//! every monitor whose flip is overdue gives it up and draws again, and the
//! timer is armed anew only while a flip is still awaited. Nothing ticks
//! while the screen rests.

use super::Head;
use std::time::{Duration, Instant};

/// How long a queued flip is waited for. Why: without its event the
/// monitor never draws again, and nothing else brings it back. What it
/// cuts: nothing that works — a flip comes within a refresh period (at
/// most 42 ms at 24 Hz), a GPU busy with a heavy frame within a few; two
/// seconds is fifty times that, and a kernel that is merely slow answers
/// the retry with EBUSY, which waits again (`frame/clock/failed.rs`).
/// Who sees it: the log, with how long was waited; the user sees the
/// screen come back instead of standing still.
pub(super) const FLIP_WAIT: Duration = Duration::from_secs(2);

/// How long the flip queued at `at` has been waited for, if it is overdue.
pub(super) fn overdue(at: Option<Instant>, now: Instant) -> Option<Duration> {
    at.map(|at| now.saturating_duration_since(at)).filter(|waited| *waited >= FLIP_WAIT)
}

/// The monitor's queued flip is not awaited any more: it counts as shown,
/// and the next frame is drawn whole. Smithay still awaits the flip
/// otherwise, and would only put the next frame behind it.
pub(super) fn give_up(head: &mut Head) {
    match head.surface.frame_submitted() {
        Ok(Some(_)) => tracing::info!(output = %head.output.name(), "a queued flip did not come back: given up"),
        Ok(None) => {}
        Err(err) => tracing::warn!(?err, output = %head.output.name(), "frame submit for a flip given up"),
    }
    head.flip_at = None;
    head.frame.pending = false;
    head.frame.unflipped = None;
    head.frame.dirty = true;
    head.pace.release();
    // Frames of before are no longer awaited.
    head.gpu_gate.reset();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_flip_long_overdue_is_given_up() {
        let t0 = Instant::now();
        assert_eq!(overdue(None, t0), None, "nothing queued");
        assert_eq!(overdue(Some(t0), t0 + Duration::from_millis(42)), None, "a period at 24 Hz");
        assert_eq!(overdue(Some(t0), t0 + Duration::from_millis(1999)), None);
        assert_eq!(overdue(Some(t0), t0 + Duration::from_secs(3)), Some(Duration::from_secs(3)));
    }
}
