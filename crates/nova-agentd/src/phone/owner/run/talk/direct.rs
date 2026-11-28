// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A direct talk lease as a state machine without I/O (docs/phone/b2-voice-direct.md, agreed with 642): the phone
//! hears and speaks itself through Soniox; the owner takes its finished phrases to the Hub, returns exactly one
//! terminal [`Outcome`] per phrase, and issues temporary keys within per-lease budgets.
//!
//! What answers a phrase is proven by the Hub's journal, never guessed from timing: the phrase goes to the session
//! with the phone's delivery identity (`voice:<turn>`, as text messages carry theirs) and in the Hub's queue
//! (`Follow::Queue`), so it starts a turn of its own once the agent is free. Its reply is the agent's messages from
//! that journal entry to the turn's end, as the window's talk would speak them (`nova_words::speech::Chunker`,
//! `[молчу]` never). Another person's message in that turn closes it: what came before is the reply, what comes
//! after is not proven to answer the phrase and is not spoken. Words judged said to someone else come back as an
//! aside with the same identity: the phrase ends silent.
//!
//! A streamed lease (`Up::DirectStream`) proves the same way and only delivers earlier ([`super::stream`]): when the
//! phrase's entry is journaled the phone is told the turn is taken (and may key its speech, again with a fresh key
//! whenever its speech stream ended while the turn runs, [`MAX_TURN_KEYS`] at most), then gets the quick
//! voice's phrase on that entry while the reply has not begun, and each sentence as it is taken (never while the
//! message could still be `[молчу]`); the terminal says how many pieces there were. A card that the turn stops on is
//! said once as one more quick piece, in the computer's words ([`super::waiting`]).
use super::stream::Stream;
use nova_agent::{cards::Cards, follow::Delivery, wire::{Entry, Item}, Event};
use nova_phone::app::voice::{Down, LostReason, Up};
use nova_phone::app::voice_direct::{Hints, Key, KeyRefusal, Outcome, Purpose, Silence, Turn, MAX_CONTEXT_TEXT, MAX_LANGUAGES, MAX_REPLY,
    MAX_TERMS, MAX_TERMS_BYTES};
use nova_words::speech::Chunker;
use std::{collections::HashSet, time::{Duration, Instant}};

/// Phrases one lease takes at most: every id it saw is kept (a repeat is never a new phrase), so the set is bounded
/// here; an hour of talk is far below it, and past it the phone opens a new lease.
pub(crate) const MAX_PHRASES: usize = 4096;
/// The shortest time between two keys of one purpose: a phone opens one connection per key and has no reason to ask
/// faster; a loop asking faster is refused, not served.
pub(crate) const KEY_EVERY: Duration = Duration::from_secs(2);
/// TTS keys one streamed turn gets at most while it is taken (from `Taken` to its terminal). Each key stays single-use
/// and opens one `tts-websocket`; Soniox ends a stream that waits too long for text (`408 request_timeout`, seen 19.11
/// while the Dispatcher ran tools between sentences), and the phone goes on with a fresh key for the same turn.
/// Why a bound: a phone in a loop must not make keys on the owner's Soniox account without end (`KEY_EVERY` alone
/// would allow one per 2 s for the turn's whole half hour). It counts restarts, not time, so a slow or loaded machine
/// does not reach it sooner; a long turn of several tool runs restarts a few times, below it. Past it the phone is
/// refused (`KeyRefusal::Turn`): that turn's speech stops and the phone shows its rest as text, which it still gets
/// in full; the next phrase's turn starts from zero.
pub(crate) const MAX_TURN_KEYS: u32 = 8;
/// Whole words of a streamed reply wait at most this long for their clause to end (a mark, `nova_words::speech::WORDS`
/// words) before they go anyway: an agent that writes slowly is still heard as it writes (asked 19.11: speech starts
/// after the first few words). It wakes the lease only while such words wait, once.
pub(crate) const FLUSH: Duration = Duration::from_millis(150);

/// The computer's talk voice, resolved now; `None`: not a Soniox voice.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Voiced { pub model: String, pub voice: String, pub language: String }

/// What the lease does next.
#[derive(Debug, PartialEq)]
pub(crate) enum Out {
    Phone(Down),
    /// The person's phrase, to the session as heard words with its delivery identity ([`Direct::delivery`]).
    Say { turn: Turn, text: String },
    Unheard { text: String, cut: bool, rest: bool },
    /// Ask `nova-voxd` for a temporary key.
    Issue { request: u32, purpose: Purpose },
    /// A quick phrase went to the phone for the Hub's quick turn `turn` (`Request::QuickSaid`).
    QuickSaid { turn: u64, text: String },
    /// The phone asks to hear the agent's words of journal entry `entry` as `turn` ([`Up::Read`]): the lease reads
    /// them from the session's journal and gives them back to [`Direct::read_words`].
    Read { turn: Turn, entry: u64 },
    End(Option<LostReason>),
}

/// The phrase whose turn runs: its reply as messages of sentences; `stream`: what of it went already (a streamed
/// lease, the computer's voice a Soniox one when the phrase was taken).
struct Composing { turn: Turn, muted: bool, parts: Vec<Vec<String>>, stream: Option<Stream> }

/// The agent's message being read.
struct Message { id: String, chunker: Chunker, raw: String, held: Vec<String>, sentences: Vec<String> }

/// The last reply spoken: the one a TTS key may be issued for. `read`: words of the journal read aloud on the person's
/// ask ([`Up::Read`]), not a reply to a phrase: cutting them tells the Hub nothing.
struct Spoken { turn: Turn, utterance: u32, text: String, cut: bool, keyed: bool, read: bool }

pub(crate) struct Direct {
    device: String,
    /// Replies stream as they are written (`Up::DirectStream`).
    streams: bool,
    seen: HashSet<Turn>,
    /// Said to the Hub, not in its journal yet; `true`: cut by the phone (its terminal went).
    pending: Vec<(Turn, bool)>,
    current: Option<Composing>,
    message: Option<Message>,
    last: Option<Spoken>,
    next_utterance: u32,
    last_request: Option<u32>,
    stt: Option<u32>,
    tts: Option<(u32, Turn, u32)>,
    stt_at: Option<Instant>,
    tts_at: Option<Instant>,
    /// Since when the streamed message's whole words wait for their clause's end ([`FLUSH`]).
    waiting: Option<Instant>,
    /// The session's cards and which of them are announced (the window's rule).
    cards: Cards,
    /// A card of the streamed turn to announce, by its id, and its line: said at the end of the look that saw it
    /// ([`Direct::waited`]), unless answered or gone by then.
    asking: Option<(String, String)>,
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

/// The phone's delivery identity of a phrase (its prefix keeps it apart from text messages' ids).
pub(crate) fn message_id(turn: &Turn) -> String { format!("voice:{}", hex(turn)) }

/// The computer's talk voice as the phone speaks it: a Soniox voice with its model and name filled in (the one the
/// computer would read with); `None` for another provider.
pub(crate) fn voiced(v: &nova_voice::Voice) -> Option<Voiced> {
    if v.provider != nova_voice::Provider::Soniox { return None; }
    let caps = v.provider.caps();
    let model = if v.model.is_empty() { caps.models.first().map(|m| m.id.to_string()).unwrap_or_default() } else { v.model.clone() };
    let voice = if v.voice.is_empty() { caps.default_voice(if v.language.is_empty() { "ru" } else { &v.language }).to_string() } else { v.voice.clone() };
    Some(Voiced { model, voice, language: v.language.clone() })
}

/// Recognition hints from the computer's dictation: its languages and its dictionary as Soniox's context, within the
/// wire's bounds (terms past them, and background sentences past its length, are left out).
pub(crate) fn hints(languages: &[&str], context: Option<serde_json::Value>) -> Hints {
    let languages = languages.iter().take(MAX_LANGUAGES).map(|l| l.to_string()).collect();
    let (mut terms, mut bytes) = (vec![], 0);
    let listed = context.as_ref().and_then(|c| c.get("terms")).and_then(|t| t.as_array()).cloned().unwrap_or_default();
    for t in listed.iter().filter_map(|t| t.as_str()).filter(|t| !t.trim().is_empty() && t.len() <= nova_phone::app::voice_direct::MAX_TERM) {
        if terms.len() == MAX_TERMS || bytes + t.len() > MAX_TERMS_BYTES { break; }
        bytes += t.len();
        terms.push(t.to_string());
    }
    let mut text = String::new();
    // The background is one sentence per word («…» произносится как …): whole sentences only.
    for sentence in context.as_ref().and_then(|c| c.get("text")).and_then(|t| t.as_str()).unwrap_or_default().split_inclusive(". ") {
        if text.len() + sentence.len() > MAX_CONTEXT_TEXT { break; }
        text.push_str(sentence);
    }
    let text = text.trim().to_string();
    Hints { languages, terms, text: (!text.is_empty()).then_some(text) }
}

fn reply(turn: Turn, outcome: Outcome) -> Out { Out::Phone(Down::Reply { turn, outcome }) }

/// Sentences into a reply within `MAX_REPLY`: whole sentences, messages apart by a blank line; the rest overflows.
fn fit(parts: &[Vec<String>]) -> (String, String) {
    let (mut text, mut rest) = (String::new(), String::new());
    for (m, sentences) in parts.iter().enumerate() {
        for (i, s) in sentences.iter().enumerate() {
            let sep = if text.is_empty() { "" } else if i == 0 && m > 0 { "\n\n" } else { " " };
            if rest.is_empty() && text.len() + sep.len() + s.len() <= MAX_REPLY {
                text.push_str(sep);
                text.push_str(s);
            } else {
                if !rest.is_empty() { rest.push(' '); }
                rest.push_str(s);
            }
        }
    }
    (text, rest)
}

impl Direct {
    /// A lease of the device whose delivery identity is `device` (as its text messages carry it).
    pub(crate) fn new(device: String) -> Self {
        Self { device, streams: false, seen: HashSet::new(), pending: vec![], current: None, message: None, last: None, next_utterance: 0,
            last_request: None, stt: None, tts: None, stt_at: None, tts_at: None,
            waiting: None, cards: Cards::default(), asking: None }
    }

    /// [`Direct::new`] whose replies stream to the phone as they are written (`Up::DirectStream`).
    pub(crate) fn streaming(device: String) -> Self { Self { streams: true, ..Self::new(device) } }

    /// Whether replies stream: a TTS key then speaks a whole turn as it is written, not one finished reply.
    pub(crate) fn streams(&self) -> bool { self.streams }

    /// The delivery identity the Hub journals `turn` with.
    pub(crate) fn delivery(&self, turn: &Turn) -> Delivery { Delivery { device_id: self.device.clone(), client_msg_id: message_id(turn) } }

    /// A frame from the phone. One that belongs to an audio lease ends it (the phone broke the contract).
    pub(crate) fn up(&mut self, up: Up, now: Instant) -> Vec<Out> {
        match up {
            Up::Phrase { turn, text } => self.phrase(turn, text),
            Up::Key { request, purpose } => self.key(request, purpose, now),
            Up::CutTurn { turn, started } => self.cut(turn, started),
            Up::Read { turn, entry } => self.read(turn, entry),
            Up::Release => vec![Out::End(Some(LostReason::Released))],
            Up::Direct | Up::DirectStream | Up::Audio { .. } | Up::Discontinuity { .. } | Up::Played { .. } | Up::Cut { .. } => vec![Out::End(None)],
        }
    }

    fn phrase(&mut self, turn: Turn, text: String) -> Vec<Out> {
        // The same phrase again: its first terminal stands, it is never said twice.
        if self.seen.contains(&turn) { return vec![]; }
        if self.seen.len() >= MAX_PHRASES { return vec![Out::End(Some(LostReason::Full))]; }
        self.seen.insert(turn);
        self.pending.push((turn, false));
        vec![Out::Say { turn, text }]
    }

    /// The person asks to hear an entry of the journal: named as a phrase is (a repeat is nothing, the ids count
    /// together), its words are read by the lease ([`Out::Read`]).
    fn read(&mut self, turn: Turn, entry: u64) -> Vec<Out> {
        if self.seen.contains(&turn) { return vec![]; }
        if self.seen.len() >= MAX_PHRASES { return vec![Out::End(Some(LostReason::Full))]; }
        self.seen.insert(turn);
        vec![Out::Read { turn, entry }]
    }

    /// The agent's words of the entry read for `turn` (`None`: no such words of the agent in the session's journal):
    /// one terminal, as a phrase's whole reply — the same sentences the talk speaks (`Chunker`, no `[молчу]`, within
    /// `MAX_REPLY`), the computer's voice now. They become the reply a TTS key is issued for. What is past
    /// `MAX_REPLY` is not read; nothing of it is told to the Hub, it answered nobody.
    pub(crate) fn read_words(&mut self, turn: Turn, words: Option<&str>, voice: &mut dyn FnMut() -> Option<Voiced>) -> Vec<Out> {
        let Some(words) = words else { return vec![reply(turn, Outcome::Silent(Silence::Refused))] };
        let mut chunker = Chunker::default();
        let mut sentences = chunker.push(words);
        sentences.extend(chunker.finish());
        sentences.retain(|s| !s.trim().is_empty());
        if nova_agent::wire::is_silent(words) { sentences.clear(); }
        let (text, _) = fit(&[sentences]);
        if text.trim().is_empty() { return vec![reply(turn, Outcome::Silent(Silence::Quiet))]; }
        let Some(v) = voice() else { return vec![reply(turn, Outcome::NoVoice)] };
        let utterance = self.next_utterance;
        self.next_utterance += 1;
        self.last = Some(Spoken { turn, utterance, text: text.clone(), cut: false, keyed: false, read: true });
        vec![reply(turn, Outcome::Speak { utterance, text, model: v.model, voice: v.voice, language: v.language })]
    }

    /// The Hub did not take phrase `turn`.
    pub(crate) fn refused(&mut self, turn: Turn) -> Vec<Out> {
        let Some(at) = self.pending.iter().position(|(t, _)| *t == turn) else { return vec![] };
        let (_, cut) = self.pending.remove(at);
        if cut { vec![] } else { vec![reply(turn, Outcome::Silent(Silence::Refused))] }
    }

    /// The Hub says words with `delivery` will not reach the agent (removed from its queue by hand, not given to it
    /// after it took them): a phrase of this lease still waiting ends silent; one the phone cut already ended.
    pub(crate) fn not_said(&mut self, delivery: &Delivery) -> Vec<Out> {
        if delivery.device_id != self.device { return vec![]; }
        let Some(at) = self.pending.iter().position(|(t, _)| message_id(t) == delivery.client_msg_id) else { return vec![] };
        match self.pending.remove(at) { (turn, false) => vec![reply(turn, Outcome::Silent(Silence::Refused))], _ => vec![] }
    }

    fn cut(&mut self, turn: Turn, started: bool) -> Vec<Out> {
        if let Some(p) = self.pending.iter_mut().find(|(t, cut)| *t == turn && !*cut) {
            p.1 = true;
            return vec![reply(turn, Outcome::Silent(Silence::Cut))];
        }
        if let Some(c) = self.current.as_mut().filter(|c| c.turn == turn && !c.muted) {
            c.muted = true;
            if let Some(m) = self.message.take() { c.parts.push(Self::sentences(m)); }
            let (text, rest) = fit(&c.parts);
            let unheard = [text, rest].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
            // Streamed, its playback may have begun; how much was heard is not known, so none of it counts as heard.
            let cut = started && c.stream.is_some();
            // The Hub takes what the turn still writes as unheard itself (`rest`).
            return vec![reply(turn, Outcome::Silent(Silence::Cut)), Out::Unheard { text: unheard, cut, rest: true }];
        }
        if let Some(s) = self.last.as_mut().filter(|s| s.turn == turn && !s.cut) {
            // After the reply: how much of it was heard is not known, so none of it counts as heard.
            s.cut = true;
            // A streamed turn of quick phrases alone: the Hub has those as said. Words read aloud answered nobody.
            if s.text.is_empty() || s.read { return vec![]; }
            return vec![Out::Unheard { text: s.text.clone(), cut: started, rest: false }];
        }
        vec![]
    }

    fn key(&mut self, request: u32, purpose: Purpose, now: Instant) -> Vec<Out> {
        let refuse = |reason| vec![Out::Phone(Down::KeyRefused { request, reason })];
        if self.last_request.is_some_and(|l| request <= l) { return refuse(KeyRefusal::Order); }
        self.last_request = Some(request);
        let soon = |at: Option<Instant>| at.is_some_and(|t| now.saturating_duration_since(t) < KEY_EVERY);
        match purpose {
            Purpose::Stt => {
                if self.stt.is_some() || soon(self.stt_at) { return refuse(KeyRefusal::Budget); }
                (self.stt, self.stt_at) = (Some(request), Some(now));
            }
            Purpose::Tts { turn, utterance } => {
                // The latest reply: once, not cut. Streamed, the turn taken now, from before any of its text: a fresh
                // single-use key each time the phone asks (its stream ended), within the turn's bound.
                let taken = self.taken(turn, utterance).is_some_and(|s| s.keys < MAX_TURN_KEYS);
                let spoken = self.last.as_ref().is_some_and(|s| s.turn == turn && s.utterance == utterance && !s.cut && !s.keyed);
                if !taken && !spoken { return refuse(KeyRefusal::Turn); }
                if self.tts.is_some() || soon(self.tts_at) { return refuse(KeyRefusal::Budget); }
                match self.taken(turn, utterance) {
                    Some(s) if taken => s.keys += 1,
                    _ => if let Some(s) = self.last.as_mut() { s.keyed = true },
                }
                (self.tts, self.tts_at) = (Some((request, turn, utterance)), Some(now));
            }
        }
        vec![Out::Issue { request, purpose }]
    }

    /// `nova-voxd` answered key request `request`: the key and its expiry, or `None`. A key for a reply cut since is
    /// dropped (it is single-use and short-lived) and the request refused.
    pub(crate) fn issued(&mut self, request: u32, key: Option<(Key, u64)>) -> Vec<Out> {
        let live = if self.stt == Some(request) {
            self.stt = None;
            true
        } else if let Some((_, turn, utterance)) = self.tts.filter(|(r, ..)| *r == request) {
            self.tts = None;
            self.taken(turn, utterance).is_some() || self.last.as_ref().is_some_and(|s| s.turn == turn && s.utterance == utterance && !s.cut)
        } else {
            return vec![];
        };
        let down = match (live, key) {
            (true, Some((key, expires_at))) => Down::Key { request, key, expires_at },
            (false, _) => Down::KeyRefused { request, reason: KeyRefusal::Turn },
            (true, None) => Down::KeyRefused { request, reason: KeyRefusal::Unavailable },
        };
        vec![Out::Phone(down)]
    }

    /// A live journal entry of the session; `voice` resolves the computer's talk voice when a reply is ready.
    pub(crate) fn entry(&mut self, entry: Entry, voice: &mut dyn FnMut() -> Option<Voiced>) -> Vec<Out> {
        self.card(&entry);
        match entry.item {
            Item::User { delivery, .. } => {
                let mut out = self.finish(voice);
                let ours = delivery.filter(|d| d.device_id == self.device);
                let at = ours.and_then(|d| self.pending.iter().position(|(t, _)| message_id(t) == d.client_msg_id));
                if let Some((turn, cut)) = at.map(|i| self.pending.remove(i)) {
                    let mut c = Composing { turn, muted: cut, parts: vec![], stream: None };
                    // Cut before the Hub took it: nothing of its turn is heard.
                    if cut { out.push(Out::Unheard { text: String::new(), cut: false, rest: true }); }
                    // Streamed: the phone learns its turn is taken, with the voice to speak it (resolved now, once).
                    if let Some(v) = (self.streams && !cut).then(&mut *voice).flatten() {
                        let utterance = self.next_utterance;
                        self.next_utterance += 1;
                        c.stream = Some(Stream::new(utterance, entry.seq));
                        out.push(Out::Phone(Down::Taken { turn, utterance, model: v.model, voice: v.voice, language: v.language }));
                    }
                    self.current = Some(c);
                }
                out
            }
            Item::Aside { delivery, .. } => {
                let ours = delivery.filter(|d| d.device_id == self.device);
                let Some(at) = ours.and_then(|d| self.pending.iter().position(|(t, _)| message_id(t) == d.client_msg_id)) else { return vec![] };
                match self.pending.remove(at) { (turn, false) => vec![reply(turn, Outcome::Silent(Silence::Aside))], _ => vec![] }
            }
            Item::Agent { event: Event::Text { id, delta } } => {
                let Some(c) = self.current.as_mut().filter(|c| !c.muted) else { return vec![] };
                // Streamed: the reply goes in clauses, and a quick phrase is late once the agent writes anything.
                let fine = c.stream.as_mut().map(|s| s.answered |= !delta.is_empty()).is_some();
                if self.message.as_ref().is_some_and(|m| m.id != id) { self.close_message(); }
                let chunker = if fine { Chunker::clauses() } else { Chunker::default() };
                let m = self.message.get_or_insert_with(|| Message { id, chunker, raw: String::new(), held: vec![], sentences: vec![] });
                m.raw.push_str(&delta);
                let sentences = m.chunker.push(&delta).into_iter().filter(|s| !s.trim().is_empty());
                // While the message could still be `[молчу]`, nothing of it is taken.
                if nova_agent::wire::SILENT.starts_with(m.raw.trim()) { m.held.extend(sentences); } else {
                    let held = std::mem::take(&mut m.held);
                    m.sentences.extend(held.into_iter().chain(sentences));
                }
                self.flush()
            }
            Item::Agent { event: Event::TurnFinished { .. } | Event::Exited { .. } } => self.finish(voice),
            _ => vec![],
        }
    }

    fn sentences(mut m: Message) -> Vec<String> {
        if nova_agent::wire::is_silent(&m.raw) { return vec![]; }
        let mut all = m.sentences;
        all.append(&mut m.held);
        all.extend(m.chunker.finish());
        all.retain(|s| !s.trim().is_empty());
        all
    }

    fn close_message(&mut self) {
        let Some(m) = self.message.take() else { return };
        let sentences = Self::sentences(m);
        if let Some(c) = self.current.as_mut().filter(|_| !sentences.is_empty()) { c.parts.push(sentences); }
    }

    /// The streamed turn taken now as `(turn, utterance)`, not cut.
    fn taken(&mut self, turn: Turn, utterance: u32) -> Option<&mut Stream> {
        self.current.as_mut().filter(|c| c.turn == turn && !c.muted)?.stream.as_mut().filter(|s| s.utterance == utterance)
    }

    /// A streamed turn's sentences taken since the last look go to the phone.
    fn flush(&mut self) -> Vec<Out> {
        let Some(c) = self.current.as_mut().filter(|c| !c.muted) else { return vec![] };
        let Some(s) = c.stream.as_mut() else { return vec![] };
        let open = self.message.as_ref().map_or(&[][..], |m| m.sentences.as_slice());
        s.sentences(c.turn, c.parts.iter().map(Vec::as_slice).chain([open])).into_iter().map(Out::Phone).collect()
    }

    /// When the words a streamed reply's message gathered with no clause end go anyway ([`FLUSH`] after they were
    /// first seen waiting, `now` being this look); `None` while none wait (nor while the message may be `[молчу]`).
    pub(crate) fn due(&mut self, now: Instant) -> Option<Instant> {
        let streamed = self.current.as_ref().is_some_and(|c| !c.muted && c.stream.is_some());
        let m = self.message.as_ref().filter(|m| streamed && m.chunker.waiting() && !nova_agent::wire::SILENT.starts_with(m.raw.trim()));
        if m.is_none() { self.waiting = None; }
        m?;
        Some(*self.waiting.get_or_insert(now) + FLUSH)
    }

    /// The waiting words are due by `now`: they go as a piece of their own.
    pub(crate) fn tick(&mut self, now: Instant) -> Vec<Out> {
        if self.due(now).is_none_or(|at| now < at) { return vec![]; }
        self.waiting = None;
        let Some(m) = self.message.as_mut() else { return vec![] };
        if let Some(words) = m.chunker.take() { m.sentences.push(words); }
        self.flush()
    }

    /// The Hub's quick voice said `text` for its quick turn `turn` on the journal entry `about`: to the phone if that
    /// entry is the streamed phrase's and its reply has not begun (the window's own rule), and the Hub is told.
    pub(crate) fn quick(&mut self, turn: u64, text: &str, about: u64) -> Vec<Out> {
        let Some(c) = self.current.as_mut().filter(|c| !c.muted) else { return vec![] };
        let Some(s) = c.stream.as_mut().filter(|s| s.about == about) else { return vec![] };
        if text.trim().is_empty() || s.begun() { return vec![]; }
        let piece = s.quick(c.turn, text);
        let Down::Piece { text, .. } = &piece else { return vec![] };
        let text = text.clone();
        vec![Out::Phone(piece), Out::QuickSaid { turn, text }]
    }

    /// Entry `entry` as the cards see it: a card the streamed turn stops on, which the window's rule announces
    /// ([`Cards::announce`]), is to be said; one answered or withdrawn before it was is not.
    fn card(&mut self, entry: &Entry) {
        let first = self.cards.announce(entry);
        match &entry.item {
            Item::Agent { event: Event::Approval(a) } if first => {
                let streamed = self.current.as_ref().is_some_and(|c| !c.muted && c.stream.is_some());
                if streamed { self.asking = Some((a.id.clone(), super::waiting::line(&a.tool))); }
            }
            Item::Answered { approval, .. } | Item::Agent { event: Event::Withdrawn { approval } }
                if self.asking.as_ref().is_some_and(|(id, _)| id == approval) => self.asking = None,
            _ => {}
        }
    }

    /// The end of a look at the journal: the card seen in it that still waits is said, as a quick piece of the turn's
    /// stream. Decided at the end and not at the card's entry: the answer may stand right after it in the same look.
    pub(crate) fn waited(&mut self) -> Vec<Out> {
        let Some((_, line)) = self.asking.take() else { return vec![] };
        let Some(c) = self.current.as_mut().filter(|c| !c.muted) else { return vec![] };
        let Some(s) = c.stream.as_mut() else { return vec![] };
        s.waited = true;
        vec![Out::Phone(s.quick(c.turn, &line))]
    }

    /// The running phrase's turn is over (or another message came in it): its one terminal result.
    fn finish(&mut self, voice: &mut dyn FnMut() -> Option<Voiced>) -> Vec<Out> {
        // A card that went with the turn is not said.
        self.asking = None;
        self.close_message();
        let mut out = self.flush();
        let Some(c) = self.current.take() else { return out };
        if c.muted { return out; }
        if let Some(s) = c.stream {
            let rest = s.rest().to_string();
            if s.pieces() == 0 {
                out.push(reply(c.turn, Outcome::Silent(Silence::Quiet)));
            } else {
                self.last = Some(Spoken { turn: c.turn, utterance: s.utterance, text: s.text().to_string(), cut: false, keyed: s.keys > 0, read: false });
                out.push(reply(c.turn, Outcome::Streamed { utterance: s.utterance, pieces: s.pieces() }));
            }
            if !rest.is_empty() { out.push(Out::Unheard { text: rest, cut: true, rest: false }); }
            return out;
        }
        let (text, rest) = fit(&c.parts);
        if text.trim().is_empty() { return vec![reply(c.turn, Outcome::Silent(Silence::Quiet))]; }
        let Some(v) = voice() else {
            let all = [text, rest].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
            return vec![reply(c.turn, Outcome::NoVoice), Out::Unheard { text: all, cut: false, rest: false }];
        };
        let utterance = self.next_utterance;
        self.next_utterance += 1;
        self.last = Some(Spoken { turn: c.turn, utterance, text: text.clone(), cut: false, keyed: false, read: false });
        let mut out = vec![reply(c.turn, Outcome::Speak { utterance, text, model: v.model, voice: v.voice, language: v.language })];
        if !rest.is_empty() { out.push(Out::Unheard { text: rest, cut: true, rest: false }); }
        out
    }
}

#[cfg(test)]
#[path = "direct_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "direct_stream_tests.rs"]
mod stream_tests;
#[cfg(test)]
#[path = "direct_waiting_tests.rs"]
mod waiting_tests;
