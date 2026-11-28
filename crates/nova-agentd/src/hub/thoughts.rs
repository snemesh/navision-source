// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which thoughts of the dispatcher's news its secretary told the person, and which they heard
//! (`docs/system-brain/secretary.md`, «Учёт сказанного»). Asked 25.11: the secretary is to know where it was cut off
//! and what thought was left unsaid, not keep it in its head.
//!
//! Each thought the secretary is brought (a part of the dispatcher's answer, a `tell_user`) gets a mark, `[#N]`
//! ([`Thoughts::give`]); the secretary begins what it says of a thought with that mark. The service takes the marks
//! out of its text before anything is journaled — so no window, phone or chat ever shows or speaks them — and keeps
//! where each stood ([`Thoughts::text`]). A turn's end makes a marked thought said; what the window says the person
//! did not hear ([`super::Hub::unheard`]) makes the thought it broke off in cut, with what they heard of it, and the
//! ones after it missed. The thoughts the person did not hear go ahead of the secretary's next message
//! ([`Hub::thoughts_ahead`]), once; one it skipped is told back to it at once, once ([`Hub::thoughts_turn_over`]).
//! Listed and still not told at the end of the next turn, a thought is let go: the person moved on or said stop.

use super::Hub;
use crate::words::secretary as say;
use nova_agent::wire::Item;

/// The mark of thought `n`, as the secretary is given it and writes it.
pub(super) fn mark(n: u32) -> String {
    format!("[#{n}]")
}

/// Thoughts kept at most: the oldest go first. A talk's news, not a log: one answer has a few, and the said ones go
/// at the next turn.
const KEPT: usize = 40;

/// Digits of a mark at most: past it, what looked like a mark is text.
const MARK_DIGITS: usize = 6;

#[derive(Debug, Clone, PartialEq)]
enum State {
    /// Brought, not told yet.
    Given,
    /// Told whole, as far as the service knows.
    Said,
    /// Broken off in: what the person heard of it.
    Cut(String),
    /// Not reached before the person spoke or the speech stopped.
    Missed,
    /// The secretary was given it and did not tell it.
    Skipped,
    /// Listed again and still not told: let go.
    Dropped,
}

#[derive(Debug)]
struct Thought {
    n: u32,
    text: String,
    state: State,
    /// Told back to the secretary as not heard: the next turn tells it or lets it go.
    listed: bool,
}

impl Thought {
    fn unsaid(&self) -> bool {
        matches!(self.state, State::Given | State::Cut(_) | State::Missed | State::Skipped)
    }

    fn line(&self) -> String {
        match &self.state {
            State::Cut(heard) => say::cut_thought(&mark(self.n), &self.text, heard),
            _ => format!("{} {}", mark(self.n), self.text),
        }
    }
}

/// A secretary's thoughts ([`super::Slot`]); the rest of its slot keeps none.
#[derive(Debug, Default)]
pub(super) struct Thoughts {
    last: u32,
    list: Vec<Thought>,
    /// What the secretary wrote this turn, marks taken out, and where each mark stood in it (characters).
    spoken: String,
    marks: Vec<(u32, usize)>,
    /// The message being written, and a mark begun at a piece's end.
    message: Option<String>,
    pending: String,
    /// Where in `spoken` the person stopped hearing, once the window said.
    heard_to: Option<usize>,
}

enum Mark {
    Whole(u32, usize),
    Partial,
    No,
}

/// What `tail` (from a `[` or a `#`) begins with: a whole mark and its length, the start of one, or none. A bare
/// `#N` is one only before a space (the eval of 25.11: a fast model now and then drops the brackets, and the mark would
/// be spoken); whether `N` is a thought given is [`Thoughts::text`]'s to know.
fn parse(tail: &str) -> Mark {
    let (bare, rest) = match tail.strip_prefix("[#") {
        Some(rest) => (false, rest),
        None if tail == "[" => return Mark::Partial,
        None => match tail.strip_prefix('#') {
            Some(rest) => (true, rest),
            None => return Mark::No,
        },
    };
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if digits > MARK_DIGITS {
        return Mark::No;
    }
    let len = tail.len() - rest.len() + digits;
    let n = || rest[..digits].parse().ok();
    match (rest[digits..].chars().next(), bare) {
        (None, _) => Mark::Partial,
        (Some(']'), false) if digits > 0 => n().map_or(Mark::No, |n| Mark::Whole(n, len + 1)),
        (Some(' '), true) if digits > 0 => n().map_or(Mark::No, |n| Mark::Whole(n, len)),
        _ => Mark::No,
    }
}

/// The letters and digits of `text`, lowercased, each with the character index it stands at.
fn letters(text: &str) -> Vec<(char, usize)> {
    text.chars().enumerate().filter(|(_, c)| c.is_alphanumeric()).flat_map(|(i, c)| c.to_lowercase().map(move |l| (l, i))).collect()
}

/// Letters of what was not heard that find its place in what was said.
const PLACE_LETTERS: usize = 24;

/// Where in `spoken` (characters) `unheard` begins: by letters alone, as the window's speech may have dropped marks
/// of formatting. None: not found.
fn place(spoken: &str, unheard: &str) -> Option<usize> {
    let want: Vec<char> = letters(unheard).into_iter().take(PLACE_LETTERS).map(|l| l.0).collect();
    if want.is_empty() {
        return None;
    }
    let have = letters(spoken);
    let chars: Vec<char> = have.iter().map(|l| l.0).collect();
    (0..chars.len().saturating_sub(want.len() - 1)).rev().find(|&i| chars[i..i + want.len()] == want[..]).map(|i| have[i].1)
}

impl Thoughts {
    /// `parts` brought to the secretary now: each a thought of its own, with its mark, a line each.
    pub(super) fn give(&mut self, parts: Vec<String>) -> String {
        let lines: Vec<String> = parts
            .into_iter()
            .map(|text| {
                self.last += 1;
                let line = format!("{} {text}", mark(self.last));
                self.list.push(Thought { n: self.last, text, state: State::Given, listed: false });
                line
            })
            .collect();
        let extra = self.list.len().saturating_sub(KEPT);
        self.list.drain(..extra);
        lines.join("\n")
    }

    /// A turn of the secretary's begins: the thoughts told before are behind.
    pub(super) fn turn_started(&mut self) {
        self.spoken.clear();
        self.marks.clear();
        self.message = None;
        self.pending.clear();
        self.heard_to = None;
        self.list.retain(|t| !matches!(t.state, State::Said | State::Dropped));
    }

    /// A piece `delta` of the secretary's message `id`: what it says with the marks taken out, where they stood kept.
    pub(super) fn text(&mut self, id: &str, delta: &str) -> String {
        if self.message.as_deref() != Some(id) {
            if self.message.is_some() && !self.spoken.is_empty() {
                self.spoken.push('\n');
            }
            self.message = Some(id.to_string());
            self.pending.clear();
        }
        let whole = std::mem::take(&mut self.pending) + delta;
        let mut out = String::new();
        let mut rest = whole.as_str();
        while let Some(at) = rest.find(['[', '#']) {
            out.push_str(&rest[..at]);
            let tail = &rest[at..];
            // A bare `#N` begins a word, and names a thought given; else it is text.
            let word = out.chars().last().or_else(|| self.spoken.chars().last()).is_none_or(char::is_whitespace);
            let mark = match parse(tail) {
                Mark::Whole(n, _) if tail.starts_with('#') && !(word && self.list.iter().any(|t| t.n == n)) => Mark::No,
                Mark::Partial if tail.starts_with('#') && !word => Mark::No,
                mark => mark,
            };
            match mark {
                Mark::Whole(n, len) => {
                    self.marks.push((n, self.spoken.chars().count() + out.chars().count()));
                    rest = tail[len..].strip_prefix(' ').unwrap_or(&tail[len..]);
                }
                Mark::Partial => {
                    self.pending = tail.to_string();
                    rest = "";
                }
                Mark::No => {
                    out.push_str(&tail[..1]);
                    rest = &tail[1..];
                }
            }
        }
        out.push_str(rest);
        self.spoken.push_str(&out);
        out
    }

    /// The person did not hear `text` of what the secretary said: from where it begins, what it wrote is unheard.
    pub(super) fn unheard(&mut self, text: &str) {
        // Not found: nothing of this turn is known heard — told again rather than lost.
        let at = place(&self.spoken, text).unwrap_or(0);
        self.heard_to = Some(self.heard_to.map_or(at, |was| was.min(at)));
        self.heard();
    }

    /// The thoughts marked this turn, as far as the person heard them.
    fn heard(&mut self) {
        let Some(to) = self.heard_to else { return };
        let len = self.spoken.chars().count();
        for (i, &(n, from)) in self.marks.iter().enumerate() {
            let end = self.marks.get(i + 1).map_or(len, |m| m.1);
            let state = match () {
                _ if end <= to => continue,
                _ if from >= to => State::Missed,
                _ => State::Cut(self.spoken.chars().skip(from).take(to - from).collect::<String>().trim().to_string()),
            };
            if let Some(t) = self.list.iter_mut().find(|t| t.n == n) {
                t.state = if matches!(&state, State::Cut(h) if h.is_empty()) { State::Missed } else { state };
                t.listed = false;
            }
        }
    }

    /// The secretary's turn is over, the message it answered being `asked`: each thought marked is said (until the
    /// window says the person did not hear it), one listed again and still not told is let go, and one it was given
    /// in that message and did not tell is skipped — those it is told back now.
    pub(super) fn turn_over(&mut self, asked: &str) -> Vec<String> {
        self.pending.clear();
        let marked: Vec<u32> = self.marks.iter().map(|m| m.0).collect();
        let mut skipped = Vec::new();
        for t in &mut self.list {
            if marked.contains(&t.n) {
                t.state = State::Said;
                t.listed = false;
            } else if t.listed && t.unsaid() {
                t.state = State::Dropped;
            } else if t.state == State::Given && asked.contains(&mark(t.n)) {
                t.state = State::Skipped;
                t.listed = true;
                skipped.push(t.line());
            }
        }
        self.heard();
        skipped
    }

    /// The thoughts the person did not hear and the secretary was not told of yet: listed once.
    pub(super) fn ahead(&mut self) -> Option<String> {
        let owed: Vec<String> = self
            .list
            .iter_mut()
            .filter(|t| matches!(t.state, State::Cut(_) | State::Missed) && !t.listed)
            .map(|t| {
                t.listed = true;
                t.line()
            })
            .collect();
        (!owed.is_empty()).then(|| say::not_heard(&owed.join(" ")))
    }
}

impl Hub {
    /// What goes ahead of the next message to secretary `id`: the thoughts the person did not hear.
    pub(super) fn thoughts_ahead(&mut self, id: u64) -> Option<String> {
        let slot = self.sessions.get_mut(&id).filter(|s| s.info.voice_of.is_some())?;
        slot.thoughts.ahead()
    }

    /// Secretary `id`'s turn is over: its thoughts settled, and the ones it skipped told back to it once.
    pub(super) fn thoughts_turn_over(&mut self, id: u64) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let Some(of) = slot.info.voice_of else { return };
        let seen = slot.journal.seen();
        let asked = seen.iter().rev().find_map(|e| match &e.item {
            Item::User { text, .. } => Some(text.as_str()),
            _ => None,
        });
        let skipped = slot.thoughts.turn_over(asked.unwrap_or_default());
        if !skipped.is_empty() {
            tracing::info!(id, count = skipped.len(), "secretary: thoughts it did not tell, told back to it");
            slot.updates.warn(of, say::skipped(&skipped.join(" ")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(t: &mut Thoughts, parts: &[&str]) -> String {
        t.give(parts.iter().map(|p| p.to_string()).collect())
    }

    #[test]
    fn marks_are_taken_out_of_what_is_said_even_split_across_pieces() {
        let mut t = Thoughts::default();
        assert_eq!(given(&mut t, &["Ленты без ключей.", "Техас по заявке."]), "[#1] Ленты без ключей.\n[#2] Техас по заявке.");
        t.turn_started();
        let said = [t.text("m", "[#1] Ленты уже работают. ["), t.text("m", "#2] Для Техаса "), t.text("m", "нужна заявка, [x] и всё.")].concat();
        assert_eq!(said, "Ленты уже работают. Для Техаса нужна заявка, [x] и всё.");
        // Without its brackets, a mark of a thought given is one too; any other «#» is text.
        assert_eq!(t.text("m", " #2 Ещё раз. Задача #7 и #9 "), " Ещё раз. Задача #7 и #9 ");
        assert_eq!(t.marks.iter().map(|m| m.0).collect::<Vec<_>>(), [1, 2, 2]);
        assert!(t.turn_over("[обновления задач]\n[#1] …\n[#2] …").is_empty(), "both told");
        assert!(t.ahead().is_none(), "heard whole: nothing owed");
    }

    #[test]
    fn a_cut_tells_which_thought_broke_off_and_what_of_it_was_heard() {
        let mut t = Thoughts::default();
        given(&mut t, &["Ленты без ключей.", "Техас по заявке.", "Луизиана по регистрации."]);
        t.turn_started();
        t.text("m", "[#1] Ленты работают. [#2] Для Техаса нужна заявка от компании. [#3] Луизиана — регистрация.");
        assert!(t.turn_over("[#1] [#2] [#3]").is_empty());
        // The voice broke off in «заявка»: the window says what was not heard from that word on.
        t.unheard("заявка от компании. Луизиана — регистрация.");
        let ahead = t.ahead().expect("owed");
        assert!(ahead.contains("[#2] Техас по заявке.") && ahead.contains("«Для Техаса нужна»"), "{ahead}");
        assert!(ahead.contains("[#3] Луизиана по регистрации.") && !ahead.contains("[#1]"), "{ahead}");
        assert!(t.ahead().is_none(), "listed once");
        // Its next turn tells the cut one and not the missed one: the missed one is let go.
        t.turn_started();
        t.text("n", "[#2] Для Техаса нужна заявка от компании.");
        assert!(t.turn_over("[NovaOS: … [#2] … [#3] …]\n\nА платно?").is_empty());
        t.turn_started();
        assert!(t.list.is_empty(), "{:?}", t.list);
    }

    #[test]
    fn a_thought_it_was_given_and_did_not_tell_is_told_back_once() {
        let mut t = Thoughts::default();
        given(&mut t, &["Ленты без ключей.", "Юрист посмотрит TxDOT."]);
        t.turn_started();
        t.text("m", "[#1] Ленты работают.");
        let skipped = t.turn_over("[#1] Ленты без ключей.\n[#2] Юрист посмотрит TxDOT.");
        assert_eq!(skipped, ["[#2] Юрист посмотрит TxDOT."]);
        t.turn_started();
        t.text("n", "Хорошо.");
        assert!(t.turn_over("[#2] …").is_empty(), "not told back twice");
        t.turn_started();
        assert!(t.list.is_empty(), "let go: {:?}", t.list);
    }

    #[test]
    fn news_not_yet_brought_to_it_is_no_skip_and_nothing_heard_is_all_missed() {
        let mut t = Thoughts::default();
        given(&mut t, &["Ленты без ключей."]);
        t.turn_started();
        t.text("m", "Слушаю.");
        assert!(t.turn_over("стоп").is_empty(), "the news waits in its queue: not given to it yet");
        given(&mut t, &["Техас по заявке."]);
        t.turn_started();
        t.text("m", "[#1] Ленты работают. [#2] Техас по заявке.");
        t.turn_over("[#1] [#2]");
        t.unheard("что-то другое, чего не было");
        let ahead = t.ahead().expect("owed");
        assert!(ahead.contains("[#1]") && ahead.contains("[#2]"), "not found: told again rather than lost: {ahead}");
    }
}
