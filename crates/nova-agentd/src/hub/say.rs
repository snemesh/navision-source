// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A user message reaching the agent: its text with the attached files
//! listed at the end, its pictures inside, and its entry in the journal
//! (the text as typed and the paths of the copies).
//!
//! The files are already copied when the hub gets them ([`crate::files`],
//! on the client's thread); the hub never touches the disk for them.

use super::{no_session, Hub, Slot};
use crate::files::Stored;
use super::brought::Brought;
use nova_agent::{
    wire::{Item, Message},
    Picture,
};
use std::{sync::mpsc::Sender, time::Instant};

/// Length of a session title.
const TITLE_CHARS: usize = 60;

/// What the agent is told: the text and the pictures that go inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub text: String,
    pub pictures: Vec<Picture>,
}

impl Said {
    /// `text` with `files`: pictures go inside the message, every other
    /// file is listed by path after the text for the agent to read itself.
    pub fn new(text: &str, files: &[Stored]) -> Said {
        let at = |f: &Stored| f.told.clone().unwrap_or_else(|| f.path.display().to_string());
        let listed: Vec<String> = files.iter().filter(|f| f.picture.is_none()).map(|f| format!("- {}", at(f))).collect();
        let text = match (text.trim().is_empty(), listed.is_empty()) {
            (_, true) => text.to_string(),
            (true, false) => format!("{}\n{}", crate::words::chat::attachments(), listed.join("\n")),
            (false, false) => format!("{text}\n\n{}\n{}", crate::words::chat::attachments(), listed.join("\n")),
        };
        Said { text, pictures: files.iter().filter_map(|f| f.picture.clone()).collect() }
    }
}

impl Hub {
    /// Session `id`'s folder: a client's thread sends the message's files
    /// on to its host when it is another computer's.
    pub fn folder_of(&self, id: u64) -> Option<String> {
        self.sessions.get(&id).map(|s| s.info.cwd.clone())
    }

    /// A message whose files a client thread copied: the reply goes to
    /// `reply` (an error leaves the copies to the client to remove).
    pub fn say_with(&mut self, id: u64, text: &str, files: Vec<Stored>, follow: nova_agent::follow::Follow, reply: Sender<Message>, now: Instant) {
        // Files come only by the user's own door.
        let message = match self.say_following(id, text, files, follow, now) {
            Ok(()) => Message::Ok,
            Err(message) => Message::Error { message },
        };
        let _ = reply.send(message);
        self.tell_watchers();
    }

    /// A side question's answer the user brings back with their message
    /// to session `id` («Вернуть в чат») and the reaction the message is:
    /// its agent hears them with that message, also when the message waits
    /// for its server first.
    pub fn carry(&mut self, id: u64, brought: Brought) {
        if let Some(slot) = self.sessions.get_mut(&id).filter(|_| brought.any()) {
            slot.carried = brought;
        }
    }

    pub(super) fn say(&mut self, id: u64, text: &str, files: &[Stored], now: Instant) -> Result<(), String> {
        self.say_as(id, text, files, None, now)
    }

    /// The user's own message (their window, `nova-ctl`), not the
    /// dispatcher's: to a task after its brief, its dispatcher hears of it.
    pub(super) fn say_by_user(&mut self, id: u64, text: &str, files: &[Stored], now: Instant) -> Result<(), String> {
        let brief = self.sessions.get(&id).is_some_and(|s| s.info.title.is_empty());
        self.say(id, text, files, now)?;
        let Some(slot) = self.sessions.get(&id).filter(|_| !brief) else { return Ok(()) };
        if let Some(parent) = slot.info.parent {
            let line = super::updates::said(id, &slot.info.title, text);
            self.tell_parent_said(parent, id, line);
        }
        Ok(())
    }

    /// A message to session `id`'s agent; `source`: who says it when not
    /// the user ([`nova_agent::wire::UPDATES`]), as the journal keeps it.
    pub(super) fn say_as(&mut self, id: u64, text: &str, files: &[Stored], source: Option<&str>, now: Instant) -> Result<(), String> {
        self.check_first_task_login(id)?;
        if let Some(slot) = self.sessions.get(&id).filter(|s| s.info.voice_of.is_some() && s.info.profile.is_none()) {
            let login = (slot.info.provider, slot.info.account);
            if !self.side_available(id, "secretary", login, slot.info.model.as_deref()) {
                return Err(crate::words::chat::side_limit().into());
            }
        }
        let settings = self.dispatcher_settings_store();
        // Told something, it no longer goes on by itself after the limit ([`super::resume`]).
        self.unresume(id);
        // And a stopped session hears its subtasks again ([`super::parents`]).
        if let Some(slot) = self.sessions.get_mut(&id) {
            // A person's word answers its question; the service's own (updates, a repeat's
            // run, going on after the limit, a returned pull request) does not ([`super::asks`]).
            if source.is_none() {
                slot.answered();
            }
            slot.heard_again();
            // What it does next is a new turn: its next `start_task` is new work ([`super::subtask`], #1124).
            slot.sub.told();
            // A phrase of the turn before is of no use to this one ([`super::quick`]).
            slot.talk.message_sent();
        }
        // A task whose profile's server is full waits for it ([`super::queue`]).
        if self.must_wait(id) {
            self.hold(id, text, files, source);
            return Ok(());
        }
        // What it missed in a voice talk goes ahead of whatever it is told next, and the person's own words
        // after a while away say how long ([`super::quick`]).
        // A message that waited in the queue was said when it was queued ([`Brought::said_at`]).
        let said_at = self.sessions.get(&id).and_then(|s| s.carried.said_at).filter(|_| source.is_none()).unwrap_or_else(super::now_ms);
        let mut missed = self.missed(id, source.is_none(), said_at);
        // A soul changed while it ran: told once, ahead of whatever it hears next ([`super::soul`]).
        missed.extend(self.soul_note(id));
        // A secretary hears which thoughts of the dispatcher's news the person did not hear ([`super::thoughts`]).
        missed.extend(self.thoughts_ahead(id));
        // Its project's board, ahead of its first word: who works beside it and what stands ([`super::board`]).
        missed.extend(self.board_ahead(id, source));
        // A digest that waited (a voice talk, the service's restart) is applied before
        // the agent wakes, and the new session hears the tasks as the service knows them ([`super::compact`]).
        self.apply_compaction(id);
        let tasks = self.digest_tasks(id);
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        let mut said = Said::new(text, files);
        // The user's own message takes the side answer they bring back and the reaction it is.
        let brought = if source.is_none() { std::mem::take(&mut slot.carried) } else { Brought::default() };
        let request_seq = if files.is_empty() && brought.aside.is_none() && brought.reaction.is_none() {
            slot.request_seq(text, source)
        } else { None };
        if let Some(seq) = request_seq {
            missed.push(format!("[NovaOS request_turn={seq}]"));
        }
        if source.is_none() {
            slot.info.person_at = Some(said_at);
        }
        // Words heard aloud: a Dispatcher's answer is kept short, the note closest to them ([`Brought::spoken`]).
        let missed = brought.spoken(missed, slot.info.role);
        // Heard plainly, with the service's mark only when it was said aloud ([`nova_agent::aloud`]).
        let body = nova_agent::quick::ahead(&missed, &brought.told(&said.text));
        said.text = nova_agent::aloud::told(&body, brought.aloud.as_ref());
        // A CLI started on another login than the chat is set to now does not take the turn ([`super::login`]).
        slot.leave_old_login();
        if slot.agent.is_none() {
            slot.swap_leg();
        }
        if slot.hands_over() {
            slot.hand_over(said.clone(), tasks, &self.store, &self.inbox);
        } else if slot.needs_profile() {
            slot.resolve(said.clone(), &self.resolver, &self.serve, &self.inbox, now)?;
        } else {
            slot.wake(&self.models, &self.inbox, settings.clone(), &self.ready)?;
        }
        match slot.agent.is_some().then(|| slot.say_now(&said)) {
            // The CLI does not read: the user is told, nothing is journaled.
            Some(Err(err)) if err.kind() == std::io::ErrorKind::WouldBlock => {
                tracing::warn!(id, %err, "the agent reads no messages");
                return Err(err.to_string());
            }
            Some(Err(err)) => {
                tracing::warn!(id, %err, "the agent is gone; starting it again");
                slot.restart(&self.models, &self.inbox, settings, &self.ready, &said)?
            }
            _ => {}
        }
        let first = slot.info.title.is_empty();
        if first {
            slot.info.title = title(text, files);
        }
        slot.works(now);
        slot.request_origin = slot.this_turn().zip(request_seq);
        if brought.person {
            slot.person_heard();
        }
        let attachments = files.iter().map(|f| f.path.to_string_lossy().into_owned()).collect();
        slot.record_said(Item::User { relayed: brought.relayed, aloud: brought.aloud.map(Box::new), delivery: brought.delivery.map(Box::new),
            text: text.into(), attachments, source: source.map(String::from), aside: brought.aside, reaction: brought.reaction });
        self.store.save(&slot.info, false);
        // A chat's first message: a model may name it better than its first line.
        if first && source.is_none() {
            self.name_later(id, text);
        }
        if source.is_none() {
            self.ledger_input(id, text, !files.is_empty());
        }
        Ok(())
    }
}

impl Slot {
    /// The CLI died and its exit is not in yet: start it again, once
    /// (with the profile's server it ran on), and say `said` to it.
    fn restart(
        &mut self, models: &super::Models, inbox: &Sender<crate::actor::Msg>,
        settings: super::agents::SettingsStore, ready: &super::Ready, said: &Said,
    ) -> Result<(), String> {
        let endpoint = self.endpoint.take();
        self.stop();
        self.endpoint = endpoint;
        self.wake(models, inbox, settings, ready)?;
        match &self.agent {
            Some(_) => self.say_now(said).map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }
}

/// Paths the service did not copy itself (a client that wrote to the hub
/// directly): listed for the agent as they are.
pub fn uncopied(paths: Vec<String>) -> Vec<Stored> {
    paths.into_iter().map(|p| Stored { path: p.into(), picture: None, told: None }).collect()
}

/// The first line of the first message, shortened; a message of files
/// alone is named after the first of them.
pub(super) fn title(text: &str, files: &[Stored]) -> String {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty());
    let name = files.first().and_then(|f| f.path.file_name()).map(|n| n.to_string_lossy().into_owned());
    let first = match (first, name) {
        (Some(line), _) => line.to_string(),
        (None, Some(name)) => crate::words::chat::attachment(&name),
        (None, None) => String::new(),
    };
    let mut t: String = first.chars().take(TITLE_CHARS).collect();
    if first.chars().count() > TITLE_CHARS {
        t.push('…');
    }
    t
}

#[cfg(test)]
#[path = "spoken_tests.rs"]
mod spoken_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::wire::Request;

    fn picture(path: &str) -> Stored {
        Stored { path: path.into(), picture: Some(Picture { path: path.into(), media_type: "image/webp", bytes: vec![1] }), told: None }
    }

    fn file(path: &str) -> Stored {
        Stored { path: path.into(), picture: None, told: None }
    }

    #[test]
    fn pictures_go_inside_and_other_files_are_listed_after_the_text() {
        let said = Said::new("что тут?", &[picture("/s/1/files/a.webp"), file("/s/1/files/log.txt"), file("/s/1/files/b.png")]);
        assert_eq!(said.text, "что тут?\n\nВложения:\n- /s/1/files/log.txt\n- /s/1/files/b.png");
        assert_eq!(said.pictures.iter().map(|p| (p.path.to_str().unwrap(), p.media_type)).collect::<Vec<_>>(), [("/s/1/files/a.webp", "image/webp")]);
        assert_eq!(Said::new("", &[file("/f/x.pdf")]).text, "Вложения:\n- /f/x.pdf");
        assert_eq!(Said::new("hi", &[picture("/f/a.png")]).text, "hi", "a picture alone adds no list");
    }

    #[test]
    fn the_agent_gets_pictures_and_the_journal_the_copies() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        let (reply, answer) = std::sync::mpsc::channel();
        w.hub.say_with(id, "", vec![picture("/s/1/files/a.webp"), file("/s/1/files/notes.md")], Default::default(), reply, w.now);
        assert_eq!(answer.recv().unwrap(), Message::Ok);
        w.later(std::time::Duration::ZERO);
        let fakes = w.fakes.lock().unwrap();
        assert_eq!(fakes.said, ["Вложения:\n- /s/1/files/notes.md"]);
        assert_eq!(fakes.pictures, [vec![("/s/1/files/a.webp".into(), "image/webp")]]);
        drop(fakes);
        let seen = w.seen();
        assert_eq!(seen[0].item, Item::User { relayed: false, aloud: None, delivery: None,
            text: String::new(), attachments: vec!["/s/1/files/a.webp".into(), "/s/1/files/notes.md".into()], source: None, aside: None, reaction: None });
        assert_eq!(w.hub.list()[0].title, "Вложение: a.webp");
        // A client writing to the hub itself: its paths are listed as given.
        assert_eq!(w.ask(Request::Say { id, text: "и это".into(), attachments: vec!["/tmp/x.png".into()], follow: Default::default(), aside: None, reaction: None, heard: false }), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said[1], "и это\n\nВложения:\n- /tmp/x.png");
        let (reply, answer) = std::sync::mpsc::channel();
        w.hub.say_with(99, "x", vec![], Default::default(), reply, w.now);
        assert!(matches!(answer.recv().unwrap(), Message::Error { .. }));
    }

    #[test]
    fn a_side_answer_brought_back_goes_ahead_of_the_message_and_beside_it_in_the_journal() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        let carried = nova_agent::aside::Carried::new("что такое PTY?", "Псевдотерминал.");
        let say = Request::Say { id, text: "опиши это в README".into(), attachments: vec![], follow: Default::default(), aside: Some(carried.clone()), reaction: None, heard: false };
        assert_eq!(w.ask(say), Message::Ok);
        let heard = w.fakes.lock().unwrap().said[0].clone();
        assert_eq!(heard, nova_agent::aside::told("опиши это в README", &carried), "the agent hears the side answer first");
        let seen = w.seen();
        let user = seen.iter().find(|e| matches!(e.item, Item::User { .. })).unwrap();
        assert_eq!(user.item, Item::User { relayed: false, aloud: None, delivery: None,
            text: "опиши это в README".into(), attachments: vec![], source: None, aside: Some(carried), reaction: None }, "as typed, the side question beside it");
        assert_eq!(w.hub.list()[0].title, "опиши это в README", "the title is the user's words");
        assert_eq!(w.ask(Request::say(id, "и ещё")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said[1], "и ещё", "it went once");
    }

    #[test]
    fn a_profile_session_keeps_the_pictures_until_its_cli_starts() {
        let mut w = World::new(scratch());
        let id = w.create_on(nova_agent::Provider::CLAUDE, Some("Шлюз"));
        let (reply, _answer) = std::sync::mpsc::channel();
        w.hub.say_with(id, "глянь", vec![picture("/s/2/files/a.webp")], Default::default(), reply, w.now);
        assert!(w.fakes.lock().unwrap().said.is_empty());
        w.resolved();
        let fakes = w.fakes.lock().unwrap();
        assert_eq!((fakes.said.as_slice(), fakes.pictures.len()), (["глянь".to_string()].as_slice(), 1));
    }
}
