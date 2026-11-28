// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Разговор» keeps across a restart of its window: that it was on,
//! with whom and whether the microphone was paused. The window restarted
//! (killed and opened again after an install, crashed, NovaOS restarted
//! under it) talks on where it was, once the service listed its sessions:
//! with the same chat's voice companion or the same dispatcher — the one
//! the list has, never a second one asked for — and with the microphone
//! paused if it was, dozing from the first moment. Talk off, or the window
//! closed by the user (its close button), keeps nothing: the next window
//! starts silent.
//!
//! Kept in a file beside the control socket of the compositor the window
//! runs on ([`FileStore::of_desktop`]): in the runtime folder, so a reboot
//! or the end of the user's login forgets it, and a «Стенд» or a test
//! desk, whose compositor has a socket of its own, never resumes the
//! user's conversation. Written whole, off the window's thread, the last
//! state asked winning ([`FileStore`]); a window closing waits for it
//! ([`crate::BrainApp::talk_busy`]).

use super::target::Target;
use crate::BrainApp;
use nova_agent::wire::Role;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

/// Talk on: with whom, and the microphone paused or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept {
    pub target: Target,
    /// Paused by the user («выключи микрофон») or by the agent for them.
    pub paused: bool,
    /// An answer is being said: its session and the journal entry it begins at ([`super::cut_off`], #1709).
    pub speaking: Option<(u64, u64)>,
}

impl Kept {
    pub fn text(&self) -> String {
        let (with, id) = match self.target {
            Target::Dispatcher => ("dispatcher", None),
            Target::Project(id) => ("project", Some(id)),
            Target::Chat(id) => ("chat", Some(id)),
        };
        let mut v = json!({ "with": with, "paused": self.paused });
        if let Some(id) = id {
            v["id"] = json!(id);
        }
        if let Some((session, seq)) = self.speaking {
            v["speaking"] = json!({ "session": session, "seq": seq });
        }
        format!("{v}\n")
    }

    /// As the file says; `None` for anything this build cannot read whole.
    pub fn parse(text: &str) -> Option<Kept> {
        let v: Value = serde_json::from_str(text).ok()?;
        let id = || v.get("id").and_then(Value::as_u64);
        let target = match v.get("with")?.as_str()? {
            "dispatcher" => Target::Dispatcher,
            "project" => Target::Project(id()?),
            "chat" => Target::Chat(id()?),
            _ => return None,
        };
        let speaking = v.get("speaking").and_then(|s| Some((s.get("session")?.as_u64()?, s.get("seq")?.as_u64()?)));
        Some(Kept { target, paused: v.get("paused").and_then(Value::as_bool).unwrap_or(false), speaking })
    }
}

/// Where the conversation is kept.
pub trait TalkStore: Send {
    /// What was kept when the window started.
    fn load(&self) -> Option<Kept>;
    /// Keep `kept` (`None`: talk is off) without waiting.
    fn save(&self, kept: Option<Kept>);
    /// Something saved is not written yet.
    fn busy(&self) -> bool {
        false
    }
}

/// In memory: tests, a window beside the first, a window that keeps nothing.
#[derive(Default)]
pub struct MemoryStore(pub Arc<Mutex<Option<Kept>>>);

impl TalkStore for MemoryStore {
    fn load(&self) -> Option<Kept> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, kept: Option<Kept>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = kept;
    }
}

/// What the writer is to do: the latest state asked, and whether its
/// thread runs.
#[derive(Default)]
struct Slot {
    want: Option<Option<Kept>>,
    writing: bool,
}

/// A file: `<runtime>/nova/comp.talk.json` for the desktop. Its writer
/// wakes the window when done: a window closing goes once it is.
pub struct FileStore {
    path: PathBuf,
    slot: Arc<Mutex<Slot>>,
    wake: crate::Waker,
}

impl FileStore {
    pub fn at(path: PathBuf, wake: crate::Waker) -> Self {
        Self { path, slot: Arc::default(), wake }
    }

    /// Beside the control socket of the compositor this window runs on.
    pub fn of_desktop(wake: crate::Waker) -> Self {
        Self::at(beside(nova_ipc::socket_path()), wake)
    }

    fn write(path: &std::path::Path, kept: Option<Kept>) {
        let done = match kept {
            Some(k) => nova_paths::file::write_atomic(path, k.text().as_bytes()),
            None => match std::fs::remove_file(path) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            },
        };
        if let Err(err) = done {
            tracing::warn!(%err, path = %path.display(), "talk: cannot keep whether it is on: a restarted window starts silent");
        }
    }
}

/// `comp.sock` → `comp.talk.json`, in the same folder.
fn beside(socket: PathBuf) -> PathBuf {
    let stem = socket.file_stem().map_or_else(|| "comp".into(), |s| s.to_string_lossy().into_owned());
    socket.with_file_name(format!("{stem}.talk.json"))
}

impl TalkStore for FileStore {
    fn load(&self) -> Option<Kept> {
        let text = std::fs::read_to_string(&self.path).ok()?;
        let kept = Kept::parse(&text);
        if kept.is_none() {
            tracing::warn!(path = %self.path.display(), "talk: what was kept cannot be read: the window starts silent");
        }
        kept
    }

    /// One thread writes while there is something to: started by the
    /// first save after a quiet spell, gone once the last one is written.
    fn save(&self, kept: Option<Kept>) {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.want = Some(kept);
        if slot.writing {
            return;
        }
        let (path, shared) = (self.path.clone(), self.slot.clone());
        let spawned = nova_jobs::spawn("nova-brain-talk-keep", self.wake.clone(), move || loop {
            let next = {
                let mut slot = shared.lock().unwrap_or_else(PoisonError::into_inner);
                match slot.want.take() {
                    Some(next) => next,
                    None => {
                        slot.writing = false;
                        return;
                    }
                }
            };
            FileStore::write(&path, next);
        });
        match spawned {
            Ok(_) => slot.writing = true,
            Err(err) => {
                slot.want = None;
                tracing::warn!(%err, "talk: no thread to keep whether it is on");
            }
        }
    }

    fn busy(&self) -> bool {
        let slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.writing || slot.want.is_some()
    }
}

impl super::Talk {
    /// Talk on again as it was kept: listening, or with the microphone
    /// paused and dozing from the first moment; `now_ms`: the clock — what
    /// the journal has from before is history, never spoken — but for the
    /// cards that still wait (`talk/waited.rs`, #1550).
    pub fn resumed(&mut self, now_ms: i64, paused: bool) -> Vec<super::Do> {
        if self.on {
            return Vec::new();
        }
        *self = super::Talk { on: true, since_ms: now_ms, next_ticket: self.next_ticket, held: paused, ..Default::default() };
        vec![if paused { super::Do::ListenDozing } else { super::Do::Listen }]
    }
}

impl BrainApp {
    /// Keep the conversation in `store` from now on, and resume what it
    /// kept once the service lists its sessions.
    pub fn keep_talk(&mut self, store: Box<dyn TalkStore>) {
        let kept = store.load();
        if let Some(k) = kept {
            tracing::info!(?k, "talk: was on when the window went: it resumes once the sessions are listed");
        }
        self.talk.kept = kept;
        self.talk.resume = kept;
        self.talk.keep = store;
    }

    /// The window writes what it keeps before its process ends.
    pub fn talk_busy(&self) -> bool {
        self.talk.keep.busy()
    }

    /// The user closed the window: the conversation ends by their choice,
    /// and the next window starts silent.
    pub fn talk_closing(&mut self) {
        // What they did not hear of a speech just silenced is told before the process ends.
        self.talk_owed_now();
        self.talk.resume = None;
        if self.talk.kept.take().is_some() {
            self.talk.keep.save(None);
        }
    }

    /// Keep where the conversation is now, if that changed. The socket of
    /// the compositor lost ([`super::link::Input::Lost`]) turns talk off
    /// without the user: NovaOS restarting under the window — what was
    /// kept stays for the window that comes back.
    pub(super) fn keep_talk_now(&mut self) {
        if self.talk.resume.is_some() {
            return;
        }
        let on = self.talk.state.on();
        let speaking = self.talk.follow.id.zip(self.talk.state.speaking_answer());
        let now = on.then_some(Kept { target: self.talk.target, paused: self.talk.state.held(), speaking });
        if on {
            self.talk.link_lost = false;
        } else if self.talk.link_lost {
            return;
        }
        if now != self.talk.kept {
            self.talk.kept = now;
            self.talk.keep.save(now);
        }
    }

    /// The service listed its sessions: talk kept from the window before
    /// resumes, with the session the list has. Whom it talked with gone
    /// (a chat archived, a project's dispatcher closed), it does not: the
    /// window says so instead of talking with someone else.
    pub(crate) fn resume_talk(&mut self) {
        let Some(kept) = self.talk.resume.take() else { return };
        if self.talk.state.on() {
            // Turned on meanwhile: the user's own choice is kept.
            return self.keep_talk_now();
        }
        if !self.talk_target_listed(kept.target) {
            tracing::info!(?kept, "talk: not resumed: whom it talked with is not listed any more");
            self.status = Some(crate::words::talk::not_resumed().into());
            self.talk.kept = None;
            self.talk.keep.save(None);
            return;
        }
        tracing::info!(?kept, "talk: resumed after the window restarted");
        self.talk.target = kept.target;
        let mut effects = self.talk.state.resumed(super::app::now_ms(), kept.paused);
        if let Some((session, seq)) = kept.speaking {
            self.talk.state.cut_off(session, seq);
        }
        // The window opened on nothing in particular: it shows the conversation.
        let show = self.current.is_none() && !self.tasks_page_open() && !self.profiles.open && !self.projects.open;
        if let (true, Target::Chat(chat)) = (show, kept.target) {
            self.select(chat);
        }
        self.reach_talk(show);
        let talk = &mut self.talk;
        effects.extend(talk.state.observe(talk.follow.id, &talk.follow.transcript));
        self.run_talk(effects);
    }

    /// `target` is in the service's list (the desktop's dispatcher always
    /// is: it is made on first use).
    fn talk_target_listed(&self, target: Target) -> bool {
        let listed = |id, role| self.sessions.iter().any(|s| s.id == id && s.role == role);
        match target {
            Target::Dispatcher => true,
            Target::Project(id) => listed(id, Role::Dispatcher),
            Target::Chat(id) => listed(id, Role::Chat),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_reads_back_and_anything_else_is_nothing() {
        for kept in [
            Kept { target: Target::Dispatcher, paused: false, speaking: None },
            Kept { target: Target::Project(7), paused: true, speaking: None },
            Kept { target: Target::Chat(12), paused: false, speaking: None },
            Kept { target: Target::Project(7), paused: false, speaking: Some((7, 42)) },
        ] {
            assert_eq!(Kept::parse(&kept.text()), Some(kept));
        }
        assert_eq!(Kept::parse(""), None);
        assert_eq!(Kept::parse(r#"{"with":"chat"}"#), None, "a chat without its id");
        assert_eq!(Kept::parse(r#"{"with":"someone"}"#), None, "a later build's target");
        assert_eq!(Kept::parse(r#"{"with":"dispatcher","later":1}"#), Some(Kept { target: Target::Dispatcher, paused: false, speaking: None }));
    }

    #[test]
    fn the_file_is_beside_the_compositors_socket() {
        assert_eq!(beside("/run/user/1000/nova/comp.sock".into()), PathBuf::from("/run/user/1000/nova/comp.talk.json"));
        assert_eq!(beside("/run/user/1000/nova/comp-stand.sock".into()), PathBuf::from("/run/user/1000/nova/comp-stand.talk.json"), "a stand's own");
    }

    /// A waker that counts how often the window was woken.
    fn counting() -> (crate::Waker, Arc<std::sync::atomic::AtomicUsize>) {
        let woke = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = woke.clone();
        let wake: crate::Waker = Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        (wake, woke)
    }

    #[test]
    fn the_last_state_saved_is_the_one_written_and_the_window_is_woken() {
        let dir = std::env::temp_dir().join(format!("nova-brain-talk-keep-{}", std::process::id()));
        let path = dir.join("nova/comp.talk.json");
        let (wake, woke) = counting();
        let store = FileStore::at(path.clone(), wake.clone());
        assert_eq!(store.load(), None);
        let on = Kept { target: Target::Chat(5), paused: false, speaking: None };
        for paused in [false, true, false] {
            store.save(Some(Kept { paused, ..on }));
        }
        store.save(None);
        store.save(Some(Kept { paused: true, ..on }));
        nova_jobs::rest(&wake);
        assert!(!store.busy() && woke.load(std::sync::atomic::Ordering::SeqCst) > 0, "written, and a closing window learns it");
        assert_eq!(FileStore::at(path.clone(), wake.clone()).load(), Some(Kept { paused: true, ..on }));
        store.save(None);
        nova_jobs::rest(&wake);
        assert!(!path.exists(), "talk off keeps no file");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The window's model as it starts, with `shared` as the kept state:
    /// the service has not listed its sessions yet.
    fn window(shared: &Arc<Mutex<Option<Kept>>>) -> (BrainApp, crate::talk::app::fake::FakeVoice) {
        use crate::{Autonomy, NewChat, Provider};
        use nova_agent::profiles::{MemoryKeyring, Profiles};
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let store = Profiles::new("/nonexistent/nova-brain-talk-keep-profiles.json".into(), Arc::new(MemoryKeyring::default()));
        let mut a = BrainApp::with_profiles(PathBuf::from("/nonexistent/nova-brain-talk-keep.sock"), chat, counting().0, store);
        // Only what a test gives as the service's answer reaches the window.
        a.res = std::sync::mpsc::channel().1;
        let voice = crate::talk::app::fake::FakeVoice::default();
        let prefs = std::env::temp_dir().join(format!("nova-brain-talk-keep-{}/talk.json", std::process::id()));
        a.set_voice(Box::new(voice.clone()), crate::talk::prefs::Prefs { hint_seen: true }, prefs);
        a.keep_talk(Box::new(MemoryStore(shared.clone())));
        // The voice talks with the dispatcher itself, as with a service that makes no secretary (`talk/secretary.rs`).
        a.talk.found.no_secretaries = true;
        (a, voice)
    }

    fn info(id: u64, role: Role, parent: Option<u64>) -> crate::SessionInfo {
        let mut s: crate::SessionInfo = serde_json::from_str(r#"{"id":0,"provider":"claude","cwd":"/","state":"idle"}"#).unwrap();
        (s.id, s.role, s.parent, s.title) = (id, role, parent, format!("чат {id}"));
        s
    }

    /// The desktop's dispatcher 12, chat 5 with its voice companion 40.
    fn listed() -> Vec<crate::SessionInfo> {
        vec![info(12, Role::Dispatcher, None), info(5, Role::Chat, None), info(40, Role::Companion, Some(5))]
    }

    fn list(a: &mut BrainApp, sessions: Vec<crate::SessionInfo>) {
        a.on_res(crate::io::Res::Sessions(sessions, Vec::new()));
    }

    fn kept(shared: &Arc<Mutex<Option<Kept>>>) -> Option<Kept> {
        *shared.lock().unwrap()
    }

    fn listen(mode: nova_ipc::ListenMode) -> nova_ipc::Request {
        nova_ipc::Request::Listen { on: true, mode }
    }

    /// The user's case: talking about chat 5, the window was killed and
    /// opened again (an install): talk goes on about chat 5, with the
    /// companion it had — none asked for anew.
    #[test]
    fn a_restarted_window_talks_on_in_the_same_chat_with_the_same_companion() {
        let shared = Arc::default();
        let (mut before, _) = window(&shared);
        list(&mut before, listed());
        before.select(5);
        before.toggle_talk();
        assert_eq!(kept(&shared), Some(Kept { target: Target::Chat(5), paused: false, speaking: None }));
        drop(before);

        let (mut a, voice) = window(&shared);
        assert!(!a.talk.state.on() && voice.sent().is_empty(), "nothing before the sessions are listed");
        list(&mut a, listed());
        assert!(a.talk.state.on());
        assert_eq!((a.talk.target, a.talk.follow.id, a.current), (Target::Chat(5), Some(40), Some(5)), "the same chat, shown");
        assert_eq!(a.talk.asked, None, "no second companion asked for");
        assert_eq!(voice.sent(), [listen(nova_ipc::ListenMode::Conversation)]);
        list(&mut a, listed());
        assert!(voice.sent().is_empty(), "resumed once");
        assert_eq!(kept(&shared), Some(Kept { target: Target::Chat(5), paused: false, speaking: None }));
    }

    /// Paused by the user, the microphone stays paused: dozing from the
    /// start, nothing heard is sent until «я вернулся» or a click.
    #[test]
    fn a_paused_microphone_comes_back_paused() {
        let shared = Arc::new(Mutex::new(Some(Kept { target: Target::Dispatcher, paused: true, speaking: None })));
        let (mut a, voice) = window(&shared);
        list(&mut a, listed());
        assert!(a.talk.state.on() && a.talk.state.held());
        assert_eq!(voice.sent(), [listen(nova_ipc::ListenMode::Wake)], "it never listens in full");
        assert_eq!((a.talk.target, a.talk.follow.id, a.current), (Target::Dispatcher, Some(12), Some(12)));
        voice.event(nova_ipc::Event::Listening { state: nova_ipc::ListenState::On, reason: None, echo: None });
        a.pump_talk();
        assert_eq!(a.talk_phase(), crate::talk::Phase::Held);
        a.talk_mic_on();
        assert_eq!(kept(&shared), Some(Kept { target: Target::Dispatcher, paused: false, speaking: None }), "back: kept so");
    }

    #[test]
    fn talk_off_or_the_window_closed_by_the_user_resumes_nothing() {
        let shared = Arc::default();
        let (mut a, _) = window(&shared);
        list(&mut a, listed());
        a.toggle_talk();
        assert!(kept(&shared).is_some());
        a.toggle_talk();
        assert_eq!(kept(&shared), None, "turned off");
        a.toggle_talk();
        a.talk_closing();
        assert_eq!(kept(&shared), None, "closed with its button");
        let (mut next, voice) = window(&shared);
        list(&mut next, listed());
        assert!(!next.talk.state.on() && voice.sent().is_empty());
    }

    /// NovaOS restarting under the window: the compositor's socket goes
    /// first and talk goes off, but not by the user.
    #[test]
    fn the_compositor_lost_keeps_what_was_kept() {
        let shared = Arc::default();
        let (mut a, voice) = window(&shared);
        list(&mut a, listed());
        a.toggle_talk();
        voice.say.borrow_mut().push(crate::talk::link::Got::Lost("сокет закрыт".into()));
        a.pump_talk();
        assert!(!a.talk.state.on());
        assert_eq!(kept(&shared), Some(Kept { target: Target::Dispatcher, paused: false, speaking: None }));
        a.toggle_talk();
        a.toggle_talk();
        assert_eq!(kept(&shared), None, "turned off by the user afterwards");
    }

    #[test]
    fn a_chat_gone_meanwhile_is_not_talked_about_nor_anyone_instead() {
        let shared = Arc::new(Mutex::new(Some(Kept { target: Target::Chat(9), paused: false, speaking: None })));
        let (mut a, voice) = window(&shared);
        list(&mut a, listed());
        assert!(!a.talk.state.on() && voice.sent().is_empty());
        assert_eq!(a.status.as_deref(), Some(crate::words::talk::not_resumed()));
        assert_eq!(kept(&shared), None);
    }

    #[test]
    fn talk_turned_on_before_the_list_is_the_users_own() {
        let shared = Arc::new(Mutex::new(Some(Kept { target: Target::Chat(5), paused: true, speaking: None })));
        let (mut a, voice) = window(&shared);
        a.toggle_talk();
        voice.sent();
        list(&mut a, listed());
        assert_eq!((a.talk.target, a.talk.state.held()), (Target::Dispatcher, false));
        assert!(voice.sent().is_empty(), "nothing listened to twice");
        assert_eq!(kept(&shared), Some(Kept { target: Target::Dispatcher, paused: false, speaking: None }));
    }
}
