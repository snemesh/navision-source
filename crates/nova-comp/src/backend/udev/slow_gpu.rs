// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A GPU made slow for a check (`scripts/check-gpu-wait`): with
//! `NOVA_TEST_GPU_SLOW=OUTPUT:MS[,OUTPUT:MS…]` every frame of that monitor
//! waits for its GPU work (as on a driver that cannot hand the kernel a
//! fence: [`super::ready`]) and that work takes `MS` more. vkms on llvmpipe
//! draws a frame in a few milliseconds, a busy or a hung GPU takes tens or
//! seconds: this is how a check sees what such a wait costs the other
//! monitors, input and clients. Unset, nothing changes.

use std::{sync::OnceLock, time::Duration};

/// The variable a check sets.
const VAR: &str = "NOVA_TEST_GPU_SLOW";

/// How much slower `output`'s GPU is made, if a check asked.
pub(super) fn of(output: &str) -> Option<Duration> {
    static SLOW: OnceLock<Vec<(String, Duration)>> = OnceLock::new();
    let slow = SLOW.get_or_init(|| {
        let asked = std::env::var(VAR).unwrap_or_default();
        let slow = parse(&asked);
        if !slow.is_empty() {
            tracing::warn!(?slow, "{VAR}: GPUs made slow for a check");
        }
        slow
    });
    slow.iter().find(|(name, _)| name == output).map(|(_, d)| *d)
}

/// `OUTPUT:MS` pairs, comma-separated; what does not read so is left out.
fn parse(s: &str) -> Vec<(String, Duration)> {
    s.split(',')
        .filter_map(|pair| {
            let (name, ms) = pair.trim().rsplit_once(':')?;
            let ms: u64 = ms.trim().parse().ok()?;
            (!name.is_empty()).then(|| (name.to_owned(), Duration::from_millis(ms)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outputs_and_their_delays_are_read() {
        let slow = parse("Virtual-3:30, HDMI-A-1:5");
        assert_eq!(slow, vec![("Virtual-3".to_owned(), Duration::from_millis(30)), ("HDMI-A-1".to_owned(), Duration::from_millis(5))]);
    }

    #[test]
    fn what_does_not_read_is_left_out() {
        assert!(parse("").is_empty());
        assert_eq!(parse("Virtual-3,:4,DP-1:x,DP-2:7").len(), 1);
    }
}
