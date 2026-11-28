// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a probe of the monitors runs, and whether another must follow
//! it. One probe at a time: a hotplug that comes while one runs asks for
//! one more after it, so the last state of the connectors is the one seen.
//! A probe that ends without an answer (its thread died) ends all the
//! same: the next hotplug probes again instead of waiting for it for good.

/// The probes of one GPU.
#[derive(Debug, Default)]
pub(super) struct Probing {
    running: bool,
    again: bool,
}

impl Probing {
    /// A probe is wanted: whether to start one now. While one runs, it is
    /// noted that another must follow.
    pub(super) fn begin(&mut self) -> bool {
        if self.running {
            self.again = true;
            return false;
        }
        self.running = true;
        true
    }

    /// The running probe ended, with an answer or without: whether another
    /// was asked for meanwhile.
    pub(super) fn end(&mut self) -> bool {
        self.running = false;
        std::mem::take(&mut self.again)
    }
}

/// One probe's end, seen once: its answer, or its channel closing without
/// one. The channel also closes after an answer (the worker is done), and
/// by then the next probe may be running: that close ends nothing.
#[derive(Debug, Default)]
pub(super) struct Once(bool);

impl Once {
    /// Whether this is the probe's end (the first of the two events).
    pub(super) fn first(&mut self) -> bool {
        !std::mem::replace(&mut self.0, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hotplug_during_a_probe_probes_once_more() {
        let mut p = Probing::default();
        assert!(p.begin());
        assert!(!p.begin() && !p.begin(), "one at a time");
        assert!(p.end(), "and one more for the hotplugs that came meanwhile");
        assert!(p.begin());
        assert!(!p.end());
    }

    #[test]
    fn a_probe_that_died_does_not_hold_the_next_one() {
        // #936: the worker's channel closed without an answer, the flag
        // stayed up, and no monitor plugged in afterwards was ever lit.
        let mut p = Probing::default();
        let mut this = Once::default();
        assert!(p.begin());
        // The channel closes with nothing sent: that is this probe's end.
        assert!(this.first());
        p.end();
        assert!(p.begin(), "the next hotplug probes again");
        // A probe that answered: its channel closes too, while the next runs.
        let mut answered = Once::default();
        assert!(answered.first());
        p.end();
        assert!(p.begin());
        assert!(!answered.first(), "the close after an answer ends nothing");
    }
}
