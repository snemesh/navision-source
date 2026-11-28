// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's «Автопилот» ([`nova_agent::autopilot`]): the user hands
//! it their own decisions about its work, and takes them back.
//!
//! Off, nothing here applies: the dispatcher's door ([`super::door`]) is as
//! it was. On, the door lets by what was the user's alone ([`lifts`]) —
//! allowing a command out of the sandbox, answering, telling, stopping and
//! scheduling the chats it reaches, a task's mode up to its own, its own
//! ask to archive — and whatever it decides so is written down
//! ([`Hub::autopilot_decided`]) in its journal and in the journal of the
//! session it decided for.
//!
//! Only the user turns it ([`Hub::set_autopilot`]): the agents' doors
//! refuse the switch, on autopilot too, and the user's door refuses a
//! caller that descends from an agent of this service (a dispatcher with
//! hands running `nova-ctl`) or from the service itself (a command the
//! service ran for an agent out of the sandbox). On, it follows its tasks
//! with nobody listening whether it rests or not ([`super::dispatch`]), and
//! hears at once of what already waits. Its agent
//! starts again with the instructions of its new mode, as for any change
//! of a session's settings ([`Hub::change`]).
//!
//! What stays the user's on autopilot too: the switch itself, the
//! dispatcher's own model and mode, its CLI's own cards, erasing for good,
//! projects and their roles, a chat on another model server (its words
//! stay there). The CLIs' own refusals and the system's policies are not
//! the service's to lift.

/// Off autopilot: what a task asks the user is theirs alone to answer.
mod users_answer;
mod routing;
/// On autopilot, its own question to the person at a turn's end the service woke.
pub(super) mod own_question;

use super::{door::Seen, host, no_session, Hub};
use crate::{server::Client, words::autopilot as say};
use nova_agent::{
    archive_ask,
    autopilot::{Act, Did, Note},
    wire::{Item, Request, Role},
    Autonomy,
};

/// How far up a session's parents are followed to the dispatcher (as the door does).
const MAX_CHAIN: usize = 8;

/// Whether dispatcher `me` (whose own mode is `mine`) on autopilot may ask
/// `req`, which its door refuses it otherwise.
pub fn lifts(req: &Request, me: u64, mine: Autonomy, seen: &impl Seen) -> bool {
    use Request as R;
    let task = |id: u64| {
        let mut at = id;
        for _ in 0..MAX_CHAIN {
            match seen.parent_of(at) {
                Some(Some(parent)) if parent == me => return true,
                Some(Some(parent)) => at = parent,
                _ => return false,
            }
        }
        false
    };
    // Its tasks, and every other chat it looks after whose words it may read: each
    // dispatcher's switch is its own, so another dispatcher's work is not this one's.
    let reach = |id: u64| id != me && (task(id) || seen.theirs(id).is_some_and(|t| !t.elsewhere) && seen.overseen(id));
    match req {
        // Its own ask to archive; a card of its own CLI is never its to answer.
        R::Answer { id, approval, .. } if *id == me => archive_ask::is(approval),
        R::Answer { id, .. } | R::Reply { id, .. } | R::Interrupt { id } | R::StopJob { id, .. } | R::CancelResume { id } => reach(*id),
        R::Repeat { id, .. } | R::RunNow { id } => reach(*id),
        R::Say { id, attachments, .. } => attachments.is_empty() && reach(*id),
        // A task's mode, never freer than the one the user gave the dispatcher.
        R::Configure { id, model: None, autonomy: Some(mode) } => *id != me && task(*id) && mode.freedom() <= mine.freedom(),
        _ => false,
    }
}

/// A message of updates as a dispatcher on autopilot hears it: its mode
/// said ahead of the tasks' lines, after the updates' mark.
pub fn reminded(updates: &str) -> String {
    ahead(updates, say::reminder())
}

/// A message of updates as a dispatcher off autopilot hears it while
/// something under it waits for the user: that only the user answers it,
/// ahead of the lines — over any «Автопилот включён» its conversation
/// still holds from before the switch (#1782, [`users_answer`]).
pub fn reminded_off(updates: &str) -> String {
    ahead(updates, say::off_reminder())
}

/// `line` after the updates' mark, ahead of the tasks' lines.
fn ahead(updates: &str, line: &str) -> String {
    match updates.split_once('\n') {
        Some((mark, lines)) => format!("{mark}\n{line}\n{lines}"),
        None => format!("{updates}\n{line}"),
    }
}

impl Hub {
    /// The user turns dispatcher `id`'s autopilot `on` or off.
    pub(super) fn set_autopilot(&mut self, client: &Client, id: u64, on: bool) -> Result<(), String> {
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if slot.info.role != Role::Dispatcher {
            return Err(format!("session {id} is no dispatcher"));
        }
        if let Some(agent) = self.agent_above(client) {
            tracing::warn!(id, on, agent, "autopilot: the switch was asked by an agent's own process, refused");
            return Err(say::users_alone().into());
        }
        if slot.info.autopilot == on {
            return Ok(());
        }
        self.change(id, |info| info.autopilot = on)?;
        tracing::info!(id, on, "autopilot: turned by the user");
        if !on {
            // What it lent of the user's desktop was by its autopilot ([`super::user_desk`]).
            self.user_desk_autopilot_off(id, std::time::Instant::now());
        }
        // What already waits for the user under it ([`super::decisions`]) is its to decide now.
        let line = |t: u64| self.sessions.get(&t).map(|s| (t, self.line_for(id, s)));
        let waiting: Vec<(u64, String)> = if on { self.waiting_under(id).into_iter().filter_map(line).collect() } else { Vec::new() };
        let Some(slot) = self.sessions.get_mut(&id) else { return Ok(()) };
        slot.record(Item::Autopilot { note: Note::Turned { on } });
        // A chain of its own questions ([`own_question`]) starts over with the switch.
        slot.round.pressed = false;
        slot.round.retry_question = None;
        slot.updates.cancel_own_question();
        if !waiting.is_empty() {
            slot.updates.round(say::turned_on().into());
            for (task, line) in waiting {
                slot.updates.note(task, line);
            }
        }
        for task in self.waiting_under(id) {
            self.refresh_wait_notice(task);
        }
        Ok(())
    }

    /// The session whose agent `client` descends from, as the kernel says;
    /// `Some(0)`: it descends from the service itself — an agent's command
    /// the service ran out of the sandbox ([`crate::host`]), whose agent the
    /// kernel does not name. The user's windows and terminals are never the
    /// service's children.
    pub(super) fn agent_above(&self, client: &Client) -> Option<u64> {
        let agent = |s: &super::Slot| s.agent.as_ref().and_then(|a| a.pid()).is_some_and(|pid| client.chain.contains(&pid));
        let by_agent = self.sessions.values().find(|s| agent(s)).map(|s| s.info.id);
        by_agent.or_else(|| client.chain.contains(&std::process::id()).then_some(0))
    }

    /// What `req`, asked by a dispatcher on autopilot through its door,
    /// decides in the user's name — read before it is done, while the card
    /// it answers still waits. `None`: no such dispatcher asks, or the
    /// request decides nothing for the user.
    pub(super) fn autopilot_deciding(&self, client: &Client, req: &Request) -> Option<Did> {
        use Request as R;
        let (me, lifted) = self.on_autopilot(client, req)?;
        let card = |id: u64, approval: &str| {
            let brief = self.sessions.get(&id)?.brief();
            let card = brief.pending.into_iter().find(|w| w.id == approval)?;
            Some(if card.asked.is_empty() { card.what } else { card.asked })
        };
        let (session, act, about) = match req {
            R::Answer { id, approval, decision } if *id == me => (me, Act::Archive { decision: *decision }, card(me, approval)?),
            R::Answer { id, approval, decision } => {
                (*id, Act::Permission { decision: *decision, host: approval.starts_with(host::PREFIX) }, card(*id, approval)?)
            }
            R::Reply { id, approval, answers } => (*id, Act::Answered { answers: answers.clone() }, card(*id, approval)?),
            // An answer to what the session asked in words, or a word to a chat that is
            // the user's to tell; any other message to its own task decides nothing.
            R::Say { id, text, .. } => {
                let asked = self.sessions.get(id)?.info.asks.clone();
                if asked.is_none() && !lifted {
                    return None;
                }
                (*id, Act::Told { text: nova_agent::cut(text.trim(), nova_agent::autopilot::ABOUT_CHARS) }, asked.unwrap_or_default())
            }
            R::Configure { id, autonomy: Some(mode), .. } => (*id, Act::Mode { mode: *mode }, String::new()),
            // Its own tasks it stops and schedules off autopilot too: only another's is a decision made for the user.
            R::Interrupt { id } | R::StopJob { id, .. } if lifted => (*id, Act::Stopped, String::new()),
            R::Repeat { id, .. } | R::RunNow { id } | R::CancelResume { id } if lifted => (*id, Act::Scheduled, String::new()),
            _ => return None,
        };
        let title = self.sessions.get(&session).map(|s| s.info.title.clone()).unwrap_or_default();
        Some(Did::new(me, session, &title, act, &about))
    }

    /// `did` was done: written in the dispatcher's journal and in that of
    /// the session it decided for, and in the service's log.
    pub(super) fn autopilot_decided(&mut self, did: Did) {
        let (dispatcher, session) = (did.dispatcher, did.session);
        tracing::info!(dispatcher, session, act = ?did.act, about = %did.about, "autopilot: the dispatcher decided for the user");
        let mut journals = vec![did.dispatcher];
        if did.session != did.dispatcher {
            journals.push(did.session);
        }
        for id in journals {
            if let Some(slot) = self.sessions.get_mut(&id) {
                slot.record(Item::Autopilot { note: Note::Did(did.clone()) });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        doors::Door,
        hub::{door::REFUSED, world::{approval, World}},
        journal::tests::scratch,
    };
    use nova_agent::{wire::Message, Decision, Event, Provider};

    fn dispatcher(w: &mut World) -> u64 {
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        id
    }

    /// A task's agent: the dispatcher's own starts after it, once it hears news.
    struct Voice(std::sync::mpsc::Sender<Event>);

    impl Voice {
        fn says(&self, w: &mut World, event: Event) {
            self.0.send(event).unwrap();
            w.next();
        }
    }

    /// A task of dispatcher `d` in a turn of its own, and its agent.
    fn task(w: &mut World, d: u64, autonomy: Autonomy) -> (u64, Voice) {
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id } = w.ask(create) else { panic!() };
        assert_eq!(w.ask(Request::say(id, "собери и проверь")), Message::Ok);
        w.agent(Event::TurnStarted);
        let voice = w.fakes.lock().unwrap().voices.last().unwrap().clone();
        (id, Voice(voice))
    }

    fn notes(w: &World, id: u64) -> Vec<Note> {
        let entries = w.hub.sessions[&id].journal.entries();
        entries.iter().filter_map(|e| match &e.item {
            Item::Autopilot { note } => Some(note.clone()),
            _ => None,
        }).collect()
    }

    fn refused(reply: &Message) -> bool {
        matches!(reply, Message::Error { message } if message.starts_with(REFUSED))
    }

    /// Dispatcher 1's world: task 2 with subtask 3, the user's chat 7 and a
    /// chat 8 on another model server.
    struct Reach;

    impl Seen for Reach {
        fn parent_of(&self, id: u64) -> Option<Option<u64>> {
            match id {
                2 => Some(Some(1)),
                3 => Some(Some(2)),
                1 | 7 | 8 | 9 => Some(None),
                _ => None,
            }
        }

        fn theirs(&self, id: u64) -> Option<crate::hub::door::Theirs> {
            matches!(id, 7..=9).then(|| crate::hub::door::Theirs { elsewhere: id == 8, ..Default::default() })
        }

        // Chat 9 is in a project whose own dispatcher looks after it.
        fn overseen(&self, id: u64) -> bool {
            id != 9
        }
    }

    #[test]
    fn what_the_autopilot_lifts_and_what_stays_the_users() {
        let lifts = |req: Request| lifts(&req, 1, Autonomy::AcceptEdits, &Reach);
        let answer = |id, approval: &str| Request::Answer { id, approval: approval.into(), decision: Decision::Allow };
        // A command out of the sandbox, of a task and of its subtask; the user's chat it reaches.
        assert!(lifts(answer(2, "host-7")) && lifts(answer(3, "host-8")) && lifts(answer(7, "a1")));
        assert!(lifts(Request::Reply { id: 7, approval: "q1".into(), answers: vec!["да".into()] }));
        assert!(lifts(Request::Interrupt { id: 7 }) && lifts(Request::RunNow { id: 7 }) && lifts(Request::say(7, "вливай")));
        // Its own ask to archive; never a card of its own CLI.
        assert!(lifts(answer(1, "archive-1")) && !lifts(answer(1, "a1")));
        // A chat whose words stay on another server, and a session there is none of.
        assert!(!lifts(answer(8, "a1")) && !lifts(Request::say(8, "x")) && !lifts(answer(99, "a1")));
        // A chat another dispatcher looks after: that one's switch decides, not this one's.
        assert!(!lifts(answer(9, "host-1")) && !lifts(Request::say(9, "x")) && !lifts(Request::Interrupt { id: 9 }));
        // A chat's subscription is no decision about its work.
        assert!(!lifts(Request::UseAccount { id: 7, account: None }));
        // A task's mode up to its own; the user's chat's mode, a model, its own mode stay the user's.
        let mode = |id, mode| Request::Configure { id, model: None, autonomy: Some(mode) };
        assert!(lifts(mode(2, Autonomy::Plan)) && lifts(mode(3, Autonomy::AcceptEdits)));
        assert!(!lifts(mode(2, Autonomy::Auto)) && !lifts(mode(7, Autonomy::Ask)) && !lifts(mode(1, Autonomy::Ask)));
        assert!(!lifts(Request::Configure { id: 2, model: Some("opus".into()), autonomy: Some(Autonomy::Ask) }));
        // The switch, itself, erasing, a plain close, resting.
        for req in [
            Request::Autopilot { id: 1, on: true },
            Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None },
            Request::Delete { id: 2 },
            Request::Close { id: 2 },
            Request::Rest { id: 1, rest: true },
            Request::Interrupt { id: 1 },
        ] {
            assert!(!lifts(req.clone()), "{req:?}");
        }
    }

    #[test]
    fn its_own_ask_to_archive_is_its_to_answer_on_autopilot_or_off() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let (t, agent) = task(&mut w, d, Autonomy::Auto);
        agent.says(&mut w, Event::TurnFinished { ok: true, error: None });
        let tools = w.client.clone().behind(Door::Dispatcher);
        let ask = |w: &mut World| match w.ask_as(&tools, Request::AskArchive { id: d, tasks: vec![t] }) {
            Message::ArchiveAsked { approval, .. } => approval,
            other => panic!("{other:?}"),
        };
        // The person's rule of 2026-11-20: archiving asks them nothing, autopilot or not.
        let card = ask(&mut w);
        assert_eq!(w.ask_as(&tools, Request::Answer { id: d, approval: card, decision: Decision::Allow }), Message::Ok, "off: its own");
        assert!(!w.hub.list().iter().any(|i| i.id == t), "archived");
        // Off autopilot no decision of the person's was made for them: nothing written in their name.
        assert!(notes(&w, d).is_empty(), "{:?}", notes(&w, d));
        // Its update says it answered the card itself, not the person (live 14.11: «человек разрешил»).
        let line = w.hub.sessions.get_mut(&d).unwrap().updates.take(w.now + crate::hub::updates::GAP).unwrap_or_default();
        let ours = crate::words::tasks::archived_by_autopilot();
        assert!(line.contains(ours) && !line.contains(crate::words::tasks::archived_by_user()), "{line}");
    }

    /// PR 1486's waits: a chat the user started themselves ends its turn
    /// asking in words, and the system's dispatcher looks after it.
    #[test]
    fn on_autopilot_the_users_own_chat_that_waits_is_its_to_answer() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let chat = w.create();
        assert_eq!(w.ask(Request::say(chat, "почини разрыв сообщений")), Message::Ok);
        let agent = Voice(w.fakes.lock().unwrap().voices.last().unwrap().clone());
        agent.says(&mut w, Event::TurnStarted);
        agent.says(&mut w, Event::Text { id: "t".into(), delta: "Все четыре правки в одной ветке.\n\nОткрыть PR?".into() });
        agent.says(&mut w, Event::TurnFinished { ok: true, error: None });
        assert!(w.hub.sessions[&chat].info.asks.is_some(), "it waits for the user");
        let tools = w.client.clone().behind(Door::Dispatcher);
        assert!(refused(&w.ask_as(&tools, Request::say(chat, "да, открывай"))), "off: the user's to answer");
        // Off, it was told the chat waits and that only the user decides; its turn over that ends.
        let told = |w: &World| w.fakes.lock().unwrap().said.iter().rfind(|s| s.contains(nova_agent::words::updates())).cloned().unwrap_or_default();
        assert!(told(&w).contains(crate::words::decisions::users_chat()), "{}", told(&w));
        let own = Voice(w.fakes.lock().unwrap().voices.last().unwrap().clone());
        own.says(&mut w, Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        w.later(crate::hub::updates::GAP);
        let told = told(&w);
        assert!(told.contains(say::turned_on()) && told.contains(say::users_chat()), "{told}");
        assert!(told.lines().nth(1) == Some(say::reminder()), "its mode ahead of the lines: {told}");
        assert!(!told.contains(crate::words::decisions::users_chat()), "not «only they decide»: {told}");
        assert_eq!(w.ask_as(&tools, Request::say(chat, "да, открывай")), Message::Ok);
        assert!(w.hub.sessions[&chat].info.asks.is_none(), "answered: the wait is over");
        let did = notes(&w, chat).into_iter().find_map(|n| match n {
            Note::Did(did) => Some(did),
            Note::Turned { .. } => None,
        });
        let did = did.expect("written in the chat's journal");
        assert_eq!(did.act, Act::Told { text: "да, открывай".into() });
        assert!(did.about.contains("Открыть PR?"), "{did:?}");
        // A word to the user's chat that asked nothing is written down too: off autopilot it was not its to tell.
        agent.says(&mut w, Event::TurnStarted);
        agent.says(&mut w, Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask_as(&tools, Request::say(chat, "и поставь метку train")), Message::Ok);
        let last = notes(&w, chat).pop();
        assert!(matches!(&last, Some(Note::Did(did)) if did.act == Act::Told { text: "и поставь метку train".into() } && did.about.is_empty()), "{last:?}");
    }

    #[test]
    fn only_the_user_turns_it_and_it_is_kept_and_written_down() {
        let dir = scratch();
        let mut w = World::new(dir.clone());
        let d = dispatcher(&mut w);
        let chat = w.create();
        assert!(!w.hub.list().iter().any(|i| i.autopilot), "off as made");
        let tools = w.client.clone().behind(Door::Dispatcher);
        let subtasks = w.client.clone().behind(Door::Task);
        for door in [&tools, &subtasks] {
            assert!(matches!(w.ask_as(door, Request::Autopilot { id: d, on: true }), Message::Error { .. }), "never by an agent's door");
        }
        assert!(matches!(w.ask(Request::Autopilot { id: chat, on: true }), Message::Error { .. }), "a chat is no dispatcher");
        assert_eq!(w.ask(Request::Rest { id: d, rest: true }), Message::Ok);
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        let info = w.hub.list().into_iter().find(|i| i.id == d).unwrap();
        assert!(info.autopilot && info.rest, "on; whether it rests off autopilot is the user's other choice, kept");
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        assert_eq!(notes(&w, d), [Note::Turned { on: true }], "written once");
        // On autopilot too, the switch is not its own.
        assert!(refused(&w.ask_as(&tools, Request::Autopilot { id: d, on: false })));
        // Kept over a restart of the service.
        let mut w = w.restart();
        assert!(w.hub.list().into_iter().find(|i| i.id == d).unwrap().autopilot);
        assert_eq!(w.ask(Request::Autopilot { id: d, on: false }), Message::Ok);
        assert!(!w.hub.list().into_iter().find(|i| i.id == d).unwrap().autopilot);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_caller_under_an_agent_does_not_turn_it_on() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.fakes.lock().unwrap().pid = Some(4242);
        assert_eq!(w.ask(Request::say(d, "привет")), Message::Ok);
        // `nova-ctl` run by the dispatcher's own agent: its CLI is among the caller's ancestors.
        let under = w.client.clone().with_chain(vec![4_000_001, 4242, 1]);
        assert_eq!(w.ask_as(&under, Request::Autopilot { id: d, on: true }), Message::Error { message: say::users_alone().into() });
        assert!(!w.hub.list().into_iter().find(|i| i.id == d).unwrap().autopilot);
        // Nor a command the service itself ran for an agent out of the sandbox.
        let out = w.client.clone().with_chain(vec![4_000_003, std::process::id(), 1]);
        assert_eq!(w.ask_as(&out, Request::Autopilot { id: d, on: true }), Message::Error { message: say::users_alone().into() });
        // The user's own window descends from no agent.
        let window = w.client.clone().with_chain(vec![4_000_002, 1]);
        assert_eq!(w.ask_as(&window, Request::Autopilot { id: d, on: true }), Message::Ok);
    }

    #[test]
    fn its_agent_is_told_the_mode_it_starts_in() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let on = |w: &World| w.fakes.lock().unwrap().configs.last().unwrap().env.iter().any(|(k, _)| k == nova_agent::autopilot::VAR);
        assert_eq!(w.ask(Request::say(d, "привет")), Message::Ok);
        assert!(!on(&w));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        assert_eq!(w.ask(Request::say(d, "дальше")), Message::Ok);
        assert!(on(&w), "started again, on autopilot");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::Autopilot { id: d, on: false }), Message::Ok);
        assert_eq!(w.ask(Request::say(d, "ещё")), Message::Ok);
        assert!(!on(&w), "and again, asking the user");
    }

    #[test]
    fn off_the_door_is_as_before_and_on_what_was_the_users_is_its_and_written_down() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let (t, agent) = task(&mut w, d, Autonomy::Ask);
        let users = w.create();
        let tools = w.client.clone().behind(Door::Dispatcher);
        let mode = |mode| Request::Configure { id: t, model: None, autonomy: Some(mode) };
        // Off: a task's mode and the user's chat are the user's.
        assert!(refused(&w.ask_as(&tools, mode(Autonomy::Auto))));
        assert!(refused(&w.ask_as(&tools, Request::Interrupt { id: users })));
        // Its task's card is the user's alone to answer off autopilot (#1782, `hub/autopilot/users_answer`): the card waits, no note.
        agent.says(&mut w, approval("a1"));
        assert_eq!(w.ask(Request::say(d, "разреши ей")), Message::Ok);
        assert!(refused(&w.ask_as(&tools, Request::Answer { id: t, approval: "a1".into(), decision: Decision::Allow })));
        assert!(notes(&w, d).is_empty() && notes(&w, t).is_empty());
        assert_eq!(w.ask(Request::Answer { id: t, approval: "a1".into(), decision: Decision::Allow }), Message::Ok, "the user's own");

        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        agent.says(&mut w, approval("a2"));
        assert_eq!(w.ask_as(&tools, Request::Answer { id: t, approval: "a2".into(), decision: Decision::AllowSession }), Message::Ok);
        let did = |w: &World, id| notes(w, id).into_iter().filter_map(|n| match n {
            Note::Did(did) => Some(did),
            Note::Turned { .. } => None,
        }).collect::<Vec<_>>();
        let (mine, its) = (did(&w, d), did(&w, t));
        assert_eq!(mine, its, "the same line in both journals");
        assert_eq!(mine.len(), 1);
        assert_eq!((mine[0].dispatcher, mine[0].session), (d, t));
        assert_eq!(mine[0].act, Act::Permission { decision: Decision::AllowSession, host: false });
        assert!(!mine[0].about.is_empty(), "what the card asked");
        // A task's mode, up to its own; its own mode and the switch never.
        assert_eq!(w.ask_as(&tools, mode(Autonomy::Auto)), Message::Ok);
        assert_eq!(did(&w, t).last().map(|d| d.act.clone()), Some(Act::Mode { mode: Autonomy::Auto }));
        assert!(refused(&w.ask_as(&tools, Request::Configure { id: d, model: None, autonomy: Some(Autonomy::Auto) })));
        // Its task's model is its own choice, autopilot or not (`hub/door`, move_task), and no permission to write down.
        let before = did(&w, t).len();
        assert_eq!(w.ask_as(&tools, Request::Configure { id: t, model: Some("opus".into()), autonomy: None }), Message::Ok);
        assert_eq!(did(&w, t).len(), before, "a model is not a permission");
        assert!(refused(&w.ask_as(&tools, Request::Delete { id: t })));
        // The user's own chat: stopped for them, and written down in both.
        assert_eq!(w.ask_as(&tools, Request::Interrupt { id: users }), Message::Ok);
        assert_eq!(did(&w, users).last().map(|d| d.act.clone()), Some(Act::Stopped));
        // A refused or failed request writes nothing.
        let before = did(&w, d).len();
        assert!(matches!(w.ask_as(&tools, Request::Answer { id: t, approval: "gone".into(), decision: Decision::Allow }), Message::Error { .. }));
        assert_eq!(did(&w, d).len(), before);
        // Off again: back to the door as it was.
        assert_eq!(w.ask(Request::Autopilot { id: d, on: false }), Message::Ok);
        assert!(refused(&w.ask_as(&tools, mode(Autonomy::Ask))));
        assert_eq!(notes(&w, d).last(), Some(&Note::Turned { on: false }));
    }

    #[test]
    fn a_tasks_mode_is_never_freer_than_the_dispatchers_own() {
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Ask), project: None }) else { panic!() };
        let (t, _) = task(&mut w, d, Autonomy::Ask);
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        let tools = w.client.clone().behind(Door::Dispatcher);
        assert!(refused(&w.ask_as(&tools, Request::Configure { id: t, model: None, autonomy: Some(Autonomy::Auto) })));
        assert_eq!(w.ask_as(&tools, Request::Configure { id: t, model: None, autonomy: Some(Autonomy::Plan) }), Message::Ok);
    }

    #[test]
    fn turned_on_it_hears_at_once_of_what_already_waits() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        assert_eq!(w.ask(Request::Rest { id: d, rest: true }), Message::Ok);
        let (t, agent) = task(&mut w, d, Autonomy::Ask);
        agent.says(&mut w, approval("a1"));
        let told = |w: &World| w.hub.sessions[&d].journal.entries().iter().filter(|e| matches!(&e.item, Item::User { source: Some(_), .. })).count();
        assert_eq!(told(&w), 0, "it rests and nobody listens");
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        w.later(crate::hub::updates::GAP);
        let entries = w.hub.sessions[&d].journal.entries();
        let said = entries.iter().rev().find_map(|e| match &e.item {
            Item::User { text, source: Some(_), .. } => Some(text.clone()),
            _ => None,
        });
        let said = said.expect("told its updates");
        assert!(said.contains(say::turned_on()) && said.contains(&crate::words::tasks::task(t)), "{said}");
    }
}
