// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre live on a clock: its [`ControlMotion`], the tick that
//! last stepped it and whether it is on its way out, with where its keyboard
//! ring and its sheet head for what it shows ([`targets`]). Pure: NovaOS's
//! compositor (`chrome/control/`) and a Remote Navision client, which draws
//! the control centre itself, run the same one, each on its own clock.

use super::*;
use std::time::Instant;

/// A tick longer than this steps the motion only this far: a frame that
/// came late (a busy machine, a client window hidden for a while) does not
/// jump the springs past their path. The compositor's own clamp, moved here.
const MAX_STEP: f32 = 0.1;

/// The control centre's motion as it runs on a clock.
pub struct ControlLive {
    motion: ControlMotion,
    /// The tick that last stepped it.
    last: Option<Instant>,
    /// Closed: drawn on its way back into the pill, taking nothing.
    closing: bool,
}

impl ControlLive {
    /// Opening now: out of the `pill` into the `panel`; dissolving in
    /// place without `animate` (Settings' «Меньше движения»).
    pub fn opening(pill: RectF, panel: RectF, animate: bool) -> Self {
        let motion = if animate { ControlMotion::opening(pill, panel) } else { ControlMotion::still(panel) };
        Self { motion, last: None, closing: false }
    }

    /// Open and at rest at `panel` at once: what a compositor keeps while
    /// a Remote Navision client draws the motion itself.
    pub fn rest(panel: RectF) -> Self {
        Self { motion: ControlMotion::rest(panel), last: None, closing: false }
    }

    /// Opened again on its way out: it turns back from where it is.
    pub fn reopen(&mut self, panel: RectF) {
        self.motion.reopen(panel);
        self.closing = false;
    }

    /// Back into the `pill`; dissolving where it stands with less motion.
    pub fn close(&mut self, pill: RectF) {
        self.closing = true;
        self.motion.close(pill);
    }

    /// The sheet of `kind` grows out of its `tile` to `to`; at once without `animate`.
    pub fn open_sheet(&mut self, kind: ControlSheet, tile: RectF, to: RectF, animate: bool) {
        self.motion.open_sheet(kind, if animate { tile } else { to }, to);
        if !animate {
            self.motion.step(10.0);
        }
    }

    /// The open sheet turns into another of its tile's, in its place
    /// ([`ControlMotion::switch_sheet`]); `false` if none such is open.
    pub fn switch_sheet(&mut self, kind: ControlSheet) -> bool {
        self.motion.switch_sheet(kind)
    }

    /// The sheet goes back into its tile; at once without `animate`.
    pub fn close_sheet(&mut self, animate: bool) {
        self.motion.close_sheet();
        if !animate {
            self.motion.step(10.0);
        }
    }

    /// Move to `now`, the ring heading for `ring` and an open sheet for
    /// `sheet` ([`targets`]). Returns whether it still moves: once it is
    /// [`gone`](Self::gone) nothing of it is drawn, so nothing moves, though
    /// its shape's spring into the pill may not have settled yet (its fade
    /// ends first).
    pub fn tick(&mut self, now: Instant, (ring, sheet): (Option<(RectF, f32)>, Option<RectF>)) -> bool {
        let dt = nova_anim::clock::since(self.last, now);
        self.last = Some(now);
        self.motion.ring_to(ring);
        if let Some(to) = sheet {
            self.motion.sheet_to(to);
        }
        self.motion.step(dt.min(MAX_STEP)) && !self.gone()
    }

    /// Closed and faded away: nothing of it is drawn any more.
    pub fn gone(&self) -> bool {
        self.closing && self.motion.finished()
    }

    pub fn is_open(&self) -> bool {
        !self.closing
    }

    pub fn motion(&self) -> &ControlMotion {
        &self.motion
    }
}

/// Where the keyboard ring and the sheet of `view` head in `panel`: the
/// ring for its tile or control while no sheet is open, the sheet for the
/// height of its rows.
pub fn targets(panel: RectF, view: &ControlView) -> (Option<(RectF, f32)>, Option<RectF>) {
    let ring = match (view.ring, view.sheet) {
        (Some(r), None) => Some(Layout::new(panel).ring_rect(r)),
        _ => None,
    };
    (ring, view.sheet.map(|s| sheet_rect(panel, s.kind, view)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PILL: RectF = RectF { x: 1000.0, y: 8.0, w: 240.0, h: 34.0 };
    const PANEL: RectF = RectF { x: 740.0, y: 52.0, w: cc::W, h: cc::H };

    fn run(live: &mut ControlLive, from: Instant, secs: f32) -> (Instant, bool) {
        let mut now = from;
        let mut moving = true;
        for _ in 0..(secs * 120.0) as usize {
            now += std::time::Duration::from_micros(8_333);
            moving = live.tick(now, (None, None));
        }
        (now, moving)
    }

    #[test]
    fn it_opens_settles_and_closes_away() {
        let t0 = Instant::now();
        let mut live = ControlLive::opening(PILL, PANEL, true);
        assert!(live.tick(t0, (None, None)), "the first tick sets off");
        assert_ne!(live.motion().pose().panel, PANEL, "it starts as the pill");
        let (t1, moving) = run(&mut live, t0, 2.0);
        assert!(!moving, "at rest after its motion: nothing ticks");
        assert_eq!(live.motion().pose().panel, PANEL);
        live.close(PILL);
        assert!(!live.is_open() && !live.gone());
        run(&mut live, t1, 2.0);
        assert!(live.gone(), "back in the pill and faded");
    }

    #[test]
    fn gone_is_still_not_moving() {
        // Its fade ends (0.27 s) before the shape's spring into the pill
        // settles: the tick it goes in must say nothing moves, or the
        // compositor, which lets it go then and ticks it no more, keeps
        // waking at every vblank and agents' wait_settled never settles (#769).
        let t0 = Instant::now();
        let mut live = ControlLive::opening(PILL, PANEL, true);
        live.tick(t0, (None, None));
        let (t1, _) = run(&mut live, t0, 2.0);
        live.close(PILL);
        let mut now = t1;
        let mut ticks = 0;
        while !live.gone() {
            now += std::time::Duration::from_micros(8_333);
            let moving = live.tick(now, (None, None));
            ticks += 1;
            assert!(ticks < 240, "it goes within two seconds");
            if live.gone() {
                assert!(!moving, "gone, it moves no more");
            } else {
                assert!(moving, "on its way out it moves");
            }
        }
    }

    #[test]
    fn a_late_tick_steps_no_further_than_a_short_one() {
        let t0 = Instant::now();
        let (mut late, mut short) = (ControlLive::opening(PILL, PANEL, true), ControlLive::opening(PILL, PANEL, true));
        late.tick(t0, (None, None));
        short.tick(t0, (None, None));
        late.tick(t0 + std::time::Duration::from_secs(5), (None, None));
        short.tick(t0 + std::time::Duration::from_millis(100), (None, None));
        assert_eq!(late.motion().pose(), short.motion().pose());
    }

    #[test]
    fn with_less_motion_a_sheet_is_there_at_once() {
        let t0 = Instant::now();
        let mut live = ControlLive::opening(PILL, PANEL, false);
        let tile = Layout::new(PANEL).tile(ControlTile::Network);
        let to = RectF::new(PANEL.x + cc::PAD, PANEL.y + cc::PAD, cc::W - 2.0 * cc::PAD, 200.0);
        live.open_sheet(ControlSheet::Wifi, tile, to, false);
        live.tick(t0, (None, Some(to)));
        assert_eq!(live.motion().pose().sheet.map(|s| s.rect), Some(to));
    }
}
