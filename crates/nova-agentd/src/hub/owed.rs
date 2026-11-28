// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Questions of tasks owed to the user: a dispatcher put a task's question
//! (a card that waits: a permission or a question with options) to the
//! user, and the user did not hear it ([`Hub::unheard`]: they spoke over
//! it, the microphone paused, they cut it off). Being told so before the
//! next message was not enough: live 14.11 the dispatcher went on with the
//! user's new subject and never asked again, while task 368's card waited.
//!
//! So the service keeps such a question as owed ([`Updates::owe`]) and,
//! once the dispatcher is free (it answered what the user said now), tells
//! it again as its task's line, marked unheard: the dispatcher asks it
//! again. It is looked at when told, never before: a card answered
//! meanwhile — by the dispatcher's `answer_task` or the user's click — or a
//! task closed is dropped, so an answered question is never asked again.
//! Not heard again, it is owed again; it is never told as heard by the
//! service. Kept over a restart with the updates ([`super::promises`]).
//!
//! Which cards the unheard answer was about: those of the tasks its turn
//! was about — named in the message that started the turn (a task's line
//! «Задача N …»), or looked at or answered by the dispatcher in it (a tool
//! with the task's id). Only an answer with a question in its unheard part
//! owes anything: a result told unheard is the agent's to know, not a card.
//!
//! Told again is not yet asked again: live 14.11 (test project, 21:21) the
//! line went at once, the user's new words came into the same turn, and
//! the dispatcher answered only them («Четыре.»). So an owed question told
//! again is looked at when that turn is over ([`Retold`]): the dispatcher's
//! words since asked something — it was put; a new «не услышано» owes it
//! anew — or they did not, and it is told again, at most [`RETELLS`] times.
//! Then it is held, never closed by the count: unclosed until the card is
//! answered or gone, the person puts it off, or the dispatcher asks it; every
//! round's line of its task says it was not heard ([`Hub::owes`]).
//!
//! A question a task asked in words ([`super::asks`]) is owed the same
//! way, while the task rests on it: it has no card, and went unheard just
//! as a card's does.
//!
//! [`Hub::unheard`]: super::Hub
//! [`Updates::owe`]: super::updates::Updates::owe

use super::{updates::Retold, Hub};
use crate::words::tasks as say;
use nova_agent::{
    wire::{Entry, Item, Role},
    Event, Tool,
};

/// What a question in words is owed by: it has no card, so no approval's id.
const WORDS: &str = "words";
/// How many times an owed question is told again while the dispatcher's
/// turns ask nothing.
///
/// - Why: a model that keeps answering only the user's other words must
///   not be told the same line for ever; three turns is past any one
///   subject the user brought between.
/// - What it cuts: the telling; the card still waits, and its task's line
///   says so in every round.
/// - Who sees it: the service's log, as a warning with the task.
const RETELLS: u8 = 3;

impl Hub {
    /// Dispatcher `id`'s answer was not heard, and its unheard part asked
    /// something: each card of the tasks its turn was about that still
    /// waits is owed.
    pub(super) fn owe_unheard(&mut self, id: u64) {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.info.role == Role::Dispatcher) else { return };
        let entries = slot.journal.entries();
        // Every wait it looks after, also one its rounds tell no more ([`super::decisions`]).
        let mut tasks = self.open_tasks(id);
        tasks.extend(self.waiting_under(id));
        tasks.sort_unstable();
        tasks.dedup();
        let owed: Vec<(u64, String)> = tasks
            .into_iter()
            .filter(|t| about(entries, *t))
            .filter_map(|t| self.sessions.get(&t))
            .flat_map(|s| {
                // A question in words has no card: it is owed by this mark.
                let words = s.pending.is_empty() && s.info.waits_for_user();
                s.pending.iter().cloned().chain(words.then(|| WORDS.to_string())).map(move |a| (s.info.id, a))
            })
            .collect();
        if owed.is_empty() {
            return;
        }
        tracing::info!(id, ?owed, "owed: a task's question was not heard, told again once the dispatcher is free");
        if let Some(slot) = self.sessions.get_mut(&id) {
            for (task, approval) in owed {
                slot.updates.owe(task, &approval);
                slot.round.unheard(task); // the round that told it spent none of its repeats ([`super::decisions::repeat`])
            }
        }
    }

    /// Before dispatcher `id` is told its updates (it is free): each owed
    /// question told again is looked at — asked since, or answered, or
    /// gone: done; else owed again ([`RETELLS`]) — and each owed question
    /// whose card still waits becomes its task's line, marked unheard.
    pub(super) fn settle_owed(&mut self, id: u64) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let (owed, retold) = (slot.updates.take_owed(), slot.updates.take_retold());
        if owed.is_empty() && retold.is_empty() {
            return;
        }
        let Some(slot) = self.sessions.get(&id) else { return };
        let (entries, after) = (slot.journal.entries(), slot.journal.last_seq());
        let mut keep = Vec::new();
        let mut again: Vec<(u64, String, u8)> = owed.into_iter().map(|(t, a)| (t, a, 0)).collect();
        for r in retold {
            // Answered, gone or put off by the person: the debt is closed.
            if !self.waits(r.task, &r.approval) || self.is_put_off(r.task) {
                tracing::info!(id, task = r.task, "owed: the question was answered or put off");
                continue;
            }
            match asked_since(entries, r.after) {
                // Its turn is not over yet: looked at when it is.
                None => keep.push(r),
                Some(true) => tracing::info!(id, task = r.task, "owed: the question was asked again"),
                // Told often enough: held, unclosed, in every round's line and the list of decisions.
                Some(false) if r.tries >= RETELLS => keep.push(Retold { after, ..r }),
                Some(false) if r.tries + 1 >= RETELLS => {
                    tracing::warn!(id, task = r.task, tries = r.tries + 1, "owed: told again, never asked; held until answered or put off");
                    keep.push(Retold { after, tries: RETELLS, ..r });
                }
                Some(false) => again.push((r.task, r.approval, r.tries + 1)),
            }
        }
        again.retain(|(t, a, _)| self.waits(*t, a) && !self.is_put_off(*t));
        let mut lines: Vec<(u64, String)> = Vec::new();
        for (task, approval, tries) in again {
            if !lines.iter().any(|(t, _)| *t == task) {
                let Some(s) = self.sessions.get(&task) else { continue };
                lines.push((task, format!("{}, {}", s.update_line(), say::unheard_question())));
            }
            keep.push(Retold { task, approval, after, tries });
        }
        tracing::info!(id, told = lines.len(), "owed: questions not heard told again, the answered dropped");
        if let Some(slot) = self.sessions.get_mut(&id) {
            for (task, line) in lines {
                slot.updates.note(task, line);
            }
            for r in keep {
                slot.updates.retold(r);
            }
        }
    }

    /// Whether the person put task `task`'s wait off («Отложить», `ask_later`).
    fn is_put_off(&self, task: u64) -> bool {
        self.sessions.get(&task).is_some_and(|s| s.info.snoozed.is_some())
    }

    /// Whether dispatcher `id` owes the person task `task`'s question, not
    /// heard and not answered yet: its round's line and the list of
    /// decisions say so.
    pub(super) fn owes(&self, id: u64, task: u64) -> bool {
        self.sessions.get(&id).is_some_and(|d| d.updates.owes(task))
    }

    /// Whether task `task`'s card `approval` still waits for an answer.
    fn waits(&self, task: u64, approval: &str) -> bool {
        self.sessions.get(&task).is_some_and(|s| match approval {
            WORDS => s.info.asks.is_some() && s.info.waits_for_user(),
            _ => s.pending.iter().any(|a| a == approval),
        })
    }
}

/// Whether the dispatcher put something to the person after entry `after`
/// of `entries`, and they heard it: `None` while no turn of it has ended
/// since. What «put to the person» is, is read as where the debt begins
/// ([`super::asks::put`]): the same words open and close it. Words the
/// window said went unheard since closed nothing.
fn asked_since(entries: &[Entry], after: u64) -> Option<bool> {
    let since = || entries.iter().filter(move |e| e.seq > after);
    since().any(|e| matches!(e.item, Item::Agent { event: Event::TurnFinished { .. } })).then_some(())?;
    let put = since().any(|e| matches!(&e.item, Item::Agent { event: Event::Text { delta, .. } } if super::asks::put(delta)));
    Some(put && !since().any(|e| matches!(e.item, Item::Unheard { .. })))
}

/// Whether the dispatcher's latest turn in `entries` was about task `task`:
/// its line in the message that started the turn, or a tool of the turn
/// called with its id.
fn about(entries: &[Entry], task: u64) -> bool {
    let start = entries.iter().rposition(|e| matches!(e.item, Item::User { .. })).unwrap_or(0);
    let head = say::task(task);
    entries[start..].iter().any(|e| match &e.item {
        Item::User { text, .. } => text.lines().any(|l| l.starts_with(&format!("{head} «")) || l.starts_with(&format!("{head}:"))),
        Item::Agent { event: Event::ToolStarted { tool: Tool::Other { input, .. }, .. } } => input.get("id").and_then(|v| v.as_u64()) == Some(task),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        doors::Door,
        hub::world::{approval, World},
        journal::tests::scratch,
    };
    use nova_agent::{
        wire::{Message, Request, Role},
        Autonomy, Event, Provider, Tool,
    };

    /// A dispatcher, its task waiting on a card (told to the dispatcher,
    /// whose turn is under way), and the dispatcher's agent's voice.
    fn waiting_task(w: &mut World) -> (u64, u64, Voice) {
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(create) else { panic!() };
        assert_eq!(w.ask(Request::say(t, "проверь AirPods")), Message::Ok);
        let task = w.fakes.lock().unwrap().voices.len() - 1;
        w.agent(Event::TurnStarted);
        w.agent(approval("a1"));
        assert_eq!(told(w).len(), 1, "the card is news");
        let voices = w.fakes.lock().unwrap().voices.clone();
        let dispatcher = voices.into_iter().enumerate().filter(|(i, _)| *i != task).map(|(_, v)| v).next_back().unwrap();
        (d, t, Voice(dispatcher))
    }

    /// The dispatcher's agent, whichever agent started last.
    struct Voice(std::sync::mpsc::Sender<Event>);

    impl Voice {
        fn says(&self, w: &mut World, event: Event) {
            self.0.send(event).unwrap();
            w.next();
        }
    }

    /// What the dispatcher's agent was told by the service (the notes of
    /// what went unheard may stand ahead of it).
    fn told(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| s.contains(nova_agent::words::updates())).cloned().collect()
    }

    fn unheard(w: &mut World, d: u64, text: &str) {
        assert_eq!(w.ask(Request::Unheard { id: d, text: text.into(), cut: false, rest: false }), Message::Ok);
    }

    #[test]
    fn a_question_not_heard_comes_back_once_the_dispatcher_answered_the_new_words() {
        // 14.11, live: task 368's question went unheard, the user changed the
        // subject, and the dispatcher never asked again while the card waited.
        let mut w = World::new(scratch());
        let (d, t, v) = waiting_task(&mut w);
        v.says(&mut w, Event::Text { id: "m".into(), delta: "Можно выключить озвучку на десять секунд?".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        unheard(&mut w, d, "Можно выключить озвучку на десять секунд?");
        assert_eq!(w.ask(Request::say(d, "А что со сжатием контекста?")), Message::Ok);
        assert_eq!(told(&w).len(), 1, "not while it answers the user");
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        w.later(super::super::updates::GAP);
        let again = told(&w).pop().unwrap();
        assert_eq!(told(&w).len(), 2, "told again once free: {again}");
        assert!(again.contains(&format!("Задача {t} ")) && again.ends_with("вопрос не прозвучал человеку"), "{again}");
        // Asked this time, and not said unheard: nothing more.
        v.says(&mut w, Event::Text { id: "m2".into(), delta: "Задача всё ещё ждёт: выключить озвучку на десять секунд?".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        w.later(super::super::updates::GAP * 2);
        assert_eq!(told(&w).len(), 2);
    }

    #[test]
    fn a_question_told_again_into_the_turn_of_new_words_and_not_asked_is_told_again() {
        // 14.11 21:21, live on a test project: the line went at once, the
        // user's new words came into the same turn, and the answer was only
        // «Четыре.»: told is not asked.
        let mut w = World::new(scratch());
        let (d, t, v) = waiting_task(&mut w);
        v.says(&mut w, Event::Text { id: "m".into(), delta: "Разрешить?".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        w.later(super::super::updates::GAP);
        unheard(&mut w, d, "Разрешить?");
        assert_eq!(told(&w).len(), 2, "the dispatcher is free: told again at once");
        assert_eq!(w.ask(Request::say(d, "Сколько будет два плюс два?")), Message::Ok);
        let answer = |w: &mut World, n: &str, text: &str| {
            v.says(w, Event::Text { id: n.into(), delta: text.into() });
            v.says(w, Event::TurnFinished { ok: true, error: None });
            w.later(super::super::updates::GAP);
        };
        answer(&mut w, "a", "Четыре.");
        let again = told(&w).pop().unwrap();
        assert_eq!(told(&w).len(), 3, "its turn asked nothing: told again");
        assert!(again.contains(&format!("Задача {t} ")) && again.ends_with("вопрос не прозвучал человеку"), "{again}");
        answer(&mut w, "b", "Ещё задача ждёт: разрешить ей создать папку?");
        assert_eq!(told(&w).len(), 3, "asked: done");
    }

    #[test]
    fn a_question_never_asked_is_told_again_a_few_times_then_held_unclosed() {
        let mut w = World::new(scratch());
        let (d, t, v) = waiting_task(&mut w);
        v.says(&mut w, Event::Text { id: "m".into(), delta: "Разрешить?".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        w.later(super::super::updates::GAP);
        unheard(&mut w, d, "Разрешить?");
        for n in 0..6 {
            v.says(&mut w, Event::Text { id: format!("m{n}"), delta: "Хорошо.".into() });
            v.says(&mut w, Event::TurnFinished { ok: true, error: None });
            w.later(super::super::updates::GAP);
        }
        let again = told(&w).iter().filter(|m| m.contains("не прозвучал")).count();
        assert_eq!(again, usize::from(super::RETELLS), "told again {} times by itself", super::RETELLS);
        // Not closed by the count: still owed, in the list and in the next round.
        assert!(w.hub.owes(d, t), "held until answered or put off");
        let tools = w.client.clone().behind(Door::Dispatcher);
        let Message::Decisions { decisions } = w.ask_as(&tools, Request::Decisions) else { panic!() };
        assert!(decisions.iter().any(|x| x.id == t && x.unheard), "{decisions:?}");
        assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 1, reason: String::new() }), Message::Ok);
        w.later(super::super::rounds::SOONEST);
        let round = told(&w).pop().unwrap();
        assert!(round.lines().any(|l| l.starts_with(&format!("Задача {t} ")) && l.ends_with("вопрос не прозвучал человеку")), "{round}");
        v.says(&mut w, Event::Text { id: "r".into(), delta: "Хорошо.".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        assert!(w.hub.owes(d, t), "a round that asked nothing closes nothing");
        // The person puts it off: the debt is closed.
        assert_eq!(w.ask(Request::Snooze { id: t, until: Some(super::super::now_ms() + 2 * 3_600_000) }), Message::Ok);
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        w.later(super::super::updates::GAP);
        assert!(!w.hub.owes(d, t), "put off: closed");
    }

    #[test]
    fn a_held_question_closes_when_the_dispatcher_asks_it() {
        let mut w = World::new(scratch());
        let (d, t, v) = waiting_task(&mut w);
        v.says(&mut w, Event::Text { id: "m".into(), delta: "Разрешить?".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        w.later(super::super::updates::GAP);
        unheard(&mut w, d, "Разрешить?");
        for n in 0..4 {
            v.says(&mut w, Event::Text { id: format!("m{n}"), delta: "Хорошо.".into() });
            v.says(&mut w, Event::TurnFinished { ok: true, error: None });
            w.later(super::super::updates::GAP);
        }
        assert!(w.hub.owes(d, t));
        assert_eq!(w.ask(Request::say(d, "Что там с задачей?")), Message::Ok);
        v.says(&mut w, Event::Text { id: "q".into(), delta: "Она ждёт: разрешить ей создать папку?".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        assert!(!w.hub.owes(d, t), "asked: closed");
    }

    #[test]
    fn an_answered_card_is_never_asked_again() {
        let mut w = World::new(scratch());
        let (d, t, v) = waiting_task(&mut w);
        v.says(&mut w, Event::Text { id: "m".into(), delta: "Разрешаете?".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        unheard(&mut w, d, "Разрешаете?");
        assert_eq!(w.ask(Request::say(d, "Да, разрешаю.")), Message::Ok);
        // The user's «да» to the dispatcher is no answer to the card (#1782): they answer on it themselves.
        let tools = w.client.clone().behind(Door::Dispatcher);
        let answer = Request::Answer { id: t, approval: "a1".into(), decision: nova_agent::Decision::Allow };
        assert!(matches!(w.ask_as(&tools, answer.clone()), Message::Error { .. }));
        assert_eq!(w.ask(answer), Message::Ok);
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        assert!(told(&w).iter().all(|m| !m.contains("не прозвучал")), "{:?}", told(&w));
    }

    #[test]
    fn only_a_question_about_the_turn_s_tasks_is_owed() {
        let mut w = World::new(scratch());
        let (d, t, v) = waiting_task(&mut w);
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        let before = told(&w).len();
        // The rest of its answer, unheard after a start they heard, tells a result, no question: nothing owed.
        assert_eq!(w.ask(Request::Unheard { id: d, text: "Проверка идёт.".into(), cut: true, rest: false }), Message::Ok);
        // A question unheard in a turn the user started about something else.
        assert_eq!(w.ask(Request::say(d, "Как дела с моделями?")), Message::Ok);
        v.says(&mut w, Event::Text { id: "m".into(), delta: "Обновить список сейчас?".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        unheard(&mut w, d, "Обновить список сейчас?");
        w.later(super::super::updates::GAP * 2);
        assert_eq!(told(&w).len(), before, "the card of task {t} was not what went unheard");
        // A turn that looked at the task by its id: owed.
        assert_eq!(w.ask(Request::say(d, "А что с AirPods?")), Message::Ok);
        let look = Tool::Other { name: "dispatch · task_status".into(), input: serde_json::json!({ "id": t }) };
        v.says(&mut w, Event::ToolStarted { id: "s".into(), tool: look });
        v.says(&mut w, Event::ToolFinished { id: "s".into(), ok: true, output: "waiting for permission".into() });
        v.says(&mut w, Event::TurnFinished { ok: true, error: None });
        unheard(&mut w, d, "Перезапустить звук?");
        w.later(super::super::updates::GAP * 2);
        let again = told(&w).pop().unwrap();
        assert!(again.ends_with("вопрос не прозвучал человеку"), "{again}");
    }
}
