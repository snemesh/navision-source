// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's turn its provider cut before its end: a usage limit, a
//! dropped connection, a content filter that flagged the turn. The user
//! heard the turn begin and nothing after it, and its tasks' work went on
//! while nobody told them how it ended. The service tells the dispatcher
//! once, as the first line of its next updates, so it says what stands
//! and goes on.
//!
//! Why: on a plain bug hunt Codex's filter cut the project dispatcher's
//! turn after its three tasks had each found a bug; it went quiet, and the
//! user heard only «Нашла баг в Редакторе» (live run, 2026-11-19).
//!
//! Once: a cut that comes again (the same filter, a limit not over) is not
//! told again until a turn ends well, so a failing provider is not woken
//! in a loop. Not for the user's «Стоп» (no error, or a stop asked), nor
//! for a restart of the service: that resumes the turn itself
//! ([`super::Hub::recover_interrupted_updates`]).

use super::Slot;
use nova_agent::wire::Role;

/// The most of the provider's word told back: its message is long and
/// says the same thing after its first sentence.
const WHY_CHARS: usize = 200;

impl Slot {
    /// Its turn ended (`ok`, the provider's `error`): a dispatcher's turn
    /// cut short is told back to it once ([`self`]).
    pub(super) fn cut_short(&mut self, ok: bool, error: Option<&str>) {
        if self.info.role != Role::Dispatcher {
            return;
        }
        if ok {
            self.told_cut = false;
            return;
        }
        let Some(why) = error.map(str::trim).filter(|why| !why.is_empty()) else { return };
        if self.stop_asked.is_some() || std::mem::replace(&mut self.told_cut, true) {
            return;
        }
        let why: String = why.chars().take(WHY_CHARS).collect();
        tracing::info!(id = self.info.id, %why, "the provider cut the dispatcher's turn: told back to it");
        self.updates.recover(crate::words::autopilot::turn_cut(&why));
    }
}

#[cfg(test)]
mod tests {
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{
        wire::{Message, Request},
        Autonomy, Event,
    };

    const FLAGGED: &str = "This content was flagged for possible cybersecurity risk.";

    fn dispatcher(w: &mut World) -> u64 {
        let asked = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None };
        let Message::Created { id } = w.ask(asked) else { panic!() };
        assert_eq!(w.ask(Request::Autopilot { id, on: true }), Message::Ok);
        id
    }

    /// What the service told the dispatcher of its own cut turn.
    fn told(w: &World) -> usize {
        let mark = crate::words::autopilot::turn_cut("");
        let mark = &mark[..mark.find('«').unwrap()];
        w.fakes.lock().unwrap().said.iter().filter(|s| s.contains(mark)).count()
    }

    /// The dispatcher's latest agent ends its turn as `end`; what the service tells after it goes.
    fn ends(w: &mut World, end: Event) {
        w.agent(end);
        w.later(crate::hub::updates::GAP);
    }

    #[test]
    fn a_cut_turn_is_told_back_once_until_a_turn_ends_well() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        assert_eq!(w.ask(Request::say(d, "ищи баг")), Message::Ok);
        ends(&mut w, Event::TurnFinished { ok: false, error: Some(FLAGGED.into()) });
        assert_eq!(told(&w), 1, "the cut is told back: {:?}", w.fakes.lock().unwrap().said);
        assert!(w.fakes.lock().unwrap().said.last().unwrap().contains(FLAGGED), "with the provider's word");
        // The turn it woke is cut again: not told in a loop.
        ends(&mut w, Event::TurnFinished { ok: false, error: Some(FLAGGED.into()) });
        assert_eq!(told(&w), 1);
        // A turn that ends well: a later cut is told again.
        assert_eq!(w.ask(Request::say(d, "как дела?")), Message::Ok);
        ends(&mut w, Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::say(d, "дальше")), Message::Ok);
        ends(&mut w, Event::TurnFinished { ok: false, error: Some("connection reset".into()) });
        assert_eq!(told(&w), 2);
    }

    #[test]
    fn the_users_stop_is_not_a_cut() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        assert_eq!(w.ask(Request::say(d, "ищи баг")), Message::Ok);
        ends(&mut w, Event::TurnFinished { ok: false, error: None });
        assert_eq!(w.ask(Request::say(d, "ищи баг")), Message::Ok);
        assert_eq!(w.ask(Request::Interrupt { id: d }), Message::Ok);
        ends(&mut w, Event::TurnFinished { ok: false, error: Some("error_during_execution".into()) });
        assert_eq!(told(&w), 0);
    }

    #[test]
    fn a_tasks_cut_turn_is_its_dispatchers_news_as_before() {
        let mut w = World::new(scratch());
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let made = Request::Create {
            provider: nova_agent::Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None,
            role: nova_agent::wire::Role::Chat, parent: None,
        };
        let Message::Created { id } = w.ask(made) else { panic!() };
        assert_eq!(w.ask(Request::say(id, "собери")), Message::Ok);
        ends(&mut w, Event::TurnFinished { ok: false, error: Some(FLAGGED.into()) });
        assert_eq!(told(&w), 0);
    }
}
