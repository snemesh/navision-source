// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What of one streamed direct turn went to the phone (docs/phone/b2-voice-direct.md, «Streamed replies»): its pieces
//! numbered in a row from 0 — the quick voice's phrases while the agent has written nothing, then the reply's pieces
//! (clauses or a few words, `nova_words::speech::Chunker::clauses`) as they are taken — and the reply's text as the
//! phone has it, within `MAX_REPLY`; what does not fit is kept as unheard.
use nova_phone::app::voice::Down;
use nova_phone::app::voice_direct::{PieceKind, Turn, MAX_REPLY};

/// Letters of a quick phrase sent at most: what the Hub keeps of one (`hub::quick::PHRASE_CHARS`), far below the
/// wire's bound.
const QUICK_CHARS: usize = 200;

pub(super) struct Stream {
    pub(super) utterance: u32,
    /// The journal seq of the phrase's entry: a quick phrase on it names it (`Message::Quick::about`).
    pub(super) about: u64,
    /// TTS keys asked for the turn while it is taken, each single-use (`super::direct::MAX_TURN_KEYS` at most).
    pub(super) keys: u32,
    /// The agent wrote something in the turn (even what may still be `[молчу]`): a quick phrase is late from now on,
    /// as the window's (`nova-brain` `talk::quick`, `quick_answered`).
    pub(super) answered: bool,
    /// The line that a card waits went (`super::waiting`): a quick phrase after it is late, as the window drops one
    /// while its own line for a card is said.
    pub(super) waited: bool,
    pieces: u32,
    /// Reply pieces looked at, sent or past the bound.
    taken: usize,
    /// The reply as sent, pieces joined as the whole reply joins them (`direct::fit`).
    text: String,
    rest: String,
}

impl Stream {
    pub(super) fn new(utterance: u32, about: u64) -> Self {
        Self { utterance, about, keys: 0, answered: false, waited: false, pieces: 0, taken: 0, text: String::new(), rest: String::new() }
    }

    pub(super) fn pieces(&self) -> u32 { self.pieces }
    /// The reply sent (the quick phrases are not of it: the Hub was told those as said).
    pub(super) fn text(&self) -> &str { &self.text }
    /// The reply past `MAX_REPLY`: never sent, unheard.
    pub(super) fn rest(&self) -> &str { &self.rest }
    /// A piece of the reply was taken, or a card's line went: a quick phrase is late from now on.
    pub(super) fn begun(&self) -> bool { self.taken > 0 || self.answered || self.waited }

    fn piece(&mut self, turn: Turn, kind: PieceKind, text: String) -> Down {
        let index = self.pieces;
        self.pieces += 1;
        Down::Piece { turn, index, kind, text }
    }

    /// A quick phrase of the turn, before its reply.
    pub(super) fn quick(&mut self, turn: Turn, text: &str) -> Down {
        let text: String = text.trim().chars().take(QUICK_CHARS).collect();
        self.piece(turn, PieceKind::Quick, text)
    }

    /// The reply's pieces taken so far, message by message (each message's in order; only ever more of them): the
    /// ones not sent yet go, in order, while the reply stays within `MAX_REPLY`.
    pub(super) fn sentences<'a>(&mut self, turn: Turn, messages: impl Iterator<Item = &'a [String]>) -> Vec<Down> {
        let mut out = vec![];
        let mut n = 0;
        for (m, sentences) in messages.enumerate() {
            for (i, s) in sentences.iter().enumerate() {
                n += 1;
                if n <= self.taken { continue; }
                self.taken = n;
                let (sep, kind) = match (self.text.is_empty(), i == 0 && m > 0) {
                    (true, _) => ("", PieceKind::Words),
                    (false, true) => ("\n\n", PieceKind::Paragraph),
                    (false, false) => (" ", PieceKind::Words),
                };
                if self.rest.is_empty() && self.text.len() + sep.len() + s.len() <= MAX_REPLY {
                    self.text.push_str(sep);
                    self.text.push_str(s);
                    out.push(self.piece(turn, kind, s.clone()));
                } else {
                    if !self.rest.is_empty() { self.rest.push(' '); }
                    self.rest.push_str(s);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(d: &[Down]) -> Vec<(u32, PieceKind, &str)> {
        d.iter().map(|d| match d { Down::Piece { index, kind, text, .. } => (*index, *kind, text.as_str()), o => panic!("{o:?}") }).collect()
    }

    #[test]
    fn pieces_are_numbered_in_a_row_and_each_sentence_goes_once() {
        let mut s = Stream::new(0, 7);
        let t = [1; 32];
        assert!(!s.begun());
        let q = [s.quick(t, "  Секунду, гляну. ")];
        assert_eq!(texts(&q), [(0, PieceKind::Quick, "Секунду, гляну.")]);
        let first = vec!["Две задачи.".to_string()];
        assert_eq!(texts(&s.sentences(t, [first.as_slice()].into_iter())), [(1, PieceKind::Words, "Две задачи.")]);
        let first = vec!["Две задачи.".to_string(), "Обе ваши.".to_string()];
        let second = vec!["Ещё одна.".to_string()];
        let out = s.sentences(t, [first.as_slice(), second.as_slice()].into_iter());
        assert_eq!(texts(&out), [(2, PieceKind::Words, "Обе ваши."), (3, PieceKind::Paragraph, "Ещё одна.")]);
        assert!(s.sentences(t, [first.as_slice(), second.as_slice()].into_iter()).is_empty(), "nothing twice");
        assert_eq!((s.text(), s.pieces(), s.begun()), ("Две задачи. Обе ваши.\n\nЕщё одна.", 4, true));
    }

    #[test]
    fn the_reply_stays_within_its_bound_and_the_rest_is_kept() {
        let mut s = Stream::new(0, 1);
        let big = format!("{}.", "я".repeat(MAX_REPLY / 2 - 2));
        let all = vec![big.clone(), big.clone(), "Хвост.".to_string()];
        let out = s.sentences([1; 32], [all.as_slice()].into_iter());
        assert_eq!(out.len(), 1);
        assert!(s.text().len() <= MAX_REPLY);
        assert_eq!(s.rest(), format!("{big} Хвост."), "once past the bound, the rest is unheard, in order");
        assert!(out.iter().all(|d| d.encode().is_ok()), "always within the wire's bounds");
        let mut q = Stream::new(0, 1);
        assert!(q.quick([1; 32], &"а".repeat(10_000)).encode().is_ok());
    }
}
