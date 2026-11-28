// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The person back in a voice talk after a while away: the agent is told
//! how long ago their words before these were ([`nova_agent::quick::away`]),
//! so it does not count on them remembering the talk before and gives the
//! context back with what is new and what waits for them.
//!
//! 15.11 (chat 195): turned on again after a break, the talk read an old
//! question out of the blue, and the user asked that what they missed come
//! back as a new sentence tied to its topic — and that after a long break
//! the agent should not count on them remembering the work. The agent knew
//! neither: its journal has times, the words it is told have none. Only the
//! real gap is told — from when their words before these were said
//! ([`SessionInfo::person_at`]) to when these were — and how much context to
//! give is the agent's ([`nova_agent::quick::RULE`]). Nothing runs for it: no
//! timer, no turn of its own.
//!
//! The gap was first read from the journal's window in memory (#2177): empty
//! after the service restarts, and without the person's words once enough
//! was written since — so the longer the break, the likelier no note. And a
//! phrase that waited in the queue for a turn's end was measured to the
//! moment it went, not to when it was said.
//!
//! [`SessionInfo::person_at`]: nova_agent::wire::SessionInfo::person_at

use super::super::Hub;
use nova_agent::wire::{Entry, Item};
use std::time::Duration;

/// From how long a gap the agent is told of it. Shorter, the person is in
/// the same conversation and remembers it: told every time, the note would
/// only push the agent to recap what was just said. Longer, a line ahead of
/// their words costs nothing, and the agent decides from the real gap how
/// much to give back. It wakes nothing and cuts nothing.
pub(crate) const AWAY: Duration = Duration::from_secs(15 * 60);

/// «07:05».
fn clock(t: jiff::civil::DateTime) -> String {
    t.strftime("%H:%M").to_string()
}

impl Hub {
    /// Session `id` is told words the person said at `now_ms`: the note of
    /// how long they were away, when it is a voice talk and they were.
    pub(in crate::hub) fn away_note(&self, id: u64, now_ms: i64) -> Option<String> {
        let slot = self.sessions.get(&id).filter(|s| s.talk.client.is_some())?;
        // A session an older service kept has no time of its own yet: the journal's window, as before.
        let last = slot.info.person_at.or_else(|| last_words(&slot.journal.seen()))?;
        let at = away(last, now_ms)?;
        let minutes = (now_ms - at).max(0) as u64 / 60_000;
        let clock = clock(nova_time::local_ms(at)?);
        Some(nova_agent::quick::away(minutes, &clock))
    }
}

impl Hub {
    /// The notes ahead of a message to session `id` now (`now_ms`): what it missed in a voice talk, and when
    /// the message is the person's own (`own`), how long they were away ([`nova_agent::quick::missed`]).
    pub(in crate::hub) fn missed(&self, id: u64, own: bool, now_ms: i64) -> Vec<String> {
        let away = if own { self.away_note(id, now_ms) } else { None };
        nova_agent::quick::missed(away, self.told_ahead(id))
    }
}

/// When the person's last words in `entries` were; none: they never spoke.
fn last_words(entries: &[Entry]) -> Option<i64> {
    Some(entries.iter().rev().find(|e| matches!(e.item, Item::User { source: None, .. }))?.at)
}

/// `last`, when the person's words before these were, if that is at least
/// [`AWAY`] before `now_ms`; none: they spoke a moment ago.
fn away(last: i64, now_ms: i64) -> Option<i64> {
    (now_ms - last >= AWAY.as_millis() as i64).then_some(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_they_left_is_the_wall_clocks() {
        let t = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", "2026-11-25 07:05:59").unwrap();
        assert_eq!(clock(t), "07:05");
    }

    const MIN: i64 = 60_000;

    fn e(seq: u64, at: i64, item: Item) -> Entry {
        Entry { seq, at, item }
    }

    /// The gap counts from the person's own words: the tasks' news and the
    /// agent's answers since do not mean they were there.
    #[test]
    fn the_gap_is_from_the_persons_last_words() {
        let entries = [
            e(1, 0, Item::user("что с ревью?")),
            e(2, 5 * MIN, Item::said_by(nova_agent::wire::UPDATES, "[обновления задач] …")),
        ];
        let gap = |entries: &[Entry], now| last_words(entries).and_then(|last| away(last, now));
        assert_eq!(gap(&entries, 90 * MIN), Some(0), "away an hour and a half");
        assert_eq!(gap(&entries, 10 * MIN), None, "ten minutes: the same conversation");
        assert_eq!(gap(&entries[1..], 90 * MIN), None, "never spoke: nothing to be away from");
    }
}
