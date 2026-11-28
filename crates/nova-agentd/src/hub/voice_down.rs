// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A voice that cannot answer (#2535): a dispatcher's secretary or a chat's voice whose turn ended badly — its
//! subscription's limit, a refused login, a CLI that fell. The person talks aloud and looks at the chat the voice is
//! about, not at the voice's own journal, so a failure there was silence to them (26.11: four questions asked
//! aloud, four turns stopped by the weekly limit, nothing seen or heard). Here the service:
//!
//! - keeps the voice where «Роли» run it now ([`Hub::voice_follows_role`], [`Hub::voice_hears`] on a limit): made
//!   once, it stayed on the login of that day, though the role's fallback could work — nothing chooses a login
//!   here, only what the user set in «Роли» is followed;
//! - says in the voice's place what happened and why — a message of the voice's journal, which the window reads
//!   aloud and [`super::voice_feed`] shows in the chat;
//! - passes the person's words of that turn on to the chat's own agent (the dispatcher), as the voice would have,
//!   unless the voice goes on at once with another agent and answers them itself ([`super::login`]).
//!
//! A voice is never told «продолжай» after its limit's reset ([`super::resume`]): its talk is live, and an answer
//! days later answers nobody.

use super::Hub;
use crate::words::voice_down as say;
use nova_agent::{
    role_agents::AgentRef,
    wire::{Entry, Item, Role, SessionInfo, State},
    Event,
};
use std::time::Instant;

/// The tasks' tool a voice passes the person's words on with.
const TELL_TASK: &str = "tell_task";

/// What the voice's turn that ends now held.
#[derive(Debug, Default, PartialEq)]
struct Turn {
    /// The person's words in it, in order.
    said: Vec<String>,
    /// Its limit stopped it: when that starts over (unix s), if told.
    limited: Option<Option<i64>>,
    /// The voice passed something on before it failed.
    passed: bool,
}

/// The turn at the end of `seen`: everything since the turn before it ended.
fn this_turn(seen: &[Entry]) -> Turn {
    let mut turn = Turn::default();
    for e in seen.iter().rev() {
        match &e.item {
            Item::Agent { event: Event::TurnFinished { .. } | Event::Exited { .. } } => break,
            Item::Agent { event: Event::Limited { resets_at } } => turn.limited = Some(*resets_at),
            Item::Agent { event: Event::ToolStarted { tool, .. } } if tool.is_mcp(TELL_TASK) => turn.passed = true,
            Item::User { text, source, .. } if source.is_none() || source.as_deref() == Some(super::turn_input::RETRY) => {
                turn.said.insert(0, text.clone());
            }
            _ => {}
        }
    }
    turn
}

/// The agent session `info` is set to.
fn on(info: &SessionInfo) -> AgentRef {
    AgentRef { provider: info.provider, account: info.account, profile: info.profile.clone() }
}

impl Hub {
    /// Where «Роли» run the voice now, never on `not`; `None`: no agent chosen for it.
    fn voice_place(&self, not: Option<&AgentRef>) -> Option<AgentRef> {
        let role = (self.models)().agents.voice?;
        Some(role.pick(|a| Some(a) != not && self.works(a)).clone())
    }

    /// Voice `id` runs on `to` from its next turn: another CLI takes the talk over ([`super::switch`]).
    fn put_voice(&mut self, id: u64, to: &AgentRef) -> Result<(), String> {
        let info = &self.sessions.get(&id).ok_or_else(|| super::no_session(id))?.info;
        let (provider, profile, account) = (info.provider, info.profile.clone(), info.account);
        if provider != to.provider {
            self.use_agent(id, to.provider, to.profile.clone(), None, None)?;
        } else if profile != to.profile {
            self.use_profile(id, to.profile.clone())?;
        }
        let account_now = self.sessions.get(&id).map_or(account, |s| s.info.account);
        if to.profile.is_none() && account_now != to.account {
            self.use_account(id, to.account)?;
        }
        tracing::info!(id, from = provider.as_str(), to = to.provider.as_str(), account = ?to.account, "voice: moved to where «Роли» run the voice now");
        Ok(())
    }

    /// A talk begins with voice `id`, which rests: it runs where «Роли» run the voice now — the role's agent, or
    /// its fallback while that one cannot work. A planned going-on is dropped with the move: nothing is answered
    /// that was asked before.
    pub(super) fn voice_follows_role(&mut self, id: u64) {
        let Some(slot) = self.sessions.get(&id).filter(|s| !matches!(s.info.state, State::Working | State::Waiting)) else { return };
        let on = on(&slot.info);
        // Never off an agent that works onto one that does not.
        let Some(to) = self.voice_place(None).filter(|to| *to != on && (self.works(to) || !self.works(&on))) else { return };
        match self.put_voice(id, &to) {
            Ok(()) => {
                self.unresume(id);
            }
            Err(err) => tracing::warn!(id, %err, "voice: not moved to the role's agent"),
        }
    }

    /// Voice `id`'s agent says `event`, before the session takes it: a limit moves it to the role's other agent,
    /// and a turn that ends badly is told to the person ([`Hub::voice_failed`]).
    pub(super) fn voice_hears(&mut self, id: u64, event: &Event, now: Instant) {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.info.role == Role::Companion) else { return };
        let at_work = matches!(slot.info.state, State::Working | State::Waiting);
        match event {
            Event::Limited { .. } => {
                let on = on(&slot.info);
                let Some(to) = self.voice_place(Some(&on)).filter(|to| *to != on && self.works(to)) else {
                    tracing::info!(id, "voice: stopped by its limit, and «Роли» name no other agent that can work now");
                    return;
                };
                if let Err(err) = self.put_voice(id, &to) {
                    tracing::warn!(id, %err, "voice: stopped by its limit, not moved to the role's other agent");
                }
            }
            Event::TurnFinished { ok: false, error } => self.voice_failed(id, error.as_deref(), now),
            Event::Exited { code } if at_work && *code != Some(0) => self.voice_failed(id, None, now),
            _ => {}
        }
    }

    /// Voice `id`'s turn ends badly (`error`: the CLI's word of it): the person hears and reads why in its place,
    /// and their words of the turn go to the chat's own agent, unless the voice answers them itself, going on at
    /// once with the agent it was moved to. A turn of news alone (nothing the person said) is only logged.
    fn voice_failed(&mut self, id: u64, error: Option<&str>, now: Instant) {
        let Some(slot) = self.sessions.get(&id) else { return };
        let Some(of) = slot.info.voice_of.or(slot.info.parent) else { return };
        let turn = this_turn(&slot.journal.seen());
        if turn.said.is_empty() {
            tracing::info!(id, of, ?error, "voice: a turn nobody asked for failed, nothing to tell");
            return;
        }
        let why = match turn.limited {
            Some(Some(at)) => say::limit_until(&spoken_clock(at.saturating_mul(1000))),
            Some(None) => say::limit().to_string(),
            None => error.map(str::trim).filter(|e| !e.is_empty()).map_or_else(|| say::unknown().to_string(), String::from),
        };
        // As [`super::login`] goes on by itself: on a subscription, unless the user turned that off.
        let goes_on = slot.left_its_limit() && slot.info.profile.is_none() && !(self.models)().limit_resume_off;
        let secretary = slot.info.voice_of.is_some();
        let agent = slot.info.provider.label();
        let passed = |ok: bool| match (ok, secretary) {
            (true, true) => say::passed_to_dispatcher(&why),
            (true, false) => say::passed_to_chat(&why),
            (false, _) => say::kept(&why),
        };
        let line = if goes_on {
            say::moved(&why, agent)
        } else if turn.passed {
            passed(true)
        } else {
            // As the voice itself passes them on: marked `relayed`, queued behind a dispatcher's running turn, its answer
            // brought back to the voice ([`Hub::say_by_task`]).
            let said = self.say_by_task(Some(id), of, &turn.said.join("\n"), Vec::new(), now);
            if let Err(err) = &said {
                tracing::warn!(id, of, %err, "voice: the person's words did not reach the chat's agent");
            }
            passed(said.is_ok())
        };
        tracing::warn!(id, of, why = %why, goes_on, "voice: could not answer, the person is told");
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.record(Item::Agent { event: Event::Text { id: format!("nova-voice-down-{}", super::now_ms()), delta: line } });
        }
    }
}

/// `at` (unix ms) on the user's clock as it is said aloud: «20:04» today, «29 ноября, 20:04» another day. The line
/// is read by the voice, and «29.11 20:04» was heard as «29.09, 12:04» (#2787).
fn spoken_clock(at: i64) -> String {
    let Some(t) = nova_time::local_ms(at) else { return String::new() };
    spoken_on(t, nova_time::today())
}

/// `t` as [`spoken_clock`] says it on day `today`.
fn spoken_on(t: jiff::civil::DateTime, today: jiff::civil::Date) -> String {
    let clock = t.strftime("%H:%M").to_string();
    match t.date() == today {
        true => clock,
        false => format!("{}, {clock}", nova_words::date::day_month(t.day().unsigned_abs(), t.month().unsigned_abs())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{
        role_agents::RoleAgent,
        wire::{AccountLimits, Message, Request},
        Autonomy, Limits, Provider,
    };

    /// Unix s of the limit's reset: far ahead of any clock.
    const RESET: i64 = 4_000_000_000;
    const LIMIT: &str = "You've hit your weekly limit · resets Nov 28, 6am (Europe/Prague)";

    /// A dispatcher and its secretary, the window talking through it; `fallback`: «Роли» run the voice on Claude
    /// Code's own login, and on Codex when that cannot work.
    fn talk(fallback: bool) -> (World, u64, u64) {
        let mut w = World::new(scratch());
        if fallback {
            let codex = Some(AgentRef::login(Provider::CODEX, None));
            w.models.lock().unwrap().agents.voice = Some(RoleAgent { agent: AgentRef::login(Provider::CLAUDE, None), fallback: codex });
        }
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
        w.ask(Request::Attach { id: s, after: 0 });
        (w, d, s)
    }

    /// The person says `words` to the voice, whose turn the weekly limit stops.
    fn stopped(w: &mut World, s: u64, words: &str) {
        assert_eq!(w.ask(Request::say(s, words)), Message::Ok);
        w.agent(Event::TurnStarted);
        w.agent(Event::Limited { resets_at: Some(RESET) });
        w.agent(Event::TurnFinished { ok: false, error: Some(LIMIT.into()) });
    }

    /// A date as «дд.мм» in `text`: the voice reads it as a number.
    fn said_in_digits(text: &str) -> bool {
        text.as_bytes().windows(4).any(|w| w[0].is_ascii_digit() && w[1] == b'.' && w[2].is_ascii_digit() && w[3].is_ascii_digit())
    }

    /// The case of #2787: «29.11 20:04» was heard as «29.09, 12:04».
    #[test]
    fn the_reset_is_said_with_its_month_in_words() {
        let today = jiff::civil::date(2026, 11, 27);
        let at = jiff::civil::date(2026, 11, 29).at(20, 4, 0, 0);
        nova_words::lang::with(nova_words::lang::Lang::Ru, || {
            assert_eq!(spoken_on(at, today), "29 ноября, 20:04");
            assert_eq!(spoken_on(jiff::civil::date(2026, 11, 27).at(6, 0, 0, 0), today), "06:00", "today: the time alone");
        });
        nova_words::lang::with(nova_words::lang::Lang::En, || assert_eq!(spoken_on(at, today), "November 29, 20:04"));
    }

    fn said(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.clone()
    }

    /// What the voice's journal says as its messages.
    fn texts(w: &World, id: u64) -> Vec<String> {
        let seen = w.hub.sessions[&id].journal.seen();
        seen.iter().filter_map(|e| match &e.item {
            Item::Agent { event: Event::Text { delta, .. } } => Some(delta.clone()),
            _ => None,
        }).collect()
    }

    fn items(w: &World, id: u64) -> Vec<Item> {
        w.hub.sessions[&id].journal.seen().iter().map(|e| e.item.clone()).collect()
    }

    fn used_up(w: &mut World, login: (Provider, Option<u32>)) {
        w.hub.accounts.insert(login, "me@x.org".into());
        let limits = Limits { used_percent: 100.0, resets_at: Some(RESET), window: "seven_day".into() };
        w.hub.limits.push(AccountLimits { provider: login.0, account: "me@x.org".into(), limits, seen: 0, current: true, logins: Vec::new(), windows: Vec::new(), plan: String::new(), fetched: 0 });
    }

    /// The bug of 26.11 (#2535): the secretary's turn was stopped by the weekly limit, and the person, who looks at
    /// the dispatcher's chat and listens, saw and heard nothing; their question reached nobody.
    #[test]
    fn a_secretary_stopped_by_its_limit_says_so_and_the_persons_words_reach_the_dispatcher() {
        let (mut w, d, s) = talk(false);
        stopped(&mut w, s, "Почему задача спит?");
        let told = texts(&w, s);
        assert_eq!(told.len(), 1, "said once in the voice's place, where the window reads it aloud: {told:?}");
        assert!(told[0].starts_with("Голос не смог ответить: лимит подписки исчерпан до ") && told[0].contains("переданы Диспетчеру"), "{told:?}");
        assert!(!said_in_digits(&told[0]), "read aloud: the day and month in words, not «дд.мм» (#2787): {told:?}");
        let chat = items(&w, d);
        assert!(chat.iter().any(|i| matches!(i, Item::Voice { text, answer: true } if *text == told[0])), "the dispatcher's chat shows it: {chat:?}");
        assert!(chat.iter().any(|i| matches!(i, Item::User { text, relayed: true, source: None, .. } if text == "Почему задача спит?")), "{chat:?}");
        assert_eq!(said(&w).last().map(String::as_str), Some("Почему задача спит?"), "the dispatcher itself is asked");
        let info = &w.hub.sessions[&s].info;
        assert_eq!((info.resume_at, info.provider), (None, Provider::CLAUDE), "no answer days later; «Роли» name no other agent: it stays");
    }

    #[test]
    fn a_turn_that_failed_otherwise_is_told_with_the_clis_word_and_one_of_news_alone_is_not() {
        let (mut w, d, s) = talk(false);
        assert_eq!(w.ask(Request::say(s, "Как дела?")), Message::Ok);
        w.agent(Event::TurnFinished { ok: false, error: Some("Invalid API key · Please run /login".into()) });
        let told = texts(&w, s);
        assert!(told.len() == 1 && told[0].contains("Invalid API key · Please run /login") && told[0].contains("переданы Диспетчеру"), "{told:?}");
        assert_eq!(said(&w).last().map(String::as_str), Some("Как дела?"));
        // The dispatcher's `tell_user` wakes the voice, which fails again: nobody asked, nothing is said or passed on.
        let voice = w.fakes.lock().unwrap().voices[0].clone();
        w.ask(Request::TellUser { id: d, text: "Задача 5 закончила.".into(), kind: nova_agent::tell::Kind::Result, about: vec![] });
        w.later(crate::hub::updates::GAP);
        let before = said(&w).len();
        voice.send(Event::TurnFinished { ok: false, error: Some("Invalid API key".into()) }).unwrap();
        w.next();
        // (The service gives the secretary its unsaid news once more, [`super::thoughts`]: nothing of this module's.)
        let after = said(&w);
        assert!(after[before..].iter().all(|t| t.contains("Задача 5 закончила.")), "nothing passed on to the dispatcher: {after:?}");
        assert_eq!(texts(&w, s).len(), 1, "a turn of news alone is not told to the person");
    }

    /// «Роли» name a fallback for the voice: the limit moves the secretary to it, and it answers there itself —
    /// the person's words go to no dispatcher twice.
    #[test]
    fn a_limit_moves_the_voice_to_the_roles_other_agent_which_answers() {
        let (mut w, d, s) = talk(true);
        stopped(&mut w, s, "Почему задача спит?");
        // The handoff to the other CLI is made on a thread ([`super::super::switch`]).
        w.next();
        let info = w.hub.sessions[&s].info.clone();
        assert_eq!((info.provider, info.resume_at), (Provider::CODEX, None));
        let told = texts(&w, s);
        assert!(told.len() == 1 && told[0].contains("лимит подписки исчерпан до ") && told[0].contains("Перехожу на Codex"), "{told:?}");
        let heard = said(&w);
        assert_eq!(w.fakes.lock().unwrap().configs.last().map(|c| c.provider), Some(Provider::CODEX), "Codex goes on with the talk");
        assert!(heard.last().is_some_and(|h| h.contains("Почему задача спит?")), "handed the question it goes on with: {heard:?}");
        assert!(matches!(items(&w, s).iter().rev().find(|i| matches!(i, Item::User { .. })),
            Some(Item::User { text, source: Some(source), .. }) if text == "Почему задача спит?" && source == super::super::turn_input::RETRY),
            "the fallback judges the original question directly, with service provenance");
        assert!(!w.hub.sessions[&s].person_spoke(), "a quota retry gives no new authority");
        assert!(!items(&w, d).iter().any(|i| matches!(i, Item::User { .. })), "the voice answers itself: nothing passed on");
    }

    #[test]
    fn an_unwatched_secretary_replays_the_unhandled_request_on_the_fallback() {
        let (mut w, d, s) = talk(true);
        assert_eq!(w.ask(Request::Detach { id: s }), Message::Ok);
        w.fakes.lock().unwrap().pid = Some(81);
        let words = "Проверь оба каталога.\nСохрани имена файлов и все условия.\n".repeat(6);
        assert_eq!(w.ask(Request::say(s, &words)), Message::Ok);
        w.agent(Event::Started { session: "voice".into(), model: "test".into(), cwd: "/work".into() });
        w.agent(Event::Mcp { servers: vec![] });
        w.agent(Event::Commands { commands: vec![] });
        w.agent(Event::TurnStarted);
        w.agent(Event::Limits(Limits { used_percent: 100.0, resets_at: Some(RESET), window: "seven_day".into() }));
        w.agent(Event::Limited { resets_at: Some(RESET) });
        w.agent(Event::TurnFinished { ok: false, error: Some(LIMIT.into()) });
        while w.fakes.lock().unwrap().configs.len() < 2 { w.next(); }
        assert_eq!(w.hub.sessions[&s].info.provider, Provider::CODEX);
        let rows = items(&w, s);
        assert_eq!(rows.iter().rev().find_map(|i| match i {
            Item::User { text, source, .. } => Some((text.as_str(), source.as_deref())), _ => None,
        }), Some((words.as_str(), Some(super::super::turn_input::RETRY))));
        let heard = said(&w);
        let (reference, _) = heard.last().unwrap().split_once("[NovaOS request_turn=").unwrap().1.split_once(']').unwrap();
        let caller = w.client.clone().behind(crate::doors::Door::Task).with_chain(vec![81]);
        assert_eq!(w.ask_as(&caller, Request::TurnInput { turn: reference.parse().unwrap() }), Message::Said { text: words });
        assert!(!w.hub.sessions[&s].person_spoke());
        assert!(!items(&w, d).iter().any(|i| matches!(i, Item::User { .. })), "no second delivery to the dispatcher");
    }

    #[test]
    fn an_unwatched_secretary_with_a_tool_call_resumes_its_work_after_quota() {
        let (mut w, _, s) = talk(true);
        assert_eq!(w.ask(Request::Detach { id: s }), Message::Ok);
        assert_eq!(w.ask(Request::say(s, "Проверь сборку")), Message::Ok);
        w.agent(Event::TurnStarted);
        w.agent(Event::ToolStarted { id: "read".into(), tool: nova_agent::Tool::Command { command: "pwd".into(), cwd: None } });
        w.agent(Event::ToolFinished { id: "read".into(), ok: true, output: "/work".into() });
        w.agent(Event::Limited { resets_at: Some(RESET) });
        w.agent(Event::TurnFinished { ok: false, error: Some(LIMIT.into()) });
        while w.fakes.lock().unwrap().configs.len() < 2 { w.next(); }
        assert!(matches!(items(&w, s).iter().rev().find(|i| matches!(i, Item::User { .. })),
            Some(Item::User { text, source: Some(source), .. }) if text == crate::words::chat::go_on_moved() && source == nova_agent::wire::MOVED));
    }

    /// A talk begins: the secretary made on a login that is used up since runs on the role's fallback, and one made
    /// anew (the old one archived) too; what was planned for the reset is dropped.
    #[test]
    fn a_talk_begins_with_the_voice_where_roles_run_it_now() {
        let (mut w, d, s) = talk(true);
        assert_eq!(w.hub.sessions[&s].info.provider, Provider::CLAUDE);
        w.hub.sessions.get_mut(&s).unwrap().info.resume_at = Some(RESET * 1000);
        used_up(&mut w, (Provider::CLAUDE, None));
        assert_eq!(w.ask(Request::Companion { of: d }), Message::Created { id: s });
        let info = w.hub.sessions[&s].info.clone();
        assert_eq!((info.provider, info.account, info.resume_at), (Provider::CODEX, None, None));
        // The limit is over: back on the agent the role names.
        w.hub.limits.clear();
        assert_eq!(w.ask(Request::Companion { of: d }), Message::Created { id: s });
        assert_eq!(w.hub.sessions[&s].info.provider, Provider::CLAUDE);
        // Archived by hand while its login is used up: the new one is made on the fallback.
        used_up(&mut w, (Provider::CLAUDE, None));
        w.ask(Request::Close { id: s });
        let Message::Created { id: new } = w.ask(Request::Companion { of: d }) else { panic!() };
        assert_ne!(new, s);
        assert_eq!(w.hub.sessions[&new].info.provider, Provider::CODEX);
    }

    /// A going-on a service before this one planned for a voice (resume_at kept in its description) is dropped
    /// when due: the questions of two days ago are answered to nobody.
    #[test]
    fn a_voice_is_never_told_to_go_on_after_the_reset() {
        let (mut w, _, s) = talk(false);
        let before = said(&w).len();
        w.hub.sessions.get_mut(&s).unwrap().info.resume_at = Some(1);
        let now = w.now;
        w.hub.load_resumes(now);
        w.later(std::time::Duration::from_secs(1));
        assert_eq!((w.hub.sessions[&s].info.resume_at, said(&w).len()), (None, before));
    }

    #[test]
    fn a_turn_is_what_came_since_the_one_before_ended() {
        let e = |seq, item| Entry { seq, at: 0, item };
        let over = || Item::Agent { event: Event::TurnFinished { ok: false, error: None } };
        let tool = |name: &str| Item::Agent { event: Event::ToolStarted { id: "t".into(), tool: nova_agent::Tool::Other { name: name.into(), input: serde_json::json!({}) } } };
        let news = Item::User { text: "новости".into(), source: Some(nova_agent::wire::UPDATES.into()), relayed: false, aloud: None, delivery: None, attachments: vec![], aside: None, reaction: None };
        let seen = [e(1, Item::user("старое")), e(2, over()), e(3, Item::user("раз")), e(4, news), e(5, Item::user("два")), e(6, Item::Agent { event: Event::Limited { resets_at: None } })];
        assert_eq!(this_turn(&seen), Turn { said: vec!["раз".into(), "два".into()], limited: Some(None), passed: false });
        let passed = [e(1, Item::user("запусти")), e(2, tool("subtasks · tell_task"))];
        assert!(this_turn(&passed).passed);
        assert_eq!(this_turn(&[e(1, over())]), Turn::default());
    }
}
