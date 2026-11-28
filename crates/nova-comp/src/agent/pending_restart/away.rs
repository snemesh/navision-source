// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether the user is away, for an update's restart
//! ([`machine::Kind::Update`](super::machine::Kind)): the screen is locked,
//! or nobody touched keyboard or pointer for [`UPDATE_AWAY`] and no shown
//! window keeps the session awake (a video). While another console has the
//! monitors (the game mode's Steam on tty7) NovaOS sees none of the input,
//! so the user never counts as away then. While the user is there, the
//! compositor sets one timer for [`away_at`]; it is the only wake this
//! adds, and only while an update's restart is otherwise due.

use std::time::{Duration, Instant};

/// How long without keyboard or pointer the user counts as away. Longer
/// than a pause to read, think or watch something without touching the
/// keys, so the restart does not close windows in front of someone; short
/// enough that a night or a lunch break brings the update. The lock counts
/// at once. `NOVA_UPDATE_AWAY_MS` shortens it for checks.
const UPDATE_AWAY: Duration = Duration::from_secs(10 * 60);

pub fn update_away() -> Duration {
    std::env::var("NOVA_UPDATE_AWAY_MS").ok().and_then(|ms| ms.parse().ok()).map_or(UPDATE_AWAY, Duration::from_millis)
}

/// What tells whether the user is at the computer.
#[derive(Debug, Clone, Copy)]
pub struct Signs {
    pub last_input: Instant,
    pub locked: bool,
    /// A shown window keeps the session awake.
    pub inhibited: bool,
    /// NovaOS's console has the monitors and the input.
    pub on_screen: bool,
}

/// Away at `now`, waited `after` without input.
pub fn away(now: Instant, s: Signs, after: Duration) -> bool {
    s.on_screen && (s.locked || (!s.inhibited && now.saturating_duration_since(s.last_input) >= after))
}

/// When the user would count as away with no more input; `None` while an
/// inhibitor or another console keeps them present (its end wakes the loop).
pub fn away_at(s: Signs, after: Duration) -> Option<Instant> {
    (s.on_screen && !s.inhibited).then(|| s.last_input + after)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signs(t0: Instant) -> Signs {
        Signs { last_input: t0, locked: false, inhibited: false, on_screen: true }
    }

    #[test]
    fn away_is_the_lock_or_long_enough_without_input_and_no_video() {
        let t0 = Instant::now();
        let after = Duration::from_secs(600);
        let s = signs(t0);
        assert!(!away(t0 + Duration::from_secs(599), s, after), "a pause to read is not away");
        assert!(away(t0 + after, s, after));
        assert!(away(t0, Signs { locked: true, ..s }, after), "the lock counts at once");
        assert!(!away(t0 + after * 3, Signs { inhibited: true, ..s }, after), "a video on screen: someone watches");
        assert!(away(t0, Signs { locked: true, inhibited: true, ..s }, after), "locked, a video does not matter");
    }

    #[test]
    fn another_console_on_the_monitors_is_never_away() {
        let t0 = Instant::now();
        let after = Duration::from_secs(600);
        let game = Signs { on_screen: false, ..signs(t0) };
        assert!(!away(t0 + after * 6, game, after), "a game on tty7: its input never reaches NovaOS");
        assert!(!away(t0, Signs { locked: true, ..game }, after));
        assert_eq!(away_at(game, after), None, "coming back to NovaOS wakes the loop");
    }

    #[test]
    fn the_wake_is_when_they_would_be_away() {
        let t0 = Instant::now();
        let after = Duration::from_secs(600);
        assert_eq!(away_at(signs(t0), after), Some(t0 + after));
        assert_eq!(away_at(Signs { inhibited: true, ..signs(t0) }, after), None, "an inhibitor: its end wakes the loop, not a timer");
    }
}
