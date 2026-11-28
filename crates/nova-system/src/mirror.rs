// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the compositor shows of the system: the service's last word, with the
//! changes asked of it and not yet made laid over it, so that a slider follows
//! the pointer at once and never jumps back to a value it already left.

use crate::state::{Change, SystemState};

#[derive(Debug, Default)]
pub struct Mirror {
    /// What the service last said.
    reported: SystemState,
    /// Changes asked and not yet made, oldest first.
    pending: Vec<(u64, Change)>,
    /// `reported` with `pending` made.
    shown: SystemState,
}

impl Mirror {
    pub fn state(&self) -> &SystemState {
        &self.shown
    }

    /// A change was asked: it shows at once. True when what is shown changed.
    pub fn ask(&mut self, id: u64, change: Change) -> bool {
        self.pending.push((id, change.clamped()));
        self.recompute()
    }

    /// The service said how things are. True when what is shown changed.
    pub fn reported(&mut self, state: SystemState) -> bool {
        self.reported = state;
        self.recompute()
    }

    /// Change `id` is made (or failed): the service's word stands for it now.
    pub fn applied(&mut self, id: u64) -> bool {
        self.pending.retain(|(i, _)| *i != id);
        self.recompute()
    }

    /// The service is gone: nothing asked will be made. Returns the ids
    /// that were waiting.
    pub fn lost(&mut self) -> Vec<u64> {
        let ids = self.pending.drain(..).map(|(id, _)| id).collect();
        self.recompute();
        ids
    }

    fn recompute(&mut self) -> bool {
        let mut shown = self.reported.clone();
        for (_, change) in &self.pending {
            shown.apply(change.clone());
        }
        let changed = shown != self.shown;
        self.shown = shown;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Part, Sound};

    fn volume(state: &SystemState) -> u8 {
        state.sound.ready().unwrap().volume
    }

    fn sound(v: u8) -> SystemState {
        SystemState { sound: Part::Ready(Sound { volume: v, muted: false, output: "Out".into(), ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn a_drag_never_jumps_back_to_a_value_it_left() {
        let mut m = Mirror::default();
        assert!(m.reported(sound(40)));
        assert!(m.ask(1, Change::Volume(45)));
        assert!(m.ask(2, Change::Volume(50)));
        assert_eq!(volume(m.state()), 50);
        // The service made 45 and says so while 50 is still on its way.
        assert!(!m.reported(sound(45)), "nothing moves");
        assert!(!m.applied(1));
        assert_eq!(volume(m.state()), 50);
        m.reported(sound(50));
        m.applied(2);
        assert_eq!(volume(m.state()), 50);
    }

    #[test]
    fn a_failed_change_falls_back_to_the_system() {
        let mut m = Mirror::default();
        m.reported(sound(40));
        m.ask(1, Change::Volume(90));
        assert!(m.applied(1), "made or not, the service's word stands");
        assert_eq!(volume(m.state()), 40);
    }

    #[test]
    fn a_lost_service_returns_what_waited() {
        let mut m = Mirror::default();
        m.reported(sound(40));
        m.ask(4, Change::Volume(70));
        m.ask(5, Change::Muted(true));
        assert_eq!(m.lost(), vec![4, 5]);
        assert_eq!(m.state(), &sound(40), "the last known state stays shown");
    }
}
