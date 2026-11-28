// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Проверить и закрыть» of a chat (`docs/brain-ui/sessions.md`): one press
//! of the user's, and the service looks itself, with no agent, whether the
//! chat's work is over ([`judge`]): nothing archiving would lose, merged,
//! installed where the project installs it, its last version checked live
//! by a test session that noted no bug ([`live`]), no question left to the
//! user. Then the chat goes to the archive with its whole tree by the
//! user's own path ([`Asked::Tree`] without the work), so the rules of «×»
//! hold: a tree where anything works stays open (only the user's word on
//! the card archives work, #1203), and the worktree, branch and build are
//! tidied behind the lease gate (`hub/worktree/lease.rs`), never under an
//! open session (#1161). No subtask is started and nothing more is asked.
//!
//! Otherwise one subtask is told what is missing, to finish what an agent
//! may and say plainly what is left for a person. It runs on the service
//! model of «Роли» («Служебная модель»: its agent, subscription, model and
//! effort, [`Hub::service_place`]), in the chat's own folder. Its «✅»
//! proves nothing by itself: on it the service looks again, and archives
//! only when the rule now finds nothing missing; any other answer, a failed
//! or stopped turn, or a later turn of the subtask (one a task told it)
//! leaves everything open. Only the user's window may ask for a close
//! check: the task door and the dispatcher's door refuse it (#1177).
//!
//! What is read (git, GitHub, the journals) is read on a thread ([`read`]),
//! after the journal's writes before are on disk; the actor finishes.
//!
//! [`Asked::Tree`]: super::archive::at_work::Asked::Tree

pub(super) mod install;
mod judge;
mod left;
mod live;
mod read;

use super::archive::at_work::Asked;
use super::{no_session, Hub};
use crate::actor::Msg;
use crate::words::close as w;
use nova_agent::{
    finished::Closing,
    role_agents::AgentRole,
    wire::{close_yes, Message, Role, SessionInfo},
    Provider,
};
use std::{sync::mpsc::Sender, time::Instant};

/// What the thread read of a chat, for the actor to finish.
pub struct Looked {
    id: u64,
    /// The close subtask whose «✅» asked for this look again; `None`: the user's press.
    after: Option<u64>,
    facts: judge::Facts,
    /// The tree as it was when the read began: each session and the number
    /// of its turns ([`Hub::turns_of_tree`]). Changed by the time the
    /// answer is back, what was read is old.
    tree: Vec<(u64, u64)>,
    reply: Option<Sender<Message>>,
}

/// Where the close subtask runs ([`Hub::service_place`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ServicePlace {
    pub provider: Provider,
    pub profile: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub account: Option<u32>,
}

impl Hub {
    /// Request::CloseCheck: chat `id` looked at, then archived or handed to
    /// a subtask ([`Hub::on_close_looked`]); at once only when its tree works.
    pub(super) fn close_check(&mut self, id: u64, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let s = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if s.info.role != Role::Chat {
            return Err(format!("session {id} is a dispatcher or a chat's voice: close it with «×»"));
        }
        if let Some(why) = self.at_work_said(id) {
            return Ok(Some(Message::CloseChecked { check: Closing { id, missing: vec![why], ..Closing::default() } }));
        }
        self.look_closing(id, None, Some(reply));
        Ok(None)
    }

    /// Who in `id`'s tree works now, in the user's words; `None`: all of it rests.
    fn at_work_said(&self, id: u64) -> Option<String> {
        let working = self.working_in(id);
        let named: Vec<String> = working.iter().map(|k| if k.title.trim().is_empty() { k.id.to_string() } else { format!("«{}»", k.title.trim()) }).collect();
        (!named.is_empty()).then(|| w::at_work(&named.join(", ")))
    }

    /// Read chat `id`'s work on a thread once the journal's writes before
    /// are on disk; the answer comes back as [`Msg::CloseLooked`].
    fn look_closing(&self, id: u64, after: Option<u64>, reply: Option<Sender<Message>>) {
        let Some(s) = self.sessions.get(&id) else { return };
        let tree: Vec<u64> = std::iter::once(id).chain(self.under(id)).collect();
        let members = tree
            .iter()
            .filter_map(|k| {
                let s = self.sessions.get(k)?;
                Some(read::Member { id: *k, cwd: s.info.cwd.clone(), journal: self.store.journal_file(*k), close: s.sub.close_check })
            })
            .collect();
        let asked = read::Asked {
            members,
            repos: self.project_of(&s.info).map(|p| self.folders_of_project(p)).unwrap_or_default(),
            others: self.others_at_work(id),
            asks: self.asks_in(id),
            after,
            pulls: self.pulls.0.clone(),
            installs: self.installs.clone(),
        };
        let (inbox, turns) = (self.inbox.clone(), self.turns_of_tree(id));
        self.store.after(move || {
            let back = reply.clone();
            let spawned = std::thread::Builder::new().name("nova-agentd-close-check".into()).spawn(move || {
                let facts = read::read(asked);
                let _ = inbox.send(Msg::CloseLooked(Box::new(Looked { id, after, facts, tree: turns, reply })));
            });
            if let Err(e) = spawned {
                tracing::warn!(id, %e, "the close check cannot read the chat's work");
                if let Some(back) = back {
                    let _ = back.send(Message::Error { message: crate::words::tree::thread_failed(&e) });
                }
            }
        });
    }

    /// Each session of `id`'s tree with the number of its turns: a new
    /// turn, a new subtask or one gone changes it.
    fn turns_of_tree(&self, id: u64) -> Vec<(u64, u64)> {
        std::iter::once(id).chain(self.under(id)).filter_map(|k| Some((k, self.sessions.get(&k)?.sub.turns()))).collect()
    }

    /// The questions the last answers of `id`'s tree left to the user. A
    /// close subtask's own answer is none: it reports what is left for a
    /// person, and what is left is this rule's to find — read as a question
    /// (2026-11-14, live), its report kept the chat it had just checked open.
    fn asks_in(&self, id: u64) -> Vec<String> {
        let tree = std::iter::once(id).chain(self.under(id));
        let asks = tree.filter_map(|k| self.sessions.get(&k).filter(|s| !s.sub.close_check)?.info.asks.clone());
        asks.filter(|q| !q.trim().is_empty()).collect()
    }

    /// Chat `id`'s work was read: archived when nothing is missing and its
    /// tree rests, else (on the user's press) handed to a close subtask.
    pub fn on_close_looked(&mut self, l: Looked) {
        let Looked { id, after, mut facts, tree, reply } = l;
        let send = |m: Message| {
            if let Some(r) = &reply {
                let _ = r.send(m);
            }
        };
        let Some(chat) = self.sessions.get(&id).map(|s| s.info.clone()) else {
            return send(Message::Error { message: no_session(id) });
        };
        // Something happened in the tree while its work was read (a turn
        // came and went, a subtask was made): what was read is old, read again.
        if self.turns_of_tree(id) != tree {
            tracing::info!(id, ?after, "the close check: the tree changed while it was read, read again");
            return self.look_closing(id, after, reply);
        }
        // A question is the actor's to know now.
        facts.asks = self.asks_in(id);
        let verdict = judge::judge(&facts);
        let all: Vec<String> = verdict.missing.iter().chain(&verdict.person).cloned().collect();
        let mut check = Closing { id, missing: all.clone(), facts: verdict.facts.clone(), ..Closing::default() };
        // It may have been told something while its work was read.
        if let Some(why) = self.at_work_said(id) {
            tracing::info!(id, ?after, "the close check: its tree works, left open");
            check.missing.push(why);
            return send(Message::CloseChecked { check });
        }
        if verdict.ready() {
            // Nobody waits for its worktree's look: what stays is kept.
            let (tx, _) = std::sync::mpsc::channel();
            match self.close_asked(id, Asked::Tree(false), &tx) {
                Ok(Some(Message::AtWork { .. })) => check.missing.push(self.at_work_said(id).unwrap_or_else(|| w::at_work("—"))),
                Ok(_) => {
                    tracing::info!(id, ?after, facts = ?verdict.facts, "the close check found the work done: archived with its tree");
                    check.archived = true;
                    self.tell_watchers();
                }
                Err(message) => return send(Message::Error { message }),
            }
            return send(Message::CloseChecked { check });
        }
        if let Some(sub) = after {
            tracing::info!(id, sub, missing = ?all, "the close subtask said yes, but the work still lacks: left open");
            // Said where the user reads the subtask's «✅»: why the chat stays.
            if let Some(slot) = self.sessions.get_mut(&sub) {
                slot.record(nova_agent::wire::Item::Agent { event: nova_agent::Event::Error(w::still_missing(&all.join("; "))) });
            }
            return;
        }
        // Only a person can take back what is left to a person (394): the
        // note names it, no agent is spent on it.
        if verdict.missing.is_empty() {
            tracing::info!(id, person = ?verdict.person, "the close check: left to a person, no subtask");
            return send(Message::CloseChecked { check });
        }
        let task = w::finish_task(chat.title.trim(), &chat.cwd, &listed(&all), &listed(&verdict.facts));
        // Pressed again: the close subtask it has is told what is missing now.
        let earlier = self.sessions.values().find(|s| s.info.parent == Some(id) && s.sub.close_check).map(|s| s.info.id);
        if let Some(sub) = earlier {
            if let Some(s) = self.sessions.get_mut(&sub) {
                s.sub.arm_close();
            }
            match self.say(sub, &task, &[], Instant::now()) {
                Ok(()) => check.subtask = Some(sub),
                Err(err) => tracing::info!(id, sub, %err, "the close check could not tell its subtask again"),
            }
            self.tell_watchers();
            return send(Message::CloseChecked { check });
        }
        let place = self.service_place(&chat);
        let (tx, _) = std::sync::mpsc::channel();
        let asked = super::subtask::Asked {
            parent: id,
            task,
            provider: Some(place.provider),
            profile: place.profile,
            model: place.model,
            cwd: None,
            plan: false,
            key: None,
            closes: true,
            account: place.account,
            effort: place.effort,
        };
        match self.subtask(asked, &tx, Instant::now()) {
            Ok(Some(Message::Created { id: sub })) => check.subtask = Some(sub),
            Ok(_) => {}
            // Too deep or too many: what is missing is said all the same.
            Err(err) => tracing::info!(id, %err, "the close check could not start its subtask"),
        }
        self.tell_watchers();
        send(Message::CloseChecked { check });
    }

    /// Where chat `chat`'s close subtask runs: on the service model «Роли»
    /// chose («Служебная модель»: its agent or, when that cannot work now,
    /// its fallback; its model and effort for that CLI); none chosen: the
    /// chat's own CLI and subscription with that CLI's service model. A chat
    /// on the user's own model server keeps its words there.
    pub(super) fn service_place(&self, chat: &SessionInfo) -> ServicePlace {
        if chat.profile.is_some() {
            return ServicePlace { provider: chat.provider, profile: chat.profile.clone(), model: chat.model.clone(), effort: None, account: None };
        }
        let chosen = (self.models)();
        let agent = chosen.agents.of(AgentRole::Naming).map(|r| r.pick(|a| self.works(a)).clone()).filter(|a| self.works(a));
        let (provider, profile, account) = match agent {
            Some(a) => (a.provider, a.profile, a.account),
            None => (chat.provider, None, chat.account),
        };
        let (model, effort) = if profile.is_some() { (None, None) } else { super::summary::service_model(provider, &chosen) };
        ServicePlace { provider, profile, model, effort, account }
    }

    /// Session `id`'s turn is over: the parent to look at again when it
    /// was the close subtask's own turn and said yes; `None` for any other.
    /// Asked before what the rest sends ([`Hub::rested`]).
    pub(super) fn close_checked(&mut self, id: u64) -> Option<u64> {
        let s = self.sessions.get_mut(&id)?;
        if !s.sub.take_close() {
            return None;
        }
        let parent = s.info.parent?;
        let brief = s.brief();
        if brief.error.is_some() || brief.stopped || !close_yes(&brief.text) {
            tracing::info!(parent, id, "the close subtask did not say yes: left open");
            return None;
        }
        Some(parent)
    }

    /// The close subtask `id` said yes: `parent` is looked at again, and
    /// archived only if nothing is missing now.
    pub(super) fn close_when_checked(&mut self, parent: u64, id: u64) {
        self.look_closing(parent, Some(id), None);
    }
}

/// Lines as a list the subtask reads.
fn listed(lines: &[String]) -> String {
    if lines.is_empty() {
        return "—".into();
    }
    lines.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::super::world::World;
    use crate::{doors::Door, journal::tests::scratch};
    use nova_agent::{
        finished::Closing,
        role_agents::AgentRef,
        wire::{Message, Request},
        Event, Provider, Tool,
    };
    use nova_words::lang::{with, Lang};
    use serde_json::json;

    fn check(w: &mut World, id: u64) -> Closing {
        match with(Lang::Ru, || w.ask(Request::CloseCheck { id })) {
            Message::CloseChecked { check } => check,
            other => panic!("{other:?}"),
        }
    }

    fn open(w: &mut World, id: u64) -> bool {
        w.hub.sessions.contains_key(&id)
    }

    fn agents(w: &World) -> usize {
        w.fakes.lock().unwrap().configs.len()
    }

    /// The last agent started calls `tool` with `input`, and it goes well.
    fn call(w: &mut World, n: &str, tool: Tool) {
        w.agent(Event::ToolStarted { id: n.into(), tool });
        w.agent(Event::ToolFinished { id: n.into(), ok: true, output: String::new() });
    }

    fn mcp(name: &str, input: serde_json::Value) -> Tool {
        Tool::Other { name: format!("nova · {name}"), input }
    }

    /// The last agent started answers `text` and ends its turn.
    fn answer(w: &mut World, text: &str) {
        w.agent(Event::Text { id: "t".into(), delta: text.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
    }

    /// A chat whose agent changed a file in its turn.
    fn edited(w: &mut World) -> u64 {
        let chat = w.create();
        assert_eq!(w.ask(Request::say(chat, "поправь")), Message::Ok);
        call(w, "e", Tool::Edit { path: "a.rs".into(), diff: None, files: Vec::new() });
        answer(w, "Готово");
        chat
    }

    /// The last agent ran a live test that finished.
    fn tested(w: &mut World, bug: bool) {
        call(w, "s", mcp("test_start", json!({"goal": "кнопка"})));
        if bug {
            call(w, "b", mcp("test_note", json!({"kind": "bug", "text": "мёртвая"})));
        }
        call(w, "f", mcp("test_finish", json!({"verdict": "Работает"})));
    }

    #[test]
    fn a_chat_that_changed_nothing_goes_at_once_with_no_subtask() {
        let mut w = World::new(scratch());
        let chat = w.create();
        assert_eq!(w.ask(Request::say(chat, "сколько места на диске?")), Message::Ok);
        answer(&mut w, "Свободно 120 ГБ");
        let before = agents(&w);
        let c = check(&mut w, chat);
        assert!(c.archived && c.subtask.is_none() && c.missing.is_empty(), "{c:?}");
        assert!(!open(&mut w, chat));
        assert_eq!(agents(&w), before, "no agent was started");
    }

    #[test]
    fn work_checked_live_goes_at_once_with_no_subtask() {
        let mut w = World::new(scratch());
        let chat = edited(&mut w);
        assert_eq!(w.ask(Request::say(chat, "проверь вживую")), Message::Ok);
        tested(&mut w, false);
        answer(&mut w, "Проверил");
        let before = agents(&w);
        let c = check(&mut w, chat);
        assert!(c.archived && c.subtask.is_none(), "{c:?}");
        assert!(c.facts.iter().any(|f| f == "Проверено вживую: Работает"), "{c:?}");
        assert_eq!((open(&mut w, chat), agents(&w)), (false, before));
    }

    #[test]
    fn work_not_checked_live_goes_to_a_subtask_on_the_service_model() {
        let mut w = World::new(scratch());
        {
            let mut m = w.models.lock().unwrap();
            m.naming.set(Provider::CLAUDE, Some("service-model".into()));
            m.efforts.naming.set(Provider::CLAUDE, Some("low".into()));
        }
        let chat = edited(&mut w);
        let c = check(&mut w, chat);
        let sub = c.subtask.expect("a subtask finishes what is missing");
        assert!(!c.archived && open(&mut w, chat), "{c:?}");
        assert!(c.missing.iter().any(|m| m.contains("живой проверки")), "{c:?}");
        let s = &w.hub.sessions[&sub].info;
        assert_eq!((s.parent, s.model.as_deref(), s.effort.as_deref()), (Some(chat), Some("service-model"), Some("low")), "«Служебная модель» of «Роли»");
        assert_eq!(s.cwd, w.hub.sessions[&chat].info.cwd, "in the chat's own folder");
        let told = w.fakes.lock().unwrap().said.last().cloned().unwrap();
        assert!(told.contains("Чего не хватает") && told.contains("живой проверки"), "{told}");
    }

    #[test]
    fn the_subtasks_yes_is_checked_again_and_archives_only_what_is_done() {
        let mut w = World::new(scratch());
        let chat = edited(&mut w);
        let sub = check(&mut w, chat).subtask.unwrap();
        // It says yes without a live check: the service finds it missing still.
        answer(&mut w, "✅ Закрываю\nНе проверено: ничего\nЗа человеком: ничего");
        with(Lang::Ru, || w.next());
        assert!(open(&mut w, chat) && open(&mut w, sub), "a word is no proof");
        let said = w.hub.sessions[&sub].journal.entries().iter().any(|e| {
            matches!(&e.item, nova_agent::wire::Item::Agent { event: Event::Error(t) } if t.starts_with("NovaOS проверила снова"))
        });
        assert!(said, "the subtask's chat says why it stays");

        let mut w = World::new(scratch());
        let chat = edited(&mut w);
        let sub = check(&mut w, chat).subtask.unwrap();
        tested(&mut w, false);
        answer(&mut w, "✅ Проверил вживую\nНе проверено: ничего\nЗа человеком: ничего");
        // Its report read as a question to the user is no reason to stay.
        w.hub.sessions.get_mut(&sub).unwrap().info.asks = Some("закрыть его или нет — решать вам".into());
        w.next();
        assert!(!open(&mut w, chat) && !open(&mut w, sub), "checked live now: archived with its tree");
    }

    #[test]
    fn pressed_again_the_same_subtask_is_told_and_its_yes_counts() {
        let mut w = World::new(scratch());
        let chat = edited(&mut w);
        let sub = check(&mut w, chat).subtask.unwrap();
        answer(&mut w, "❌ Не успел");
        let again = check(&mut w, chat);
        assert_eq!(again.subtask, Some(sub), "no second subtask");
        assert_eq!(w.hub.sessions.values().filter(|s| s.info.parent == Some(chat)).count(), 1);
        tested(&mut w, false);
        answer(&mut w, "✅ Проверил\nНе проверено: ничего\nЗа человеком: ничего");
        w.next();
        assert!(!open(&mut w, chat) && !open(&mut w, sub), "the press's turn may archive");
    }

    #[test]
    fn a_close_subtask_stays_one_over_a_restart() {
        let mut w = World::new(scratch());
        let chat = edited(&mut w);
        let sub = check(&mut w, chat).subtask.unwrap();
        answer(&mut w, "✅ Проверил\n- Окно с паролем: закрыть или нет — решать вам.");
        w.hub.keep_promises();
        // 2026-11-14, live: the mark lived in memory only; after the
        // service's restart the subtask's report kept the chat as a question
        // to the user, and the next press made a second subtask.
        let mut w = w.restart();
        w.hub.revive_promises(w.now);
        w.hub.sessions.get_mut(&sub).unwrap().info.asks = Some("закрыть или нет — решать вам".into());
        assert!(w.hub.sessions[&sub].sub.close_check, "its mark came back");
        let c = check(&mut w, chat);
        assert!(c.missing.iter().all(|m| !m.contains("Ждёт ответа")), "its report is no question: {c:?}");
        assert_eq!(c.subtask, Some(sub), "no second subtask");
    }

    #[test]
    fn what_was_read_before_the_tree_changed_is_read_again() {
        let mut w = World::new(scratch());
        let chat = w.create();
        let facts = super::judge::Facts { folders: Vec::new(), live: None, asks: Vec::new(), left: Vec::new(), report: None };
        let (tx, rx) = std::sync::mpsc::channel();
        // Read when the chat had told nothing yet: it has had a turn since.
        assert_eq!(w.ask(Request::say(chat, "привет")), Message::Ok);
        answer(&mut w, "Привет");
        w.hub.on_close_looked(super::Looked { id: chat, after: None, facts, tree: vec![(chat, 0)], reply: Some(tx) });
        assert!(rx.try_recv().is_err() && open(&mut w, chat), "nothing decided on an old read");
        w.next();
        assert!(matches!(rx.try_recv(), Ok(Message::CloseChecked { check }) if check.archived), "decided on a new one");
    }

    /// 394, 2026-11-14: its last answer listed what was left to the user;
    /// the button archived it all the same.
    #[test]
    fn what_the_chat_left_to_the_user_keeps_it_open_with_no_subtask() {
        let mut w = World::new(scratch());
        let chat = w.create();
        assert_eq!(w.ask(Request::say(chat, "архитектура")), Message::Ok);
        tested(&mut w, false);
        answer(&mut w, "Документ готов.\n\n## Что осталось за пользователем\n\n1. Срок доступа.\n8. Вливать ли PR 1494 в main.");
        let before = agents(&w);
        let c = check(&mut w, chat);
        assert!(!c.archived && c.subtask.is_none(), "{c:?}");
        assert!(c.missing.iter().any(|m| m.contains("8. Вливать ли PR 1494")), "{c:?}");
        assert_eq!((open(&mut w, chat), agents(&w)), (true, before), "nothing archived, no agent spent");
    }

    /// 422 and 423, 2026-11-14: the close subtasks said «✅» while their own
    /// reports said the point of the work was not checked live.
    #[test]
    fn a_subtasks_yes_with_something_unchecked_or_no_report_archives_nothing() {
        let cover = "✅ Пройдена.\n- Bluetooth-гарнитуру вживую не проверил.\nНе проверено: ничего\nЗа человеком: ничего";
        for said in ["✅ Пройдена.\nНе проверено: Bluetooth-гарнитура не подключена\nЗа человеком: ничего", "✅ Живая проверка пройдена", cover] {
            let mut w = World::new(scratch());
            let chat = edited(&mut w);
            let sub = check(&mut w, chat).subtask.unwrap();
            tested(&mut w, false);
            answer(&mut w, said);
            with(Lang::Ru, || w.next());
            assert!(open(&mut w, chat) && open(&mut w, sub), "{said}");
        }
    }

    /// Review of #1540: a «❌» of the close subtask was forgotten on the next
    /// press, and the tree could go with what it had left undone.
    #[test]
    fn a_close_subtasks_no_holds_on_the_next_press() {
        let mut w = World::new(scratch());
        let chat = edited(&mut w);
        let sub = check(&mut w, chat).subtask.unwrap();
        tested(&mut w, false);
        answer(&mut w, "❌ Нужна гарнитура.\nНе проверено: Bluetooth-гарнитура\nЗа человеком: ничего");
        let before = agents(&w);
        let c = check(&mut w, chat);
        assert!(!c.archived && c.missing.iter().any(|m| m.contains("Bluetooth")), "{c:?}");
        assert!(open(&mut w, chat) && open(&mut w, sub));
        assert_eq!(agents(&w), before, "nothing for an agent: no new turn");
    }

    #[test]
    fn a_live_check_that_noted_a_bug_is_not_done() {
        let mut w = World::new(scratch());
        let chat = edited(&mut w);
        assert_eq!(w.ask(Request::say(chat, "проверь")), Message::Ok);
        tested(&mut w, true);
        answer(&mut w, "Нашёл баг");
        let c = check(&mut w, chat);
        assert!(!c.archived && c.missing.iter().any(|m| m.contains("баги (1)")), "{c:?}");
    }

    #[test]
    fn a_question_left_to_the_user_keeps_it_open() {
        let mut w = World::new(scratch());
        let chat = w.create();
        assert_eq!(w.ask(Request::say(chat, "спроси меня")), Message::Ok);
        answer(&mut w, "Какой цвет?");
        w.hub.sessions.get_mut(&chat).unwrap().info.asks = Some("Какой цвет?".into());
        let c = check(&mut w, chat);
        assert!(!c.archived && c.missing == ["Ждёт ответа пользователя: Какой цвет?"], "{c:?}");
    }

    #[test]
    fn a_task_at_work_is_never_cut() {
        let mut w = World::new(scratch());
        let chat = w.create();
        assert_eq!(w.ask(Request::say(chat, "ещё одно")), Message::Ok);
        let before = agents(&w);
        let c = check(&mut w, chat);
        assert!(!c.archived && c.subtask.is_none() && c.missing[0].starts_with("Сейчас работают"), "{c:?}");
        assert_eq!((open(&mut w, chat), agents(&w)), (true, before));
    }

    #[test]
    fn work_anywhere_in_the_tree_keeps_it_open_for_the_users_card() {
        let mut w = World::new(scratch());
        let chat = w.create();
        let other = w.create();
        w.hub.sessions.get_mut(&other).unwrap().info.parent = Some(chat);
        assert_eq!(w.ask(Request::say(other, "работай")), Message::Ok);
        let c = check(&mut w, chat);
        assert!(!c.archived && open(&mut w, chat) && open(&mut w, other), "a subtask at work is cut only on the user's word (#1203)");
    }

    #[test]
    fn only_the_turn_the_user_asked_for_may_archive() {
        let mut w = World::new(scratch());
        let chat = edited(&mut w);
        let sub = check(&mut w, chat).subtask.unwrap();
        let sub_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
        answer(&mut w, "❌ Пока нельзя");
        // Told again — by a task's door or anyone — it is a chat like any other.
        assert_eq!(w.ask(Request::say(sub, "Проверь вживую и скажи, что можно")), Message::Ok);
        for e in [
            Event::ToolStarted { id: "s".into(), tool: mcp("test_start", json!({})) },
            Event::ToolFinished { id: "s".into(), ok: true, output: String::new() },
            Event::ToolStarted { id: "f".into(), tool: mcp("test_finish", json!({"verdict": "ок"})) },
            Event::ToolFinished { id: "f".into(), ok: true, output: String::new() },
            Event::Text { id: "t2".into(), delta: "✅ Закрываю".into() },
            Event::TurnFinished { ok: true, error: None },
        ] {
            sub_agent.send(e).unwrap();
            w.next();
        }
        assert!(!w.next_for(std::time::Duration::from_millis(300)), "nothing is looked at again");
        assert!(open(&mut w, chat) && open(&mut w, sub), "a later turn's yes archives nothing");
    }

    #[test]
    fn an_older_windows_close_subtask_is_the_services_check_too() {
        let mut w = World::new(scratch());
        let chat = w.create();
        let ask = Request::Subtask { parent: chat, task: "можно?".into(), provider: None, profile: None, model: None, cwd: None, plan: false, key: None, closes: true };
        assert!(matches!(w.ask(ask), Message::CloseChecked { check } if check.archived));
    }

    #[test]
    fn an_ordinary_subtask_saying_yes_closes_nothing() {
        let mut w = World::new(scratch());
        let chat = w.create();
        let ask = Request::Subtask { parent: chat, task: "ревью".into(), provider: Some(Provider::CODEX), profile: None, model: None, cwd: None, plan: true, key: None, closes: false };
        assert!(matches!(w.ask(ask), Message::Created { .. }));
        answer(&mut w, "✅ всё хорошо");
        assert!(open(&mut w, chat));
    }

    #[test]
    fn an_agent_may_not_ask_for_a_close_check() {
        let mut w = World::new(scratch());
        let chat = w.create();
        let door = w.client.clone().behind(Door::Task);
        assert!(matches!(w.ask_as(&door, Request::CloseCheck { id: chat }), Message::Error { .. }));
        let old = Request::Subtask { parent: chat, task: "x".into(), provider: None, profile: None, model: None, cwd: None, plan: false, key: None, closes: true };
        assert!(matches!(w.ask_as(&door, old), Message::Error { .. }));
        assert!(open(&mut w, chat));
    }

    #[test]
    fn the_service_models_agent_runs_the_subtask_and_a_server_chat_keeps_its_server() {
        let mut w = World::new(scratch());
        w.hub.set_routine_kinds(std::sync::Arc::new(|_| Some(Provider::CLAUDE)));
        w.models.lock().unwrap().agents.set(nova_agent::role_agents::AgentRole::Naming, Some(AgentRef::server(Provider::CLAUDE, "Шлюз")));
        let id = w.create();
        let chat = w.hub.sessions[&id].info.clone();
        let p = w.hub.service_place(&chat);
        assert_eq!((p.provider, p.profile.as_deref(), p.model), (Provider::CLAUDE, Some("Шлюз"), None));
        let on_server = w.hub.service_place(&nova_agent::wire::SessionInfo { profile: Some("Мой".into()), ..chat });
        assert_eq!(on_server.profile.as_deref(), Some("Мой"), "its words stay on the user's server");
    }

    /// A dry run of the rule on a real chat: `NOVA_CLOSE_DRY="cwd|journal"`.
    /// Reads git, GitHub and the journal, archives nothing.
    #[test]
    #[ignore = "reads this machine's chats, git and GitHub"]
    fn dry_run_on_a_real_chat() {
        let Ok(spec) = std::env::var("NOVA_CLOSE_DRY") else { return };
        let (cwd, journal) = spec.split_once('|').unwrap();
        let asked = super::read::Asked {
            members: vec![super::read::Member { id: 0, cwd: cwd.into(), journal: journal.into(), close: false }],
            after: None,
            repos: Vec::new(),
            others: Vec::new(),
            asks: Vec::new(),
            pulls: std::sync::Arc::new(nova_agent::work::Gh),
            installs: std::sync::Arc::new(super::install::NovaRelease::default()),
        };
        let facts = super::read::read(asked);
        let v = with(Lang::Ru, || super::judge::judge(&facts));
        println!("tips {:?}\ninstall {:?}\nlive {:?}\n{v:#?}", facts.folders[0].tips, facts.folders[0].install, facts.live);
    }
}
