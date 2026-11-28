// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-voxd`: Vox as a service of NovaOS — dictation and reading text
//! aloud. NovaOS (the compositor, or the Помощник window for a
//! conversation) starts it as a child and talks to it through stdin and
//! stdout ([`nova_voice::wire`]); the microphone, speech recognition (an
//! engine behind [`stt::Recognizer`]: Soniox, OpenAI), the providers'
//! connections (Soniox, OpenAI, xAI), speech synthesis, playback, voice samples and
//! cloned voices, and the keyring live here, so a crash or a stall in them
//! cannot take the desktop down. The service ends when its
//! stdin does (its client closed it or exited) and, through the parent-death
//! signal the client sets, when the client is killed.
//!
//! Sound comes and goes through a [`transport::Transport`]: this machine's
//! PipeWire ([`transport::local`]); a remote one (LiveKit) would be another.
//! A client may also send a session's sound itself ([`ingress`]) and take a
//! speech's sound back instead of it playing here ([`speech::client`]).
//!
//! `--fake` swaps the engine for scripted sessions, scripted speech and an
//! in-memory keyring, for checking the transport without a microphone, a
//! network, a speaker or a keyring. `--echo-conf monitor|sink [TAG]` prints
//! the PipeWire config of the echo canceller (`scripts/check-aec` runs it).

mod activity;
mod deaf;
mod doubletalk;
mod doze;
mod duck;
mod echo;
mod engine;
mod fake;
mod far;
mod follow;
mod ingress;
mod jobs;
mod keyring;
mod level;
mod linger;
mod mic;
#[cfg(test)]
mod missing;
mod net;
mod output;
mod rt;
mod said;
mod sample;
mod sounded;
mod serve;
mod speech;
mod stt;
mod temporary;
mod transport;
mod words;

use nova_voice::{Echo, Event, KeyJob, KeyOf, Provider, SessionOptions, Source, Voice};
use serve::{Engine, Output, Recording};
use std::{io::BufReader, sync::mpsc, sync::Arc};
use transport::Transport;

/// The real thing: the microphone, the engines that hear it, the providers,
/// `secret-tool`, the player and the echo canceller of the transport (PipeWire).
struct Live {
    transport: Arc<dyn Transport>,
    recognizers: stt::Recognizers,
    providers: speech::Providers,
    /// The speakers' queue (started with the first speech here) and the client's speeches.
    speech: speech::route::Route,
    echo: Arc<dyn echo::Canceller>,
    /// Where speech plays while a conversation's canceller wants it.
    speech_target: echo::SpeechTarget,
    /// What the speakers say, for the conversation's engine.
    said: said::Said,
}

impl Live {
    fn new() -> Self {
        let transport: Arc<dyn Transport> = Arc::new(transport::local::Local::new());
        let (providers, speech_target, said) = (speech::Providers::live(), echo::SpeechTarget::default(), said::Said::default());
        let speakers: speech::route::Speakers = {
            let (transport, providers, target, said) = (transport.clone(), providers.clone(), speech_target.clone(), said.clone());
            Box::new(move || Box::new(speech::queue::Queue::start(providers.clone(), transport.player(target.clone()), transport.on_air(), said.clone())))
        };
        let speech = speech::route::Route::new(providers.clone(), speakers);
        Self { echo: transport.canceller(), transport, recognizers: stt::Recognizers::live(), providers, speech, speech_target, said }
    }
}

impl Drop for Live {
    /// Requests ended (the client closed stdin): the others' volume comes
    /// back before the process exits. The speech task on the runtime still
    /// holds the ducking, so its own drop would never run. A service killed
    /// instead (as its clients stop it) is given back by its duck keeper.
    fn drop(&mut self) {
        self.transport.on_air().end();
    }
}

impl Engine for Live {
    fn start(&mut self, options: SessionOptions, events: mpsc::Sender<Event>) -> Box<dyn Recording> {
        if options.source == Source::Client {
            // The client's sound: no microphone, no canceller.
            return Box::new(ingress::Session::start(events, options, &self.recognizers));
        }
        let echo = echo::session(self.echo.clone(), options.echo, self.speech_target.clone(), events.clone());
        Box::new(engine::Session::start(events, options, echo, self.transport.clone(), &self.recognizers, self.said.clone()))
    }

    fn key_job(&mut self, job: KeyJob, of: KeyOf, events: mpsc::Sender<Event>) {
        keyring::key_job(job, of, events);
    }

    fn speak(&mut self, ask: speech::queue::Ask) {
        self.speech.speak(ask);
    }

    fn append(&mut self, id: u64, text: String, more: bool) {
        self.speech.append(id, text, more);
    }

    fn hush(&mut self, id: u64) {
        self.speech.hush(id);
    }

    fn hold(&mut self, id: u64, paused: bool) {
        self.speech.hold(id, paused);
    }

    fn took(&mut self, id: u64, through: u64) {
        self.speech.took(id, through);
    }

    fn voices(&mut self, voice: Voice, events: mpsc::Sender<Event>) {
        jobs::voices(&self.providers, voice, events);
    }

    fn verify(&mut self, voice: Voice, events: mpsc::Sender<Event>) {
        jobs::verify(&self.providers, voice, events);
    }

    fn record(&mut self, path: String, max_ms: u64, events: mpsc::Sender<Event>) -> Box<dyn Recording> {
        Box::new(sample::record(self.transport.sample(), path.into(), std::time::Duration::from_millis(max_ms), events))
    }

    fn play(&mut self, path: String, events: mpsc::Sender<Event>) -> Box<dyn Recording> {
        Box::new(sample::play(self.transport.play_file(&path), events))
    }

    fn clones(&mut self, provider: Provider, events: mpsc::Sender<Event>) {
        jobs::clones(&self.providers, provider, events);
    }

    fn clone_voice(&mut self, provider: Provider, name: String, path: String, events: mpsc::Sender<Event>) {
        jobs::clone_voice(&self.providers, provider, name, path, events);
    }

    fn unclone(&mut self, provider: Provider, voice: String, events: mpsc::Sender<Event>) {
        jobs::unclone(&self.providers, provider, voice, events);
    }

    fn temporary_key(&mut self, ask: temporary::Ask, events: mpsc::Sender<Event>) {
        temporary::issue(ask, events);
    }
}

impl Recording for engine::Session {
    fn stop(&self) {
        engine::Session::stop(self);
    }
}

impl Recording for ingress::Session {
    fn stop(&self) {
        ingress::Session::stop(self);
    }

    fn feed(&self, ingress: ingress::Ingress) {
        ingress::Session::feed(self, ingress);
    }
}

fn main() {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut engine: Box<dyn Engine> = match args.first().map(String::as_str) {
        None => Box::new(Live::new()),
        Some("--fake") => Box::new(fake::Fake::default()),
        // Started by a live service as it first lowers others (`duck::keeper`).
        Some("--duck-keeper") => {
            if let Some(id) = args.get(1) {
                duck::keeper_main(id);
            }
            return;
        }
        Some("--echo-conf") => {
            let mode = match args.get(1).map(String::as_str) {
                Some("sink") => Echo::Sink,
                _ => Echo::Monitor,
            };
            let tag = args.get(2).cloned().unwrap_or_else(|| std::process::id().to_string());
            print!("{}", echo::pipewire::conf(mode, &echo::pipewire::Names::new(&tag)));
            return;
        }
        Some(_) => {
            eprintln!("usage: nova-voxd [--fake | --echo-conf monitor|sink [TAG] | --duck-keeper ID]\n  started by nova-comp or nova-brain; speaks JSON lines on stdin and stdout");
            std::process::exit(2);
        }
    };
    let (input, output) = match nova_child::take_stdio() {
        Ok(pipes) => pipes,
        Err(err) => {
            tracing::error!(%err, "nova-voxd: cannot take over stdin and stdout");
            std::process::exit(1);
        }
    };
    serve::run(BufReader::new(input), &Output::new(output), &mut *engine);
    tracing::debug!("nova-voxd: requests ended, exiting");
}
