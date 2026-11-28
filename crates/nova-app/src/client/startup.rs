// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The start's timeline: when each step from the process's start to the
//! window's first frame ended, logged once as one line ("start timeline")
//! so a slow start says which step was slow. Costs a few `Instant::now`
//! calls, once per process.

use std::time::{Duration, Instant};

/// The steps of a start, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Another window of the app took the launch, or this one is the first.
    Instance,
    /// The socket is connected.
    Connected,
    /// The globals are listed and bound (one roundtrip).
    Globals,
    /// The design tokens and the user's settings are read.
    Look,
    /// The app made its state (it may read its folder or file here).
    App,
    /// The window is asked for (committed without a buffer).
    Window,
    /// The compositor's first configure came: the size is known.
    Configured,
    /// The first frame is laid out and its text and icons rasterized, on
    /// the CPU, while EGL may still be coming up.
    Ahead,
    /// EGL (waited for) and the shaders are ready.
    Gl,
    /// The first frame is drawn and handed to the compositor.
    Shown,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Step::Instance => "instance",
            Step::Connected => "connect",
            Step::Globals => "globals",
            Step::Look => "look",
            Step::App => "app",
            Step::Window => "window",
            Step::Configured => "configure",
            Step::Ahead => "ahead",
            Step::Gl => "gl",
            Step::Shown => "draw",
        }
    }
}

/// When each step of the start ended, until the first frame.
pub(crate) struct Timeline {
    started: Instant,
    marks: Vec<(Step, Instant)>,
    done: bool,
}

impl Timeline {
    pub(crate) fn new(started: Instant) -> Self {
        Self { started, marks: Vec::with_capacity(10), done: false }
    }

    /// `step` just ended. A step marked again (EGL made again) keeps its first time.
    pub(crate) fn mark(&mut self, step: Step) {
        self.mark_at(step, Instant::now());
    }

    fn mark_at(&mut self, step: Step, at: Instant) {
        if !self.done && !self.marks.iter().any(|&(s, _)| s == step) {
            self.marks.push((step, at));
        }
    }

    pub(crate) fn since_start(&self) -> Duration {
        self.started.elapsed()
    }

    /// The first frame is shown: the line with each step's own time, once.
    pub(crate) fn finish(&mut self) -> Option<String> {
        if self.done {
            return None;
        }
        self.mark(Step::Shown);
        self.done = true;
        Some(self.line())
    }

    /// "instance 0.3 connect 0.4 … draw 3.1 = 61.2 ms": each step's time
    /// since the step before it, then the total.
    fn line(&self) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let mut last = self.started;
        let mut out = String::new();
        for &(step, at) in &self.marks {
            out.push_str(&format!("{} {:.1} ", step.name(), ms(at.saturating_duration_since(last))));
            last = last.max(at);
        }
        out.push_str(&format!("= {:.1} ms", ms(last.saturating_duration_since(self.started))));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_counts_from_the_one_before() {
        let t0 = Instant::now();
        let mut t = Timeline::new(t0);
        t.mark_at(Step::Connected, t0 + Duration::from_millis(2));
        t.mark_at(Step::Globals, t0 + Duration::from_millis(5));
        t.mark_at(Step::Connected, t0 + Duration::from_millis(9));
        assert_eq!(t.line(), "connect 2.0 globals 3.0 = 5.0 ms", "a step marked twice keeps its first time");
    }

    #[test]
    fn the_line_comes_once() {
        let mut t = Timeline::new(Instant::now());
        assert!(t.finish().is_some_and(|l| l.starts_with("draw ")));
        assert!(t.finish().is_none(), "later frames log nothing");
        t.mark(Step::Gl);
        assert_eq!(t.marks.len(), 1, "nothing is marked after the first frame");
    }
}
