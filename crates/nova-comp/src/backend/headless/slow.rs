// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `NOVA_SLOW_FRAMES=MSxN`, for checks only (`scripts/check-quality`): the
//! first N frames drawn each take MS ms longer, as on a GPU too slow for
//! its monitor, and then the load is gone. A check sees the look step down
//! while frames miss and back up once they land on time, on any machine.
//! The wait is a sleep on the loop's own thread on purpose: a slow GPU
//! holds the frame there too.

use std::time::Duration;

/// How much longer frames take, and for how many more.
#[derive(Debug, Default)]
pub(in crate::backend::headless) struct Slow {
    by: Duration,
    left: u64,
}

impl Slow {
    pub fn from_env() -> Self {
        std::env::var("NOVA_SLOW_FRAMES").ok().and_then(|v| Self::parse(&v)).unwrap_or_default()
    }

    fn parse(text: &str) -> Option<Self> {
        let (ms, n) = text.split_once('x')?;
        let slow = Self { by: Duration::from_millis(ms.trim().parse().ok()?), left: n.trim().parse().ok()? };
        tracing::info!(ms = slow.by.as_millis() as u64, frames = slow.left, "NOVA_SLOW_FRAMES: frames drawn slowly, for a check");
        Some(slow)
    }

    /// A frame is being drawn: slowed while any are left to slow.
    pub fn frame(&mut self) {
        if self.left > 0 {
            self.left -= 1;
            std::thread::sleep(self.by);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_many_frames_so_much_slower() {
        let mut slow = Slow::parse("2x3").unwrap();
        assert_eq!((slow.by, slow.left), (Duration::from_millis(2), 3));
        (0..5).for_each(|_| slow.frame());
        assert_eq!(slow.left, 0, "then the load is gone");
        assert!(Slow::parse("fast").is_none());
        assert!(Slow::parse("20x").is_none());
    }
}
