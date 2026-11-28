// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A piece's sound, kept so that a paused piece goes on from where it was
//! heard: not from the start of its sentence, and never from text made
//! into sound again (#1329). [`Tape`] holds the samples made and how far
//! they went to the player; [`Run`] knows how much of what one player was
//! given has been heard by now; [`overlap`] says how far before that the
//! text wants it to go on from when the voice does not say where its
//! characters sound ([`super::heard::overlap`] when it does) (back to a punctuation mark near, else two
//! words: [`nova_words::overlap`]), and [`resume_point`] puts that in the
//! sound — the pause between words nearest to it. Pure: samples, text and
//! times in, offsets out.

use super::Pcm;
use std::{collections::VecDeque, time::Duration};
use tokio::time::Instant;

/// How much sound before what went to the player is kept: what the pipe and
/// the player still hold when a piece pauses (64 KiB of pipe, 1.4 s at
/// 24 kHz, and the player's own buffer), the overlap before that (five words
/// at most, under 3 s) and [`SNAP`].
const KEEP: Duration = Duration::from_secs(8);
/// How much sound made and not yet given to the player a piece takes in;
/// past it, the piece reads no more of its audio until the player has
/// taken some (#1558). Every voice makes sound faster than it is heard
/// (Soniox 1.3–1.8× real time and more, OpenAI and xAI whole sentences at
/// once), so without it a long text lay on the tape whole: 64 KiB of text
/// ([`super::MAX_TEXT`]) is ~39 minutes of sound, ~110 MB.
///
/// What it must cover is the longest wait for the next sound while this
/// much plays: a fresh Soniox stream's first audio (~0.4 s after its text),
/// the gaps between its chunks (fractions of a second), a REST voice's next
/// sentence (one request, about a second), under load a few times that.
/// Twenty seconds is far past all of them, and small: 0.94 MB of Soniox's
/// 24 kHz mono, 3.8 MB of 48 kHz stereo WAV at most. A pause going back
/// (at most [`KEEP`]) puts more ahead for a while: reading waits meanwhile.
pub const MADE_AHEAD: Duration = Duration::from_secs(20);
/// How far from where the text wants it a pause between words is looked for.
const SNAP: Duration = Duration::from_millis(400);
/// With no pause that near, the quietest step this near: between syllables
/// rather than inside one.
const WORD: Duration = Duration::from_millis(150);
/// A pause between words: this long under [`QUIET`]. Shorter silences are
/// inside a word (the closure of a «к» or «т» is under 100 ms).
const GAP: Duration = Duration::from_millis(120);
/// Below this a stretch of the voice is a pause, dBFS: the voices of NovaOS
/// speak at −25…−10 and their pauses are near digital silence.
const QUIET: f32 = -45.0;
/// The stretch looked at, as the pause is searched for.
const STEP: Duration = Duration::from_millis(10);
/// The sound fades in over this when a piece goes on: no click.
pub const FADE: Duration = Duration::from_millis(15);
/// How much later than it is given the player makes a sample heard
/// (`pw-play --latency`): what it was given in that time was not heard yet.
///
/// It also covers the start of a fresh player (#1399: the clock of what was
/// heard runs from the first write to the pipe, before `pw-play` plays).
/// Measured in the speech journal of 14.11 (55 pieces heard to their end
/// with no pause and no dry moment, `wall_ms − sound_ms` of «a piece
/// ended», load average over 40 for some): from the first write to the
/// player's exit took the sound's length and 12 ms more at the median, 17 ms
/// at the ninth decile, 28 ms at most but for one stall. The player exits
/// when PipeWire has taken its last sample, at most one quantum (2048
/// frames at 48 kHz, 43 ms) before it is heard: so a fresh player's start
/// is 12–55 ms, under this lag, and what was heard is not reckoned ahead of
/// the sound by it. What the output itself adds after PipeWire (an HDMI
/// monitor, a Bluetooth headset) is not in the journal and not counted.
pub const PLAYER_LAG: Duration = Duration::from_millis(60);

/// Bytes a second of `pcm`, and in one sample of all its channels.
fn rates(pcm: Pcm) -> (f64, u64) {
    let frame = 2 * u64::from(pcm.channels.max(1));
    (pcm.rate as f64 * frame as f64, frame)
}

/// The byte offset `d` into sound of `pcm`, on a sample's start.
pub fn bytes(pcm: Pcm, d: Duration) -> u64 {
    let (per_second, frame) = rates(pcm);
    (d.as_secs_f64() * per_second) as u64 / frame * frame
}

/// How long `n` bytes of `pcm` sound.
pub fn length(pcm: Pcm, n: u64) -> Duration {
    Duration::from_secs_f64(n as f64 / rates(pcm).0)
}

/// The samples of a piece made so far, from a little before the place the
/// player was given to the last one made.
#[derive(Debug)]
pub struct Tape {
    pub pcm: Pcm,
    buf: VecDeque<u8>,
    /// The offset of `buf`'s first byte in the piece.
    base: u64,
    /// The offset of the next byte for the player.
    given: u64,
    /// Where it last went on from: paused again before anything after it
    /// was heard, it goes on from there again, no further back.
    went_on: u64,
    /// The furthest it had been heard when it paused: everything before it
    /// has been heard, and what it went back over, twice. Paused again, it
    /// goes back no further than this (#1377): a run of false interruptions
    /// must not say the same words a third time.
    reach: u64,
}

impl Tape {
    pub fn new(pcm: Pcm) -> Self {
        Tape { pcm, buf: VecDeque::new(), base: 0, given: 0, went_on: 0, reach: 0 }
    }

    /// More samples made.
    pub fn push(&mut self, samples: &[u8]) {
        self.buf.extend(samples);
    }

    /// Made in all.
    pub fn made(&self) -> u64 {
        self.base + self.buf.len() as u64
    }

    /// Whether it takes more samples: less than [`MADE_AHEAD`] lies made
    /// ahead of what was given to the player.
    pub fn room(&self) -> bool {
        self.made() - self.given < bytes(self.pcm, MADE_AHEAD)
    }

    /// Given to the player so far (since the last pause: from where it went on).
    pub fn given(&self) -> u64 {
        self.given
    }

    /// Samples made and not given yet: the next ones for the player.
    pub fn ahead(&mut self) -> &[u8] {
        let from = (self.given - self.base) as usize;
        &self.buf.make_contiguous()[from..]
    }

    /// `n` bytes of [`Self::ahead`] went to the player. What lies more than
    /// [`KEEP`] before them is let go.
    pub fn gave(&mut self, n: usize) {
        self.given += n as u64;
        let keep_from = self.given.saturating_sub(bytes(self.pcm, KEEP));
        if keep_from > self.base {
            self.buf.drain(..(keep_from - self.base) as usize);
            self.base = keep_from;
        }
    }

    /// The piece paused when `heard` bytes of it had been heard, and the
    /// text wants it to go on `back` before that ([`Back`]): the next
    /// sample for the player is where it goes on ([`resume_point`], or the
    /// quietest moment of the gap the voice named), which is returned; it
    /// fades in from there. Paused again, it goes back no further than
    /// where the pause before found it: nothing is heard a third time.
    pub fn pause(&mut self, heard: u64, back: Back) -> u64 {
        if heard >= self.made() {
            // Heard to its end: nothing to go on with.
            self.given = self.made();
            return self.given;
        }
        let heard = heard.clamp(self.base, self.given);
        if self.went_on > 0 && heard <= self.went_on {
            self.given = self.went_on;
            return self.given;
        }
        let floor = self.floor(heard);
        self.reach = self.reach.max(heard);
        let samples = self.samples(floor, heard);
        let back = match back {
            Back::Reckoned(back) => {
                let target = heard.saturating_sub(bytes(self.pcm, back)).max(floor);
                resume_point(self.pcm, &samples, floor, target, heard)
            }
            Back::Gap(from, to) => {
                let (from, to) = (bytes(self.pcm, from).clamp(floor, heard), bytes(self.pcm, to).clamp(floor, heard));
                breath(self.pcm, &samples, floor, from, to)
            }
        };
        self.given = back;
        self.went_on = back;
        self.fade_in();
        back
    }

    /// How far back a piece paused with `heard` bytes heard may go: the
    /// overlap of the first pause is as the text wants it; after that, no
    /// further back than where the last pause found it (#1377).
    pub fn floor(&self, heard: u64) -> u64 {
        self.reach.clamp(self.base, heard.clamp(self.base, self.given))
    }

    /// The samples from offset `from` to `to` as numbers.
    fn samples(&mut self, from: u64, to: u64) -> Vec<i16> {
        let buf = self.buf.make_contiguous();
        let (a, b) = ((from - self.base) as usize, (to - self.base) as usize);
        buf[a..b].as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).collect()
    }

    /// The next [`FADE`] for the player rises from silence.
    fn fade_in(&mut self) {
        let from = (self.given - self.base) as usize;
        let (_, frame) = rates(self.pcm);
        let n = (bytes(self.pcm, FADE) as usize).min(self.buf.len() - from);
        let frames = (n / frame as usize).max(1) as f32;
        let buf = self.buf.make_contiguous();
        for (i, s) in buf[from..from + n].as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let gain = ((i * 2 / frame as usize) as f32 / frames).min(1.0);
            let v = (i16::from_le_bytes(*s) as f32 * gain) as i16;
            s.copy_from_slice(&v.to_le_bytes());
        }
    }
}

/// Where a paused piece goes on from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Back {
    /// This long before the place heard, reckoned at the voice's pace
    /// ([`overlap`]): the pause between words nearest to it is looked for.
    Reckoned(Duration),
    /// In the gap before a word, as the voice says where its characters
    /// sound ([`super::heard::overlap`]): from the end of the word before
    /// to the start of this one, into the piece's sound; a breath before
    /// the word ([`breath`]).
    Gap(Duration, Duration),
}

/// Where in the gap `from..to` before a word (byte offsets, `samples`
/// being the piece's from `base`) a piece goes on: at the last [`STEP`]
/// under [`QUIET`] — a breath before the word, no more, however long the
/// gap is (between two sentences it is half a second of silence, and the
/// quietest moment of it may be its start). With no silence in the gap
/// (the words run together), its quietest step; a gap shorter than a step
/// is its end, the word's start.
fn breath(pcm: Pcm, samples: &[i16], base: u64, from: u64, to: u64) -> u64 {
    let (_, frame) = rates(pcm);
    let step = (bytes(pcm, STEP) / 2) as usize;
    let (a, b) = (((from - base) / 2) as usize, (((to - base) / 2) as usize).min(samples.len()));
    if step == 0 || b < a + step {
        return to;
    }
    // Steps counted back from the word's start, so the last one ends at it.
    let steps: Vec<(usize, f32)> = (0..(b - a) / step).map(|k| b - (k + 1) * step).map(|at| (at, crate::doubletalk::db(&samples[at..at + step]))).collect();
    let last_quiet = steps.iter().find(|(_, db)| *db < QUIET).map(|(at, _)| *at);
    let best = last_quiet.or_else(|| steps.iter().min_by(|x, y| x.1.total_cmp(&y.1)).map(|(at, _)| *at)).unwrap_or(b);
    (base + best as u64 * 2) / frame * frame
}

/// How far before the place heard the text wants a piece to go on from:
/// `heard` into its sound, at the voice's pace of `rate` characters a
/// second, the cut fell in its `text` there; [`nova_words::overlap::from`]
/// says where before it to go on from, and that many characters take this long.
pub fn overlap(text: &str, heard: Duration, rate: f32) -> Duration {
    let chars = text.chars().count();
    if chars == 0 || rate <= 0.0 {
        return Duration::ZERO;
    }
    // The pace is a guess: a cut it puts past the end is in the last word, at its last letter.
    let last = text.chars().collect::<Vec<_>>().iter().rposition(|c| c.is_alphanumeric()).unwrap_or(chars - 1);
    let cut = ((heard.as_secs_f32() * rate) as usize).min(last);
    let from = text[..nova_words::overlap::from(text, cut)].chars().count();
    Duration::from_secs_f32(cut.saturating_sub(from) as f32 / rate)
}

/// Where a piece paused when `heard` bytes of it had been heard goes on,
/// the text wanting it at `target` (at most `heard`): the pause between
/// words nearest to it within [`SNAP`] (a breath before the word after
/// it), else the quietest [`STEP`] within [`WORD`] of it; never after
/// `heard`. `samples` are the piece's from `base` to `heard`.
pub fn resume_point(pcm: Pcm, samples: &[i16], base: u64, target: u64, heard: u64) -> u64 {
    let (_, frame) = rates(pcm);
    let step = (bytes(pcm, STEP) / 2) as usize;
    if step == 0 || samples.len() < step {
        return target;
    }
    let at = |sample: usize| base + (sample as u64 * 2) / frame * frame;
    let loud: Vec<f32> = samples.chunks_exact(step).map(crate::doubletalk::db).collect();
    let near = |point: u64, within: Duration| point.abs_diff(target) <= bytes(pcm, within);
    // Each pause: a run of quiet steps long enough to be between words.
    let need = (GAP.as_millis() / STEP.as_millis()) as usize;
    let mut pauses = Vec::new();
    let mut run = 0;
    for (i, db) in loud.iter().enumerate() {
        run = if *db < QUIET { run + 1 } else { 0 };
        let ends = run >= need && loud.get(i + 1).is_none_or(|next| *next >= QUIET);
        if ends {
            // A breath of silence before the word, no more.
            pauses.push(at((i + 1 - need / 2) * step));
        }
    }
    let nearest = |points: &mut dyn Iterator<Item = u64>| points.min_by_key(|p| p.abs_diff(target));
    if let Some(p) = nearest(&mut pauses.into_iter().filter(|p| near(*p, SNAP) && *p <= heard)) {
        return p;
    }
    let quiet = loud.iter().enumerate().map(|(i, db)| (at(i * step), *db)).filter(|(p, _)| near(*p, WORD));
    quiet.min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.abs_diff(target).cmp(&b.0.abs_diff(target)))).map_or(target, |(p, _)| p)
}

/// One player's share of a piece: what it was given and when, so how much
/// of it has been heard. The player takes what it is given at once (a
/// pipe) and plays it at the pace of the sound; given more than it has
/// played, it plays on; given nothing, it waits.
#[derive(Debug, Clone, Copy)]
pub struct Run {
    pcm: Pcm,
    /// The piece's offset this player began at.
    from: u64,
    /// Given to it, bytes.
    given: u64,
    /// When what it was given will have played.
    until: Option<Instant>,
}

impl Run {
    pub fn new(pcm: Pcm, from: u64) -> Self {
        Run { pcm, from, given: 0, until: None }
    }

    /// `n` more bytes went to the player at `now`; how long it had been
    /// without sound before them (it played all it was given and waited).
    pub fn gave(&mut self, n: usize, now: Instant) -> Duration {
        let dry = self.until.map_or(Duration::ZERO, |until| now.saturating_duration_since(until));
        let start = self.until.map_or(now, |until| until.max(now));
        self.until = Some(start + length(self.pcm, n as u64));
        self.given += n as u64;
        dry
    }

    pub fn pcm(&self) -> Pcm {
        self.pcm
    }

    /// The moment all it was given will have been heard.
    pub fn heard_by(&self) -> Option<Instant> {
        self.until.map(|until| until + PLAYER_LAG)
    }

    /// The piece's offset heard by `now`: what was given less what is still
    /// to play, and the player's lag.
    pub fn heard(&self, now: Instant) -> u64 {
        let Some(until) = self.until else { return self.from };
        let left = (until + PLAYER_LAG).saturating_duration_since(now);
        self.from + self.given.saturating_sub(bytes(self.pcm, left))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PCM: Pcm = Pcm { rate: 24_000, channels: 1 };

    /// `ms` of a voice (a square wave at −20 dBFS) or of silence.
    fn sound(ms: u64, loud: bool) -> Vec<i16> {
        let n = (24 * ms) as usize;
        (0..n).map(|i| if !loud { 0 } else if i % 2 == 0 { 3277 } else { -3277 }).collect()
    }

    fn le(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn ms(n: u64) -> u64 {
        bytes(PCM, Duration::from_millis(n))
    }

    #[test]
    fn a_player_has_played_what_it_was_given_less_what_waits_and_its_lag() {
        let t = Instant::now();
        let mut run = Run::new(PCM, ms(1000));
        assert_eq!(run.heard(t), ms(1000), "nothing given: where it began");
        // Two seconds at once into the pipe: it plays them one after another.
        assert_eq!(run.gave(ms(2000) as usize, t), Duration::ZERO, "the first sound: never dry");
        assert_eq!(run.heard_by(), Some(t + Duration::from_millis(2060)));
        assert_eq!(run.heard(t + Duration::from_millis(500)), ms(1000) + ms(500) - ms(60));
        assert_eq!(run.heard(t + Duration::from_secs(5)), ms(3000), "all of it, and no more");
        // Starved for a second: the next sound plays from when it comes.
        assert_eq!(run.gave(ms(1000) as usize, t + Duration::from_secs(3)), Duration::from_secs(1), "dry for a second");
        assert_eq!(run.heard(t + Duration::from_millis(3500)), ms(3000) + ms(500) - ms(60));
    }

    #[test]
    fn the_text_says_how_far_back_a_piece_goes_on_from() {
        let text = "Задача проверит журналы, соберёт отчёт о сбоях в одном файле.";
        // 14 characters a second; cut inside «отчёт» (its 36th character, 2.6 s).
        let back = overlap(text, Duration::from_secs_f32(36.5 / 14.0), 14.0);
        let said_again = "соберёт отч".chars().count() as f32;
        assert!((back.as_secs_f32() - said_again / 14.0).abs() < 0.01, "back to the comma: {back:?}");
        // No mark near: two words and the word cut.
        let text = "Задача проверит журналы всех служб этой машины за последние сутки.";
        let cut = text[..text.find("сутки").unwrap()].chars().count() + 2;
        let back = overlap(text, Duration::from_secs_f32((cut as f32 + 0.5) / 14.0), 14.0);
        assert!((back.as_secs_f32() - "за последние су".chars().count() as f32 / 14.0).abs() < 0.01, "{back:?}");
        // A pace that runs past the end still overlaps the last word.
        assert!(overlap("Готово.", Duration::from_secs(10), 14.0) > Duration::ZERO);
        assert_eq!(overlap("", Duration::from_secs(1), 14.0), Duration::ZERO);
    }

    #[test]
    fn it_goes_on_at_the_pause_between_words_nearest_to_where_the_text_wants() {
        // «…журналы,» 600 ms, a pause of 200 ms (the comma), «соберёт отч…» heard for 700 ms.
        let piece = [sound(600, true), sound(200, false), sound(700, true)].concat();
        // The text wants it 650 ms back, at 850 ms: the comma's pause is near.
        let back = resume_point(PCM, &piece, 0, ms(850), ms(1500));
        assert_eq!(back, ms(740), "a breath before the word after the comma");
        // Wanted far from any pause: the quietest step near, never past what was heard.
        let piece = [sound(300, true), sound(200, false), sound(2000, true)].concat();
        let back = resume_point(PCM, &piece, 0, ms(1900), ms(2500));
        assert!(back.abs_diff(ms(1900)) <= ms(150), "{} ms", back / 48);
        let back = resume_point(PCM, &piece, 0, ms(2500), ms(2500));
        assert!(back <= ms(2500) && back >= ms(2350), "{} ms", back / 48);
        // A silence shorter than a pause between words is inside a word, but quiet.
        let piece = [sound(1000, true), sound(60, false), sound(300, true)].concat();
        let back = resume_point(PCM, &piece, 0, ms(1100), ms(1360));
        assert!(back >= ms(1000) && back < ms(1060), "{} ms", back / 48);
    }

    #[test]
    fn the_tape_gives_on_from_the_resume_point() {
        let mut tape = Tape::new(PCM);
        let piece = [sound(600, true), sound(200, false), sound(700, true)].concat();
        tape.push(&le(&piece));
        let n = tape.ahead().len();
        tape.gave(n);
        assert_eq!(tape.given(), ms(1500));
        // The pipe held the last 300 ms: heard to 1200 ms, the text wants 400 ms more.
        let back = tape.pause(ms(1200), Back::Reckoned(Duration::from_millis(400)));
        assert_eq!(back, ms(740));
        assert_eq!(tape.given(), back);
        assert_eq!(tape.ahead().len() as u64, ms(1500) - back, "what was cut off is given again");
        assert_eq!(tape.pause(ms(1200), Back::Reckoned(Duration::from_millis(400))), back, "paused again at once: the same place");
    }

    /// #1377: «Вы правы, вы уже выбрали продолжение…» paused three times by
    /// false interruptions (the numbers of the journal): the first goes back
    /// to the comma, as approved; the second must not go back there again.
    #[test]
    fn a_run_of_pauses_never_says_the_same_words_a_third_time() {
        let mut tape = Tape::new(PCM);
        // «Вы правы,» 600 ms, the comma's pause 260 ms, then words of 300 ms with 150 ms between.
        let mut piece = vec![sound(600, true), sound(260, false)];
        for _ in 0..10 {
            piece.extend([sound(300, true), sound(150, false)]);
        }
        tape.push(&le(&piece.concat()));
        let give_all = |tape: &mut Tape| {
            let n = tape.ahead().len();
            tape.gave(n);
        };
        // Heard to (paused at, going on from), each time.
        let mut heard = Vec::new();
        give_all(&mut tape);
        let first = tape.pause(ms(1449), Back::Reckoned(Duration::from_millis(731)));
        assert!(first > ms(600) && first < ms(860), "back to the comma: {} ms", first / 48);
        heard.push((0, ms(1449)));
        give_all(&mut tape);
        let second = tape.pause(ms(1695), Back::Reckoned(Duration::from_millis(998)));
        assert!(second >= ms(1449) && second <= ms(1695), "no further back than the first pause found it: {} ms", second / 48);
        heard.push((first, ms(1695)));
        give_all(&mut tape);
        let third = tape.pause(ms(3263), Back::Reckoned(Duration::from_millis(798)));
        assert!(third >= ms(1695) && third < ms(3263), "{} ms", third / 48);
        heard.push((second, ms(3263)));
        heard.push((third, tape.made()));
        // Every 10 ms of the piece is heard at most twice.
        for at in (0..tape.made()).step_by(ms(10) as usize) {
            let times = heard.iter().filter(|(from, to)| (*from..*to).contains(&at)).count();
            assert!(times <= 2, "{} ms heard {times} times: {heard:?}", at / 48);
        }
    }

    /// #1551: the voice says where the word begins; the piece goes on in
    /// the gap before it, at its quietest, not at the pause nearest to a
    /// place reckoned by pace.
    #[test]
    fn a_gap_the_voice_named_is_where_the_piece_goes_on() {
        let mut tape = Tape::new(PCM);
        // «Тесты» 400 ms, 60 ms of quiet, «зелёные» 500 ms, a comma's pause of 300 ms, «сборка» heard for 300 ms.
        let piece = [sound(400, true), sound(60, false), sound(500, true), sound(300, false), sound(300, true)].concat();
        tape.push(&le(&piece));
        let n = tape.ahead().len();
        tape.gave(n);
        // The text wants «зелёные»: its gap is 400–460 ms. No pause between words is there (60 ms is too short for one).
        let back = tape.pause(ms(1500), Back::Gap(Duration::from_millis(400), Duration::from_millis(460)));
        assert!((ms(400)..=ms(460)).contains(&back), "in the gap before the word: {} ms", back / 48);
        // Reckoned 150 ms late, at 610 ms, the same pause would have gone on inside «зелёные».
        let mut reckoned = Tape::new(PCM);
        reckoned.push(&le(&piece));
        let n = reckoned.ahead().len();
        reckoned.gave(n);
        let inside = reckoned.pause(ms(1500), Back::Reckoned(Duration::from_millis(890)));
        assert!(inside > ms(460) && inside < ms(960), "inside the word: {} ms", inside / 48);
        // A gap with no quiet in it (the words run together): the word's start.
        let mut joined = Tape::new(PCM);
        joined.push(&le(&sound(2000, true)));
        let n = joined.ahead().len();
        joined.gave(n);
        assert_eq!(joined.pause(ms(1500), Back::Gap(Duration::from_millis(700), Duration::from_millis(705))), ms(705));
        // Paused again further on, a gap named before what was heard twice is not gone back to (#1377).
        let n = tape.ahead().len();
        tape.gave(n);
        assert_eq!(tape.floor(ms(1550)), ms(1500), "the place the pause before found it");
        let again = tape.pause(ms(1550), Back::Gap(Duration::from_millis(400), Duration::from_millis(460)));
        assert!(again >= ms(1500), "{} ms", again / 48);
    }

    /// Review 14.11: between two sentences the gap is half a second of
    /// silence; the piece goes on a breath before the word, not at the
    /// start of the silence.
    #[test]
    fn a_long_gap_gives_a_breath_before_the_word_not_all_its_silence() {
        let mut tape = Tape::new(PCM);
        // A sentence of 600 ms, 500 ms of silence, the next one heard for 400 ms of its 900.
        let piece = [sound(600, true), sound(500, false), sound(900, true)].concat();
        tape.push(&le(&piece));
        let n = tape.ahead().len();
        tape.gave(n);
        let back = tape.pause(ms(1500), Back::Gap(Duration::from_millis(600), Duration::from_millis(1100)));
        assert_eq!(back, ms(1090), "one step of silence before the word");
        // The voice's start of the word is a little late (30 ms into its sound): still the last silence before it.
        let mut tape = Tape::new(PCM);
        tape.push(&le(&piece));
        let n = tape.ahead().len();
        tape.gave(n);
        let back = tape.pause(ms(1500), Back::Gap(Duration::from_millis(600), Duration::from_millis(1130)));
        assert!(back.abs_diff(ms(1090)) <= 2, "{back}");
    }

    /// Review 14.11: paused again with no word begun since the last pause,
    /// the piece went on from the floor itself — the middle of the word that
    /// pause cut. It goes on at the pause between words after it.
    #[test]
    fn paused_again_with_no_new_word_it_goes_on_between_words_not_at_the_floor() {
        let mut tape = Tape::new(PCM);
        // Words of 300 ms with 150 ms between them.
        let piece: Vec<i16> = (0..8).flat_map(|_| [sound(300, true), sound(150, false)].concat()).collect();
        tape.push(&le(&piece));
        let n = tape.ahead().len();
        tape.gave(n);
        // The first pause: heard to 1000 ms, inside the third word (900–1200).
        tape.pause(ms(1000), Back::Reckoned(Duration::from_millis(500)));
        let n = tape.ahead().len();
        tape.gave(n);
        // The second, at 1500 ms: the floor is 1000 ms; the pause between words after it is at 1200–1350.
        let back = tape.pause(ms(1500), Back::Reckoned(Duration::from_millis(500)));
        assert!(back >= ms(1200) && back <= ms(1350), "between the words, not at the floor: {} ms", back / 48);
    }

    #[test]
    fn a_piece_going_on_inside_a_word_fades_in() {
        let mut tape = Tape::new(PCM);
        tape.push(&le(&sound(2000, true)));
        let n = tape.ahead().len();
        tape.gave(n);
        let back = tape.pause(ms(1500), Back::Reckoned(Duration::from_millis(300)));
        assert!(back.abs_diff(ms(1200)) <= ms(150), "{} ms", back / 48);
        let ahead: Vec<i16> = tape.ahead().as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).collect();
        assert_eq!(ahead[0], 0, "from silence, no click");
        assert!(ahead[100].unsigned_abs() < 3277 / 2, "rising");
        assert_eq!(ahead[24 * 20].unsigned_abs(), 3277, "whole after the fade");
        // Heard to its end before the pause: nothing is said again.
        let mut whole = Tape::new(PCM);
        whole.push(&le(&sound(500, true)));
        let n = whole.ahead().len();
        whole.gave(n);
        assert_eq!(whole.pause(ms(500), Back::Reckoned(Duration::from_millis(300))), ms(500));
        assert!(whole.ahead().is_empty());
    }

    #[test]
    fn the_tape_keeps_only_a_little_before_what_was_given() {
        let mut tape = Tape::new(PCM);
        tape.push(&le(&sound(20_000, true)));
        let n = tape.ahead().len();
        tape.gave(n);
        assert_eq!(tape.made(), ms(20_000));
        assert!(tape.buf.len() as u64 <= ms(8000), "bounded: {}", tape.buf.len());
        // Asked to go back past what is kept, it goes back as far as it can.
        let back = tape.pause(0, Back::Reckoned(Duration::ZERO));
        assert!(back >= ms(12_000));
    }
}
