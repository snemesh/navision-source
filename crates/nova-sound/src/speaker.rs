// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The [`Speaker`]: plays cues on a worker thread, through an [`Output`]
//! it opens with the first sound and closes after [`CLOSE_AFTER`] of
//! silence. While the output is open the worker tops it up every [`TICK`]
//! to [`LEAD`] ahead, with silence between sounds: a player left without
//! samples drops the first milliseconds of the next sound, which is most
//! of a click. A new sound starts within [`LEAD`] and overlapping ones mix;
//! once the output is closed nothing wakes the worker but the next cue.
//! A library file ([`Clip`]) is decoded the first time on a thread of its
//! own, so the worker never stops feeding, and plays once it is ready.

use crate::{
    library::{self, Clip},
    mixer::Mixer,
    theme::{self, Theme},
    Sound, RATE,
};
use std::{
    collections::{HashMap, VecDeque},
    io,
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant, SystemTime},
};

/// How often an open output is topped up: well under [`LEAD`].
const TICK: Duration = Duration::from_millis(5);
/// How much audio waits written ahead of the player: what a new sound
/// waits at most behind the one playing, and the slack the worker has.
const LEAD: Duration = Duration::from_millis(20);
/// The output closes after this much silence. It is fed silence until then
/// (a wakeup every [`TICK`]), so it is short: long enough that a run of
/// clicks keeps one stream, short enough that an idle desktop soon holds
/// none and the worker sleeps (the sound card may sleep too).
pub const CLOSE_AFTER: Duration = Duration::from_millis(1500);
/// The same sound again sooner than this is dropped: a fast sweep along
/// the Dock is a run of ticks, not a buzz. Fast typing is a key in 40 ms.
const MIN_GAP: Duration = Duration::from_millis(25);
/// After the player failed (no PipeWire, a `pw-play` without `--raw`), the
/// sounds wait this long before trying again, rather than starting a
/// failing player on every click; a sound server started meanwhile is
/// found then.
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// A player that takes nothing for this long while a sound waits is stuck
/// (a sound server that hangs): it is closed, so the worker does not tick
/// on behind it. Many times its normal pace of a few milliseconds.
const STUCK: Duration = Duration::from_secs(1);
/// Variants a sound is cached in ([`theme::render`] takes them modulo it).
const VARIANTS: u32 = 16;
/// How much of the library's decoded sounds the worker keeps, in samples:
/// 40 s of sound, 7.7 MB; past it the one decoded longest ago goes.
const FILE_CACHE: usize = 40 * RATE as usize;

/// Where mixed samples go: s16 mono at [`RATE`].
pub trait Output: Send {
    /// Bytes written that the player has not taken yet; an error once the
    /// player is gone.
    fn queued(&mut self) -> io::Result<usize>;
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;
}

/// What opens an [`Output`] (PipeWire's `pw-play`, a file in checks).
pub trait Device: Send + Sync + 'static {
    fn open(&self) -> io::Result<Box<dyn Output>>;
}

enum Cue {
    /// A sound of a set.
    Set { theme: Theme, sound: Sound, variant: u32, gain: f32 },
    /// A library file, decoded first if it is not yet.
    File { clip: Clip, gain: f32 },
    /// A file decoded on its thread; `None` if it cannot be played, and
    /// then `stamp` is the file as it was when that was tried.
    Decoded { clip: Clip, pcm: Option<Arc<[f32]>>, stamp: Stamp },
    /// The speaker is gone: so is the worker.
    Stop,
}

/// The compositor's end: cheap to keep, the worker starts with the first
/// sound and ends with the speaker.
pub struct Speaker {
    device: Arc<dyn Device>,
    tx: Option<Sender<Cue>>,
    last: HashMap<Sound, Instant>,
    /// How long the worker leaves a player that failed alone ([`RETRY_AFTER`]).
    retry: Duration,
}

impl Speaker {
    pub fn new(device: Arc<dyn Device>) -> Self {
        Speaker { device, tx: None, last: HashMap::new(), retry: RETRY_AFTER }
    }

    /// Play `sound` of `theme` (its `variant`, see [`theme::render`]) at
    /// `gain`, 0 to 1. Never blocks.
    pub fn play(&mut self, theme: Theme, sound: Sound, variant: u32, gain: f32) {
        if self.too_soon(sound, gain) {
            return;
        }
        self.send(Cue::Set { theme, sound, variant: variant % VARIANTS, gain: gain.min(1.0) });
    }

    /// Play `clip` of the library as `event`'s sound at `gain`, 0 to 1:
    /// at once if it was played before, else once it is decoded. Never
    /// blocks.
    pub fn play_file(&mut self, event: Sound, clip: Clip, gain: f32) {
        if !self.too_soon(event, gain) {
            self.send(Cue::File { clip, gain: gain.min(1.0) });
        }
    }

    /// Whether `sound` played less than [`MIN_GAP`] ago, or is silent; it
    /// counts as played now if not.
    fn too_soon(&mut self, sound: Sound, gain: f32) -> bool {
        let now = Instant::now();
        if self.last.get(&sound).is_some_and(|t| now.duration_since(*t) < MIN_GAP) || gain <= 0.0 {
            return true;
        }
        self.last.insert(sound, now);
        false
    }

    fn send(&mut self, cue: Cue) {
        let cue = match &self.tx {
            Some(tx) => match tx.send(cue) {
                Ok(()) => return,
                // The worker is gone (it panicked): a new one takes the cue.
                Err(mpsc::SendError(cue)) => cue,
            },
            None => cue,
        };
        let (tx, rx) = mpsc::channel();
        let (device, me, retry) = (self.device.clone(), tx.clone(), self.retry);
        match nova_panic::spawn("nova-sound", move || run(rx, me, device, retry)) {
            Ok(_) => {
                let _ = tx.send(cue);
                self.tx = Some(tx);
            }
            Err(err) => tracing::warn!(%err, "no thread for interface sounds"),
        }
    }
}

impl Drop for Speaker {
    /// The worker holds a sender of its own (for its decoders), so it is
    /// told to end rather than left to find the channel closed.
    fn drop(&mut self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cue::Stop);
        }
    }
}

fn samples(d: Duration) -> usize {
    (d.as_secs_f64() * RATE as f64) as usize
}

/// The worker: cues in, samples out while the output is open. `me` goes
/// to the threads that decode files, for their answers. A player that
/// failed is left alone for `retry`.
fn run(rx: Receiver<Cue>, me: Sender<Cue>, device: Arc<dyn Device>, retry: Duration) {
    let mut cache: HashMap<(Theme, Sound, u32), Arc<[f32]>> = HashMap::new();
    let mut files = Files::default();
    let mut mixer = Mixer::default();
    let mut out: Option<Box<dyn Output>> = None;
    let mut quiet_since = Instant::now();
    let mut told = false;
    let mut retry_at: Option<Instant> = None;
    // When the player last took something.
    let mut took = Instant::now();
    loop {
        let cue = match &out {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(_) => rx.recv_timeout(TICK),
        };
        let mut cues = match cue {
            Ok(cue) => vec![cue],
            Err(RecvTimeoutError::Timeout) => Vec::new(),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        cues.extend(rx.try_iter());
        for cue in cues {
            match cue {
                Cue::Set { theme, sound, variant, gain } => {
                    let pcm = cache.entry((theme, sound, variant)).or_insert_with(|| theme::render(theme, sound, variant).into());
                    mixer.add(pcm.clone(), gain);
                }
                Cue::File { clip, gain } => files.play(clip, gain, &mut mixer, &me),
                Cue::Decoded { clip, pcm, stamp } => files.decoded(clip, pcm, stamp, &mut mixer),
                Cue::Stop => return,
            }
        }
        if mixer.busy() && out.is_none() {
            if retry_at.is_some_and(|t| Instant::now() < t) {
                mixer = Mixer::default();
                continue;
            }
            match device.open() {
                Ok(o) => {
                    out = Some(o);
                    took = Instant::now();
                }
                Err(err) => {
                    if !std::mem::replace(&mut told, true) {
                        tracing::warn!(%err, "interface sounds cannot play");
                    }
                    retry_at = Some(Instant::now() + retry);
                    // What found no player is not heard with the next sound, a pause later.
                    mixer = Mixer::default();
                    continue;
                }
            }
        }
        let Some(o) = out.as_mut() else { continue };
        let now = Instant::now();
        if mixer.busy() {
            quiet_since = now;
        } else if now.duration_since(quiet_since) >= CLOSE_AFTER {
            out = None;
            continue;
        }
        let fed = match feed(o.as_mut(), &mut mixer) {
            Ok(true) => {
                took = now;
                Ok(())
            }
            Ok(false) if now.duration_since(took) > STUCK => Err(io::Error::other(format!("the player took nothing for {STUCK:?}"))),
            Ok(false) => Ok(()),
            Err(err) => Err(err),
        };
        if let Err(err) = fed {
            if !std::mem::replace(&mut told, true) {
                tracing::warn!(%err, "interface sounds: the player went away; trying again in {retry:?}");
            }
            retry_at = Some(Instant::now() + retry);
            out = None;
            mixer = Mixer::default();
        }
    }
}

/// The library's files the worker has decoded, the most recent last, and
/// the ones being decoded with the gains they are to play at.
#[derive(Default)]
struct Files {
    ready: HashMap<Clip, Arc<[f32]>>,
    order: VecDeque<Clip>,
    held: usize,
    waiting: HashMap<Clip, Vec<f32>>,
    /// Files that could not be decoded, as they were then: not tried again
    /// on every event, only once the file is another (it was not there yet,
    /// or still being copied).
    broken: HashMap<PathBuf, Stamp>,
}

/// A file as the disk tells it, to see that it changed: when it was
/// written and how long it is; `None` when it cannot be asked.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl Files {
    /// `clip` at `gain`: into the mix if decoded, else decoded on a thread
    /// of its own (once, however often it is asked for meanwhile).
    fn play(&mut self, clip: Clip, gain: f32, mixer: &mut Mixer, me: &Sender<Cue>) {
        if let Some(pcm) = self.ready.get(&clip) {
            mixer.add(pcm.clone(), gain);
            return;
        }
        if let Some(was) = self.broken.get(&clip.path) {
            if *was == stamp(&clip.path) {
                return;
            }
            self.broken.remove(&clip.path);
        }
        let first = !self.waiting.contains_key(&clip);
        self.waiting.entry(clip.clone()).or_default().push(gain);
        if !first {
            return;
        }
        let me = me.clone();
        let spawned = nova_panic::spawn("nova-sound-file", move || {
            // Before the read: a file that changes meanwhile is another one after.
            let stamp = stamp(&clip.path);
            let pcm = match library::decode(&clip) {
                Ok(pcm) => Some(pcm.into()),
                Err(err) => {
                    tracing::warn!(%err, file = %clip.path.display(), "a library sound cannot be played");
                    None
                }
            };
            let _ = me.send(Cue::Decoded { clip, pcm, stamp });
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "no thread to decode a library sound");
        }
    }

    /// `clip` is decoded: what waited for it plays, and it is kept.
    fn decoded(&mut self, clip: Clip, pcm: Option<Arc<[f32]>>, stamp: Stamp, mixer: &mut Mixer) {
        let gains = self.waiting.remove(&clip).unwrap_or_default();
        let Some(pcm) = pcm else {
            self.broken.insert(clip.path, stamp);
            return;
        };
        for gain in gains {
            mixer.add(pcm.clone(), gain);
        }
        self.held += pcm.len();
        self.order.push_back(clip.clone());
        self.ready.insert(clip, pcm);
        while self.held > FILE_CACHE && self.order.len() > 1 {
            let Some(old) = self.order.pop_front() else { break };
            if let Some(gone) = self.ready.remove(&old) {
                self.held -= gone.len();
            }
        }
    }
}

/// Top `o` up to [`LEAD`] ahead from the mixer (silence once nothing
/// sounds); whether anything was written.
fn feed(o: &mut dyn Output, mixer: &mut Mixer) -> io::Result<bool> {
    let want = (samples(LEAD) * 2).saturating_sub(o.queued()?) / 2;
    if want == 0 {
        return Ok(false);
    }
    o.write(&mixer.pull(want))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// An output that takes everything at once and keeps it.
    #[derive(Default)]
    struct Tape {
        bytes: Arc<Mutex<Vec<u8>>>,
        opened: Arc<Mutex<usize>>,
        closed: Arc<Mutex<usize>>,
    }

    struct TapeOut(Arc<Mutex<Vec<u8>>>, Arc<Mutex<usize>>);

    impl Drop for TapeOut {
        fn drop(&mut self) {
            *self.1.lock().unwrap() += 1;
        }
    }

    impl Output for TapeOut {
        fn queued(&mut self) -> io::Result<usize> {
            Ok(0)
        }
        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.0.lock().unwrap().extend(bytes);
            Ok(())
        }
    }

    impl Device for Tape {
        fn open(&self) -> io::Result<Box<dyn Output>> {
            *self.opened.lock().unwrap() += 1;
            Ok(Box::new(TapeOut(self.bytes.clone(), self.closed.clone())))
        }
    }

    fn wait_for(what: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !what() {
            assert!(Instant::now() < end, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_cue_is_heard_whole_then_silence_until_the_output_closes() {
        let tape = Tape::default();
        let (bytes, opened, closed) = (tape.bytes.clone(), tape.opened.clone(), tape.closed.clone());
        let mut speaker = Speaker::new(Arc::new(tape));
        assert_eq!(*opened.lock().unwrap(), 0, "nothing opens before a sound");
        speaker.play(Theme::Soft, Sound::Press, 0, 1.0);
        let len = theme::render(Theme::Soft, Sound::Press, 0).len() * 2;
        // Silence follows the sound: the player is never left without samples.
        wait_for(|| bytes.lock().unwrap().len() >= len + samples(LEAD) * 8);
        let got = bytes.lock().unwrap().clone();
        assert!(got[..len].iter().any(|&b| b != 0));
        assert!(got[len..].iter().all(|&b| b == 0), "silence after the sound");
        assert_eq!(*closed.lock().unwrap(), 0, "open while it may still be needed");
        // Closed after the quiet, and then nothing more is written.
        wait_for(|| *closed.lock().unwrap() == 1);
        let after = bytes.lock().unwrap().len();
        std::thread::sleep(TICK * 6);
        assert_eq!(bytes.lock().unwrap().len(), after, "nothing is written once it is closed");
        assert_eq!(*opened.lock().unwrap(), 1);
        // The next sound opens it again.
        speaker.last.clear();
        speaker.play(Theme::Soft, Sound::Press, 0, 1.0);
        wait_for(|| *opened.lock().unwrap() == 2 && bytes.lock().unwrap().len() > after);
    }

    #[test]
    fn the_same_sound_too_soon_is_dropped_and_silence_plays_nothing() {
        let tape = Tape::default();
        let opened = tape.opened.clone();
        let mut speaker = Speaker::new(Arc::new(tape));
        speaker.play(Theme::Soft, Sound::Hover, 0, 0.0);
        assert!(speaker.tx.is_none(), "a silent sound starts no thread");
        speaker.play(Theme::Soft, Sound::Hover, 1, 0.5);
        let at = speaker.last[&Sound::Hover];
        speaker.play(Theme::Soft, Sound::Hover, 2, 0.5);
        assert_eq!(speaker.last[&Sound::Hover], at, "the second hover within {MIN_GAP:?} is dropped");
        speaker.play(Theme::Soft, Sound::Press, 0, 0.5);
        assert_ne!(speaker.last.get(&Sound::Press), None, "another sound is not held back");
        wait_for(|| *opened.lock().unwrap() == 1);
    }

    /// An output whose player takes nothing: the worker writes only [`LEAD`].
    struct Stuck(Arc<Mutex<usize>>);

    impl Output for Stuck {
        fn queued(&mut self) -> io::Result<usize> {
            Ok(*self.0.lock().unwrap())
        }
        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            *self.0.lock().unwrap() += bytes.len();
            Ok(())
        }
    }

    impl Device for Arc<Mutex<usize>> {
        fn open(&self) -> io::Result<Box<dyn Output>> {
            Ok(Box::new(Stuck(self.clone())))
        }
    }

    #[test]
    fn a_player_that_takes_nothing_is_let_go_and_nothing_ticks_on() {
        let held = Arc::new(Mutex::new(0));
        let mut speaker = Speaker::new(Arc::new(held.clone()));
        speaker.play(Theme::Soft, Sound::Notice, 0, 1.0);
        std::thread::sleep(STUCK + TICK * 20);
        let tx = speaker.tx.as_ref().unwrap();
        // The worker waits on its channel again (no output to feed): a cue
        // within the retry pause is taken and dropped without a write.
        let before = *held.lock().unwrap();
        tx.send(Cue::Set { theme: Theme::Soft, sound: Sound::Press, variant: 0, gain: 1.0 }).unwrap();
        std::thread::sleep(TICK * 4);
        assert_eq!(*held.lock().unwrap(), before);
        assert_eq!(before, samples(LEAD) * 2, "only the lead was written");
    }

    #[test]
    fn a_library_file_plays_once_decoded_and_from_memory_after() {
        let tape = Tape::default();
        let (bytes, closed) = (tape.bytes.clone(), tape.closed.clone());
        let mut speaker = Speaker::new(Arc::new(tape));
        let path = std::env::temp_dir().join(format!("nova-speaker-{}.wav", std::process::id()));
        library::wav_for_tests(&path, 1.0);
        let clip = Clip::new(path.clone(), 0.3, true);
        speaker.play_file(Sound::Desk, clip.clone(), 1.0);
        let len = (0.3 * RATE as f32) as usize * 2;
        wait_for(|| bytes.lock().unwrap().len() >= len);
        assert!(bytes.lock().unwrap()[..len].iter().any(|&b| b != 0), "the file is heard");
        wait_for(|| *closed.lock().unwrap() == 1);
        // Gone from the disk, it still plays: the worker kept it.
        std::fs::remove_file(&path).unwrap();
        let before = bytes.lock().unwrap().len();
        speaker.last.clear();
        speaker.play_file(Sound::Desk, clip, 1.0);
        wait_for(|| bytes.lock().unwrap().len() >= before + len);
        assert!(bytes.lock().unwrap()[before..before + len].iter().any(|&b| b != 0));
    }

    #[test]
    fn a_file_that_cannot_play_opens_nothing() {
        let tape = Tape::default();
        let opened = tape.opened.clone();
        let mut speaker = Speaker::new(Arc::new(tape));
        speaker.play_file(Sound::Desk, Clip::new("/nowhere/none.mp3".into(), 0.9, true), 1.0);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(*opened.lock().unwrap(), 0);
    }

    #[test]
    fn the_worker_ends_with_the_speaker() {
        let mut speaker = Speaker::new(Arc::new(Tape::default()));
        speaker.play(Theme::Soft, Sound::Press, 0, 1.0);
        let probe = speaker.tx.clone().unwrap();
        drop(speaker);
        // Its receiver goes with it: a send fails once it has ended.
        wait_for(|| probe.send(Cue::Stop).is_err());
    }

    #[test]
    fn no_more_than_the_lead_waits_ahead_of_the_player() {
        let held = Arc::new(Mutex::new(0));
        let mut o = Stuck(held.clone());
        let mut mixer = Mixer::default();
        mixer.add(theme::render(Theme::Soft, Sound::Notice, 0).into(), 1.0);
        for _ in 0..10 {
            feed(&mut o, &mut mixer).unwrap();
        }
        assert_eq!(*held.lock().unwrap(), samples(LEAD) * 2);
    }

    /// Opens fail the first time (no sound server yet) and say so, then work.
    struct FailOnce {
        tape: Tape,
        failed: Mutex<Option<mpsc::Sender<()>>>,
    }

    impl Device for FailOnce {
        fn open(&self) -> io::Result<Box<dyn Output>> {
            if let Some(told) = self.failed.lock().unwrap().take() {
                let _ = told.send(());
                return Err(io::Error::other("no sound server yet"));
            }
            self.tape.open()
        }
    }

    /// A sound that found no player is dropped: it used to stay in the mix
    /// and be heard with the next sound after the retry pause, 30 s late.
    #[test]
    fn a_sound_that_found_no_player_is_not_heard_with_the_next_one() {
        let tape = Tape::default();
        let bytes = tape.bytes.clone();
        let (told, failed) = mpsc::channel();
        let mut speaker = Speaker::new(Arc::new(FailOnce { tape, failed: Mutex::new(Some(told)) }));
        // No pause: the next sound opens the player at once.
        speaker.retry = Duration::ZERO;
        speaker.play(Theme::Soft, Sound::Notice, 0, 1.0);
        failed.recv_timeout(Duration::from_secs(30)).expect("the first open fails");
        speaker.play(Theme::Soft, Sound::Hover, 0, 1.0);
        let hover = theme::render(Theme::Soft, Sound::Hover, 0).len() * 2;
        let notice = theme::render(Theme::Soft, Sound::Notice, 0).len() * 2;
        assert!(notice > hover);
        wait_for(|| bytes.lock().unwrap().len() >= notice);
        let got = bytes.lock().unwrap().clone();
        assert!(got[..hover].iter().any(|&b| b != 0), "the hover is heard");
        assert!(got[hover..notice].iter().all(|&b| b == 0), "the notice that found no player plays with the hover");
    }

    /// A library file that could not be decoded (not there yet, half
    /// copied) is tried again once the file is another, and not before.
    #[test]
    fn a_file_that_could_not_be_read_is_tried_again_once_it_changed() {
        let path = std::env::temp_dir().join(format!("nova-speaker-late-{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let clip = Clip::new(path.clone(), 0.3, true);
        let (me, answers) = mpsc::channel();
        let (mut files, mut mixer) = (Files::default(), Mixer::default());
        let answer = |files: &mut Files, mixer: &mut Mixer| match answers.recv_timeout(Duration::from_secs(30)).expect("the decoder answers") {
            Cue::Decoded { clip, pcm, stamp } => files.decoded(clip, pcm, stamp, mixer),
            _ => panic!("a decoder sends what it decoded"),
        };
        files.play(clip.clone(), 1.0, &mut mixer, &me);
        answer(&mut files, &mut mixer);
        assert!(!mixer.busy(), "no file, no sound");
        files.play(clip.clone(), 1.0, &mut mixer, &me);
        assert!(files.waiting.is_empty(), "the same missing file is not tried on every event");
        library::wav_for_tests(&path, 1.0);
        files.play(clip.clone(), 1.0, &mut mixer, &me);
        assert!(!files.waiting.is_empty(), "the file is there now: tried again");
        answer(&mut files, &mut mixer);
        let _ = std::fs::remove_file(&path);
        assert!(mixer.busy(), "and heard");
        assert!(files.ready.contains_key(&clip) && files.broken.is_empty());
    }
}
