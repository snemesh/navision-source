// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A task's turn that ended saying nothing is no news.
//!
//! A task that had nothing to tell — woken by its subtask's news, a round
//! or a returned pull request, with CI still running — ends its turn with
//! «`[молчу]`» or no words at all. Its line «закончила, ответ: «`[молчу]`»» woke
//! the dispatcher for a turn of its own, dozens of times an evening (tasks
//! 260, 268, 219, 216 on 2026-11-12, #1290): empty turns and tokens. An end that
//! says exactly «`[молчу]`»
//! settles what the task owes its parent with no line ([`super::outcome`]),
//! as the user's «Стоп» does, and no banner shows it; the journal keeps it.
//! An error, a crash, a question or a permission still goes as before. A
//! turn with no words at all is not silence: it worked with its tools and
//! ended, and a task that started it as a subtask waits for that end
//! (#1124, #1125); only the agent's own «`[молчу]`» says there is nothing.
//! A report with no news («жду CI», «сборка идёт») is the agent's to say as
//! «`[молчу]`»: its instructions tell it so ([`nova_agent::asks::TOLD`]).
//!
//! Silence is no news only while something will wake the task again (#2113):
//! work of its own in the background (a command, a subagent: its CLI answers
//! the end with a turn), or the turn was its answer to the service's news (a
//! subtask's, a returned pull request), which comes again. A task that ends a
//! turn of its work — the brief, its dispatcher's word, its CLI's own turn —
//! with «`[молчу]`» and nothing running stops for good: its dispatcher hears
//! it, in a line that says so ([`Slot::silent_rest`]), not «закончила».

use super::Slot;
use crate::words::tasks as say;
use nova_agent::{
    wire::{is_silent, Item, Role, State, TRAIN, UPDATES},
    Event,
};

impl Slot {
    /// Whether its turn, just ended well, said nothing its parent should
    /// hear: a task's (it has a parent), at rest with nothing waiting, its
    /// answer exactly «`[молчу]`», and something will wake it again
    /// ([`Slot::woken_again`]).
    pub(super) fn ended_quietly(&self) -> bool {
        self.silent_task(&self.brief().text) && self.woken_again()
    }

    /// The words of a task at rest whose latest answer is «`[молчу]`», in
    /// place of «закончила, ответ: «`[молчу]`»», which reads as work done:
    /// it waits for its work in the background, or nothing will wake it.
    pub(super) fn silent_rest(&self, brief: &nova_agent::Brief) -> Option<String> {
        if !self.silent_task(&brief.text) {
            return None;
        }
        Some(match self.background() {
            0 if self.job_end_unanswered() => say::silent_waits_background(1),
            0 => say::silent_nothing_runs().into(),
            n => say::silent_waits_background(n),
        })
    }

    /// A task at rest whose latest answer is exactly «`[молчу]`».
    fn silent_task(&self, answer: &str) -> bool {
        self.info.role == Role::Chat && self.info.parent.is_some() && self.info.state == State::Idle && is_silent(answer)
    }

    /// Something will start a turn of its by itself: work it left in the
    /// background or a job's end its CLI has yet to answer, or the turn
    /// answered the service's news, which comes again when there is any.
    fn woken_again(&self) -> bool {
        self.background() > 0 || self.job_end_unanswered() || self.turn_answered_news()
    }

    /// The latest turn began with a message of the service's news to it
    /// ([`UPDATES`], [`TRAIN`]); not with work given (the brief, its
    /// dispatcher's or the user's word, the limit's «go on»), nor a turn its
    /// CLI started by itself. The message comes before its CLI's start, when
    /// the news wakes a task asleep.
    fn turn_answered_news(&self) -> bool {
        let entries = self.journal.entries();
        let mut ends = 0;
        for entry in entries.iter().rev() {
            match &entry.item {
                Item::Agent { event: Event::TurnFinished { .. } } => {
                    ends += 1;
                    if ends > 1 {
                        return false;
                    }
                }
                Item::User { source, .. } => return matches!(source.as_deref(), Some(UPDATES | TRAIN)),
                _ => {}
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Message, NoticeKind, Request, Role},
        Autonomy, Event, Provider,
    };

    fn dispatcher(w: &mut World) -> u64 {
        match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        }
    }

    fn task(w: &mut World, parent: u64) -> u64 {
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let (provider, autonomy) = (Provider::CLAUDE, Autonomy::Auto);
        let made = Request::Create { provider, cwd, model: None, autonomy, profile: None, role: Role::Chat, parent: Some(parent) };
        let Message::Created { id } = w.ask(made) else { panic!() };
        assert_eq!(w.ask(Request::say(id, "почини CI")), Message::Ok);
        id
    }

    /// What the dispatcher's agent was told by the service.
    fn told(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
    }

    fn notices(rx: &std::sync::mpsc::Receiver<String>) -> Vec<nova_agent::wire::Notice> {
        rx.try_iter()
            .filter_map(|l| match serde_json::from_str(&l).unwrap() {
                Message::Notice { notice } => Some(notice),
                _ => None,
            })
            .collect()
    }

    /// Task `t`'s turn of work ends with a report, and the service brings it news: a turn answering it starts.
    fn news_comes(w: &mut World, t: u64) {
        w.agent(Event::Text { id: "r".into(), delta: "Сделала PR 2111, жду CI.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::updates::GAP * 2);
        w.fakes.lock().unwrap().said.clear();
        let now = w.now;
        w.hub.say_as(t, "[обновления задач]\nЗадача 99: работает", &[], Some(nova_agent::wire::UPDATES), now).unwrap();
        w.fakes.lock().unwrap().said.clear(); // what the task itself was told
    }

    #[test]
    fn a_turn_that_ends_in_silence_is_no_news_for_the_dispatcher() {
        for said in [nova_agent::wire::SILENT, " [молчу]\n"] {
            let mut w = World::new(scratch());
            let (tx, rx) = std::sync::mpsc::sync_channel(64);
            w.ask_as(&crate::server::Client::new(90, tx, None), Request::Watch);
            let d = dispatcher(&mut w);
            let t = task(&mut w, d);
            news_comes(&mut w, t);
            let _ = notices(&rx);
            w.agent(Event::Text { id: "m".into(), delta: said.into() });
            w.agent(Event::TurnFinished { ok: true, error: None });
            w.later(crate::hub::updates::GAP * 2);
            assert!(told(&w).is_empty(), "{said:?}: the dispatcher is not woken: {:?}", told(&w));
            assert!(w.hub.sessions[&d].updates.is_empty(), "{said:?}: nothing held for it either");
            assert!(!notices(&rx).iter().any(|n| n.id == t && n.kind == NoticeKind::Finished), "{said:?}: no «Готово» banner");
            assert!(w.hub.sessions[&t].journal.entries().iter().any(|e| matches!(&e.item, nova_agent::wire::Item::Agent { event: Event::TurnFinished { .. } })), "the journal keeps it");
        }
    }

    /// #2113: a task's turn of work (its brief) ends «[молчу]» with nothing of its own running: nothing will
    /// wake it, so its dispatcher hears that it stopped, not «закончила».
    #[test]
    fn silence_with_nothing_to_wake_the_task_goes_to_the_dispatcher() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d);
        w.agent(Event::Text { id: "m".into(), delta: nova_agent::wire::SILENT.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::updates::GAP * 2);
        let line = told(&w).into_iter().find(|l| l.contains(&format!("Задача {t}"))).expect("the dispatcher hears it");
        assert!(line.contains("ничего не идёт") && line.contains("сама не продолжит"), "{line}");
        assert!(!line.contains("закончила, ответ"), "not told as work done: {line}");
    }

    /// #2113: the same with a command of its own in the background (task 965 watching CI): its end wakes the
    /// task, so the silence is no news; its line, when asked, says what it waits for.
    #[test]
    fn silence_while_its_own_work_runs_in_the_background_is_no_news() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d);
        w.fakes.lock().unwrap().commands = 1;
        w.agent(Event::Text { id: "m".into(), delta: nova_agent::wire::SILENT.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::updates::GAP * 2);
        assert!(told(&w).is_empty(), "{:?}", told(&w));
        let line = w.hub.sessions[&t].update_line();
        assert!(line.contains("ждёт своей работы в фоне (1)") && !line.contains("закончила"), "{line}");
    }

    #[test]
    fn an_answer_an_error_or_a_crash_still_goes() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d);
        w.agent(Event::Text { id: "m".into(), delta: "Починил, PR 1290.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(told(&w).iter().any(|l| l.contains(&format!("Задача {t}")) && l.contains("PR 1290")), "{:?}", told(&w));
        // No words at all: it worked with its tools and ended — an end its parent waits for (#1124).
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(told(&w).iter().any(|l| l.contains(&format!("Задача {t}"))), "{:?}", told(&w));
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d);
        w.agent(Event::Text { id: "m".into(), delta: nova_agent::wire::SILENT.into() });
        w.agent(Event::TurnFinished { ok: false, error: Some("API Error: 529".into()) });
        assert!(told(&w).iter().any(|l| l.contains(&format!("Задача {t}")) && l.contains("529")), "a failure is news: {:?}", told(&w));
    }
}
