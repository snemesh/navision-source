// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the watchers hear of sessions besides the summary: a
//! [`Notice`] when a turn ends, fails or waits for an approval, and
//! [`NoticeKind::Over`] once the session has moved on from it (an approval
//! answered, a new turn, closed), so the shell takes back what it showed.
//! The hub says what happened and who shows the session now; whether it is
//! worth a banner is the shell's call (`nova-comp`'s `agents::notices`).

use super::{Hub, Slot};
use nova_agent::{
    wire::{Message, Notice, NoticeKind, Role, State},
    Event,
};
use std::collections::BTreeMap;

/// The notice an agent's `event` is worth, if any. A turn the user
/// interrupted (stopped, no error) is none: they did it themselves.
pub(super) fn kind_of(event: &Event) -> Option<NoticeKind> {
    match event {
        Event::TurnFinished { ok: true, .. } => Some(NoticeKind::Finished),
        Event::TurnFinished { ok: false, error: Some(_) } => Some(NoticeKind::Failed),
        Event::Approval(_) => Some(NoticeKind::Approval),
        _ => None,
    }
}

/// Whether a session told of with `kind` has moved on, now in `state`.
fn moved_on(kind: NoticeKind, state: State) -> bool {
    match kind {
        NoticeKind::Approval => state != State::Waiting,
        _ => matches!(state, State::Working | State::Waiting),
    }
}

/// The sessions whose news the watchers were told and not yet told is over.
#[derive(Default)]
pub struct Told(BTreeMap<u64, (NoticeKind, String)>);

impl Slot {
    /// Its notice of `kind` (the journal must be loaded: an agent's event
    /// keeps it so).
    pub(super) fn notice(&self, kind: NoticeKind) -> Notice {
        let mut notice = Notice::of(&self.brief(), kind, self.info.role, self.info.parent.is_some());
        notice.seen_by = self.subscribers.iter().filter_map(|c| c.pid).collect();
        notice
    }
}

impl Hub {
    /// Re-evaluate ownership when a switch changes or another card survives an answer.
    pub(super) fn refresh_wait_notice(&mut self, id: u64) {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.info.waits_for_user() && s.info.snoozed.is_none()) else { return };
        let kind = if slot.waits_for_answer() { NoticeKind::Approval } else { NoticeKind::Asks };
        self.tell_notice(slot.notice(kind));
    }

    /// Tell the watchers `notice`.
    pub(super) fn tell_notice(&mut self, mut notice: Notice) {
        if matches!(notice.kind, NoticeKind::Approval | NoticeKind::Asks) {
            if self.autopilot_handles_wait(notice.id) {
                if self.noticed.0.remove(&notice.id).is_some() {
                    self.send_over(notice.id);
                }
                return;
            }
            if let Some(text) = self.personal_wait_text(notice.id) {
                notice.text = nova_agent::cut(&text, nova_agent::notice::NOTICE_TEXT);
            }
        }
        // Reconciling an archive or finishing an unrelated task can refresh the same
        // personal question. The banner is already up; a different question still shows.
        if notice.role == Role::Dispatcher && notice.kind == NoticeKind::Asks
            && self.noticed.0.get(&notice.id).is_some_and(|(kind, text)| *kind == NoticeKind::Asks && *text == notice.text) {
            return;
        }
        // Independent work never takes back a dispatcher's unanswered question.
        if notice.role == Role::Dispatcher && notice.kind == NoticeKind::Finished
            && self.sessions.get(&notice.id).is_some_and(|s| s.info.autopilot && s.info.asks.is_some()) {
            return;
        }
        // A dispatcher that kept silent (what it heard was not for it) has nothing to show.
        if notice.role == Role::Dispatcher && nova_agent::wire::is_silent(&notice.text) {
            return;
        }
        // A chat's voice speaks in the window that talks through it: never a banner.
        if notice.role == Role::Companion {
            return;
        }
        // Who tells it already: a task's dispatcher someone follows, or one
        // that follows its tasks with nobody listening (its own answer is
        // the banner then); a dispatcher's own answer to whoever follows it.
        let dispatcher = |id| self.sessions.get(&id).filter(|s| s.info.role == Role::Dispatcher);
        notice.spoken = if notice.role == Role::Dispatcher {
            dispatcher(notice.id).is_some_and(|s| !s.subscribers.is_empty())
        } else {
            // It follows its tasks: it does not rest, or it is on autopilot ([`super::autopilot`]).
            let follows = |s: &super::Slot| !s.subscribers.is_empty() || !s.info.rest || s.info.autopilot;
            self.sessions.get(&notice.id).and_then(|s| s.info.parent).and_then(dispatcher).is_some_and(follows)
        };
        // A chat whose voice someone listens to: the voice tells it.
        let listened = self.companion_of(notice.id).and_then(|c| self.sessions.get(&c)).is_some_and(|c| !c.subscribers.is_empty());
        notice.spoken |= listened;
        self.send_notice(&notice);
        self.noticed.0.insert(notice.id, (notice.kind, if notice.kind == NoticeKind::Asks { notice.text } else { String::new() }));
    }

    /// The sessions told of that moved on or are gone: their news is over.
    pub(super) fn tell_over(&mut self) {
        let sessions = &self.sessions;
        let over: Vec<u64> = self.noticed.0.iter().filter_map(|(&id, (kind, _))| {
            let moved = sessions.get(&id).is_none_or(|s| {
                if *kind == NoticeKind::Asks && s.info.role == Role::Dispatcher && s.info.autopilot {
                    return s.info.asks.is_none();
                }
                moved_on(*kind, s.info.state)
            });
            moved.then_some(id)
        }).collect();
        for id in over {
            self.noticed.0.remove(&id);
            self.send_over(id);
        }
    }

    /// The news of session `id` is over: the shell takes back what it showed.
    fn send_over(&mut self, id: u64) {
        self.send_notice(&Notice { id, kind: NoticeKind::Over, title: String::new(), text: String::new(), role: Role::Chat, task: false, spoken: false, seen_by: Vec::new() });
    }

    /// Session `id` waits no more for the answer to the question it was told
    /// of ([`NoticeKind::Asks`]), with no change of state to show it: its banner goes.
    pub(super) fn asks_over(&mut self, id: u64) {
        if self.noticed.0.get(&id).is_some_and(|(kind, _)| *kind == NoticeKind::Asks) {
            self.noticed.0.remove(&id);
            self.send_over(id);
        }
    }

    /// Tell the watchers `notice` as it is, kept nowhere: news of a closed
    /// session that no later state takes back ([`super::worktree`]).
    pub(super) fn send_notice(&mut self, notice: &Notice) {
        if self.watchers.is_empty() {
            return;
        }
        let line = serde_json::to_string(&Message::Notice { notice: notice.clone() }).unwrap_or_default();
        self.watchers.retain(|c| c.send(line.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hub::world::{approval, World},
        journal::tests::scratch,
        server::Client,
    };
    use nova_agent::{wire::Request, Decision};
    use std::sync::mpsc::{self, Receiver};

    fn watcher(w: &mut World) -> Receiver<String> {
        let (tx, rx) = mpsc::sync_channel(64);
        let watcher = Client::new(90, tx, None);
        w.ask_as(&watcher, Request::Watch);
        rx
    }

    fn notices(rx: &Receiver<String>) -> Vec<Notice> {
        rx.try_iter()
            .filter_map(|l| match serde_json::from_str(&l).unwrap() {
                Message::Notice { notice } => Some(notice),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_autopilot_hears_a_users_chat_permission_now_and_only_personal_cards_show() {
        let mut w = World::new(scratch());
        let rx = watcher(&mut w);
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        w.ask(Request::Autopilot { id: d, on: true });
        let chat = w.create();
        w.ask(Request::say(chat, "проверь отчёт"));
        w.ask(Request::Attach { id: chat, after: 0 });
        let voice = w.fakes.lock().unwrap().speak.clone().unwrap();
        voice.send(approval("work")).unwrap();
        w.next();
        w.later(crate::hub::updates::GAP);
        assert!(w.fakes.lock().unwrap().said.iter().any(|s| s.contains(&format!("Задача {chat} ")) && s.contains("реши за него")));
        assert!(notices(&rx).iter().all(|n| n.id != chat || n.kind != NoticeKind::Approval));

        w.ask(Request::Autopilot { id: d, on: false });
        assert!(notices(&rx).iter().any(|n| n.id == chat && n.kind == NoticeKind::Approval));
        w.ask(Request::Autopilot { id: d, on: true });
        assert!(notices(&rx).iter().any(|n| n.id == chat && n.kind == NoticeKind::Over));

        let schema = serde_json::json!({"type":"object","properties":{"confirm":{"type":"boolean"}}});
        let (tool, _) = nova_agent::elicit::confirmation("tg", "Отправить в Семью?", "form", &schema).unwrap();
        voice.send(Event::Approval(nova_agent::Approval { id: "personal".into(), tool, reason: None })).unwrap();
        w.next();
        let personal = notices(&rx).into_iter().find(|n| n.id == chat && n.kind == NoticeKind::Approval).unwrap();
        voice.send(approval("another-work-card")).unwrap();
        w.next();
        assert!(notices(&rx).iter().all(|n| n.id != chat || n.kind == NoticeKind::Approval && n.text == personal.text));
        assert_eq!(w.ask(Request::Answer { id: chat, approval: "personal".into(), decision: Decision::Deny }), Message::Ok);
        assert!(notices(&rx).iter().any(|n| n.id == chat && n.kind == NoticeKind::Over));
    }

    #[test]
    fn a_personal_card_in_one_task_does_not_delay_another_tasks_permission() {
        use crate::doors::Door;
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        w.ask(Request::Autopilot { id: d, on: true });
        let start = |w: &mut World, text| {
            let cwd = std::env::temp_dir().to_string_lossy().into_owned();
            let made = Request::Create { provider: nova_agent::Provider::CLAUDE, cwd, model: None, autonomy: nova_agent::Autonomy::Auto,
                profile: None, role: Role::Chat, parent: Some(d) };
            let Message::Created { id } = w.ask(made) else { panic!() };
            let before = w.fakes.lock().unwrap().voices.len();
            assert_eq!(w.ask(Request::say(id, text)), Message::Ok);
            (id, w.fakes.lock().unwrap().voices[before].clone())
        };
        let (waiting, first) = start(&mut w, "Подготовь сообщение.");
        let (report, second) = start(&mut w, "Проверь отчёт.");
        let schema = serde_json::json!({"type":"object","properties":{"confirm":{"type":"boolean"}}});
        let (tool, _) = nova_agent::elicit::confirmation("tg", "Подтвердить отправку?", "form", &schema).unwrap();
        first.send(Event::Approval(nova_agent::Approval { id: "owner".into(), tool, reason: None })).unwrap();
        w.next();
        second.send(approval("run-check")).unwrap();
        w.next();
        let dispatcher = w.client.clone().behind(Door::Dispatcher);
        let allow = |id, token: &str| Request::Answer { id, approval: token.into(), decision: Decision::Allow };
        assert!(matches!(w.ask_as(&dispatcher, allow(waiting, "owner")), Message::Error { .. }));
        assert_eq!(w.ask_as(&dispatcher, allow(report, "run-check")), Message::Ok);
        second.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        assert!(w.hub.sessions[&waiting].info.waits_for_user());
        assert_eq!(w.hub.sessions[&report].info.state, State::Idle);
        assert_eq!(w.ask(allow(waiting, "owner")), Message::Ok);
        assert_eq!(w.hub.sessions[&waiting].info.state, State::Working);
    }

    #[test]
    fn a_dispatcher_following_its_tasks_tells_them_and_its_silence_shows_nothing() {
        let mut w = World::new(scratch());
        let rx = watcher(&mut w);
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let Message::Created { id: t } = w.ask(Request::Create { provider: nova_agent::Provider::CLAUDE, cwd, model: None, autonomy: nova_agent::Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) }) else { panic!() };
        w.ask(Request::say(t, "собери"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        let heard = notices(&rx);
        assert_eq!(heard.iter().map(|n| (n.id, n.spoken)).collect::<Vec<_>>(), [(t, true)], "nobody listens, yet the dispatcher tells it");
        // The dispatcher heard the news and keeps silent: no banner of it.
        w.agent(Event::Text { id: "m".into(), delta: nova_agent::wire::SILENT.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(notices(&rx).iter().all(|n| n.id != d || n.kind != NoticeKind::Finished));
        // Resting, its task's news is the task's own banner again.
        w.ask(Request::Rest { id: d, rest: true });
        w.ask(Request::say(t, "ещё"));
        let task_agent = w.fakes.lock().unwrap().voices[0].clone();
        task_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        assert!(notices(&rx).iter().any(|n| n.id == t && n.kind == NoticeKind::Finished && !n.spoken));
    }

    #[test]
    fn events_worth_a_notice() {
        assert_eq!(kind_of(&Event::TurnFinished { ok: true, error: None }), Some(NoticeKind::Finished));
        assert_eq!(kind_of(&Event::TurnFinished { ok: false, error: Some("529".into()) }), Some(NoticeKind::Failed));
        assert_eq!(kind_of(&Event::TurnFinished { ok: false, error: None }), None, "the user stopped it");
        assert_eq!(kind_of(&Event::TurnStarted), None);
        assert!(moved_on(NoticeKind::Approval, State::Working) && !moved_on(NoticeKind::Approval, State::Waiting));
        assert!(moved_on(NoticeKind::Finished, State::Working) && !moved_on(NoticeKind::Finished, State::Asleep));
    }

    #[test]
    fn watchers_hear_a_finished_turn_an_approval_and_when_it_is_over() {
        let mut w = World::new(scratch());
        let rx = watcher(&mut w);
        let id = w.create();
        // The window that shows the session, as the kernel names it.
        w.client = w.client.clone().with_pid(Some(4242));
        w.ask(Request::Attach { id, after: 0 });
        assert_eq!(w.ask(Request::say(id, "поставь ripgrep")), Message::Ok);
        w.agent(approval("a1"));
        let heard = notices(&rx);
        assert_eq!(heard.iter().map(|n| (n.id, n.kind, n.seen_by.clone())).collect::<Vec<_>>(), [(id, NoticeKind::Approval, vec![4242])]);
        assert_eq!(heard[0].text, "$ ls");
        w.ask(Request::Answer { id, approval: "a1".into(), decision: Decision::Allow });
        assert_eq!(notices(&rx).iter().map(|n| (n.id, n.kind)).collect::<Vec<_>>(), [(id, NoticeKind::Over)], "answered: the banner goes");
        w.agent(Event::Text { id: "m".into(), delta: "Поставил.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let heard = notices(&rx);
        assert_eq!(heard.iter().map(|n| (n.kind, n.text.as_str(), n.spoken)).collect::<Vec<_>>(), [(NoticeKind::Finished, "Поставил.", false)], "no dispatcher tells it");
        w.ask(Request::say(id, "ещё"));
        assert_eq!(notices(&rx).iter().map(|n| n.kind).collect::<Vec<_>>(), [NoticeKind::Over], "a new turn: the old news goes");
        w.agent(Event::TurnFinished { ok: false, error: None });
        assert!(notices(&rx).is_empty(), "stopped by the user: nothing to tell");
        w.ask(Request::say(id, "и ещё"));
        w.agent(Event::TurnFinished { ok: false, error: Some("API Error: 529 Overloaded".into()) });
        let heard = notices(&rx);
        assert_eq!(heard.iter().map(|n| (n.kind, n.text.as_str())).collect::<Vec<_>>(), [(NoticeKind::Failed, "API Error: 529 Overloaded")]);
        w.ask(Request::Close { id });
        assert_eq!(notices(&rx).iter().map(|n| n.kind).collect::<Vec<_>>(), [NoticeKind::Over], "closed: nothing of it stays");
    }
}
