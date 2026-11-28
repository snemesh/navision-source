// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One piece played: its audio decoded as it comes and given to a player,
//! which starts with the first samples (`speaking`; the others are
//! lowered), until it has been heard. A piece may pause (the user's voice
//! over it, until it is known whether they said anything): its player
//! stops at once, the sound stays on its [`Tape`], and it goes on from
//! where it was heard, with a short overlap so the sense is not lost: back
//! to a punctuation mark near, else two words ([`super::tape::overlap`]) —
//! never from text made into sound again (#1329). Pausing, it says how
//! many characters of its text were heard ([`Event::Heard`]); its place is
//! kept for the queue, which says it for a piece hushed
//! ([`super::heard::Place`]). Its path to the speakers goes to the journal
//! ([`super::trace`]). It reads its audio no further than
//! [`super::tape::MADE_AHEAD`] ahead of the player (#1558): the bounded
//! channel of [`Audio`] then holds its voice back, so a long text is not
//! made into sound all at once.

use super::{
    heard::Place,
    play::{Playback, Player},
    tape::{length, overlap, Back, Run, Tape},
    trace::{Outcome, Timing, Trace},
    wav::Decoder,
    Audio, Pcm,
};
use crate::duck::OnAir;
use crate::said::{Follow, Said, Script};
use nova_voice::Event;
use std::{future::Future, pin::Pin, sync::Arc};
use tokio::{
    io::{AsyncWrite, AsyncWriteExt},
    sync::watch,
    time::Instant,
};

/// A piece's hold on the air: taken with its first sound, let go when the
/// piece ends or is silenced (the task, and this with it, is dropped); a
/// pause keeps it (the others stay lowered: it goes on in a moment). An
/// open piece whose writer is silent — all it made was heard, the rest is
/// not written yet (a long tool call after «Сейчас посмотрю.») — lets it
/// go until it sounds again ([`Air::quiet`]): nothing is heard, so the
/// others are not kept low and its follower does not tick. Its follower
/// for the recognizer goes with it: dropped unheard, it was cut off.
pub(super) struct Air {
    pub on_air: Arc<dyn OnAir>,
    pub duck: nova_voice::Duck,
    pub guard: Option<Box<dyn Send>>,
    pub follow: Option<Follow>,
    /// The piece's text and the voice's pace: how far back the overlap goes.
    pub script: Script,
    pub said: Said,
    /// Its first sound is told (`speaking`); not for a piece that goes on
    /// after one of its speech that told it already.
    pub announce: bool,
    /// How far it has been heard, shared with the queue.
    pub place: Place,
    /// Characters of its speech said by the pieces before it ([`Event::Heard`] counts the speech's).
    pub before: usize,
}

impl Air {
    fn speaking(&mut self, events: &std::sync::mpsc::Sender<Event>) {
        self.guard = Some(self.on_air.on(self.duck));
        if let Some(f) = self.follow.as_mut() {
            f.sounds();
        }
        if self.announce {
            let _ = events.send(Event::Speaking);
        }
    }

    /// The player was given the piece up to `given` bytes of `pcm`.
    fn played(&self, pcm: Pcm, given: u64) {
        if let Some(f) = &self.follow {
            f.given(length(pcm, given));
        }
    }

    /// Paused; it goes on from `from` into its sound.
    fn paused(&self, from: std::time::Duration) {
        if let Some(f) = &self.follow {
            f.pause(from);
        }
    }

    /// It sounds again: after a pause, or after [`Air::quiet`].
    fn resumed(&mut self) {
        if self.guard.is_none() {
            self.guard = Some(self.on_air.on(self.duck));
        }
        if let Some(f) = &self.follow {
            f.resume();
        }
    }

    /// All it was given has been heard, `at` into its sound, and more is
    /// still to be made: off the air until it sounds again.
    fn quiet(&mut self, at: std::time::Duration) {
        self.guard = None;
        if let Some(f) = &self.follow {
            f.pause(at);
        }
    }

    /// A session began to listen as it plays, `at` into its sound with
    /// `given` given to the player: it is followed from there on.
    fn join(&mut self, at: std::time::Duration, given: std::time::Duration, sounding: bool) {
        if self.follow.is_some() {
            return;
        }
        if let Some(mut f) = self.said.follow(self.script.clone()) {
            f.given(given);
            f.joined(at, sounding);
            self.follow = Some(f);
        }
    }

    /// The piece was heard to its end.
    fn heard(&mut self) {
        if let Some(f) = self.follow.take() {
            f.heard();
        }
    }
}

type Done = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// Plays piece `id`; `hold` pauses it while it says `true`. Its path goes
/// to the journal when it ends, however it ends (aborted: cut off).
pub(super) async fn play(
    id: u64,
    audio: Audio,
    player: Arc<dyn Player>,
    air: Air,
    events: std::sync::mpsc::Sender<Event>,
    hold: watch::Receiver<bool>,
    timing: Timing,
) -> Result<(), String> {
    let mut trace = Trace::new(id, timing);
    let result = playing(id, audio, player, air, events, hold, &mut trace).await;
    trace.outcome = if result.is_ok() { Outcome::Heard } else { Outcome::Failed };
    trace.error = result.as_ref().err().cloned();
    result
}

async fn playing(
    id: u64,
    mut audio: Audio,
    player: Arc<dyn Player>,
    mut air: Air,
    events: std::sync::mpsc::Sender<Event>,
    mut hold: watch::Receiver<bool>,
    trace: &mut Trace,
) -> Result<(), String> {
    let lost = |why: &dyn std::fmt::Display| format!("Проигрыватель звука остановился ({why})");
    let mut decoder = Decoder::new(audio.fallback);
    let mut tape: Option<Tape> = None;
    // The player now: the pipe to it (closed once all was given), its end,
    // and what it was given when.
    let mut input: Option<Box<dyn AsyncWrite + Send + Unpin>> = None;
    let mut done: Option<Done> = None;
    let mut run: Option<Run> = None;
    // All the audio is made; the first sound was given; `hold` still speaks.
    let (mut made, mut began, mut holding) = (false, false, true);
    // Why the voice stopped before the piece's end: told once the sound it
    // had made is heard (Soniox makes it well ahead, seconds are on the tape).
    let mut broke: Option<String> = None;
    // Off the air ([`Air::quiet`]): how much of its text was written then.
    let mut quiet: Option<usize> = None;
    // A session that begins to listen meanwhile follows it.
    let mut listens = air.said.listens();
    listens.mark_unchanged();
    loop {
        let paused = *hold.borrow_and_update();
        if let Some((r, t)) = run.take_if(|_| paused).zip(tape.as_mut()) {
            // Silence at once: the player is killed with what it still had.
            (input, done) = (None, None);
            let now = Instant::now();
            // The marks of what was heard are here by now: they come no later than their sound.
            while let Some(more) = audio.marks.as_mut().and_then(|m| m.try_recv().ok()) {
                air.place.marks(more);
            }
            let heard = r.heard(now);
            let (given, at, text) = (t.given(), length(t.pcm, heard), air.script.text());
            // The gap before the word by the voice's own times when it says them (#1551), else at its pace.
            let floor = length(t.pcm, t.floor(heard));
            let back = air.place.overlap(&text, at, floor).unwrap_or_else(|| Back::Reckoned(overlap(&text, at, air.said.rate())));
            let from = t.pause(heard, back);
            air.paused(length(t.pcm, from));
            air.place.stopped(at);
            let (chars, exact) = air.place.chars(&text, now, air.said.rate());
            let _ = events.send(Event::Heard { chars: (air.before + chars) as u32, exact });
            trace.paused();
            let ms = |n: u64| length(t.pcm, n).as_millis();
            let overlap_ms = ms(heard.saturating_sub(from));
            tracing::info!(id, heard_ms = ms(heard), given_ms = ms(given), overlap_ms, from_ms = ms(from), chars, exact,
                "speech: paused; it goes on from a little before the place heard (a mark near, else two words)");
        }
        let ahead = tape.as_mut().is_some_and(|t| !t.ahead().is_empty());
        if !paused && ahead && run.is_none() {
            let t = tape.as_ref().expect("ahead");
            let Playback { input: pipe, done: end } = player.open(t.pcm)?;
            (input, done, run) = (Some(pipe), Some(end), Some(Run::new(t.pcm, t.given())));
            air.place.runs(Run::new(t.pcm, t.given()));
            if began {
                quiet = None;
                air.resumed();
                tracing::info!(id, from_ms = length(t.pcm, t.given()).as_millis(), "speech: goes on");
            } else {
                began = true;
                trace.sounds(Instant::now());
                air.speaking(&events);
            }
        }
        if made && tape.is_none() {
            return Err("Голос не прислал звука".into());
        }
        // Paused once all of it had been heard: it is over.
        if made && began && !paused && !ahead && done.is_none() {
            return over(&mut air, broke);
        }
        // Everything made was given: the player hears its end.
        if made && !ahead {
            if let Some(mut pipe) = input.take() {
                pipe.shutdown().await.map_err(|e| lost(&e))?;
            }
        }
        // Paused for good (the hold is gone): nothing more will be heard. Not
        // left to `else`: its audio, held back by [`Tape::room`], may never end.
        if paused && !holding {
            return Err(broke.unwrap_or_else(|| lost(&"paused for good")));
        }
        // Room on the tape: past it the voice waits (#1558).
        let room = tape.as_ref().is_none_or(Tape::room);
        let writing = !paused && ahead && input.is_some();
        let closing = !paused && input.is_none() && done.is_some();
        // The moment all given has been heard while more is to come.
        let dry_by = run.as_ref().filter(|_| !made && !paused && !ahead && quiet.is_none()).and_then(Run::heard_by);
        tokio::select! {
            chunk = audio.chunks.recv(), if !made && room => {
                let samples = match chunk.map(|c| c.and_then(|bytes| decoder.feed(&bytes))) {
                    Some(Ok(samples)) => samples,
                    Some(Err(why)) => {
                        let Some(t) = tape.as_ref() else { return Err(why) };
                        // What was made is still heard; then the piece fails.
                        let ms = |n: u64| length(t.pcm, n).as_millis();
                        let (made_ms, given_ms) = (ms(t.made()), ms(t.given()));
                        tracing::warn!(id, made_ms, given_ms, "speech: the voice failed mid-piece; what it made plays out first");
                        made = true;
                        broke = Some(why);
                        Vec::new()
                    }
                    None => {
                        if !decoder.finish()? {
                            return Err("Голос не прислал звука".into());
                        }
                        made = true;
                        decoder.feed(&[])?
                    }
                };
                if !samples.is_empty() {
                    let pcm = decoder.format().expect("samples have a format");
                    trace.made(pcm, samples.len(), Instant::now());
                    tape.get_or_insert_with(|| Tape::new(pcm)).push(&samples);
                }
            }
            changed = hold.changed(), if holding => holding = changed.is_ok(),
            // Open no longer than the audio is made: closed with it, so a piece paused for good still reaches `else`.
            more = async { audio.marks.as_mut().expect("marked").recv().await }, if audio.marks.is_some() => match more {
                Some(more) => air.place.marks(more),
                None => audio.marks = None,
            },
            // Not while paused: a piece paused for good must reach `else`;
            // the change waits and is seen once it goes on.
            Ok(()) = listens.changed(), if began && !paused && air.follow.is_none() => {
                if let Some(t) = tape.as_ref() {
                    let at = run.as_ref().map_or(t.given(), |r| r.heard(Instant::now()));
                    air.join(length(t.pcm, at), length(t.pcm, t.given()), run.is_some() && quiet.is_none());
                }
            }
            n = async { input.as_mut().expect("writing").write(tape.as_mut().expect("writing").ahead()).await }, if writing => {
                let n = n.map_err(|e| lost(&e))?;
                if n == 0 {
                    return Err(lost(&"its input took nothing"));
                }
                let t = tape.as_mut().expect("writing");
                let at = length(t.pcm, t.given());
                t.gave(n);
                if let Some(r) = run.as_mut() {
                    let gap = r.gave(n, Instant::now());
                    air.place.runs(*r);
                    match quiet.take() {
                        // Its text came after the player had heard it all:
                        // the writer's pause, not a stutter of the voice.
                        Some(written) if air.script.written() > written => {
                            air.resumed();
                            tracing::info!(id, gap_ms = gap.as_millis(), at_ms = at.as_millis(), "speech: goes on after its writer's pause");
                        }
                        Some(_) => {
                            air.resumed();
                            trace.dry(gap, at);
                        }
                        None => {
                            trace.dry(gap, at);
                        }
                    }
                }
                air.played(t.pcm, t.given());
            }
            _ = async { tokio::time::sleep_until(dry_by.expect("guarded")).await }, if dry_by.is_some() => {
                let t = tape.as_ref().expect("given");
                quiet = Some(air.script.written());
                air.quiet(length(t.pcm, t.given()));
                tracing::debug!(id, at_ms = length(t.pcm, t.given()).as_millis(), "speech: all made was heard, more is to come; off the air meanwhile");
            }
            end = async { done.as_mut().expect("closing").await }, if closing => {
                end?;
                if let Some(by) = run.as_ref().and_then(Run::heard_by) {
                    trace.finished(Instant::now().saturating_duration_since(by));
                }
                return over(&mut air, broke);
            }
            // Paused for good: the queue drops a piece it no longer holds.
            else => return Err(broke.unwrap_or_else(|| lost(&"paused for good"))),
        }
    }
}

/// All that was made was heard: the piece is over, heard to its end unless
/// its voice broke off (`broke`, why).
fn over(air: &mut Air, broke: Option<String>) -> Result<(), String> {
    match broke {
        Some(why) => Err(why),
        None => {
            air.heard();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::Mutex,
        time::Duration,
    };
    use tokio::io::AsyncReadExt;

    const PCM: Pcm = super::super::OPENAI_PCM;

    /// Players that play at the pace of the sound into memory: what each
    /// one heard, in order.
    #[derive(Clone, Default)]
    struct Speakers(Arc<Mutex<Vec<Vec<u8>>>>);

    impl Player for Speakers {
        fn open(&self, _: Pcm) -> Result<Playback, String> {
            let (input, mut output) = tokio::io::duplex(4800);
            let heard = self.0.clone();
            let at = heard.lock().unwrap().len();
            heard.lock().unwrap().push(Vec::new());
            // It plays by itself, as `pw-play` does; its end is when all was heard.
            let player = tokio::spawn(async move {
                let mut chunk = [0u8; 480];
                loop {
                    // 10 ms of sound takes 10 ms to hear.
                    let n = output.read(&mut chunk).await.map_err(|e| e.to_string())?;
                    if n == 0 {
                        return Ok(());
                    }
                    heard.lock().unwrap()[at].extend_from_slice(&chunk[..n]);
                    tokio::time::sleep(length(PCM, n as u64)).await;
                }
            });
            let done = Box::pin(async move { player.await.map_err(|e| e.to_string())? });
            Ok(Playback { input: Box::new(input), done })
        }
    }

    /// Words of `ms` each (−20 dBFS, the word's number in every sample)
    /// with a pause of 200 ms after each.
    fn words(n: usize, ms: u64) -> Vec<u8> {
        let len = (24 * ms) as usize;
        let mut out = Vec::new();
        for w in 0..n {
            let level = 3000 + w as i16;
            out.extend((0..len).flat_map(|i| if i % 2 == 0 { level } else { -level }.to_le_bytes()));
            out.extend(std::iter::repeat_n(0u8, 2 * 24 * 200));
        }
        out
    }

    /// Counts the guards on air and those ever taken.
    #[derive(Default)]
    struct Counted(Arc<Mutex<(usize, usize)>>);
    struct Guard(Arc<Mutex<(usize, usize)>>);
    impl Drop for Guard {
        fn drop(&mut self) {
            self.0.lock().unwrap().0 -= 1;
        }
    }
    impl OnAir for Counted {
        fn on(&self, _: nova_voice::Duck) -> Box<dyn Send> {
            let mut c = self.0.lock().unwrap();
            c.0 += 1;
            c.1 += 1;
            Box::new(Guard(self.0.clone()))
        }
    }
    impl Counted {
        fn live(&self) -> usize {
            self.0.lock().unwrap().0
        }
        fn taken(&self) -> usize {
            self.0.lock().unwrap().1
        }
    }

    fn timing() -> Timing {
        Timing { provider: nova_voice::Provider::Soniox, asked: Instant::now(), making: None }
    }

    fn air() -> Air {
        let script = Script::new(&(0..10).map(|w| format!("слово{w}")).collect::<Vec<_>>().join(" "));
        Air { on_air: Arc::new(crate::duck::Nothing), duck: nova_voice::Duck::Off, guard: None, follow: None, script, said: Said::default(), announce: true, place: Place::default(), before: 0 }
    }

    /// The number of the word each 10 ms of what was heard was in (pauses left out).
    fn heard_words(sound: &[u8]) -> Vec<i16> {
        let mut out: Vec<i16> = Vec::new();
        for s in sound.as_chunks::<2>().0 {
            let w = i16::from_le_bytes(*s).abs() - 3000;
            if (0..100).contains(&w) && out.last() != Some(&w) {
                out.push(w);
            }
        }
        out
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_paused_piece_goes_on_a_short_overlap_before_where_it_was_heard() {
        let speakers = Speakers::default();
        // Half a second a word with its pause: the pace of its text (7 characters a word, 14 a second).
        let sound = words(10, 300);
        let audio = Audio::spawn(PCM, move |tx| async move {
            let _ = tx.send(Ok(sound)).await;
        });
        let (hold, held) = watch::channel(false);
        let (events, rx) = std::sync::mpsc::channel();
        let task = tokio::spawn(play(1, audio, Arc::new(speakers.clone()), air(), events, held, timing()));
        // In the middle of the seventh word, «слово6», as heard (the player's lag after it).
        tokio::time::sleep(Duration::from_millis(3210)).await;
        hold.send_replace(true);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let before = heard_words(&speakers.0.lock().unwrap()[0]);
        assert_eq!(speakers.0.lock().unwrap().len(), 1, "silent while paused");
        hold.send_replace(false);
        task.await.unwrap().unwrap();
        // No marks: «слово0 … слово5 сл», 3.15 s heard at 14 characters a second.
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Event::Speaking, Event::Heard { chars: 44, exact: false }], "speaking once, and how much was heard");
        let after = heard_words(&speakers.0.lock().unwrap()[1]);
        assert_eq!(before.last(), Some(&6), "{before:?}");
        // No mark near: two words before the one cut, then on to the end, nothing skipped.
        assert_eq!(after, (4..10).collect::<Vec<_>>(), "{before:?} then {after:?}");
    }

    /// A voice that says where each character sounds: paused, the piece
    /// says exactly which characters were heard, and goes on from the start
    /// of a word — whatever the voice's pace is taken to be.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_marked_piece_says_what_was_heard_and_goes_on_from_a_words_start() {
        use crate::speech::heard::Mark;
        let speakers = Speakers::default();
        // Ten words of 300 ms and 200 ms of quiet after each: «словоN» sounds its 300 ms, the space the quiet.
        let sound = words(10, 300);
        let (marks, marked) = tokio::sync::mpsc::unbounded_channel();
        let mut all = Vec::new();
        for w in 0..10 {
            let from = 0.5 * w as f32;
            all.extend(format!("слово{w}").chars().enumerate().map(|(i, ch)| Mark { ch, start: from + 0.05 * i as f32, end: from + 0.05 * (i + 1) as f32 }));
            all.push(Mark { ch: ' ', start: from + 0.3, end: from + 0.5 });
        }
        marks.send(all).unwrap();
        let audio = Audio::spawn(PCM, move |tx| async move {
            let _ = tx.send(Ok(sound)).await;
        })
        .marked(marked);
        let (hold, held) = watch::channel(false);
        let (events, rx) = std::sync::mpsc::channel();
        // A pace far from the sound's (30 characters a second, not 14): the marks decide.
        let said = Said::default();
        let air = Air { said, before: 100, ..air() };
        let place = air.place.clone();
        let task = tokio::spawn(play(1, audio, Arc::new(speakers.clone()), air, events, held, timing()));
        // In the middle of «слово6» as heard: 3.0 s + 150 ms, and the player's lag.
        tokio::time::sleep(Duration::from_millis(3210)).await;
        hold.send_replace(true);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        // Six words and their spaces, and «сло»: 6 × 7 + 3, after the hundred said by the pieces before.
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Event::Speaking, Event::Heard { chars: 100 + 45, exact: true }]);
        assert_eq!(place.chars(&(0..10).map(|w| format!("слово{w}")).collect::<Vec<_>>().join(" "), Instant::now(), 14.0), (45, true), "kept for a hush");
        hold.send_replace(false);
        task.await.unwrap().unwrap();
        // Only 150 ms of «слово6» by the clock — within what it is not relied on for (`heard::SURE`): the last
        // word surely heard is «слово5», and it goes on two words before it, from the first sample of «слово3».
        let again = speakers.0.lock().unwrap()[1].clone();
        assert_eq!(heard_words(&again), (3..10).collect::<Vec<_>>());
        let first = again.as_chunks::<2>().0.iter().position(|s| i16::from_le_bytes(*s) != 0).unwrap();
        assert!(first < 24 * 200, "in the gap before the word: {first} samples of quiet");
    }

    /// A voice that makes its sound slower than it is heard starves the
    /// player: the trace counts each moment it waited, as heard.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_voice_slower_than_its_sound_is_traced_as_dry_moments() {
        let speakers = Speakers::default();
        // Five words of 300 ms, each made 300 ms after the one before it ends.
        let audio = Audio::spawn(PCM, move |tx| async move {
            for w in words(5, 100).chunks(2 * 24 * 300) {
                let _ = tx.send(Ok(w.to_vec())).await;
                tokio::time::sleep(Duration::from_millis(600)).await;
            }
        });
        let (_hold, held) = watch::channel(false);
        let (events, _rx) = std::sync::mpsc::channel();
        let mut trace = Trace::new(1, timing());
        playing(1, audio, Arc::new(speakers.clone()), air(), events, held, &mut trace).await.unwrap();
        let (n, total) = trace.dried();
        assert!(n >= 4, "each late chunk is a dry moment: {n}");
        assert!(total >= Duration::from_millis(1000), "{total:?}");
        // The same sound made at once: never dry.
        let audio = Audio::spawn(PCM, move |tx| async move {
            let _ = tx.send(Ok(words(5, 100))).await;
        });
        let (_hold, held) = watch::channel(false);
        let (events, _rx) = std::sync::mpsc::channel();
        let mut trace = Trace::new(2, timing());
        playing(2, audio, Arc::new(speakers.clone()), air(), events, held, &mut trace).await.unwrap();
        assert_eq!(trace.dried().0, 0);
    }

    /// An open piece whose writer is silent for seconds (a tool call): the
    /// player waiting meanwhile is not a stutter of the voice (#1377's
    /// trace stays clean), and the piece is off the air while it waits.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_writers_pause_is_off_the_air_and_not_a_dry_moment() {
        let speakers = Speakers::default();
        let on_air = Arc::new(Counted::default());
        let air = Air { on_air: on_air.clone(), ..air() };
        let script = air.script.clone();
        let counted = on_air.clone();
        let (more_tx, mut more) = tokio::sync::mpsc::unbounded_channel::<()>();
        let audio = Audio::spawn(PCM, move |tx| async move {
            let _ = tx.send(Ok(words(2, 100))).await;
            // The rest is made the moment it is written.
            more.recv().await;
            let _ = tx.send(Ok(words(2, 100))).await;
        });
        let (_hold, held) = watch::channel(false);
        let (events, _rx) = std::sync::mpsc::channel();
        let writer = async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            assert_eq!(counted.live(), 0, "nothing sounds while the writer is silent: the others are not kept low");
            script.push(" и дальше");
            let _ = more_tx.send(());
        };
        let mut trace = Trace::new(1, timing());
        let (result, ()) = tokio::join!(playing(1, audio, Arc::new(speakers.clone()), air, events, held, &mut trace), writer);
        result.unwrap();
        assert_eq!(trace.dried().0, 0, "the writer's pause is no stutter");
        assert_eq!((on_air.live(), on_air.taken()), (0, 2), "its next words took the air again, and let it go at the end");
        assert_eq!(heard_words(&speakers.0.lock().unwrap()[0]), [0, 1, 0, 1]);
    }

    /// A conversation that begins to listen while a piece already plays
    /// is told the rest of its text, so its echo is not taken for the user.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_session_that_listens_mid_piece_is_told_the_rest_of_its_text() {
        let air = air();
        let said = air.said.clone();
        let audio = Audio::spawn(PCM, move |tx| async move {
            let _ = tx.send(Ok(words(10, 300))).await;
        });
        let (_hold, held) = watch::channel(false);
        let (events, _rx) = std::sync::mpsc::channel();
        let task = tokio::spawn(play(1, audio, Arc::new(Speakers::default()), air, events, held, timing()));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let (_listening, mut ear) = said.listen();
        task.await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        let told: Vec<_> = std::iter::from_fn(|| ear.try_recv().ok()).collect();
        assert_eq!(told.last().map(|t| t.end), Some(true), "{told:?}");
        let text: String = told.iter().map(|t| t.text.as_str()).collect();
        assert!(text.ends_with("слово9") && !text.starts_with("слово0"), "the rest, from where its sound was: {text:?}");
    }

    /// A voice that fails after making its sound ahead (Soniox's
    /// `max_audio_duration_reached`, a dropped connection) still has what it
    /// made heard, then the piece fails with its reason.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn sound_made_before_the_voice_failed_is_heard_then_the_failure_told() {
        let speakers = Speakers::default();
        let audio = Audio::spawn(PCM, move |tx| async move {
            // Five seconds of sound made at once, then the voice breaks off.
            let _ = tx.send(Ok(words(10, 300))).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            let _ = tx.send(Err("Soniox перестал отвечать".into())).await;
        });
        let (_hold, held) = watch::channel(false);
        let (events, _rx) = std::sync::mpsc::channel();
        let result = play(1, audio, Arc::new(speakers.clone()), air(), events, held, timing()).await;
        assert_eq!(result, Err("Soniox перестал отвечать".into()));
        assert_eq!(heard_words(&speakers.0.lock().unwrap()[0]), (0..10).collect::<Vec<_>>(), "all that was made");
        // Nothing made at all: it fails at once.
        let audio = Audio::failed("нет ключа".into());
        let (_hold, held) = watch::channel(false);
        let (events, _rx) = std::sync::mpsc::channel();
        assert_eq!(play(2, audio, Arc::new(Speakers::default()), air(), events, held, timing()).await, Err("нет ключа".into()));
    }

    /// A voice that makes its sound at once, for a long text: the piece takes
    /// no more than [`super::super::tape::MADE_AHEAD`] ahead of the player,
    /// and the voice waits for it (#1558); paused, it takes nothing more; and
    /// all of it is heard, in order, to the end.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_voice_faster_than_its_sound_is_held_back_by_the_tape() {
        use super::super::tape::MADE_AHEAD;
        use std::sync::atomic::{AtomicUsize, Ordering};
        // Two minutes of sound in 100 ms chunks, each sample its chunk's number.
        const CHUNK: usize = 2 * 2400;
        const CHUNKS: usize = 1200;
        let sent = Arc::new(AtomicUsize::new(0));
        let counted = sent.clone();
        let audio = Audio::spawn(PCM, move |tx| async move {
            for c in 0..CHUNKS {
                let sample = (c as i16 + 1).to_le_bytes();
                if tx.send(Ok(sample.repeat(CHUNK / 2))).await.is_err() {
                    return;
                }
                counted.fetch_add(1, Ordering::SeqCst);
            }
        });
        let speakers = Speakers::default();
        let (hold, held) = watch::channel(false);
        let (events, _rx) = std::sync::mpsc::channel();
        let task = tokio::spawn(play(1, audio, Arc::new(speakers.clone()), air(), events, held, timing()));
        // What lies made ahead of what was heard: on the tape, in the channel of `Audio` (64 chunks), the player's pipe.
        let slack = MADE_AHEAD + Duration::from_millis(100 * (64 + 3));
        let ahead = |heard: usize| length(PCM, (sent.load(Ordering::SeqCst) * CHUNK) as u64).saturating_sub(length(PCM, heard as u64));
        tokio::time::sleep(Duration::from_secs(2)).await;
        let heard = speakers.0.lock().unwrap()[0].len();
        assert!(heard > 0, "it sounds");
        assert!(ahead(heard) <= slack, "made ahead of the player: {:?} of {:?} at most", ahead(heard), slack);
        // Paused: the voice is held back all the while.
        hold.send_replace(true);
        let before = sent.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert_eq!(sent.load(Ordering::SeqCst), before, "nothing more is taken while it is paused");
        hold.send_replace(false);
        task.await.unwrap().unwrap();
        assert_eq!(sent.load(Ordering::SeqCst), CHUNKS, "all was made");
        let runs = speakers.0.lock().unwrap();
        let last = |run: &[u8]| i16::from_le_bytes(run[run.len() - 2..].try_into().unwrap());
        assert_eq!(last(&runs[runs.len() - 1]), CHUNKS as i16, "heard to its end");
        // Each run in order, nothing skipped: the chunk's number never jumps.
        for (i, run) in runs.iter().enumerate() {
            // A run after a pause fades in first (`tape::FADE`, 15 ms).
            let faded = if i == 0 { 0 } else { 24 * 15 };
            let n: Vec<i16> = run.as_chunks::<2>().0.iter().skip(faded).map(|s| i16::from_le_bytes(*s)).collect();
            assert!(n.windows(2).all(|w| w[1] == w[0] || w[1] == w[0] + 1), "in order");
        }
    }

    /// A piece that goes on after one of its speech does not tell its first sound again (#1389).
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_piece_that_goes_on_after_another_does_not_say_speaking_again() {
        let audio = Audio::spawn(PCM, move |tx| async move {
            let _ = tx.send(Ok(words(1, 100))).await;
        });
        let (_hold, held) = watch::channel(false);
        let (events, rx) = std::sync::mpsc::channel();
        let air = Air { announce: false, ..air() };
        play(1, audio, Arc::new(Speakers::default()), air, events, held, timing()).await.unwrap();
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_piece_paused_before_its_sound_starts_when_it_goes_on() {
        let speakers = Speakers::default();
        let sound = words(2, 100);
        let audio = Audio::spawn(PCM, move |tx| async move {
            let _ = tx.send(Ok(sound)).await;
        });
        let (hold, held) = watch::channel(true);
        let (events, rx) = std::sync::mpsc::channel();
        let task = tokio::spawn(play(1, audio, Arc::new(speakers.clone()), air(), events, held, timing()));
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(speakers.0.lock().unwrap().is_empty() && rx.try_recv().is_err(), "nothing yet");
        hold.send_replace(false);
        task.await.unwrap().unwrap();
        assert_eq!(heard_words(&speakers.0.lock().unwrap()[0]), [0, 1]);
    }
}
