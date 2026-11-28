// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dictation: the microphone into a speech recognizer and its words
//! out as [`Event`]s. Which engine hears is the session's choice
//! ([`SessionOptions::engine`]); this module sees only the
//! [`crate::stt::Recognizer`] contract — the engine's key, its connection
//! and its protocol are the adapter's. Here: the microphone started before
//! the network and buffered meanwhile, pauses that close a phrase, the
//! dictionary's rewrite of what was heard, and Stop that keeps the last
//! words. A session runs as a task of the service's runtime ([`crate::rt`]);
//! a conversation's session also runs its echo canceller ([`crate::echo`]),
//! records from the canceller's source, says when a voice begins and
//! ends on it ([`crate::activity`]) and whether it is the user's or the
//! speakers' left in it ([`crate::doubletalk`], against their recording,
//! [`crate::far`]), and tells an engine that can take them what the
//! speakers say ([`crate::said`]); one the user paused dozes instead
//! ([`crate::doze`]). The microphone is the [`Transport`]'s.

use crate::activity::Activity;
use crate::doubletalk::{self, DoubleTalk};
use crate::far::Far;
use crate::said::Said;
use crate::sounded::{Sounded, FIRST_SOUND};
use crate::keyring::KEYRING_SILENT;
use crate::level::{pcm_level, LevelGate, PauseDetector};
use crate::mic::{carry, Mic};
use crate::rt::{emit, emit_error};
use crate::speech::provider::KEY_WAIT;
use crate::stt::{Ear, Hints, Recognizers, Stream, BYTES_PER_SEC};
use crate::transport::Transport;
use nova_voice::{Dictionary, EchoStatus, Event, SessionOptions};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::watch,
    time::{timeout, Instant},
};

/// The engine's handshake (TCP, TLS, WebSocket upgrade and the config).
/// Why: a dictation is a key the user holds now; a handshake that has not
/// finished in 15 s on a working link is a dead route, not a slow one (a
/// handshake carries no work that grows with the dictation). What it cuts:
/// only the connecting — the microphone already runs and its audio is kept
/// ([`PREBUFFER_LIMIT`]). Who sees it: the user, in the orb, as «… не
/// ответил: проверьте сеть»; the next press tries again.
pub(crate) const CONNECT_WAIT: Duration = Duration::from_secs(15);
/// Audio held while the key is read and the engine connects: as long as
/// both may take and a little more, so their own waits decide and say
/// which one failed; the buffer only bounds the memory (2.6 MB).
pub(crate) const PREBUFFER_LIMIT: usize = (KEY_WAIT.as_secs() + CONNECT_WAIT.as_secs() + 5) as usize * BYTES_PER_SEC;
/// The longest dictation into a field. Why: a dictation pinned hands-free
/// and forgotten would stream the room to a paid engine all day. What it
/// cuts: a dictation still recording after 5 hours — what was typed stays,
/// the orb says it stopped and why. A conversation (`utterances`) has no
/// such end: it runs as long as the user keeps it on, and the user turns
/// it off.
pub(crate) const LONGEST: Duration = Duration::from_secs(300 * 60);
/// The last words after Stop. The engine is alive while its socket is
/// (a dropped connection ends the wait at once with its own error); this
/// covers one that stays connected but never answers. Engines answer in
/// well under a second, a long dictation's tail included (the work is the
/// last phrase, not the whole dictation); two minutes is far past a loaded
/// link. What it cuts: a dictation already stopped — committed words were
/// typed as they came; the orb says the last ones did not come.
pub(crate) const FINALIZE_WAIT: Duration = Duration::from_secs(120);

/// The keepalive of a session, as a timer can tick it: a period of zero
/// (a line `keepalive_ms: 0` the wire takes as it is) would panic the
/// timer, and the panic would end the whole service with every speech and
/// session in it; such a session keeps the default period instead.
pub(crate) fn keepalive_every(opts: &SessionOptions) -> tokio::time::Interval {
    let every = if opts.keepalive.is_zero() { SessionOptions::default().keepalive } else { opts.keepalive };
    let mut keepalive = tokio::time::interval_at(Instant::now() + every, every);
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    keepalive
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    Record,
    Stop,
    Cancel,
}

pub struct Session {
    control: watch::Sender<Control>,
}

impl Session {
    /// `echo`: the canceller of a conversation, run alongside and ended with
    /// the session; the microphone is `transport`'s, the engine
    /// `options.engine` of `recognizers`.
    /// `said`: what the speakers say, for a conversation's engine.
    pub fn start(tx: mpsc::Sender<Event>, opts: SessionOptions, echo: Option<crate::echo::Cancelling>, transport: std::sync::Arc<dyn Transport>, recognizers: &Recognizers, said: Said) -> Self {
        let (control, mut rx) = watch::channel(Control::Record);
        let ear = recognizers.get(opts.engine);
        let failed = tx.clone();
        let task = async move {
            // What follows the speakers starts once the plain microphone sounded ([`crate::sounded`]).
            let (sounding, sounded) = crate::sounded::channel();
            let conversation = echo.is_some();
            let (capture, mut echo, cancelled) = match echo {
                Some(c) => {
                    let primer = crate::sounded::prime(transport.microphone(None), sounding, FIRST_SOUND);
                    (c.capture, Some(crate::sounded::primed(primer, c.status.clone(), c.task)), Some(c.status))
                }
                None => {
                    // No canceller: nothing to wait for.
                    sounding.sounded();
                    (None, None, None)
                }
            };
            let ear = match ear {
                Ok(ear) => ear,
                Err(e) => {
                    emit_error(&tx, &e);
                    emit(&tx, Event::Exited);
                    return;
                }
            };
            let microphone = transport.microphone(capture.as_deref());
            // Read at every recording: a word added in Settings counts from the next one.
            let dictionary = Dictionary::load(&Dictionary::path());
            let mut recording = Box::pin(record(rx.clone(), &tx, opts, microphone, ear, dictionary, &said, &*transport, cancelled, sounded));
            loop {
                tokio::select! {
                    result = &mut recording => {
                        if let Err(e) = result { emit_error(&tx, &e); }
                        break;
                    }
                    changed = rx.changed() => {
                        if changed.is_err() || *rx.borrow() == Control::Cancel { break; }
                    }
                    () = async { echo.as_mut().unwrap().await }, if echo.is_some() => echo = None,
                }
            }
            // A conversation's headset keeps its profile for a moment ([`crate::linger`]):
            // its holder is started before its own recording goes.
            let held = conversation.then(|| crate::linger::start(&*transport)).flatten();
            // Dropping record closes its stream and kills its microphone child;
            // dropping the canceller's task kills its helper.
            drop(recording);
            drop(echo);
            emit(&tx, Event::Exited);
            if let Some(held) = held {
                crate::linger::run(held, crate::linger::HOLD).await;
            }
        };
        if let Err(e) = crate::rt::spawn(task) {
            emit_error(&failed, e);
            emit(&failed, Event::Exited);
        }
        Self { control }
    }

    pub fn stop(&self) {
        let _ = self.control.send(Control::Stop);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Cancel);
    }
}

/// Reads the engine's key and opens its stream while the microphone already runs.
#[allow(clippy::too_many_arguments)] // the session's parts, each passed once from `Session::start`
async fn record(
    mut control: watch::Receiver<Control>,
    tx: &mpsc::Sender<Event>,
    opts: SessionOptions,
    microphone: Command,
    ear: Ear,
    dictionary: Dictionary,
    said: &Said,
    transport: &dyn Transport,
    echo: Option<EchoTold>,
    sounded: Sounded,
) -> Result<(), String> {
    if opts.wake {
        // A paused conversation: the engine hears only a voice.
        let open = crate::doze::open(ear, dictionary.clone());
        return crate::doze::doze(&mut control, tx, microphone, &opts, &dictionary, crate::doze::Ears::new(open)).await;
    }
    let key_read = AtomicBool::new(false);
    let who = ear.recognizer.caps().name;
    let hints = Hints { dictionary: dictionary.clone(), agent_text: opts.utterances };
    let connect = async {
        let key = ear.key().await?;
        key_read.store(true, Ordering::Relaxed);
        timeout(CONNECT_WAIT, ear.recognizer.open(key, hints)).await.map_err(|_| format!("{who} не ответил: проверьте сеть"))?
    };
    let heard = Heard { who, dictionary: &dictionary, said: Some(said), transport: Some(transport), echo: echo.as_ref(), sounded: Some(&sounded) };
    record_with(&mut control, tx, microphone, connect, opts, &key_read, heard).await
}

/// Whether a session's canceller takes the speakers out of its microphone
/// ([`crate::echo::Cancelling::status`]).
type EchoTold = watch::Receiver<Option<EchoStatus>>;

/// Who hears, the words to write as the user spells them, what the
/// speakers say (a conversation's engine is told), where they can be
/// recorded (a conversation tells the user's voice from them by it) and
/// whether a canceller takes them out of the microphone (`None`: none runs).
#[derive(Clone, Copy)]
struct Heard<'a> {
    who: &'static str,
    dictionary: &'a Dictionary,
    said: Option<&'a Said>,
    transport: Option<&'a dyn Transport>,
    echo: Option<&'a EchoTold>,
    /// A conversation's speakers' recording waits for the microphone's
    /// first sound ([`crate::sounded`]).
    sounded: Option<&'a Sounded>,
}

/// Starts the microphone first and buffers it while `connect` runs, so speech
/// during the key lookup and handshake is not lost. Stop during `connect` still
/// delivers that audio; Cancel returns at once and drops (kills) the microphone.
/// `key_read`: `connect` has the key and is on the network now.
async fn record_with<F>(control: &mut watch::Receiver<Control>, tx: &mpsc::Sender<Event>, capture: Command, connect: F, opts: SessionOptions, key_read: &AtomicBool, heard: Heard<'_>) -> Result<(), String>
where
    F: std::future::Future<Output = Result<Box<dyn Stream>, String>>,
{
    if *control.borrow() != Control::Record {
        return Ok(());
    }
    let mut mic = Mic::start(capture)?;
    let mut early = Vec::new();
    let mut chunk = [0u8; 3200];
    tokio::pin!(connect);
    let stream = loop {
        tokio::select! {
            stream = &mut connect => break stream?,
            changed = control.changed() => {
                if changed.is_err() || *control.borrow() == Control::Cancel { return Ok(()); }
                if *control.borrow() == Control::Stop { mic.stop().await; }
            }
            result = mic.audio.read(&mut chunk), if !mic.stopped => {
                let n = result.map_err(|_| "Запись прервана: проверьте микрофон".to_string())?;
                if n == 0 { return Err("Микрофон отключён или недоступен".into()); }
                early.extend_from_slice(&chunk[..n]);
                if early.len() > PREBUFFER_LIMIT {
                    // `connect` reads the key first: name the stage it is stuck in.
                    let seconds = PREBUFFER_LIMIT / BYTES_PER_SEC;
                    if !key_read.load(Ordering::Relaxed) {
                        tracing::warn!(seconds, "vox: no key from the keyring within the buffered audio");
                        return Err(KEYRING_SILENT.into());
                    }
                    tracing::warn!(seconds, who = heard.who, "vox: no connection within the buffered audio");
                    return Err(format!("{} не ответил: проверьте сеть", heard.who));
                }
            }
        }
    };
    // Cancel may arrive in the same tick as the stream; Stop is handled in deliver.
    if *control.borrow() == Control::Cancel {
        return Ok(());
    }
    deliver(stream, control, tx, mic, early, opts, heard).await
}

pub(crate) async fn send_audio(stream: &mut dyn Stream, pause: &mut PauseDetector, pcm: &[u8]) -> Result<(), String> {
    stream.audio(pcm).await?;
    if pause.on_chunk(pcm, Instant::now()) {
        stream.finalize().await?;
        tracing::debug!("vox: finalize after a pause");
    }
    Ok(())
}

/// Sends the pre-connect audio, then live audio, every piece whole 16-bit
/// samples; turns what the engine hears into events until it finishes.
async fn deliver(mut stream: Box<dyn Stream>, control: &mut watch::Receiver<Control>, tx: &mpsc::Sender<Event>, mut mic: Mic, early: Vec<u8>, opts: SessionOptions, heard: Heard<'_>) -> Result<(), String> {
    let Heard { who, dictionary, said, transport, echo, sounded } = heard;
    // While the engine takes them, the speakers' words come here as they sound.
    let (_listening, mut agent) = match said.filter(|_| stream.hears_agent()).map(Said::listen) {
        Some((listening, agent)) => (Some(listening), Some(agent)),
        None => (None, None),
    };
    let mut pause = PauseDetector::new(opts.pause_after, opts.quiet_peak);
    let mut buffer = [0u8; 3200];
    let whole = early.len() & !1;
    for pcm in early[..whole].chunks(buffer.len()) {
        send_audio(&mut *stream, &mut pause, pcm).await?;
    }
    buffer[..early.len() - whole].copy_from_slice(&early[whole..]);
    let mut held = early.len() - whole;
    drop(early);
    let mut words = crate::words::Words::new(dictionary, opts.utterances, who);
    // A conversation's level is told when it moves (#1398); a dictation's, as the orb draws it.
    let mut levels = if opts.utterances { LevelGate::talk() } else { LevelGate::dictation() };
    // Only a conversation stops its speech by the user's voice, told from
    // the speakers' by their recording.
    let mut activity = opts.utterances.then(Activity::default);
    // The speakers' recording follows their monitor: it starts once the microphone sounded ([`crate::sounded`]).
    let (mut far, mut doubletalk): (Option<Far>, Option<DoubleTalk>) = (None, None);
    let mut far_due = transport.filter(|_| opts.utterances).map(|transport| {
        let sounded = sounded.cloned();
        Box::pin(async move {
            if let Some(sounded) = sounded {
                sounded.wait(FIRST_SOUND).await;
            }
            transport
        })
    });
    let mut echo = echo.cloned();
    let mut frames = Vec::with_capacity(16);
    let mut finalizing = false;
    // A conversation runs until the user ends it; a dictation, at most [`LONGEST`].
    let mut deadline = (!opts.utterances).then(|| Instant::now() + LONGEST);
    let mut keepalive = keepalive_every(&opts);
    // A microphone on that gives no sound is said in the journal.
    let mut deaf = crate::deaf::Deaf::new(Instant::now());
    emit(tx, Event::Recording);
    loop {
        if !finalizing && *control.borrow_and_update() == Control::Stop {
            // Send everything captured up to the end of capture before
            // closing the audio stream.
            mic.stop().await;
            loop {
                let n = mic.read_rest(&mut buffer[held..]).await?;
                if n == 0 {
                    break;
                }
                let whole = (held + n) & !1;
                if whole > 0 {
                    stream.audio(&buffer[..whole]).await?;
                }
                held = carry(&mut buffer, held + n);
            }
            stream.finish().await?;
            emit(tx, Event::Finalizing);
            finalizing = true;
            deadline = Some(Instant::now() + FINALIZE_WAIT);
        }
        tokio::select! {
            biased;
            changed = control.changed(), if !finalizing => {
                if changed.is_err() || *control.borrow() == Control::Cancel { return Ok(()); }
            }
            _ = async { tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)).await }, if deadline.is_some() => return Err(if finalizing { format!("{who} не прислал последние слова за 2 минуты") } else { "Диктовка шла дольше 5 часов и остановлена".into() }),
            _ = keepalive.tick(), if !finalizing => {
                deaf.tick(Instant::now());
                stream.keepalive().await?;
            }
            transport = async { far_due.as_mut().expect("guarded").await }, if far_due.is_some() => {
                far_due = None;
                far = Far::start(transport);
                doubletalk = far.as_ref().map(|_| DoubleTalk::default());
                if let Some(dt) = doubletalk.as_mut() {
                    canceller_heard(dt, echo.as_mut());
                }
            }
            fed = async {
                let (audio, moved) = far.as_mut().expect("guarded").next().await?;
                let dt = doubletalk.as_mut().expect("with far");
                if moved {
                    dt.output_changed();
                }
                dt.far(audio, std::time::Instant::now());
                Some(dt.judge(std::time::Instant::now()))
            }, if far.is_some() && !finalizing => match fed {
                Some(turn) => near(tx, doubletalk.as_ref(), turn),
                None => {
                    // Its voice cannot end by itself any more.
                    if doubletalk.as_ref().is_some_and(DoubleTalk::near) {
                        near(tx, doubletalk.as_ref(), Some(false));
                    }
                    (far, doubletalk) = (None, None);
                }
            },
            changed = async { echo.as_mut().expect("guarded").changed().await }, if echo.is_some() && doubletalk.is_some() => match changed {
                Ok(()) => canceller_heard(doubletalk.as_mut().expect("guarded"), echo.as_mut()),
                // The canceller's run is over: what it said last stays.
                Err(_) => echo = None,
            },
            Some(said) = async { agent.as_mut().expect("guarded").recv().await }, if agent.is_some() && !finalizing => {
                stream.agent_text(&said.text, said.end).await?;
            }
            said = stream.next() => {
                if words.told(tx, &said?, finalizing)? {
                    return Ok(());
                }
            }
            result = mic.audio.read(&mut buffer[held..]), if !finalizing => {
                let n = result.map_err(|_| "Запись прервана: проверьте микрофон".to_string())?;
                if n == 0 { return Err("Микрофон отключён или недоступен".into()); }
                let whole = (held + n) & !1;
                if whole > 0 {
                    deaf.read(&buffer[..whole], Instant::now());
                    if let Some(level) = levels.feed(pcm_level(&buffer[..whole]), Instant::now()) {
                        emit(tx, Event::Level(level));
                    }
                    let voice = activity.as_mut().and_then(|a| a.feed_each(&buffer[..whole], |frame, voiced| frames.push((doubletalk::power(frame), voiced))));
                    let turn = doubletalk.as_mut().and_then(|dt| {
                        let now = std::time::Instant::now();
                        dt.mic(&frames, now);
                        dt.judge(now)
                    });
                    frames.clear();
                    if let Some(voice) = voice {
                        // How loud, and against the speakers: why it was the user's or not.
                        let r = doubletalk.as_ref().and_then(|dt| dt.last);
                        let (mic, far, coupling, over) = r.map_or((None, None, None, None), |r| (Some(r.mic), Some(r.far), Some(r.coupling), Some(r.over)));
                        tracing::info!(voice, level = pcm_level(&buffer[..whole]), ?mic, ?far, ?coupling, ?over, "vox: a voice on the microphone");
                        emit(tx, Event::Voice(voice));
                    }
                    near(tx, doubletalk.as_ref(), turn);
                    send_audio(&mut *stream, &mut pause, &buffer[..whole]).await?;
                }
                held = carry(&mut buffer, held + n);
            }
        }
    }
}

/// Tells the double-talk detector when no canceller is before the
/// microphone (`echo`: none runs, or it says so): it hears the speakers raw.
fn canceller_heard(dt: &mut DoubleTalk, echo: Option<&mut EchoTold>) {
    let status = echo.map_or(Some(EchoStatus::TextOnly), |told| *told.borrow_and_update());
    if status == Some(EchoStatus::TextOnly) {
        tracing::info!("vox: no canceller before the microphone, the speakers are told apart as the room carries them");
        dt.uncancelled();
    }
}

/// The user's voice over the speakers began or ended (`turn`): said, and
/// in the journal with the frame most over what the speakers leave.
fn near(tx: &mpsc::Sender<Event>, doubletalk: Option<&DoubleTalk>, turn: Option<bool>) {
    let Some(near) = turn else { return };
    let peak = doubletalk.and_then(|dt| dt.peak);
    // How the microphone followed the speakers' loudness when it began: near 1, most likely their echo.
    let follow = doubletalk.and_then(|dt| dt.follow).filter(|_| near);
    tracing::info!(near, mic = ?peak.map(|p| p.mic), far = ?peak.map(|p| p.far), coupling = ?peak.map(|p| p.coupling), over = ?peak.map(|p| p.over),
        margin = doubletalk::MARGIN, follows_speakers = ?follow.map(|f| (f.likeness * 100.0).round() / 100.0),
        follow_lag_ms = ?follow.map(|f| f.lag.as_millis()), follow_frames = ?follow.map(|f| f.frames), "vox: the user's voice over the speakers");
    emit(tx, Event::Near(near));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::{
        fake::{self, Far, Sent},
        Heard as Said, Recognizers,
    };
    use nova_voice::{Echo, SttEngine};
    use std::sync::Arc;

    /// `connect` has the key (the network is what is waited for), or not yet.
    static KEY_IS_READ: AtomicBool = AtomicBool::new(true);
    static KEY_UNREAD: AtomicBool = AtomicBool::new(false);
    static NO_WORDS: std::sync::LazyLock<Dictionary> = std::sync::LazyLock::new(Dictionary::default);

    fn heard() -> Heard<'static> {
        Heard { who: "Soniox", dictionary: &NO_WORDS, said: None, transport: None, echo: None, sounded: None }
    }

    /// The dictation on a fake engine's stream that is already open.
    async fn run(stream: Box<dyn Stream>, control: &mut watch::Receiver<Control>, tx: &mpsc::Sender<Event>, capture: Command, opts: SessionOptions) -> Result<(), String> {
        record_with(control, tx, capture, async { Ok(stream) }, opts, &KEY_IS_READ, heard()).await
    }

    fn sh(script: &str) -> Command {
        let mut capture = Command::new("sh");
        capture.args(["-c", script]);
        capture
    }

    fn silent() -> Command {
        sh("exec sleep 60")
    }

    /// A microphone that sounded already: nothing waits.
    fn sound() -> Sounded {
        let (sounding, sounded) = crate::sounded::channel();
        sounding.sounded();
        sounded
    }

    fn kind(event: &Event) -> &'static str {
        match event {
            Event::Recording => "recording",
            Event::Finalizing => "finalizing",
            Event::Final(_) => "final",
            Event::Level(_) => "level",
            Event::Hypothesis { .. } => "hypothesis",
            Event::Exited => "exited",
            Event::Error(_) => "error",
            _ => "other",
        }
    }

    fn finals(events: &[Event]) -> Vec<String> {
        events.iter().filter_map(|e| if let Event::Final(t) = e { Some(t.clone()) } else { None }).collect()
    }

    fn finished(words: &str) -> Said {
        Said { finished: true, ..Said::says(words, "") }
    }

    /// The first audio the engine gets.
    async fn first_audio(far: &mut Far) -> Vec<u8> {
        loop {
            if let Sent::Audio(pcm) = far.sent.recv().await.unwrap() {
                return pcm;
            }
        }
    }

    /// A guard against a hang, not a pace: what the tests wait for comes in
    /// milliseconds on a quiet machine, and a loaded one starts a capture
    /// process in seconds (#1212: 500 ms ran out under load).
    const WAIT: Duration = Duration::from_secs(60);

    #[tokio::test(flavor = "current_thread")]
    async fn audio_stop_and_final_transcript_round_trip() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let engine = async move {
            assert_eq!(first_audio(&mut far).await, [1, 0, 2, 0]);
            far.say(Said::says("Привет", " wrong"));
            control.send(Control::Stop).unwrap();
            far.until_finish().await;
            far.say(finished("!"));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, sh("printf '\\001\\000\\002\\000'; exec sleep 60"), SessionOptions::default()), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        let events: Vec<_> = events.try_iter().collect();
        let kinds: Vec<_> = events.iter().map(kind).filter(|k| *k != "level" && *k != "hypothesis").collect();
        assert_eq!(kinds, ["recording", "finalizing", "final"]);
        assert_eq!(finals(&events), ["Привет!"]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn cancellation_interrupts_recording() {
        let (stream, _far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let cancel = async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            control.send(Control::Cancel).unwrap();
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, silent(), SessionOptions::default()), cancel);
            result.unwrap();
        })
        .await
        .unwrap();
        // Cancel ends silently: no final text and no error reach the compositor.
        assert!(!events.try_iter().any(|e| matches!(e, Event::Final(_) | Event::Error(_))));
    }

    /// A session whose options say `keepalive_ms: 0` records as any other:
    /// the zero period no longer panics the timer and with it the service.
    #[tokio::test(flavor = "current_thread")]
    async fn a_zero_keepalive_does_not_panic_the_session() {
        let opts: SessionOptions = serde_json::from_str(r#"{"pause_after_ms":null,"keepalive_ms":0,"quiet_peak":600}"#).unwrap();
        assert_eq!(opts.keepalive, Duration::ZERO, "the wire takes it as it is");
        let (stream, _far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, _events) = mpsc::channel();
        let cancel = async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            control.send(Control::Cancel).unwrap();
        };
        let run = tokio::spawn(async move {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, silent(), opts), cancel);
            result
        });
        assert!(timeout(WAIT, run).await.unwrap().is_ok(), "the session task panicked");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn hypotheses_follow_what_changed() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let engine = async move {
            far.say(Said::says("", "Привет"));
            far.say(Said::says("Привет", " ми"));
            // Nothing changed: same committed part, same tail -> no event.
            far.say(Said::says("", " ми"));
            control.send(Control::Stop).unwrap();
            far.until_finish().await;
            far.say(Said { finished: true, ..Said::says("", " ми") });
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, silent(), SessionOptions::default()), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        let events: Vec<_> = events.try_iter().collect();
        let hypotheses: Vec<(String, String)> = events.iter().filter_map(|e| if let Event::Hypothesis { final_text, tail } = e { Some((final_text.clone(), tail.clone())) } else { None }).collect();
        assert_eq!(hypotheses, [(String::new(), "Привет".to_owned()), ("Привет".to_owned(), " ми".to_owned())]);
        assert_eq!(finals(&events), ["Привет"]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn final_text_keeps_trailing_space() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let engine = async move {
            far.say(Said::says("Привет, мир. ", ""));
            control.send(Control::Stop).unwrap();
            far.until_finish().await;
            far.say(finished(""));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, silent(), SessionOptions::default()), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        assert_eq!(finals(&events.try_iter().collect::<Vec<_>>()), ["Привет, мир. "]);
    }

    #[test]
    fn session_demo0004() {
        let opts = SessionOptions::default();
        assert_eq!(opts.pause_after, Some(Duration::from_secs(5)));
        assert_eq!(opts.keepalive, Duration::from_secs(10));
        assert_eq!(opts.quiet_peak, 600);
        assert_eq!(opts.engine, SttEngine::Soniox);
    }

    /// Paused time: hours pass at once, nothing waits for real.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn only_a_dictation_has_a_longest_a_conversation_runs_on() {
        let (stream, _far) = fake::pair();
        let (_control, mut rx) = watch::channel(Control::Record);
        let (tx, _events) = mpsc::channel();
        let result = run(stream, &mut rx, &tx, silent(), SessionOptions::default()).await;
        assert_eq!(result.unwrap_err(), "Диктовка шла дольше 5 часов и остановлена");
        let (stream, _far) = fake::pair();
        let talk = SessionOptions { utterances: true, ..SessionOptions::default() };
        let still = timeout(LONGEST * 2, run(stream, &mut rx, &tx, silent(), talk)).await;
        assert!(still.is_err(), "a conversation goes on past the dictation's longest");
    }

    #[test]
    fn the_buffer_outlasts_the_waits_it_covers() {
        // The keyring's minute and the handshake decide; the buffer is a backstop.
        assert!(PREBUFFER_LIMIT / BYTES_PER_SEC > (KEY_WAIT + CONNECT_WAIT).as_secs() as usize);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn keepalive_goes_while_silent() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let opts = SessionOptions { pause_after: Some(Duration::from_millis(30)), keepalive: Duration::from_millis(20), utterances: false, echo: Echo::Off, ..SessionOptions::default() };
        let engine = async move {
            for _ in 0..3 {
                assert_eq!(far.sent.recv().await.unwrap(), Sent::Keepalive, "no audio was captured");
            }
            control.send(Control::Stop).unwrap();
            let (audio, other) = far.until_finish().await;
            // Silence without speech never finalizes.
            assert!(audio.is_empty() && other.iter().all(|s| *s == Sent::Keepalive), "{other:?}");
            far.say(finished(""));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, silent(), opts), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        assert_eq!(finals(&events.try_iter().collect::<Vec<_>>()), [""]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_conversation_tells_its_engine_what_the_speakers_say_while_it_runs() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, _events) = mpsc::channel();
        let said = crate::said::Said::default();
        let opts = SessionOptions { utterances: true, ..SessionOptions::default() };
        let heard = Heard { said: Some(&said), ..heard() };
        let speakers = said.clone();
        let engine = async move {
            first_audio(&mut far).await;
            let mut piece = speakers.follow(crate::said::Script::new("Сейчас посмотрю.")).expect("the session listens");
            piece.given(Duration::from_secs(2));
            piece.sounds();
            piece.heard();
            let mut told = Vec::new();
            while !told.last().is_some_and(|(_, end): &(String, bool)| *end) {
                if let Sent::Agent(text, end) = far.sent.recv().await.unwrap() {
                    told.push((text, end));
                }
            }
            assert_eq!(told.iter().map(|(t, _)| t.as_str()).collect::<String>(), "Сейчас посмотрю.");
            control.send(Control::Stop).unwrap();
            far.until_finish().await;
            far.say(finished(""));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(record_with(&mut rx, &tx, sh("printf '\\001\\000\\002\\000'; exec sleep 60"), async { Ok(stream) }, opts, &KEY_IS_READ, heard), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        assert!(said.follow(crate::said::Script::new("потом")).is_none(), "the session over, nothing is followed");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_pause_finalizes_once_and_the_session_goes_on() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        // One loud sample pair (4096), then a steady trickle of silent chunks.
        let capture = sh("printf '\\000\\020\\000\\020'; while :; do head -c 320 /dev/zero; sleep 0.01; done");
        let opts = SessionOptions { pause_after: Some(Duration::from_millis(60)), utterances: true, ..SessionOptions::default() };
        let engine = async move {
            loop {
                match far.sent.recv().await.unwrap() {
                    Sent::Finalize => break,
                    Sent::Audio(_) | Sent::Keepalive | Sent::Agent(..) => {}
                    Sent::Finish => panic!("finished before the pause"),
                }
            }
            far.say(Said { phrase_end: true, ..Said::says("Привет", "") });
            // Audio keeps flowing, with no second finalize during continued
            // silence: several chunks and more than twice the pause.
            let (mut audio_after, since) = (0, Instant::now());
            while audio_after < 5 || since.elapsed() < Duration::from_millis(150) {
                match far.sent.recv().await.unwrap() {
                    Sent::Audio(_) => audio_after += 1,
                    Sent::Finalize => panic!("finalize is sent once per pause"),
                    _ => {}
                }
            }
            control.send(Control::Stop).unwrap();
            let (_, other) = far.until_finish().await;
            assert!(!other.contains(&Sent::Finalize), "{other:?}");
            far.say(finished(" мир"));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, capture, opts), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        let events: Vec<_> = events.try_iter().collect();
        assert!(!events.iter().any(|e| matches!(e, Event::Error(_))));
        // A conversation's text starts again after each phrase: its end holds what came after the last.
        assert_eq!(finals(&events), [" мир"]);
        // The pause closed a phrase; the words after it end with the session, not as an utterance.
        let phrases: Vec<_> = events.iter().filter_map(|e| if let Event::Utterance(p) = e { Some(p.as_str()) } else { None }).collect();
        assert_eq!(phrases, ["Привет"]);
    }

    /// The double-talk detector knows when no canceller is before the
    /// microphone: none runs, or the one that runs says it cannot.
    #[test]
    fn the_double_talk_detector_is_told_when_nothing_cancels_the_echo() {
        let coupling = |echo: Option<EchoStatus>, runs: bool| {
            let (told, mut status) = watch::channel(echo);
            let mut dt = DoubleTalk::default();
            canceller_heard(&mut dt, runs.then_some(&mut status));
            drop(told);
            let now = std::time::Instant::now();
            dt.mic(&[(1e-6, false)], now);
            dt.judge(now + Duration::from_secs(1));
            dt.last.expect("judged").coupling
        };
        let (cancelled, raw) = (coupling(Some(EchoStatus::Cancelled), true), coupling(None, false));
        assert!(raw > cancelled + 20.0, "{raw} against {cancelled}");
        assert_eq!(coupling(Some(EchoStatus::TextOnly), true), raw);
        assert_eq!(coupling(None, true), cancelled, "not known yet: a canceller that starts");
    }

    /// Hours of a conversation: each hypothesis carries only the phrase being
    /// heard, not the whole session's text, and the text starts again after
    /// each phrase (said by an empty one after the utterance). A dictation
    /// keeps its whole text.
    #[tokio::test(flavor = "current_thread")]
    async fn a_conversation_s_hypotheses_hold_only_the_phrase_being_heard() {
        for utterances in [true, false] {
            let (stream, mut far) = fake::pair();
            let (control, mut rx) = watch::channel(Control::Record);
            let (tx, events) = mpsc::channel();
            let engine = async move {
                far.say(Said { phrase_end: true, ..Said::says("Который час?", " По") });
                far.say(Said::says(" Пока", " не"));
                control.send(Control::Stop).unwrap();
                far.until_finish().await;
                far.say(finished(" нужно."));
            };
            let opts = SessionOptions { utterances, ..SessionOptions::default() };
            timeout(WAIT, async {
                let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, silent(), opts), engine);
                result.unwrap();
            })
            .await
            .unwrap();
            let said: Vec<String> = events
                .try_iter()
                .filter_map(|e| match e {
                    Event::Hypothesis { final_text, tail } => Some(format!("{final_text}|{tail}")),
                    Event::Utterance(phrase) => Some(format!("utterance {phrase}")),
                    Event::Final(text) => Some(format!("final {text}")),
                    _ => None,
                })
                .collect();
            if utterances {
                assert_eq!(said, ["Который час?| По", "utterance Который час?", "| По", " Пока| не", " Пока нужно.|", "final  Пока нужно."]);
            } else {
                assert_eq!(said, ["Который час?| По", "Который час? Пока| не", "Который час? Пока нужно.|", "final Который час? Пока нужно."]);
            }
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn nothing_goes_after_finish() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        // Loud audio right before Stop: a pause would be due soon after it.
        let opts = SessionOptions { pause_after: Some(Duration::from_millis(30)), keepalive: Duration::from_millis(20), ..SessionOptions::default() };
        let engine = async move {
            first_audio(&mut far).await;
            control.send(Control::Stop).unwrap();
            far.until_finish().await;
            // Several keepalive intervals and more than the pause: nothing may follow.
            let after = timeout(Duration::from_millis(150), far.sent.recv()).await;
            assert!(after.is_err(), "sent after finish: {:?}", after.ok());
            far.say(finished("Да"));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, sh("printf '\\000\\020\\000\\020'; exec sleep 60"), opts), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        assert_eq!(finals(&events.try_iter().collect::<Vec<_>>()), ["Да"]);
    }

    // ---- The microphone before the network, Stop before connect ----

    /// A connect step that never finishes (network hangs).
    fn never_connects() -> impl std::future::Future<Output = Result<Box<dyn Stream>, String>> {
        std::future::pending()
    }

    /// Unique scratch path for flags written by the fake capture.
    fn scratch(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("nova-voice-t10-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// Counts WARN events on this thread (no tracing-subscriber dev-dependency).
    struct WarnCounter(Arc<std::sync::atomic::AtomicUsize>);
    impl tracing::Subscriber for WarnCounter {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            if *event.metadata().level() == tracing::Level::WARN {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[tokio::test(flavor = "current_thread")]
    async fn audio_before_connect_goes_first_in_order() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let drained = scratch("drained");
        // 200 KB before connect is more than a pipe holds (64 KB): the flag file
        // appears only if the recorder reads the microphone while still connecting.
        let mut capture = sh("printf '\\001\\000\\002\\000'; head -c 200000 /dev/zero; touch \"$1\"; sleep 0.3; printf '\\003\\000\\004\\000'; exec sleep 60");
        capture.args(["sh", drained.to_str().unwrap()]);
        let flag = drained.clone();
        let connect = async move {
            // The microphone must already be running and drained into the buffer.
            for _ in 0..200 {
                if flag.exists() {
                    return Ok(stream);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err("test: microphone was not read before connect finished".to_string())
        };
        let engine = async move {
            let mut audio = Vec::new();
            while audio.len() < 200_008 {
                if let Sent::Audio(pcm) = far.sent.recv().await.unwrap() {
                    audio.extend(pcm);
                }
            }
            control.send(Control::Stop).unwrap();
            audio.extend(far.until_finish().await.0);
            assert_eq!(audio.len(), 200_008);
            assert_eq!(audio[..4], [1, 0, 2, 0]);
            assert!(audio[4..200_004].iter().all(|b| *b == 0));
            assert_eq!(audio[200_004..], [3, 0, 4, 0]);
            far.say(finished("Да"));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(record_with(&mut rx, &tx, capture, connect, SessionOptions::default(), &KEY_IS_READ, heard()), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        let _ = std::fs::remove_file(&drained);
        let events: Vec<_> = events.try_iter().collect();
        assert!(!events.iter().any(|e| matches!(e, Event::Error(_))));
        assert_eq!(finals(&events), ["Да"]);
    }

    /// More audio than the buffer holds, at once.
    fn flood() -> Command {
        sh(&format!("head -c {} /dev/zero; exec sleep 60", PREBUFFER_LIMIT + 64_000))
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_full_buffer_while_connecting_blames_the_network() {
        let warns = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let _guard = tracing::subscriber::set_default(WarnCounter(warns.clone()));
        let (_control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        // The limit is bytes of audio, not wall-clock time: it arrives at once.
        let result = timeout(WAIT, record_with(&mut rx, &tx, flood(), never_connects(), SessionOptions::default(), &KEY_IS_READ, heard())).await.expect("buffer overflow must end the wait for the network");
        assert_eq!(result.unwrap_err(), "Soniox не ответил: проверьте сеть");
        assert!(warns.load(Ordering::SeqCst) > 0, "the technical cause must be logged at warn");
        assert!(!events.try_iter().any(|e| matches!(e, Event::Final(_))));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_full_buffer_while_the_key_is_unread_blames_the_keyring() {
        let (_control, mut rx) = watch::channel(Control::Record);
        let (tx, _events) = mpsc::channel();
        let result = timeout(WAIT, record_with(&mut rx, &tx, flood(), never_connects(), SessionOptions::default(), &KEY_UNREAD, heard())).await.expect("buffer overflow must end the wait for the key");
        assert_eq!(result.unwrap_err(), "Связка ключей не ответила");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn stop_before_connect_still_delivers_final() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let (gate, gate_rx) = tokio::sync::oneshot::channel::<Box<dyn Stream>>();
        let connect = async move { gate_rx.await.map_err(|_| "test: connect gate dropped".to_string()) };
        let driver = async move {
            // The user releases the key while the key lookup / connect is still going.
            tokio::time::sleep(Duration::from_millis(100)).await;
            control.send(Control::Stop).unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(gate.send(stream).is_ok(), "session gave up before the stream was ready");
            let (audio, _) = far.until_finish().await;
            assert_eq!(audio, [1, 0, 2, 0], "audio captured before Stop must reach the engine");
            far.say(finished("Да, отправляй"));
            control
        };
        timeout(WAIT, async {
            let (result, _control) = tokio::join!(record_with(&mut rx, &tx, sh("printf '\\001\\000\\002\\000'; exec sleep 60"), connect, SessionOptions::default(), &KEY_IS_READ, heard()), driver);
            result.unwrap();
        })
        .await
        .unwrap();
        let events: Vec<_> = events.try_iter().collect();
        assert!(!events.iter().any(|e| matches!(e, Event::Error(_))));
        assert_eq!(finals(&events), ["Да, отправляй"], "exactly one Final, with the text");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn connect_failure_after_stop_reports_error() {
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let connect = async {
            tokio::time::sleep(Duration::from_millis(80)).await;
            Err::<Box<dyn Stream>, _>("Не удалось подключиться к Soniox: проверьте ключ и сеть".to_string())
        };
        let driver = async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            control.send(Control::Stop).unwrap();
            control
        };
        let (result, _control) = timeout(WAIT, async { tokio::join!(record_with(&mut rx, &tx, sh("printf '\\001\\000'; exec sleep 60"), connect, SessionOptions::default(), &KEY_IS_READ, heard()), driver) }).await.unwrap();
        // Stop must not hide a failed connection behind an empty "nothing heard".
        assert_eq!(result.unwrap_err(), "Не удалось подключиться к Soniox: проверьте ключ и сеть");
        assert!(!events.try_iter().any(|e| matches!(e, Event::Final(_))));
    }

    /// The network never answers (`never_connects`): a Cancel that waited
    /// for it would never end, so ending at all is the proof, not how soon.
    #[tokio::test(flavor = "current_thread")]
    async fn cancel_before_connect_is_immediate() {
        use std::os::fd::{FromRawFd, OwnedFd};
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        // The capture says its pid through a pipe once it runs: Cancel goes
        // then, not after a guess of how long a process takes to start.
        let started = scratch("cancel-pid");
        let path = std::ffi::CString::new(started.to_str().unwrap()).unwrap();
        // SAFETY: a valid C string; the fifo is this test's scratch file.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0, "mkfifo: {}", std::io::Error::last_os_error());
        let mut capture = sh("echo $$ > \"$1\"; printf '\\001\\000'; exec sleep 60");
        capture.args(["sh", started.to_str().unwrap()]);
        let driver = async {
            // Read and write: no end of file before the capture opens it.
            let pipe = tokio::net::unix::pipe::OpenOptions::new().read_write(true).open_receiver(&started).unwrap();
            let mut line = String::new();
            tokio::io::AsyncBufReadExt::read_line(&mut tokio::io::BufReader::new(pipe), &mut line).await.unwrap();
            let pid: libc::pid_t = line.trim().parse().unwrap();
            // Its exit is told by a pidfd, taken while it surely runs.
            // SAFETY: pidfd_open takes a pid and flags and returns a new fd or -1.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
            assert!(fd >= 0, "pidfd_open {pid}: {}", std::io::Error::last_os_error());
            // SAFETY: the fd was just opened and is owned here alone, so it
            // stays open and the same while the AsyncFd holds it.
            let exited = unsafe { tokio::io::unix::AsyncFd::register(OwnedFd::from_raw_fd(fd as i32)) }.unwrap();
            control.send(Control::Cancel).unwrap();
            (control, pid, exited)
        };
        let (result, (_control, pid, exited)) = timeout(WAIT, async { tokio::join!(record_with(&mut rx, &tx, capture, never_connects(), SessionOptions::default(), &KEY_IS_READ, heard()), driver) }).await.expect("Cancel must not wait for the network");
        let _ = std::fs::remove_file(&started);
        assert_eq!(result, Ok(()));
        // Cancel ends silently: no empty Final ("nothing heard"), no error.
        assert!(!events.try_iter().any(|e| matches!(e, Event::Final(_) | Event::Error(_))));
        // The microphone is released: the capture process ends (a pidfd
        // reads ready once its process has exited).
        let ended = timeout(WAIT, exited.readable()).await;
        assert!(ended.is_ok(), "microphone process {pid} still running after Cancel");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn odd_reads_carry_leftover_byte_into_whole_samples() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        // A loud sample 0x1000 split across two reads: one byte, then the rest.
        // With the leftover byte carried, the detector sees two loud samples and
        // finalizes after the pause; read as-is it sees [0x10,0x00] = 16, quiet.
        let capture = sh("printf '\\000'; sleep 0.05; printf '\\020\\000\\020'; while :; do head -c 320 /dev/zero; sleep 0.01; done");
        let opts = SessionOptions { pause_after: Some(Duration::from_millis(60)), ..SessionOptions::default() };
        let engine = async move {
            let mut audio = Vec::new();
            loop {
                match far.sent.recv().await.unwrap() {
                    Sent::Audio(pcm) => audio.extend(pcm),
                    Sent::Finalize => break,
                    other => panic!("unexpected: {other:?}"),
                }
            }
            assert_eq!(audio[..4], [0, 0x10, 0, 0x10]);
            control.send(Control::Stop).unwrap();
            far.until_finish().await;
            far.say(finished(""));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, capture, opts), engine);
            result.unwrap();
        })
        .await
        .expect("finalize never came: the split loud sample was not reassembled");
        assert!(!events.try_iter().any(|e| matches!(e, Event::Error(_))));
    }

    // ---- Stop: the tail of speech and a clean capture exit ----

    #[tokio::test(flavor = "current_thread")]
    async fn stop_keeps_the_tail_and_lets_capture_flush() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let stopped = scratch("stopped");
        // [3,0] is written only after Stop (the quantum still on its way);
        // [5,0] only when capture is asked to exit. SIGKILL at Stop loses both.
        let mut capture = sh("trap 'printf \"\\005\\000\"; exit 0' TERM; printf '\\001\\000'; while [ ! -e \"$1\" ]; do sleep 0.005; done; printf '\\003\\000'; while :; do sleep 0.01; done");
        capture.args(["sh", stopped.to_str().unwrap()]);
        let flag = stopped.clone();
        let engine = async move {
            let mut audio = first_audio(&mut far).await;
            control.send(Control::Stop).unwrap();
            std::fs::write(&flag, b"").unwrap();
            audio.extend(far.until_finish().await.0);
            assert_eq!(audio, [1, 0, 3, 0, 5, 0], "speech after Stop and capture's last write must reach the engine");
            far.say(finished("Да"));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, capture, SessionOptions::default()), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        let _ = std::fs::remove_file(&stopped);
        assert_eq!(finals(&events.try_iter().collect::<Vec<_>>()), ["Да"]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn capture_ignoring_sigterm_is_killed_and_session_finishes() {
        let (stream, mut far) = fake::pair();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        // An ignored SIGTERM survives exec: only SIGKILL ends this capture.
        let engine = async move {
            let mut audio = first_audio(&mut far).await;
            control.send(Control::Stop).unwrap();
            audio.extend(far.until_finish().await.0);
            assert_eq!(audio, [1, 0]);
            far.say(finished(""));
        };
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(run(stream, &mut rx, &tx, sh("trap '' TERM; printf '\\001\\000'; exec sleep 60"), SessionOptions::default()), engine);
            result.unwrap();
        })
        .await
        .expect("a capture that ignores SIGTERM must not hang the dictation");
        assert_eq!(finals(&events.try_iter().collect::<Vec<_>>()).len(), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_engine_that_ends_by_itself_is_an_error_named_after_it() {
        let (stream, far) = fake::pair();
        let (_control, mut rx) = watch::channel(Control::Record);
        let (tx, _events) = mpsc::channel();
        far.say(finished("Рано"));
        let result = timeout(WAIT, run(stream, &mut rx, &tx, silent(), SessionOptions::default())).await.unwrap();
        assert_eq!(result.unwrap_err(), "Soniox неожиданно завершил запись");
    }

    // ---- The whole path on a fake engine: key, hints, dictionary ----

    /// A dictation from the key to the final text, on an engine that is not
    /// Soniox: only the contract is used.
    #[tokio::test(flavor = "current_thread")]
    async fn the_whole_dictation_runs_on_any_engine_behind_the_contract() {
        let (recognizer, mut far) = fake::FakeRecognizer::new(SttEngine::OpenAi);
        let opened = recognizer.opened.clone();
        let mut recognizers = Recognizers::default();
        recognizers.put(SttEngine::OpenAi, Ear { recognizer: Arc::new(recognizer), keys: Some(Arc::new(fake::Key(Some("sk-test".into())))) });
        let ear = recognizers.get(SttEngine::OpenAi).unwrap();
        let mut dictionary = Dictionary::default();
        dictionary.add("Novision", "на Vision");
        let (control, rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let opts = SessionOptions { engine: SttEngine::OpenAi, utterances: true, ..SessionOptions::default() };
        let engine = async move {
            assert_eq!(first_audio(&mut far).await, [1, 0, 2, 0]);
            // «на» may still become «на Vision»: it waits in the tail.
            far.say(Said::says("Открой на", ""));
            far.say(Said { phrase_end: true, ..Said::says(" Vision.", "") });
            control.send(Control::Stop).unwrap();
            far.until_finish().await;
            far.say(finished(" Готово"));
        };
        let said = crate::said::Said::default();
        let speakers = crate::far::tests::Speakers(None);
        timeout(WAIT, async {
            let (result, ()) = tokio::join!(record(rx, &tx, opts, sh("printf '\\001\\000\\002\\000'; exec sleep 60"), ear, dictionary, &said, &speakers, None, sound()), engine);
            result.unwrap();
        })
        .await
        .unwrap();
        let (key, hints) = opened.lock().unwrap().pop().unwrap();
        assert_eq!(key.as_deref(), Some("sk-test"), "the engine's own key");
        assert_eq!(hints.dictionary.words[0].word, "Novision", "the dictionary goes to the engine as hints");
        assert!(hints.agent_text, "a conversation tells its engine what the speakers say");
        let events: Vec<_> = events.try_iter().collect();
        let first = events.iter().find_map(|e| if let Event::Hypothesis { final_text, tail } = e { Some((final_text.clone(), tail.clone())) } else { None }).unwrap();
        assert_eq!(first, ("Открой".into(), " на".into()));
        assert!(events.iter().any(|e| *e == Event::Utterance("Открой Novision.".into())), "{events:?}");
        assert_eq!(finals(&events), [" Готово"], "what came after the last phrase");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn without_a_key_the_engine_is_never_opened() {
        let (recognizer, _far) = fake::FakeRecognizer::new(SttEngine::OpenAi);
        let opened = recognizer.opened.clone();
        let ear = Ear { recognizer: Arc::new(recognizer), keys: Some(Arc::new(fake::Key(None))) };
        let (_control, rx) = watch::channel(Control::Record);
        let (tx, _events) = mpsc::channel();
        let (said, speakers) = (crate::said::Said::default(), crate::far::tests::Speakers(None));
        let result = timeout(WAIT, record(rx, &tx, SessionOptions::default(), silent(), ear, Dictionary::default(), &said, &speakers, None, sound())).await.unwrap();
        assert_eq!(result.unwrap_err(), "Добавьте или разблокируйте ключ OpenAI в настройках");
        assert!(opened.lock().unwrap().is_empty());
    }
}
