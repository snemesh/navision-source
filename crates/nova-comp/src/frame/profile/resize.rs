// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What resizing windows did over a period ([`crate::windows::resize`]): the
//! configures with a new size sent, held back while one was in flight and
//! dropped for a newer one, how long clients took to answer them, the
//! commits drawn before the size last asked, and the framed windows drawn
//! in a frame that was not the size of their content.

use crate::windows::resize::Counts;
use std::fmt;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ResizeStats(Counts);

impl ResizeStats {
    pub fn add(&mut self, c: Counts) {
        let s = &mut self.0;
        s.sent = s.sent.saturating_add(c.sent);
        s.held = s.held.saturating_add(c.held);
        s.dropped = s.dropped.saturating_add(c.dropped);
        s.stale = s.stale.saturating_add(c.stale);
        s.answered = s.answered.saturating_add(c.answered);
        s.answer_total = s.answer_total.saturating_add(c.answer_total);
        s.answer_max = s.answer_max.max(c.answer_max);
        s.drawn = s.drawn.saturating_add(c.drawn);
        s.misfit = s.misfit.saturating_add(c.misfit);
    }
}

impl fmt::Display for ResizeStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = &self.0;
        let avg = if s.answered == 0 { 0.0 } else { s.answer_total.as_secs_f64() * 1000.0 / f64::from(s.answered) };
        write!(
            f,
            "resize configures {} (held {}, dropped {}), answered {} avg {:.2} max {:.2} ms, stale commits {}, frames off content {} of {}",
            s.sent,
            s.held,
            s.dropped,
            s.answered,
            avg,
            s.answer_max.as_secs_f64() * 1000.0,
            s.stale,
            s.misfit,
            s.drawn,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn periods_add_up_and_read_as_a_line() {
        let ms = Duration::from_millis(1);
        let mut r = ResizeStats::default();
        r.add(Counts { sent: 2, held: 3, dropped: 1, answered: 2, answer_total: 6 * ms, answer_max: 4 * ms, drawn: 10, ..Counts::default() });
        r.add(Counts { sent: 1, answered: 1, answer_total: 3 * ms, answer_max: 3 * ms, stale: 1, drawn: 5, misfit: 1, ..Counts::default() });
        assert_eq!(
            r.to_string(),
            "resize configures 3 (held 3, dropped 1), answered 3 avg 3.00 max 4.00 ms, stale commits 1, frames off content 1 of 15"
        );
    }
}
