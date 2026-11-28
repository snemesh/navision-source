// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Разговор» in the window's model: [`Talk`] over the compositor's voice
//! ([`super::link`]) and the agent service. The window starts no voice service
//! of its own: the compositor's one `nova-voxd` speaks and listens for it,
//! in the voice of Settings → Голос.
//!
//! It talks with whom the microphone was turned on at ([`super::target`]):
//! in a chat, that chat's voice companion, which looks at the chat and
//! tells the user about it — the window stays on the chat; elsewhere, the
//! dispatcher, which hands work to tasks, reads what they answer and tells
//! the user (turning talk on there shows it). The journal talked to is
//! followed on its own connection ([`Follow`]), so the user may open
//! another chat while talking, and the voice stays where it was — nothing
//! is cut off or read again — until the user switches it (the composer's
//! «Голос: …»).

use super::{
    keep::{Kept, MemoryStore, TalkStore},
    link::{Desk, Input, Socket, Voice},
    prefs::{prefs_path, Prefs},
    Do, Talk,
};
use crate::{follow::Follow, io::Req, BrainApp, State};
use nova_agent::wire::Role;
use std::{
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

/// «Разговор», with what it needs.
pub struct Conversation {
    pub state: Talk,
    pub prefs: Prefs,
    prefs_path: PathBuf,
    voice: Box<dyn Voice>,
    desk: Desk,
    /// The journal talked to (the dispatcher's or a companion's), followed while talking.
    pub follow: Follow,
    /// Phrases said before the id of whom they are for came.
    pub(super) unsent: Vec<String>,
    /// Whom the service was asked to make (the dispatcher or a chat's
    /// companion) and has not answered yet.
    pub(super) asked: Option<super::target::Target>,
    /// Talk was on when its effects last ran: the edge off is seen once,
    /// whichever way it came ([`BrainApp::run_talk`]).
    was_on: bool,
    /// Whom the voice talks with ([`super::target`]).
    pub target: super::target::Target,
    /// The chats' voice companions the service has: out of the lists.
    pub(crate) companions: Vec<crate::SessionInfo>,
    /// Ids the service gave before its list names them.
    pub found: super::target::Found,
    /// Where the conversation is kept across a restart of the window ([`super::keep`]).
    pub(super) keep: Box<dyn TalkStore>,
    /// What it keeps now, as last saved.
    pub(super) kept: Option<Kept>,
    /// Kept by the window before, to resume once the sessions are listed.
    pub(super) resume: Option<Kept>,
    /// Talk went off because the compositor's socket went: not the user's choice.
    pub(super) link_lost: bool,
    /// The user's own words in the composer's line ([`super::caption`]).
    pub caption: super::caption::Caption,
}

impl Conversation {
    /// The user's: the compositor's socket, the choices kept in
    /// [`prefs_path`], the dispatcher on the service at `socket`.
    pub(crate) fn new(socket: PathBuf, wake: nova_agent::Waker) -> Self {
        let path = prefs_path();
        let prefs = Prefs::load(&path);
        Self::with(Box::new(Socket::new(wake.clone())), prefs, path, Follow::new(socket, wake))
    }

    fn with(voice: Box<dyn Voice>, prefs: Prefs, prefs_path: PathBuf, follow: Follow) -> Self {
        let (unsent, companions) = (Vec::new(), Vec::new());
        let (target, found) = Default::default();
        let keep: Box<dyn TalkStore> = Box::new(MemoryStore::default());
        Self {
            state: Talk::default(),
            prefs,
            prefs_path,
            voice,
            desk: Desk::default(),
            follow,
            unsent,
            asked: None,
            was_on: false,
            target,
            companions,
            found,
            keep,
            kept: None,
            resume: None,
            link_lost: false,
            caption: Default::default(),
        }
    }
}

pub(super) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

impl BrainApp {
    /// The user's own dispatcher, when the service has one: never a
    /// project's ([`BrainApp::own_dispatcher`]).
    pub fn dispatcher(&self) -> Option<u64> {
        self.own_dispatcher().or(self.talk.found.dispatcher)
    }

    /// Turn «Разговор» on or off.
    pub fn toggle_talk(&mut self) {
        // The user's own choice: what the window before kept is not resumed over it.
        self.talk.resume = None;
        let mut effects = self.talk.state.toggle(now_ms());
        if self.talk.state.on() {
            self.talk.target = self.target_here();
            self.reach_talk(true);
            // The session talked to and its journal: never the chat shown, so
            // opening another chat changes nothing it says. Borrowed, not
            // copied: the journal is the dispatcher's whole day.
            let talk = &mut self.talk;
            effects.extend(talk.state.observe(talk.follow.id, &talk.follow.transcript));
            self.run_talk(effects);
            // The dispatcher's tasks that wait: their briefs, then their cards read ([`crate::task_cards`]).
            self.task_cards_listed();
            return;
        } else if !self.talk.prefs.hint_seen {
            // Turned off once: what it does is known now.
            self.talk_hint_seen();
        }
        self.run_talk(effects);
    }

    /// Talk is off: the socket goes, so nothing the system does wakes the
    /// window, and the dispatcher is no longer followed. It goes on with
    /// its tasks all the same unless it rests ([`BrainApp::rest_dispatcher`]):
    /// the service tells it their news, and its answers are banners.
    fn release_voice(&mut self) {
        if !self.talk.state.on() {
            self.talk.voice.close();
            self.talk.desk = Desk::default();
            self.talk.follow.stop();
        }
    }

    /// The shown dispatcher rests, or follows its tasks with nobody
    /// listening (talk off is not the dispatcher off). The list says so
    /// once the service took it; shown at once.
    pub fn rest_dispatcher(&mut self, rest: bool) {
        let Some(id) = self.current.filter(|id| self.sessions.iter().any(|s| s.id == *id && s.role == Role::Dispatcher)) else { return };
        self.rest_of(id, rest);
    }

    /// The first-use hint was read.
    pub fn talk_hint_seen(&mut self) {
        if !self.talk.prefs.hint_seen {
            self.talk.prefs.hint_seen = true;
            self.talk.prefs.store(self.talk.prefs_path.clone());
        }
    }

    /// Settings → Голос, where the voice is chosen and its key kept.
    pub fn open_voice_settings(&mut self) {
        for req in self.talk.desk.settings() {
            self.talk.voice.send(req);
        }
        self.release_voice();
    }

    /// `req` of Settings to the desktop, over talk's connection.
    pub(crate) fn ask_desk(&mut self, req: nova_ipc::Request) {
        for req in self.talk.desk.of_settings(req) {
            self.talk.voice.send(req);
        }
        self.release_voice();
    }

    /// A click on the paused microphone: it listens again.
    pub fn talk_mic_on(&mut self) {
        let effects = self.talk.state.mic_on();
        self.run_talk(effects);
    }

    /// Esc: silences the answer being spoken; false when nothing is (Esc is then the chat's).
    pub fn talk_escape(&mut self) -> bool {
        match self.talk.state.escape() {
            Some(effects) => {
                self.run_talk(effects);
                true
            }
            None => false,
        }
    }

    /// The dispatcher's id came from the service.
    pub(crate) fn dispatcher_found(&mut self, id: u64) {
        self.talk.found.dispatcher = Some(id);
        if self.talk.target != super::target::Target::Dispatcher {
            return;
        }
        self.talk.asked = None;
        // Shown only if it was to be and the window is still where it was
        // then: a chat or another dispatcher opened meanwhile stays.
        let show = self.talk.found.show.take().is_some_and(|was| was == self.current);
        if self.talk.state.on() && show {
            self.select(id);
        }
        // The voice talks with its secretary ([`super::secretary`]).
        self.reach_secretary(id);
    }

    /// Phrases said before session `id`, talked to, was known.
    pub(super) fn send_unsent(&mut self, id: u64) {
        for text in std::mem::take(&mut self.talk.unsent) {
            self.caption_sent(id, &text);
            let look = self.look_before_saying(id);
            self.ask(Req::Phrase { id, text, attachments: Vec::new(), follow: Default::default(), look });
        }
    }

    /// Follow the dispatcher (asking the service for it, made on first
    /// use, when its id is not known); `show`: the window shows it.
    pub(super) fn reach_dispatcher(&mut self, show: bool) {
        match self.dispatcher() {
            Some(id) => {
                if show {
                    self.select(id);
                }
                self.reach_secretary(id);
            }
            // Not made yet: whom the voice talked with before is no longer heard ([`Follow::leave`]).
            None => {
                self.talk.follow.leave();
                if self.talk.asked.is_none() {
                    self.talk.asked = Some(super::target::Target::Dispatcher);
                    self.talk.found.show = show.then_some(self.current);
                    self.ask(Req::Dispatcher { provider: self.new_chat.provider, autonomy: self.new_chat.autonomy });
                }
            }
        }
    }



    /// Whom the voice talks with is on a turn.
    fn talk_working(&self) -> bool {
        let info = |id| self.sessions.iter().chain(&self.talk.companions).find(|s| s.id == id);
        self.talk.follow.id.and_then(info).is_some_and(|s| matches!(s.state, State::Working | State::Waiting))
    }

    /// Where «Разговор» is, for the window.
    pub fn talk_phase(&self) -> super::Phase {
        self.talk.state.phase(self.talk_working())
    }

    /// Take in what the voice said and what the journal talked to shows
    /// now. Never waits. True when something changed.
    pub(crate) fn pump_talk(&mut self) -> bool {
        let mut changed = self.talk.follow.pump();
        let now = Instant::now();
        let working = self.talk_working();
        let mut effects = Vec::new();
        if self.talk.follow.take_rewound() {
            effects.extend(self.talk.state.rewound(now_ms()));
        }
        for got in self.talk.voice.received() {
            let (reqs, inputs) = self.talk.desk.take(got);
            // Events of other windows and replies change nothing here.
            changed |= !inputs.is_empty();
            for req in reqs {
                self.talk.voice.send(req);
            }
            for input in inputs {
                match input {
                    Input::Heard(heard) => {
                        trace_heard(&heard, self.talk.state.speaking());
                        effects.extend(self.talk.state.heard(&heard, working, now));
                        self.caption_heard(&heard);
                        if let Some(phrase) = self.talk.state.take_echoed() {
                            self.talk.caption.echo(&phrase, now);
                        }
                    }
                    Input::Spoke(ticket, spoke) => {
                        tracing::info!(ticket, ?spoke, "talk: speech");
                        effects.extend(self.talk.state.spoke(ticket, &spoke, now));
                    }
                    Input::Lost(why) if self.talk.state.on() => {
                        // NovaOS restarting under the window, most likely: what is kept stays.
                        self.talk.link_lost = true;
                        effects.extend(self.talk.state.stop(Some(why)));
                        self.talk.voice.close();
                    }
                    Input::Lost(_) => {}
                    Input::Refused(why) => self.status = Some(why),
                    Input::PauseRefused => effects.extend(self.talk.state.unpaused(now)),
                    Input::Unsaid { ticket, text, more } => effects.extend(self.talk.state.unsaid(ticket, &text, more)),
                }
            }
        }
        let session = self.talk.follow.id;
        let talk = &mut self.talk;
        effects.extend(talk.state.observe(session, &talk.follow.transcript));
        self.caption_journal();
        effects.extend(self.talk.state.timers(now));
        // The quick voice's phrases, after the journal: an answer already there leaves them unsaid.
        for push in self.talk.follow.take_pushes() {
            match push {
                nova_agent::wire::Message::Quick { id, turn, text, about } if Some(id) == session => {
                    effects.extend(self.talk.state.quick(turn, about, &text));
                }
                // A task went on with the answer said aloud to it ([`crate::voiced_tasks`]).
                nova_agent::wire::Message::VoicedTaken { id, approval } => effects.extend(self.task_took_aloud(id, &approval)),
                _ => {}
            }
        }
        changed |= !effects.is_empty();
        self.run_talk(effects);
        changed
    }

    /// The note of what was not heard that still waits for the voice's word
    /// (`talk/unheard.rs`, `Owed`) goes now, reckoned: ahead of a message
    /// typed in the field, and before the window's process ends.
    pub(crate) fn talk_owed_now(&mut self) {
        let effects = self.talk.state.owed_now();
        self.run_talk(effects);
    }

    /// The talk's nearest deadline (`talk/due.rs`): the window wakes then, once.
    pub fn talk_due(&self) -> Option<Instant> {
        self.talk.state.due().into_iter().chain(self.talk.caption.due()).min()
    }

    /// The window woke for [`Self::talk_due`]: what is due is done.
    pub fn talk_tick(&mut self) {
        self.talk_tick_at(Instant::now());
    }

    /// The same, at `now`: the deadlines are served from the list that tells them.
    pub(crate) fn talk_tick_at(&mut self, now: Instant) {
        self.talk.caption.expire(now);
        let effects = self.talk.state.timers(now);
        if !effects.is_empty() {
            self.run_talk(effects);
        }
    }

    pub(crate) fn run_talk(&mut self, effects: Vec<Do>) {
        for effect in effects {
            trace_do(&effect);
            match &effect {
                Do::Send(text) => self.talk_send(text.clone()),
                Do::Interrupt => {
                    if let Some(id) = self.talk.follow.id {
                        self.ask(Req::Interrupt { id });
                    }
                }
                Do::QuickSaid { turn, text } => self.talk.follow.quick_said(*turn, text.clone()),
                // Only the card it was said to, while it still waits: the service checks the rest (`hub/voiced`).
                Do::AnswerAloud { approval, seq, decision, heard } => {
                    let journal = &self.talk.follow.transcript;
                    let waits = crate::answers::last_card(journal, approval) == Some(*seq) && crate::answers::answer_of(journal, approval, *seq).is_none();
                    match self.talk.follow.id.filter(|_| waits) {
                        Some(id) => self.ask(Req::AnswerSaid { id, approval: approval.clone(), decision: *decision, heard: heard.clone() }),
                        None => tracing::info!(%approval, seq, "talk: the card answered aloud waits no more"),
                    }
                }
                // A dispatcher's task's card read aloud, by the user's door to that task (`crate::task_cards`).
                Do::AnswerTask { task, approval, decision, heard } => self.answered_task_aloud(*task, approval, *decision, heard),
                // Ahead of the phrase that follows it, on the same connection: the agent hears both in order.
                Do::Unheard { text, cut, rest } => {
                    if let Some(id) = self.talk.follow.id {
                        self.ask(Req::Unheard { id, text: text.clone(), cut: *cut, rest: *rest });
                    }
                }
                _ => {}
            }
            for req in self.talk.desk.order(&effect) {
                self.talk.voice.send(req);
            }
        }
        self.talk_edge();
        self.keep_talk_now();
        // The service gives quick phrases only while the talk is on, unpaused.
        let on = self.talk.state.on();
        self.talk.follow.talk(on, self.talk.state.held());
    }

    /// Talk went off — by its switch, a lost voice, a refused or missing
    /// microphone, a key not set, whom to talk with not made: every way
    /// ends here, once. What was asked or waits for that conversation goes
    /// with it, and the voice is let go, so the service tells nobody news
    /// for it and starts no turn for it (#1136).
    fn talk_edge(&mut self) {
        let on = self.talk.state.on();
        if std::mem::replace(&mut self.talk.was_on, on) && !on {
            self.talk.asked = None;
            self.talk.unsent.clear();
            self.talk.caption.clear();
            self.release_voice();
        }
    }

    /// The service did not make whom the voice was to talk with
    /// (`companion_of`: a chat's companion, else the dispatcher): the
    /// conversation ends saying why — nobody would ever answer it — and
    /// the next one asks again.
    pub(crate) fn talk_not_made(&mut self, companion_of: Option<u64>, why: String) {
        // No secretary from this service: the voice talks with the dispatcher itself ([`super::secretary`]).
        if let Some(d) = companion_of.filter(|d| self.secretary_found(*d, None)) {
            tracing::info!(dispatcher = d, %why, "talk: no secretary; talking with the dispatcher");
            return;
        }
        let whom = companion_of.map_or(super::target::Target::Dispatcher, super::target::Target::Chat);
        if whom == super::target::Target::Dispatcher {
            // «Открыть разговор» waited for the same dispatcher: it may ask again.
            self.sidebar.want_dispatcher = false;
        }
        if self.talk.asked != Some(whom) {
            self.status = Some(why);
            return;
        }
        self.talk.asked = None;
        let effects = if self.talk.state.on() { self.talk.state.stop(Some(why)) } else { Vec::new() };
        self.run_talk(effects);
    }

    /// A phrase said: to whom the voice talks with, once its id is known,
    /// with the composer's files (`talk/field.rs`); what is typed stays
    /// in the draft, to be sent with Enter.
    fn talk_send(&mut self, text: String) {
        match self.talk_session() {
            Some(id) => {
                self.scroll.stick = true;
                self.say_phrase(id, text);
            }
            None => {
                self.talk.unsent.push(text);
                self.reach_talk(true);
            }
        }
    }

    /// Start from `prefs` and keep the choices at `prefs_path` from now on
    /// (tests: `new` read, and would write, the user's own file).
    pub fn set_talk_prefs(&mut self, prefs: Prefs, prefs_path: PathBuf) {
        self.talk.prefs = prefs;
        self.talk.prefs_path = prefs_path;
    }

    /// Use `voice` and keep the choices at `prefs_path` from now on (tests).
    pub fn set_voice(&mut self, voice: Box<dyn Voice>, prefs: Prefs, prefs_path: PathBuf) {
        let follow = std::mem::replace(&mut self.talk.follow, Follow::new(PathBuf::new(), self.wake.clone()));
        let keep = std::mem::replace(&mut self.talk.keep, Box::new(MemoryStore::default()));
        let (kept, resume) = (self.talk.kept, self.talk.resume);
        self.talk = Conversation::with(voice, prefs, prefs_path, follow);
        (self.talk.keep, self.talk.kept, self.talk.resume) = (keep, kept, resume);
    }
}

/// A voice that keeps what is asked of it and says what a test queues.
/// The journal of «Разговор»: what the microphone said (not its level, nor
/// every interim of a phrase in silence) — enough to tell afterwards why a
/// speech stopped or was said again.
fn trace_heard(heard: &super::Heard, speaking: bool) {
    use super::Heard;
    match heard {
        Heard::Level(_) => {}
        Heard::Hearing { .. } if !speaking => {}
        Heard::Hearing { text, tail } => tracing::info!(%text, %tail, "talk: heard over the speech"),
        Heard::Phrase(phrase) => tracing::info!(%phrase, speaking, "talk: a phrase"),
        Heard::Voice(on) => tracing::info!(on, speaking, "talk: a voice on the microphone"),
        other => tracing::info!(?other, "talk: heard"),
    }
}

/// The journal of «Разговор»: what it asks of the voice.
fn trace_do(effect: &Do) {
    match effect {
        Do::Speak { ticket, text, more } => tracing::info!(ticket, more, chars = text.chars().count(), %text, "talk: speak"),
        Do::Append { ticket, text, more } => tracing::info!(ticket, more, chars = text.chars().count(), "talk: say more"),
        Do::Hush(tickets) => tracing::info!(?tickets, "talk: hush"),
        Do::Pause(tickets) => tracing::info!(?tickets, "talk: pause"),
        Do::Resume(tickets) => tracing::info!(?tickets, "talk: go on"),
        Do::Send(text) => tracing::info!(%text, "talk: send"),
        Do::QuickSaid { turn, text } => tracing::info!(turn, %text, "talk: a quick phrase said"),
        Do::Unheard { text, cut, rest } => tracing::info!(cut, rest, chars = text.chars().count(), %text, "talk: the user did not hear"),
        Do::AnswerAloud { approval, seq, decision, heard } => tracing::info!(%approval, seq, ?decision, %heard, "talk: a card answered aloud"),
        Do::AnswerTask { task, approval, decision, heard } => tracing::info!(task, %approval, ?decision, %heard, "talk: a task's card answered aloud"),
        Do::Listen | Do::ListenDozing | Do::Unlisten | Do::Interrupt | Do::Doze(_) => tracing::info!(?effect, "talk"),
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use crate::talk::link::Got;
    use nova_ipc::{Message, Request};
    use std::{cell::RefCell, rc::Rc};

    #[derive(Clone, Default)]
    pub struct FakeVoice {
        pub sent: Rc<RefCell<Vec<Request>>>,
        pub say: Rc<RefCell<Vec<Got>>>,
        /// Times the connection was let go.
        pub closed: Rc<RefCell<usize>>,
    }

    impl Voice for FakeVoice {
        fn send(&mut self, req: Request) {
            self.sent.borrow_mut().push(req);
        }
        fn received(&mut self) -> Vec<Got> {
            std::mem::take(&mut *self.say.borrow_mut())
        }
        fn close(&mut self) {
            *self.closed.borrow_mut() += 1;
        }
    }

    impl FakeVoice {
        pub fn sent(&self) -> Vec<Request> {
            std::mem::take(&mut *self.sent.borrow_mut())
        }
        pub fn reply(&self, msg: Message) {
            self.say.borrow_mut().push(Got::Message(msg));
        }
        pub fn event(&self, event: nova_ipc::Event) {
            self.reply(Message::Event { event });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeVoice;
    use super::*;
    use crate::{Autonomy, Entry, Event, Item, NewChat, Provider, SessionInfo};
    use nova_agent::profiles::{MemoryKeyring, Profiles};
    use nova_ipc::{Event as V, ListenState, Message, Request, SpeechEnd, SpeechPriority};
    use std::sync::Arc;

    /// The dispatcher, id 12, known to the window.
    fn dispatcher_info() -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id: 12, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: "Диспетчер".into(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Dispatcher, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    /// A window that knows its dispatcher and shows no chat.
    fn app(name: &str) -> (BrainApp, FakeVoice, PathBuf) {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let store = Profiles::new("/nonexistent/nova-brain-talk-profiles.json".into(), Arc::new(MemoryKeyring::default()));
        let mut a = BrainApp::with_profiles(format!("/nonexistent/nova-brain-talk-{name}.sock").into(), chat, Arc::new(|| {}), store);
        let voice = FakeVoice::default();
        let path = std::env::temp_dir().join(format!("nova-brain-talk-{name}-{}/talk.json", std::process::id()));
        a.set_voice(Box::new(voice.clone()), Prefs { hint_seen: false }, path.clone());
        a.sessions = vec![dispatcher_info()];
        // The voice talks with the dispatcher itself, as with a service that makes no secretary (`talk/secretary.rs`).
        a.talk.found.no_secretaries = true;
        // Nothing the worker answers reaches the window: with no service at
        // its socket it would answer «not made» at a time of its own, and a
        // test sees the service's answers only when it gives them
        // ([`BrainApp::on_res`]).
        a.res = std::sync::mpsc::channel().1;
        (a, voice, path)
    }

    fn conversation(text: &str, utterance: Option<u64>, more: bool) -> Request {
        Request::Speak { text: text.into(), voice: None, priority: SpeechPriority::Conversation, utterance, more, agent: false }
    }

    /// A project's dispatcher listed before the user's own (the service
    /// lists by last activity) is never the voice's (#1135).
    #[test]
    fn the_voice_talks_with_the_users_own_dispatcher_not_a_projects() {
        let (mut a, _, _) = app("own");
        let project = SessionInfo { id: 30, project: Some("p".into()), ..dispatcher_info() };
        a.sessions = vec![project.clone(), dispatcher_info()];
        assert_eq!(a.dispatcher(), Some(12));
        a.toggle_talk();
        assert_eq!(a.talk.follow.id, Some(12), "followed: the user's own");
        a.sessions = vec![project];
        assert_eq!(a.dispatcher(), None, "only a project's: the user's own is asked for, not taken from the project");
    }

    #[test]
    fn only_a_shown_dispatcher_rests_and_talk_off_leaves_it_watching() {
        let (mut a, _, _) = app("rest");
        a.rest_dispatcher(true);
        assert!(!a.sessions[0].rest, "not shown: nothing to switch");
        a.current = Some(12);
        a.toggle_talk();
        a.toggle_talk();
        assert!(!a.sessions[0].rest, "talk off is not the dispatcher off");
        a.rest_dispatcher(true);
        assert!(a.sessions[0].rest);
        a.rest_dispatcher(false);
        assert!(!a.sessions[0].rest);
    }

    #[test]
    fn talk_listens_on_the_socket_streams_the_answer_and_stops_by_id() {
        let (mut a, voice, _) = app("listen");
        a.composer.draft.paste("недописанное");
        a.toggle_talk();
        assert_eq!(voice.sent(), [Request::Listen { on: true, mode: Default::default() }], "no voice service of its own: the compositor's");
        voice.reply(Message::Ok); // subscribed
        voice.reply(Message::Ok); // listening
        voice.event(V::Listening { state: ListenState::On, echo: Some("cancelled".into()), reason: None });
        voice.event(V::Heard { text: "Покажи диски".into() });
        assert!(a.pump());
        assert_eq!(a.talk_phase(), super::super::Phase::Thinking);
        assert_eq!(a.composer.draft.text(), "недописанное", "the draft is left alone");
        let at = now_ms();
        a.talk.follow.transcript.push(Entry { seq: 1, at, item: Item::user("Покажи диски") });
        a.talk.follow.transcript.push(Entry { seq: 2, at, item: Item::Agent { event: Event::Text { id: "m".into(), delta: "Вот диски этой машины, их два. Первый".into() } } });
        a.pump();
        assert_eq!(voice.sent(), [conversation("Вот диски этой машины, их два.", None, true)]);
        // More text before the id came: it waits for it.
        if let Some(Entry { item: Item::Agent { event: Event::Text { delta, .. } }, .. }) = a.talk.follow.transcript.last_mut() {
            delta.push_str(" — системный, на нём сам NovaOS. ");
        }
        a.pump();
        assert!(voice.sent().is_empty());
        voice.reply(Message::Speech { utterance: 31 });
        a.pump();
        assert_eq!(voice.sent(), [conversation(" Первый — системный, на нём сам NovaOS.", Some(31), true)]);
        voice.reply(Message::Speech { utterance: 31 });
        voice.event(V::SpeechStarted { utterance: 31 });
        a.pump();
        assert_eq!(a.talk_phase(), super::super::Phase::Speaking);
        // The user talks over it: paused by its id, not every speech of the system…
        voice.event(V::Hearing { text: "подожди а что со вторым".into(), tail: "что со вторым".into() });
        a.pump();
        assert_eq!(voice.sent(), [Request::HoldSpeech { utterance: 31, paused: true }]);
        voice.reply(Message::Ok);
        // …and their phrase stops it.
        voice.event(V::Heard { text: "Подожди, а что со вторым?".into() });
        a.pump();
        assert_eq!(voice.sent(), [Request::StopSpeech { utterance: Some(31) }]);
        voice.reply(Message::Ok);
        voice.event(V::SpeechEnded { utterance: 31, reason: SpeechEnd::Stopped });
        a.pump();
        assert!(!a.talk.state.speaking());
        assert_eq!(*voice.closed.borrow(), 0, "connected while talking");
        a.toggle_talk();
        assert_eq!(voice.sent(), [Request::Listen { on: false, mode: Default::default() }]);
        assert_eq!(*voice.closed.borrow(), 1, "off: the socket goes, nothing of the system wakes the window");
        assert!(a.talk.prefs.hint_seen, "turned off once: the hint is not shown again");
    }

    /// A server's question in the dispatcher's chat is read aloud whole, and the «да» said after it
    /// goes to the service as the answer to that card, with the words ([`super::super::consent`]).
    #[test]
    fn a_servers_question_is_read_and_the_yes_after_it_answers_its_card() {
        let (mut a, voice, _) = app("consent");
        a.toggle_talk();
        let asked = a.tap_requests();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: Some("cancelled".into()), reason: None });
        a.pump();
        voice.sent();
        let question = "Отправить в «Избранное» от вашего имени?\n\nпроверка связи";
        let schema = serde_json::json!({"type": "object", "properties": {"confirm": {"type": "boolean"}}});
        let (tool, _) = crate::elicit::confirmation("tg", question, "form", &schema).unwrap();
        let card = Event::Approval(crate::Approval { id: "codex-1".into(), tool, reason: None });
        a.talk.follow.transcript.push(Entry { seq: 1, at: now_ms(), item: Item::user("напиши в Избранное: проверка связи") });
        a.talk.follow.transcript.push(Entry { seq: 2, at: now_ms(), item: Item::Agent { event: card } });
        a.pump();
        assert_eq!(voice.sent(), [conversation(question, None, false)], "the card's own words, whole");
        voice.reply(Message::Speech { utterance: 40 });
        voice.event(V::SpeechStarted { utterance: 40 });
        voice.event(V::SpeechEnded { utterance: 40, reason: SpeechEnd::Done });
        a.pump();
        voice.event(V::Heard { text: "Да, отправляй.".into() });
        a.pump();
        let said: Vec<Req> = asked.try_iter().map(|(r, _)| r).filter(|r| matches!(r, Req::AnswerSaid { .. } | Req::Phrase { .. })).collect();
        let [Req::AnswerSaid { id: 12, approval, decision: crate::Decision::Allow, heard }] = &said[..] else { panic!("{} asked, not one answer", said.len()) };
        assert_eq!((approval.as_str(), heard.as_str()), ("codex-1", "Да, отправляй."), "to the card, never to the agent as a message");
        // The service wrote the answer down: the next «да» is the agent's to hear.
        a.talk.follow.transcript.push(Entry { seq: 3, at: now_ms(), item: Item::Answered { approval: "codex-1".into(), decision: crate::Decision::Allow } });
        a.pump();
        voice.event(V::Heard { text: "Да, отправляй.".into() });
        a.pump();
        let said: Vec<Req> = asked.try_iter().map(|(r, _)| r).filter(|r| matches!(r, Req::AnswerSaid { .. } | Req::Phrase { .. })).collect();
        assert!(matches!(&said[..], [Req::Phrase { id: 12, text, .. }] if text == "Да, отправляй."), "{} asked", said.len());
    }

    /// The quick voice's phrase is said while the turn has said nothing,
    /// the service hears it was, and the answer comes a pause after its end.
    #[test]
    fn the_quick_phrase_is_said_the_service_hears_of_it_and_the_answer_comes_a_pause_after() {
        let (mut a, voice, _) = app("quick");
        a.toggle_talk();
        let (push, asked) = a.talk.follow.tap();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: Some("cancelled".into()), reason: None });
        a.pump();
        voice.sent();
        let told = |asked: &std::sync::mpsc::Receiver<crate::io::Asked>| -> Vec<String> {
            asked.try_iter().filter_map(|(r, _)| match r {
                Req::Talk { id, on, paused } => Some(format!("talk {id} {on} {paused}")),
                Req::QuickSaid { id, turn, text } => Some(format!("said {id} {turn} {text}")),
                _ => None,
            }).collect()
        };
        assert_eq!(told(&asked), ["talk 12 true false"], "the service gives this window quick phrases");
        a.talk.follow.transcript.push(Entry { seq: 1, at: now_ms(), item: Item::user("Что в почте?") });
        push.send(nova_agent::wire::Message::Quick { id: 12, turn: 4, text: "Так, сейчас гляну…".into(), about: 0 }).unwrap();
        a.pump();
        assert_eq!(voice.sent(), [conversation("Так, сейчас гляну…", None, false)], "whole: its end is heard");
        assert_eq!(told(&asked), ["said 12 4 Так, сейчас гляну…"]);
        voice.reply(Message::Speech { utterance: 40 });
        voice.event(V::SpeechStarted { utterance: 40 });
        a.talk.follow.transcript.push(Entry { seq: 2, at: now_ms(), item: Item::Agent { event: Event::Text { id: "m".into(), delta: "Новых писем два, оба от GitHub про сборки. Ещё".into() } } });
        a.pump();
        assert!(voice.sent().is_empty(), "the phrase plays: the answer waits for it to be heard");
        voice.event(V::SpeechEnded { utterance: 40, reason: SpeechEnd::Done });
        a.pump();
        let due = a.talk_due().expect("the window wakes after the pause");
        assert!(voice.sent().is_empty(), "not straight after the phrase");
        let effects = a.talk.state.tick(due);
        a.run_talk(effects);
        assert_eq!(voice.sent(), [conversation("Новых писем два, оба от GitHub про сборки.", None, true)], "a speech of its own after the pause");
        // «Выключи микрофон»: the service is told, and gives no more.
        a.talk.state.heard(&super::super::Heard::Phrase("Выключи микрофон.".into()), false, Instant::now());
        a.run_talk(Vec::new());
        assert_eq!(told(&asked), ["talk 12 true true"]);
    }

    #[test]
    fn a_phrase_takes_the_files_dropped_in_the_dispatchers_chat_and_leaves_the_typing() {
        let (mut a, voice, _) = app("files");
        a.toggle_talk();
        assert_eq!(a.current, Some(12), "talk shows the dispatcher");
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: None, reason: None });
        a.pump();
        // While it listens the composer is the user's as ever: typed, a screenshot dropped.
        a.composer.draft.paste("уточнение");
        a.attach_files(vec!["/tmp/скрин.png".into()]);
        voice.event(V::Heard { text: "Посмотри на этот скрин".into() });
        a.pump();
        assert!(a.composer.attachments.is_empty(), "the screenshot went with the phrase");
        assert_eq!(a.composer.draft.text(), "уточнение", "the typing waits for Enter");
        // A task's chat opened meanwhile keeps its files: the voice talks to the dispatcher.
        a.sessions.push(SessionInfo { id: 13, role: Role::Chat, parent: Some(12), title: "Задача".into(), ..dispatcher_info() });
        a.select(13);
        a.attach_files(vec!["/tmp/лог.txt".into()]);
        voice.event(V::Heard { text: "Как там дела".into() });
        a.pump();
        // The test's service is not there: the first phrase may come back
        // undelivered meanwhile and bring its screenshot back too.
        let left: Vec<_> = a.composer.attachments.list().iter().map(|f| f.path.clone()).filter(|p| *p != std::path::Path::new("/tmp/скрин.png")).collect();
        assert_eq!(left, [std::path::PathBuf::from("/tmp/лог.txt")], "not the dispatcher's chat: the file stays");
    }

    /// Review 14.11: Esc owes the note of what was not heard for up to two
    /// seconds; a message typed and sent meanwhile, or the window closed,
    /// must not go ahead of it or lose it.
    #[test]
    fn the_note_owed_goes_ahead_of_a_typed_message_and_before_the_window_closes() {
        let owing = |name: &str| {
            let (mut a, voice, _) = app(name);
            a.toggle_talk();
            voice.reply(Message::Ok);
            voice.reply(Message::Ok);
            voice.event(V::Listening { state: ListenState::On, echo: None, reason: None });
            a.pump();
            let later = now_ms() + 60_000;
            let text = |seq, delta: &str| Entry { seq, at: later, item: Item::Agent { event: Event::Text { id: "m".into(), delta: delta.into() } } };
            let journal = [Entry { seq: 1, at: later, item: Item::user("Что нового?") }, text(2, "Сборка прошла, тесты зелёные. ")];
            a.talk.state.observe(Some(12), &journal[..1]);
            let said = a.talk.state.observe(Some(12), &journal);
            assert!(matches!(said.first(), Some(Do::Speak { ticket: 1, .. })), "{said:?}");
            a.run_talk(said);
            a.talk.state.spoke(1, &crate::talk::Spoke::Started, Instant::now());
            assert!(a.talk_escape());
            assert!(a.talk.state.owed_due().is_some(), "owed until the voice says how much was heard");
            a
        };
        let mut a = owing("owed-send");
        a.composer.draft.paste("а что с установкой?");
        a.send();
        assert!(a.talk.state.owed_due().is_none(), "told ahead of the typed message");
        let mut a = owing("owed-close");
        a.talk_closing();
        assert!(a.talk.state.owed_due().is_none(), "told before the window goes");
    }

    /// #1586: the note owed after Esc is due at a deadline the window wakes
    /// for (`talk_due`); woken (`talk_tick`), it goes, and no deadline gone
    /// by is left behind — one would draw a frame on every vblank.
    #[test]
    fn the_note_owed_goes_when_the_window_wakes_for_it() {
        let (mut a, voice, _) = app("owed-due");
        a.toggle_talk();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: None, reason: None });
        a.pump();
        let later = now_ms() + 60_000;
        let journal = [
            Entry { seq: 1, at: later, item: Item::user("Что нового?") },
            Entry { seq: 2, at: later, item: Item::Agent { event: Event::Text { id: "m".into(), delta: "Сборка прошла, тесты зелёные. ".into() } } },
        ];
        a.talk.state.observe(Some(12), &journal[..1]);
        let said = a.talk.state.observe(Some(12), &journal);
        a.run_talk(said);
        a.talk.state.spoke(1, &crate::talk::Spoke::Started, Instant::now());
        assert!(a.talk_escape());
        let due = a.talk_due().expect("the window wakes for the note owed");
        a.talk_tick_at(due);
        assert!(a.talk.state.owed_due().is_none(), "the note went at its deadline");
        assert!(a.talk_due().is_none_or(|next| next > due), "no deadline gone by is left: {:?}", a.talk_due());
    }

    #[test]
    fn esc_silences_and_a_lost_socket_ends_talk_with_why() {
        let (mut a, voice, _) = app("esc");
        a.toggle_talk();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: None, reason: None });
        a.pump();
        a.talk.follow.transcript.push(Entry { seq: 1, at: now_ms(), item: Item::Agent { event: Event::Text { id: "m".into(), delta: "Начинаю долгую проверку диска.\n".into() } } });
        a.pump();
        voice.reply(Message::Speech { utterance: 4 });
        a.pump();
        voice.sent();
        assert!(a.talk_escape());
        assert_eq!(voice.sent(), [Request::StopSpeech { utterance: Some(4) }]);
        assert!(!a.talk_escape(), "nothing more: Esc is the chat's");
        voice.say.borrow_mut().push(crate::talk::link::Got::Lost("Связь с NovaOS прервалась".into()));
        a.pump();
        assert!(!a.talk.state.on() && a.talk.state.status.as_deref() == Some("Связь с NovaOS прервалась"));
    }

    #[test]
    fn no_engine_or_key_is_said_and_settings_open_at_the_voice() {
        let (mut a, voice, _) = app("nokey");
        a.toggle_talk();
        voice.sent();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::Off, echo: None, reason: Some("Добавьте ключ Soniox в «Настройки → Диктовка»".into()) });
        a.pump();
        assert!(!a.talk.state.on() && a.talk.state.status.as_deref().unwrap().contains("Soniox"));
        voice.sent();
        a.open_voice_settings();
        assert_eq!(voice.sent(), [Request::OpenSettings { section: Some("speech".into()) }]);
    }

    /// #1136: talk off by itself (no key, no microphone) left the
    /// dispatcher followed — the service went on telling it news and
    /// starting its turns — and the compositor's socket open.
    #[test]
    fn talk_off_by_itself_lets_go_as_the_switch_does() {
        let (mut a, voice, path) = app("off-itself");
        a.toggle_talk();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        a.pump();
        assert_eq!(a.talk.follow.id, Some(12));
        voice.event(V::Listening { state: ListenState::Off, echo: None, reason: Some("Нет микрофона".into()) });
        a.pump();
        assert!(!a.talk.state.on());
        assert_eq!(a.talk.follow.id, None, "nobody followed: the service tells no news for the voice");
        assert_eq!(*voice.closed.borrow(), 1, "the socket goes: nothing of the system wakes the window");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// #1136: what was asked for one conversation, and the phrases waiting
    /// for it, outlived it: the next one never asked for its own voice, and
    /// an old phrase went to it.
    #[test]
    fn a_new_conversation_asks_for_its_own_and_says_nothing_of_the_last() {
        let (mut a, voice, path) = app("asked");
        a.sessions.clear();
        a.toggle_talk();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: None, reason: None });
        voice.event(V::Heard { text: "Поставь задачу".into() });
        a.pump();
        assert_eq!(a.talk.unsent, ["Поставь задачу"], "waits for the dispatcher");
        a.toggle_talk();
        assert!(a.talk.unsent.is_empty(), "talk off: the phrase goes with it");
        let chat = SessionInfo { id: 5, role: Role::Chat, title: "Чат".into(), ..dispatcher_info() };
        a.sessions = vec![chat];
        a.current = Some(5);
        a.toggle_talk();
        assert_eq!(a.talk.target, crate::talk::target::Target::Chat(5));
        assert_eq!(a.talk.asked, Some(crate::talk::target::Target::Chat(5)), "chat 5's voice is asked for");
        a.companion_found(5, 40);
        assert_eq!(a.talk.follow.id, Some(40));
        assert!(a.talk.unsent.is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// #1136: the service failed to make the dispatcher: talk said
    /// «Думаю» for ever and never asked again.
    #[test]
    fn whom_to_talk_with_not_made_ends_the_conversation_with_why() {
        let (mut a, voice, path) = app("not-made");
        a.sessions.clear();
        a.toggle_talk();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: None, reason: None });
        voice.event(V::Heard { text: "Привет".into() });
        a.pump();
        a.sidebar.want_dispatcher = true;
        a.on_res(crate::io::Res::NotMade { companion_of: None, why: "Служба помощника не запущена".into() });
        assert!(!a.talk.state.on(), "off, not «Думаю» for ever");
        assert!(!a.sidebar.want_dispatcher, "«Открыть разговор» may ask again too");
        assert_eq!(a.talk.state.status.as_deref(), Some("Служба помощника не запущена"));
        a.toggle_talk();
        assert_eq!(a.talk.asked, Some(crate::talk::target::Target::Dispatcher), "on again: asked again");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn through_the_dispatcher_phrases_go_to_it_and_its_answers_are_spoken_whatever_is_shown() {
        let (mut a, voice, path) = app("dispatch");
        a.sessions.clear();
        // No dispatcher yet: the service is asked, the phrase waits for it.
        a.toggle_talk();
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: None, reason: None });
        voice.event(V::Heard { text: "Поставь две задачи".into() });
        a.pump();
        assert_eq!(a.talk.unsent, ["Поставь две задачи"]);
        assert_eq!(a.talk.asked, Some(crate::talk::target::Target::Dispatcher));
        a.dispatcher_found(12);
        assert_eq!((a.current, a.talk.follow.id), (Some(12), Some(12)), "shown and followed");
        assert!(a.talk.unsent.is_empty(), "sent");
        a.sessions = vec![dispatcher_info()];
        a.talk.follow.transcript.push(Entry { seq: 1, at: now_ms(), item: Item::user("Поставь две задачи") });
        a.talk.follow.transcript.push(Entry { seq: 2, at: now_ms(), item: Item::Agent { event: Event::Text { id: "d".into(), delta: "Запустила обе задачи, расскажу, как пойдут.\n".into() } } });
        voice.sent();
        a.pump();
        assert_eq!(voice.sent(), [conversation("Запустила обе задачи, расскажу, как пойдут.", None, true)]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_task_opened_while_talking_is_read_silently_and_nothing_is_said_again() {
        let (mut a, voice, _) = app("switch");
        a.toggle_talk();
        assert_eq!((a.current, a.talk.follow.id), (Some(12), Some(12)), "the dispatcher, shown and followed");
        voice.reply(Message::Ok);
        voice.reply(Message::Ok);
        voice.event(V::Listening { state: ListenState::On, echo: None, reason: None });
        a.pump();
        a.talk.follow.transcript.push(Entry { seq: 1, at: now_ms(), item: Item::Agent { event: Event::Text { id: "d".into(), delta: "Проверяю ворктри и ветки.\n".into() } } });
        voice.sent();
        a.pump();
        assert_eq!(voice.sent(), [conversation("Проверяю ворктри и ветки.", None, true)]);
        voice.reply(Message::Speech { utterance: 5 });
        voice.event(V::SpeechStarted { utterance: 5 });
        a.pump();
        // The task's chat opened, its answer on screen: not spoken, the dispatcher's speech not cut off.
        a.select(13);
        a.transcript.push(Entry { seq: 1, at: now_ms(), item: Item::Agent { event: Event::Text { id: "t".into(), delta: "Лишних ворктри три.\n".into() } } });
        a.pump();
        assert!(voice.sent().is_empty(), "nothing stopped, nothing read again, the task not read");
        assert!(a.talk.state.speaking());
        // The dispatcher's next answer is spoken with the task still shown.
        a.talk.follow.transcript.push(Entry { seq: 2, at: now_ms(), item: Item::Agent { event: Event::Text { id: "e".into(), delta: "Задача нашла три лишних ворктри.\n".into() } } });
        a.pump();
        assert_eq!(voice.sent(), [conversation("", Some(5), false), conversation("Задача нашла три лишних ворктри.", None, true)], "the last answer closed, the new one spoken");
        // Back to the dispatcher, and to another task: still nothing again.
        a.select(12);
        a.pump();
        a.select(14);
        a.pump();
        assert!(voice.sent().is_empty());
        // A phrase said while a task is shown goes to the dispatcher, not into the task.
        voice.event(V::Heard { text: "Удали их".into() });
        a.pump();
        assert!(a.talk.unsent.is_empty() && a.composer.draft.text().is_empty());
        assert_eq!(a.current, Some(14), "the chat shown stays");
    }
}
