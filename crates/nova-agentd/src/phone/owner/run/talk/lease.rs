// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One phone talk lease as a state machine without I/O (plan R8, b2-voice-port.md and the details agreed with 541 in
//! b2-staging-handoff.md): the phone's `voice::Up` frames, what `nova-voxd` heard and spoke, and the session's
//! journal go in; `Out`s come out — frames to the phone, audio and speeches for `nova-voxd`, the Hub's own talk
//! requests (`Say` heard, `Unheard`, `QuickSaid`). What the window's «Разговор» does on the computer with its
//! microphone (barge-in, echo) the phone does itself and reports as `Cut`; the conversation (whom the words were for,
//! quick phrases, what was unheard) stays the Hub's. Speech is the agent's answer, one speech per message, sentence by
//! sentence (`nova_words::speech::Chunker`, the window's own), at most `AHEAD` of audio ahead of what the phone played;
//! `nova-voxd` gives each speech at most `GIVEN` beyond what went to the phone (`Took`), so a long answer waits in the
//! voice, not here (#1558).
use nova_agent::{wire::{Entry, Item}, Event};
use nova_phone::app::voice::{Codec, Down, LostReason, Up, EGRESS_RATE, INGRESS_FRAME_SAMPLES, INGRESS_RATE, MAX_AUDIO};
use nova_voice::audio::{Chunk, Span};
use nova_words::speech::Chunker;
use std::collections::{BTreeMap, VecDeque};

/// Ingress frames (20 ms) the phone may send unacknowledged: below `nova-voxd`'s `IN_WINDOW` (50), which ends the
/// session past it; half a second of audio covers a phone's network jitter.
pub(crate) const WINDOW: u16 = 25;
/// Speech sent ahead of what the phone confirmed as played, at most (agreed with 541: inside its 120 s budget).
pub(crate) const AHEAD: u64 = 30 * EGRESS_RATE as u64;
/// Speech `nova-voxd` gives a speech beyond what went to the phone, at most: 10 s refills the phone's `AHEAD` faster than
/// it plays (voices make speech faster than it sounds) and costs ~0.5 MB a speech, where a whole 64 KiB answer was ~115 MB.
pub(crate) const GIVEN: u64 = 10 * EGRESS_RATE as u64;
const FRAME_BYTES: usize = 2 * INGRESS_FRAME_SAMPLES as usize;

/// What the lease does next.
#[derive(Debug, PartialEq)]
pub(crate) enum Out {
    Phone(Down),
    /// A 20 ms ingress frame for the voice session.
    Audio { seq: u64, pcm: Vec<u8> },
    /// Frames before `seq` were lost: the voice session ends its phrase there.
    Gap { seq: u64 },
    /// A new speech to the client (`nova-voxd`'s `Sink::Client`) for `utterance`, open while `more`.
    Speak { utterance: u32, text: String, more: bool },
    Append { utterance: u32, text: String, more: bool },
    Hush { utterance: u32 },
    /// `utterance`'s sound before sample `through` went to the phone: `nova-voxd` may give `GIVEN` beyond it.
    Took { utterance: u32, through: u64 },
    /// The person's phrase, to the session as heard words (`Request::Say { heard: true }`).
    Say { text: String },
    Unheard { text: String, cut: bool, rest: bool },
    QuickSaid { turn: u64, text: String },
    /// The lease ends; `Some`: the phone is told why first.
    End(Option<LostReason>),
}

/// A speech of the lease: its text, where its words ended, its chunks still to send and what the phone played.
#[derive(Default)]
struct Speech { text: String, spans: Vec<Span>, pending: VecDeque<Chunk>, ends: Vec<u64>, sent: u64, played: u64, done: bool, told: bool }

/// The agent's message being spoken.
struct Answer { id: String, utterance: Option<u32>, chunker: Chunker, raw: String, held: Vec<String> }

#[derive(Default)]
pub(crate) struct Lease {
    next_seq: Option<u64>,
    next_utterance: u32,
    speeches: BTreeMap<u32, Speech>,
    /// Utterances in the order their chunks go to the phone.
    order: VecDeque<u32>,
    answer: Option<Answer>,
    /// The person cut the turn's rest: nothing more of it is spoken.
    muted: bool,
    /// The turn's agent said something: a quick phrase is late.
    spoke: bool,
    /// The message the person cut and what it streamed since: not said, told to the Hub as unheard when it ends.
    silenced: Option<(String, String)>,
}

impl Lease {
    /// The lease frame the phone gets first.
    pub(crate) fn granted(lease: [u8; 32]) -> Down {
        Down::Lease { lease, window: WINDOW, ingress_rate: INGRESS_RATE, egress_rate: EGRESS_RATE, codec: Codec::Pcm16 }
    }

    /// A frame from the phone. A malformed one ends the lease (the phone broke the contract).
    pub(crate) fn up(&mut self, up: Up) -> Vec<Out> {
        match up {
            Up::Audio { seq, payload, .. } => self.audio(u64::from(seq), payload),
            Up::Discontinuity { seq } => { self.next_seq = Some(u64::from(seq)); vec![Out::Gap { seq: u64::from(seq) }] }
            Up::Played { utterance, through } => {
                if let Some(s) = self.speeches.get_mut(&utterance) {
                    if let Some(end) = s.ends.get(through as usize) { s.played = s.played.max(*end); }
                }
                self.pump()
            }
            Up::Cut { utterance, confirmed, rest } => self.cut(utterance, confirmed, rest),
            Up::Release => vec![Out::End(Some(LostReason::Released))],
            // Words of a direct lease in one that carries audio: the phone broke the contract (`Direct` itself is
            // the serving loop's, before any audio).
            Up::Direct | Up::DirectStream | Up::Phrase { .. } | Up::Key { .. } | Up::CutTurn { .. } | Up::Read { .. } => vec![Out::End(None)],
        }
    }

    fn audio(&mut self, seq: u64, payload: Vec<u8>) -> Vec<Out> {
        if payload.is_empty() || !payload.len().is_multiple_of(FRAME_BYTES) || payload.len() > MAX_AUDIO { return vec![Out::End(None)]; }
        let frames = (payload.len() / FRAME_BYTES) as u64;
        let expected = self.next_seq.unwrap_or(seq);
        let mut out = vec![];
        if seq > expected { out.push(Out::Gap { seq }); }
        for (i, pcm) in payload.chunks(FRAME_BYTES).enumerate() {
            let at = seq + i as u64;
            // A frame sent again (a retry) was taken already.
            if at >= expected { out.push(Out::Audio { seq: at, pcm: pcm.to_vec() }); }
        }
        self.next_seq = Some(expected.max(seq + frames));
        out.push(Out::Phone(Down::Ack { through: (seq + frames - 1) as u32 }));
        out
    }

    /// What the voice session heard: `final_text` and `tail` of a hypothesis, or a finished phrase.
    pub(crate) fn hearing(&mut self, text: String) -> Vec<Out> { vec![Out::Phone(Down::Heard { text, done: false })] }
    pub(crate) fn heard(&mut self, text: String) -> Vec<Out> {
        if text.trim().is_empty() { return vec![]; }
        vec![Out::Phone(Down::Heard { text: text.clone(), done: true }), Out::Say { text }]
    }

    /// A chunk, the spans or the end of `utterance`'s speech, from `nova-voxd`.
    pub(crate) fn chunk(&mut self, utterance: u32, chunk: Chunk) -> Vec<Out> {
        if let Some(s) = self.speeches.get_mut(&utterance) { s.ends.push(chunk.offset + (chunk.pcm.0.len() / 2) as u64); s.pending.push_back(chunk); }
        self.pump()
    }
    pub(crate) fn spans(&mut self, utterance: u32, spans: Vec<Span>) {
        if let Some(s) = self.speeches.get_mut(&utterance) { s.spans.extend(spans); }
    }
    pub(crate) fn spoken(&mut self, utterance: u32) -> Vec<Out> {
        if let Some(s) = self.speeches.get_mut(&utterance) { s.done = true; }
        self.pump()
    }

    /// Audio sent and not yet played, over every speech.
    fn ahead(&self) -> u64 { self.speeches.values().map(|s| s.sent.saturating_sub(s.played)).sum() }

    /// Chunks to the phone in order, within `AHEAD`; a speech whose chunks all went and that `nova-voxd` finished is
    /// told `Spoken`, and the next one starts.
    fn pump(&mut self) -> Vec<Out> {
        let mut out = vec![];
        while let Some(&u) = self.order.front() {
            let ahead = self.ahead();
            let Some(s) = self.speeches.get_mut(&u) else { self.order.pop_front(); continue };
            if let Some(c) = s.pending.front() {
                let len = (c.pcm.0.len() / 2) as u64;
                if ahead > 0 && ahead + len > AHEAD { break; }
                let c = s.pending.pop_front().expect("front");
                s.sent = c.offset + len;
                out.push(Out::Phone(Down::Speech { utterance: u, chunk: c.chunk, sample: c.offset, codec: Codec::Pcm16, payload: c.pcm.0 }));
                out.push(Out::Took { utterance: u, through: s.sent });
            } else if s.done {
                if !s.told { s.told = true; out.push(Out::Phone(Down::Spoken { utterance: u })); }
                self.order.pop_front();
            } else {
                break;
            }
        }
        // Speeches fully played (or cut) and told are forgotten, the latest few kept for a late Cut.
        while self.speeches.len() > 8 {
            let Some((&old, _)) = self.speeches.iter().find(|(u, s)| s.told && !self.order.contains(u)) else { break };
            self.speeches.remove(&old);
        }
        out
    }

    fn cut(&mut self, utterance: u32, confirmed: u32, rest: bool) -> Vec<Out> {
        let Some(s) = self.speeches.get_mut(&utterance) else { return vec![] };
        // `confirmed` is a count of whole chunks heard (0: none).
        let heard_to = confirmed.checked_sub(1).and_then(|c| s.ends.get(c as usize)).copied().unwrap_or(0);
        let chars = s.spans.iter().filter(|p| p.sample <= heard_to).map(|p| p.chars as usize).max().unwrap_or(0);
        let mut unheard: String = s.text.chars().skip(chars).collect();
        s.pending.clear(); s.played = s.sent; s.done = true; s.told = true;
        self.order.retain(|u| *u != utterance);
        // Only this message goes silent (what it had not said yet is unheard too); with `rest`, the turn's rest — the
        // Hub then takes what the turn still writes as unheard itself.
        if let Some(mut a) = self.answer.take_if(|a| a.utterance == Some(utterance)) {
            let mut pending = std::mem::take(&mut a.held);
            pending.extend(a.chunker.finish());
            for p in pending { unheard.push(' '); unheard.push_str(&p); }
            if !rest { self.silenced = Some((a.id, String::new())); }
        }
        self.muted |= rest;
        let mut out = vec![Out::Hush { utterance }];
        if !unheard.trim().is_empty() || rest { out.push(Out::Unheard { text: unheard, cut: chars > 0, rest }); }
        out.extend(self.pump());
        out
    }

    fn open(&mut self, text: String, more: bool) -> (u32, Vec<Out>) {
        let u = self.next_utterance;
        self.next_utterance += 1;
        self.speeches.insert(u, Speech { text: text.clone(), ..Speech::default() });
        self.order.push_back(u);
        (u, vec![Out::Phone(Down::Says { utterance: u, text: text.clone() }), Out::Speak { utterance: u, text, more }])
    }

    fn say(&mut self, sentences: Vec<String>) -> Vec<Out> {
        let mut out = vec![];
        for text in sentences.into_iter().filter(|t| !t.trim().is_empty()) {
            self.spoke = true;
            let opened = self.answer.as_ref().and_then(|a| a.utterance);
            match opened {
                Some(u) => {
                    if let Some(s) = self.speeches.get_mut(&u) { s.text.push(' '); s.text.push_str(&text); }
                    out.push(Out::Phone(Down::Says { utterance: u, text: text.clone() }));
                    out.push(Out::Append { utterance: u, text, more: true });
                }
                None => {
                    let (u, o) = self.open(text, true);
                    if let Some(a) = &mut self.answer { a.utterance = Some(u); }
                    out.extend(o);
                }
            }
        }
        out
    }

    /// The message being spoken ends: its last sentences, then its speech closes (`[молчу]` is never said).
    fn close(&mut self) -> Vec<Out> {
        let Some(a) = self.answer.as_mut() else { return vec![] };
        if nova_agent::wire::is_silent(&a.raw) { self.answer = None; return vec![]; }
        let mut rest = std::mem::take(&mut a.held);
        rest.extend(a.chunker.finish());
        let mut out = self.say(rest);
        if let Some(u) = self.answer.take().and_then(|a| a.utterance) { out.push(Out::Append { utterance: u, text: String::new(), more: false }); }
        out
    }

    /// The cut message ended: what it streamed after the cut was not heard either.
    fn unsilence(&mut self) -> Vec<Out> {
        match self.silenced.take() {
            Some((_, tail)) if !tail.trim().is_empty() => vec![Out::Unheard { text: tail, cut: true, rest: false }],
            _ => vec![],
        }
    }

    /// A live journal entry of the session (never the replay before the lease).
    pub(crate) fn entry(&mut self, entry: Entry) -> Vec<Out> {
        match entry.item {
            Item::User { .. } => {
                let mut out = self.close();
                out.extend(self.unsilence());
                (self.muted, self.spoke) = (false, false);
                out.extend(self.pump());
                out
            }
            Item::Agent { event: Event::Text { id, delta } } => {
                if self.muted { return vec![]; }
                if let Some((_, tail)) = self.silenced.as_mut().filter(|(cut, _)| *cut == id) { tail.push_str(&delta); return vec![]; }
                let mut out = self.unsilence();
                if self.answer.as_ref().is_some_and(|a| a.id != id) { out.extend(self.close()); }
                let a = self.answer.get_or_insert_with(|| Answer { id, utterance: None, chunker: Chunker::default(), raw: String::new(), held: vec![] });
                a.raw.push_str(&delta);
                let sentences = a.chunker.push(&delta);
                // While the message could still be `[молчу]`, nothing of it is said.
                if nova_agent::wire::SILENT.starts_with(a.raw.trim()) { a.held.extend(sentences); return out; }
                let mut ready = std::mem::take(&mut a.held);
                ready.extend(sentences);
                out.extend(self.say(ready));
                out
            }
            Item::Agent { event: Event::TurnFinished { .. } | Event::Exited { .. } } => {
                let mut out = if self.muted { self.answer = None; vec![] } else { self.close() };
                out.extend(self.unsilence());
                self.muted = false;
                out
            }
            _ => vec![],
        }
    }

    /// A quick phrase for `turn`: said only while the turn's agent has said nothing yet, then the Hub is told.
    pub(crate) fn quick(&mut self, turn: u64, text: String) -> Vec<Out> {
        let mut out = vec![Out::Phone(Down::Quick { text: text.clone() })];
        if self.spoke || self.answer.is_some() || self.muted || text.trim().is_empty() { return out; }
        let (_, o) = self.open(text.clone(), false);
        out.extend(o);
        out.push(Out::QuickSaid { turn, text });
        out
    }
}

#[cfg(test)]
#[path = "lease_tests.rs"]
mod tests;
