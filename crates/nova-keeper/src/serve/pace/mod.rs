// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Печать по буквам»: the programs' output passed on to the terminal a
//! letter at a time instead of in chunks, purely for the look of it. The
//! programs never wait — the pump reads the PTY as fast as ever; only what
//! the terminal shows is held back, and never longer than the speed's lag:
//! a long output is typed faster, a flood ([`FLOOD`]) goes at once. A
//! program that draws its screen rather than writes text (anything in the
//! alternate screen, cursor moves, erasing — [`scan`]) goes at once too,
//! and so does output right after such drawing ([`HOLD`]), so full-screen
//! programs neither flicker nor lag. A line being redrawn (the shell's on
//! Enter, a progress bar) goes at once to its end; what follows is typed.
//! The shell's prompt is shown whole when the typing reaches it.
//! Nothing ticks while nothing waits:
//! the pump sleeps until [`Pacer::due`].

mod scan;

use nova_keep::typing::Typing;
use scan::Kind;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// More waiting than this is a flood (a build, `cat` of a big file): it is
/// shown at once, and typing starts again with the next output.
pub const FLOOD: usize = 16 * 1024;

/// Output this soon after the screen was drawn belongs to the drawing: a
/// redraw bigger than one read of the PTY comes in parts, and its text
/// must not be typed out between them.
pub const HOLD: Duration = Duration::from_millis(100);

/// The shortest beat: one frame at 120 Hz. More letters than one a beat
/// go out together, so the pump wakes at most this often.
pub const TICK: Duration = Duration::from_micros(8_333);

/// At most this much of a pause is made up at once (the pump was busy).
const CATCH_UP: Duration = Duration::from_millis(100);

/// Output on its way to the terminal at the speed chosen.
pub struct Pacer {
    typing: Option<Typing>,
    /// Bytes not passed on yet, in order.
    queue: Vec<u8>,
    /// When the output waiting came, and how many of its letters are left.
    batches: VecDeque<(Instant, usize)>,
    letters: usize,
    /// Letters owed since the last beat, a fraction of one carried over.
    credit: f64,
    last: Instant,
    due: Option<Instant>,
    /// A unit cut off at the end of the last output, scanned with the next.
    cut: Vec<u8>,
    /// The alternate screen is on (a full-screen program).
    alt: bool,
    drawn: Option<Instant>,
    /// A line is being redrawn: it goes at once up to its newline, unless
    /// none comes within [`HOLD`] of when it was last erased.
    line: Option<Instant>,
    /// Inside the shell's prompt: at the end of the queue (scanned), and
    /// at its start (passed on).
    prompt: bool,
    prompt_out: bool,
    /// Nothing shown on the line yet since the last newline or carriage
    /// return, the prompt aside (scanned): a carriage return after text, with no newline
    /// after it, writes over the line — a progress bar (`wget`, `pv`).
    col0: bool,
}

/// What a piece of output holds.
struct Scanned {
    /// Letters to type: those after `at_once`.
    letters: usize,
    drew: bool,
    /// How many bytes from the start of the scan (the cut unit included)
    /// go at once, being a line redrawn; whether a prompt is open there.
    at_once: usize,
    prompt_at_once: bool,
}

impl Pacer {
    pub fn new(typing: Option<Typing>) -> Self {
        let (queue, batches, cut) = (Vec::new(), VecDeque::new(), Vec::new());
        let (last, prompt, prompt_out) = (Instant::now(), false, false);
        Self { typing, queue, batches, letters: 0, credit: 0.0, last, due: None, cut, alt: false, drawn: None, line: None, prompt, prompt_out, col0: true }
    }

    /// When the next letters are due; `None` while nothing waits.
    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Typing changed in Settings; off passes on what waits at once.
    pub fn set(&mut self, typing: Option<Typing>, out: &mut Vec<u8>) {
        self.typing = typing;
        if typing.is_none() {
            self.flush(out);
            self.cut.clear();
            // Not followed while off.
            (self.prompt, self.prompt_out, self.col0) = (false, false, true);
        }
    }

    /// The programs wrote `bytes`: what may be shown now goes to `out`.
    pub fn push(&mut self, bytes: &[u8], now: Instant, out: &mut Vec<u8>) {
        if self.typing.is_none() {
            out.extend_from_slice(bytes);
            return;
        }
        let was_alt = self.alt;
        let cut = self.cut.len();
        if self.line.is_some_and(|t| now.duration_since(t) >= HOLD) {
            self.line = None;
        }
        let Scanned { letters, drew, at_once, prompt_at_once } = self.scan(bytes, now);
        let mut was_empty = self.queue.is_empty();
        self.queue.extend_from_slice(bytes);
        if drew {
            self.drawn = Some(now);
        }
        let drawing = drew || was_alt || self.alt || self.drawn.is_some_and(|t| now.duration_since(t) < HOLD);
        if drawing || self.queue.len() > FLOOD {
            return self.flush(out);
        }
        if at_once > 0 {
            // The line redrawn goes at once, and what waited before it.
            let start = self.queue.len() - bytes.len();
            let rest = self.queue.split_off(start + at_once.saturating_sub(cut).min(bytes.len()));
            self.flush(out);
            self.queue = rest;
            self.prompt_out = prompt_at_once;
            was_empty = true;
        }
        if letters > 0 {
            self.batches.push_back((now, letters));
            self.letters += letters;
        }
        if was_empty {
            // The first letter of new output shows at once: a key's echo
            // is never late.
            (self.last, self.credit) = (now, 1.0);
        }
        self.beat(now, out);
    }

    /// The beat is due: pass on the letters owed by `now`.
    pub fn beat(&mut self, now: Instant, out: &mut Vec<u8>) {
        let Some(typing) = self.typing else { return self.flush(out) };
        if self.letters == 0 {
            return self.flush(out);
        }
        let oldest = self.batches.front().map_or(now, |b| b.0);
        let left = (oldest + typing.lag).saturating_duration_since(now).max(TICK);
        let rate = typing.cps.max(self.letters as f64 / left.as_secs_f64());
        self.credit += rate * now.saturating_duration_since(self.last).min(CATCH_UP).as_secs_f64();
        self.last = now;
        let mut owed = self.credit.floor() as usize;
        self.credit -= owed as f64;
        let mut at = 0;
        while at < self.queue.len() {
            match scan::unit(&self.queue[at..]) {
                Some((n, Kind::Letter)) if self.prompt_out => at += n,
                Some((_, Kind::Letter)) if owed == 0 => break,
                Some((n, Kind::Letter)) => {
                    owed -= 1;
                    at += n;
                    self.typed_one();
                }
                Some((n, kind @ (Kind::PromptOn | Kind::PromptOff))) => {
                    self.prompt_out = kind == Kind::PromptOn;
                    at += n;
                }
                Some((n, _)) => at += n,
                // Cut off at the end: no letter follows; it goes as it is.
                None => at = self.queue.len(),
            }
        }
        out.extend(self.queue.drain(..at));
        // Nothing left to type (a letter counted twice across a cut is
        // no reason to keep beating).
        if self.letters == 0 || self.queue.is_empty() {
            return self.flush(out);
        }
        let to_next = ((1.0 - self.credit).max(0.0) / rate).min(1.0);
        self.due = Some(now + Duration::from_secs_f64(to_next).max(TICK));
    }

    /// Pass on everything waiting.
    pub fn flush(&mut self, out: &mut Vec<u8>) {
        out.append(&mut self.queue);
        self.prompt_out = self.prompt;
        self.batches.clear();
        (self.letters, self.credit, self.due) = (0, 0.0, None);
    }

    /// One letter shown: the oldest output has one less waiting.
    fn typed_one(&mut self) {
        self.letters = self.letters.saturating_sub(1);
        if let Some(front) = self.batches.front_mut() {
            front.1 -= 1;
            if front.1 == 0 {
                self.batches.pop_front();
            }
        }
    }

    /// Count the letters of `bytes`, note whether they draw the screen (the
    /// alternate screen followed as it comes and goes) and how much of them
    /// is a line redrawn.
    fn scan(&mut self, bytes: &[u8], now: Instant) -> Scanned {
        let joined;
        let mut b = if self.cut.is_empty() {
            bytes
        } else {
            joined = [std::mem::take(&mut self.cut).as_slice(), bytes].concat();
            &joined[..]
        };
        let (mut letters, mut drew, mut at, mut at_once) = (0, false, 0, 0);
        let mut prompt_at_once = self.prompt;
        while !b.is_empty() {
            let Some((n, kind)) = scan::unit(b) else {
                // A unit this long is no unit; it is not carried.
                if b.len() < 4096 {
                    self.cut = b.to_vec();
                }
                break;
            };
            // The prompt is the shell's own (readline redraws it after a
            // carriage return): its text is no bar's.
            let over = b[0] == b'\r' && !self.col0 && !self.prompt && b.get(1).is_some_and(|&c| c != b'\n');
            if kind == Kind::Line || over {
                self.line = Some(now);
            }
            match b[0] {
                b'\r' | b'\n' => self.col0 = true,
                _ if kind == Kind::Letter && !self.prompt => self.col0 = false,
                _ => {}
            }
            at += n;
            let in_line = self.line.is_some();
            if kind == Kind::PromptOn || kind == Kind::PromptOff {
                self.prompt = kind == Kind::PromptOn;
            }
            if in_line {
                (at_once, letters, prompt_at_once) = (at, 0, self.prompt);
                if b[0] == b'\n' {
                    self.line = None;
                }
            }
            match kind {
                Kind::Letter if !in_line && !self.prompt => letters += 1,
                Kind::Letter | Kind::Flow | Kind::Line | Kind::PromptOn | Kind::PromptOff => {}
                Kind::Draw => drew = true,
                Kind::AltOn | Kind::AltOff => (self.alt, drew) = (kind == Kind::AltOn, true),
            }
            b = &b[n..];
        }
        Scanned { letters, drew, at_once, prompt_at_once }
    }
}

#[cfg(test)]
mod tests;
