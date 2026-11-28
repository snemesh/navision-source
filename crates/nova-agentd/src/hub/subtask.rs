// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Subtasks of an ordinary task (`docs/system-brain/subtasks.md`): a chat
//! or a dispatcher's task starts another session under it
//! ([`Request::Subtask`]), on any CLI or its own server, never freer than
//! itself, and looks after it by its door ([`super::task_door`]). Here:
//! who may start one and how many ([`MAX_DEPTH`], [`AT_WORK`]; finished
//! ones stay open in any number until the user archives them), the request's key, the start itself (in a worktree of
//! its own when it writes), and stop and archive down the tree. What the
//! parent hears of its subtasks is [`super::parents`]'s, and the line of
//! every end of their work [`super::outcome`]'s.
//!
//! [`Request::Subtask`]: nova_agent::wire::Request::Subtask

use super::{no_session, worktree, Hub};
use nova_agent::{
    wire::{Message, Role, State},
    Autonomy, Provider,
};
use std::{sync::mpsc::Sender, time::Instant};

/// How deep subtasks go under a chat of the user's or a dispatcher's task:
/// a subtask may start its own, that one none.
///
/// - Why: a review of a review is rarely worth it, and each level is one
///   more agent on the user's subscription.
/// - What it cuts: a session this deep gets no tools to start subtasks,
///   its cage no door, and a request is refused.
/// - Who sees it: the agent, as the refusal; it does the work itself.
pub const MAX_DEPTH: usize = 2;

/// How many subtasks of one parent may be at work at once (working,
/// waiting for the user or for their server).
///
/// - Why: parallel agents on one subscription spend its limit together.
/// - What it cuts: the next start, refused until one of them is over.
/// - Who sees it: the agent, told to wait for one of its subtasks.
pub const AT_WORK: usize = 3;

/// What the hub keeps of a subtask: the key it was asked with and the
/// parent's turn that asked, so a request repeated within that turn (the
/// CLI retried its call) gives it again; and what it owes its parent
/// ([`super::outcome`]). Of every session: how many messages it was told,
/// each starting a turn, which its subtasks' keys count by (#1124). Not
/// kept over a restart: it is a new turn of every agent.
#[derive(Default)]
pub(super) struct Sub {
    pub key: Option<String>,
    /// It is the user's «Проверить и закрыть» of its parent, until its
    /// first turn is over ([`Sub::take_close`], [`super::close_check`]).
    pub closes: bool,
    /// It is a «Проверить и закрыть» subtask, for good ([`super::parents`]).
    pub close_check: bool,
    /// The number of the turn ([`Sub::turns`]) the user's press asked for.
    close_turn: u64,
    /// The parent's [`Sub::turns`] when it asked for this subtask.
    turn: u64,
    /// How many messages this session was told: the number of its turn.
    /// Counted where a turn starts, not where it ends: the hub ends some
    /// turns itself («Стоп» of an agent that reads nothing, a profile not
    /// read) with no event of the agent's.
    turns: u64,
    pub owe: super::outcome::Owe,
}

impl Sub {
    /// This session was told a message: its next call to start a subtask
    /// is new work, whatever its words.
    pub(super) fn told(&mut self) {
        self.turns += 1;
    }

    /// How many messages it was told.
    pub(super) fn turns(&self) -> u64 {
        self.turns
    }

    /// Its turn is over: whether it was the close check's own, the turn
    /// the user asked for. The mark goes either way, so no later turn —
    /// one a task or the dispatcher told it — archives anything.
    pub(super) fn take_close(&mut self) -> bool {
        std::mem::take(&mut self.closes) && self.turns == self.close_turn
    }

    /// The user pressed «Проверить и закрыть» again and this subtask is told
    /// what is missing now: its next turn is the one the press asked for.
    pub(super) fn arm_close(&mut self) {
        (self.closes, self.close_turn) = (true, self.turns + 1);
    }
}

/// A subtask as asked for ([`nova_agent::wire::Request::Subtask`]).
pub(super) struct Asked {
    pub parent: u64,
    pub task: String,
    pub provider: Option<Provider>,
    pub profile: Option<String>,
    pub model: Option<String>,
    pub cwd: Option<String>,
    pub plan: bool,
    pub key: Option<String>,
    pub closes: bool,
    /// The subscription it runs on (`None`: the CLI's main login).
    pub account: Option<u32>,
    /// Its effort (`None`: its role's).
    pub effort: Option<String>,
}

impl Hub {
    /// How many chats stand above session `id`: 0 for a chat of the
    /// user's or a dispatcher's task.
    fn depth(&self, id: u64) -> usize {
        use super::task_door::Tree;
        let above = self.above(id).unwrap_or_default();
        above.iter().filter(|p| self.sessions.get(p).is_some_and(|s| s.info.role == Role::Chat)).count()
    }

    /// Whether session `id` may start subtasks: a chat on this computer
    /// above [`MAX_DEPTH`].
    pub(super) fn may_delegate(&self, id: u64) -> bool {
        let Some(s) = self.sessions.get(&id) else { return false };
        s.info.role == Role::Chat && nova_agent::remote::of(&s.info.cwd).is_none() && self.depth(id) < MAX_DEPTH
    }

    /// Mark which sessions may start subtasks ([`Self::may_delegate`]),
    /// for their agents' next start.
    pub(super) fn mark_delegates(&mut self) {
        let marks: Vec<(u64, bool)> = self.sessions.keys().map(|&id| (id, self.may_delegate(id))).collect();
        for (id, delegates) in marks {
            if let Some(s) = self.sessions.get_mut(&id) {
                s.delegates = delegates;
            }
        }
    }

    /// [`nova_agent::wire::Request::Subtask`]: `Created` at once, or once
    /// its worktree is made.
    pub(super) fn subtask(&mut self, a: Asked, reply: &Sender<Message>, now: Instant) -> Result<Option<Message>, String> {
        let p = self.sessions.get(&a.parent).ok_or_else(|| no_session(a.parent))?;
        if p.info.role != Role::Chat {
            return Err("the dispatcher starts its tasks with start_task".into());
        }
        if !self.may_delegate(a.parent) {
            return Err(format!("subtasks go {MAX_DEPTH} levels deep at most, and run on this computer: do this part yourself"));
        }
        if a.task.trim().is_empty() {
            return Err("a subtask needs its task".into());
        }
        let kids = || self.sessions.values().filter(|s| s.info.parent == Some(a.parent));
        // A repeat is the same call within the parent's turn: in its next
        // turn the same words are new work (#1124), and a subtask over
        // already would never tell of it.
        let turn = p.sub.turns;
        if let Some(k) = a.key.as_deref().filter(|k| !k.is_empty()) {
            if let Some(again) = kids().find(|s| s.sub.key.as_deref() == Some(k) && s.sub.turn == turn) {
                return Ok(Some(Message::Created { id: again.info.id }));
            }
        }
        let busy = |s: &&super::Slot| {
            let working = matches!(s.info.state, State::Working | State::Waiting) || s.held || s.resolving.is_some();
            working || self.preparing.contains_key(&s.info.id)
        };
        let at_work = kids().filter(busy).count();
        if at_work >= AT_WORK {
            return Err(format!("{AT_WORK} subtasks are at work already: wait until one of them is over"));
        }
        // No bound on finished ones left open: they cost nothing, the archive
        // is the user's, and a bound stopped real work in the middle (15.11).
        // A parent on the user's own server keeps its words there.
        let profile = match (&p.info.profile, a.profile.filter(|x| !x.trim().is_empty())) {
            (Some(mine), Some(theirs)) if *mine != theirs => return Err(format!("this task runs on «{mine}»: its subtasks run there too")),
            (Some(mine), _) => Some(mine.clone()),
            (None, theirs) => theirs,
        };
        let autonomy = if a.plan && !a.closes { Autonomy::Plan } else { p.info.autonomy };
        let cwd = a.cwd.filter(|c| !c.trim().is_empty()).unwrap_or_else(|| p.info.cwd.clone());
        if nova_agent::remote::of(&cwd).is_some() {
            return Err("subtasks run on this computer".into());
        }
        let (provider, project) = (a.provider.unwrap_or(p.info.provider), p.project.clone());
        let id = self.create(provider, &cwd, a.model, autonomy, profile, Role::Chat, Some(a.parent))?;
        self.join_project(id, project);
        if let Some(s) = self.sessions.get_mut(&id) {
            (s.sub.key, s.sub.turn, s.sub.closes, s.sub.close_check, s.sub.close_turn) = (a.key, turn, a.closes, a.closes, 1);
            if a.effort.is_some() {
                s.info.effort = a.effort;
            }
        }
        if a.account.is_some() {
            self.use_login(id, a.account);
        }
        // One that writes works in a worktree of its own (made off the
        // actor); one in «План» reads its parent's folder as it is, and the
        // close check tidies that very folder.
        if autonomy != Autonomy::Plan && !a.closes {
            self.prepare(id, nova_agent::wire::Base::Head, worktree::After::Subtask(reply.clone(), a.task));
            return Ok(None);
        }
        self.say(id, &a.task, &[], now)?;
        Ok(Some(Message::Created { id }))
    }

    /// Subtask `id`'s worktree is made (or not): it is told its task now.
    pub(super) fn subtask_ready(&mut self, id: u64, task: &str, reply: Sender<Message>) {
        let told = self.say(id, task, &[], Instant::now());
        let _ = reply.send(told.map_or_else(|message| Message::Error { message }, |()| Message::Created { id }));
    }

    /// The sessions under `id`, at any depth, the deepest last.
    pub(super) fn under(&self, id: u64) -> Vec<u64> {
        let mut out: Vec<u64> = Vec::new();
        let mut level = vec![id];
        for _ in 0..8 {
            level = self.sessions.values().filter(|s| s.info.parent.is_some_and(|p| level.contains(&p)) && s.info.id != id).map(|s| s.info.id).collect();
            level.retain(|k| !out.contains(k));
            if level.is_empty() {
                break;
            }
            out.extend(&level);
        }
        out
    }

    /// «Стоп» on session `id`: it and the sessions under it that work
    /// stop; none of them wakes its parent with news of the stop, and `id`
    /// is not woken by theirs, until it is told something again.
    pub(super) fn stop_tree(&mut self, id: u64, now: Instant) -> Result<(), String> {
        self.interrupt(id, now)?;
        self.stopped_by_user(id);
        for k in self.under(id) {
            let busy = self.sessions.get(&k).is_some_and(|s| matches!(s.info.state, State::Working | State::Waiting) || s.held || s.resolving.is_some());
            self.stopped_by_user(k);
            if busy {
                if let Err(err) = self.interrupt(k, now) {
                    tracing::warn!(k, %err, "cannot stop a subtask");
                }
            }
            let parent = self.sessions.get(&k).and_then(|s| s.info.parent);
            if let Some(p) = parent.and_then(|p| self.sessions.get_mut(&p)) {
                p.updates.forget(k);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        doors::Door,
        hub::{updates::GAP, world::World},
        journal::tests::scratch,
        server::Client,
    };
    use nova_agent::{wire::Request, Approval, Event, Tool};
    use serde_json::json;

    /// The pid of chat 1's agent, which its tools descend from.
    const PARENT_PID: u32 = 4242;

    /// A chat at work, its agent's tools by the tasks' door.
    fn chat(w: &mut World) -> (u64, Client) {
        w.fakes.lock().unwrap().pid = Some(PARENT_PID);
        let id = w.create();
        assert_eq!(w.ask(Request::say(id, "добавь экспорт в CSV")), Message::Ok);
        w.fakes.lock().unwrap().pid = None;
        (id, w.client.clone().behind(Door::Task).with_chain(vec![PARENT_PID + 1, PARENT_PID, 1]))
    }

    fn ask(parent: u64, task: &str, plan: bool, key: Option<&str>) -> Request {
        Request::Subtask { parent, task: task.into(), provider: Some(Provider::CODEX), profile: None, model: None, cwd: None, plan, key: key.map(String::from), closes: false }
    }

    fn created(m: Message) -> u64 {
        match m {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        }
    }

    fn error(m: Message) -> String {
        match m {
            Message::Error { message } => message,
            other => panic!("not refused: {other:?}"),
        }
    }

    /// What chat `id`'s agent (the first one started) was told of its subtasks.
    fn told(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
    }

    fn question(id: &str) -> Event {
        let input = json!({"questions": [{"question": "Какой разделитель?", "options": [{"label": "Запятая"}, {"label": "Точка с запятой"}]}]});
        Event::Approval(Approval { id: id.into(), tool: Tool::Other { name: nova_agent::QUESTION_TOOL.into(), input }, reason: None })
    }

    #[test]
    fn a_task_starts_a_subtask_by_its_door_once_per_key() {
        let mut w = World::new(scratch());
        let (c, door) = chat(&mut w);
        assert!(w.fakes.lock().unwrap().configs[0].env.contains(&(nova_agent::wire::TASK_VAR.into(), c.to_string())), "its tools know who asks");
        let r = created(w.ask_as(&door, ask(c, "Сделай ревью экспорта", true, Some("ревью"))));
        let info = w.hub.list().into_iter().find(|i| i.id == r).unwrap();
        let parent = w.hub.list().into_iter().find(|i| i.id == c).unwrap();
        assert_eq!((info.parent, info.role, info.provider, info.autonomy), (Some(c), Role::Chat, Provider::CODEX, Autonomy::Plan));
        assert_eq!(info.cwd, parent.cwd, "in «План» it reads its parent's folder as it is");
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("Сделай ревью экспорта"), "told its task at once");
        assert_eq!(created(w.ask_as(&door, ask(c, "Сделай ревью ещё раз", true, Some("ревью")))), r, "a repeated call gives the same subtask");
        assert_eq!(w.hub.list().len(), 2);
        // It works by its door on its own subtask; nothing else.
        assert!(matches!(w.ask_as(&door, Request::Brief { id: r }), Message::Brief { .. }));
        let mine: Vec<u64> = match w.ask_as(&door, Request::List) {
            Message::Sessions { sessions, .. } => sessions.into_iter().map(|s| s.id).collect(),
            other => panic!("{other:?}"),
        };
        assert_eq!(mine.len(), 2, "itself and its subtask: {mine:?}");
        let other = w.create();
        assert!(error(w.ask_as(&door, Request::Brief { id: other })).contains("not this task's subtask"));
        assert!(error(w.ask_as(&door, ask(other, "x", true, None))).contains("under itself"));
        assert!(error(w.ask_as(&door, Request::Close { id: r })).contains("archive"));
        let stranger = w.client.clone().behind(Door::Task).with_chain(vec![99, 1]);
        assert!(error(w.ask_as(&stranger, Request::List)).contains("no task of this service asks"), "no «the only one» guess");
    }

    #[test]
    fn the_same_words_in_a_new_turn_start_a_new_subtask() {
        // #1124: «Прогони cargo test» again after the fixes, in the parent's next turn.
        let mut w = World::new(scratch());
        let (c, door) = chat(&mut w);
        let parent = w.fakes.lock().unwrap().voices[0].clone();
        let words = "Прогони cargo test и скажи результат";
        let r = created(w.ask_as(&door, ask(c, words, true, Some(words))));
        assert_eq!(created(w.ask_as(&door, ask(c, words, true, Some(words)))), r, "the CLI's retry within the turn: the same subtask");
        w.agent(Event::TurnFinished { ok: true, error: None });
        parent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        w.later(GAP);
        assert_eq!(w.ask(Request::say(c, "поправь и проверь снова")), Message::Ok);
        let told = || w.fakes.lock().unwrap().said.iter().filter(|s| *s == words).count();
        assert_eq!(told(), 1);
        let again = created(w.ask_as(&door, ask(c, words, true, Some(words))));
        assert_ne!(again, r, "a new turn's call is new work, not the old subtask's id");
        assert_eq!(w.fakes.lock().unwrap().said.iter().filter(|s| *s == words).count(), 2, "and it is told its task");
        // A turn the user stopped, with no event of the agent's: the next message is a new turn all the same.
        assert_eq!(w.ask(Request::Interrupt { id: c }), Message::Ok);
        assert_eq!(w.ask(Request::say(c, "ещё раз")), Message::Ok);
        assert_ne!(created(w.ask_as(&door, ask(c, words, true, Some(words)))), again);
    }

    #[test]
    fn a_chat_repeats_itself_by_its_door_and_nothing_else() {
        use nova_agent::repeat::{Every, Repeat};
        let mut w = World::new(scratch());
        let (c, door) = chat(&mut w);
        let daily = Repeat::new(Every::Day { at: 540 }, "Пришли сводку PR.");
        assert_eq!(w.ask_as(&door, Request::Repeat { id: c, repeat: Some(daily) }), Message::Ok, "«каждое утро», said in the chat");
        let set = w.hub.list().into_iter().find(|i| i.id == c).unwrap().repeat.expect("the header shows «Повторять»");
        assert_eq!((set.every, set.runs.len()), (Every::Day { at: 540 }, 1), "the work it does now is its first run");
        let s = created(w.ask_as(&door, ask(c, "ревью", true, None)));
        assert!(error(w.ask_as(&door, Request::Repeat { id: s, repeat: Some(Repeat::new(Every::Hour, "x")) })).contains("itself only"));
        assert!(error(w.ask_as(&door, Request::RunNow { id: c })).contains("Запустить сейчас"));
        assert_eq!(w.ask_as(&door, Request::Repeat { id: c, repeat: None }), Message::Ok);
        assert!(w.hub.list().into_iter().find(|i| i.id == c).unwrap().repeat.is_none(), "and takes it off");
    }

    #[test]
    fn a_subtask_is_never_freer_than_its_parent() {
        let mut w = World::new(scratch());
        let (c, door) = chat(&mut w);
        // One that writes works as freely as its parent (asking), in a worktree of its own when in git.
        let s = created(w.ask_as(&door, ask(c, "Напиши тесты экспорта", false, None)));
        let info = w.hub.list().into_iter().find(|i| i.id == s).unwrap();
        assert_eq!((info.autonomy, info.provider), (Autonomy::Ask, Provider::CODEX));
        assert!(w.fakes.lock().unwrap().said.iter().any(|t| t == "Напиши тесты экспорта"), "told once its folder is ready");
        assert!(error(w.ask_as(&door, Request::Configure { id: s, model: None, autonomy: Some(Autonomy::Auto) })).contains("user's choice"));
        assert!(error(w.ask_as(&door, Request::Configure { id: c, model: None, autonomy: Some(Autonomy::Auto) })).contains("user's choice"), "nor frees itself");
        let far = Request::Subtask { parent: c, task: "x".into(), provider: None, profile: None, model: None, cwd: Some("ssh://box/home".into()), plan: true, key: None, closes: false };
        assert!(error(w.ask_as(&door, far)).contains("this computer"));
        // A task on the user's own server keeps its subtasks there.
        let p = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        let on = |profile: Option<&str>| Request::Subtask { parent: p, task: "x".into(), provider: None, profile: profile.map(String::from), model: None, cwd: None, plan: true, key: None, closes: false };
        assert!(error(w.ask(on(Some("Local agent")))).contains("«Шлюз»"));
        let kept = created(w.ask(on(None)));
        w.resolved();
        assert_eq!(w.hub.list().into_iter().find(|i| i.id == kept).unwrap().profile.as_deref(), Some("Шлюз"));
    }

    #[test]
    fn subtasks_go_two_levels_deep_three_at_work_and_any_number_open() {
        let mut w = World::new(scratch());
        let (c, door) = chat(&mut w);
        let s = created(w.ask_as(&door, ask(c, "уровень 1", true, None)));
        let g = created(w.ask(ask(s, "уровень 2", true, None)));
        assert!(error(w.ask(ask(g, "уровень 3", true, None))).contains("2 levels deep"));
        let configs = w.fakes.lock().unwrap().configs.clone();
        let tools = |i: usize| configs[i].env.iter().any(|(k, _)| k == nova_agent::wire::TASK_VAR);
        assert_eq!((tools(0), tools(1), tools(2)), (true, true, false), "the last level gets no tools to start subtasks");
        // Three at work at once: s and two more; the fourth waits.
        created(w.ask(ask(c, "вторая", true, None)));
        created(w.ask(ask(c, "третья", true, None)));
        assert!(error(w.ask(ask(c, "четвёртая", true, None))).contains("3 subtasks are at work"));
        // Finished ones stay open until the user archives them, as many as
        // there are: a new one starts whenever fewer than three are at work.
        for i in 0..20 {
            let voices = w.fakes.lock().unwrap().voices.clone();
            for v in &voices[1..] {
                let _ = v.send(Event::TurnFinished { ok: true, error: None });
            }
            for _ in 1..voices.len() {
                w.next();
            }
            if let Message::Error { message } = w.ask(ask(c, &format!("ещё {i}"), true, None)) {
                panic!("subtask {i} with the others finished: {message}");
            }
        }
        assert!(w.hub.under(c).len() > 20, "every finished one is still open: {}", w.hub.under(c).len());
    }

    #[test]
    fn the_parent_hears_what_it_can_act_on_once_its_turn_is_over() {
        let mut w = World::new(scratch());
        let (c, door) = chat(&mut w);
        let parent = w.fakes.lock().unwrap().voices[0].clone();
        let s = created(w.ask_as(&door, ask(c, "Сделай ревью", true, None)));
        let child = w.fakes.lock().unwrap().voices[1].clone();
        // A permission is the user's: it wakes nobody.
        child.send(nova_agent::Event::Approval(Approval { id: "p1".into(), tool: Tool::Command { command: "cargo test".into(), cwd: None }, reason: None })).unwrap();
        w.next();
        parent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        w.later(GAP);
        assert!(told(&w).is_empty(), "a permission waits for the user: {:?}", told(&w));
        assert!(error(w.ask_as(&door, Request::Answer { id: s, approval: "p1".into(), decision: nova_agent::Decision::Allow })).contains("user's to answer"));
        assert!(error(w.ask_as(&door, Request::Reply { id: s, approval: "p1".into(), answers: vec!["да".into()] })).contains("user's to answer"));
        // A question is the parent's to answer: it wakes it, with the permission's line.
        child.send(question("q1")).unwrap();
        w.next();
        w.later(GAP);
        let heard = told(&w);
        assert_eq!(heard.len(), 1, "{heard:?}");
        assert!(heard[0].contains(&format!("Задача {s}")) && heard[0].contains("Какой разделитель?"), "{heard:?}");
        assert_eq!(w.ask_as(&door, Request::Reply { id: s, approval: "q1".into(), answers: vec!["Запятая".into()] }), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().replies.last(), Some(&("q1".to_string(), vec!["Запятая".to_string()])));
        // Its turn is over: the parent hears it when its own is.
        w.ask(Request::Answer { id: s, approval: "p1".into(), decision: nova_agent::Decision::Allow });
        child.send(Event::Text { id: "t".into(), delta: "Замечаний два.".into() }).unwrap();
        w.next();
        child.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        w.later(GAP);
        assert_eq!(told(&w).len(), 1, "never mid-turn");
        parent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        w.later(GAP);
        let heard = told(&w);
        assert_eq!(heard.len(), 2, "{heard:?}");
        assert!(heard[1].contains("Замечаний два."), "{heard:?}");
    }

    #[test]
    fn stop_and_archive_go_down_the_tree() {
        let mut w = World::new(scratch());
        let (c, door) = chat(&mut w);
        let parent = w.fakes.lock().unwrap().voices[0].clone();
        let s = created(w.ask_as(&door, ask(c, "ревью", true, None)));
        let g = created(w.ask(ask(s, "ревью ревью", true, None)));
        let child = w.fakes.lock().unwrap().voices[1].clone();
        // «Стоп» on the chat: its subtasks stop, and their stop wakes nobody.
        assert_eq!(w.ask(Request::Interrupt { id: c }), Message::Ok);
        for v in [&parent, &child] {
            v.send(Event::TurnFinished { ok: false, error: Some("interrupted".into()) }).unwrap();
            w.next();
        }
        w.later(GAP * 3);
        assert!(told(&w).is_empty(), "{:?}", told(&w));
        // The archive takes the whole tree.
        assert_eq!(w.ask(Request::CloseTree { id: c, with_work: true }), Message::Ok);
        let left: Vec<u64> = w.hub.list().into_iter().map(|i| i.id).collect();
        assert!(![c, s, g].iter().any(|id| left.contains(id)), "{left:?}");
    }

    #[test]
    fn the_dispatcher_hears_a_subtask_of_its_task_that_waits_for_the_user() {
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        w.ask(Request::say(d, "поставь задачу"));
        let dispatcher = w.fakes.lock().unwrap().voices[0].clone();
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        w.fakes.lock().unwrap().pid = Some(PARENT_PID);
        let task = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
        let t = created(w.ask(task));
        w.ask(Request::say(t, "экспорт"));
        w.fakes.lock().unwrap().pid = None;
        let door = w.client.clone().behind(Door::Task).with_chain(vec![PARENT_PID]);
        let s = created(w.ask_as(&door, ask(t, "ревью", true, None)));
        w.agent(nova_agent::Event::Approval(Approval { id: "p1".into(), tool: Tool::Command { command: "cargo test".into(), cwd: None }, reason: None }));
        dispatcher.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        w.later(GAP);
        let heard = told(&w);
        let line = heard.iter().find(|l| l.contains(&format!("→ Задача {s}"))).unwrap_or_else(|| panic!("{heard:?}"));
        assert!(line.contains(&format!("Задача {t}")) && line.contains("cargo test"), "{line}");
    }

    #[test]
    fn a_subtasks_news_for_its_parent_outlives_a_restart() {
        let mut w = World::new(scratch());
        let (c, door) = chat(&mut w);
        let s = created(w.ask_as(&door, ask(c, "ревью", true, None)));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(told(&w).is_empty(), "its parent works still");
        w.hub.shutdown();
        let dir = w.dir.clone();
        drop(w);
        let mut w = World::new(dir);
        assert!(w.hub.sessions[&c].delegates, "it may start subtasks again");
        w.later(GAP);
        let heard = told(&w);
        assert_eq!(heard.len(), 1, "{heard:?}");
        assert!(heard[0].contains(&format!("Задача {s} «ревью»: закончила")), "{heard:?}");
    }

    #[test]
    fn a_task_reads_its_subtasks_answer_whole() {
        let mut w = World::new(scratch());
        let (c, door) = chat(&mut w);
        let s = created(w.ask_as(&door, ask(c, "ревью", true, None)));
        let review = format!("Замечания: {}конец", "замечание; ".repeat(400));
        w.agent(Event::Text { id: "t".into(), delta: review.clone() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let text = |m: Message| match m {
            Message::Brief { brief } => brief.text,
            other => panic!("{other:?}"),
        };
        assert_eq!(text(w.ask_as(&door, Request::Brief { id: s })), review, "a review's every remark, by its parent's door");
        assert!(text(w.ask(Request::Brief { id: s })).chars().count() <= nova_agent::BRIEF_TEXT + 1, "a glance elsewhere");
    }
}
