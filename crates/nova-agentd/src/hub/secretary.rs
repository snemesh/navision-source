// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's secretary (`docs/system-brain/secretary.md`): the voice the person talks with instead of the
//! dispatcher, a [`Role::Companion`] whose [`SessionInfo::voice_of`] is the dispatcher (never its `parent`: it is no
//! task of the dispatcher's). One per dispatcher, made on first use. It looks at the dispatcher and its tasks by the
//! tasks' door and passes on to the dispatcher what the person wants done ([`super::task_door`]); it hears only what
//! the dispatcher means for the person — its `tell_user` ([`Hub::tell_user`]) and its answer to what the secretary
//! passed on ([`Hub::tell_secretary`]) — never the dispatcher's own work.
//!
//! [`SessionInfo::voice_of`]: nova_agent::wire::SessionInfo::voice_of

use super::{brought::Brought, no_session, Hub};
use crate::{files::Stored, words::secretary as say};
use nova_agent::{
    role_agents::AgentRole,
    tell::{Kind, CHARS},
    wire::{Item, Role},
    Autonomy, Event,
};
use std::time::Instant;

/// Letters of the dispatcher's answer brought to its secretary at most. Its answer to what the person asked is theirs
/// to hear whole: cut at 600, the secretary told the first half of a long one and never knew of the rest (talks of
/// 24.11). The bound is for a runaway turn only, a report the dispatcher pasted.
const ANSWER_CHARS: usize = 4000;

impl Hub {
    /// Dispatcher `of`'s secretary, made now if it has none.
    pub(super) fn secretary(&mut self, of: u64) -> Result<u64, String> {
        let dispatcher = self.sessions.get(&of).ok_or_else(|| no_session(of))?;
        if dispatcher.info.role != Role::Dispatcher {
            return Err(format!("session {of} is no dispatcher"));
        }
        if let Some(id) = self.secretary_of(of) {
            // Where «Роли» run the voice now ([`super::voice_down`]).
            self.voice_follows_role(id);
            return Ok(id);
        }
        let (title, project) = (dispatcher.info.title.clone(), dispatcher.info.project.clone());
        // Like a chat's voice: in the agents' home, on the voice's agent of «Роли».
        let home = Some(nova_paths::xdg::agents_home()).filter(|h| h.is_dir()).map_or_else(|| "/".into(), |h| h.to_string_lossy().into_owned());
        let voice = (self.models)().agents.voice.map(|r| r.agent.provider);
        let place = self.place(Some(AgentRole::Voice), voice.unwrap_or_default(), None, None);
        let id = self.create_at(place, &home, Autonomy::Ask, Role::Companion, None)?;

        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.info.voice_of = Some(of);
            slot.info.project = project;
            slot.info.title = say::title(&title);
            self.store.save(&slot.info, false);
        }
        tracing::info!(id, dispatcher = of, "secretary: made");
        Ok(id)
    }

    /// Dispatcher `of`'s secretary, if it has one.
    pub(super) fn secretary_of(&self, of: u64) -> Option<u64> {
        self.sessions.values().find(|s| s.info.role == Role::Companion && s.info.voice_of == Some(of)).map(|s| s.info.id)
    }

    /// The talk the person hears dispatcher `of` through: its own, if a window talks with it, else its secretary's,
    /// which the window talks with instead (#2079). None: nobody talks.
    pub(super) fn heard_through(&mut self, of: u64) -> Option<&mut super::quick::Talk> {
        let own = self.sessions.get(&of).is_some_and(|s| s.talk.on());
        let id = if own { Some(of) } else { self.secretary_of(of).filter(|s| self.sessions.get(s).is_some_and(|s| s.talk.on())) }?;
        self.sessions.get_mut(&id).map(|s| &mut s.talk)
    }

    /// Its secretary, listened to now (someone talks through it): the one to tell.
    fn secretary_listened(&self, of: u64) -> Option<u64> {
        self.secretary_of(of).filter(|s| self.sessions.get(s).is_some_and(|s| !s.subscribers.is_empty()))
    }

    /// Dispatcher `id` tells the person `text` ([`nova_agent::wire::Request::TellUser`]): to its secretary, if
    /// someone talks through it; else the call in the dispatcher's chat is where the person reads it.
    pub(super) fn tell_user(&mut self, id: u64, text: &str, kind: Kind) -> Result<String, String> {
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if slot.info.role != Role::Dispatcher {
            return Err("only a dispatcher tells the person from its work; a chat answers in its own words".into());
        }
        let text = text.trim();
        if text.is_empty() {
            return Err("tell_user needs the words to say".into());
        }
        if slot.info.autopilot && kind == Kind::Question && super::autopilot::own_question::continuation(text) {
            return Err("Autopilot is on: continue the requested work. Ask only for a missing requirement or personal action.".into());
        }
        let text = nova_agent::cut(text, CHARS);
        // A tool call can be the only place it asks: a silent turn, with the person away,
        // still leaves a visible question. An existing personal card already owns its reply.
        if slot.info.autopilot && kind == Kind::Question && slot.info.asks.is_none()
            && !self.waiting_under(id).into_iter().filter_map(|task| self.personal_wait_text(task)).any(|q| q == text) {
            let slot = self.sessions.get_mut(&id).expect("the dispatcher was found above");
            slot.info.asks = Some(nova_agent::cut(&text, super::asks::read::QUESTION_CHARS));
            self.store.save(&slot.info, false);
            self.refresh_wait_notice(id);
            self.tell_watchers();
        }
        let Some(secretary) = self.secretary_listened(id) else {
            tracing::info!(id, ?kind, "tell: nobody talks with the secretary; the chat keeps it");
            return Ok(say::unheard_tell().to_string());
        };
        tracing::info!(id, secretary, ?kind, "tell: to the secretary");
        if let Some(s) = self.sessions.get_mut(&secretary) {
            // Each said once, beside the rest: two tells never replace each other; one thought, with its mark.
            let line = say::told(kind, &s.thoughts.give(vec![text]));
            s.updates.warn(id, line);
        }
        Ok(say::passed_tell().to_string())
    }

    /// The secretary `me` passed the person's words on to dispatcher `id`: its answer goes back to it.
    pub(super) fn relayed(&mut self, me: u64, id: u64) {
        if self.secretary_of(id) == Some(me) {
            self.relays.insert(id);
        }
    }

    /// Task `me` (a parent, a chat's voice, a dispatcher's secretary) says `text` to session `id` by the tasks' door.
    pub(super) fn say_by_task(&mut self, me: Option<u64>, id: u64, text: &str, files: Vec<Stored>, now: Instant) -> Result<(), String> {
        // A secretary's words to its dispatcher at work wait for its turn's end.
        if let Some(waits) = self.pass_on_at_work(me, id, text) {
            return waits;
        }
        // A voice passes on the person's word: the chat shows their own words instead ([`super::voice_feed`]).
        // Said in a turn the person's own words started, they are the person's ([`Brought::person`]).
        if me.is_some_and(|me| self.relayed_by_voice(me, id)) {
            self.carry(id, Brought { relayed: true, person: self.voice_heard_person(me), ..Default::default() });
        }
        let said = self.say(id, text, &files, now);
        // Never onto a later word of the person's own, whatever became of this one.
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.carried.relayed = false;
            slot.carried.person = false;
        }
        // A secretary passed the person's words on: the dispatcher's answer goes back to it.
        if let (Ok(()), Some(me)) = (&said, me) {
            self.relayed(me, id);
        }
        said
    }

    /// Voice `me` works in a turn the person's own words started: what it passes on now is theirs.
    fn voice_heard_person(&self, me: Option<u64>) -> bool {
        me.and_then(|me| self.sessions.get(&me)).is_some_and(|s| s.person_spoke())
    }

    /// Secretary `me` passes `text` on to its dispatcher `id`, whose turn runs: the words wait for that turn's end
    /// ([`Hub::pass_on_later`]) and are answered by a turn of their own. Said into the turn under way, the answer
    /// brought back was that turn's — the dispatcher's words on its tasks' news, not on the person's (review of
    /// 2026-11-25). `None`: not its secretary, or the dispatcher rests and hears them now.
    pub(super) fn pass_on_at_work(&mut self, me: Option<u64>, id: u64, text: &str) -> Option<Result<(), String>> {
        let me = me.filter(|me| self.secretary_of(id) == Some(*me))?;
        let waits = self.pass_on_later(id, text, self.voice_heard_person(Some(me)))?;
        tracing::info!(secretary = me, dispatcher = id, "secretary: the dispatcher is at work, the words wait for its turn's end");
        Some(waits)
    }

    /// What its secretary passed on to dispatcher `id` while it worked goes to it now, a turn of its own: its
    /// answer goes back to the secretary.
    pub(super) fn passed_on(&mut self, id: u64) {
        if self.secretary_of(id).is_some() {
            self.relays.insert(id);
        }
    }

    /// Dispatcher `id` came to rest: if its secretary passed something on to it, its answer goes back to the
    /// secretary — the text of the turn since its last message, `[молчу]` and nothing said being no answer.
    pub(super) fn tell_secretary(&mut self, id: u64) {
        if self.sessions.get(&id).is_some_and(|s| s.info.autopilot && s.round.pressed && s.info.asks.is_none()
            && matches!(super::asks::read::read(&s.turn_said()), super::asks::read::Reading::Asks(_) | super::asks::read::Reading::Maybe(_, true))) {
            return;
        }
        if !self.relays.remove(&id) {
            return;
        }
        let Some(slot) = self.sessions.get(&id) else { return };
        let seen = slot.journal.seen();
        let since = seen.iter().rposition(|e| matches!(e.item, Item::User { .. })).map_or(0, |at| at + 1);
        // Each entry is a message of its own (a tool call between them): apart, not glued into one word.
        let said = seen[since..]
            .iter()
            .filter_map(|e| match &e.item {
                Item::Agent { event: Event::Text { delta, .. } } => Some(delta.trim()),
                _ => None,
            })
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        let said = said.trim();
        let said = match said.is_empty() || nova_agent::wire::is_silent(said) {
            true => None,
            false => Some(parts(&nova_agent::cut(said, ANSWER_CHARS))),
        };
        let Some(s) = self.secretary_of(id).and_then(|s| self.sessions.get_mut(&s)) else { return };
        let line = match said {
            None => say::answered_nothing().to_string(),
            Some(parts) => say::answered(&s.thoughts.give(parts)),
        };
        s.updates.warn(id, line);
    }
}

/// The thoughts of `text`: a paragraph each, or an item of its list with what is under it. Each is brought with its
/// mark, so the service knows which the person heard ([`super::thoughts`]).
fn parts(text: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let item = item(line);
        if line.trim().is_empty() {
            open = false;
            continue;
        }
        match parts.last_mut() {
            Some(last) if open && !item => {
                last.push(' ');
                last.push_str(line.trim());
            }
            _ => parts.push(line.trim().to_string()),
        }
        open = true;
    }
    parts
}

/// `line` begins an item of a list at its left edge («- », «* », «• », «1. », «1) »); one further in is part of the
/// item above it.
fn item(line: &str) -> bool {
    if line.starts_with([' ', '\t']) {
        return false;
    }
    if ["- ", "* ", "• "].iter().any(|m| line.starts_with(m)) {
        return true;
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && [". ", ") "].iter().any(|m| line[digits..].starts_with(m))
}

#[cfg(test)]
mod tests {
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{
        tell::Kind,
        wire::{Item, Message, Request, Role},
        Autonomy, Event,
    };

    /// A long answer reaches the secretary whole, in parts it can keep track of: paragraphs and items, what is under an
    /// item staying with it; one paragraph stays as it is.
    #[test]
    fn an_answer_is_brought_in_thoughts() {
        let text = "Доску почистила.\nОсталось 14 заметок.\n\nОставила:\n- правило про git;\n  и коммиты\n- лицензию;\n1. решения\n\nВсё.";
        assert_eq!(
            super::parts(text),
            ["Доску почистила. Осталось 14 заметок.", "Оставила:", "- правило про git; и коммиты", "- лицензию;", "1. решения", "Всё."]
        );
        assert_eq!(super::parts("Принято.\nНичего не правим."), ["Принято. Ничего не правим."]);
    }

    /// What the agents were told that says `what`.
    fn told(w: &World, what: &str) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| s.contains(what)).cloned().collect()
    }

    fn dispatcher(w: &mut World) -> u64 {
        match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn side_regression_secretary_keeps_its_voice_login_and_respects_its_limit() {
        use nova_agent::{accounts::Accounts, role_agents::{AgentRef, AgentRole}, Limits};
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let provider = nova_agent::Provider::CLAUDE;
        let logins = Accounts::new(w.dir.join("accounts.json"));
        let account = logins.add(provider, "Voice").unwrap();
        w.hub.logins = logins;
        w.models.lock().unwrap().agents.set(AgentRole::Voice, Some(AgentRef::login(provider, Some(account.id))));
        let id = w.hub.secretary(d).unwrap();
        assert_eq!(w.hub.sessions[&id].info.account, Some(account.id));
        let login = (provider, Some(account.id));
        w.hub.on_accounts(vec![(login, "fixture@example.org".into())]);
        let now = crate::hub::now_ms() / 1000;
        let limits = |at| Limits { used_percent: 100.0, resets_at: Some(at), window: "seven_day".into() };
        w.hub.heard_limits(login, limits(now + 3600));
        assert!(w.hub.say_as(id, "Расскажи о работе", &[], None, w.now).is_err(), "the secretary accepted a turn on an exhausted login");
        assert!(w.fakes.lock().unwrap().configs.is_empty());
        w.hub.heard_limits(login, limits(now - 1));
        assert_eq!(w.ask(Request::say(id, "Расскажи о работе")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().configs.last().unwrap().account, Some(account.id));
    }

    #[test]
    fn one_secretary_per_dispatcher_no_task_of_it() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let Message::Created { id } = w.ask(Request::Companion { of: d }) else { panic!() };
        let Message::Created { id: again } = w.ask(Request::Companion { of: d }) else { panic!() };
        assert_eq!(id, again, "made on first use, then the same");
        let info = w.hub.sessions[&id].info.clone();
        assert_eq!((info.role, info.parent, info.voice_of), (Role::Companion, None, Some(d)), "no task of the dispatcher's");
        assert!(matches!(w.ask(Request::Companion { of: id }), Message::Error { .. }), "a secretary has none");
    }

    #[test]
    fn a_tell_reaches_the_secretary_only_while_someone_talks_through_it() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
        let tell = |w: &mut World, text: &str| w.ask(Request::TellUser { id: d, text: text.into(), kind: Kind::Result, about: vec![] });
        let unheard = tell(&mut w, "Задача 5 закончила.");
        assert!(matches!(&unheard, Message::Said { text } if text.contains("has not heard")), "{unheard:?}");
        assert!(w.hub.sessions[&s].updates.is_empty(), "nobody listens: the chat keeps it");
        w.ask(Request::Attach { id: s, after: 0 });
        assert!(matches!(tell(&mut w, "Задача 5 закончила."), Message::Said { text } if text.contains("secretary")));
        assert!(matches!(tell(&mut w, "Задача 6 ждёт вашего решения."), Message::Said { .. }));
        // The secretary is free: it is told at once; the next waits for its turn to end, neither replacing the other.
        w.later(crate::hub::updates::GAP);
        let five = told(&w, "Задача 5 закончила.");
        assert_eq!(five.len(), 1, "told once, while listened to: {five:?}");
        assert!(five[0].contains("Диспетчер просит сказать человеку"), "{five:?}");
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::updates::GAP);
        let both = told(&w, "Задача 6 ждёт вашего решения.");
        assert_eq!(both.len(), 1, "{both:?}");
        assert!(matches!(w.ask(Request::TellUser { id: s, text: "x".into(), kind: Kind::Result, about: vec![] }), Message::Error { .. }));
        assert!(matches!(tell(&mut w, "  "), Message::Error { .. }));
    }

    #[test]
    fn the_dispatchers_answer_to_what_the_secretary_passed_on_goes_back_to_it() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
        w.ask(Request::Attach { id: s, after: 0 });
        // A turn of its own work: nothing for the secretary.
        assert_eq!(w.ask(Request::say(d, "сам по себе")), Message::Ok);
        w.agent(Event::Text { id: "a".into(), delta: "Своя работа.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(told(&w, "Своя работа.").is_empty(), "the dispatcher's own work is not the secretary's news");
        // Passed on by the secretary: its answer comes back.
        w.hub.relayed(s, d);
        assert_eq!(w.ask(Request::say(d, "Запусти бэкенд")), Message::Ok);
        w.agent(Event::Text { id: "b".into(), delta: "Запустила задачу 9 на бэкенд.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::updates::GAP);
        let answer = told(&w, "Запустила задачу 9 на бэкенд.");
        assert!(answer.iter().any(|a| a.contains("Диспетчер ответил на переданное")), "{answer:?}");
        // Not by another session.
        w.hub.relayed(999, d);
        assert!(!w.hub.relays.contains(&d));
    }

    /// The voice passes words on in the person's name: they count as the person's own (a dispatcher may then lend the
    /// user's desktop off autopilot, `hub/user_desk`) only from a turn of the voice's that the person's own words began.
    #[test]
    fn words_passed_on_are_the_persons_only_from_a_turn_the_person_began() {
        const VOICE_PID: u32 = 5353;
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
        w.fakes.lock().unwrap().pid = Some(VOICE_PID);
        let door = w.client.clone().behind(crate::doors::Door::Task).with_chain(vec![VOICE_PID + 1, VOICE_PID, 1]);
        let rest = |w: &mut World, id: u64| w.hub.sessions.get_mut(&id).unwrap().turn_finished();
        assert_eq!(w.ask(Request::say(s, "проверь мой сайт у меня на столе")), Message::Ok);
        rest(&mut w, d);
        assert_eq!(w.ask_as(&door, Request::say(d, "Проверь сайт на столе пользователя")), Message::Ok);
        assert!(w.hub.sessions[&d].person_spoke(), "passed on from the person's own turn");
        // A turn of the voice's on the service's news: what it passes on then is not the person's.
        rest(&mut w, s);
        rest(&mut w, d);
        w.hub.say_as(s, "задача 3 закончила ход", &[], Some(nova_agent::wire::UPDATES), w.now).unwrap();
        assert_eq!(w.ask_as(&door, Request::say(d, "Проверь сайт на столе пользователя")), Message::Ok);
        assert!(!w.hub.sessions[&d].person_spoke(), "the voice's own turn is not the person asking");
        assert!(!w.hub.sessions[&d].carried.person, "nothing is left over for a later word");
    }

    /// Review 2 (#2195): the secretary passes the person's words on while the dispatcher is in a turn of its own (its
    /// tasks' news). The turn that then ends is the news turn: its words are not the answer to what was passed on.
    /// The words wait for that turn's end, become a turn of their own, and that turn's answer is what the secretary hears.
    #[test]
    fn review2_a_word_passed_on_mid_turn_is_answered_by_its_own_turn_not_the_one_under_way() {
        /// The pid of the secretary's agent, which its tools descend from.
        const VOICE_PID: u32 = 5252;
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
        w.ask(Request::Attach { id: s, after: 0 });
        w.fakes.lock().unwrap().pid = Some(VOICE_PID);
        assert_eq!(w.ask(Request::say(s, "Запусти бэкенд")), Message::Ok);
        w.fakes.lock().unwrap().pid = None;
        w.agent(Event::TurnFinished { ok: true, error: None });
        // The dispatcher is at its own work: a turn on its tasks' news.
        assert_eq!(w.ask(Request::say(d, "сам по себе")), Message::Ok);
        w.agent(Event::TurnStarted);
        // The secretary passes the person's words on by its door.
        let door = w.client.clone().behind(crate::doors::Door::Task).with_chain(vec![VOICE_PID + 1, VOICE_PID, 1]);
        assert_eq!(w.ask_as(&door, Request::say(d, "Запусти бэкенд")), Message::Ok);
        w.agent(Event::Text { id: "a".into(), delta: "Своя работа: CI зелёный.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::updates::GAP);
        let wrong = told(&w, "Своя работа: CI зелёный.");
        assert!(
            !wrong.iter().any(|a| a.contains("Диспетчер ответил на переданное")),
            "the news turn's words were brought as the answer to the person's words: {wrong:?}"
        );
        // The words went to the dispatcher once the turn under way ended, marked as passed on; their turn's answer comes back.
        let passed = w.hub.sessions[&d].journal.seen().iter().filter(|e| matches!(&e.item, Item::User { text, relayed: true, .. } if text == "Запусти бэкенд")).count();
        assert_eq!(passed, 1, "a turn of its own on the person's words");
        w.agent(Event::Text { id: "b".into(), delta: "Запустила задачу 9 на бэкенд.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::updates::GAP);
        let answer = told(&w, "Запустила задачу 9 на бэкенд.");
        assert!(answer.iter().any(|a| a.contains("Диспетчер ответил на переданное")), "{answer:?}");
    }

    /// 25.11: the marks the secretary tells the thoughts by never reach a chat or a voice; what of them the person did
    /// not hear goes ahead of its next message.
    #[test]
    fn the_marks_are_the_services_and_a_thought_not_heard_goes_ahead() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
        w.ask(Request::Attach { id: s, after: 0 });
        w.hub.relayed(s, d);
        assert_eq!(w.ask(Request::say(d, "Что с ключами?")), Message::Ok);
        w.agent(Event::Text { id: "a".into(), delta: "Ленты работают без ключей.\n\nДля Техаса нужна заявка.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::updates::GAP);
        let brought = told(&w, "[#1] Ленты работают без ключей.");
        assert!(brought.iter().any(|b| b.contains("[#2] Для Техаса нужна заявка.")), "a thought a line, each marked: {brought:?}");
        w.agent(Event::TurnStarted);
        w.agent(Event::Text { id: "m".into(), delta: "[#1] Ленты уже работают. [#2] Для Техаса нужна заявка.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let journaled: String = w.hub.sessions[&s]
            .journal
            .seen()
            .iter()
            .filter_map(|e| match &e.item {
                nova_agent::wire::Item::Agent { event: Event::Text { delta, .. } } => Some(delta.clone()),
                _ => None,
            })
            .collect();
        assert!(journaled.contains("Ленты уже работают. Для Техаса") && !journaled.contains("[#"), "{journaled}");
        let unheard = Request::Unheard { id: s, text: "Для Техаса нужна заявка.".into(), cut: false, rest: false };
        assert_eq!(w.ask(unheard), Message::Ok);
        assert_eq!(w.ask(Request::say(s, "А платно?")), Message::Ok);
        let next = told(&w, "А платно?");
        assert!(next.iter().any(|n| n.contains("has not heard yet: [#2] Для Техаса нужна заявка.") && !n.contains("[#1]")), "{next:?}");
    }
    /// Two messages of the dispatcher's turn (a tool call between) reach its secretary as two sentences.
    #[test]
    fn the_dispatchers_answer_keeps_its_messages_apart() {
        use nova_agent::Tool;
        let mut w = World::new(scratch());
        let dispatcher = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None };
        let Message::Created { id: d } = w.ask(dispatcher) else { panic!() };
        let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
        w.ask(Request::Attach { id: s, after: 0 });
        w.hub.relayed(s, d);
        assert_eq!(w.ask(Request::say(d, "Запусти бэкенд")), Message::Ok);
        w.agent(Event::Text { id: "b".into(), delta: "Запустила задачу 9.".into() });
        w.agent(Event::ToolStarted { id: "t1".into(), tool: Tool::Command { command: "ls".into(), cwd: None } });
        w.agent(Event::ToolFinished { id: "t1".into(), ok: true, output: String::new() });
        w.agent(Event::Text { id: "c".into(), delta: "Проверила: работает.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::updates::GAP);
        let told: Vec<String> = w.fakes.lock().unwrap().said.iter().filter(|t| t.contains("Проверила")).cloned().collect();
        assert!(!told.is_empty(), "the answer reached the secretary");
        assert!(told.iter().all(|t| t.contains("Запустила задачу 9.") && !t.contains("9.Проверила")), "{told:?}");
    }
}
