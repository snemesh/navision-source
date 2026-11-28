// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When to compact a dispatcher's conversation: how full its CLI's
//! context is ([`Level`], from the last turn's [`crate::Event::Context`])
//! and whether the moment is calm ([`when`]). The service cannot hear the
//! person speak right now (no voice activity reaches it), so a calm moment
//! is no turn under way and a stretch of quiet after the last one — longer
//! in a voice talk, whose pauses between phrases are short. Compacting
//! interrupts nothing anyway: the digest is made on the side, and only the
//! next start of the agent is a new session.
//!
//! The levels are shares of the window the chat works in. With no limit of
//! the user's, a window of a million is capped in tokens ([`SOFT_MOST`],
//! [`HARD_MOST`], [`SLEEP_MOST`]): a long context costs every turn and
//! reads worse whatever the window. The user's limit («Предел контекста»)
//! is that same decision made by the user, so it takes the caps' place:
//! the window is then at most the limit ([`crate::window::effective`]),
//! and its shares alone decide.

use std::time::Duration;

/// Tokens of the window filled past which a compaction is wanted at a calm
/// moment: 45 % of the window, at most [`SOFT_MOST`].
pub const SOFT: f64 = 0.45;
/// Past this much (a long context costs every turn and reads worse
/// whatever the window), whatever the window.
pub const SOFT_MOST: u64 = 120_000;
/// Past this, a short calm is enough, even in a voice talk: the CLI's own
/// compaction, which nobody checks, comes at its window's end.
pub const HARD: f64 = 0.70;
pub const HARD_MOST: u64 = 200_000;
/// Past this, an agent going to sleep for want of work is compacted: its
/// next start reads the whole context anyway (the model's prompt cache
/// is gone after the service's 15 minutes of idling), so a short one costs less.
pub const SLEEP: f64 = 0.20;
pub const SLEEP_MOST: u64 = 60_000;

/// Quiet after a turn that is a calm moment with nobody talking by voice:
/// a message typed in reply comes within a minute or so.
pub const CALM: Duration = Duration::from_secs(90);
/// The same in a voice talk: pauses between phrases are seconds, a pause
/// of the conversation itself minutes.
pub const CALM_VOICE: Duration = Duration::from_secs(4 * 60);
/// The calm enough past [`HARD`].
pub const CALM_HARD: Duration = Duration::from_secs(20);

/// How full the context is, as its CLI told, of the window it works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fill {
    pub used: u64,
    pub window: u64,
    /// The user chose a limit: the window's shares decide, not the caps.
    pub chosen: bool,
}

impl Fill {
    /// Fill of a window with no limit chosen.
    pub fn of(used: u64, window: u64) -> Fill {
        Fill { used, window, chosen: false }
    }
}

/// How much a compaction is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    None,
    /// Only when the agent goes to sleep anyway.
    Sleep,
    Soft,
    Hard,
}

/// The level of `fill`.
pub fn level(fill: Fill) -> Level {
    let most = |cap: u64| if fill.chosen { u64::MAX } else { cap };
    let past = |share: f64, cap: u64| fill.used >= ((fill.window as f64 * share) as u64).min(most(cap));
    match () {
        _ if fill.window == 0 || fill.used == 0 => Level::None,
        _ if past(HARD, HARD_MOST) => Level::Hard,
        _ if past(SOFT, SOFT_MOST) => Level::Soft,
        _ if past(SLEEP, SLEEP_MOST) => Level::Sleep,
        _ => Level::None,
    }
}

/// What the service knows of the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// The last fill its CLI told; `None`: none since the service started.
    pub fill: Option<Fill>,
    /// A turn, a question, a queued message, a background command or a
    /// handoff is under way.
    pub busy: bool,
    /// A window talks with it by voice, its microphone on.
    pub voice: bool,
    /// How long since the agent last did or was told anything.
    pub quiet: Duration,
}

/// Whether to compact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Not wanted, or not now: asked again at the next turn's end.
    No,
    Now,
    /// Wanted once the quiet lasts this much longer.
    After(Duration),
}

/// Whether the conversation is compacted at `moment`.
pub fn when(moment: Moment) -> Verdict {
    let level = moment.fill.map_or(Level::None, level);
    if moment.busy || level < Level::Soft {
        return Verdict::No;
    }
    let calm = match (level, moment.voice) {
        (Level::Hard, _) => CALM_HARD,
        (_, true) => CALM_VOICE,
        _ => CALM,
    };
    match calm.checked_sub(moment.quiet).filter(|left| !left.is_zero()) {
        Some(left) => Verdict::After(left),
        None => Verdict::Now,
    }
}

/// Whether an agent going to sleep for want of work is compacted first.
pub fn at_sleep(fill: Option<Fill>) -> bool {
    fill.is_some_and(|f| level(f) >= Level::Sleep)
}

/// Whether a digest made, not applied yet, is applied now (the agent
/// stopped, its next start a new session): at once when nobody talks by
/// voice; in a talk only past [`HARD`] — else when the agent sleeps.
pub fn apply_now(fill: Option<Fill>, voice: bool) -> bool {
    !voice || fill.is_some_and(|f| level(f) == Level::Hard)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(used: u64, window: u64) -> Option<Fill> {
        Some(Fill::of(used, window))
    }

    fn at(fill: Option<Fill>, voice: bool, quiet: u64) -> Verdict {
        when(Moment { fill, busy: false, voice, quiet: Duration::from_secs(quiet) })
    }

    #[test]
    fn the_levels_are_shares_of_the_window_capped_in_tokens() {
        assert_eq!(level(Fill::of(30_000, 200_000)), Level::None);
        assert_eq!(level(Fill::of(45_000, 200_000)), Level::Sleep);
        assert_eq!(level(Fill::of(90_000, 200_000)), Level::Soft);
        assert_eq!(level(Fill::of(140_000, 200_000)), Level::Hard);
        // A window of a million: the caps decide, as for the dispatcher at 630 000 on 13.11.
        assert_eq!(level(Fill::of(119_000, 1_000_000)), Level::Sleep);
        assert_eq!(level(Fill::of(125_000, 1_000_000)), Level::Soft);
        assert_eq!(level(Fill::of(630_000, 1_000_000)), Level::Hard);
        assert_eq!(level(Fill::of(242_000, 475_000)), Level::Hard, "Codex on 13.11");
        assert_eq!(level(Fill::of(10, 0)), Level::None, "no window told");
    }

    #[test]
    fn the_users_limit_takes_the_caps_place_and_its_shares_decide() {
        let chosen = |used, window| Fill { used, window, chosen: true };
        // 600 000 chosen on a model of a million: the window is 600 000.
        assert_eq!(level(chosen(125_000, 600_000)), Level::Sleep, "no cap of 120 000: 45 % of 600 000 is 270 000");
        assert_eq!(level(chosen(270_000, 600_000)), Level::Soft);
        assert_eq!(level(chosen(420_000, 600_000)), Level::Hard);
        // A local model of 128 000 with 800 000 chosen works in 128 000.
        let window = crate::window::effective(Some(131_072), Some(800_000), true).unwrap().tokens;
        assert_eq!(level(chosen(59_000, window)), Level::Soft, "45 % of its own window");
        assert_eq!(level(chosen(92_000, window)), Level::Hard);
        // A server that told nothing: the cautious window, not 800 000.
        let guessed = crate::window::effective(None, Some(800_000), true).unwrap().tokens;
        assert_eq!(level(chosen(23_000, guessed)), Level::Hard);
        // No limit chosen: the dispatcher's caps, as before.
        assert_eq!(level(Fill::of(125_000, 1_000_000)), Level::Soft);
    }

    #[test]
    fn a_calm_moment_is_longer_in_a_voice_talk_and_short_past_the_hard_level() {
        let soft = fill(130_000, 1_000_000);
        assert_eq!(at(soft, false, 0), Verdict::After(CALM));
        assert_eq!(at(soft, false, 90), Verdict::Now);
        assert_eq!(at(soft, true, 90), Verdict::After(CALM_VOICE - CALM), "in a talk a minute and a half is a pause between phrases");
        assert_eq!(at(soft, true, 240), Verdict::Now);
        let hard = fill(210_000, 1_000_000);
        assert_eq!(at(hard, true, 5), Verdict::After(Duration::from_secs(15)));
        assert_eq!(at(hard, true, 20), Verdict::Now);
    }

    #[test]
    fn nothing_while_busy_below_the_soft_level_or_with_no_fill_told() {
        let soft = fill(130_000, 1_000_000);
        assert_eq!(when(Moment { fill: soft, busy: true, voice: false, quiet: Duration::from_secs(600) }), Verdict::No);
        assert_eq!(at(fill(50_000, 1_000_000), false, 600), Verdict::No, "only at sleep");
        assert_eq!(at(None, false, 600), Verdict::No);
        assert!(at_sleep(fill(65_000, 1_000_000)) && !at_sleep(fill(30_000, 1_000_000)) && !at_sleep(None));
    }

    #[test]
    fn a_digest_waits_for_the_sleep_in_a_voice_talk_unless_the_context_is_near_its_end() {
        assert!(apply_now(fill(130_000, 1_000_000), false));
        assert!(!apply_now(fill(130_000, 1_000_000), true));
        assert!(apply_now(fill(210_000, 1_000_000), true));
        assert!(!apply_now(None, true));
    }
}
