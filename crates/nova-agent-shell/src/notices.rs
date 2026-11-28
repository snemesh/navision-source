// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which news of the Помощник's sessions becomes a banner, and what the
//! banner shows. Pure state: the notices, what the person looks at and the
//! clock come in as calls, so tests drive it.
//!
//! The rules, as Claude Code desktop, VS Code (`chat.notifyWindowOn*`,
//! default «windowNotFocused») and GNOME Shell (one banner, the rest in a
//! stack) do it:
//! - nothing of a session the person looks at: a focused Помощник window
//!   attached to it ([`nova_agent::wire::Notice::seen_by`]);
//! - nothing a dispatcher tells aloud already, unless it needs an answer;
//! - one banner for a burst: the news of each session replaces its own
//!   earlier news, other sessions' join as «и ещё N»; the lead is the one
//!   that needs the person most (an approval, then a failure, then the
//!   newest);
//! - news that needs nothing goes after [`SHOWN`]; an approval, and a
//!   question a task asked in words ([`NoticeKind::Asks`], #1280), stay until
//!   answered ([`NoticeKind::Over`]), opened or put away;
//! - «Уведомления» off in Settings → Помощник: nothing new, and what shows goes.

use nova_agent::wire::{Notice, NoticeKind};
use std::time::{Duration, Instant};

/// How long news that needs nothing (finished, failed) stays.
///
/// - Why: a banner is read at a glance and should not cover the corner
///   for long; macOS and GNOME keep theirs about five seconds.
/// - What it cuts: only the banner; the session, its answer and its error
///   stay in the Помощник, and the top bar counts the sessions.
/// - Big work: the length of the work does not matter, only the reading.
/// - Who sees it: the person; a missed banner is in the Помощник's list.
pub const SHOWN: Duration = Duration::from_secs(6);

/// What the person looks at now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Looking {
    /// Banners are wanted (Settings → Помощник → «Уведомления»).
    pub wanted: bool,
    /// The process of the focused window, when it is a Помощник.
    pub brain: Option<u32>,
    /// A «Фокус» mode is on (any of them): news that needs nothing of the
    /// person — finished, failed — is not shown; what waits for their answer
    /// (an approval, a question) still is, or the agent would wait unseen.
    pub quiet: bool,
}

impl Looking {
    /// Whether the person sees `notice`'s session already.
    fn sees(&self, notice: &Notice) -> bool {
        self.brain.is_some_and(|pid| notice.seen_by.contains(&pid))
    }
}

#[derive(Debug, Clone)]
struct Item {
    notice: Notice,
    at: Instant,
}

impl Item {
    /// When it goes by itself: never while it waits for an answer.
    fn ends(&self) -> Option<Instant> {
        (!needs_answer(self.notice.kind)).then_some(self.at + SHOWN)
    }

    /// How much it needs the person: the lead of a banner is the most.
    fn weight(&self) -> u8 {
        match self.notice.kind {
            NoticeKind::Approval | NoticeKind::Asks => 2,
            NoticeKind::Failed => 1,
            _ => 0,
        }
    }
}

/// News that waits for the person's answer: it stays until it is over.
fn needs_answer(kind: NoticeKind) -> bool {
    matches!(kind, NoticeKind::Approval | NoticeKind::Asks)
}

/// The news a banner shows, oldest first.
#[derive(Debug, Default)]
pub struct Banners {
    items: Vec<Item>,
}

impl Banners {
    /// Take in `notice` at `now`: whether what shows changed.
    pub fn heard(&mut self, notice: Notice, looking: Looking, now: Instant) -> bool {
        let before = self.items.len();
        let had = self.items.iter().any(|i| i.notice.id == notice.id);
        self.items.retain(|i| i.notice.id != notice.id);
        let worth = match notice.kind {
            NoticeKind::Over | NoticeKind::Unknown => false,
            // A voice cannot answer for the person: shown even when spoken.
            NoticeKind::Approval | NoticeKind::Asks => looking.wanted && !looking.sees(&notice),
            NoticeKind::Finished | NoticeKind::Failed => looking.wanted && !looking.quiet && !looking.sees(&notice) && !notice.spoken,
        };
        if worth {
            self.items.push(Item { notice, at: now });
            return true;
        }
        had || self.items.len() != before
    }

    /// The person looks at `looking` now: news of what they see goes, and
    /// all of it when banners are no longer wanted, news that needs nothing
    /// of them while Фокус is on. Whether any went.
    pub fn look(&mut self, looking: Looking) -> bool {
        let before = self.items.len();
        self.items.retain(|i| looking.wanted && !looking.sees(&i.notice) && !(looking.quiet && !needs_answer(i.notice.kind)));
        self.items.len() != before
    }

    /// Drop the news whose time is up at `now`: whether any went.
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.ends().is_none_or(|end| now < end));
        self.items.len() != before
    }

    /// When the next news goes by itself.
    pub fn next(&self) -> Option<Instant> {
        self.items.iter().filter_map(Item::ends).min()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The news the banner leads with, and how many more it holds.
    pub fn lead(&self) -> Option<(&Notice, usize)> {
        // The heaviest; of equals, the newest (`max_by_key` keeps the last).
        let lead = self.items.iter().max_by_key(|i| i.weight()).map(|i| &i.notice)?;
        Some((lead, self.items.len() - 1))
    }

    /// The banner is clicked: the session to open; its news goes, the
    /// others stay for the next look.
    pub fn open(&mut self) -> Option<u64> {
        let id = self.lead()?.0.id;
        self.items.retain(|i| i.notice.id != id);
        Some(id)
    }

    /// The banner's cross: all of it goes.
    pub fn close(&mut self) {
        self.items.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Role;

    const LOOKING_AWAY: Looking = Looking { wanted: true, brain: None, quiet: false };

    fn notice(id: u64, kind: NoticeKind) -> Notice {
        Notice { id, kind, title: format!("сессия {id}"), text: String::new(), role: Role::Chat, task: false, spoken: false, seen_by: vec![100 + id as u32] }
    }

    fn lead(b: &Banners) -> Option<(u64, NoticeKind, usize)> {
        b.lead().map(|(n, more)| (n.id, n.kind, more))
    }

    #[test]
    fn news_shows_while_the_person_looks_elsewhere_and_goes_after_a_while() {
        let mut b = Banners::default();
        let t0 = Instant::now();
        assert!(b.heard(notice(1, NoticeKind::Finished), LOOKING_AWAY, t0));
        assert_eq!(lead(&b), Some((1, NoticeKind::Finished, 0)));
        assert_eq!(b.next(), Some(t0 + SHOWN), "one wake, when it goes");
        assert!(!b.expire(t0 + SHOWN / 2));
        assert!(b.expire(t0 + SHOWN));
        assert!(b.is_empty() && b.next().is_none(), "nothing left to wake for");
    }

    #[test]
    fn nothing_of_a_session_the_person_looks_at() {
        let mut b = Banners::default();
        let t0 = Instant::now();
        let at_it = Looking { wanted: true, brain: Some(101), quiet: false };
        assert!(!b.heard(notice(1, NoticeKind::Finished), at_it, t0), "the focused Помощник shows session 1");
        assert!(!b.heard(notice(1, NoticeKind::Approval), at_it, t0), "nor its approval: the card is in front of them");
        assert!(b.heard(notice(2, NoticeKind::Finished), at_it, t0), "another session: the Помощник shows 1, not 2");
        assert!(b.heard(notice(1, NoticeKind::Approval), LOOKING_AWAY, t0));
        assert!(b.look(at_it), "focusing the Помощник on it takes its banner back");
        assert_eq!(lead(&b), Some((2, NoticeKind::Finished, 0)));
        assert!(!b.heard(notice(3, NoticeKind::Finished), Looking { wanted: false, brain: None, quiet: false }, t0), "«Уведомления» off");
        assert!(b.look(Looking { wanted: false, brain: None, quiet: false }) && b.is_empty(), "turned off: what shows goes");
    }

    #[test]
    fn what_a_dispatcher_says_aloud_is_not_said_twice_but_an_ask_is_shown() {
        let mut b = Banners::default();
        let t0 = Instant::now();
        let spoken = |kind| Notice { spoken: true, ..notice(1, kind) };
        assert!(!b.heard(spoken(NoticeKind::Finished), LOOKING_AWAY, t0));
        assert!(!b.heard(spoken(NoticeKind::Failed), LOOKING_AWAY, t0));
        assert!(b.heard(spoken(NoticeKind::Approval), LOOKING_AWAY, t0), "it needs a click, the voice cannot give one");
        assert!(b.heard(spoken(NoticeKind::Asks), LOOKING_AWAY, t0), "a question in words waits for the person too (#1280)");
    }

    #[test]
    fn a_question_in_words_stays_and_leads_until_it_is_answered() {
        let mut b = Banners::default();
        let t0 = Instant::now();
        b.heard(notice(1, NoticeKind::Finished), LOOKING_AWAY, t0);
        b.heard(notice(2, NoticeKind::Asks), LOOKING_AWAY, t0);
        assert_eq!(lead(&b), Some((2, NoticeKind::Asks, 1)), "it needs the person: it leads");
        assert!(b.expire(t0 + SHOWN));
        assert_eq!(lead(&b), Some((2, NoticeKind::Asks, 0)), "it does not go by itself (#1280: a day unseen)");
        assert_eq!(b.next(), None, "and wakes nothing while it waits");
        assert!(b.heard(notice(2, NoticeKind::Over), LOOKING_AWAY, t0 + SHOWN), "answered: a new turn");
        assert!(b.is_empty());
    }

    #[test]
    fn a_burst_is_one_banner_led_by_what_needs_the_person_most() {
        let mut b = Banners::default();
        let t0 = Instant::now();
        for id in 1..=3 {
            b.heard(notice(id, NoticeKind::Finished), LOOKING_AWAY, t0);
        }
        assert_eq!(lead(&b), Some((3, NoticeKind::Finished, 2)), "the newest, and two more");
        b.heard(notice(2, NoticeKind::Approval), LOOKING_AWAY, t0 + Duration::from_secs(1));
        assert_eq!(lead(&b), Some((2, NoticeKind::Approval, 2)), "a session's news replaces its own; the ask leads");
        b.heard(notice(4, NoticeKind::Failed), LOOKING_AWAY, t0 + Duration::from_secs(1));
        assert_eq!(lead(&b), Some((2, NoticeKind::Approval, 3)));
        assert!(b.expire(t0 + SHOWN), "the first finished ones go");
        assert_eq!(lead(&b), Some((2, NoticeKind::Approval, 1)));
        assert_eq!(b.next(), Some(t0 + Duration::from_secs(1) + SHOWN), "the failure's turn; the ask has no end");
        assert!(b.expire(t0 + Duration::from_secs(60)));
        assert_eq!(lead(&b), Some((2, NoticeKind::Approval, 0)), "the ask waits for its answer");
        assert_eq!(b.next(), None, "and wakes nothing while it waits");
        assert!(b.heard(notice(2, NoticeKind::Over), LOOKING_AWAY, t0 + Duration::from_secs(61)), "answered elsewhere");
        assert!(b.is_empty());
        assert!(!b.heard(notice(9, NoticeKind::Over), LOOKING_AWAY, t0), "over for news never shown: nothing changes");
    }

    #[test]
    fn a_click_opens_the_lead_and_the_cross_puts_all_away() {
        let mut b = Banners::default();
        let t0 = Instant::now();
        assert_eq!(b.open(), None);
        b.heard(notice(1, NoticeKind::Finished), LOOKING_AWAY, t0);
        b.heard(notice(2, NoticeKind::Approval), LOOKING_AWAY, t0);
        assert_eq!(b.open(), Some(2));
        assert_eq!(lead(&b), Some((1, NoticeKind::Finished, 0)), "the rest stays");
        b.heard(notice(3, NoticeKind::Finished), LOOKING_AWAY, t0);
        b.close();
        assert!(b.is_empty());
    }

    #[test]
    fn focus_hides_what_needs_nothing_and_keeps_what_waits_for_an_answer() {
        let mut b = Banners::default();
        let t0 = Instant::now();
        let quiet = Looking { quiet: true, ..LOOKING_AWAY };
        assert!(!b.heard(notice(1, NoticeKind::Finished), quiet, t0), "finished: not shown in Фокус");
        assert!(!b.heard(notice(2, NoticeKind::Failed), quiet, t0));
        assert!(b.heard(notice(3, NoticeKind::Approval), quiet, t0), "an approval waits for the person");
        assert!(b.heard(notice(4, NoticeKind::Finished), LOOKING_AWAY, t0));
        assert!(b.look(quiet), "Фокус turned on: the finished banner goes");
        assert_eq!(lead(&b), Some((3, NoticeKind::Approval, 0)));
    }
}
