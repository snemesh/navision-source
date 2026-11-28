// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A conversation's microphone the user paused («выключи микрофон»): it
//! dozes ([`nova_voice::SessionOptions::wake`]). The microphone and its
//! voice detector ([`Activity`]) run here, on this machine; the engine is
//! connected only when a voice begins — with the audio of the moment
//! before it ([`PREROLL`]), so the first word is whole — and let go
//! [`LINGER`] after the voice ended, once its last words came. Hours of a
//! paused microphone in a quiet room send nothing anywhere, and keep no
//! connection open; what is said in the room reaches the engine only so
//! that the window can find the phrase that brings the microphone back
//! (it sends none of it to the agent).
//!
//! The cost of the other way, a keyword spotter on this machine (Vosk with
//! a grammar of the phrases, Porcupine, sherpa-onnx), is a model of tens of
//! megabytes per language and a native library in the service; the engine
//! already hears Russian well. Such a spotter would be another
//! [`crate::stt::Recognizer`] adapter: nothing here changes for it.
//!
//! What it does not do: show the microphone's level (the window shows a
//! paused microphone, not a pulse), tell what is being said before the
//! phrase ends, or tell the engine what the speakers say.

use crate::activity::{Activity, Vad};
use crate::engine::{Control, CONNECT_WAIT};
use crate::level::PauseDetector;
use crate::mic::{carry, Mic};
use crate::rt::emit;
use crate::speech::provider::Pending;
use crate::stt::{transcript::Transcript, Ear, Heard, Hints, Stream, BYTES_PER_SEC};
use nova_voice::{Dictionary, Event, SessionOptions};
use std::{collections::VecDeque, sync::mpsc, time::Duration};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::watch,
    time::{timeout, Instant},
};

/// Audio kept from before a voice begins: the detector says so after about
/// 200 ms of speech, and a word begins softer than it is heard; a second
/// keeps the whole first word (32 KB).
pub const PREROLL: usize = BYTES_PER_SEC;
/// How long the engine stays connected after the voice ended. Why: the
/// phrase closes after its pause (1.2 s) and the engine's last words come
/// well under a second later; a breath between two sentences shorter than
/// this makes no new handshake. What it cuts: only the connection — what
/// was said is committed and told first ([`Stream::finish`]), and the next
/// voice connects again with its second before. Nobody sees it.
pub const LINGER: Duration = Duration::from_secs(5);
/// How long the engine's last words are waited for once it is let go
/// ([`Line::Closing`]). Why: nothing is sent then, so no send's own wait
/// notices a link that dropped silently, and the engine would be waited for
/// until TCP gives up (a quarter of an hour), the microphone deaf to «включи
/// микрофон» all that time: a voice connects only once the line is closed.
/// The engine's last words come well under a second (see [`LINGER`]); five
/// seconds is far past a loaded link. What it cuts: those words, if any are
/// still to come — the phrase was mostly told at its pause — and the
/// connection, which the next voice makes anew. Said in the journal.
pub const CLOSE_WAIT: Duration = Duration::from_secs(5);
/// Audio kept while the engine connects: as long as connecting may take
/// ([`CONNECT_WAIT`]) and the second before; then the oldest goes (1 MB).
const CONNECTING_KEEP: usize = CONNECT_WAIT.as_secs() as usize * BYTES_PER_SEC + PREROLL;

/// Connects the engine anew each time a voice begins.
pub type Open = Box<dyn Fn() -> Pending<'static, Box<dyn Stream>> + Send + Sync>;

/// [`Open`] of `ear`, with the user's words as hints. The key is read at
/// each connection, as a dictation reads it: a key changed in Settings
/// counts from the next voice.
pub fn open(ear: Ear, dictionary: Dictionary) -> Open {
    Box::new(move || {
        let ear = ear.clone();
        let hints = Hints { dictionary: dictionary.clone(), agent_text: false };
        Box::pin(async move {
            let key = ear.key().await?;
            let who = ear.recognizer.caps().name;
            timeout(CONNECT_WAIT, ear.recognizer.open(key, hints)).await.map_err(|_| format!("{who} did not connect in {CONNECT_WAIT:?}"))?
        })
    })
}

/// The engine as the dozing microphone has it.
enum Line {
    /// Not connected.
    Closed,
    /// A voice began: connecting.
    Connecting(Pending<'static, Box<dyn Stream>>),
    /// Hearing: the microphone goes to it.
    Open(Box<dyn Stream>),
    /// The voice is long over: its last words are on their way until the
    /// instant given ([`CLOSE_WAIT`]), then it goes.
    Closing(Box<dyn Stream>, Instant),
}

/// What the engine did.
enum Came {
    Opened(Result<Box<dyn Stream>, String>),
    Heard(Result<Heard, String>),
}

impl Line {
    /// What comes next; never, while closed. Cancel-safe: the connection
    /// is a future kept here, and a stream's `next` is cancel-safe.
    async fn next(&mut self) -> Came {
        match self {
            Line::Connecting(c) => Came::Opened(c.await),
            Line::Open(s) | Line::Closing(s, _) => Came::Heard(s.next().await),
            Line::Closed => std::future::pending().await,
        }
    }
}

/// The microphone's latest audio, at most `limit` bytes (whole samples).
#[derive(Default)]
struct Kept(VecDeque<u8>);

impl Kept {
    fn keep(&mut self, pcm: &[u8], limit: usize) {
        self.0.extend(pcm);
        // Rounded up to a whole sample: never more than `limit`.
        let over = (self.0.len().saturating_sub(limit) + 1) & !1;
        self.0.drain(..over);
    }
}

/// What the dozing microphone hears with: the engine it connects
/// ([`Open`]), the voice detector, how long the engine stays ([`LINGER`])
/// and how long its last words are waited for ([`CLOSE_WAIT`]; tests
/// shorten both).
pub struct Ears<V: Vad = crate::activity::Earshot> {
    pub open: Open,
    pub activity: Activity<V>,
    pub linger: Duration,
    pub close_wait: Duration,
}

impl Ears {
    /// `open`, with the voice detector of a conversation.
    pub fn new(open: Open) -> Self {
        Ears { open, activity: Activity::default(), linger: LINGER, close_wait: CLOSE_WAIT }
    }
}

/// The dozing microphone: `capture` heard by `ears`' detector, the engine
/// while a voice is on it; phrases come as [`Event::Utterance`], in the
/// user's spelling (`dictionary`). Runs until Stop or Cancel; an engine
/// that fails is let go and connected again with the next voice (the user
/// can still turn the microphone on by a click); only the microphone
/// failing ends it.
pub async fn doze<V: Vad>(
    control: &mut watch::Receiver<Control>,
    tx: &mpsc::Sender<Event>,
    capture: Command,
    opts: &SessionOptions,
    dictionary: &Dictionary,
    ears: Ears<V>,
) -> Result<(), String> {
    let Ears { open, mut activity, linger: lingers, close_wait } = ears;
    if *control.borrow() != Control::Record {
        return Ok(());
    }
    let mut mic = Mic::start(capture)?;
    let mut line = Line::Closed;
    let mut kept = Kept::default();
    let mut transcript = Transcript::default();
    let mut pause = PauseDetector::new(opts.pause_after, opts.quiet_peak);
    let mut voice = false;
    // The voice ended then, and nothing was heard since.
    let mut quiet_at: Option<Instant> = None;
    let mut buffer = [0u8; 3200];
    let mut held = 0;
    // The engine failed while this voice went on and was connected again:
    // once per voice, so an engine that fails at once is not reconnected in a loop.
    let mut retried = false;
    emit(tx, Event::Recording);
    tracing::info!("vox: the conversation's microphone dozes");
    loop {
        let linger = quiet_at.filter(|_| matches!(line, Line::Open(_))).map(|at| at + lingers);
        let closed_by = match line {
            Line::Closing(_, by) => Some(by),
            _ => None,
        };
        tokio::select! {
            biased;
            changed = control.changed() => {
                if changed.is_err() || *control.borrow() != Control::Record { return Ok(()); }
            }
            came = line.next() => match came {
                Came::Opened(Ok(mut stream)) => {
                    pause = PauseDetector::new(opts.pause_after, opts.quiet_peak);
                    let early: Vec<u8> = std::mem::take(&mut kept).0.into();
                    let sent = async {
                        for pcm in early.chunks(buffer.len()) {
                            send_audio(&mut *stream, &mut pause, pcm).await?;
                        }
                        Ok::<_, String>(())
                    }.await;
                    line = match sent {
                        Ok(()) => Line::Open(stream),
                        Err(e) => lost(&e, &mut Lost { tx, transcript: &mut transcript, dictionary, voice, retried: &mut retried, open: &open }),
                    };
                }
                Came::Opened(Err(e)) => {
                    tracing::warn!(error = %e, "vox: dozing, the engine did not connect; the next voice tries again");
                    line = Line::Closed;
                }
                Came::Heard(Ok(said)) => {
                    transcript.apply(&said);
                    if said.phrase_end || said.finished {
                        utter(tx, &mut transcript, dictionary);
                    }
                    if said.finished {
                        line = Line::Closed;
                        if voice {
                            // Someone began again while the engine finished.
                            line = Line::Connecting(open());
                        }
                    }
                }
                Came::Heard(Err(e)) => {
                    line = lost(&e, &mut Lost { tx, transcript: &mut transcript, dictionary, voice, retried: &mut retried, open: &open });
                }
            },
            _ = async { tokio::time::sleep_until(linger.unwrap_or_else(Instant::now)).await }, if linger.is_some() => {
                let Line::Open(mut stream) = std::mem::replace(&mut line, Line::Closed) else { unreachable!("guarded") };
                quiet_at = None;
                line = match stream.finish().await {
                    Ok(()) => Line::Closing(stream, Instant::now() + close_wait),
                    Err(e) => lost(&e, &mut Lost { tx, transcript: &mut transcript, dictionary, voice, retried: &mut retried, open: &open }),
                };
            }
            _ = async { tokio::time::sleep_until(closed_by.unwrap_or_else(Instant::now)).await }, if closed_by.is_some() => {
                tracing::warn!(waited_ms = close_wait.as_millis() as u64, "vox: dozing, the engine's last words did not come; let go");
                utter(tx, &mut transcript, dictionary);
                // Someone began again while it was waited for: they are heard.
                line = if voice { Line::Connecting(open()) } else { Line::Closed };
            }
            result = mic.audio.read(&mut buffer[held..]) => {
                let n = result.map_err(|_| "Запись прервана: проверьте микрофон".to_string())?;
                if n == 0 { return Err("Микрофон отключён или недоступен".into()); }
                let whole = (held + n) & !1;
                if whole > 0 {
                    let pcm = &buffer[..whole];
                    if let Some(on) = activity.feed(pcm) {
                        emit(tx, Event::Voice(on));
                        voice = on;
                        retried &= !on;
                        quiet_at = (!on).then(Instant::now);
                        if on && matches!(line, Line::Closed) {
                            line = Line::Connecting(open());
                        }
                    }
                    match &mut line {
                        Line::Open(stream) => {
                            if let Err(e) = send_audio(&mut **stream, &mut pause, pcm).await {
                                line = lost(&e, &mut Lost { tx, transcript: &mut transcript, dictionary, voice, retried: &mut retried, open: &open });
                                // What failed to go is heard by the next connection.
                                kept.keep(pcm, CONNECTING_KEEP);
                            }
                        }
                        Line::Connecting(_) => kept.keep(pcm, CONNECTING_KEEP),
                        // A voice that began while the last words are waited
                        // for is heard from its beginning when the line connects.
                        Line::Closing(..) if voice => kept.keep(pcm, CONNECTING_KEEP),
                        Line::Closed | Line::Closing(..) => kept.keep(pcm, PREROLL),
                    }
                }
                held = carry(&mut buffer, held + n);
            }
        }
    }
}

async fn send_audio(stream: &mut dyn Stream, pause: &mut PauseDetector, pcm: &[u8]) -> Result<(), String> {
    stream.audio(pcm).await?;
    if pause.on_chunk(pcm, Instant::now()) {
        stream.finalize().await?;
    }
    Ok(())
}

/// What a lost line is handled with.
struct Lost<'a> {
    tx: &'a mpsc::Sender<Event>,
    transcript: &'a mut Transcript,
    dictionary: &'a Dictionary,
    voice: bool,
    retried: &'a mut bool,
    open: &'a Open,
}

/// The engine failed: what it committed is told as its own phrase (so it
/// does not begin the next one), and it is let go; a voice still going on
/// connects again at once — once per voice — else the next voice does.
fn lost(error: &str, at: &mut Lost) -> Line {
    utter(at.tx, at.transcript, at.dictionary);
    if at.voice && !*at.retried {
        *at.retried = true;
        tracing::warn!(error, "vox: dozing, the engine failed while a voice goes on; connecting again");
        return Line::Connecting((at.open)());
    }
    tracing::warn!(error, "vox: dozing, the engine failed; the next voice connects again");
    Line::Closed
}

/// The phrase committed since the last one, if any, as the user spells it.
fn utter(tx: &mpsc::Sender<Event>, transcript: &mut Transcript, dictionary: &Dictionary) {
    if let Some(phrase) = transcript.phrase() {
        emit(tx, Event::Utterance(dictionary.rewrite(&phrase)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::FRAME;
    use crate::stt::fake::{self, Far, Sent};
    use std::sync::{Arc, Mutex};

    /// Voice where the frame's first sample is loud.
    struct Loud;
    impl Vad for Loud {
        fn score(&mut self, frame: &[i16]) -> f32 {
            if frame[0].unsigned_abs() > 1000 { 1.0 } else { 0.0 }
        }
    }

    /// A microphone that says `script`: `q N` — N frames of silence, `v N`
    /// — N frames of voice, `s N` — nothing for N ms, then it stays open
    /// and silent.
    fn mic(script: &[(char, usize)]) -> Command {
        let mut sh = String::new();
        for (what, frames) in script {
            if *what == 's' {
                sh.push_str(&format!("sleep {}; ", *frames as f32 / 1000.0));
                continue;
            }
            let byte = if *what == 'v' { "@" } else { "\\0" };
            // A sample of two equal bytes: 0x4040 is loud, 0 is silence.
            sh.push_str(&format!("head -c {} /dev/zero | tr '\\0' '{byte}'; ", frames * FRAME * 2));
        }
        sh.push_str("exec sleep 60");
        let mut c = Command::new("sh");
        c.args(["-c", &sh]);
        c
    }

    /// An engine whose every connection is a fake stream, its far end sent out.
    fn engine() -> (Open, tokio::sync::mpsc::UnboundedReceiver<Far>, Arc<Mutex<usize>>) {
        let (far_tx, far_rx) = tokio::sync::mpsc::unbounded_channel();
        let connections = Arc::new(Mutex::new(0));
        let count = connections.clone();
        let open: Open = Box::new(move || {
            let (stream, far) = fake::pair();
            *count.lock().unwrap() += 1;
            let _ = far_tx.send(far);
            Box::pin(std::future::ready(Ok(stream)))
        });
        (open, far_rx, connections)
    }

    /// The dozing microphone of a conversation on `capture` and `open`.
    async fn run(control: &mut watch::Receiver<Control>, tx: &mpsc::Sender<Event>, capture: Command, open: Open, linger: Duration) -> Result<(), String> {
        run_waiting(control, tx, capture, open, linger, linger).await
    }

    /// [`run`] with the engine's last words waited for `close_wait`.
    async fn run_waiting(
        control: &mut watch::Receiver<Control>,
        tx: &mpsc::Sender<Event>,
        capture: Command,
        open: Open,
        linger: Duration,
        close_wait: Duration,
    ) -> Result<(), String> {
        let opts = SessionOptions { pause_after: Some(Duration::from_millis(1200)), utterances: true, wake: true, ..SessionOptions::default() };
        doze(control, tx, capture, &opts, &Dictionary::default(), Ears { open, activity: Activity::new(Loud), linger, close_wait }).await
    }

    const WAIT: Duration = Duration::from_secs(10);

    #[tokio::test(flavor = "current_thread")]
    async fn silence_connects_nothing() {
        let (open, _far, connections) = engine();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let stop = async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            control.send(Control::Cancel).unwrap();
        };
        let (result, ()) = tokio::join!(run(&mut rx, &tx, mic(&[('q', 200)]), open, LINGER), stop);
        result.unwrap();
        assert_eq!(*connections.lock().unwrap(), 0, "a quiet room reaches no engine");
        let events: Vec<Event> = events.try_iter().collect();
        assert_eq!(events, [Event::Recording], "no level, no voice");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_voice_connects_with_the_second_before_it_and_its_phrase_comes() {
        let (open, mut fars, connections) = engine();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let linger = Duration::from_millis(200);
        let engine = async move {
            let mut far = fars.recv().await.unwrap();
            // The first audio the engine gets: the second before the voice and its beginning.
            let Sent::Audio(first) = far.sent.recv().await.unwrap() else { panic!("audio first") };
            assert!(first.iter().all(|b| *b == 0), "it begins with the quiet before the voice");
            // The voice is long over: the engine is let go once its last words came.
            let (_, other) = far.until_finish().await;
            assert!(!other.contains(&Sent::Keepalive));
            far.say(Heard { phrase_end: true, finished: true, ..Heard::says("Включи микрофон.", "") });
            tokio::time::sleep(Duration::from_millis(200)).await;
            control.send(Control::Cancel).unwrap();
            far
        };
        let script = [('q', 100), ('v', 40), ('q', 40)];
        let (result, _far) = timeout(WAIT, async { tokio::join!(run(&mut rx, &tx, mic(&script), open, linger), engine) }).await.unwrap();
        result.unwrap();
        assert_eq!(*connections.lock().unwrap(), 1);
        let events: Vec<Event> = events.try_iter().collect();
        assert_eq!(events, [Event::Recording, Event::Voice(true), Event::Voice(false), Event::Utterance("Включи микрофон.".into())]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_engine_that_fails_is_tried_again_with_the_next_voice() {
        let calls = Arc::new(Mutex::new(0));
        let count = calls.clone();
        let open: Open = Box::new(move || {
            *count.lock().unwrap() += 1;
            Box::pin(std::future::ready(Err("no network".to_string())))
        });
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let stop = async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            control.send(Control::Cancel).unwrap();
        };
        let script = [('v', 30), ('q', 40), ('v', 30), ('q', 40)];
        let (result, ()) = tokio::join!(run(&mut rx, &tx, mic(&script), open, LINGER), stop);
        result.unwrap();
        assert_eq!(*calls.lock().unwrap(), 2, "each voice tries once");
        assert!(!events.try_iter().any(|e| matches!(e, Event::Error(_))), "the microphone stays paused, not broken");
    }

    /// The link dropped silently while the engine's last words were waited
    /// for: nothing is sent then, so nothing notices but the wait. The
    /// microphone is let go of it and hears the next voice — «включи
    /// микрофон» — not a quarter of an hour later.
    #[tokio::test(flavor = "current_thread")]
    async fn an_engine_that_never_finishes_is_let_go_and_the_next_voice_heard() {
        let (open, mut fars, connections) = engine();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, _events) = mpsc::channel();
        let linger = Duration::from_millis(200);
        let engine = async move {
            let mut first = fars.recv().await.unwrap();
            // Let go after the voice: its last words never come, and nothing says the link is gone.
            first.until_finish().await;
            // The second voice, a second later, connects anew.
            let second = fars.recv().await.unwrap();
            control.send(Control::Cancel).unwrap();
            (first, second)
        };
        let script = [('q', 100), ('v', 40), ('q', 40), ('s', 1000), ('v', 40), ('q', 40)];
        let both = async { tokio::join!(run(&mut rx, &tx, mic(&script), open, linger), engine) };
        let (result, _fars) = timeout(WAIT, both).await.expect("the second voice was never heard");
        result.unwrap();
        assert_eq!(*connections.lock().unwrap(), 2);
    }

    /// The engine heard «Включи», then the link broke as the voice went on:
    /// that word is a phrase of its own, and the rest of the voice is heard
    /// by a new connection — not glued to a phrase said minutes later.
    #[tokio::test(flavor = "current_thread")]
    async fn a_line_that_breaks_mid_voice_tells_its_words_and_connects_again() {
        let (open, mut fars, connections) = engine();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, events) = mpsc::channel();
        let engine = async move {
            let mut first = fars.recv().await.unwrap();
            first.sent.recv().await.unwrap();
            // Heard before the send fails: the select takes the engine first.
            first.say(Heard::says("Включи", ""));
            // Sending fails from now on; the engine's side stays, so only the send notices.
            let Far { sent, heard } = first;
            drop(sent);
            let second = fars.recv().await.unwrap();
            second.say(Heard { phrase_end: true, ..Heard::says("привет", "") });
            // Until the second phrase is told.
            let mut phrases = Vec::new();
            while phrases.len() < 2 {
                phrases.extend(events.try_iter().filter_map(|e| if let Event::Utterance(p) = e { Some(p) } else { None }));
                tokio::task::yield_now().await;
            }
            control.send(Control::Cancel).unwrap();
            (heard, second, phrases)
        };
        let script = [('q', 100), ('v', 40), ('s', 300), ('v', 40), ('q', 40), ('s', 300), ('v', 40), ('q', 40)];
        let both = async { tokio::join!(run(&mut rx, &tx, mic(&script), open, LINGER), engine) };
        let (result, (_heard, _second, phrases)) = timeout(WAIT, both).await.expect("the phrases were never told apart");
        result.unwrap();
        assert_eq!(*connections.lock().unwrap(), 2);
        assert_eq!(phrases, ["Включи", "привет"]);
    }

    /// A voice that begins while the engine's last words are waited for is
    /// heard from its beginning once that wait is over, not from its last second.
    #[tokio::test(flavor = "current_thread")]
    async fn a_voice_begun_while_closing_is_heard_from_its_beginning() {
        let (open, mut fars, _connections) = engine();
        let (control, mut rx) = watch::channel(Control::Record);
        let (tx, _events) = mpsc::channel();
        let engine = async move {
            let mut first = fars.recv().await.unwrap();
            // Let go; its last words never come.
            first.until_finish().await;
            let mut second = fars.recv().await.unwrap();
            let Sent::Audio(audio) = second.sent.recv().await.unwrap() else { panic!("audio first") };
            control.send(Control::Cancel).unwrap();
            (first, audio)
        };
        // A 1.5 s voice (94 frames) right after the line is let go; the wait is 2 s.
        let script = [('q', 100), ('v', 40), ('q', 40), ('s', 600), ('q', 40), ('v', 94), ('s', 100)];
        let both = async { tokio::join!(run_waiting(&mut rx, &tx, mic(&script), open, Duration::from_millis(200), Duration::from_secs(2)), engine) };
        let (result, (_first, audio)) = timeout(WAIT, both).await.unwrap();
        result.unwrap();
        assert!(audio.iter().all(|b| *b == 0), "it begins with the quiet before the voice");
    }

    #[test]
    fn kept_audio_is_the_latest_whole_samples() {
        let mut k = Kept::default();
        k.keep(&[1, 2, 3, 4], 4);
        k.keep(&[5, 6], 4);
        assert_eq!(k.0, [3, 4, 5, 6]);
        k.keep(&[7, 8, 9, 10, 11, 12], 5);
        assert_eq!(k.0.len() % 2, 0);
        assert_eq!(k.0, [9, 10, 11, 12]);
    }

    // The phrase's pause and the engine's last words fit in the linger;
    // connecting keeps more than the second before.
    const _: () = assert!(LINGER.as_millis() > 1200 + 2000 && CONNECTING_KEEP > PREROLL);
    // The last words get far longer than they take; the microphone deaf after a dropped link, not long.
    const _: () = assert!(CLOSE_WAIT.as_millis() >= 2000 && CLOSE_WAIT.as_secs() <= 10);
}
