// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Голос NovaOS» as the control socket sees it, free of Wayland and of
//! the service itself (`Speech` over a [`Voxd`]): speeches asked for by
//! clients, who may add to which, the lists of voices and the client that
//! listens to the user. Requests and the service's events go in; what to
//! tell whom comes out ([`Out`]).

use nova_ipc::{Event as IpcEvent, ListenMode, ListenState, SpeechEnd, SpeechPriority, SpeechStatus};
use nova_voice::{EchoStatus, Event, Priority, Voice, VoiceInfo};
use std::collections::BTreeMap;

/// The longest text one request may carry.
pub const MAX_TEXT: usize = 16 << 10;
/// Speeches not over yet, at most: a client that floods is refused.
pub const MAX_SPEECHES: usize = 256;
/// Speeches stopped whose last word — how much of them was heard — is
/// still to come from the service, at most: it comes within moments, so the
/// last few are plenty (a count, not a clock).
const STOPPED_KEPT: usize = 16;
/// Lists of voices remembered (a provider and a model each), the oldest dropped.
const MAX_LISTS: usize = 6;
pub const AGENTS_MAY_NOT: &str = "Агентам не разрешено говорить вслух: «Настройки → Голос → Агентам можно говорить»";

/// What the desk asks of `nova-voxd` (a [`nova_voice::Link`]).
pub trait Voxd {
    fn say(&mut self, text: String, voice: Voice, priority: Priority, more: bool) -> u64;
    fn append(&mut self, id: u64, text: String, more: bool);
    fn hush(&mut self, id: u64);
    fn hold(&mut self, id: u64, paused: bool);
    fn voices(&mut self, voice: Voice) -> u64;
}

impl Voxd for nova_voice::Link {
    fn say(&mut self, text: String, voice: Voice, priority: Priority, more: bool) -> u64 {
        nova_voice::Link::say(self, text, voice, priority, more)
    }
    fn append(&mut self, id: u64, text: String, more: bool) {
        nova_voice::Link::append(self, id, text, more);
    }
    fn hush(&mut self, id: u64) {
        nova_voice::Link::hush(self, id);
    }
    fn hold(&mut self, id: u64, paused: bool) {
        nova_voice::Link::hold(self, id, paused);
    }
    fn voices(&mut self, voice: Voice) -> u64 {
        nova_voice::Link::voices(self, voice)
    }
}

/// A `speak` request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ask {
    pub text: String,
    pub voice: Option<String>,
    pub priority: SpeechPriority,
    pub utterance: Option<u64>,
    pub more: bool,
    pub agent: bool,
}

/// What to tell whom.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// To every subscribed client.
    All(IpcEvent),
    /// To the listening client (and subscribers, for its state).
    Listener(u64, IpcEvent),
    /// A list of voices arrived (or could not): for the clients that wait
    /// (`None`: Settings).
    Voices { clients: Vec<Option<u64>>, voices: Result<Vec<VoiceInfo>, String> },
}

/// What the session of the microphone must do for the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mic {
    Start,
    Stop,
    Nothing,
}

struct Utterance {
    client: u64,
    open: bool,
    /// Paused by its client ([`Speech::hold`]): it holds the queue until it goes on.
    paused: bool,
}

/// The conversation's microphone and whom it serves.
struct Listening {
    client: u64,
    /// What it listens for: the whole conversation, or only the phrase
    /// that brings a paused microphone back.
    mode: ListenMode,
    state: ListenState,
    echo: Option<EchoStatus>,
    /// Why the session ended, said with its end.
    error: Option<String>,
    /// How much of the session's final text came before the phrase being
    /// heard now: what is new of it goes in [`IpcEvent::Hearing`].
    mark: usize,
    /// The session's final text so far, its length.
    heard: usize,
    /// A phrase's words were told in [`IpcEvent::Hearing`] and neither its
    /// end nor their taking back yet: an interim that goes back to nothing
    /// is told as empty, or the client waits for an end that never comes.
    telling: bool,
}

#[derive(Default)]
pub struct Speech {
    utterances: BTreeMap<u64, Utterance>,
    /// Stopped, and how much of each was heard not told yet ([`STOPPED_KEPT`]).
    stopped: std::collections::VecDeque<u64>,
    speaking: Option<u64>,
    /// Lists asked for: the service's id, the list's key, who waits.
    asks: Vec<(u64, String, Vec<Option<u64>>)>,
    /// Lists that came, by their key, oldest first.
    lists: Vec<(String, Vec<VoiceInfo>)>,
    /// Why the last list of a provider did not come.
    pub failure: Option<(String, String)>,
    listening: Option<Listening>,
}

/// What a list of voices depends on.
pub fn list_key(voice: &Voice) -> String {
    format!("{}|{}", voice.provider.id(), voice.model)
}

fn priority(p: SpeechPriority) -> Priority {
    match p {
        SpeechPriority::Conversation => Priority::Conversation,
        SpeechPriority::Normal => Priority::Normal,
        SpeechPriority::Notification => Priority::Notification,
    }
}

impl Speech {
    /// A `speak` of `client` with the system's `voice`: the speech's id, or why not.
    pub fn speak(&mut self, voxd: &mut dyn Voxd, client: u64, ask: Ask, voice: Voice, agents: bool) -> Result<u64, String> {
        if ask.agent && !agents {
            return Err(AGENTS_MAY_NOT.into());
        }
        if ask.text.len() > MAX_TEXT {
            return Err(format!("the text is longer than {MAX_TEXT} bytes: split it with more/utterance"));
        }
        if let Some(id) = ask.utterance {
            let Some(u) = self.utterances.get_mut(&id).filter(|u| u.open) else { return Err(format!("speech {id} takes no more text")) };
            u.open = ask.more;
            voxd.append(id, ask.text, ask.more);
            return Ok(id);
        }
        if ask.text.trim().is_empty() && !ask.more {
            return Err("nothing to say".into());
        }
        if self.utterances.len() >= MAX_SPEECHES {
            return Err("too many speeches at once".into());
        }
        let voice = Voice { voice: ask.voice.unwrap_or(voice.voice), ..voice };
        let id = voxd.say(ask.text, voice, priority(ask.priority), ask.more);
        self.utterances.insert(id, Utterance { client, open: ask.more, paused: false });
        Ok(id)
    }

    /// Silences speech `id`, or every speech: each one ends `stopped`.
    pub fn stop(&mut self, voxd: &mut dyn Voxd, id: Option<u64>) -> Result<Vec<Out>, String> {
        let ids: Vec<u64> = match id {
            Some(id) if !self.utterances.contains_key(&id) => return Err(format!("no speech {id}")),
            Some(id) => vec![id],
            None => self.utterances.keys().copied().collect(),
        };
        let mut out = Vec::new();
        for id in ids {
            voxd.hush(id);
            self.utterances.remove(&id);
            if self.stopped.len() == STOPPED_KEPT {
                self.stopped.pop_front();
            }
            self.stopped.push_back(id);
            if self.speaking == Some(id) {
                self.speaking = None;
            }
            out.push(Out::All(IpcEvent::SpeechEnded { utterance: id, reason: SpeechEnd::Stopped }));
        }
        Ok(out)
    }

    /// Pauses speech `id` (`paused`) or lets it go on from where it was
    /// heard; it is still a speech, its end comes as ever.
    pub fn hold(&mut self, voxd: &mut dyn Voxd, id: u64, paused: bool) -> Result<(), String> {
        // «no speech N»: over already; the conversation (nova-brain's talk::link, GONE) reads it so.
        let Some(u) = self.utterances.get_mut(&id) else { return Err(format!("no speech {id}")) };
        u.paused = paused;
        voxd.hold(id, paused);
        Ok(())
    }

    /// The voices of `voice`'s provider for `client` (`None`: Settings): at
    /// once when they are known, else when they come.
    pub fn voices(&mut self, voxd: &mut dyn Voxd, client: Option<u64>, voice: Voice) -> Option<Vec<VoiceInfo>> {
        let key = list_key(&voice);
        if let Some((_, list)) = self.lists.iter().find(|(k, _)| *k == key) {
            return Some(list.clone());
        }
        match self.asks.iter_mut().find(|(_, k, _)| *k == key) {
            Some((_, _, waiting)) => {
                if !waiting.contains(&client) {
                    waiting.push(client);
                }
            }
            None => {
                let id = voxd.voices(voice);
                self.asks.push((id, key, vec![client]));
            }
        }
        None
    }

    /// The voices of `voice`'s provider if they are known.
    pub fn known_voices(&self, voice: &Voice) -> Option<&[VoiceInfo]> {
        let key = list_key(voice);
        self.lists.iter().find(|(k, _)| *k == key).map(|(_, l)| l.as_slice())
    }

    /// A list of `voice`'s provider is on its way.
    pub fn asking(&self, voice: &Voice) -> bool {
        let key = list_key(voice);
        self.asks.iter().any(|(_, k, _)| *k == key)
    }

    /// Forget the list of `voice`'s provider: the next ask fetches it anew.
    pub fn forget_voices(&mut self, voice: &Voice) {
        let key = list_key(voice);
        self.lists.retain(|(k, _)| *k != key);
        self.failure.take_if(|(k, _)| *k == key);
    }

    /// An event of speech or list `id` from the service.
    pub fn heard(&mut self, id: u64, event: Event) -> Vec<Out> {
        if let Some(at) = self.asks.iter().position(|(ask, ..)| *ask == id) {
            let (_, key, clients) = self.asks.remove(at);
            let voices = match event {
                Event::Voices(list) => {
                    self.lists.retain(|(k, _)| *k != key);
                    if self.lists.len() >= MAX_LISTS {
                        self.lists.remove(0);
                    }
                    self.lists.push((key.clone(), list.clone()));
                    self.failure.take_if(|(k, _)| *k == key);
                    Ok(list)
                }
                Event::Failed(why) => {
                    self.failure = Some((key, why.clone()));
                    Err(why)
                }
                _ => return Vec::new(),
            };
            return vec![Out::Voices { clients, voices }];
        }
        // How much of it was heard: of a speech paused, or the last word of one stopped.
        if let Event::Heard { chars, exact } = event {
            let stopped = self.stopped.iter().position(|s| *s == id);
            if stopped.is_none() && !self.utterances.contains_key(&id) {
                return Vec::new();
            }
            if let Some(at) = stopped {
                self.stopped.remove(at);
            }
            return vec![Out::All(IpcEvent::SpeechHeard { utterance: id, chars, exact })];
        }
        if !self.utterances.contains_key(&id) {
            return Vec::new();
        }
        let event = match event {
            Event::Speaking => {
                self.speaking = Some(id);
                return vec![Out::All(IpcEvent::SpeechStarted { utterance: id })];
            }
            Event::Spoken => IpcEvent::SpeechEnded { utterance: id, reason: SpeechEnd::Done },
            Event::Cut => IpcEvent::SpeechEnded { utterance: id, reason: SpeechEnd::Cut },
            Event::Failed(reason) => IpcEvent::SpeechFailed { utterance: id, reason },
            _ => return Vec::new(),
        };
        self.utterances.remove(&id);
        if self.speaking == Some(id) {
            self.speaking = None;
        }
        vec![Out::All(event)]
    }

    /// `client` turns the conversation's microphone on or off; `mode`:
    /// what it listens for. Asked again in the other mode, the microphone
    /// goes on in it: its session starts anew with what that mode needs
    /// (unseen by the client, which stays `on`).
    pub fn listen(&mut self, client: u64, on: bool, mode: ListenMode, dictating: bool) -> Result<(Mic, Vec<Out>), String> {
        match (self.listening.as_mut(), on) {
            (Some(l), true) if l.client != client => Err("another client listens to the user".into()),
            (Some(l), true) if l.mode == mode => Ok((Mic::Nothing, Vec::new())),
            (Some(l), true) => {
                l.mode = mode;
                if l.state == ListenState::Paused {
                    // Dictation has the microphone: it comes back in this mode.
                    return Ok((Mic::Nothing, Vec::new()));
                }
                // A new session: its final text starts again.
                (l.mark, l.heard) = (0, 0);
                Ok((Mic::Start, Vec::new()))
            }
            (None, true) => {
                let state = if dictating { ListenState::Paused } else { ListenState::Starting };
                let fresh = Listening { client, mode, state, echo: None, error: None, mark: 0, heard: 0, telling: false };
                self.listening = Some(fresh);
                Ok((if dictating { Mic::Nothing } else { Mic::Start }, vec![self.state_event(None)]))
            }
            (Some(l), false) if l.client != client => Err("another client listens to the user".into()),
            (Some(l), false) => {
                let mic = if l.state == ListenState::Paused { Mic::Nothing } else { Mic::Stop };
                let out = self.end(None);
                Ok((mic, out))
            }
            (None, false) => Ok((Mic::Nothing, Vec::new())),
        }
    }

    /// What the microphone listens for now (a conversation when nobody listens).
    pub fn mode(&self) -> ListenMode {
        self.listening.as_ref().map_or_else(ListenMode::default, |l| l.mode)
    }

    /// The client listening, if any.
    #[cfg(test)]
    pub fn listener(&self) -> Option<u64> {
        self.listening.as_ref().map(|l| l.client)
    }

    /// A voice conversation is on: a client listens to the user (even
    /// while dictation has the microphone), or something is said or about
    /// to be. A restart now would cut it off.
    pub fn in_conversation(&self) -> bool {
        self.listening.is_some() || self.speaking.is_some() || !self.utterances.is_empty()
    }

    /// The microphone runs (or starts) for the conversation.
    pub fn listening(&self) -> bool {
        self.listening.as_ref().is_some_and(|l| matches!(l.state, ListenState::Starting | ListenState::On))
    }

    /// Dictation takes the microphone: the conversation waits.
    pub fn pause(&mut self) -> Vec<Out> {
        match self.listening.as_mut() {
            Some(l) if l.state != ListenState::Paused => {
                l.state = ListenState::Paused;
                vec![self.state_event(None)]
            }
            _ => Vec::new(),
        }
    }

    /// Dictation is over: the conversation's microphone starts again.
    pub fn resume(&mut self) -> Option<Out> {
        let l = self.listening.as_mut().filter(|l| l.state == ListenState::Paused)?;
        l.state = ListenState::Starting;
        l.error = None;
        // A new session: its final text starts again.
        (l.mark, l.heard, l.telling) = (0, 0, false);
        Some(self.state_event(None))
    }

    /// An event of the conversation's session.
    pub fn mic_event(&mut self, event: Event) -> Vec<Out> {
        let Some(l) = self.listening.as_mut() else { return Vec::new() };
        let client = l.client;
        match event {
            Event::Recording if l.state == ListenState::Starting => {
                l.state = ListenState::On;
                vec![self.state_event(None)]
            }
            Event::Echo(status) if l.echo != Some(status) => {
                l.echo = Some(status);
                vec![self.state_event(None)]
            }
            Event::Utterance(text) => {
                l.mark = l.heard;
                l.telling = false;
                vec![Out::Listener(client, IpcEvent::Heard { text })]
            }
            Event::Hypothesis { final_text, tail } => {
                // Shorter than the phrases taken: the service began its text
                // anew after the last one (it does after each), an older one
                // never (its text holds the whole session).
                if final_text.len() < l.mark {
                    l.mark = 0;
                }
                l.heard = final_text.len();
                let new = final_text.get(l.mark..).unwrap_or("");
                let text = format!("{new}{tail}").trim().to_string();
                // The recogniser took back the words it showed (a cough it
                // first heard as one): the client hears that nobody talks.
                if text.is_empty() && !std::mem::take(&mut l.telling) {
                    return Vec::new();
                }
                l.telling = !text.is_empty();
                vec![Out::Listener(client, IpcEvent::Hearing { text, tail: tail.trim().to_string() })]
            }
            // The service tells a conversation's level only when it moved, ten
            // a second at most (`nova-voxd`, `level::LevelGate`): each is passed on.
            Event::Level(level) => vec![Out::Listener(client, IpcEvent::Level { level: level.clamp(0.0, 1.0) })],
            Event::Voice(on) => vec![Out::Listener(client, IpcEvent::Voice { on })],
            Event::Near(on) => vec![Out::Listener(client, IpcEvent::Near { on })],
            Event::Error(why) => {
                l.error = Some(why);
                Vec::new()
            }
            Event::Exited => {
                let why = l.error.take().unwrap_or_else(|| "Микрофон разговора остановился".into());
                self.end(Some(why))
            }
            _ => Vec::new(),
        }
    }

    /// The client is gone: its open speeches take no more text (they are
    /// still read), its paused ones are stopped (their end told to all, as
    /// `StopSpeech` tells it), its conversation ends.
    pub fn client_gone(&mut self, voxd: &mut dyn Voxd, client: u64) -> (Mic, Vec<Out>) {
        for (id, u) in self.utterances.iter_mut().filter(|(_, u)| u.client == client && u.open) {
            u.open = false;
            voxd.append(*id, String::new(), false);
        }
        // Paused, they would hold every speech after them: nobody is left to let them go on.
        // Their subscribers saw them start: they hear them end (#2809).
        let paused: Vec<u64> = self.utterances.iter().filter(|(_, u)| u.client == client && u.paused).map(|(id, _)| *id).collect();
        let mut out = Vec::new();
        for id in paused {
            out.extend(self.stop(voxd, Some(id)).unwrap_or_default());
        }
        let mic = match self.listening.as_ref() {
            Some(l) if l.client == client => {
                let mic = if l.state == ListenState::Paused { Mic::Nothing } else { Mic::Stop };
                self.listening = None;
                mic
            }
            _ => Mic::Nothing,
        };
        (mic, out)
    }

    fn end(&mut self, reason: Option<String>) -> Vec<Out> {
        let Some(l) = self.listening.take() else { return Vec::new() };
        vec![Out::Listener(l.client, IpcEvent::Listening { state: ListenState::Off, echo: None, reason })]
    }

    fn state_event(&self, reason: Option<String>) -> Out {
        let l = self.listening.as_ref().expect("listening");
        let echo = l.echo.map(|e| match e {
            EchoStatus::Cancelled => "cancelled".to_string(),
            EchoStatus::TextOnly => "text_only".to_string(),
        });
        Out::Listener(l.client, IpcEvent::Listening { state: l.state, echo, reason })
    }

    /// What the voice does, for `speech_status`.
    pub fn status(&self, voice: &Voice, running: bool, agents: bool) -> SpeechStatus {
        SpeechStatus {
            engine: voice.provider.id().to_string(),
            voice: voice.voice.clone(),
            language: voice.language.clone(),
            speaking: self.speaking,
            queued: self.utterances.keys().copied().collect(),
            open: self.utterances.iter().filter(|(_, u)| u.open).map(|(id, _)| *id).collect(),
            listening: self.listening.as_ref().map_or(ListenState::Off, |l| l.state),
            running,
            agents,
            hearing: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_voice::Provider;

    /// Records what the desk asks; ids count from 1.
    #[derive(Default)]
    struct Probe {
        next: u64,
        log: Vec<String>,
    }
    impl Voxd for Probe {
        fn say(&mut self, text: String, voice: Voice, priority: Priority, more: bool) -> u64 {
            self.next += 1;
            self.log.push(format!("say {} {text} {} {priority:?} more {more}", self.next, voice.voice));
            self.next
        }
        fn append(&mut self, id: u64, text: String, more: bool) {
            self.log.push(format!("append {id} {text} more {more}"));
        }
        fn hush(&mut self, id: u64) {
            self.log.push(format!("hush {id}"));
        }
        fn hold(&mut self, id: u64, paused: bool) {
            self.log.push(format!("hold {id} {paused}"));
        }
        fn voices(&mut self, voice: Voice) -> u64 {
            self.next += 1;
            self.log.push(format!("voices {} {:?}", self.next, voice.provider));
            self.next
        }
    }

    fn system() -> Voice {
        Voice { voice: "Andrei".into(), language: "ru".into(), ..Default::default() }
    }

    fn ask(text: &str) -> Ask {
        Ask { text: text.into(), ..Default::default() }
    }

    #[test]
    fn a_speech_gets_an_id_its_events_go_to_subscribers_and_it_is_forgotten_at_its_end() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        let id = desk.speak(&mut voxd, 7, Ask { priority: SpeechPriority::Notification, ..ask("Готово.") }, system(), true).unwrap();
        assert_eq!(voxd.log, ["say 1 Готово. Andrei Notification more false"]);
        assert_eq!(desk.heard(id, Event::Speaking), [Out::All(IpcEvent::SpeechStarted { utterance: id })]);
        assert_eq!(desk.status(&system(), true, true).speaking, Some(id));
        assert_eq!(desk.heard(id, Event::Spoken), [Out::All(IpcEvent::SpeechEnded { utterance: id, reason: SpeechEnd::Done })]);
        assert!(desk.heard(id, Event::Spoken).is_empty(), "over: nothing more");
        let status = desk.status(&system(), true, true);
        assert_eq!((status.speaking, status.queued.len(), status.engine.as_str()), (None, 0, "soniox"));
        // Cut and failed end it too; another voice by name.
        let cut = desk.speak(&mut voxd, 7, Ask { voice: Some("Kirill".into()), ..ask("Раз") }, system(), true).unwrap();
        assert!(voxd.log.last().unwrap().contains("Kirill"));
        assert_eq!(desk.heard(cut, Event::Cut), [Out::All(IpcEvent::SpeechEnded { utterance: cut, reason: SpeechEnd::Cut })]);
        let failed = desk.speak(&mut voxd, 7, ask("Два"), system(), true).unwrap();
        assert_eq!(desk.heard(failed, Event::Failed("Нет ключа".into())), [Out::All(IpcEvent::SpeechFailed { utterance: failed, reason: "Нет ключа".into() })]);
    }

    #[test]
    fn a_conversation_lasts_while_someone_listens_or_something_is_said() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        assert!(!desk.in_conversation());
        let id = desk.speak(&mut voxd, 7, ask("Слушаю."), system(), true).unwrap();
        assert!(desk.in_conversation(), "queued to be said");
        desk.heard(id, Event::Speaking);
        assert!(desk.in_conversation(), "said now");
        desk.heard(id, Event::Spoken);
        assert!(!desk.in_conversation(), "said and over");
        desk.listen(3, true, ListenMode::default(), true).unwrap();
        assert!(desk.in_conversation(), "a client listens, though dictation has the microphone");
        desk.listen(3, false, ListenMode::default(), false).unwrap();
        assert!(!desk.in_conversation(), "the conversation ended");
    }

    #[test]
    fn an_open_speech_takes_text_until_its_last_piece() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        let id = desk.speak(&mut voxd, 1, Ask { more: true, priority: SpeechPriority::Conversation, ..ask("Сейчас") }, system(), true).unwrap();
        assert_eq!(desk.status(&system(), true, true).open, [id]);
        // Another client may add to it too: the id is the capability.
        assert_eq!(desk.speak(&mut voxd, 2, Ask { utterance: Some(id), more: true, ..ask(" посмотрю") }, system(), true), Ok(id));
        assert_eq!(desk.speak(&mut voxd, 1, Ask { utterance: Some(id), ..ask(".") }, system(), true), Ok(id));
        assert!(desk.speak(&mut voxd, 1, Ask { utterance: Some(id), ..ask("поздно") }, system(), true).is_err(), "closed");
        assert!(desk.speak(&mut voxd, 1, Ask { utterance: Some(99), ..ask("никому") }, system(), true).is_err());
        assert_eq!(voxd.log[1..], ["append 1  посмотрю more true", "append 1 . more false"]);
        // An open speech may start empty; a closed one may not.
        assert!(desk.speak(&mut voxd, 1, Ask { more: true, ..ask("") }, system(), true).is_ok());
        assert_eq!(desk.speak(&mut voxd, 1, ask("  "), system(), true), Err("nothing to say".into()));
    }

    #[test]
    fn agents_speak_only_when_allowed_and_floods_are_refused() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        assert_eq!(desk.speak(&mut voxd, 1, Ask { agent: true, ..ask("Тест прошёл") }, system(), false), Err(AGENTS_MAY_NOT.into()));
        assert!(voxd.log.is_empty());
        assert!(desk.speak(&mut voxd, 1, Ask { agent: true, ..ask("Тест прошёл") }, system(), true).is_ok());
        assert!(desk.speak(&mut voxd, 1, ask(&"я".repeat(MAX_TEXT)), system(), true).is_err());
        for _ in 1..MAX_SPEECHES {
            desk.speak(&mut voxd, 1, ask("раз"), system(), true).unwrap();
        }
        assert_eq!(desk.speak(&mut voxd, 1, ask("раз"), system(), true), Err("too many speeches at once".into()));
    }

    #[test]
    fn stop_silences_one_or_all() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        let a = desk.speak(&mut voxd, 1, ask("Раз"), system(), true).unwrap();
        let b = desk.speak(&mut voxd, 2, ask("Два"), system(), true).unwrap();
        let c = desk.speak(&mut voxd, 2, ask("Три"), system(), true).unwrap();
        assert_eq!(desk.stop(&mut voxd, Some(b)).unwrap(), [Out::All(IpcEvent::SpeechEnded { utterance: b, reason: SpeechEnd::Stopped })]);
        assert!(desk.stop(&mut voxd, Some(b)).is_err(), "already over");
        let all = desk.stop(&mut voxd, None).unwrap();
        assert_eq!(all.len(), 2);
        assert!(voxd.log.ends_with(&[format!("hush {a}"), format!("hush {c}")]));
        assert!(desk.heard(a, Event::Spoken).is_empty(), "a stopped speech says nothing more");
    }

    /// The service says how much of a speech was heard when it pauses, and
    /// as the last word of one stopped — after the desk told its end.
    #[test]
    fn how_much_of_a_speech_was_heard_is_told_while_it_is_paused_and_after_it_is_stopped() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        let a = desk.speak(&mut voxd, 1, ask("Раз два три."), system(), true).unwrap();
        desk.heard(a, Event::Speaking);
        desk.hold(&mut voxd, a, true).unwrap();
        assert_eq!(desk.heard(a, Event::Heard { chars: 4, exact: true }), [Out::All(IpcEvent::SpeechHeard { utterance: a, chars: 4, exact: true })]);
        assert_eq!(desk.status(&system(), true, true).speaking, Some(a), "still a speech");
        desk.stop(&mut voxd, Some(a)).unwrap();
        assert_eq!(desk.heard(a, Event::Heard { chars: 7, exact: true }), [Out::All(IpcEvent::SpeechHeard { utterance: a, chars: 7, exact: true })]);
        assert!(desk.heard(a, Event::Heard { chars: 7, exact: true }).is_empty(), "once");
        assert!(desk.heard(99, Event::Heard { chars: 1, exact: true }).is_empty(), "never a speech");
        // Only the last few stopped are remembered.
        let ids: Vec<u64> = (0..2 * STOPPED_KEPT).map(|_| desk.speak(&mut voxd, 1, ask("Ещё"), system(), true).unwrap()).collect();
        desk.stop(&mut voxd, None).unwrap();
        assert_eq!(desk.stopped.len(), STOPPED_KEPT);
        assert!(desk.heard(ids[0], Event::Heard { chars: 1, exact: true }).is_empty());
        assert_eq!(desk.heard(*ids.last().unwrap(), Event::Heard { chars: 2, exact: true }).len(), 1);
    }

    #[test]
    fn a_paused_speech_is_still_a_speech_and_goes_on() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        let a = desk.speak(&mut voxd, 1, ask("Раз"), system(), true).unwrap();
        desk.hold(&mut voxd, a, true).unwrap();
        desk.hold(&mut voxd, a, false).unwrap();
        assert!(voxd.log.ends_with(&[format!("hold {a} true"), format!("hold {a} false")]));
        assert_eq!(desk.heard(a, Event::Spoken), [Out::All(IpcEvent::SpeechEnded { utterance: a, reason: SpeechEnd::Done })]);
        assert!(desk.hold(&mut voxd, a, false).is_err(), "over: nothing to go on with");
        // Its client gone while it is paused: hushed, the queue is not held for nobody.
        let b = desk.speak(&mut voxd, 1, ask("Два"), system(), true).unwrap();
        let c = desk.speak(&mut voxd, 2, ask("Три"), system(), true).unwrap();
        desk.hold(&mut voxd, b, true).unwrap();
        let (_, told) = desk.client_gone(&mut voxd, 1);
        assert_eq!(voxd.log.last(), Some(&format!("hush {b}")));
        assert_eq!(told, [Out::All(IpcEvent::SpeechEnded { utterance: b, reason: SpeechEnd::Stopped })], "its end is told (#2809)");
        assert!(desk.heard(b, Event::Cut).is_empty(), "and once: the service's own end of it is not told again");
        assert!(desk.hold(&mut voxd, b, false).is_err() && desk.hold(&mut voxd, c, true).is_ok());
    }

    #[test]
    fn a_gone_client_s_open_speeches_close_but_are_still_read() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        let open = desk.speak(&mut voxd, 5, Ask { more: true, ..ask("Начало") }, system(), true).unwrap();
        let whole = desk.speak(&mut voxd, 5, ask("Целиком"), system(), true).unwrap();
        assert_eq!(desk.client_gone(&mut voxd, 5).0, Mic::Nothing);
        assert_eq!(voxd.log.last().unwrap(), &format!("append {open}  more false"));
        assert!(!voxd.log.iter().any(|l| l.starts_with("hush")), "nothing is silenced");
        assert_eq!(desk.status(&system(), true, true).queued, [open, whole]);
    }

    #[test]
    fn voices_are_asked_once_and_remembered() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        assert_eq!(desk.voices(&mut voxd, Some(1), system()), None);
        assert_eq!(desk.voices(&mut voxd, Some(2), system()), None);
        assert_eq!(desk.voices(&mut voxd, None, system()), None);
        assert!(desk.asking(&system()));
        assert_eq!(voxd.log.iter().filter(|l| l.starts_with("voices")).count(), 1, "one ask for all");
        let list = vec![VoiceInfo { id: "Andrei".into(), gender: "male".into(), languages: vec!["ru".into()], ..Default::default() }];
        let out = desk.heard(1, Event::Voices(list.clone()));
        assert_eq!(out, [Out::Voices { clients: vec![Some(1), Some(2), None], voices: Ok(list.clone()) }]);
        assert_eq!(desk.voices(&mut voxd, Some(3), system()), Some(list.clone()), "remembered");
        assert_eq!(desk.known_voices(&system()), Some(&list[..]));
        // Another provider is another list; a failure is said, not remembered.
        let xai = Voice { provider: Provider::Xai, ..Default::default() };
        assert_eq!(desk.voices(&mut voxd, Some(4), xai.clone()), None);
        let out = desk.heard(2, Event::Failed("Нужен ключ xAI".into()));
        assert_eq!(out, [Out::Voices { clients: vec![Some(4)], voices: Err("Нужен ключ xAI".into()) }]);
        assert!(desk.failure.is_some() && desk.known_voices(&xai).is_none());
        assert_eq!(desk.voices(&mut voxd, Some(4), xai), None, "asked again");
        // A fresh list is asked for when the old one is forgotten.
        desk.forget_voices(&system());
        assert!(desk.known_voices(&system()).is_none());
        // Each model of a provider is a list of its own.
        assert_ne!(list_key(&Voice { provider: Provider::OpenAi, model: "tts-1".into(), ..Default::default() }), list_key(&Voice { provider: Provider::OpenAi, ..Default::default() }));
    }

    #[test]
    fn one_client_listens_its_phrases_come_to_it_and_dictation_pauses_it() {
        let mut desk = Speech::default();
        let (mic, out) = desk.listen(3, true, ListenMode::Conversation, false).unwrap();
        assert_eq!(mic, Mic::Start);
        assert_eq!(out, [Out::Listener(3, IpcEvent::Listening { state: ListenState::Starting, echo: None, reason: None })]);
        assert!(desk.listen(4, true, ListenMode::Conversation, false).is_err() && desk.listen(4, false, ListenMode::Conversation, false).is_err(), "one at a time");
        assert_eq!(desk.listen(3, true, ListenMode::Conversation, false).unwrap().0, Mic::Nothing, "already on");
        assert_eq!(desk.mic_event(Event::Recording), [Out::Listener(3, IpcEvent::Listening { state: ListenState::On, echo: None, reason: None })]);
        assert_eq!(desk.mic_event(Event::Echo(EchoStatus::Cancelled)), [Out::Listener(3, IpcEvent::Listening { state: ListenState::On, echo: Some("cancelled".into()), reason: None })]);
        assert!(desk.mic_event(Event::Echo(EchoStatus::Cancelled)).is_empty(), "said once");
        assert_eq!(desk.mic_event(Event::Hypothesis { final_text: "Который час? ".into(), tail: String::new() }), [Out::Listener(3, IpcEvent::Hearing { text: "Который час?".into(), tail: String::new() })]);
        assert_eq!(desk.mic_event(Event::Utterance("Который час?".into())), [Out::Listener(3, IpcEvent::Heard { text: "Который час?".into() })]);
        // The voice beginning and ending, words or not: the listener stops its speech by it.
        assert_eq!(desk.mic_event(Event::Voice(true)), [Out::Listener(3, IpcEvent::Voice { on: true })]);
        // The user's own over the speakers, as the double-talk detector tells it.
        assert_eq!(desk.mic_event(Event::Near(true)), [Out::Listener(3, IpcEvent::Near { on: true })]);
        // What is being said goes to the listener as it comes, the phrase's own words only.
        assert_eq!(desk.mic_event(Event::Hypothesis { final_text: "Который час? Пока".into(), tail: " не".into() }), [Out::Listener(3, IpcEvent::Hearing { text: "Пока не".into(), tail: "не".into() })]);
        // Taken back (a cough first heard as words): told once, as nothing heard.
        let empty = Event::Hypothesis { final_text: "Который час? ".into(), tail: String::new() };
        assert_eq!(desk.mic_event(empty.clone()), [Out::Listener(3, IpcEvent::Hearing { text: String::new(), tail: String::new() })]);
        assert!(desk.mic_event(empty).is_empty(), "nothing new");
        // The level: the service says it only when it moved, so each one goes on.
        assert_eq!(desk.mic_event(Event::Level(0.7)), [Out::Listener(3, IpcEvent::Level { level: 0.7 })]);
        assert_eq!(desk.mic_event(Event::Level(1.4)), [Out::Listener(3, IpcEvent::Level { level: 1.0 })]);
        // Dictation takes the microphone and gives it back.
        assert!(matches!(&desk.pause()[..], [Out::Listener(3, IpcEvent::Listening { state: ListenState::Paused, .. })]));
        assert!(!desk.listening());
        assert!(matches!(desk.resume(), Some(Out::Listener(3, IpcEvent::Listening { state: ListenState::Starting, .. }))));
        assert!(desk.resume().is_none(), "not paused");
        // The session ends by itself: the conversation is over, with why.
        desk.mic_event(Event::Error("Нет сети".into()));
        assert_eq!(desk.mic_event(Event::Exited), [Out::Listener(3, IpcEvent::Listening { state: ListenState::Off, echo: None, reason: Some("Нет сети".into()) })]);
        assert_eq!(desk.listener(), None);
        // Another client may listen now; started while dictating, it waits.
        assert_eq!(desk.listen(4, true, ListenMode::Conversation, true).unwrap().0, Mic::Nothing);
        assert!(desk.status(&system(), false, true).listening == ListenState::Paused);
        assert_eq!(desk.listen(4, false, ListenMode::Conversation, false).unwrap().0, Mic::Nothing, "a paused microphone has nothing to stop");
    }

    #[test]
    fn a_paused_microphone_listens_on_in_the_other_mode_unseen_by_the_client() {
        let mut desk = Speech::default();
        desk.listen(3, true, ListenMode::Conversation, false).unwrap();
        desk.mic_event(Event::Recording);
        desk.mic_event(Event::Hypothesis { final_text: "Выключи микрофон. ".into(), tail: String::new() });
        // «Выключи микрофон»: the session starts anew in the other mode, the client stays on.
        assert_eq!(desk.listen(3, true, ListenMode::Wake, false).unwrap(), (Mic::Start, Vec::new()));
        assert_eq!(desk.mode(), ListenMode::Wake);
        assert!(desk.listening());
        assert!(desk.mic_event(Event::Recording).is_empty(), "still on: nothing to tell");
        // The new session's text starts from nothing.
        assert_eq!(desk.mic_event(Event::Hypothesis { final_text: "Включи".into(), tail: String::new() }), [Out::Listener(3, IpcEvent::Hearing { text: "Включи".into(), tail: String::new() })]);
        assert_eq!(desk.listen(3, true, ListenMode::Wake, false).unwrap().0, Mic::Nothing, "already in it");
        assert!(desk.listen(4, true, ListenMode::Conversation, false).is_err(), "another client changes nothing");
        // Dictation has the microphone: the mode waits for it to come back.
        desk.pause();
        assert_eq!(desk.listen(3, true, ListenMode::Conversation, false).unwrap(), (Mic::Nothing, Vec::new()));
        assert_eq!(desk.mode(), ListenMode::Conversation);
    }

    /// The phrase being heard, from a service that begins its text anew
    /// after each phrase (an empty hypothesis right after it) and from an
    /// older one whose text holds the whole session.
    #[test]
    fn each_phrase_is_heard_whether_the_service_begins_its_text_anew_or_not() {
        let hearing = |text: &str, tail: &str| vec![Out::Listener(3, IpcEvent::Hearing { text: text.into(), tail: tail.into() })];
        let hypothesis = |final_text: &str, tail: &str| Event::Hypothesis { final_text: final_text.into(), tail: tail.into() };
        let mut desk = Speech::default();
        desk.listen(3, true, ListenMode::Conversation, false).unwrap();
        desk.mic_event(Event::Recording);
        assert_eq!(desk.mic_event(hypothesis("Да.", "")), hearing("Да.", ""));
        desk.mic_event(Event::Utterance("Да.".into()));
        assert!(desk.mic_event(hypothesis("", "")).is_empty(), "begun anew: nothing heard yet");
        // The next phrase longer than the first: all of it is the phrase's.
        assert_eq!(desk.mic_event(hypothesis("Расскажи подробнее", " про")), hearing("Расскажи подробнее про", "про"));
        desk.mic_event(Event::Utterance("Расскажи подробнее.".into()));
        assert_eq!(desk.mic_event(hypothesis("", " И")), hearing("И", "И"), "the next one already begun");
        assert_eq!(desk.mic_event(hypothesis(" И ещё", "")), hearing("И ещё", ""));

        // An older service: the whole session's text, the phrases taken counted off it.
        let mut desk = Speech::default();
        desk.listen(3, true, ListenMode::Conversation, false).unwrap();
        desk.mic_event(Event::Recording);
        desk.mic_event(hypothesis("Да.", ""));
        desk.mic_event(Event::Utterance("Да.".into()));
        assert_eq!(desk.mic_event(hypothesis("Да. Расскажи", " про")), hearing("Расскажи про", "про"));
        desk.mic_event(hypothesis("Да. Расскажи про это.", ""));
        desk.mic_event(Event::Utterance("Расскажи про это.".into()));
        assert_eq!(desk.mic_event(hypothesis("Да. Расскажи про это. И", "")), hearing("И", ""));
    }

    #[test]
    fn the_listening_client_gone_stops_the_microphone() {
        let (mut desk, mut voxd) = (Speech::default(), Probe::default());
        desk.listen(3, true, ListenMode::Conversation, false).unwrap();
        assert_eq!(desk.client_gone(&mut voxd, 9).0, Mic::Nothing);
        assert_eq!(desk.client_gone(&mut voxd, 3).0, Mic::Stop);
        assert_eq!(desk.listener(), None);
        assert_eq!(desk.listen(3, false, ListenMode::Conversation, false).unwrap(), (Mic::Nothing, Vec::new()));
    }
}
