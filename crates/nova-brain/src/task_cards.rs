// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The cards of the shown chat's subtasks that wait for the user, drawn
//! and answered where the user is (#1782): in a dispatcher's chat, the way
//! Claude Code lifts a subagent's permission prompt into the main
//! conversation. Off «Автопилот» the dispatcher may not answer them
//! (`nova-agentd`'s `hub/users_answer`), so the user answers here, by
//! their own door, bound to the task's id and the card's: a permission
//! by `Answer`, a question by `Reply`, a question in words by a message to
//! that task. Nothing goes through the dispatcher.
//!
//! What a task waits for comes with its brief ([`nova_agent::Brief`]'s
//! `pending`, the card whole in [`Waiting::tool`]). A brief is asked when
//! the list says a task began to wait, or changed while it waits — the
//! list's own news, never a timer — and once per such change.

use crate::io::Req;
use crate::question::{self, Question};
use crate::talk::TaskRead;
use crate::{BrainApp, Decision, SessionInfo, Tool};
use nova_agent::{follow::Follow, Brief, Waiting};
use std::collections::HashMap;

nova_words::phrases! {
    fn remove_reply_attachments() {
        ru: "Снимите вложения, чтобы ответить на карточку.",
        en: "Remove the attachments to answer the card.",
        uk: "Вилучіть вкладення, щоб відповісти на картку.",
        sk: "Ak chcete odpovedať na kartu, odstráňte prílohy.",
    }
}

/// What one waiting task's card asks.
#[derive(Debug, Clone, PartialEq)]
pub enum TaskCard<'a> {
    /// Its brief has not come, or its card is not in the service's memory:
    /// the line it waits with; the task's own chat answers it.
    Line(&'a str),
    /// A permission: what the task wants to do.
    Permission { approval: &'a str, tool: &'a Tool, reason: Option<&'a str> },
    /// A question with options.
    Question { approval: &'a str, questions: Vec<Question> },
    /// A question in words at the end of its answer.
    Asks(&'a str),
}

/// What the window knows of the waiting tasks' cards.
#[derive(Debug, Default)]
pub(crate) struct TaskCards {
    /// Each waiting task's `updated` its brief was asked at.
    asked: HashMap<u64, i64>,
    /// What each waits for, from its latest brief.
    cards: HashMap<u64, Vec<Waiting>>,
    /// The task whose card is shown, chosen among several.
    shown: Option<u64>,
    /// The task the composer's next message answers, in the user's own words.
    replying: Option<u64>,
    /// Tasks asking in words that were answered here: not drawn again
    /// while the list still says they wait.
    told: std::collections::HashSet<u64>,
    /// Cards answered here (approval, its task), until a brief no longer lists them: a brief the
    /// worker read before it sent the answer does not bring the card back (as «Задачи» do).
    answered: HashMap<String, u64>,
    /// What the voice reads of the tasks asking in words ([`crate::voiced_tasks`]).
    pub(crate) words: crate::voiced_tasks::Words,
}

impl TaskCards {
    /// The waiting tasks are `waiting` (id, updated): those whose brief is
    /// not asked for this change yet are returned, the rest forgotten.
    fn listed(&mut self, waiting: &[(u64, i64)], asking: &[u64]) -> Vec<u64> {
        self.told.retain(|id| asking.contains(id));
        self.asked.retain(|id, _| waiting.iter().any(|(w, _)| w == id));
        self.cards.retain(|id, _| waiting.iter().any(|(w, _)| w == id));
        self.answered.retain(|_, id| waiting.iter().any(|(w, _)| w == id));
        self.shown = self.shown.filter(|id| waiting.iter().any(|(w, _)| w == id));
        self.replying = self.replying.filter(|id| asking.contains(id) || waiting.iter().any(|(w, _)| w == id));
        waiting.iter().filter(|(id, updated)| self.asked.insert(*id, *updated) != Some(*updated)).map(|(id, _)| *id).collect()
    }

    /// Card `approval` of task `id` was answered here: it is not drawn again.
    fn answered(&mut self, id: u64, approval: &str) {
        self.answered.insert(approval.to_string(), id);
        if let Some(cards) = self.cards.get_mut(&id) {
            cards.retain(|w| w.id != approval);
        }
        if self.replying == Some(id) {
            self.replying = None;
        }
    }
}

impl BrainApp {
    /// The subtasks at any depth under the shown chat that wait for the
    /// user — a card, or a question asked in words (#1280) — in the order
    /// the sessions are listed.
    pub fn waiting_tasks(&self) -> Vec<&SessionInfo> {
        self.current.map_or_else(Vec::new, |top| self.waiting_under(top))
    }

    /// The same under chat `top`.
    fn waiting_under(&self, top: u64) -> Vec<&SessionInfo> {
        let under = |s: &SessionInfo| {
            let mut parent = s.parent;
            // A parent's chain is short; the bound keeps a loop of bad data finite.
            for _ in 0..self.sessions.len() {
                match parent {
                    Some(p) if p == top => return true,
                    Some(p) => parent = self.sessions.iter().find(|i| i.id == p).and_then(|i| i.parent),
                    None => return false,
                }
            }
            false
        };
        let tasks = self.sessions.iter().filter(|s| s.waits_for_user() && s.id != top && under(s));
        tasks.chain(self.voice_waiting(top)).collect()
    }

    /// Chat `top`'s own voice — its companion, a dispatcher's secretary — when its card waits (#2846). A voice is a
    /// session the lists never show ([`crate::talk`]'s `keep_companions_out`), so its card has no chat of its own to
    /// be drawn in: it is drawn in the chat it speaks for, like a task's. Read aloud it is not, as a task's is: the
    /// talk follows the voice's own journal and says its phrase for the card ([`crate::talk`]'s `asks`).
    fn voice_waiting(&self, top: u64) -> impl Iterator<Item = &SessionInfo> {
        let of = move |s: &&SessionInfo| s.parent == Some(top) || s.voice_of == Some(top);
        self.talk.companions.iter().filter(of).filter(|s| s.state == crate::State::Waiting)
    }

    /// The service listed voice `voice`: for the window's own tests of its card (`nova-brain-app`'s `ui::waiting`).
    #[doc(hidden)]
    pub fn with_voice(&mut self, voice: SessionInfo) {
        self.sessions.push(voice);
        self.keep_companions_out(&[]);
        self.task_cards_listed();
    }

    /// The list changed or another chat is shown: the briefs of the tasks
    /// that began to wait, or changed while waiting, are asked for.
    pub(crate) fn task_cards_listed(&mut self) {
        // The shown chat's, and those of the dispatcher talked with, which may be another.
        // The talked-to dispatcher's tasks asking in words: what the voice would read of each ([`crate::voiced_tasks`]).
        let talked = self.talked_dispatcher().map(|(d, _)| d);
        let asking: Vec<(u64, i64)> = talked.map_or_else(Vec::new, |d| {
            self.waiting_under(d).iter().filter(|s| s.state != crate::State::Waiting).map(|s| (s.id, s.updated)).collect()
        });
        for id in self.task_cards.words.listed(&asking) {
            self.ask(Req::Asked { id });
        }
        let mut waiting = self.waiting_tasks();
        if let Some(d) = talked {
            waiting.extend(self.waiting_under(d).into_iter().filter(|s| !waiting.iter().any(|w| w.id == s.id)).collect::<Vec<_>>());
        }
        let asking: Vec<u64> = waiting.iter().filter(|s| s.state != crate::State::Waiting).map(|s| s.id).collect();
        // A card in words needs no brief: the list has the question.
        let waiting: Vec<(u64, i64)> = waiting.iter().filter(|s| s.state == crate::State::Waiting).map(|s| (s.id, s.updated)).collect();
        for id in self.task_cards.listed(&waiting, &asking) {
            self.ask(Req::Brief { id });
        }
        self.talk_task_cards();
    }

    /// Task `id`'s brief came (`None`: it could not be had).
    pub fn task_card_briefed(&mut self, id: u64, brief: Option<&Brief>) {
        if !self.task_cards.asked.contains_key(&id) {
            return;
        }
        match brief {
            Some(b) => {
                let cards = &mut self.task_cards;
                // An answer here is the latest word until a brief no longer lists that card.
                cards.answered.retain(|a, task| *task != id || b.pending.iter().any(|w| w.id == *a));
                let open = b.pending.iter().filter(|w| cards.answered.get(&w.id) != Some(&id)).cloned().collect();
                cards.cards.insert(id, open);
            }
            None => drop(self.task_cards.cards.remove(&id)),
        }
        self.talk_task_cards();
    }

    /// The waiting tasks whose card still waits: one answered here is
    /// not among them until the list says how it went, the others are.
    pub fn task_cards_waiting(&self) -> Vec<&SessionInfo> {
        self.waiting_tasks().into_iter().filter(|s| self.task_card(s).is_some()).collect()
    }

    /// The task whose card is shown: the one chosen, else the first that waits.
    pub fn shown_task_card(&self) -> Option<&SessionInfo> {
        let waiting = self.task_cards_waiting();
        let chosen = self.task_cards.shown.and_then(|id| waiting.iter().find(|s| s.id == id).copied());
        chosen.or_else(|| waiting.first().copied())
    }

    /// Show task `id`'s card among several.
    pub fn show_task_card(&mut self, id: u64) {
        self.task_cards.shown = Some(id);
    }

    /// What task `s`'s card asks; `None`: nothing of it waits now (answered here).
    pub fn task_card<'a>(&'a self, s: &'a SessionInfo) -> Option<TaskCard<'a>> {
        if s.state != crate::State::Waiting {
            return s.asks.as_deref().filter(|_| !self.task_cards.told.contains(&s.id)).map(TaskCard::Asks);
        }
        let Some(cards) = self.task_cards.cards.get(&s.id) else { return Some(TaskCard::Line("")) };
        let w = cards.first()?;
        Some(match &w.tool {
            Some(tool) if !question::questions(tool).is_empty() => TaskCard::Question { approval: &w.id, questions: question::questions(tool) },
            Some(tool) => TaskCard::Permission { approval: &w.id, tool, reason: w.reason.as_deref() },
            None => TaskCard::Line(&w.what),
        })
    }

    /// The user answered card `approval` of task `id` here.
    pub fn answer_task_card(&mut self, id: u64, approval: &str, decision: Decision) {
        if self.task_waits(id, approval) {
            tracing::info!(id, approval, ?decision, "task card: answered in the parent's chat");
            self.task_cards.answered(id, approval);
            self.ask(Req::Answer { id, approval: approval.into(), decision });
        }
    }

    /// The user chose option `label` of the question `approval` of task `id`.
    pub fn reply_task_card(&mut self, id: u64, approval: &str, answers: Vec<String>) {
        if self.task_waits(id, approval) && answers.iter().any(|a| !a.trim().is_empty()) {
            tracing::info!(id, approval, "task card: a question answered in the parent's chat");
            self.task_cards.answered(id, approval);
            self.ask(Req::Reply { id, approval: approval.into(), answers });
        }
    }

    /// «Своими словами»: the composer's next message answers task `id`'s
    /// card (`None`: it is the shown chat's again).
    pub fn reply_task_in_words(&mut self, id: Option<u64>) {
        self.task_cards.replying = id;
    }

    /// The task the composer's next message answers, if one.
    pub fn task_replying(&self) -> Option<&SessionInfo> {
        let id = self.task_cards.replying?;
        self.waiting_tasks().into_iter().find(|s| s.id == id)
    }

    /// The draft sent while «Своими словами» is on: the user's own answer
    /// to that task's card, its question by `Reply`, a question in words by
    /// a message to the task. True when it was taken so.
    pub(crate) fn reply_task_with_draft(&mut self) -> bool {
        let Some(s) = self.task_replying() else { return false };
        if self.composer.draft.is_blank() && self.composer.attachments.is_empty() {
            return false;
        }
        let id = s.id;
        if s.state == crate::State::Waiting && !self.composer.attachments.is_empty() {
            self.status = Some(remove_reply_attachments().into());
            return true;
        }
        let card = self.task_card(s).map(|c| match c {
            TaskCard::Question { approval, .. } | TaskCard::Permission { approval, .. } => Some(approval.to_string()),
            _ => None,
        });
        self.talk_owed_now();
        if self.status.as_deref() == Some(remove_reply_attachments()) {
            self.status = None;
        }
        let text = self.composer.draft.take();
        let attachments = self.composer.attachments.take();
        self.composer.preedit.clear();
        match card {
            Some(Some(approval)) => self.reply_task_card(id, &approval, vec![text.trim().to_string()]),
            _ => {
                tracing::info!(id, "task card: the user's words to a task asking in words");
                self.task_cards.replying = None;
                self.task_cards.told.insert(id);
                let say = Req::Say { id, text, attachments, follow: Follow::default(), aside: None, look: None };
                self.ask(say);
            }
        }
        true
    }

    /// The dispatcher «Разговор» talks with, and whether it is on
    /// autopilot: its tasks' cards are read aloud off it, and answered by
    /// naming the task either way ([`crate::talk`]'s `task_asked`, `addressed`).
    pub(crate) fn talked_dispatcher(&self) -> Option<(u64, bool)> {
        // Talked with by its secretary or itself ([`crate::talk`]'s `secretary`).
        let id = self.talk_dispatcher().filter(|_| self.talk.state.on())?;
        let d = self.sessions.iter().find(|s| s.id == id)?;
        (d.role == crate::Role::Dispatcher).then_some((id, d.autopilot))
    }

    /// The talked-to dispatcher's tasks' cards that may be read aloud and
    /// answered by voice: a permission that is safe to allow with a word (a
    /// command as root, or one that wipes, is the click's, as ⏎ is not
    /// enough for it, `approve::risk`), a question of one set of options.
    fn task_reads(&self) -> Vec<TaskRead> {
        let Some((d, _)) = self.talked_dispatcher() else { return Vec::new() };
        let mut reads = Vec::new();
        for s in self.waiting_under(d).into_iter().filter(|s| s.role != crate::Role::Companion) {
            let title = crate::title::shown(&s.title);
            let read = match self.task_card(s) {
                // Closed by default: only a kind known to send nothing out, or the person's own card ([`nova_agent::outward::voiced`]).
                Some(TaskCard::Permission { approval, tool, .. })
                    if crate::approve::risk(tool).0.enter_allows() && nova_agent::outward::voiced(tool).is_ok() =>
                {
                    let personal = crate::elicit::read(tool);
                    let what = personal.as_ref().map_or_else(|| tool.summary(), |q| q.message.to_string());
                    let question = crate::words::talk::task_asks_leave(&title, &what);
                    TaskRead { approval: approval.to_string(), question, personal: personal.is_some(), ..Default::default() }
                }
                Some(TaskCard::Question { approval, questions }) if questions.len() == 1 && !questions[0].multi && self.card_aloud(s.id) => {
                    let q = &questions[0];
                    let options: Vec<String> = q.options.iter().map(|c| c.label.clone()).collect();
                    // Consent to a text: every field the card shows is read, the options' words too ([`nova_agent::outward`]).
                    let shown: Vec<String> = match nova_agent::outward::sends(&q.text) {
                        true => q.options.iter().map(|c| match c.description.is_empty() {
                            true => c.label.clone(),
                            false => format!("{} — {}", c.label, c.description),
                        }).collect(),
                        false => options.clone(),
                    };
                    let question = crate::words::talk::task_asks_which(&title, &q.text, &shown.join("; "));
                    TaskRead { approval: approval.to_string(), question, options, ..Default::default() }
                }
                // Its question in words, as the service gave it to be read ([`crate::voiced_tasks`]).
                Some(TaskCard::Asks(_)) => match self.task_cards.words.read(s.id, s.updated, &title) {
                    Some(read) => read,
                    None => continue,
                },
                _ => continue,
            };
            reads.push(TaskRead { task: s.id, title: s.title.clone(), ..read });
        }
        reads
    }

    /// Whether task `id`'s waiting card may be answered aloud: it shows nothing
    /// the window does not read, for a text sent in the user's name ([`nova_agent::outward`]).
    fn card_aloud(&self, id: u64) -> bool {
        let tool = self.task_cards.cards.get(&id).and_then(|c| c.first()).and_then(|w| w.tool.as_ref());
        tool.is_none_or(|t| nova_agent::outward::voiced(t).is_ok())
    }

    /// What «Разговор» reads of the dispatcher's tasks' cards changed:
    /// it is told, and reads a card when it may.
    pub(crate) fn talk_task_cards(&mut self) {
        if !self.talk.state.on() {
            return;
        }
        let reads = self.task_reads();
        // Every task that waits, read aloud or not: one named whose question cannot be read is told so.
        let waiting: Vec<(u64, String)> = self.talked_dispatcher().map_or_else(Vec::new, |(d, _)| {
            self.waiting_under(d).iter().filter(|s| s.role != crate::Role::Companion).map(|s| (s.id, s.title.clone())).collect()
        });
        self.talk.state.tasks_waiting(waiting);
        let announce = self.talked_dispatcher().is_some_and(|(_, autopilot)| !autopilot);
        let out = self.talk.state.task_cards(&reads, announce);
        self.run_talk(out);
    }

    /// Card `approval` of task `id` was answered aloud: told to the service
    /// by the user's door, while the window knows it waits.
    pub(crate) fn answered_task_aloud(&mut self, id: u64, approval: &str, decision: Decision, heard: &str) {
        let words = nova_agent::asks::is_token(approval);
        if !(self.task_waits(id, approval) || words && self.task_cards.words.waits(id, approval)) {
            tracing::info!(id, approval, "talk: the task's card answered aloud waits no more");
            return;
        }
        self.task_cards.answered(id, approval);
        if words {
            self.task_cards.told.insert(id);
        }
        // What the service does with it is told as it happens ([`crate::voiced_tasks`]).
        let title = self.sessions.iter().find(|s| s.id == id).map(|s| s.title.clone()).unwrap_or_default();
        self.task_cards.words.given(id, approval, title);
        self.ask(Req::AnswerSaid { id, approval: approval.into(), decision, heard: heard.into() });
    }

    /// Whether card `approval` of task `id` waits as the window knows it.
    fn task_waits(&self, id: u64, approval: &str) -> bool {
        self.task_cards.cards.get(&id).is_some_and(|c| c.iter().any(|w| w.id == approval))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::app;
    use crate::{Autonomy, Provider, Role, State};

    fn info(id: u64, parent: Option<u64>, state: State) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id, provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None,
            title: format!("задача {id}"), state, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat,
            parent, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None,
            legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    #[test]
    fn subtasks_at_any_depth_that_wait_are_the_shown_chats_and_no_others() {
        let mut a = app();
        a.sessions = vec![
            info(1, None, State::Waiting),
            info(2, Some(1), State::Waiting),
            info(3, Some(1), State::Working),
            info(4, Some(3), State::Waiting),
            info(5, None, State::Idle),
            info(6, Some(5), State::Waiting),
        ];
        a.current = Some(1);
        let ids: Vec<u64> = a.waiting_tasks().iter().map(|s| s.id).collect();
        assert_eq!(ids, [2, 4], "its own wait is its card's; another chat's subtask is not here");
        a.current = Some(5);
        assert_eq!(a.waiting_tasks().iter().map(|s| s.id).collect::<Vec<_>>(), [6]);
        // #1280: a subtask that ended its turn asking in words waits too.
        a.sessions.push(SessionInfo { asks: Some("Чинить здесь?".into()), ..info(7, Some(5), State::Asleep) });
        assert_eq!(a.waiting_tasks().iter().map(|s| s.id).collect::<Vec<_>>(), [6, 7]);
        a.current = None;
        assert!(a.waiting_tasks().is_empty());
    }

    /// #2846: a secretary's permission card (28.11, `nova · screenshot`) stood in a journal no window shows; the voice
    /// said «Нужно ваше разрешение», the person found no card, and every phrase after it waited behind that turn.
    #[test]
    fn a_voices_own_card_is_drawn_in_the_chat_it_speaks_for() {
        let mut a = app();
        a.sessions = vec![SessionInfo { role: Role::Dispatcher, ..info(1, None, State::Working) }, info(5, None, State::Idle), info(8, None, State::Idle)];
        let voice = |id, parent, voice_of, state| SessionInfo { role: Role::Companion, voice_of, ..info(id, parent, state) };
        a.talk.companions = vec![voice(10, None, Some(1), State::Waiting), voice(11, Some(5), None, State::Waiting), voice(12, Some(8), None, State::Idle)];
        let shown = |a: &mut crate::BrainApp, top| {
            a.current = Some(top);
            a.waiting_tasks().iter().map(|s| s.id).collect::<Vec<_>>()
        };
        assert_eq!(shown(&mut a, 1), [10], "the secretary's, in its dispatcher's chat");
        assert_eq!(shown(&mut a, 5), [11], "a chat's companion's, in that chat");
        assert!(shown(&mut a, 8).is_empty(), "a voice that asks nothing");
        // Its card comes with its brief and is answered by the person's own door, to the voice itself.
        a.current = Some(1);
        a.task_cards_listed();
        let brief = Brief { pending: vec![command("a1")], ..Brief::of(&a.talk.companions[0], &[], &[]) };
        a.task_card_briefed(10, Some(&brief));
        assert_eq!(a.shown_task_card().map(|s| s.id), Some(10));
        assert!(matches!(a.task_card(a.shown_task_card().unwrap()), Some(TaskCard::Permission { approval: "a1", .. })));
        // Not read aloud as a task's: the talk says its own phrase for the voice it follows.
        assert!(a.task_reads().is_empty());
    }

    #[test]
    fn a_brief_is_asked_once_per_change_of_a_waiting_task() {
        let mut c = TaskCards::default();
        assert_eq!(c.listed(&[(2, 10), (4, 10)], &[]), [2, 4]);
        assert!(c.listed(&[(2, 10), (4, 10)], &[]).is_empty(), "nothing changed: nothing asked");
        assert_eq!(c.listed(&[(2, 11), (4, 10)], &[]), [2], "a change while it waits");
        c.cards.insert(4, vec![Waiting::new("a1", "$ ls", None)]);
        assert!(c.listed(&[(2, 11)], &[]).is_empty());
        assert!(!c.cards.contains_key(&4), "a task that waits no more is forgotten");
        assert_eq!(c.listed(&[(2, 11), (4, 10)], &[]), [4], "and asked anew when it waits again");
    }

    fn command(id: &str) -> Waiting {
        Waiting { tool: Some(Tool::Command { command: "cargo test".into(), cwd: None }), ..Waiting::new(id, "$ cargo test", None) }
    }

    #[test]
    fn the_card_answers_its_own_task_by_the_users_door() {
        let mut a = app();
        let asked = a.tap_requests();
        a.sessions = vec![info(1, None, State::Idle), info(2, Some(1), State::Waiting)];
        a.current = Some(1);
        a.task_cards_listed();
        assert!(matches!(&asked.try_iter().map(|(r, _)| r).collect::<Vec<_>>()[..], [Req::Brief { id: 2 }]), "the task's brief, by the list's news");
        assert_eq!(a.task_card(&a.sessions[1]), Some(TaskCard::Line("")), "its brief has not come yet");
        let brief = Brief { pending: vec![command("a1")], ..Brief::of(&a.sessions[1], &[], &[]) };
        a.task_card_briefed(2, Some(&brief));
        let tool = Tool::Command { command: "cargo test".into(), cwd: None };
        assert_eq!(a.task_card(&a.sessions[1]), Some(TaskCard::Permission { approval: "a1", tool: &tool, reason: None }));
        a.sessions.push(SessionInfo { asks: Some("Чинить здесь?".into()), ..info(3, Some(1), State::Asleep) });
        assert_eq!(a.shown_task_card().map(|s| s.id), Some(2));
        a.answer_task_card(2, "a1", Decision::Allow);
        assert_eq!(a.task_card(&a.sessions[1]), None, "answered here: not drawn again");
        assert_eq!(a.shown_task_card().map(|s| s.id), Some(3), "the next task's card shows at once, before the list's news");
        a.answer_task_card(2, "a1", Decision::Allow);
        a.answer_task_card(3, "a1", Decision::Allow);
        let sent: Vec<Req> = asked.try_iter().map(|(r, _)| r).collect();
        let [Req::Answer { id: 2, approval, decision: Decision::Allow }] = &sent[..] else { panic!("{} asked, not one answer to the task", sent.len()) };
        assert_eq!(approval, "a1", "once, to the task, not the shown chat");
    }

    #[test]
    fn the_users_own_words_go_to_the_task_they_answer() {
        let mut a = app();
        let asked = a.tap_requests();
        a.sessions = vec![info(1, None, State::Idle), SessionInfo { asks: Some("Чинить здесь?".into()), ..info(2, Some(1), State::Asleep) }];
        a.current = Some(1);
        assert_eq!(a.task_card(&a.sessions[1]), Some(TaskCard::Asks("Чинить здесь?")));
        a.composer.draft = crate::Draft::new("нет, в отдельной ветке");
        assert!(!a.reply_task_with_draft(), "the composer is the dispatcher's until «Своими словами»");
        a.reply_task_in_words(Some(2));
        assert_eq!(a.task_replying().map(|s| s.id), Some(2));
        assert!(a.reply_task_with_draft());
        assert!(a.composer.draft.is_blank());
        assert_eq!(a.task_replying(), None, "once");
        assert_eq!(a.task_card(&a.sessions[1]), None, "answered here: not drawn while the list still says it asks");
        let sent: Vec<Req> = asked.try_iter().map(|(r, _)| r).collect();
        let [Req::Say { id: 2, text, .. }] = &sent[..] else { panic!("{} asked, not one message to the task", sent.len()) };
        assert_eq!(text, "нет, в отдельной ветке");
    }

    #[test]
    fn review_reply_with_an_attachment_goes_to_the_task_named_in_the_composer() {
        let mut app = app();
        let asked = app.tap_requests();
        app.sessions = vec![
            SessionInfo { role: Role::Dispatcher, ..info(1, None, State::Idle) },
            SessionInfo { asks: Some("Какой макет использовать?".into()), ..info(2, Some(1), State::Asleep) },
        ];
        app.current = Some(1);
        app.reply_task_in_words(Some(2));
        app.composer.draft = crate::Draft::new("Используй приложенный макет");
        app.attach_files(vec!["mockup.png".into()]);
        assert_eq!(app.task_replying().map(|s| s.id), Some(2));

        app.send();
        let (recipient, attachments) = asked.try_iter().find_map(|(req, _)| match req {
            Req::Say { id, attachments, .. } => Some((id, attachments)),
            _ => None,
        }).expect("the composed message was sent");
        assert_eq!((recipient, attachments), (2, vec!["mockup.png".to_string()]));
    }

    #[test]
    fn an_attachment_alone_answers_the_task_after_a_session_list_update() {
        let mut app = app();
        let asked = app.tap_requests();
        app.sessions = vec![
            SessionInfo { role: Role::Dispatcher, ..info(1, None, State::Idle) },
            SessionInfo { asks: Some("Какой макет использовать?".into()), ..info(2, Some(1), State::Asleep) },
        ];
        app.current = Some(1);
        app.reply_task_in_words(Some(2));
        app.attach_files(vec!["mockup.png".into()]);
        app.task_cards_listed();

        app.send();

        let sent: Vec<_> = asked.try_iter().map(|(req, _)| req).collect();
        assert!(matches!(sent.as_slice(), [Req::Say { id: 2, text, attachments, .. }]
            if text.is_empty() && attachments == &["mockup.png"]), "expected one file-only message to task 2");
    }

    #[test]
    fn a_structured_task_reply_keeps_the_draft_until_its_attachment_is_removed() {
        let mut app = app();
        let asked = app.tap_requests();
        app.sessions = vec![info(1, None, State::Idle), info(2, Some(1), State::Waiting)];
        app.current = Some(1);
        let tool = Tool::Other {
            name: nova_agent::QUESTION_TOOL.into(),
            input: serde_json::json!({"questions": [{"question": "Какой формат?", "options": ["PNG"]}]}),
        };
        app.task_cards.cards.insert(2, vec![Waiting { tool: Some(tool), ..Waiting::new("format", "Формат?", None) }]);
        app.reply_task_in_words(Some(2));
        app.composer.draft = crate::Draft::new("PNG");
        app.attach_files(vec!["mockup.png".into()]);

        app.send();

        assert!(asked.try_recv().is_err(), "no Say or Reply while a file is attached");
        assert_eq!(app.composer.draft.text(), "PNG");
        assert!(!app.composer.attachments.is_empty());
        assert_eq!(app.task_replying().map(|s| s.id), Some(2));
        assert_eq!(app.status.as_deref(), Some(remove_reply_attachments()));

        app.composer.attachments.remove(0);
        app.send();

        let sent: Vec<_> = asked.try_iter().map(|(req, _)| req).collect();
        assert!(matches!(sent.as_slice(), [Req::Reply { id: 2, approval, answers }]
            if approval == "format" && answers == &["PNG"]));
        assert_eq!(app.status, None);
    }

    #[test]
    fn a_command_or_a_card_that_may_send_is_not_read_aloud_and_a_file_change_is() {
        // Closed by default by the kind (#605, reviews 617, 621): an MCP tool's call reads as its name alone, a command runs
        // more than it says; only a file change, a question, or the person's own card is read.
        let mut a = app();
        a.sessions = vec![SessionInfo { role: Role::Dispatcher, ..info(1, None, State::Idle) }, info(2, Some(1), State::Waiting)];
        a.talk.state.toggle(0);
        a.talk.follow.id = Some(1);
        assert!(a.talked_dispatcher().is_some());
        let card = |tool: Tool| vec![Waiting { tool: Some(tool), ..Waiting::new("a1", "", None) }];
        for tool in [
            Tool::Other { name: "mcp__tg__send".into(), input: serde_json::json!({"chat": "Семья", "text": "Привет"}) },
            Tool::Command { command: "gh pr create --fill".into(), cwd: None },
            Tool::Command { command: "cargo test".into(), cwd: None },
        ] {
            a.task_cards.cards.insert(2, card(tool.clone()));
            assert!(a.task_reads().is_empty(), "{tool:?}: a command runs more than its card says (review 621)");
        }
        a.task_cards.cards.insert(2, card(Tool::Edit { path: "/p/src/lib.rs".into(), diff: None, files: Vec::new() }));
        assert_eq!(a.task_reads().len(), 1, "a file change is read");
        let schema = serde_json::json!({"type": "object"});
        let (personal, _) = nova_agent::elicit::confirmation("tg", "Отправить в «Семья»?\n\nПривет", "form", &schema).unwrap();
        a.task_cards.cards.insert(2, card(personal));
        let reads = a.task_reads();
        assert!(reads.len() == 1 && reads[0].personal && reads[0].question.contains("Привет"), "the person's card, read whole");
    }

    /// Ревью-2: краткая сводка задачи, взятая службой до нажатия «Разрешить»
    /// (запросы идут по очереди), но пришедшая после него, не возвращает
    /// отвеченную карточку — второе нажатие дало бы красную строку «уже отвечено».
    #[test]
    fn review2_an_older_brief_does_not_bring_back_a_card_answered_here() {
        let mut a = app();
        let _asked = a.tap_requests();
        a.sessions = vec![info(1, None, State::Idle), info(2, Some(1), State::Waiting)];
        a.current = Some(1);
        a.task_cards_listed();
        let brief = Brief { pending: vec![command("a1")], ..Brief::of(&a.sessions[1], &[], &[]) };
        a.task_card_briefed(2, Some(&brief));
        a.answer_task_card(2, "a1", Decision::Allow);
        assert_eq!(a.task_card(&a.sessions[1]), None, "answered here");
        // The brief the worker read before it sent the answer comes now.
        a.task_card_briefed(2, Some(&brief));
        assert_eq!(a.task_card(&a.sessions[1]), None, "the answered card is back from an older brief");
    }
}
