// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a voice on a conversation's microphone is the user talking over
//! the speakers or what the echo canceller left of them: a double-talk
//! detector. The voice activity detector ([`crate::activity`]) hears both —
//! the canceller leaves some of the speakers in the microphone (a loud
//! word, the start of a sentence), and a voice alone stopping the speech
//! was the assistant cutting itself off (#1065) — and the words come a
//! second later, too late to stop it at once.
//!
//! So each 16 ms frame of the cleaned microphone is set against what the
//! speakers played at that moment (their own recording, [`crate::far`]):
//! the canceller leaves of them a share that changes with the room and the
//! volume but not from one word to the next. That share, the coupling, is
//! learned while the speakers play and nobody talks — the level of the
//! cleaned microphone against the speakers' that only one frame in ten
//! exceeds (a quantile, not a mean: what is left comes in spikes). It starts
//! from what a working canceller leaves, or from what a bare microphone
//! hears with none ([`DoubleTalk::uncancelled`]), and for the first second
//! of the speakers loud it only learns ([`WARM`]). A frame
//! the detector calls voice and that is [`MARGIN`] louder than the coupling
//! lets through is the user; with the speakers quiet, any voice loud
//! enough to be a person's ([`FLOOR`]) is. As in
//! Geigel's detector, compared with the loudest the speakers were over the
//! echo's way back ([`LOOKBACK`]); unlike it, on the canceller's output and
//! with the threshold learned, so the speakers' volume and the room are
//! the coupling's business, not a constant's.
//!
//! The user's voice over the speakers begins after [`BEGIN`] such frames in
//! [`WINDOW`] (about 0.3 s of talking: a cough or a «м» is not it) and ends
//! after [`END`] frames without (long enough for the recogniser's words to
//! come before it, so the conversation knows a voice that said nothing).
//! Pure: frames and times in, the voice's turns out ([`DoubleTalk::judge`]).

use std::{collections::VecDeque, time::Duration, time::Instant};

/// Samples in a frame: 16 ms at 16 kHz, as [`crate::activity::FRAME`].
pub const FRAME: usize = crate::activity::FRAME;
/// A frame's length.
const FRAME_TIME: Duration = Duration::from_millis(16);
/// How far back the speakers may still be heard in the cleaned microphone:
/// the canceller's delay, the room's echo and the two recordings' jitter.
const LOOKBACK: Duration = Duration::from_millis(400);
/// What the speakers played this much after a microphone frame is compared
/// with it too: the two recordings hand their audio over a little apart.
const LEAD: Duration = Duration::from_millis(40);
/// A microphone frame waits for the speakers' recording to reach it, at
/// most this long: an idle output records nothing (PipeWire suspends it),
/// and then the speakers are quiet. Every frame of the user's voice in
/// silence waits so long; over the speakers, their recording runs.
const FAR_LATE: Duration = Duration::from_millis(200);
/// The speakers are quiet below this (dBFS, RMS of a frame): no echo to
/// tell a voice from.
const FAR_QUIET: f32 = -55.0;
/// A voice quieter than this (dBFS, the cleaned microphone) is never the
/// user's: what the canceller leaves and the room's noise come at
/// −63…−58, the quietest user of the talks at −44. Without it a pause
/// between two sentences (the speakers quiet) let the canceller's −63 dBFS,
/// which the voice detector called a voice, cut the answer off (#1329).
pub const FLOOR: f32 = -52.0;
/// The coupling is learned only from frames with the speakers at least
/// this loud: below, the room's own noise would pass for what they left.
const FAR_LEARN: f32 = -40.0;
/// How much louder than what the speakers can leave the user must be, dB.
/// What the canceller left of them came at −63…−58 dBFS and the user's
/// voice at −44…−30 dBFS (the talks of 2026-11-11), with the speakers at
/// about −20 dBFS: 14 dB and more apart. The coupling is what one frame in
/// ten of what is left exceeds, and a leftover 6 dB above its usual still
/// is not the user; the quietest «ну да» of those talks still is.
pub const MARGIN: f32 = 12.0;
/// The coupling before anything is learned, dB: what the canceller leaves
/// of the speakers when it works (−40 dB in those talks).
const COUPLING_START: f32 = -40.0;
/// The coupling of a microphone with no canceller before it
/// ([`DoubleTalk::uncancelled`]), dB: a microphone on a desk hears the
/// speakers some 15 dB under their recording (the review of 2026-11-13:
/// −35 dBFS of them at −20). Started at −40, their own voice was [`MARGIN`]
/// over it and more, taken for the user, and never taught it otherwise:
/// only what is not the user's does. A louder room, up to `MARGIN` above
/// this, still passes for the speakers; a quieter one is learned down.
const COUPLING_RAW: f32 = -15.0;
/// While the coupling is fresh — a session's first second of the speakers
/// loud ([`FAR_LEARN`]), counted in frames: 64, 1.02 s — a voice over them
/// is not the user's, and every such frame teaches the coupling. A new
/// canceller has not learned the room yet and lets the start of the first
/// answer through: 20–30 dB over what it leaves later for under half a
/// second at the starts of answers (the talk of 2026-11-13 15:12–15:15), a
/// fresh one longer. Without it those frames were the user's and taught
/// nothing, and the first answer paused itself. The cost: the user talking
/// over the first second of the session's first answer is heard only by
/// their words.
const WARM: usize = 64;
/// The coupling stays in this range, dB: the canceller never leaves the
/// speakers louder than they are, and a dead quiet microphone is no reason
/// to take a whisper for the user.
const COUPLING_RANGE: (f32, f32) = (-80.0, -5.0);
/// The coupling is the level of what is left that only this share of frames
/// exceeds.
const QUANTILE: f32 = 0.9;
/// How far one frame moves the coupling, dB (up by 0.9 of it, down by
/// 0.1): 10 dB louder is followed in two seconds of speech, 10 dB quieter
/// in sixteen (until then the user must talk a little louder); a bigger
/// step swings it with every pause between the leftovers.
const STEP: f32 = 0.1;
/// Frames of the cleaned microphone averaged into its level: 64 ms, as the
/// speakers' loudest over [`LOOKBACK`] is set against it.
const SMOOTH: usize = 4;
/// The frames looked back at for the user's voice to begin: 384 ms.
const WINDOW: usize = 24;
/// The user's voice begins when this many of the last [`WINDOW`] frames are
/// theirs: about 0.3 s of talking.
const BEGIN: usize = 18;
/// The user's voice ends after this many frames that are not in a row:
/// 1.6 s. The recogniser's first word comes about a second after the voice
/// began (the talk of 2026-11-11 15:14: 1.08 s), so a voice that ends with
/// no words in this time said none.
const END: usize = 100;

/// A frame's loudness, dBFS (RMS); silence is −120.
pub fn db(frame: &[i16]) -> f32 {
    power_db(power(frame))
}

/// A frame's mean power, full scale 1.
pub fn power(frame: &[i16]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    frame.iter().map(|s| (*s as f32 / 32768.0).powi(2)).sum::<f32>() / frame.len() as f32
}

fn power_db(power: f32) -> f32 {
    (10.0 * power.max(1e-12).log10()).max(-120.0)
}

/// A frame of the cleaned microphone waiting to be judged.
#[derive(Debug, Clone, Copy)]
struct Frame {
    at: Instant,
    power: f32,
    voiced: bool,
}

/// The last frame judged, for the journal: why a voice was the user's or not.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// The cleaned microphone, dBFS.
    pub mic: f32,
    /// The loudest the speakers were over [`LOOKBACK`], dBFS.
    pub far: f32,
    /// What the canceller lets through of them, dB.
    pub coupling: f32,
    /// How much louder than that the microphone was, dB (the user needs [`MARGIN`]).
    pub over: f32,
}

pub struct DoubleTalk {
    /// The speakers' frames by when they were recorded, oldest first.
    far: VecDeque<(Instant, f32)>,
    far_rest: Vec<i16>,
    /// The speakers' recording has come up to here.
    far_until: Option<Instant>,
    /// The microphone's frames not judged yet, oldest first.
    pending: VecDeque<Frame>,
    /// The microphone's last [`SMOOTH`] powers.
    smooth: VecDeque<f32>,
    coupling: f32,
    /// Where the coupling starts: [`COUPLING_START`], or [`COUPLING_RAW`] with no canceller.
    start: f32,
    /// Frames with the speakers loud judged since the coupling (re)started, up to [`WARM`].
    warm: usize,
    /// The last [`WINDOW`] frames, the user's or not (a ring by `at`).
    recent: [bool; WINDOW],
    at: usize,
    /// Frames since the user's last one.
    quiet: usize,
    near: bool,
    pub last: Option<Reading>,
    /// The frame most over the coupling of the user's current (or last)
    /// voice, or of frames of theirs not yet a voice.
    pub peak: Option<Reading>,
    /// The microphone's level (dBFS, smoothed) over the last [`WINDOW`]
    /// frames, and whether the voice detector heard a voice in each.
    levels: VecDeque<(Instant, f32, bool)>,
    /// When the user's voice last began: how closely the microphone followed
    /// the speakers' loudness then ([`crate::follow`]): for the journal, to
    /// tell their echo from the user.
    pub follow: Option<crate::follow::Follow>,
}

impl Default for DoubleTalk {
    fn default() -> Self {
        DoubleTalk {
            far: VecDeque::new(),
            far_rest: Vec::with_capacity(FRAME),
            far_until: None,
            pending: VecDeque::new(),
            smooth: VecDeque::with_capacity(SMOOTH),
            coupling: COUPLING_START,
            start: COUPLING_START,
            warm: 0,
            recent: [false; WINDOW],
            at: 0,
            quiet: END,
            near: false,
            last: None,
            peak: None,
            levels: VecDeque::with_capacity(WINDOW),
            follow: None,
        }
    }
}

impl DoubleTalk {
    /// The user's voice is on the microphone now.
    pub fn near(&self) -> bool {
        self.near
    }

    /// No canceller is before the microphone (none asked for, it could not
    /// start, or it stopped): it hears the speakers as the room carries
    /// them. The coupling starts again from [`COUPLING_RAW`] (or stays, if
    /// it learned more) and is fresh again ([`WARM`]).
    pub fn uncancelled(&mut self) {
        self.start = COUPLING_RAW;
        self.coupling = self.coupling.max(COUPLING_RAW);
        self.warm = 0;
    }

    /// The speakers are another output now (headphones to the HDMI
    /// speakers, AirPods connected): what the canceller leaves of it is not
    /// what it left of the old one, which may have been far quieter. The
    /// coupling is fresh again ([`WARM`]) and starts no lower than a new
    /// session's; one learned louder stays, as the safer side (#1559).
    pub fn output_changed(&mut self) {
        self.coupling = self.coupling.max(self.start);
        self.warm = 0;
    }

    /// What the speakers played, s16le, recorded up to `now`.
    pub fn far(&mut self, pcm: &[u8], now: Instant) {
        let mut frames = Vec::new();
        for sample in pcm.as_chunks::<2>().0 {
            self.far_rest.push(i16::from_le_bytes(*sample));
            if self.far_rest.len() == FRAME {
                frames.push(db(&self.far_rest));
                self.far_rest.clear();
            }
        }
        let rest = FRAME_TIME.mul_f32(self.far_rest.len() as f32 / FRAME as f32);
        let n = frames.len() as u32;
        for (i, frame) in frames.into_iter().enumerate() {
            let at = now.checked_sub(rest + FRAME_TIME * (n - 1 - i as u32)).unwrap_or(now);
            self.far.push_back((at, frame));
        }
        self.far_until = Some(now);
        // Kept as long as a waiting frame may look back at them, and the
        // window of frames before it ([`crate::follow`]).
        while self.far.front().is_some_and(|(at, _)| now.saturating_duration_since(*at) > LOOKBACK + FAR_LATE + FRAME_TIME * WINDOW as u32) {
            self.far.pop_front();
        }
    }

    /// The microphone's frames of a chunk recorded up to `now`, each its
    /// [`power`] and whether the voice detector heard a voice in it.
    pub fn mic(&mut self, frames: &[(f32, bool)], now: Instant) {
        let n = frames.len() as u32;
        for (i, (power, voiced)) in frames.iter().enumerate() {
            let at = now.checked_sub(FRAME_TIME * (n - 1 - i as u32)).unwrap_or(now);
            self.pending.push_back(Frame { at, power: *power, voiced: *voiced });
        }
    }

    /// Judges the frames whose speakers' audio is in (or will not come);
    /// `Some(near)` when the user's voice began or ended among them.
    pub fn judge(&mut self, now: Instant) -> Option<bool> {
        let was = self.near;
        while let Some(frame) = self.pending.front().copied() {
            let far_in = self.far_until.is_some_and(|until| until >= frame.at + LEAD);
            if !far_in && now < frame.at + FAR_LATE {
                break;
            }
            self.pending.pop_front();
            self.frame(frame);
        }
        (self.near != was).then_some(self.near)
    }

    fn frame(&mut self, frame: Frame) {
        if self.smooth.len() == SMOOTH {
            self.smooth.pop_front();
        }
        self.smooth.push_back(frame.power);
        let mic = power_db(self.smooth.iter().sum::<f32>() / self.smooth.len() as f32);
        let window = frame.at.checked_sub(LOOKBACK).unwrap_or(frame.at)..=frame.at + LEAD;
        let far = self.far.iter().filter(|(at, _)| window.contains(at)).map(|(_, db)| *db).fold(-120.0, f32::max);
        let over = mic - far - self.coupling;
        let reading = Reading { mic, far, coupling: self.coupling, over };
        // A fresh coupling has not learned what the speakers leave yet: nothing over them is the user's.
        let fresh = far >= FAR_LEARN && self.warm < WARM;
        self.warm += usize::from(fresh);
        let user = frame.voiced && mic >= FLOOR && (far < FAR_QUIET || over >= MARGIN) && !fresh;
        if far >= FAR_LEARN && !user {
            // Only one frame in ten of what is left goes over the coupling.
            let up = mic - far > self.coupling;
            self.coupling += if up { STEP * QUANTILE } else { -STEP * (1.0 - QUANTILE) };
            self.coupling = self.coupling.clamp(COUPLING_RANGE.0, COUPLING_RANGE.1);
        }
        self.recent[self.at] = user;
        self.at = (self.at + 1) % WINDOW;
        self.quiet = if user { 0 } else { self.quiet + 1 };
        if !self.near && self.quiet >= WINDOW {
            // Nothing of a voice in the window: the next one is judged afresh.
            self.peak = None;
        }
        if user && self.peak.is_none_or(|p| over > p.over) {
            self.peak = Some(reading);
        }
        if self.levels.len() == WINDOW {
            self.levels.pop_front();
        }
        self.levels.push_back((frame.at, mic, frame.voiced));
        if !self.near && self.recent.iter().filter(|u| **u).count() >= BEGIN {
            self.near = true;
            self.follow = self.followed();
        } else if self.near && self.quiet >= END {
            self.near = false;
        }
        self.last = Some(reading);
    }

    /// How the voiced frames among the microphone's last [`WINDOW`]
    /// followed the speakers' loudness (smoothed as the microphone is), at
    /// the best delay up to [`LOOKBACK`]. Only when a voice begins: a few
    /// hundred sums.
    fn followed(&self) -> Option<crate::follow::Follow> {
        // A frame whose level is the mean of voiced frames only: the first
        // ones of a voice still have the quiet before it in their mean.
        let all: Vec<_> = self.levels.iter().copied().collect();
        let levels: Vec<(Instant, f32)> = (0..all.len())
            .filter(|&i| i + 1 >= SMOOTH && all[i + 1 - SMOOTH..=i].iter().all(|(_, _, voiced)| *voiced))
            .map(|i| (all[i].0, all[i].1))
            .collect();
        // The same frames the microphone's level is the mean of.
        let span = FRAME_TIME * (SMOOTH as u32 - 1);
        let far = |at: Instant| {
            let from = at.checked_sub(span)?;
            let powers: Vec<f32> = self.far.iter().filter(|(t, _)| (from..=at).contains(t)).map(|(_, db)| 10f32.powf(db / 10.0)).collect();
            (!powers.is_empty()).then(|| power_db(powers.iter().sum::<f32>() / powers.len() as f32))
        };
        crate::follow::follow(&levels, far, LOOKBACK, FRAME_TIME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// s16le of `frames` frames at `dbfs` (a square wave of that RMS).
    fn pcm(dbfs: f32, frames: usize) -> Vec<u8> {
        let amp = (10f32.powf(dbfs / 20.0) * 32768.0) as i16;
        (0..frames * FRAME).flat_map(|i| if i % 2 == 0 { amp } else { -amp }.to_le_bytes()).collect()
    }

    fn mic_frames(dbfs: f32, voiced: bool, frames: usize) -> Vec<(f32, bool)> {
        vec![(10f32.powf(dbfs / 10.0), voiced); frames]
    }

    /// Plays `ms` of the speakers at `far` and the microphone at `mic`
    /// (voiced or not) from `t`, in 96 ms chunks as the recordings hand
    /// them over, the speakers' `lag` later; the voice's turns and when.
    fn run(d: &mut DoubleTalk, t: &mut Instant, ms: u64, far: Option<f32>, mic: f32, voiced: bool, lag: Duration) -> Vec<(u64, bool)> {
        let start = *t;
        let mut turns = Vec::new();
        for _ in 0..ms / 96 {
            *t += Duration::from_millis(96);
            if let Some(far) = far {
                d.far(&pcm(far, 6), *t - lag);
            }
            d.mic(&mic_frames(mic, voiced, 6), *t);
            if let Some(near) = d.judge(*t) {
                turns.push((t.duration_since(start).as_millis() as u64, near));
            }
        }
        turns
    }

    #[test]
    fn a_frame_s_loudness_in_dbfs() {
        assert!((db(&[16384, -16384, 16384, -16384]) - -6.02).abs() < 0.05);
        assert_eq!(db(&[0; 4]), -120.0);
    }

    /// What the canceller left of a long answer is heard as a voice now and
    /// then; the coupling learns it and it is never the user (#1065).
    #[test]
    fn what_the_canceller_leaves_is_never_the_user() {
        let mut d = DoubleTalk::default();
        let mut t = Instant::now();
        for i in 0..60 {
            // What is left follows the speakers (−40 dB of them, give or take
            // 3 dB), heard as a voice now and then, 6 dB louder once in a while.
            let far = if i % 3 == 0 { -14.0 } else { -22.0 };
            let spread = [0.0, 3.0, -3.0, 1.5][i % 4];
            let (mic, voiced) = match i % 5 {
                0 => (far - 40.0 + spread + if i % 15 == 0 { 6.0 } else { 0.0 }, true),
                _ => (far - 46.0 + spread, false),
            };
            assert_eq!(run(&mut d, &mut t, 480, Some(far), mic, voiced, Duration::ZERO), [], "chunk {i}");
        }
        assert!(!d.near());
        let c = d.last.unwrap().coupling;
        assert!(c > -50.0 && c < -25.0, "learned {c}");
    }

    /// 2026-11-11 15:14:39: «Нет, я потом задал другой вопрос» over the answer
    /// at −40 dBFS, the speakers at −20: the user, within half a second.
    #[test]
    fn the_user_over_the_speakers_is_heard_within_half_a_second() {
        let mut d = DoubleTalk::default();
        let mut t = Instant::now();
        run(&mut d, &mut t, 3000, Some(-20.0), -65.0, false, Duration::ZERO);
        let turns = run(&mut d, &mut t, 1500, Some(-20.0), -40.0, true, Duration::ZERO);
        assert_eq!(turns.len(), 1, "{turns:?}");
        assert!(turns[0].1 && turns[0].0 <= 500, "{turns:?}");
        let peak = d.peak.unwrap();
        assert!(peak.over >= MARGIN, "{peak:?}");
        // It ends 1.6 s after they stop, the recogniser's words in by then.
        let turns = run(&mut d, &mut t, 2400, Some(-20.0), -65.0, false, Duration::ZERO);
        assert_eq!(turns.len(), 1, "{turns:?}");
        assert!(!turns[0].1 && (1500..=1800).contains(&turns[0].0), "{turns:?}");
    }

    /// 2026-11-13 14:13:22 (#1377): the cleaned microphone at the speakers'
    /// own level (−16 dBFS against −11) and following their syllables, no
    /// words: still taken for the user (the thresholds are as they were),
    /// but the journal says it followed the speakers; a voice of its own
    /// pace over the same speakers does not.
    #[test]
    fn the_journal_tells_an_echo_that_follows_the_speakers_from_a_voice() {
        // Syllables of the speakers, 16 ms frames: 5 loud, 5 quiet.
        let speakers = |i: usize| if i % 10 < 5 { -11.0 } else { -26.0 };
        let judge = |mic: &dyn Fn(usize) -> (f32, bool)| {
            let mut d = DoubleTalk::default();
            let mut t = Instant::now();
            // Two seconds of the speakers with the canceller working, then what it let through.
            for chunk in 0..40 {
                t += Duration::from_millis(96);
                let far: Vec<u8> = (0..6).flat_map(|k| pcm(speakers(chunk * 6 + k), 1)).collect();
                d.far(&far, t);
                // What the microphone has: 3 frames (48 ms) after the speakers.
                let at = |k: usize| (chunk * 6 + k).saturating_sub(3);
                let frames: Vec<(f32, bool)> =
                    (0..6).map(|k| if chunk < 20 { (speakers(at(k)) - 40.0, false) } else { mic(at(k)) }).map(|(db, v)| (10f32.powf(db / 10.0), v)).collect();
                d.mic(&frames, t);
                if d.judge(t) == Some(true) {
                    return d.follow;
                }
            }
            None
        };
        let echo = judge(&|i| (speakers(i) - 4.0, true)).expect("taken for the user");
        assert!(echo.likeness > 0.95 && echo.lag == Duration::from_millis(48), "{echo:?}");
        // The best of 26 delays over a third of a second: a voice of its own pace may
        // match by chance up to about 0.6; only ≥ 0.9 says «their echo».
        let voice = judge(&|i| (if i % 7 < 4 { -20.0 } else { -24.0 }, true)).expect("the user");
        assert!(voice.likeness < 0.8, "{voice:?}");
    }

    /// #1559: the coupling learned on one output (−30 dB, the leftover at
    /// −50 dBFS with the speakers at −20), then the default output changes
    /// to one the canceller leaves 15 dB more of (−35 dBFS), heard as a
    /// voice. Learned afresh, that is the speakers; kept, it was the user.
    #[test]
    fn a_new_output_is_learned_afresh_not_taken_for_the_user() {
        let after = |changed: bool| {
            let mut d = DoubleTalk::default();
            let mut t = Instant::now();
            run(&mut d, &mut t, 20_000, Some(-20.0), -50.0, false, Duration::ZERO);
            let c = d.last.unwrap().coupling;
            assert!((c + 30.0).abs() < 1.5, "learned {c}");
            if changed {
                d.output_changed();
            }
            (run(&mut d, &mut t, 4000, Some(-20.0), -35.0, true, Duration::ZERO), d)
        };
        let (turns, d) = after(true);
        assert_eq!(turns, [], "the new output's echo is not the user");
        assert!(d.last.unwrap().coupling > -25.0, "learned the new output: {:?}", d.last);
        let (turns, _) = after(false);
        assert!(turns.first().is_some_and(|(_, near)| *near), "without the change told: {turns:?}");
        // A learned coupling louder than a session's start stays; a quieter one starts from there.
        let mut d = DoubleTalk { coupling: -60.0, ..Default::default() };
        d.output_changed();
        assert_eq!(d.coupling, COUPLING_START);
        d.uncancelled();
        d.coupling = -60.0;
        d.output_changed();
        assert_eq!(d.coupling, COUPLING_RAW);
    }

    /// 2026-11-11 15:08:40: «Ну да» over the answer, the quietest of those
    /// talks (−44 dBFS), a second into the speech, nothing learned yet.
    #[test]
    fn the_quietest_user_of_those_talks_is_heard_from_the_start() {
        let mut d = DoubleTalk::default();
        let mut t = Instant::now();
        run(&mut d, &mut t, 960, Some(-20.0), -62.0, false, Duration::ZERO);
        let turns = run(&mut d, &mut t, 768, Some(-20.0), -44.0, true, Duration::ZERO);
        assert!(turns.first().is_some_and(|(ms, near)| *near && *ms <= 500), "{turns:?}");
    }

    #[test]
    fn a_short_sound_over_the_speakers_is_not_a_voice() {
        let mut d = DoubleTalk::default();
        let mut t = Instant::now();
        run(&mut d, &mut t, 2000, Some(-20.0), -65.0, false, Duration::ZERO);
        // A «м» of 0.19 s, loud: not 0.3 s of talking.
        assert_eq!(run(&mut d, &mut t, 192, Some(-20.0), -35.0, true, Duration::ZERO), []);
        assert_eq!(run(&mut d, &mut t, 1000, Some(-20.0), -65.0, false, Duration::ZERO), []);
    }

    #[test]
    fn with_the_speakers_quiet_any_voice_is_the_user() {
        let mut d = DoubleTalk::default();
        let mut t = Instant::now();
        // The output idles: its recording hands nothing over, and the frames wait at most FAR_LATE.
        let turns = run(&mut d, &mut t, 960, None, -50.0, true, Duration::ZERO);
        assert_eq!(turns.len(), 1, "{turns:?}");
        assert!(turns[0].1 && turns[0].0 <= 700, "{turns:?}");
        assert!(d.last.unwrap().far <= -120.0);
        // A quiet room is no voice.
        let mut d = DoubleTalk::default();
        assert_eq!(run(&mut d, &mut t, 960, Some(-80.0), -70.0, false, Duration::ZERO), []);
    }

    /// 2026-11-12 23:39:44: a pause between two sentences of the answer,
    /// the speakers quiet for 0.4 s, and the cleaned microphone at −63 dBFS
    /// called a voice — taken for the user, it cut the answer off (#1329).
    #[test]
    fn a_whisper_of_the_canceller_between_sentences_is_not_the_user() {
        let mut d = DoubleTalk::default();
        let mut t = Instant::now();
        run(&mut d, &mut t, 3000, Some(-20.0), -62.0, false, Duration::ZERO);
        // The pause: the speakers at −59, what is left at −63, voiced.
        assert_eq!(run(&mut d, &mut t, 960, Some(-59.0), -63.0, true, Duration::ZERO), []);
        assert_eq!(run(&mut d, &mut t, 960, Some(-80.0), -58.0, true, Duration::ZERO), [], "nor with the output idle");
        // The user in that pause, at their quietest, still is.
        let turns = run(&mut d, &mut t, 960, Some(-59.0), -44.0, true, Duration::ZERO);
        assert!(turns.first().is_some_and(|(_, near)| *near), "{turns:?}");
    }

    /// The speakers' recording hands its audio over later than the
    /// microphone's: the frames wait for it, and an answer beginning is no voice.
    #[test]
    fn the_speakers_recording_late_still_counts() {
        let mut d = DoubleTalk::default();
        let mut t = Instant::now();
        run(&mut d, &mut t, 960, Some(-80.0), -70.0, false, Duration::ZERO);
        // The answer begins: what is left of it loud and voiced at first, the speakers' audio 90 ms behind.
        assert_eq!(run(&mut d, &mut t, 960, Some(-18.0), -50.0, true, Duration::from_millis(90)), []);
    }

    /// No canceller (echo `text_only`): the raw microphone hears the
    /// speakers 15 dB under them, their words voiced; 30 s of an answer
    /// are never the user — and the user, louder than that, still is.
    #[test]
    fn a_microphone_with_no_canceller_does_not_take_the_speakers_for_the_user() {
        let mut d = DoubleTalk::default();
        d.uncancelled();
        let mut t = Instant::now();
        let mut turns = Vec::new();
        for i in 0..100 {
            // Speech: voiced four chunks of five, the gaps between words quieter.
            let voiced = i % 5 != 4;
            turns.extend(run(&mut d, &mut t, 288, Some(-20.0), if voiced { -35.0 } else { -45.0 }, voiced, Duration::ZERO));
        }
        assert_eq!(turns, [], "the assistant's own voice was the user's");
        let turns = run(&mut d, &mut t, 960, Some(-20.0), -18.0, true, Duration::ZERO);
        assert!(turns.first().is_some_and(|(ms, near)| *near && *ms <= 500), "{turns:?}");
        // A canceller that stops: from then on the microphone is raw again.
        let mut d = DoubleTalk::default();
        run(&mut d, &mut t, 3000, Some(-20.0), -62.0, false, Duration::ZERO);
        d.uncancelled();
        assert_eq!(run(&mut d, &mut t, 3000, Some(-20.0), -35.0, true, Duration::ZERO), []);
    }

    /// A session's first answer: its canceller is new and lets the first
    /// half second through (−15 dB of the speakers, voiced), then leaves
    /// what a working one does. Not the user; a user over the answer later is.
    #[test]
    fn a_new_canceller_letting_the_first_answer_through_is_not_the_user() {
        let mut d = DoubleTalk::default();
        let mut t = Instant::now();
        assert_eq!(run(&mut d, &mut t, 480, Some(-20.0), -35.0, true, Duration::ZERO), []);
        assert_eq!(run(&mut d, &mut t, 3000, Some(-20.0), -62.0, false, Duration::ZERO), []);
        let turns = run(&mut d, &mut t, 960, Some(-20.0), -40.0, true, Duration::ZERO);
        assert!(turns.first().is_some_and(|(ms, near)| *near && *ms <= 500), "{turns:?}");
    }

    /// The volume goes up: the canceller leaves more, and the coupling follows.
    #[test]
    fn the_coupling_follows_the_volume() {
        let mut d = DoubleTalk::default();
        let mut t = Instant::now();
        run(&mut d, &mut t, 3000, Some(-20.0), -66.0, false, Duration::ZERO);
        let low = d.last.unwrap().coupling;
        for _ in 0..10 {
            run(&mut d, &mut t, 288, Some(-20.0), -48.0, false, Duration::ZERO);
            assert_eq!(run(&mut d, &mut t, 96, Some(-20.0), -42.0, true, Duration::ZERO), []);
        }
        let high = d.last.unwrap().coupling;
        assert!(high > low + 10.0, "{low} → {high}");
    }
}
