// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Голос NovaOS» on `NovaState`: the control socket's voice requests
//! ([`nova_ipc::Request::Speak`] and the rest), the service's speech
//! events turned into socket events, the conversation's microphone (one
//! session of `nova-voxd` shared with dictation: a dictation pauses the
//! conversation, which goes on by itself after it), and the events of
//! Settings → Голос handed to its page (`super::page`). The one `nova-voxd`
//! of the compositor serves it all; nothing here waits for it.

use super::{
    speech::{Ask, Mic, Out},
    Owner,
};
use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_ipc::{ListenMode, Message, Request, SpeechStatus};
use nova_voice::{Echo, Event, SessionOptions, SttEngine, VoiceInfo};
use std::time::Duration;

/// The pause that ends a phrase of the conversation (as the Помощник's).
const PHRASE_PAUSE: Duration = Duration::from_millis(1200);

impl NovaState {
    /// A voice request of client `client`: the reply, `None` when it comes
    /// later (a list of voices being fetched), or why not.
    pub(crate) fn ipc_voice(&mut self, client: u64, req: Request) -> Result<Option<Message>, String> {
        let voice = self.settings.speech().voice(None);
        let v = &mut self.voice;
        let reply = match req {
            Request::Speak { text, voice: name, priority, utterance, more, agent } => {
                let ask = Ask { text, voice: name, priority, utterance, more, agent };
                let id = v.speech.speak(&mut v.link, client, ask, voice, self.settings.speech().agents)?;
                Message::Speech { utterance: id }
            }
            Request::StopSpeech { utterance } => {
                let out = v.speech.stop(&mut v.link, utterance)?;
                self.run_speech(out);
                Message::Ok
            }
            Request::HoldSpeech { utterance, paused } => {
                v.speech.hold(&mut v.link, utterance, paused)?;
                Message::Ok
            }
            Request::Voices => match v.speech.voices(&mut v.link, Some(client), voice) {
                Some(list) => self.voices_message(list),
                None => return Ok(None),
            },
            Request::SpeechStatus => {
                let hearing = v.engine().id().to_string();
                Message::SpeechStatus(SpeechStatus { hearing, ..v.speech.status(&voice, v.link.pid().is_some(), self.settings.speech().agents) })
            }
            Request::SetVoiceInput { engine } => {
                let ids = || SttEngine::ALL.map(SttEngine::id).join(", ");
                let engine = SttEngine::parse(&engine).ok_or_else(|| format!("no recognition engine {engine:?}; there are {}", ids()))?;
                self.set_voice_engine(engine);
                Message::Ok
            }
            Request::Listen { on, mode } => {
                let dictating = v.active();
                let (mic, out) = v.speech.listen(client, on, mode, dictating)?;
                self.listen_mic(mic);
                self.run_speech(out);
                Message::Ok
            }
            other => return Err(format!("not a voice request: {other:?}")),
        };
        Ok(Some(reply))
    }

    /// Client `client` is gone: its open speeches end with what they have,
    /// its paused ones are stopped, its conversation's microphone goes.
    pub(crate) fn voice_client_gone(&mut self, client: u64) {
        let v = &mut self.voice;
        let (mic, out) = v.speech.client_gone(&mut v.link, client);
        self.listen_mic(mic);
        self.run_speech(out);
    }

    fn voices_message(&self, voices: Vec<VoiceInfo>) -> Message {
        let s = &self.settings.speech();
        let voices = voices.into_iter().map(|v| nova_ipc::VoiceInfo { id: v.id, gender: v.gender, description: v.description, languages: v.languages }).collect();
        Message::Voices { engine: s.provider.id().to_string(), current: s.choice(s.provider).voice, language: s.language_of(s.provider), voices }
    }

    /// Starts or stops the conversation's session.
    fn listen_mic(&mut self, mic: Mic) {
        match mic {
            Mic::Start => {
                // A paused microphone dozes: the engine hears it only while a voice is on it.
                let wake = self.voice.speech.mode() == ListenMode::Wake;
                let options = SessionOptions { pause_after: Some(PHRASE_PAUSE), utterances: true, echo: Echo::Monitor, engine: self.voice.engine(), wake, ..SessionOptions::default() };
                self.voice.link.start(options);
                self.voice.owner = Owner::Conversation;
            }
            Mic::Stop if self.voice.owner == Owner::Conversation => self.voice.link.cancel(),
            Mic::Stop | Mic::Nothing => {}
        }
    }

    /// Tells clients what the voice did.
    fn run_speech(&mut self, out: Vec<Out>) {
        for o in out {
            match o {
                Out::All(event) => self.ipc_push(event, true, None),
                Out::Listener(client, event) => {
                    // Phrases and the level are the listener's alone; its state, everyone's.
                    let everyone = matches!(event, nova_ipc::Event::Listening { .. });
                    self.ipc_push(event, everyone, Some(client));
                }
                Out::Voices { clients, voices } => {
                    // Голос shows the list, whoever asked for it: one
                    // already on its way does not add the page's ask.
                    if self.settings_shows(nova_shell_ui::SectionId::Speech) {
                        self.frame.redraw(Redraw::Voice);
                    }
                    for client in clients {
                        match (client, &voices) {
                            (Some(c), Ok(list)) => self.ipc_reply(c, self.voices_message(list.clone())),
                            (Some(c), Err(why)) => self.ipc_reply(c, Message::Error { message: why.clone() }),
                            // Settings → Голос shows the list or why there is none.
                            (None, _) => self.frame.redraw(Redraw::Voice),
                        }
                    }
                }
            }
        }
    }

    /// Dictation takes the one microphone: the conversation waits.
    pub(super) fn conversation_pause(&mut self) {
        let out = self.voice.speech.pause();
        self.run_speech(out);
    }

    /// The conversation's session said `event`.
    pub(super) fn conversation_event(&mut self, event: Event) {
        let out = self.voice.speech.mic_event(event);
        self.run_speech(out);
    }

    /// The service's speech events, and the conversation back after a dictation.
    pub(super) fn speech_tick(&mut self) {
        let events: Vec<(u64, Event)> = self.voice.link.speech_events().collect();
        for (id, event) in events {
            // Jobs of Settings → Голос are its page's alone.
            if self.speech_page_event(id, event.clone()) {
                continue;
            }
            self.speech_preview_event(id, &event);
            let out = self.voice.speech.heard(id, event);
            self.run_speech(out);
        }
        let free = !self.voice.active() && self.voice.pending.is_none() && !self.voice.link.session_active();
        if free {
            if let Some(out) = self.voice.speech.resume() {
                self.listen_mic(Mic::Start);
                self.run_speech(vec![out]);
            }
        }
    }

    /// Settings show Голос: the chosen provider's voices are asked for
    /// once, when it lists them from its API and its key is not missing.
    pub fn speech_voices_wanted(&mut self) {
        if !self.settings_shows(nova_shell_ui::SectionId::Speech) {
            return;
        }
        let provider = self.settings.speech().provider;
        if !provider.caps().live_voices || self.voice.page.key(provider) == &super::page::KeyState::Missing {
            return;
        }
        let voice = self.settings.speech().voice(None);
        let v = &mut self.voice;
        if v.speech.known_voices(&voice).is_none() && !v.speech.asking(&voice) {
            v.speech.voices(&mut v.link, None, voice);
        }
    }
}
