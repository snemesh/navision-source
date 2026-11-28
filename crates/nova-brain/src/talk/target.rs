// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whom «Разговор» talks with. The microphone turned on in a chat talks
//! about that chat, with its voice companion ([`Role::Companion`]): a
//! session of the service's that looks at the chat, answers briefly and
//! passes on what the user wants; the window stays on the chat. Turned on
//! in a project's dispatcher it talks with that dispatcher, with all its
//! project's tasks; anywhere else (the desktop's dispatcher, «Задачи», a
//! new chat) with the desktop's. While talking, the composer's «Голос: …»
//! says with whom and switches: a chat ↔ its dispatcher (its project's,
//! else the desktop's), a project's dispatcher ↔ the desktop's. Opening
//! another chat changes nothing.
//!
//! Companions are part of talking, not chats of the user's: the lists keep
//! them out ([`BrainApp::keep_companions_out`]).

use crate::{io::Req, BrainApp, SessionInfo};
use nova_agent::wire::Role;

/// Whom the voice talks with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    /// The desktop's dispatcher, of no project ([`BrainApp::dispatcher`]).
    #[default]
    Dispatcher,
    /// Project dispatcher `.0`: listed already, so its id is known.
    Project(u64),
    /// Chat `.0`, by its voice companion.
    Chat(u64),
}

/// Ids the service gave in reply, before its list names them: phrases
/// said meanwhile go to them.
#[derive(Debug, Default)]
pub struct Found {
    pub dispatcher: Option<u64>,
    /// Chat → its companion.
    pub companions: Vec<(u64, u64)>,
    /// Dispatcher → its secretary; `None`: the service makes none, the voice talks with the dispatcher itself
    /// ([`super::secretary`]).
    pub secretaries: Vec<(u64, Option<u64>)>,
    /// The service made no secretary once (an older one): it is not asked again, the voice talks with dispatchers.
    pub no_secretaries: bool,
    /// The dispatcher asked for is to be shown once found, if the window
    /// still shows what it showed then (`.0`): never thrown over a chat
    /// or a project's dispatcher the user opened meanwhile.
    pub show: Option<Option<u64>>,
}

impl BrainApp {
    /// Whom the microphone turned on now talks with: the chat shown, if it
    /// is a chat of the user's or a task; the project's dispatcher shown;
    /// else (the desktop's dispatcher, a page) the desktop's dispatcher.
    pub(super) fn target_here(&self) -> Target {
        if self.tasks_page_open() || self.profiles.open || self.projects.open {
            return Target::Dispatcher;
        }
        match self.current.and_then(|id| self.sessions.iter().find(|s| s.id == id)) {
            Some(s) if s.role == Role::Chat => Target::Chat(s.id),
            Some(s) if s.role == Role::Dispatcher && s.project.is_some() => Target::Project(s.id),
            _ => Target::Dispatcher,
        }
    }

    /// The dispatcher chat `chat` goes with: its project's, when the
    /// project has one listed, else the desktop's.
    fn dispatcher_of(&self, chat: u64) -> Target {
        let project = self.sessions.iter().find(|s| s.id == chat).and_then(|s| s.project.as_deref());
        let of = |s: &&SessionInfo| s.role == Role::Dispatcher && s.project.is_some() && s.project.as_deref() == project;
        self.sessions.iter().find(of).map_or(Target::Dispatcher, |d| Target::Project(d.id))
    }

    /// Whom the composer's «Голос: …» switches to now, if anyone: from a
    /// chat to its dispatcher; from a dispatcher to the chat or the
    /// project's dispatcher shown; from the project's dispatcher shown to
    /// the desktop's.
    fn switch_to(&self) -> Option<Target> {
        let here = self.target_here();
        let next = match self.talk.target {
            Target::Chat(chat) => self.dispatcher_of(chat),
            now if now != here => here,
            Target::Project(_) => Target::Dispatcher,
            Target::Dispatcher => return None,
        };
        (next != self.talk.target).then_some(next)
    }

    /// The name of the project whose dispatcher the voice talks with
    /// (`None`: a chat, or the desktop's dispatcher), its id when the
    /// project is not known yet.
    pub fn talk_project(&self) -> Option<String> {
        let Target::Project(id) = self.talk.target else { return None };
        let project = self.sessions.iter().find(|s| s.id == id)?.project.clone()?;
        Some(self.known_project(&project).map_or(project, |p| p.name))
    }

    /// The chat the voice talks about, if it talks about one.
    pub fn talk_about(&self) -> Option<u64> {
        match self.talk.target {
            Target::Chat(id) => Some(id),
            Target::Dispatcher | Target::Project(_) => None,
        }
    }

    /// The session the voice talks to, once known.
    pub(super) fn talk_session(&self) -> Option<u64> {
        match self.talk.target {
            Target::Dispatcher | Target::Project(_) => self.talk_dispatcher().and_then(|d| self.voice_of_dispatcher(d)),
            Target::Chat(chat) => self.companion_of(chat),
        }
    }

    /// The conversation that goes with the voice in the window: the
    /// dispatcher's, or the chat talked about.
    pub(super) fn talk_shown(&self) -> Option<u64> {
        match self.talk.target {
            Target::Dispatcher => self.dispatcher(),
            Target::Project(id) | Target::Chat(id) => Some(id),
        }
    }

    /// Chat `chat`'s voice companion, as the service listed it.
    fn companion_of(&self, chat: u64) -> Option<u64> {
        let listed = self.talk.companions.iter().find(|s| s.parent == Some(chat)).map(|s| s.id);
        listed.or_else(|| self.talk.found.companions.iter().find(|(c, _)| *c == chat).map(|(_, id)| *id))
    }

    /// Follow whom the voice talks with, asking the service for it when its
    /// id is not known; `show`: the dispatcher is shown (a chat talked
    /// about stays as it is).
    pub(super) fn reach_talk(&mut self, show: bool) {
        let chat = match self.talk.target {
            Target::Chat(chat) => chat,
            Target::Dispatcher => return self.reach_dispatcher(show),
            Target::Project(id) => {
                if show {
                    self.select(id);
                }
                return self.reach_secretary(id);
            }
        };
        match self.companion_of(chat) {
            Some(id) => self.talk.follow.follow(id),
            // Not made yet: whom the voice talked with before is no longer heard, nor told what is said.
            None => {
                self.talk.follow.leave();
                if self.talk.asked.is_none() {
                    self.talk.asked = Some(Target::Chat(chat));
                    self.ask(Req::Companion { of: chat });
                }
            }
        }
    }

    /// The service made (or had) chat `of`'s voice companion `id`.
    pub(crate) fn companion_found(&mut self, of: u64, id: u64) {
        if self.secretary_found(of, Some(id)) {
            return;
        }
        self.talk.found.companions.retain(|(c, _)| *c != of);
        self.talk.found.companions.push((of, id));
        if self.talk.target != Target::Chat(of) {
            return;
        }
        self.talk.asked = None;
        self.talk.follow.follow(id);
        if self.talk.state.on() {
            self.send_unsent(id);
        }
    }

    /// The composer's «Голос: …» has somewhere to switch to ([`Self::switch_to`]).
    pub fn talk_can_switch(&self) -> bool {
        self.talk.state.on() && self.switch_to().is_some()
    }

    /// The composer's «Голос: …» while talking: to whom
    /// [`Self::switch_to`] names. What was being said is silenced, and
    /// nothing said before is read out.
    pub fn switch_talk(&mut self) {
        if !self.talk.state.on() {
            return;
        }
        if let Some(next) = self.switch_to() {
            self.talk_with(next);
        }
    }

    /// The window opened session `id`. While the voice talks with a
    /// dispatcher, opening another dispatcher (a project's, or the
    /// desktop's) takes the voice there: the dispatcher shown is the one
    /// heard. A chat opened changes nothing, nor anything opened while the
    /// voice talks about a chat.
    pub(crate) fn talk_follows_shown(&mut self, id: u64) {
        if !self.talk.state.on() || matches!(self.talk.target, Target::Chat(_)) {
            return;
        }
        let shown = self.sessions.iter().find(|s| s.id == id);
        let Some(s) = shown.filter(|s| s.role == Role::Dispatcher) else { return };
        let next = if s.project.is_some() { Target::Project(id) } else { Target::Dispatcher };
        if next != self.talk.target {
            self.talk_with(next);
        }
    }

    /// The voice talks with `next` from now on. What was being said is
    /// silenced, and nothing said before is read out; the window stays.
    fn talk_with(&mut self, next: Target) {
        // What was being said for the one before goes unheard there, told to it while it is still followed.
        let left = self.talk.state.leave(std::time::Instant::now());
        self.run_talk(left);
        self.talk.target = next;
        self.talk.found.show = None;
        self.talk.asked = None;
        self.talk.unsent.clear();
        self.talk.state.since_ms = super::app::now_ms();
        // Shown only once the user asks for it: the window stays where it is.
        self.reach_talk(false);
        let talk = &mut self.talk;
        let effects = talk.state.observe(talk.follow.id, &talk.follow.transcript);
        self.run_talk(effects);
    }

    /// Keep the chats' voice companions out of the lists: the service's
    /// list (and its changes) put them in [`BrainApp::sessions`]; they go
    /// to [`super::app::Conversation::companions`]. `removed`: ids gone.
    pub(crate) fn keep_companions_out(&mut self, removed: &[u64]) {
        self.talk.found.companions.retain(|(_, id)| !removed.contains(id));
        let companions = &mut self.talk.companions;
        companions.retain(|c| !removed.contains(&c.id));
        let (out, keep): (Vec<SessionInfo>, Vec<SessionInfo>) = std::mem::take(&mut self.sessions).into_iter().partition(|s| s.role == Role::Companion);
        self.sessions = keep;
        for c in out {
            match companions.iter_mut().find(|k| k.id == c.id) {
                Some(k) => *k = c,
                None => companions.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::talk::app::fake::FakeVoice;
    use crate::{Autonomy, NewChat, Provider, State};
    use std::path::PathBuf;
    use std::sync::Arc;

    fn info(id: u64, role: Role, parent: Option<u64>) -> SessionInfo {
        let mut s: SessionInfo = serde_json::from_str(r#"{"id":0,"provider":"claude","cwd":"/","state":"idle"}"#).unwrap();
        s.id = id;
        s.role = role;
        s.parent = parent;
        s.title = format!("чат {id}");
        s.state = State::Idle;
        s
    }

    fn app(voice: &FakeVoice) -> BrainApp {
        use nova_agent::profiles::{MemoryKeyring, Profiles};
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let store = Profiles::new("/nonexistent/nova-brain-talk-target-profiles.json".into(), Arc::new(MemoryKeyring::default()));
        let mut a = BrainApp::with_profiles(PathBuf::from("/nonexistent/nova-brain-talk-target.sock"), chat, Arc::new(|| {}), store);
        let prefs = std::env::temp_dir().join(format!("nova-brain-talk-target-{}/talk.json", std::process::id()));
        a.set_voice(Box::new(voice.clone()), crate::talk::prefs::Prefs { hint_seen: true }, prefs);
        a.sessions = vec![info(12, Role::Dispatcher, None), info(5, Role::Chat, None), info(6, Role::Chat, Some(12))];
        // The voice talks with the dispatcher itself, as with a service that makes no secretary (`talk/secretary.rs`).
        a.talk.found.no_secretaries = true;
        a
    }

    #[test]
    fn the_microphone_in_a_chat_talks_about_it_and_the_window_stays() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        a.select(5);
        a.toggle_talk();
        assert_eq!(a.talk.target, Target::Chat(5));
        assert_eq!(a.current, Some(5), "not thrown to the dispatcher");
        assert!(a.talk.asked.is_some(), "its companion is asked for");
        a.companion_found(5, 40);
        assert_eq!(a.talk.follow.id, Some(40));
        assert_eq!((a.talk_session(), a.current), (Some(40), Some(5)));
    }

    #[test]
    fn a_dispatchers_task_has_a_voice_of_its_own_too() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        a.select(6);
        a.toggle_talk();
        assert_eq!((a.talk.target, a.current), (Target::Chat(6), Some(6)));
    }

    #[test]
    fn elsewhere_the_dispatcher_as_before() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        a.select(12);
        a.toggle_talk();
        assert_eq!(a.talk.target, Target::Dispatcher);
        assert_eq!(a.talk.follow.id, Some(12));
    }

    /// A project's dispatcher (30) with its task (31), beside the desktop's (12).
    fn with_project(a: &mut BrainApp) {
        let mut project = info(30, Role::Dispatcher, None);
        project.project = Some("p-nova".into());
        let mut task = info(31, Role::Chat, Some(30));
        task.project = Some("p-nova".into());
        a.sessions.extend([project, task]);
    }

    /// Seen live 2026-11-11: the microphone turned on in NovaOS's project
    /// dispatcher talked with the desktop's, to which the project's tasks
    /// were strangers.
    #[test]
    fn the_microphone_in_a_projects_dispatcher_talks_with_it() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        with_project(&mut a);
        a.select(30);
        a.toggle_talk();
        assert_eq!(a.talk.target, Target::Project(30));
        assert_eq!((a.talk_session(), a.talk.follow.id, a.current), (Some(30), Some(30), Some(30)), "not the desktop's 12");
        assert_eq!(a.talk.asked, None, "listed: nothing to ask the service for");
        assert_eq!(a.talk_project().as_deref(), Some("p-nova"), "named by its id until the project is known");
        assert_eq!(a.talk_about(), None, "a dispatcher, not a chat talked about");
    }

    #[test]
    fn the_switch_in_a_projects_dispatcher_goes_to_the_desktops_and_back() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        with_project(&mut a);
        a.select(30);
        a.toggle_talk();
        assert!(a.talk_can_switch());
        a.switch_talk();
        assert_eq!((a.talk.target, a.talk.follow.id, a.current), (Target::Dispatcher, Some(12), Some(30)), "the window stays");
        assert_eq!(a.talk_project(), None);
        a.switch_talk();
        assert_eq!((a.talk.target, a.talk.follow.id), (Target::Project(30), Some(30)));
    }

    #[test]
    fn a_project_tasks_switch_goes_to_its_projects_dispatcher() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        with_project(&mut a);
        a.talk.companions.push(info(40, Role::Companion, Some(31)));
        a.select(31);
        a.toggle_talk();
        assert_eq!(a.talk.target, Target::Chat(31));
        a.switch_talk();
        assert_eq!((a.talk.target, a.talk.follow.id, a.current), (Target::Project(30), Some(30), Some(31)), "its project's, not the desktop's");
        a.switch_talk();
        assert_eq!((a.talk.target, a.talk.follow.id), (Target::Chat(31), Some(40)), "and back to the task shown");
    }

    /// Seen live 2026-11-11: talking, the user opened NovaOS's project
    /// dispatcher in the sidebar and was thrown to the desktop's.
    #[test]
    fn opening_a_projects_dispatcher_while_talking_keeps_the_window_and_takes_the_voice() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        with_project(&mut a);
        a.select(12);
        a.toggle_talk();
        assert_eq!(a.talk.target, Target::Dispatcher);
        a.show_chat(30);
        assert_eq!((a.current, a.talk.target, a.talk.follow.id), (Some(30), Target::Project(30), Some(30)));
        a.show_chat(31);
        assert_eq!((a.current, a.talk.target), (Some(31), Target::Project(30)), "a chat opened changes nothing");
        a.show_chat(12);
        assert_eq!((a.current, a.talk.target, a.talk.follow.id), (Some(12), Target::Dispatcher, Some(12)), "the desktop's again");
    }

    /// The desktop's dispatcher not made yet: asked for, and its id came
    /// after the user opened a project's dispatcher. It used to be shown.
    #[test]
    fn the_desktops_dispatcher_made_late_is_not_shown_over_what_was_opened() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        with_project(&mut a);
        a.sessions.retain(|s| s.id != 12);
        a.select(31);
        a.open_tasks_page();
        a.toggle_talk();
        assert_eq!(a.talk.target, Target::Dispatcher);
        assert_eq!(a.talk.asked, Some(Target::Dispatcher), "the desktop's is asked for");
        a.open_task(30);
        a.dispatcher_found(12);
        assert_eq!((a.current, a.talk.target, a.talk.follow.id), (Some(30), Target::Project(30), Some(30)), "not thrown to 12");
    }

    #[test]
    fn the_desktops_dispatcher_made_late_is_shown_when_nothing_was_opened() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        a.sessions.retain(|s| s.id != 12);
        a.open_tasks_page();
        a.toggle_talk();
        a.dispatcher_found(12);
        assert_eq!((a.current, a.talk.follow.id), (Some(12), Some(12)), "shown, as asked for");
    }

    #[test]
    fn the_desktops_dispatcher_alone_has_nowhere_to_switch() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        with_project(&mut a);
        a.select(12);
        a.toggle_talk();
        assert_eq!(a.talk.target, Target::Dispatcher);
        assert!(!a.talk_can_switch());
    }

    #[test]
    fn the_switch_goes_to_the_dispatcher_and_back_without_moving_the_window() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        a.talk.companions.push(info(40, Role::Companion, Some(5)));
        a.select(5);
        a.toggle_talk();
        assert_eq!(a.talk.follow.id, Some(40), "known: followed at once");
        a.switch_talk();
        assert_eq!((a.talk.target, a.talk.follow.id, a.current), (Target::Dispatcher, Some(12), Some(5)));
        a.switch_talk();
        assert_eq!((a.talk.target, a.talk.follow.id), (Target::Chat(5), Some(40)));
        a.select(6);
        assert_eq!(a.talk.follow.id, Some(40), "opening another chat changes nothing");
    }

    /// Review 14.11: switched to a chat whose companion was not made yet,
    /// the voice went on following the dispatcher: its answers were read.
    #[test]
    fn switched_to_a_chat_not_reached_yet_the_dispatcher_is_heard_no_more() {
        use crate::{Entry, Event, Item};
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        a.select(12);
        a.toggle_talk();
        assert_eq!(a.talk.follow.id, Some(12));
        let at = a.talk.state.since_ms;
        a.talk.follow.transcript.push(Entry { seq: 1, at, item: Item::Agent { event: Event::Text { id: "d".into(), delta: "Диспетчер говорит своё.".into() } } });
        a.select(5);
        a.switch_talk();
        assert_eq!(a.talk.target, Target::Chat(5));
        // Nobody followed until its companion is made: the dispatcher's journal goes, what comes of it
        // is not taken in (`Follow::pump` takes the followed id's only), «стоп» interrupts nobody.
        assert_eq!((a.talk.follow.id, a.talk_session()), (None, None));
        assert!(a.talk.follow.transcript.is_empty(), "the dispatcher's journal is not read");
        a.companion_found(5, 40);
        assert_eq!(a.talk.follow.id, Some(40));
    }

    #[test]
    fn companions_stay_out_of_the_lists() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        a.sessions.push(info(40, Role::Companion, Some(5)));
        a.keep_companions_out(&[]);
        assert!(a.sessions.iter().all(|s| s.role != Role::Companion));
        assert_eq!(a.companion_of(5), Some(40));
        a.keep_companions_out(&[40]);
        assert_eq!(a.companion_of(5), None, "gone with its chat");
    }

    /// 22.11 (`docs/system-brain/secretary.md`): the voice in a dispatcher talks with its secretary, the window shows the
    /// dispatcher; an older service makes none, and the voice talks with the dispatcher itself.
    #[test]
    fn the_voice_in_a_dispatcher_talks_with_its_secretary_and_the_window_stays_on_the_dispatcher() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        a.talk.found.no_secretaries = false;
        a.select(12);
        a.toggle_talk();
        assert_eq!(a.talk_dispatcher(), Some(12));
        assert!(a.talk.asked.is_some(), "its secretary is asked for");
        a.companion_found(12, 40);
        assert_eq!((a.talk.follow.id, a.current), (Some(40), Some(12)), "the secretary heard, the dispatcher's chat shown");
        assert!(!a.talk.found.companions.iter().any(|(c, _)| *c == 12), "a secretary is no chat's voice");
    }

    #[test]
    fn an_older_service_makes_no_secretary_and_the_voice_talks_with_the_dispatcher() {
        let voice = FakeVoice::default();
        let mut a = app(&voice);
        a.talk.found.no_secretaries = false;
        a.select(12);
        a.toggle_talk();
        a.talk_not_made(Some(12), "session 12 is no chat".into());
        assert_eq!(a.talk.follow.id, Some(12));
        assert!(a.talk.state.on(), "the talk goes on, with the dispatcher");
        assert!(a.talk.found.no_secretaries, "and it is not asked again");
    }
}
