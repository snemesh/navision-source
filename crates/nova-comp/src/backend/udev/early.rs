// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Early frame callbacks on a monitor (the choice taken for good in stage 6,
//! `docs/FRAME-PACING.md` 5i, 6e): after its vblank only settles the last frame (`Moment::Settle`),
//! each fast surface hears its own lead before the next late draw
//! (`Moment::Early`, [`crate::frame::clock::client_time`]) — on timers of
//! that vblank, at once when that frame is not drawn late. They then
//! draw with the input that came meanwhile (`docs/FRAME-PACING.md`, 5g, 5i).

use super::{draw, Udev};
use crate::{
    frame::clock::pace::{self, Pace},
    state::NovaState,
};
use smithay::{
    backend::drm::DrmNode,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        drm::control::crtc,
    },
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

/// The vblank of `crtc`'s frame was settled at `now`: its fast surfaces
/// hear early, each its own lead before the late draw
/// ([`crate::frame::clock::client_time`]), on timers or at once.
pub(super) fn arm(data: &Rc<RefCell<Udev>>, state: &mut NovaState, node: DrmNode, crtc: crtc::Handle, now: Instant) {
    let draw = {
        let d = data.borrow();
        let Some(head) = d.heads.iter().find(|h| h.gpu == node && h.crtc == crtc) else { return };
        soonest_draw(&head.pace, head.frame.last_vblank.unwrap_or(now), head.frame.interval, draw::variable(head), now)
    };
    // Not drawn late: everyone that waits hears now, as on the vblank.
    hear(data, state, node, crtc, draw.unwrap_or(now));
}

/// The soonest the next frame on a monitor may be drawn, after its vblank
/// at `shown`: a plan held already, or the late draw by the monitor's
/// budget, whatever work comes. `None` when a frame would be drawn at once
/// (its budget capped): then fast surfaces hear now, as on the vblank, and
/// the clients' window after it holds the draw back.
///
/// Counted from a cheaper frame's budget, a frame drawn sooner left a
/// quick client without its callback before it: when the scene's frames
/// took 7–19 ms by journals of their own, the Dock's frames were drawn a
/// millisecond after the vblank, and the probe made every other one (live
/// 2026-10-28: 65,6 fps, 45 % missed; 119,9 on the vblank).
fn soonest_draw(pace: &Pace, shown: Instant, interval: Duration, variable: bool, now: Instant) -> Option<Instant> {
    let late = match pace.budget() {
        Some(budget) => Some(pace::early_at(shown, interval, Some(budget), variable, Duration::ZERO, now)?),
        None => None,
    };
    let soonest = match (pace.held().map(|h| h.render_at), late) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    soonest.filter(|&at| at > now)
}

/// The early moment of `crtc` for a late draw at `draw`: the surfaces due
/// by now hear, out at once, and a timer waits for the next one due.
fn hear(data: &Rc<RefCell<Udev>>, state: &mut NovaState, node: DrmNode, crtc: crtc::Handle, draw: Instant) {
    let now = Instant::now();
    let (output, time) = {
        let d = data.borrow();
        // The monitor may have gone since.
        let Some(head) = d.heads.iter().find(|h| h.gpu == node && h.crtc == crtc) else { return };
        (head.output.clone(), draw::client_time(head, state.start, now))
    };
    let (heard, next) = state.send_early_frames(&output, time, draw, now);
    let _ = state.dh.flush_clients();
    if let Some(stats) = state.frame.profile_mut() {
        stats.pace_mut().heard(heard);
    }
    let Some(next) = next else { return };
    let timer_data = data.clone();
    let armed = state.loop_handle.insert_source(Timer::from_deadline(next), move |_, _, state| {
        hear(&timer_data, state, node, crtc, draw);
        TimeoutAction::Drop
    });
    if let Err(err) = armed {
        // Without the timer the rest hear now: no later than on the vblank.
        tracing::warn!(error = %err.error, "cannot wait for the early callbacks");
        let _ = state.send_early_frames(&output, time, draw, draw);
        let _ = state.dh.flush_clients();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::clock::heed::{Heed, Moment};

    const P: Duration = Duration::from_nanos(8_333_333);
    const MS: Duration = Duration::from_millis(1);

    /// Whether a surface's early timer waits for it, at the vblank.
    type TimerRule = fn(&Heed, bool) -> bool;

    /// A monitor whose content frames take 1 ms and whose scene frames
    /// take `scene`, learnt over fifteen seconds of both.
    fn learnt(t0: Instant, scene: Duration) -> Pace {
        let mut pace = Pace::default();
        for i in 0..1800 {
            let took = if i % 2 == 0 { MS } else { scene };
            pace.predict.teach(took, t0 + P * i);
        }
        pace
    }

    /// Frames of a client that answers each callback in 0.2 ms, with a
    /// lead of 0.7 ms, while the shell's scene frames take 6 ms, each a
    /// period: drawn soon after the vblank, before the late draw a content
    /// frame would have. `deadline`: when the client hears early after a
    /// vblank; `timer`: whether its early timer waits for it, as at the
    /// vblank. How many periods showed a new frame of it.
    fn shown_beside_heavy_scenes(periods: u32, deadline: impl Fn(&Pace, Instant, Instant) -> Option<Instant>, timer: TimerRule) -> u32 {
        let (took, lead, scene) = (MS / 5, MS * 7 / 10, 6 * MS);
        let t0 = Instant::now();
        let mut pace = learnt(t0, scene);
        let (mut heed, mut commit, mut drawn, mut frames) = (Heed::default(), t0 + P * 1809, false, 0);
        for k in 1810..1810 + periods {
            let v = t0 + P * k;
            assert!(!heed.hears(Moment::Settle, commit <= v));
            pace.called(v);
            let early = deadline(&pace, v, v).map_or(v, |d| d.checked_sub(lead).unwrap_or(v).max(v));
            let plan = pace.plan(Some(v), P, false, v);
            let draw = plan.render_at;
            // As [`arm`]: due now, it hears now; later, a timer waits for it.
            let timed = early == v || timer(&heed, commit <= v);
            let mut moments = vec![(draw, Moment::Drawn { late: plan.late })];
            if timed {
                moments.push((early, Moment::Early));
            }
            moments.sort_by_key(|m| m.0);
            for (at, moment) in moments {
                if matches!(moment, Moment::Drawn { .. }) {
                    if commit <= at && !drawn {
                        (drawn, frames) = (true, frames + 1);
                    }
                    let n = pace.queued(plan);
                    pace.ready(n, at + scene);
                    pace.learn(n, scene, at + scene);
                }
                if heed.hears(moment, commit <= at) {
                    (commit, drawn) = (at + took, false);
                }
            }
        }
        frames
    }

    #[test]
    fn beside_heavy_scenes_a_quick_client_still_makes_every_vblank() {
        let periods = 120;
        let soonest = |pace: &Pace, v, now| soonest_draw(pace, v, P, false, now);
        let (any, taken): (TimerRule, TimerRule) = (Heed::may_hear_early, Heed::hears_early);
        let shown = shown_beside_heavy_scenes(periods, soonest, any);
        assert!(shown >= periods - 1, "a frame a period: {shown} of {periods}");
        // The timer that waits only for a taken commit holds it too.
        assert!(shown_beside_heavy_scenes(periods, soonest, taken) >= periods - 1);
    }

    #[test]
    fn the_soonest_draw_is_the_budget_before_the_vblank() {
        let t0 = Instant::now();
        let mut pace = learnt(t0, 3 * MS);
        let v = t0 + P * 1800;
        let at = soonest_draw(&pace, v, P, false, v).expect("drawn late");
        assert_eq!(at, v + P - pace.budget().unwrap(), "the budget before the vblank");
        for i in 0..30 {
            pace.predict.teach(18 * MS, v + P * i);
        }
        // Frames longer than a period: the budget capped, the draw the clients' window after the vblank.
        assert_eq!(soonest_draw(&pace, v, P, false, v), Some(v + pace::CLIENT_WINDOW));
    }
}
