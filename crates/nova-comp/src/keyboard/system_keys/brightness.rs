// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The brightness keys: a step of the monitors' brightness over DDC/CI
//! (`nova-sysd`), or of NovaOS's own dimming when no monitor answers it. The
//! first key after NovaOS starts waits for the service to find out which.

use crate::{chrome::hud::HudKind, state::NovaState};
use nova_system::{Change, Part};
use std::time::{Duration, Instant};

/// NovaOS's own dimming goes no darker by the keys: a black screen would
/// hide the way back.
const SOFT_MIN: u8 = 5;
/// Steps that waited this long for the service are dropped, as the
/// indicator gives up on them.
const WAIT: Duration = Duration::from_secs(4);

/// `v` moved by `step`, kept between `min` and 100.
fn stepped(v: u8, step: i16, min: u8) -> u8 {
    (i16::from(v) + step).clamp(i16::from(min), 100) as u8
}

/// Brightness keys pressed before the service said who dims, added up,
/// and when the last one was.
#[derive(Default)]
pub struct BrightnessWait(Option<(i16, Instant)>);

impl BrightnessWait {
    /// One more key waits; steps that waited too long are dropped first.
    fn add(&mut self, step: i16) {
        let waited = self.pending().unwrap_or(0);
        self.0 = Some((waited + step, Instant::now()));
    }

    /// The steps waiting, added up; ones that waited [`WAIT`] are dropped.
    fn pending(&mut self) -> Option<i16> {
        match self.0 {
            Some((step, since)) if since.elapsed() < WAIT => Some(step),
            _ => {
                self.0 = None;
                None
            }
        }
    }

    /// The steps were made.
    fn done(&mut self) {
        self.0 = None;
    }
}

impl NovaState {
    /// A brightness key: `step` percent up or down.
    pub(super) fn brightness_key(&mut self, step: i8) {
        if !self.brightness_step(i16::from(step)) {
            self.system.brightness_wait().add(i16::from(step));
            self.system_want();
        }
        self.hud(HudKind::Brightness);
    }

    /// Makes `step`; false while it is not known who dims.
    fn brightness_step(&mut self, step: i16) -> bool {
        let state = self.system.state();
        let to = match &state.brightness {
            Part::Ready(b) => stepped(b.percent, step, 0),
            // `system_set` dims NovaOS itself while no monitor answers.
            Part::Missing => stepped(self.settings.soft_brightness(), step, SOFT_MIN),
            Part::Unknown => return false,
        };
        self.system_set(Change::Brightness(to));
        true
    }

    /// The service told something: brightness keys that waited for it are made.
    pub(crate) fn brightness_heard(&mut self) {
        let Some(step) = self.system.brightness_wait().pending() else { return };
        if self.brightness_step(step) {
            self.system.brightness_wait().done();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_stay_in_range_and_never_black_out_the_soft_dimming() {
        assert_eq!(stepped(50, 5, 0), 55);
        assert_eq!(stepped(98, 5, 0), 100);
        assert_eq!(stepped(3, -5, 0), 0, "a monitor goes to its least");
        assert_eq!(stepped(8, -5, SOFT_MIN), 5, "NovaOS's dimming stops short of black");
        assert_eq!(stepped(60, -15, SOFT_MIN), 45, "keys pressed while it waited add up");
    }

    #[test]
    fn waiting_steps_add_up_and_expire() {
        let mut wait = BrightnessWait::default();
        wait.add(5);
        wait.add(-15);
        assert_eq!(wait.pending(), Some(-10));
        wait.done();
        assert_eq!(wait.pending(), None);
        let Some(long_ago) = Instant::now().checked_sub(WAIT) else { return };
        wait.0 = Some((5, long_ago));
        assert_eq!(wait.pending(), None, "a step that waited too long is dropped");
        wait.0 = Some((5, long_ago));
        wait.add(5);
        assert_eq!(wait.pending(), Some(5), "not added to an expired one");
    }
}
