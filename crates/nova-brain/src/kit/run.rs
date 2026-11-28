// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Run numbers for the page's work that can be called off and asked for
//! again (#1593): each run gets a number of its own, every message of it
//! carries the number, and a message of any run but the live one is the
//! end of one called off — let go, never taken for the new run's. A name
//! (the program, the service) tells two runs of the same thing apart no more.

/// One run's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Run(u64);

/// Numbers the runs of one kind of work and knows which one is live.
#[derive(Debug, Default)]
pub(crate) struct Runs {
    last: u64,
    live: Option<Run>,
}

impl Runs {
    /// A new run, live from now: any run before it is no longer.
    pub(crate) fn start(&mut self) -> Run {
        self.last += 1;
        self.live = Some(Run(self.last));
        Run(self.last)
    }

    /// The live run is called off or ended: none is live.
    pub(crate) fn end(&mut self) {
        self.live = None;
    }

    /// Whether `run` is the live one: its messages are news.
    pub(crate) fn is_live(&self, run: Run) -> bool {
        self.live == Some(run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_live_run_is_news() {
        let mut runs = Runs::default();
        let first = runs.start();
        assert!(runs.is_live(first));
        runs.end();
        assert!(!runs.is_live(first), "called off");
        let second = runs.start();
        assert!(!runs.is_live(first) && runs.is_live(second), "the old one stays out of the new one");
    }
}
