// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Удалить проект…» of a project's menu in the sidebar, as a model: a
//! card first ([`Forgetting`]) — «Удалить проект «X»?», what goes (the
//! project with its roles and instructions, its dispatcher to the
//! archive), what stays (its folders on the disk, its chats and tasks),
//! and who works in it now — then «Отмена» and «Удалить». Only «Удалить»
//! asks the service, as `nova-ctl project delete ID` does
//! ([`nova_agent::wire::Request::DeleteProject`]): projects are the
//! user's, never an agent's door's. Esc, «Отмена» or a press beside it
//! leaves everything as it was.

use super::{Ask, Reply};
use crate::words::{archive as aw, forget as w, forms};
use crate::{BrainApp, Role, SessionInfo};
use nova_agent::at_work::{seen_at_work, Why};

/// At most this many of those at work are named; the rest are counted:
/// the card stays a card.
const NAMED: usize = 5;

/// The card and the deletion it sent.
#[derive(Default)]
pub(super) struct Forget {
    asking: Option<Forgetting>,
    /// The project asked to go, by id and name: its answer's note.
    sent: Option<(String, String)>,
}

/// The card that asks before a project is deleted.
#[derive(Debug, Clone, PartialEq)]
pub struct Forgetting {
    pub id: String,
    pub name: String,
    pub folders: Vec<String>,
    /// It has a dispatcher, which goes to the archive with it.
    pub dispatcher: bool,
    /// Its chats and tasks, which stay.
    pub chats: usize,
    /// Who works in it now: the session's name, whether it is the dispatcher, why.
    pub working: Vec<(String, bool, Why)>,
    /// Where the card stands (the menu that opened it).
    pub at: (f32, f32),
}

impl Forgetting {
    pub fn question(&self) -> String {
        w::ask(&self.name)
    }

    /// What goes, what stays and who works, one line each.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![w::goes().to_string()];
        if self.dispatcher {
            out.push(w::dispatcher_goes().to_string());
        }
        match self.folders.as_slice() {
            [] => {}
            [one] => out.push(w::folder_stays(one)),
            [first, rest @ ..] => out.push(w::folders_stay(first, rest.len())),
        }
        if self.chats > 0 {
            out.push(w::chats_stay(&w::chats(self.chats)));
        }
        for (name, dispatcher, why) in self.working.iter().take(NAMED) {
            out.push(match (dispatcher, why) {
                (true, _) => w::dispatcher_works().to_string(),
                (false, Why::Waits) => aw::waits(name),
                (false, _) => w::works(name),
            });
        }
        if self.working.len() > NAMED {
            out.push(aw::and_more(self.working.len() - NAMED));
        }
        out
    }

    /// In red under the lines: something works in the project.
    pub fn warn(&self) -> Option<&'static str> {
        (!self.working.is_empty()).then(w::at_work)
    }
}

impl BrainApp {
    /// «Удалить проект…» of project `id`'s menu: the card at `at`.
    pub fn forget_ask(&mut self, id: &str, at: (f32, f32)) {
        self.projects.popup = None;
        let Some(p) = self.projects.list.iter().find(|p| p.id == id).cloned().or_else(|| self.known_project(id)) else { return };
        let sessions = &self.sessions;
        let of = |s: &SessionInfo| self.projects.of_session(s, sessions).as_deref() == Some(id);
        let members: Vec<&SessionInfo> = sessions.iter().filter(|s| of(s)).collect();
        let dispatcher = |s: &SessionInfo| s.role == Role::Dispatcher;
        let working = members
            .iter()
            .filter_map(|s| seen_at_work(s).map(|why| (named(s), dispatcher(s), why)))
            .collect();
        self.projects.forget.asking = Some(Forgetting {
            id: p.id.clone(),
            name: p.name.clone(),
            folders: p.folders.clone(),
            dispatcher: members.iter().any(|s| dispatcher(s)),
            chats: members.iter().filter(|s| !dispatcher(s)).count(),
            working,
            at,
        });
    }

    /// The card, while it asks.
    pub fn forgetting(&self) -> Option<&Forgetting> {
        self.projects.forget.asking.as_ref()
    }

    /// «Удалить» on the card: the service forgets the project.
    pub fn forget_confirm(&mut self) {
        let Some(f) = self.projects.forget.asking.take() else { return };
        self.note = Some(w::deleting(&f.name));
        self.projects.forget.sent = Some((f.id.clone(), f.name));
        self.projects.busy = true;
        self.ask_projects(Ask::Delete(f.id));
    }

    /// «Отмена», Esc or a press beside the card.
    pub fn forget_cancel(&mut self) {
        self.projects.forget.asking = None;
    }

    /// The service answered the card's deletion: the note says so.
    pub(super) fn forget_reply(&mut self, reply: &Reply) {
        let Reply::Deleted(got) = reply else { return };
        let Some((id, name)) = self.projects.forget.sent.take() else { return };
        match got {
            Ok(gone) if *gone == id => self.note = Some(w::deleted(&name)),
            Ok(_) => self.projects.forget.sent = Some((id, name)),
            Err(err) => {
                self.note = None;
                self.status = Some(super::said(forms::project_undeleted(), err));
            }
        }
    }
}

/// The name a card gives a session.
fn named(s: &SessionInfo) -> String {
    let title = if s.title.trim().is_empty() { crate::title::untitled().to_string() } else { crate::title::shown(&s.title) };
    nova_agent::archive_ask::named(&nova_agent::archive_ask::Asked { id: s.id, title })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::Req;
    use crate::{Autonomy, NewChat, Provider, State};
    use nova_agent::projects::Project;
    use std::sync::mpsc::Receiver;

    fn app() -> (BrainApp, Receiver<crate::io::Asked>) {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/p".into(), profile: None };
        // Nothing here waits for the window's threads: the requests are tapped, never sent.
        let woke = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wake: crate::Waker = std::sync::Arc::new(move || {
            woke.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        let mut a = BrainApp::new("/nonexistent/nova-brain-forget.sock".into(), chat, wake);
        let asked = a.tap_requests();
        (a, asked)
    }

    fn session(id: u64, role: Role, parent: Option<u64>, state: State, cwd: &str) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: cwd.into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: format!("Ч{id}"), state, agent_session: None, created: 0, updated: 0, plan: None, role, parent, voice_of: None, project: (role == Role::Dispatcher).then(|| "p1".to_string()), rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    fn deletes(asked: &Receiver<crate::io::Asked>) -> Vec<String> {
        asked.try_iter().filter_map(|(r, _)| match r {
            Req::Project(ask) => match *ask {
                Ask::Delete(id) => Some(id),
                _ => None,
            },
            _ => None,
        }).collect()
    }

    fn project() -> Project {
        Project { id: "p1".into(), name: "Сайт".into(), folders: vec!["/src/site".into(), "/src/api".into()], ..Project::default() }
    }

    #[test]
    fn the_card_says_what_goes_what_stays_and_who_works_and_only_its_button_deletes() {
        let (mut a, asked) = app();
        a.projects.know(vec![project()]);
        a.sessions = vec![
            session(1, Role::Dispatcher, None, State::Idle, "/src/site"),
            session(2, Role::Chat, Some(1), State::Working, "/src/site/.nova/worktrees/s2"),
            session(3, Role::Chat, None, State::Waiting, "/src/api"),
            session(4, Role::Chat, None, State::Idle, "/elsewhere"),
        ];
        a.forget_ask("p1", (10.0, 20.0));
        let card = a.forgetting().cloned().expect("asked first");
        assert_eq!(card.question(), "Удалить проект «Сайт»?");
        assert_eq!(card.lines(), [
            "Проект уйдёт из списка вместе с его ролями и инструкциями",
            "Его Диспетчер уйдёт в архив",
            "Папки остаются на диске: /src/site и ещё 1",
            "Чаты и задачи проекта остаются (2 чата) и дальше работают с ролями системы",
            "2 «Ч2» работает и не прервётся",
            "3 «Ч3» ждёт вашего ответа",
        ]);
        assert_eq!(card.warn(), Some("Сейчас в проекте идёт работа."));
        assert!(deletes(&asked).is_empty(), "the card asks, nothing is deleted yet");
        a.forget_cancel();
        assert!(a.forgetting().is_none() && deletes(&asked).is_empty(), "«Отмена» deletes nothing");

        a.forget_ask("p1", (10.0, 20.0));
        a.forget_confirm();
        assert!(a.forgetting().is_none());
        assert_eq!(deletes(&asked), ["p1"], "«Удалить»: as nova-ctl project delete p1");
        assert_eq!(a.note(), Some("Проект «Сайт» удаляется…"));
        a.project_reply(Reply::Deleted(Ok("p1".into())));
        assert_eq!(a.note(), Some("Проект «Сайт» удалён. Папки и чаты остались."));
    }

    #[test]
    fn a_quiet_project_has_no_warning_and_a_refusal_is_said() {
        let (mut a, _asked) = app();
        a.projects.know(vec![Project { folders: vec!["/src/site".into()], ..project() }]);
        a.sessions = vec![session(1, Role::Dispatcher, None, State::Asleep, "/src/site")];
        a.forget_ask("p1", (0.0, 0.0));
        let card = a.forgetting().cloned().unwrap();
        assert_eq!(card.warn(), None);
        assert!(card.lines().contains(&"Папка остаётся на диске: /src/site".to_string()));
        assert!(!card.lines().iter().any(|l| l.starts_with("Чаты")), "no chats, no line of them");
        a.forget_confirm();
        a.project_reply(Reply::Deleted(Err("no project p1".into())));
        assert_eq!(a.note(), None);
        assert_eq!(a.status.as_deref(), Some("Проект не удалён: no project p1"));
    }

    #[test]
    fn an_unknown_project_opens_no_card() {
        let (mut a, _asked) = app();
        a.forget_ask("nope", (0.0, 0.0));
        assert!(a.forgetting().is_none());
    }
}
