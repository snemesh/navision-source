// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How much of a piece's text has been heard. A voice that says where each
//! character sounds (Soniox's `return_timestamps`: a [`Mark`] a character,
//! in the order of the text) makes it exact: the characters whose sound
//! ended by the place heard ([`chars`]), and where in the sound the word
//! begins that a paused piece goes on from ([`overlap`]: between two words,
//! never inside one, #1551). A voice without marks is reckoned
//! at the pace learnt ([`crate::said::Said::rate`]), and so the number is
//! told: exact, or a reckoning (`exact` of [`nova_voice::Event::Heard`]). [`Place`] is a piece's
//! place as its player moves, shared with the queue: a piece hushed while
//! it plays is killed at once, and the queue still says how far it got.
//! Pure but for the clock given in.

use super::tape::{length, Back, Run};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::Instant;

/// How far past the place the text is at a character the voice left out
/// is looked for: the voice says the text's own characters in order
/// (checked live 14.11: digits, «3,5», capitals and marks as written); what
/// it may leave out is the space between two parts of a long text, a line's
/// end, a symbol it does not read — a character or two.
const LOOK: usize = 8;
/// The longest a piece may sound, seconds: a time past it in a message is
/// not a time (and would not fit a [`Duration`]).
const LONGEST: f32 = 6.0 * 3600.0;
/// How much of what the clock says was heard is not relied on when the
/// word to go on from is chosen. The clock knows what the player was given
/// and its own lag ([`super::tape::PLAYER_LAG`]), not what the output adds
/// after PipeWire — a Bluetooth headset plays 150–250 ms later. Without
/// this, a pause that fell just after a comma went on from the very next
/// word with nothing said again, and on such an output that word's first
/// syllable — counted as heard, still on its way to the ear — was lost. So
/// the word is chosen as if this much less had been heard: about a
/// syllable, and what is said again grows by at most that.
pub const SURE: Duration = Duration::from_millis(180);

/// A character of the text and when its sound starts and ends, seconds
/// into the piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub ch: char,
    pub start: f32,
    pub end: f32,
}

/// `secs` as a time into a piece: never negative, never past [`LONGEST`].
fn time(secs: f32) -> f32 {
    if secs.is_finite() { secs.clamp(0.0, LONGEST) } else { 0.0 }
}

fn span(secs: f32) -> Duration {
    Duration::from_secs_f32(time(secs))
}

/// A mark that is the text's: how many characters of the text are behind
/// it once it has sounded.
struct Placed {
    chars: usize,
    mark: Mark,
}

/// The marks set against the text.
struct Aligned {
    text: Vec<char>,
    placed: Vec<Placed>,
    /// A character of the voice's was not found in the text where it should
    /// be: the place may be off from there, what is counted is a reckoning.
    strayed: bool,
}

impl Aligned {
    /// The marks of `marks` set against `text`. A mark is the text's next
    /// character; or the next after spaces the voice did not say. A space
    /// of the voice's own is nothing. Any other character is looked for a
    /// little ahead ([`LOOK`]: the voice left something out) and taken
    /// only when the mark after it is the text's character after that one
    /// — a lone look-alike ahead would move the place forward for good
    /// (one stray space said first put 43 characters behind 20 marks).
    fn of(text: &str, marks: &[Mark]) -> Self {
        let text: Vec<char> = text.chars().collect();
        let mut placed = Vec::with_capacity(marks.len());
        let (mut at, mut strayed) = (0, false);
        for (k, mark) in marks.iter().enumerate() {
            let is = |i: usize| text.get(i) == Some(&mark.ch);
            let spaces = text[at.min(text.len())..].iter().take(LOOK).take_while(|c| c.is_whitespace()).count();
            let next = marks.get(k + 1).map(|m| m.ch);
            let found = if is(at) {
                Some(at)
            } else if is(at + spaces) {
                Some(at + spaces)
            } else if mark.ch.is_whitespace() {
                continue;
            } else {
                (1..LOOK).map(|i| at + i).find(|&i| is(i) && next.is_some() && text.get(i + 1).copied() == next)
            };
            match found {
                Some(i) => {
                    at = i + 1;
                    placed.push(Placed { chars: at, mark: *mark });
                }
                None => strayed = true,
            }
        }
        Aligned { text, placed, strayed }
    }

    /// Characters of the text whose sound had ended `heard` seconds into the piece.
    fn heard(&self, heard: f32) -> usize {
        self.placed.iter().take_while(|p| p.mark.end <= heard).last().map_or(0, |p| p.chars)
    }

    /// The placed mark `i` is the first character of a word.
    fn starts_word(&self, i: usize) -> bool {
        let at = self.placed[i].chars - 1;
        !self.text[at].is_whitespace() && (at == 0 || self.text[at - 1].is_whitespace())
    }

    /// The gap before the word that placed mark `i` begins: from the end of
    /// the last character sounded before it to its start.
    fn gap(&self, i: usize) -> (f32, f32) {
        let before = self.placed[..i].iter().rev().find(|p| !p.mark.ch.is_whitespace()).map_or(0.0, |p| p.mark.end);
        (before, self.placed[i].mark.start.max(before))
    }
}

/// Characters of `text` whose sound had ended `heard` into the piece, and
/// whether every character of the voice's was found in the text (else the
/// number is a reckoning).
pub fn chars(text: &str, marks: &[Mark], heard: Duration) -> (usize, bool) {
    let aligned = Aligned::of(text, marks);
    (aligned.heard(heard.as_secs_f32()), !aligned.strayed)
}

/// The marks set against `text`: for each mark found in it, how many of
/// the text's characters have sounded once it ends and when, seconds into
/// the piece; and whether every character of the voice's was found (else
/// the places may be off).
pub fn placed(text: &str, marks: &[Mark]) -> (Vec<(usize, f32)>, bool) {
    let aligned = Aligned::of(text, marks);
    (aligned.placed.iter().map(|p| (p.chars, p.mark.end)).collect(), !aligned.strayed)
}

/// Where in its sound a piece paused `heard` into it goes on from, by the
/// voice's own times: the gap before the word the text wants it to go on
/// from ([`nova_words::overlap::from`]: a mark near, else two words; the
/// word chosen as if [`SURE`] less had been heard) — from the end of the
/// last character sounded before that word to the start of its first one.
/// The piece goes on inside that gap, so never from the middle of a word
/// (#1551: a place reckoned at the voice's pace fell inside «Тесты», and
/// «…ты зелёные» was heard).
///
/// `floor`: it goes back no further than that into its sound (what lies
/// before was heard twice already, #1377). A word that begins before it is
/// not gone back to: the first word that begins after it is, and with none
/// heard since, the pause between words nearest after the floor
/// ([`Back::Reckoned`]) — not the floor itself, the middle of the word the
/// last pause cut.
///
/// `None` without marks, or when the word's own mark is missing
/// ([`super::tape::overlap`] reckons it then).
pub fn overlap(text: &str, marks: &[Mark], heard: Duration, floor: Duration) -> Option<Back> {
    let aligned = Aligned::of(text, marks);
    let total = aligned.text.len();
    if aligned.placed.is_empty() || total == 0 {
        return None;
    }
    let (heard, floor) = (heard.as_secs_f32(), floor.as_secs_f32());
    let cut = aligned.heard(heard - SURE.as_secs_f32()).min(total - 1);
    let from = text[..nova_words::overlap::from(text, cut)].chars().count();
    let word = aligned.placed.iter().position(|p| p.chars == from + 1)?;
    let (mut before, mut begins) = aligned.gap(word);
    if begins < floor {
        let later = (word + 1..aligned.placed.len()).find(|&i| {
            let start = aligned.placed[i].mark.start;
            aligned.starts_word(i) && start >= floor && start <= heard
        });
        let Some(later) = later else { return Some(Back::Reckoned(span(heard - floor))) };
        (before, begins) = aligned.gap(later);
    }
    Some(Back::Gap(span(before.max(floor)), span(begins)))
}

/// Characters of `text` heard `heard` into a piece without marks, at the
/// voice's pace of `rate` characters a second.
pub fn by_pace(text: &str, heard: Duration, rate: f32) -> usize {
    ((heard.as_secs_f32() * rate.max(0.0)) as usize).min(text.chars().count())
}

#[derive(Debug, Default)]
struct Inner {
    marks: Vec<Mark>,
    /// The player now and what it was given.
    run: Option<Run>,
    /// The furthest place heard when no player runs (paused, or not begun).
    reach: Duration,
}

/// A piece's place: its marks as they come and how far its player got.
#[derive(Debug, Clone, Default)]
pub struct Place(Arc<Mutex<Inner>>);

impl Place {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// More marks of the piece: their times never go back.
    pub fn marks(&self, more: impl IntoIterator<Item = Mark>) {
        let mut inner = self.lock();
        for mut mark in more {
            // A time that is no time (a huge or broken number in a message) is the one before it.
            mark.end = time(mark.end).max(inner.marks.last().map_or(0.0, |m| m.end));
            mark.start = time(mark.start).min(mark.end);
            inner.marks.push(mark);
        }
    }

    /// The player was given more: `run` is where it is.
    pub fn runs(&self, run: Run) {
        self.lock().run = Some(run);
    }

    /// The player is gone with the piece heard `heard` into its sound.
    pub fn stopped(&self, heard: Duration) {
        let mut inner = self.lock();
        inner.run = None;
        inner.reach = inner.reach.max(heard);
    }

    /// How far into its sound the piece has been heard by `now`: the
    /// furthest it got (a piece that went back for its overlap says nothing new).
    pub fn heard(&self, now: Instant) -> Duration {
        let inner = self.lock();
        inner.run.map_or(inner.reach, |run| length(run.pcm(), run.heard(now)).max(inner.reach))
    }

    /// Characters of the piece's `text` heard by `now`, and whether its
    /// voice said so, every character of its found in the text (else the
    /// pace of `rate` characters a second, or a place that may be off).
    pub fn chars(&self, text: &str, now: Instant, rate: f32) -> (usize, bool) {
        let heard = self.heard(now);
        // None of it has sounded: that much is known whatever the voice says.
        if heard.is_zero() {
            return (0, true);
        }
        let inner = self.lock();
        if inner.marks.is_empty() {
            return (by_pace(text, heard, rate), false);
        }
        chars(text, &inner.marks, heard)
    }

    /// [`overlap`] with the piece's marks.
    pub fn overlap(&self, text: &str, heard: Duration, floor: Duration) -> Option<Back> {
        overlap(text, &self.lock().marks, heard, floor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::{tape::bytes, Pcm};

    const PCM: Pcm = Pcm { rate: 24_000, channels: 1 };

    /// Each character of `text` sounding `each` seconds, one after another, from `from`.
    fn spoken(text: &str, from: f32, each: f32) -> Vec<Mark> {
        text.chars().enumerate().map(|(i, ch)| Mark { ch, start: from + each * i as f32, end: from + each * (i + 1) as f32 }).collect()
    }

    fn at(secs: f32) -> Duration {
        Duration::from_secs_f32(secs)
    }

    #[test]
    fn the_characters_heard_are_those_whose_sound_ended() {
        let text = "Задача номер 12 закончила работу.";
        let marks = spoken(text, 0.0, 0.1);
        assert_eq!(chars(text, &marks, Duration::ZERO), (0, true));
        assert_eq!(chars(text, &marks, at(0.65)), (6, true), "«Задача»: its sixth character ended at 0.6 s");
        assert_eq!(chars(text, &marks, at(1.55)), (15, true), "digits are characters as written");
        assert_eq!(chars(text, &marks, at(60.0)), (text.chars().count(), true), "all of it");
        assert_eq!(chars(text, &[], at(1.0)).0, 0, "no marks, nothing known");
    }

    #[test]
    fn characters_the_voice_left_out_or_made_up_do_not_lose_the_place() {
        // Two parts of a long text, read by two streams: the space and the line's end between them are not said.
        let text = "Первая часть.\n Вторая часть.";
        let mut marks = spoken("Первая часть.", 0.0, 0.1);
        marks.extend(spoken("Вторая часть.", 2.0, 0.1));
        assert_eq!(chars(text, &marks, at(1.35)), (13, true));
        assert_eq!(chars(text, &marks, at(2.65)), (15 + 6, true), "«Вторая»: past what was left out");
        assert_eq!(chars(text, &marks, at(9.0)), (text.chars().count(), true));
        // A character that is not the text's is skipped: the place stays, the number is a reckoning.
        let text = "Готово, файл сохранён.";
        let mut marks = spoken("Готово", 0.0, 0.1);
        marks.push(Mark { ch: '§', start: 0.6, end: 0.65 });
        marks.extend(spoken(", файл", 0.7, 0.1));
        assert_eq!(chars(text, &marks, at(0.68)), (6, false));
        assert_eq!(chars(text, &marks, at(1.35)), (12, false));
        // A symbol the voice does not read: found again by the two characters after it.
        let text = "Файл **готов** к работе.";
        let marks = spoken("Файл готов к работе.", 0.0, 0.1);
        assert_eq!(chars(text, &marks, at(0.75)), (9, true), "«Файл **го»");
        assert_eq!(chars(text, &marks, at(9.0)), (text.chars().count(), true));
    }

    /// Review 14.11: a space the voice said first, which the text has not
    /// there but has a few characters on, moved the place forward for good:
    /// after 20 marks, 43 characters were «heard».
    #[test]
    fn a_stray_character_that_is_also_ahead_in_the_text_does_not_move_the_place() {
        let text = "Сборка на сервере прошла без ошибок, тесты зелёные, а установка начнётся.";
        let mut marks = vec![Mark { ch: ' ', start: 0.0, end: 0.01 }];
        marks.extend(spoken(text, 0.01, 0.1));
        assert_eq!(chars(text, &marks[..21], at(60.0)), (20, true), "twenty of the text's own characters");
        assert_eq!(chars(text, &marks, at(60.0)), (text.chars().count(), true));
        // A letter the voice made up, the same as one five characters on: not taken for it.
        let text = "Раз два три четыре.";
        let mut marks = spoken("Раз", 0.0, 0.1);
        marks.push(Mark { ch: 'т', start: 0.3, end: 0.35 });
        marks.extend(spoken(" два три", 0.4, 0.1));
        assert_eq!(chars(text, &marks, at(0.38)), (3, false), "«Раз», not «Раз два»");
        assert_eq!(chars(text, &marks, at(60.0)), (11, false), "and on from the right place");
    }

    /// #1551: «Тесты зелёные» went on as «…ты зелёные» — the place of the
    /// word was reckoned at the voice's pace and fell inside it. By the
    /// voice's own times it is the gap before the word, however fast or
    /// slow the words before it were said.
    #[test]
    fn the_overlap_goes_on_in_the_gap_before_a_word_by_the_voices_own_times() {
        // The words before the comma are slow (0.2 s a character), those after it fast (0.05 s).
        let (slow, fast) = ("Задача проверит журналы,", " соберёт отчёт о сбоях в одном файле.");
        let text = format!("{slow}{fast}");
        let mut marks = spoken(slow, 0.0, 0.2);
        let comma = marks.last().unwrap().end;
        marks.extend(spoken(fast, comma, 0.05));
        // Cut inside «о сбоях», well after the comma: back to the comma.
        let heard = at(comma + 0.05 * 18.5);
        let gap = overlap(&text, &marks, heard, Duration::ZERO).unwrap();
        let Back::Gap(from, to) = gap else { panic!("{gap:?}") };
        // From the comma's end to the first character of «соберёт»: the space between them.
        assert!((from.as_secs_f32() - comma).abs() < 1e-3 && (to.as_secs_f32() - (comma + 0.05)).abs() < 1e-3, "{from:?}..{to:?}");
        // No mark near: two words back, to the start of «за».
        let text = "Задача проверит журналы всех служб этой машины за последние сутки.";
        let marks = spoken(text, 0.0, 0.1);
        let cut = text[..text.find("сутки").unwrap()].chars().count();
        let heard = at(0.1 * (cut as f32 + 2.5) + SURE.as_secs_f32());
        let word = text[..text.find("за последние").unwrap()].chars().count();
        let gap = Back::Gap(at(0.1 * (word - 1) as f32), at(0.1 * word as f32));
        let near = |a: Option<Back>, b: Back| match (a, b) {
            (Some(Back::Gap(a, b)), Back::Gap(c, d)) => a.abs_diff(c) < at(1e-3) && b.abs_diff(d) < at(1e-3),
            _ => false,
        };
        assert!(near(overlap(text, &marks, heard, Duration::ZERO), gap), "from the end of «машины» to the start of «за»");
        // The very start of the piece: from its first sound.
        assert_eq!(overlap(text, &marks, at(0.25), Duration::ZERO), Some(Back::Gap(Duration::ZERO, Duration::ZERO)));
        assert_eq!(overlap(text, &[], heard, Duration::ZERO), None, "no marks: the pace reckons it");
        // The word's own mark missing (the voice left it out): the pace reckons it.
        let holed: Vec<Mark> = marks.iter().copied().filter(|m| (m.start - 0.1 * word as f32).abs() > 1e-3).collect();
        assert_eq!(overlap(text, &holed, heard, Duration::ZERO), None);
    }

    /// Review 14.11: a pause right after a comma went on from the very next
    /// word, nothing said again — right only if the clock is: an output
    /// that plays 200 ms late (Bluetooth) had not sounded that word's start
    /// yet. The word is chosen as if [`SURE`] less had been heard.
    #[test]
    fn a_pause_just_after_a_comma_still_says_the_words_before_it_again() {
        let text = "Сборка прошла без ошибок, тесты зелёные, а установка начнётся сразу.";
        let marks = spoken(text, 0.0, 0.05);
        let end_of = |part: &str| 0.05 * text[..text.find(part).unwrap() + part.len()].chars().count() as f32;
        let start_of = |part: &str| 0.05 * text[..text.find(part).unwrap()].chars().count() as f32;
        // The clock says the space after «зелёные,» has just sounded, and 10 ms of «а».
        let heard = at(end_of("зелёные, ") + 0.01);
        let Some(Back::Gap(_, to)) = overlap(text, &marks, heard, Duration::ZERO) else { panic!() };
        assert!((to.as_secs_f32() - start_of("тесты")).abs() < 1e-3, "back to the comma before: {to:?}");
        // Well into the words after the comma: now that comma is the mark near, and «а» is where it goes on.
        let heard = at(end_of("а установ") + SURE.as_secs_f32());
        let Some(Back::Gap(_, to)) = overlap(text, &marks, heard, Duration::ZERO) else { panic!() };
        assert!((to.as_secs_f32() - start_of("а установка")).abs() < 1e-3, "{to:?}");
    }

    /// Review 14.11, #1377 with #1551: paused again, the word the text
    /// wants lies before what was heard twice already. The piece went on
    /// from that floor itself — the place the last pause cut, the middle of
    /// a word. It goes on from the first word that begins after the floor.
    #[test]
    fn paused_again_it_goes_on_from_a_word_that_begins_after_the_floor() {
        let text = "Сборка прошла без ошибок, тесты зелёные, а установка начнётся сразу.";
        let marks = spoken(text, 0.0, 0.1);
        let start_of = |part: &str| 0.1 * text[..text.find(part).unwrap()].chars().count() as f32;
        // The first pause cut it inside «зелёные»; now it is paused inside «начнётся».
        let floor = at(start_of("зелёные") + 0.35);
        let heard = at(start_of("начнётся") + 0.45);
        let Some(Back::Gap(from, to)) = overlap(text, &marks, heard, floor) else { panic!() };
        // The text wants «тесты» (the comma near), which is before the floor: «а», the first word after it.
        assert!((to.as_secs_f32() - start_of("а установка")).abs() < 1e-3, "the start of «а»: {to:?}");
        assert!(from >= floor && from < to, "{from:?}");
        // No word began between the floor and the place heard: the pause between words after the floor is looked for.
        let floor = at(start_of("начнётся") + 0.15);
        assert_eq!(overlap(text, &marks, heard, floor), Some(Back::Reckoned(heard - floor)));
    }

    #[test]
    fn a_piece_without_marks_is_reckoned_at_the_voices_pace() {
        assert_eq!(by_pace("Готово, файл сохранён.", at(1.0), 14.0), 14);
        assert_eq!(by_pace("Готово.", at(10.0), 14.0), 7, "never past its end");
        assert_eq!(by_pace("Готово.", at(1.0), 0.0), 0);
    }

    #[test]
    fn a_place_follows_its_player_and_keeps_the_furthest_it_got() {
        let text = "Раз два три четыре пять.";
        let place = Place::default();
        let t = Instant::now();
        assert_eq!(place.chars(text, t, 14.0), (0, true), "not begun: nothing was heard, for sure");
        place.marks(spoken(text, 0.0, 0.1));
        assert_eq!(place.chars(text, t, 14.0), (0, true));
        // The player is given two seconds of sound at once and plays them.
        let mut run = Run::new(PCM, 0);
        run.gave(bytes(PCM, at(2.0)) as usize, t);
        place.runs(run);
        let lag = crate::speech::tape::PLAYER_LAG;
        assert_eq!(place.chars(text, t + at(0.75) + lag, 14.0), (7, true), "«Раз два»");
        // Paused at 1.1 s, it goes back for its overlap: nothing heard is unheard.
        place.stopped(at(1.1));
        assert_eq!(place.chars(text, t + at(30.0), 14.0), (11, true), "«Раз два три»: it waits");
        let mut again = Run::new(PCM, bytes(PCM, at(0.4)));
        again.gave(bytes(PCM, at(1.6)) as usize, t + at(40.0));
        place.runs(again);
        assert_eq!(place.chars(text, t + at(40.2) + lag, 14.0), (11, true), "over what was heard already");
        assert_eq!(place.chars(text, t + at(41.0) + lag, 14.0), (14, true), "then on");
        // Times that go back (a stream's clock begun anew) never unsort the marks.
        place.marks([Mark { ch: '!', start: 0.05, end: 0.1 }]);
        assert!(place.lock().marks.is_sorted_by(|a, b| a.end <= b.end));
        // Nor does a time that is no time (a huge number in a message) break anything.
        place.marks([Mark { ch: '?', start: f32::NAN, end: 1e30 }, Mark { ch: '!', start: -5.0, end: f32::INFINITY }]);
        let last = *place.lock().marks.last().unwrap();
        assert!(last.end <= LONGEST && last.start >= 0.0 && last.start <= last.end, "{last:?}");
        assert!(place.overlap(text, at(1.0), Duration::ZERO).is_some());
    }
}
