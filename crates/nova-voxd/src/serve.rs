// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The service loop: requests in, acks and events out ([`nova_voice::wire`]).
//! The loop itself only dispatches; sessions, key jobs, speech and the
//! voice page's jobs run on the service's runtime ([`crate::rt`]) and each event is written,
//! and flushed, the moment it happens, so the microphone level reaches the
//! orb without delay.

use nova_child::encode;
use nova_voice::wire::{Message, Request, PROTOCOL};
use crate::ingress::Ingress;
use crate::speech::queue::Ask;
use nova_voice::{Event, KeyJob, KeyOf, Provider, SessionOptions, Voice};
use std::{
    io::{BufRead, Write},
    sync::{mpsc, Arc, Mutex},
};

/// Where sessions, key jobs and speech come from: the real engine or the test fake.
pub trait Engine {
    fn start(&mut self, options: SessionOptions, events: mpsc::Sender<Event>) -> Box<dyn Recording>;
    fn key_job(&mut self, job: KeyJob, of: KeyOf, events: mpsc::Sender<Event>);
    /// Queue a piece to be read aloud: `speaking`, then `spoken`, `failed` or `cut`.
    fn speak(&mut self, ask: Ask);
    /// More text of open speech `id`; `more: false` closes it.
    fn append(&mut self, id: u64, text: String, more: bool);
    /// Silence speech `id` or drop it from the queue; nothing more of it is reported.
    fn hush(&mut self, id: u64);
    /// Pause speech `id` (`paused`) or let it go on from where it was heard.
    fn hold(&mut self, id: u64, paused: bool);
    /// The client took speech `id`'s sound before sample `through`: a
    /// speech given within a window gives more.
    fn took(&mut self, id: u64, through: u64);
    /// The voices of `voice`'s provider: `voices` or `failed`.
    fn voices(&mut self, voice: Voice, events: mpsc::Sender<Event>);
    /// Read a word with `voice`, not aloud: `verified` or `failed`.
    fn verify(&mut self, voice: Voice, events: mpsc::Sender<Event>);
    /// Record a voice sample into the WAV file `path`: `level`s, then
    /// `recorded`; [`Recording::stop`] ends it early.
    fn record(&mut self, path: String, max_ms: u64, events: mpsc::Sender<Event>) -> Box<dyn Recording>;
    /// Play the file `path`: `speaking`, then `spoken`; dropping the handle silences it.
    fn play(&mut self, path: String, events: mpsc::Sender<Event>) -> Box<dyn Recording>;
    /// The cloned voices of `provider`: `clones` or `failed`.
    fn clones(&mut self, provider: Provider, events: mpsc::Sender<Event>);
    /// Make a voice of `provider` from the recording at `path`: `cloning`…, `cloned`.
    fn clone_voice(&mut self, provider: Provider, name: String, path: String, events: mpsc::Sender<Event>);
    /// Delete cloned voice `voice`: `done` or `failed`.
    fn unclone(&mut self, provider: Provider, voice: String, events: mpsc::Sender<Event>);
    /// A temporary single-use Soniox key: `temporary_key` or `failed`.
    fn temporary_key(&mut self, ask: crate::temporary::Ask, events: mpsc::Sender<Event>);
}

/// The longest sample a `record` takes.
pub const MAX_SAMPLE_MS: u64 = 60_000;

/// A running session; dropping it cancels the session.
pub trait Recording {
    fn stop(&self);
    /// Sound from the client, for a session that hears it
    /// ([`nova_voice::Source::Client`]); others have a microphone and drop it.
    fn feed(&self, ingress: Ingress) {
        tracing::debug!(?ingress, "nova-voxd: client sound for a session that hears its microphone, dropped");
    }
}

/// The message stream, shared by the event threads: one whole line at a time.
#[derive(Clone)]
pub struct Output(Arc<Mutex<Box<dyn Write + Send>>>);

impl Output {
    pub fn new(out: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Box::new(out))))
    }

    /// False when NovaOS no longer reads.
    pub fn send(&self, message: &Message) -> bool {
        let line = encode(message);
        let mut out = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        out.write_all(&line).and_then(|()| out.flush()).is_ok()
    }
}

/// Serves requests from `input` until it ends: NovaOS closed the pipe, or exited.
pub fn run(mut input: impl BufRead, out: &Output, engine: &mut dyn Engine) {
    if !out.send(&Message::Hello { protocol: PROTOCOL }) {
        return;
    }
    // One microphone at a time: a new session replaces the previous one.
    let mut session: Option<(u64, Box<dyn Recording>)> = None;
    // One sample recorded and one file played at a time; a new one replaces it.
    let mut sample: Option<(u64, Box<dyn Recording>)> = None;
    let mut playing: Option<(u64, Box<dyn Recording>)> = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => {
                tracing::warn!(%err, "nova-voxd: cannot read requests");
                break;
            }
        }
        let request: Request = match serde_json::from_slice(&line) {
            Ok(request) => request,
            Err(err) => {
                let Some(Unreadable { id, op, end }) = unreadable(&line) else {
                    tracing::warn!(bytes = line.len(), "nova-voxd: unreadable request");
                    continue;
                };
                // A store_key line holds the key: its length only, not what was wrong with it.
                let why = (op != "store_key").then(|| err.to_string());
                tracing::warn!(bytes = line.len(), id, op, ?why, "nova-voxd: unreadable request, answered as failed");
                let answered = out.send(&Message::Ack { id }) && end.into_iter().all(|event| out.send(&Message::Event { id, event }));
                if !answered {
                    break;
                }
                continue;
            }
        };
        if !out.send(&Message::Ack { id: request.id() }) {
            break;
        }
        // A request whose events have no thread is not started: the
        // service is out of threads, so it ends, and NovaOS starts a new
        // one with its next request.
        let started = (|| {
            match request {
                Request::Start { id, options } => {
                    // The previous session goes first, and its microphone with it.
                    drop(session.take());
                    session = Some((id, engine.start(options, forward(id, out)?)));
                }
                // Ids are unique: one that is not the session's may be a speech.
                Request::Stop { id } => {
                    if let Some((_, recording)) = session.as_ref().filter(|(current, _)| *current == id) {
                        recording.stop();
                    } else if let Some((_, take)) = sample.as_ref().filter(|(current, _)| *current == id) {
                        take.stop();
                    } else if playing.as_ref().is_some_and(|(current, _)| *current == id) {
                        playing = None;
                    } else {
                        engine.hush(id);
                    }
                }
                Request::Cancel { id } => {
                    if session.as_ref().is_some_and(|(current, _)| *current == id) {
                        session = None;
                    }
                }
                Request::CheckKey { id, of } => engine.key_job(KeyJob::Check, of, forward(id, out)?),
                Request::StoreKey { id, key, of } => engine.key_job(KeyJob::Store(key), of, forward(id, out)?),
                Request::DeleteKey { id, of } => engine.key_job(KeyJob::Delete, of, forward(id, out)?),
                Request::Speak { id, text, voice, priority, more, sink, ahead } => {
                    engine.speak(Ask { id, text, voice, priority, more, sink, ahead, events: forward(id, out)? });
                }
                Request::Append { id, text, more } => engine.append(id, text, more),
                Request::Took { id, through } => engine.took(id, through),
                Request::Pause { id } => engine.hold(id, true),
                Request::Resume { id } => engine.hold(id, false),
                Request::Voices { id, voice } => engine.voices(voice, forward(id, out)?),
                Request::Verify { id, voice } => engine.verify(voice, forward(id, out)?),
                Request::Record { id, path, max_ms } => {
                    drop(sample.take());
                    let events = forward(id, out)?;
                    if path.ends_with(".wav") {
                        sample = Some((id, engine.record(path, max_ms.min(MAX_SAMPLE_MS), events)));
                    } else {
                        let _ = events.send(Event::Failed("Запись сохраняется только в WAV".into()));
                    }
                }
                Request::Play { id, path } => {
                    drop(playing.take());
                    playing = Some((id, engine.play(path, forward(id, out)?)));
                }
                Request::Clones { id, provider } => engine.clones(provider, forward(id, out)?),
                Request::Clone { id, provider, name, path } => engine.clone_voice(provider, name, path, forward(id, out)?),
                Request::Unclone { id, provider, voice } => engine.unclone(provider, voice, forward(id, out)?),
                Request::TemporaryKey { id, usage, expires_in, max_session, reference } => {
                    engine.temporary_key(crate::temporary::Ask { usage, expires_in, max_session, reference }, forward(id, out)?);
                }
                Request::Audio { id, seq, pcm } => feed(&session, id, Ingress::Audio { seq, pcm: pcm.0 }),
                Request::Discontinuity { id, seq } => feed(&session, id, Ingress::Gap { seq }),
            }
            Some(())
        })();
        if started.is_none() {
            break;
        }
    }
    // Requests ended: NovaOS is gone. The session closes its microphone.
    drop((session, sample, playing));
}

/// Sound from the client to session `id`, when it is the running one; a
/// frame of a session already replaced or ended is dropped.
fn feed(session: &Option<(u64, Box<dyn Recording>)>, id: u64, ingress: Ingress) {
    match session.as_ref().filter(|(current, _)| *current == id) {
        Some((_, recording)) => recording.feed(ingress),
        None => tracing::debug!(id, "nova-voxd: client sound for no running session, dropped"),
    }
}

/// Said of a request the service cannot read (one of a newer NovaOS).
const UNREADABLE: &str = "Служба голоса не поняла запрос: она другой версии, чем NovaOS";

/// A request that cannot be read but whose id and kind can.
struct Unreadable {
    id: u64,
    op: String,
    /// The events that end it, so nothing waits for them.
    end: Vec<Event>,
}

/// An unreadable request whose id can still be read (an unknown voice
/// provider, an op of a newer NovaOS): acked, or the client takes the whole
/// service for hung and stops it; and ended as its kind ends when it fails.
fn unreadable(line: &[u8]) -> Option<Unreadable> {
    let value: serde_json::Value = serde_json::from_slice(line).ok()?;
    let id = value.get("id")?.as_u64()?;
    let op = value.get("op").and_then(|op| op.as_str()).unwrap_or_default().to_owned();
    let why = || UNREADABLE.to_string();
    let end = match op.as_str() {
        "start" => vec![Event::Error(why()), Event::Exited],
        "check_key" | "store_key" | "delete_key" => vec![Event::Error(why()), Event::KeyJobDone],
        // These report nothing of their own.
        "stop" | "cancel" | "append" | "took" | "pause" | "resume" | "audio" | "discontinuity" => Vec::new(),
        // A speech, a page's job, or what this service does not know.
        _ => vec![Event::Failed(why())],
    };
    Some(Unreadable { id, op, end })
}

/// A channel whose events go out tagged with `id`, until its senders are
/// gone. Its thread sleeps on the channel: it wakes only for an event.
/// `None` when no thread can be had: the request is told so.
fn forward(id: u64, out: &Output) -> Option<mpsc::Sender<Event>> {
    let (tx, rx) = mpsc::channel();
    let writer = out.clone();
    let spawned = std::thread::Builder::new().name(format!("nova-voxd-{id}")).spawn(move || {
        for event in rx {
            if !writer.send(&Message::Event { id, event }) {
                break;
            }
        }
    });
    match spawned {
        Ok(_) => Some(tx),
        Err(err) => {
            tracing::warn!(%err, id, "nova-voxd: no thread for a request's events");
            out.send(&Message::Event { id, event: Event::Error("Службе голоса не хватило ресурсов системы: попробуйте ещё раз".into()) });
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_voice::wire::Secret;
    use std::{
        io::Cursor,
        sync::atomic::{AtomicUsize, Ordering},
    };

    /// Records what the loop asks for; sessions report on `stop` and drop.
    #[derive(Default)]
    struct Probe {
        log: Arc<Mutex<Vec<String>>>,
    }
    struct ProbeSession {
        id: usize,
        log: Arc<Mutex<Vec<String>>>,
        events: mpsc::Sender<Event>,
    }
    impl Recording for ProbeSession {
        fn stop(&self) {
            self.log.lock().unwrap().push(format!("stop {}", self.id));
            let _ = self.events.send(Event::Final(format!("text {}", self.id)));
        }
    }
    impl Drop for ProbeSession {
        fn drop(&mut self) {
            self.log.lock().unwrap().push(format!("drop {}", self.id));
            let _ = self.events.send(Event::Exited);
        }
    }
    static SESSIONS: AtomicUsize = AtomicUsize::new(0);
    impl Engine for Probe {
        fn start(&mut self, options: SessionOptions, events: mpsc::Sender<Event>) -> Box<dyn Recording> {
            let id = SESSIONS.fetch_add(1, Ordering::SeqCst);
            self.log.lock().unwrap().push(format!("start {id} pause {:?}", options.pause_after));
            let _ = events.send(Event::Recording);
            Box::new(ProbeSession { id, log: self.log.clone(), events })
        }
        fn key_job(&mut self, job: KeyJob, of: KeyOf, events: mpsc::Sender<Event>) {
            let whose = if of == KeyOf::OpenAi { " of openai" } else { "" };
            self.log.lock().unwrap().push(format!("{job:?}{whose}"));
            let _ = events.send(Event::KeyJobDone);
        }
        fn speak(&mut self, ask: Ask) {
            self.log.lock().unwrap().push(format!("speak {} {} {:?} {:?} more {}", ask.id, ask.text, ask.voice.provider, ask.priority, ask.more));
            let _ = ask.events.send(Event::Speaking);
            let _ = ask.events.send(Event::Spoken);
        }
        fn append(&mut self, id: u64, text: String, more: bool) {
            self.log.lock().unwrap().push(format!("append {id} {text} more {more}"));
        }
        fn hush(&mut self, id: u64) {
            self.log.lock().unwrap().push(format!("hush {id}"));
        }
        fn hold(&mut self, id: u64, paused: bool) {
            self.log.lock().unwrap().push(format!("hold {id} {paused}"));
        }
        fn took(&mut self, id: u64, through: u64) {
            self.log.lock().unwrap().push(format!("took {id} {through}"));
        }
        fn voices(&mut self, voice: Voice, events: mpsc::Sender<Event>) {
            self.log.lock().unwrap().push(format!("voices {:?}", voice.provider));
            let _ = events.send(Event::Voices(Vec::new()));
        }
        fn verify(&mut self, voice: Voice, events: mpsc::Sender<Event>) {
            self.log.lock().unwrap().push(format!("verify {:?}", voice.provider));
            let _ = events.send(Event::Verified);
        }
        fn record(&mut self, path: String, max_ms: u64, events: mpsc::Sender<Event>) -> Box<dyn Recording> {
            self.log.lock().unwrap().push(format!("record {path} {max_ms}"));
            let id = SESSIONS.fetch_add(1, Ordering::SeqCst);
            Box::new(ProbeSession { id, log: self.log.clone(), events })
        }
        fn play(&mut self, path: String, events: mpsc::Sender<Event>) -> Box<dyn Recording> {
            self.log.lock().unwrap().push(format!("play {path}"));
            let id = SESSIONS.fetch_add(1, Ordering::SeqCst);
            Box::new(ProbeSession { id, log: self.log.clone(), events })
        }
        fn clones(&mut self, provider: Provider, events: mpsc::Sender<Event>) {
            self.log.lock().unwrap().push(format!("clones {provider:?}"));
            let _ = events.send(Event::Clones(Vec::new()));
        }
        fn clone_voice(&mut self, provider: Provider, name: String, path: String, events: mpsc::Sender<Event>) {
            self.log.lock().unwrap().push(format!("clone {provider:?} {name} {path}"));
            let _ = events.send(Event::Failed("нет".into()));
        }
        fn unclone(&mut self, provider: Provider, voice: String, events: mpsc::Sender<Event>) {
            self.log.lock().unwrap().push(format!("unclone {provider:?} {voice}"));
            let _ = events.send(Event::Done);
        }
        fn temporary_key(&mut self, ask: crate::temporary::Ask, events: mpsc::Sender<Event>) {
            self.log.lock().unwrap().push(format!("temporary {:?} {}", ask.usage, ask.expires_in));
            let _ = events.send(Event::Failed("probe".into()));
        }
    }

    /// A writer the test can read back.
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn messages(sink: &Sink) -> Vec<Message> {
        let bytes = sink.0.lock().unwrap().clone();
        bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()).map(|l| serde_json::from_slice(l).unwrap()).collect()
    }

    fn requests(list: &[Request]) -> Cursor<Vec<u8>> {
        Cursor::new(list.iter().flat_map(encode).collect())
    }

    /// The sink inside the output: says when the last holder of the output
    /// (the loop, or an event thread) let it go.
    struct Last(Sink, mpsc::Sender<()>);
    impl Write for Last {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Drop for Last {
        fn drop(&mut self) {
            let _ = self.1.send(());
        }
    }

    /// Runs the loop over `input`, then waits for the event threads to finish.
    fn serve(input: Cursor<Vec<u8>>) -> (Vec<Message>, Vec<String>) {
        let sink = Sink::default();
        let mut probe = Probe::default();
        let (gone, all_gone) = mpsc::channel();
        run(input, &Output::new(Last(sink.clone(), gone)), &mut probe);
        // Every event thread holds the output until its channel closes,
        // which it does once the loop and its sessions are gone: when the
        // last one ends, every event was written.
        all_gone.recv_timeout(std::time::Duration::from_secs(30)).expect("the event threads end");
        let log = probe.log.lock().unwrap().clone();
        (messages(&sink), log)
    }

    fn events_of(messages: &[Message], wanted: u64) -> Vec<Event> {
        messages
            .iter()
            .filter_map(|m| match m {
                Message::Event { id, event } if *id == wanted => Some(event.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn hello_then_an_ack_per_request_in_order() {
        let input = requests(&[
            Request::CheckKey { id: 1, of: KeyOf::Soniox },
            Request::Start { id: 2, options: SessionOptions::default() },
            Request::Stop { id: 2 },
            Request::Cancel { id: 2 },
        ]);
        let (messages, _) = serve(input);
        assert_eq!(messages[0], Message::Hello { protocol: PROTOCOL });
        let acks: Vec<u64> = messages.iter().filter_map(|m| if let Message::Ack { id } = m { Some(*id) } else { None }).collect();
        assert_eq!(acks, [1, 2, 2, 2]);
    }

    #[test]
    fn events_carry_the_id_of_their_request() {
        let input = requests(&[
            Request::Start { id: 5, options: SessionOptions { pause_after: None, ..Default::default() } },
            Request::Stop { id: 5 },
            Request::StoreKey { id: 6, key: Secret("k".into()), of: KeyOf::Soniox },
        ]);
        let (messages, log) = serve(input);
        assert_eq!(events_of(&messages, 5), [Event::Recording, Event::Final(format!("text {}", log_id(&log))), Event::Exited]);
        assert_eq!(events_of(&messages, 6), [Event::KeyJobDone]);
        assert!(log[0].ends_with("pause None"), "{log:?}");
        assert!(log.contains(&"Store(Secret(1 bytes))".to_string()), "{log:?}");
    }

    fn log_id(log: &[String]) -> String {
        log[0].split(' ').nth(1).unwrap().to_string()
    }

    #[test]
    fn a_new_session_replaces_the_old_and_stale_ids_do_nothing() {
        let input = requests(&[
            Request::Start { id: 1, options: SessionOptions::default() },
            Request::Start { id: 2, options: SessionOptions::default() },
            // Stop and Cancel of the replaced session reach nobody.
            Request::Stop { id: 1 },
            Request::Cancel { id: 1 },
            Request::Stop { id: 2 },
        ]);
        let (_, log) = serve(input);
        let first = log_id(&log);
        let second = log[2].split(' ').nth(1).unwrap().to_string();
        assert_eq!(log[1], format!("drop {first}"), "{log:?}");
        // A stop of no session goes to speech, which has no such id either: harmless.
        assert_eq!(log[3], "hush 1", "{log:?}");
        assert_eq!(log[4], format!("stop {second}"), "{log:?}");
        // The input ended: the running session is dropped (its microphone closed).
        assert_eq!(log.last().unwrap(), &format!("drop {second}"), "{log:?}");
        assert_eq!(log.iter().filter(|l| l.starts_with("stop")).count(), 1, "{log:?}");
    }

    #[test]
    fn speech_is_queued_and_hushed_by_its_id_and_keys_say_whose() {
        let input = requests(&[
            Request::Start { id: 1, options: SessionOptions::default() },
            Request::Speak { id: 2, text: "Привет.".into(), voice: Voice { provider: Provider::OpenAi, ..Default::default() }, priority: nova_voice::Priority::Normal, more: false, sink: nova_voice::Sink::Speakers, ahead: None },
            Request::Stop { id: 2 },
            Request::StoreKey { id: 3, key: Secret("k".into()), of: KeyOf::OpenAi },
            Request::Speak { id: 4, text: "Сейчас".into(), voice: Voice::default(), priority: nova_voice::Priority::Conversation, more: true, sink: nova_voice::Sink::Speakers, ahead: None },
            Request::Append { id: 4, text: " да".into(), more: false },
            Request::Voices { id: 5, voice: Voice { provider: Provider::Xai, ..Default::default() } },
        ]);
        let (messages, log) = serve(input);
        assert_eq!(events_of(&messages, 2), [Event::Speaking, Event::Spoken]);
        assert!(log.contains(&"speak 2 Привет. OpenAi Normal more false".to_string()), "{log:?}");
        assert!(log.contains(&"speak 4 Сейчас Soniox Conversation more true".to_string()), "{log:?}");
        assert!(log.contains(&"append 4  да more false".to_string()), "{log:?}");
        assert!(log.contains(&"voices Xai".to_string()), "{log:?}");
        assert_eq!(events_of(&messages, 5), [Event::Voices(Vec::new())]);
        assert!(log.contains(&"hush 2".to_string()), "the stop goes to speech, not the session: {log:?}");
        assert!(!log.iter().any(|l| l.starts_with("stop")), "the session keeps recording: {log:?}");
        assert!(log.contains(&"Store(Secret(1 bytes)) of openai".to_string()), "{log:?}");
    }

    #[test]
    fn page_jobs_go_to_the_engine_and_a_stop_finds_the_sample_or_the_playback() {
        let input = requests(&[
            Request::Verify { id: 1, voice: Voice { provider: Provider::OpenAi, ..Default::default() } },
            Request::Record { id: 2, path: "/r/s.wav".into(), max_ms: 999_999 },
            Request::Stop { id: 2 },
            Request::Play { id: 3, path: "/r/s.wav".into() },
            Request::Stop { id: 3 },
            Request::Record { id: 4, path: "/r/s.mp3".into(), max_ms: 1000 },
            Request::Clones { id: 5, provider: Provider::Soniox },
            Request::Clone { id: 6, provider: Provider::Soniox, name: "Мой".into(), path: "/r/s.wav".into() },
            Request::Unclone { id: 7, provider: Provider::Soniox, voice: "v-1".into() },
        ]);
        let (messages, log) = serve(input);
        assert_eq!(events_of(&messages, 1), [Event::Verified]);
        assert!(log.contains(&"verify OpenAi".to_string()) && log.contains(&format!("record /r/s.wav {MAX_SAMPLE_MS}")), "held to the longest: {log:?}");
        let sample = log.iter().position(|l| l.starts_with("record")).unwrap();
        assert!(log[sample + 1].starts_with("stop "), "the stop ends the sample: {log:?}");
        let play = log.iter().position(|l| l.starts_with("play")).unwrap();
        assert!(log[play + 1].starts_with("drop "), "the stop silences the playback: {log:?}");
        assert!(matches!(events_of(&messages, 4).as_slice(), [Event::Failed(_)]), "only WAV is written");
        assert_eq!(events_of(&messages, 5), [Event::Clones(Vec::new())]);
        assert!(log.contains(&"clone Soniox Мой /r/s.wav".to_string()) && log.contains(&"unclone Soniox v-1".to_string()), "{log:?}");
        assert_eq!(events_of(&messages, 7), [Event::Done]);
    }

    /// Garbage is skipped; a request whose id can be read is acked and
    /// ended as failed — a speech with a voice provider this service does
    /// not know, an op of a newer NovaOS — so the client neither waits for
    /// it nor takes the service for hung (it stops one that does not ack).
    #[test]
    fn unreadable_requests_are_acked_and_failed_when_their_id_is_known() {
        let mut bytes = b"garbage\n{\"op\":\"reboot\",\"id\":3}\n".to_vec();
        bytes.extend(b"{\"op\":\"speak\",\"id\":8,\"text\":\"Hi\",\"voice\":{\"provider\":\"newvoice\"}}\n");
        bytes.extend(b"{\"op\":\"start\",\"id\":9,\"options\":{\"engine\":\"newear\"}}\n");
        bytes.extend(b"{\"op\":\"store_key\",\"id\":10,\"key\":\"sk\",\"of\":\"newkey\"}\n");
        bytes.extend(b"{\"op\":\"pause\",\"id\":\"eleven\"}\n");
        bytes.extend(encode(&Request::CheckKey { id: 4, of: KeyOf::Soniox }));
        let (messages, log) = serve(Cursor::new(bytes));
        let acks: Vec<u64> = messages.iter().filter_map(|m| if let Message::Ack { id } = m { Some(*id) } else { None }).collect();
        assert_eq!(acks, [3, 8, 9, 10, 4]);
        let failed = Event::Failed(UNREADABLE.into());
        assert_eq!(events_of(&messages, 3), std::slice::from_ref(&failed));
        assert_eq!(events_of(&messages, 8), [failed]);
        assert_eq!(events_of(&messages, 9), [Event::Error(UNREADABLE.into()), Event::Exited]);
        assert_eq!(events_of(&messages, 10), [Event::Error(UNREADABLE.into()), Event::KeyJobDone]);
        assert_eq!(log, ["Check"], "nothing unreadable reaches the engine");
    }

    #[test]
    fn cancel_drops_the_session_without_a_final() {
        let input = requests(&[Request::Start { id: 1, options: SessionOptions::default() }, Request::Cancel { id: 1 }]);
        let (messages, log) = serve(input);
        assert_eq!(events_of(&messages, 1), [Event::Recording, Event::Exited]);
        assert!(log[1].starts_with("drop"), "{log:?}");
    }

    #[test]
    fn a_closed_output_ends_the_loop() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut probe = Probe::default();
        run(requests(&[Request::CheckKey { id: 1, of: KeyOf::Soniox }]), &Output::new(Closed), &mut probe);
        assert!(probe.log.lock().unwrap().is_empty());
    }
}
