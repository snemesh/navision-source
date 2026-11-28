// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Разговор»: talking to the agent by voice. While it is on, the
//! microphone listens; each finished phrase (a pause after it) is sent as
//! the user's message, and the agent's answer is spoken as it streams in:
//! one speech per answer, opened with its first sentence and added to
//! sentence by sentence ([`text`] takes code and markup out), closed with
//! the answer. The user speaking over the answer (a word unlike the speech,
//! never a voice alone: what the canceller leaves of the speakers sounds
//! like one), Esc, or «стоп» silences it, and only it: a «стоп» said over the speech is never sent and never
//! stops the agent; said while the agent works in silence, it stops the
//! agent's turn (its tasks go on either way). A voice that turns out to
//! have said nothing for the assistant (a cough, its echo, a «угу») was a
//! false interruption: the voice over the speech pauses it, and it goes on
//! from where it was heard with a short overlap ([`hold`]). An answer that comes while
//! the user is talking waits for the end of their phrase: it is spoken if
//! that was echo, dropped if it was a request. «Выключи микрофон» (or
//! «подожди») pauses the microphone (a call, someone in the room; [`mic`]):
//! nothing heard is sent or interrupts and nothing is spoken until «включи
//! микрофон» or a click, and the microphone dozes meanwhile — the engine
//! hears it only while a voice is on it; the dispatcher goes on with its
//! tasks, and what it answered stays in the chat. An answer that is
//! the dispatcher keeping silent ([`nova_agent::wire::SILENT`]) is not
//! spoken. The voice of NovaOS takes the
//! speakers out of the microphone (echo cancellation) and says whether it
//! could; what still comes back is told apart from the user's words by
//! text ([`heard`]). What a phrase was, and what words over the speech do
//! to it, is decided in one place ([`judge`]).
//!
//! [`Talk`] is the conversation as a state machine and does no I/O: what
//! the voice says ([`Heard`], [`Spoke`]) and what the transcript shows go
//! in, [`Do`]s come out. Speeches are the conversation's own tickets; the
//! control socket's ids for them are [`link`]'s business. The window's
//! model runs it over the compositor's one voice service ([`app`]); what
//! the user chose to remember is [`prefs`].

pub mod app;
mod again;
mod asks;
pub mod caption;
mod closed;
mod cut_off;
mod consent;
mod dropped;
mod due;
mod shown;
mod echo;
mod field;
mod observe;
mod onset;
pub mod heard;
mod hold;
pub mod judge;
pub mod keep;
pub mod link;
pub mod mic;
mod pause;
pub mod prefs;
mod quick;
pub mod resume;
mod rewind;
mod secretary;
mod speech;
pub mod target;
pub mod text;
mod unheard;
mod waited;
mod task_asked;
mod addressed;
pub use task_asked::TaskRead;
pub use addressed::Told;

use speech::Speech;
use crate::{Event, Item};
pub use nova_agent::wire::{is_silent, SILENT};
pub use nova_ipc::{ListenState, SpeechEnd};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::{Duration, Instant},
};
use text::Chunker;

/// What the agent asking for permission sounds like (one source with the phone's talk).
pub use nova_agent::words::cards::approval;
/// What talk says when the microphone is back, and when it is paused.
pub use crate::words::talk::{back, mic_off_said};
/// How long after the speech the microphone may still hear its echo.
const ECHO_TAIL: Duration = Duration::from_millis(1500);
/// How many speeches already heard (or cut off while heard) are kept, at
/// most, to recognise their echo besides everything still queued. Only
/// those heard until [`ECHO_TAIL`] before a phrase began can be in it
/// ([`Talk::echo_reference`]); this only bounds the memory.
const SAID: usize = 6;

/// Whether the voice service takes the speakers out of the microphone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoStatus {
    Cancelled,
    /// It cannot: only the words tell the speakers from the user.
    TextOnly,
}

impl EchoStatus {
    /// As [`nova_ipc::Event::Listening`] spells it.
    pub fn of(echo: Option<&str>) -> Option<EchoStatus> {
        match echo? {
            "cancelled" => Some(EchoStatus::Cancelled),
            "text_only" => Some(EchoStatus::TextOnly),
            _ => None,
        }
    }
}

/// What the listening microphone says.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Where the microphone is; `reason`: why it stopped by itself.
    Listening { state: ListenState, echo: Option<EchoStatus>, reason: Option<String> },
    /// The phrase being said, unfinished: all of it so far and its end
    /// that may still change.
    Hearing { text: String, tail: String },
    /// A finished phrase.
    Phrase(String),
    /// A voice began (`true`) or ended, words or not.
    Voice(bool),
    /// The user's own voice began (`true`) or ended over the speakers, as
    /// the voice's double-talk detector tells it from what the canceller
    /// left of them; it ends once its words had time to come.
    Near(bool),
    /// How loud the microphone is, 0–1.
    Level(f32),
    /// Listening was refused (another client listens, the session is locked).
    Refused(String),
}

/// What became of speech `ticket`.
#[derive(Debug, Clone, PartialEq)]
pub enum Spoke {
    Started,
    /// Paused or stopped with this many characters of its text heard, as
    /// the voice says it ([`unheard`]); `false`: a reckoning, not its word
    /// of where each character sounds.
    Heard(usize, bool),
    Ended(SpeechEnd),
    Failed(String),
    /// The voice would not take it at all.
    Refused(String),
}

/// What the conversation asks of the window and the voice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    /// Start listening: phrases come as [`Heard::Phrase`].
    Listen,
    /// Start listening with the microphone paused: it dozes from the first
    /// moment ([`Do::Doze`]), talk resumed as it was kept ([`keep`]).
    ListenDozing,
    /// Stop listening.
    Unlisten,
    /// Send this as the user's message.
    Send(String),
    /// Start speech `ticket` with `text`; `more`: text will be added.
    Speak { ticket: u64, text: String, more: bool },
    /// Add `text` to speech `ticket`; without `more` it is complete.
    Append { ticket: u64, text: String, more: bool },
    /// Silence these speeches.
    Hush(Vec<u64>),
    /// Pause these speeches: silent, their sound kept ([`hold`]).
    Pause(Vec<u64>),
    /// Let paused speeches go on from where they were heard.
    Resume(Vec<u64>),
    /// Stop the agent's turn.
    Interrupt,
    /// The user answered the card of `approval` at journal entry `seq` —
    /// a server's question read to them — aloud, with the words `heard`
    /// ([`consent`]).
    AnswerAloud { approval: String, seq: u64, decision: nova_agent::Decision, heard: String },
    /// The user answered task `task`'s card `approval`, read to them in a
    /// talk with its dispatcher, aloud with `heard` ([`task_asked`]).
    AnswerTask { task: u64, approval: String, decision: nova_agent::Decision, heard: String },
    /// The quick voice's phrase of the service's `turn` was said
    /// ([`quick`]): the service tells the agent, so its answer goes on from it.
    QuickSaid { turn: u64, text: String },
    /// The user did not hear `text` of the agent's answer (`cut`: they heard
    /// its start): the service tells the agent ahead of its next message
    /// ([`unheard`]).
    /// `rest`: nor will they hear what the turn under way still writes (`text` may be empty).
    Unheard { text: String, cut: bool, rest: bool },
    /// The microphone dozes (`true`: paused, only the phrase that brings
    /// it back is listened for, the engine hears only a voice) or listens
    /// to the whole conversation again.
    Doze(bool),
}

/// Where the conversation is, for the window to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Off,
    /// Turned on; the microphone is starting.
    Starting,
    /// Waiting for the user to speak.
    Listening,
    /// The agent works on what was said.
    Thinking,
    /// The answer is being spoken.
    Speaking,
    /// The user dictates into a field: the microphone is lent to it.
    Paused,
    /// The user paused the microphone («выключи микрофон», «подожди»): they
    /// talk to someone else; only «включи микрофон» is heard ([`mic`]).
    Held,
}

/// The answer being spoken: its journal entry and its speech, once its
/// first sentence opened one.
#[derive(Debug, Clone, Copy)]
struct Reading {
    seq: u64,
    ticket: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Talk {
    on: bool,
    /// Where the microphone is, as the voice said.
    mic: ListenState,
    /// Entries before this (Unix ms) are history and never spoken.
    since_ms: i64,
    /// The session whose answers are spoken.
    session: Option<u64>,
    /// How much of each text entry (by seq) went to the chunker.
    fed: HashMap<u64, usize>,
    reading: Option<Reading>,
    /// Turn ends already handled.
    finished: HashSet<u64>,
    /// The approval cards and which of them are announced.
    cards: nova_agent::cards::Cards,
    /// The speech saying that cards wait («Нужно ваше разрешение»), until
    /// it is heard or cut off ([`asks`]).
    ask: asks::Ask,
    /// The answer's text that came while nothing could be said: the agent
    /// is told it was not heard ([`unheard`]) when its turn ends.
    dropped: String,
    /// The note of what was not heard, waiting for the voice to say how
    /// much of the speech just silenced was ([`unheard::Owed`]).
    owed: Option<unheard::Owed>,
    /// Silenced: nothing more is spoken until the user's next message after this seq.
    muted_after: Option<u64>,
    last_seq: u64,
    chunker: Chunker,
    next_ticket: u64,
    /// Speeches queued or being heard, oldest first.
    speeches: Vec<Speech>,
    /// What was heard lately (to the end, or cut off while heard) and when
    /// it stopped, to tell its echo; what is queued or playing is in `speeches`.
    said: VecDeque<(String, Instant)>,
    spoke_at: Option<Instant>,
    /// The phrase being heard: the length of its settled part, and up to
    /// where it was before the speech began (that part interrupts nothing).
    heard_final: usize,
    heard_mark: usize,
    /// The phrase being heard began (or went on) while the speakers played
    /// or their echo could still come: its end is checked for echo.
    phrase_in_echo: bool,
    /// When the phrase being heard began (its voice or its first words):
    /// only speeches heard until [`ECHO_TAIL`] before it may be in it.
    phrase_began: Option<Instant>,
    /// How many of its first words were heard while the speakers could be:
    /// only those may be their echo ([`judge::EchoPart::Head`]).
    echo_words: usize,
    echo: Option<EchoStatus>,
    /// The user's voice is on, or the phrase being heard has words of their
    /// own (not echo): speech asked for now is withheld until it ends.
    user_talking: bool,
    /// The phrase being heard has words yet: a phrase will end it.
    heard_words: bool,
    /// The user's own voice is on ([`Heard::Near`]): its end, not the
    /// voice's, tells whether it said anything.
    near: bool,
    /// The speeches the user's voice paused: they go on if the
    /// interruption turns out false, are hushed if it was real ([`hold`]).
    paused: Vec<u64>,
    /// What the user's voice cut off, reckoned by time ([`resume`]): said
    /// again if the interruption turns out false and the desktop could not
    /// pause the speech (an older build), forgotten if it was real.
    cut: Option<String>,
    /// What a pause would cut off, reckoned by time when it paused: it
    /// becomes [`Self::cut`] only if the desktop refuses the pause. A
    /// desktop that paused the speech never hears it said again from text
    /// — not even when the speech ended while paused (#1381).
    reckoned: Option<String>,
    /// A phrase was sent and its answer has not finished.
    waiting: bool,
    /// The microphone is paused ([`mic::is_off`], or the agent's
    /// [`PAUSE_MICROPHONE`](nova_agent::PAUSE_MICROPHONE)) until [`mic::is_on`] or a click.
    held: bool,
    /// The agent's calls of [`PAUSE_MICROPHONE`](nova_agent::PAUSE_MICROPHONE) already obeyed, kept from
    /// session to session: one is never obeyed twice.
    paused_by: HashSet<String>,
    /// Text entries up to this seq were the agent's while the microphone was
    /// paused, or before the user's message that silenced them: what still
    /// comes of them is not spoken after it is back.
    unheld_after: Option<u64>,
    /// The answer's speech the voice closed itself, nothing having come
    /// for a while: text sent to it on the way is said anew ([`closed`]).
    closed: Option<u64>,
    /// The microphone went while it listened (the network dropped): asked
    /// for again until it is back ([`again`]).
    again: Option<again::Again>,
    /// Speech failed: nothing more is spoken until talk restarts.
    broken: bool,
    /// The quick voice's phrase of the current turn ([`quick`]).
    quick: quick::Quick,
    /// The server's question read aloud that the next phrase answers ([`consent`]).
    asked: Option<consent::Asked>,
    /// The dispatcher's tasks' cards taken to be read aloud, each once ([`task_asked`]).
    task_given: HashSet<(u64, String)>,
    /// What of the dispatcher's tasks' questions may be answered by naming the task ([`addressed`]).
    voiced: addressed::Voiced,
    /// Whether the phrase under way began before that question was heard
    /// whole, by the order of events ([`onset`]): [`Self::phrase_began`] is the echo's.
    onset: onset::Onset,
    /// The first journal entry of the answer whose speech is not over ([`cut_off`]): kept beside the talk, so a window
    /// killed while saying it tells the agent once it is back (#1709).
    answer_from: Option<u64>,
    /// A window before this one was killed while saying session's answer from this entry on: told unheard once the
    /// transcript has it ([`cut_off`]).
    cut_off: Option<(u64, u64)>,
    /// The last phrase taken for the speakers' echo, for the window to show it was not sent (#1115).
    echoed: Option<String>,
    /// The microphone's level, 0–1, for the window's pulse.
    pub level: f32,
    /// What to tell the user (an error, a hint).
    pub status: Option<String>,
}

impl Talk {
    /// The phrase last taken for echo, once ([`caption::Caption::echo`]).
    pub fn take_echoed(&mut self) -> Option<String> {
        self.echoed.take()
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// The microphone is paused ([`mic`]).
    pub fn held(&self) -> bool {
        self.held
    }

    pub fn speaking(&self) -> bool {
        self.speeches.iter().any(|s| !s.withheld)
    }

    /// The session talked to.
    pub fn session(&self) -> Option<u64> {
        self.session
    }

    /// Turn the conversation on or off; `now_ms`: the clock, for what is history.
    pub fn toggle(&mut self, now_ms: i64) -> Vec<Do> {
        if self.on {
            return self.stop(None);
        }
        *self = Talk { on: true, since_ms: now_ms, next_ticket: self.next_ticket, ..Talk::default() };
        vec![Do::Listen]
    }

    /// Turn off, telling the user `why` (if anything went wrong).
    pub fn stop(&mut self, why: Option<String>) -> Vec<Do> {
        // What the user did not hear is the agent's to know, the turn's rest too ([`unheard`]); a note
        // still owed is told as reckoned: nothing waits on a talk that is off.
        let now = Instant::now();
        let mut out = if self.on && self.session.is_some() { self.unheard_left(now) } else { self.owed_told(None) };
        out.extend(self.hush_all(now));
        if self.on {
            out.push(Do::Unlisten);
        }
        self.on = false;
        self.mic = ListenState::Off;
        self.again = None;
        self.waiting = false;
        self.asked_over();
        (self.user_talking, self.heard_words) = (false, false);
        self.level = 0.0;
        self.status = why;
        out
    }

    /// Esc: silences the speech, when there is any (else Esc is the window's).
    pub fn escape(&mut self) -> Option<Vec<Do>> {
        if !self.speaking() {
            return None;
        }
        let now = Instant::now();
        let mut out = self.unheard_exactly(now);
        out.extend(self.hush_all(now));
        self.mute();
        Some(out)
    }

    /// What the microphone said; `working`: the agent is on a turn.
    pub fn heard(&mut self, heard: &Heard, working: bool, now: Instant) -> Vec<Do> {
        if !self.on {
            return Vec::new();
        }
        match heard {
            Heard::Listening { state: ListenState::Off, reason, .. } => {
                let why = reason.clone().unwrap_or_else(|| crate::words::talk::mic_off().into());
                self.mic_lost(why, now)
            }
            Heard::Listening { state, echo, .. } => {
                tracing::info!(?state, ?echo, "talk: the microphone");
                self.mic = *state;
                if echo.is_some() {
                    self.echo = *echo;
                }
                if *state == ListenState::On {
                    self.mic_back();
                    return Vec::new();
                }
                // No phrase ends while the microphone is away, nor a voice on it (#1384).
                self.level = 0.0;
                self.fresh_microphone();
                self.resume(now)
            }
            Heard::Refused(why) => self.stop(Some(why.clone())),
            Heard::Level(level) => {
                self.level = level.clamp(0.0, 1.0);
                Vec::new()
            }
            Heard::Hearing { text, tail } => {
                self.heard_final = text.len().saturating_sub(tail.len());
                let new = text.get(self.heard_mark..).unwrap_or("");
                let echo_time = self.echo_time(now);
                if !heard::words(new).is_empty() && echo_time {
                    self.phrase_in_echo = true;
                }
                let words = heard::words(text).len();
                if words == 0 {
                    // The interim took its words back: nobody talks after all.
                    self.heard_words = false;
                    self.forget_phrase();
                    return if self.user_talking { self.resume(now) } else { Vec::new() };
                }
                self.phrase_began.get_or_insert(now);
                self.onset.words();
                if echo_time {
                    self.echo_words = self.echo_words.max(words);
                }
                // The speakers first: the assistant's own words, a «Тихо…» it
                // says included, neither stop nor interrupt it — only words
                // not in anything queued, playing or just said count.
                let echo = self.echo_reference(self.phrase_began.unwrap_or(now));
                self.heard_words = true;
                if !heard::words(new).is_empty() && !(echo_time && heard::is_echo(new, &echo)) {
                    self.user_talking = true;
                }
                if !self.speaking() || self.held {
                    return Vec::new();
                }
                let cancelled = self.echo == Some(EchoStatus::Cancelled);
                match judge::over_speech(new, tail, &echo, cancelled) {
                    // Over the speech, a stop word only silences it.
                    judge::Over::Stop => {
                        tracing::info!(heard = %new, "talk: a stop word over the speech");
                        self.stop_word(false, now)
                    }
                    // The user talks over the answer: it stops, their phrase follows.
                    judge::Over::BargeIn => {
                        tracing::info!(heard = %new, %tail, cancelled, "talk: words over the speech stop it");
                        self.interrupt(now)
                    }
                    judge::Over::Nothing => Vec::new(),
                }
            }
            Heard::Voice(true) => {
                self.phrase_began.get_or_insert(now);
                // With the speakers taken out of the microphone a voice heard
                // in silence is the user's; without, only one heard while the
                // speakers are quiet.
                let echo_time = self.echo_time(now);
                let users = self.echo == Some(EchoStatus::Cancelled) || !echo_time;
                self.onset.voice(users && !self.heard_words);
                if self.echo != Some(EchoStatus::Cancelled) && echo_time {
                    tracing::info!("talk: a voice while the speakers play, no canceller: its words decide");
                    return Vec::new();
                }
                self.phrase_in_echo |= echo_time;
                // Over the speech a voice alone stops nothing: the canceller
                // leaves some of the speakers in the microphone (their start,
                // a loud word), and a voice that stopped the speech was the
                // assistant cutting itself off and saying a few words again,
                // over and over (2026-11-11). Its words decide
                // ([`Heard::Hearing`]): one unlike the speech stops it.
                if self.speaking() && !self.held {
                    tracing::info!("talk: a voice over the speech: its words decide");
                    return Vec::new();
                }
                self.user_talking = true;
                Vec::new()
            }
            // The user talks over the answer — their own voice, louder than
            // the speakers can leave: it stops at once, their words follow.
            // A voice alone does not (above): the canceller's leftovers are one.
            Heard::Near(true) => {
                self.near = true;
                self.onset.voice(!self.heard_words);
                if self.held {
                    // The microphone is paused: nothing it hears stops anything.
                    return Vec::new();
                }
                self.phrase_began.get_or_insert(now);
                self.phrase_in_echo |= self.echo_time(now);
                if self.speaking() && !self.held {
                    tracing::info!("talk: the user's voice over the speech stops it");
                    return self.interrupt(now);
                }
                self.user_talking = true;
                Vec::new()
            }
            // A voice that said no words (a cough, a word too quiet to make
            // out): the speech goes on. With words, their phrase decides.
            // The user's own voice ends when its words had time to come.
            Heard::Voice(false) | Heard::Near(false) if !self.heard_words => {
                let near = matches!(heard, Heard::Near(_));
                if near {
                    self.near = false;
                } else if self.near {
                    return Vec::new();
                }
                self.forget_phrase();
                if self.cut.is_some() || !self.paused.is_empty() {
                    tracing::info!(near, "talk: the voice said no words: a false interruption");
                }
                self.resume(now)
            }
            Heard::Near(false) => {
                self.near = false;
                Vec::new()
            }
            Heard::Voice(false) => Vec::new(),
            Heard::Phrase(phrase) => {
                (self.heard_final, self.heard_mark) = (0, 0);
                self.heard_words = false;
                let began = self.phrase_began.take().unwrap_or(now);
                let echo = self.echo_reference(began);
                // A question read aloud is answered only by a phrase begun after it was heard whole ([`onset`]).
                let over_question = self.onset.phrase();
                let echo_words = std::mem::take(&mut self.echo_words);
                // Always checked again when the phrase overlapped the speech
                // or its echo, even if it interrupted it and ends long after:
                // what it said after the echo's tail is the user's.
                let began_in_echo = std::mem::take(&mut self.phrase_in_echo);
                let part = if self.echo_time(now) {
                    judge::EchoPart::Whole
                } else if began_in_echo {
                    judge::EchoPart::Head(echo_words)
                } else {
                    judge::EchoPart::Nothing
                };
                let moment = judge::Moment {
                    echo: part,
                    over_speech: self.cut.is_some() || !self.paused.is_empty() || self.speaking(),
                    held: self.held,
                    busy: working || self.waiting,
                    cancelled: self.echo == Some(EchoStatus::Cancelled),
                };
                let verdict = judge::phrase(phrase, &moment, &echo);
                if part != judge::EchoPart::Nothing {
                    // Why, for the next such case to be read in the journal.
                    let likeness = heard::likeness(phrase, &echo);
                    tracing::info!(%phrase, ?verdict, ?part, likeness, speeches = echo.len(), "talk: a phrase over the speakers");
                }
                self.user_talking = false;
                match verdict {
                    // Not the user after all, or a «угу» that only listened:
                    // the speech goes on, from where it was cut if it was.
                    judge::Verdict::Echo => {
                        // Not sent: the line shows what was taken for echo, so the user may say it again (#1115).
                        self.echoed = Some(phrase.to_string());
                        self.resume(now)
                    }
                    judge::Verdict::Listening => self.resume(now),
                    judge::Verdict::Aside => Vec::new(),
                    judge::Verdict::Back { then: None } => self.mic_on(),
                    // Back with a question: it is answered, no «Слушаю» first.
                    judge::Verdict::Back { then: Some(request) } => {
                        let mut out = self.unhold();
                        out.extend(self.request(request, now));
                        out
                    }
                    // «Стоп» while a question read to them waits refuses it too ([`consent`]).
                    judge::Verdict::Stop { turn } => {
                        let mut out = self.asked_stopped(phrase);
                        out.extend(self.stop_word(turn, now));
                        out
                    }
                    judge::Verdict::Hold { first } => {
                        let mut out = first.map(|r| self.request(r, now)).unwrap_or_default();
                        out.extend(self.mic_off(now));
                        out
                    }
                    // To the agent — or the answer to a question read to them ([`consent`]).
                    judge::Verdict::Request => self.answer_or_request(phrase.clone(), over_question, now),
                }
            }
        }
    }

    /// The phrase sent ([`Do::Send`]) never reached the agent: no answer is
    /// coming for it, and a «стоп» said now has no turn to stop.
    pub fn unsent(&mut self) {
        self.waiting = false;
    }

    /// The user's words go to the agent: what it still says of an earlier
    /// turn is not spoken over the new question.
    fn request(&mut self, text: String, now: Instant) -> Vec<Do> {
        // What of the answer they did not hear the agent is told, ahead of their words, and the rest of the turn (#1402).
        let mut out = self.unheard_left(now);
        out.extend(self.hush_all(now));
        self.mute();
        // A quick phrase on what came before these words is not said after them ([`quick`]).
        self.quick_overtaken();
        self.waiting = true;
        self.status = None;
        out.push(Do::Send(text));
        out
    }

    /// The phrase being heard is over with no words: what it was, if it
    /// began in the speakers' echo, is forgotten — a voice they left in the
    /// microphone made the next phrase, a minute later, be checked for
    /// echo against everything said and dropped (2026-11-11 15:14).
    fn forget_phrase(&mut self) {
        self.phrase_began = None;
        self.phrase_in_echo = false;
        self.echo_words = 0;
    }

    /// What became of speech `ticket`.
    pub fn spoke(&mut self, ticket: u64, spoke: &Spoke, now: Instant) -> Vec<Do> {
        if let Some(out) = self.spoke_heard(ticket, spoke) {
            return out;
        }
        let Some(at) = self.speeches.iter().position(|s| s.ticket == ticket) else { return Vec::new() };
        match spoke {
            Spoke::Heard(..) => Vec::new(),
            Spoke::Started => {
                self.speeches[at].started = Some(now);
                // What was heard before the voice began is no interruption of it.
                self.heard_mark = self.heard_final;
                Vec::new()
            }
            Spoke::Ended(end) => {
                self.asked_spoke(ticket, *end == SpeechEnd::Done, now);
                self.ask_spoke(ticket, *end == SpeechEnd::Done);
                self.quick_heard_until(ticket, now);
                let speech = self.speeches.remove(at);
                self.paused.retain(|t| *t != ticket);
                // Heard to its end though more was to come: the voice service closed it
                // (nothing came for a while) and played it out. The rest of the answer
                // opens a speech of its own instead of going nowhere (#1386); one stopped
                // stays stopped.
                if speech.open && *end == SpeechEnd::Done {
                    if let Some(r) = self.reading.as_mut().filter(|r| r.ticket == Some(ticket)) {
                        tracing::info!(ticket, "talk: the answer's speech was closed by the voice: what follows opens another");
                        r.ticket = None;
                        self.closed = Some(ticket);
                    }
                }
                if speech.started.is_some() || *end == SpeechEnd::Done {
                    self.remember(speech.text, now);
                    self.spoke_at = Some(now);
                }
                Vec::new()
            }
            Spoke::Failed(why) | Spoke::Refused(why) => {
                // No voice, nothing read: the card is the window's.
                self.asked_over();
                self.quick_heard_until(ticket, now);
                self.speeches.remove(at);
                self.paused.retain(|t| *t != ticket);
                // The rest would fail the same way: the answer stays in the chat.
                self.broken = true;
                self.status = Some(crate::words::talk::voice(why));
                self.hush_all(now)
            }
        }
    }

    /// `pieces` of the answer being read go to its speech, opened with the
    /// first of them; `more`: the answer goes on.
    fn stream(&mut self, pieces: Vec<String>, more: bool, out: &mut Vec<Do>) {
        let text = pieces.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
        let Some(reading) = self.reading.as_mut() else { return };
        if self.broken {
            return;
        }
        match reading.ticket {
            None if text.is_empty() => {}
            None => {
                self.next_ticket += 1;
                let ticket = self.next_ticket;
                reading.ticket = Some(ticket);
                // The answer's first words after a quick phrase go on from it ([`quick`]).
                let text = self.quick_join(text);
                if self.quick_holds(ticket) {
                    self.speeches.push(Speech::new(ticket, text, true, more));
                } else {
                    self.open_speech(ticket, text, more, out);
                }
                if let Some(s) = self.speeches.iter_mut().find(|s| s.ticket == ticket) {
                    s.answer = true;
                }
            }
            Some(ticket) => {
                if text.is_empty() && more {
                    return;
                }
                // The text before is followed by a space: sentences do not run together.
                let text = if text.is_empty() { text } else { format!(" {text}") };
                let Some(s) = self.speeches.iter_mut().find(|s| s.ticket == ticket) else { return };
                s.text.push_str(&text);
                s.open = more;
                if !s.withheld {
                    out.push(Do::Append { ticket, text, more });
                }
            }
        }
    }

    /// Speech `ticket` begins with `text`, or waits while the user talks.
    fn open_speech(&mut self, ticket: u64, text: String, more: bool, out: &mut Vec<Do>) {
        let withheld = self.user_talking;
        self.speeches.push(Speech::new(ticket, text.clone(), withheld, more));
        if !withheld {
            out.push(Do::Speak { ticket, text, more });
        }
    }

    /// The user's phrase is over (or was not theirs): speech withheld for
    /// it goes to the voice, as much as was asked for.
    fn release(&mut self) -> Vec<Do> {
        self.user_talking = false;
        let mut out = Vec::new();
        let held = self.quick.waiting;
        for s in self.speeches.iter_mut().filter(|s| s.withheld && Some(s.ticket) != held) {
            s.withheld = false;
            out.push(Do::Speak { ticket: s.ticket, text: s.text.clone(), more: s.open });
        }
        // The answer held for the pause after a quick phrase goes when that is over ([`quick`]).
        out.extend(self.tick(Instant::now()));
        out
    }

    /// The answer being read is complete: its last sentences close its speech.
    fn close_reading(&mut self, out: &mut Vec<Do>) {
        let rest = self.chunker.finish();
        self.stream(rest, false, out);
        self.reading = None;
    }

    /// A speech of its own, whole (the approval's announcement).
    pub(super) fn say_whole(&mut self, text: String, out: &mut Vec<Do>) {
        if self.broken {
            return;
        }
        self.next_ticket += 1;
        let ticket = self.next_ticket;
        self.open_speech(ticket, text, false, out);
    }

    /// A speech that was heard from the speakers (to its end or cut off) until `at`.
    fn remember(&mut self, text: String, at: Instant) {
        self.said.push_back((text, at));
        while self.said.len() > SAID {
            self.said.pop_front();
        }
    }

    /// «Стоп»: silence; `interrupt`: the agent's turn stops too (never its
    /// tasks, which are not this turn).
    fn stop_word(&mut self, interrupt: bool, now: Instant) -> Vec<Do> {
        let mut out = self.unheard_exactly(now);
        out.extend(self.hush_all(now));
        self.mute();
        if interrupt {
            out.push(Do::Interrupt);
            self.waiting = false;
        }
        out
    }

    /// Nothing more of the answer under way is spoken, nor what was cut off.
    fn mute(&mut self) {
        self.cut = None;
        self.muted_after = Some(self.last_seq);
        self.chunker = Chunker::default();
        self.reading = None;
    }

    /// Silence everything queued. The speech playing is cut off mid-air and
    /// a hushed speech never says it ended, so what of it was heard is
    /// remembered here and its echo is expected for [`ECHO_TAIL`] from `now`.
    /// Speech withheld is dropped: the voice never had it.
    fn hush_all(&mut self, now: Instant) -> Vec<Do> {
        self.paused.clear();
        self.closed = None;
        self.reckoned = None;
        // Hushed, the answer held for the pause after a quick phrase waits for nothing.
        self.quick.waiting = None;
        self.quick.said = None;
        let speeches = std::mem::take(&mut self.speeches);
        self.ask_hushed(&speeches);
        if let Some(r) = self.reading.as_mut().filter(|_| !speeches.is_empty()) {
            r.ticket = None;
        }
        let speeches: Vec<Speech> = speeches.into_iter().filter(|s| !s.withheld).collect();
        if speeches.is_empty() {
            return Vec::new();
        }
        // The one playing: it said so, or it is the first in the queue.
        for s in speeches.iter().enumerate().filter(|(i, s)| s.started.is_some() || *i == 0).map(|(_, s)| s) {
            self.remember(s.text.clone(), now);
        }
        self.spoke_at = Some(now);
        vec![Do::Hush(speeches.into_iter().map(|s| s.ticket).collect())]
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::Entry;
    use crate::{Approval, Tool};

    /// A phrase going to the agent: the mark that the turn's rest will not be said, then the words.
    fn sent(text: &str) -> [Do; 2] {
        [Do::Unheard { text: String::new(), cut: false, rest: true }, Do::Send(text.into())]
    }

    #[test]
    fn the_rest_of_an_answer_after_its_speech_ended_is_said_not_dropped() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("Собери проект"))];
        t.observe(Some(7), &journal);
        journal.push(text(2, "Запускаю сборку. Это займёт пару минут. Готово"));
        let first = t.observe(Some(7), &journal);
        assert_eq!(said(&first), ["Запускаю сборку. Это займёт пару минут."], "the last sentence waits for its end");
        let now = Instant::now();
        t.spoke(1, &Spoke::Started, now);
        // The service closed it, played it out.
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), now + Duration::from_secs(31));
        journal.push(finished(3));
        let rest = t.observe(Some(7), &journal);
        assert!(rest.iter().any(|d| matches!(d, Do::Speak { text, .. } if text.contains("Готово"))), "{rest:?}");
    }

    pub(super) fn entry(seq: u64, item: Item) -> Entry {
        Entry { seq, at: 1_000 + seq as i64, item }
    }
    pub(super) fn text(seq: u64, delta: &str) -> Entry {
        entry(seq, Item::Agent { event: Event::Text { id: format!("m{seq}"), delta: delta.into() } })
    }
    pub(super) fn finished(seq: u64) -> Entry {
        entry(seq, Item::Agent { event: Event::TurnFinished { ok: true, error: None } })
    }
    pub(super) fn hearing(text: &str, tail: &str) -> Heard {
        Heard::Hearing { text: format!("{text}{tail}"), tail: tail.into() }
    }
    fn phrase(text: &str) -> Heard {
        Heard::Phrase(text.into())
    }
    /// What is said: a new speech's text, and appended text after `+`
    /// (`|` when it closes the speech).
    /// `out` without what the agent is told of an answer not heard
    /// ([`unheard`]): what the voice and the agent are asked to do.
    pub(super) fn voiced(out: Vec<Do>) -> Vec<Do> {
        out.into_iter().filter(|d| !matches!(d, Do::Unheard { .. })).collect()
    }

    pub(super) fn said(out: &[Do]) -> Vec<String> {
        out.iter()
            .filter_map(|d| match d {
                Do::Speak { text, .. } => Some(text.clone()),
                Do::Append { text, more, .. } => Some(format!("+{text}{}", if *more { "" } else { "|" })),
                _ => None,
            })
            .collect()
    }
    fn tickets(out: &[Do]) -> Vec<u64> {
        out.iter().filter_map(|d| if let Do::Speak { ticket, .. } = d { Some(*ticket) } else { None }).collect()
    }
    pub(super) fn on() -> Heard {
        Heard::Listening { state: ListenState::On, echo: None, reason: None }
    }

    /// Talk turned on at 1000 ms, listening, on session 7.
    pub(super) fn talking() -> Talk {
        let mut t = Talk::default();
        assert_eq!(t.toggle(1_000), [Do::Listen]);
        assert_eq!(t.phase(false), Phase::Starting);
        t.heard(&on(), false, Instant::now());
        assert_eq!(t.phase(false), Phase::Listening);
        t.observe(Some(7), &[]);
        t
    }

    #[test]
    fn on_hold_nothing_is_sent_or_spoken_until_the_user_is_back() {
        let mut t = talking();
        let now = Instant::now();
        let out = t.heard(&phrase("Подожди, у меня звонок"), false, now);
        assert_eq!(said(&out), [mic_off_said()], "the hold is not sent, only said");
        assert_eq!(out.last(), Some(&Do::Doze(true)));
        assert_eq!(t.phase(false), Phase::Held);
        assert!(t.heard(&phrase("Алло, да, привет, сейчас посмотрю"), false, now).is_empty(), "said to someone else");
        assert!(t.heard(&phrase("стоп"), false, now).is_empty(), "nor a stop meant for the call");
        let journal = vec![entry(1, Item::user("сделай")), text(2, "Задача три закончила, всё собрано и проверено.")];
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "the dispatcher's news waits in the chat");
        assert_eq!(said(&t.heard(&phrase("Я вернулся"), false, now)), [back()]);
        assert_eq!(t.phase(false), Phase::Speaking);
        assert_eq!(t.heard(&phrase("Что там с задачами?"), false, now).last(), Some(&Do::Send("Что там с задачами?".into())));
    }

    #[test]
    fn the_dispatcher_keeping_silent_is_not_spoken() {
        let mut t = talking();
        let mut journal = vec![entry(1, Item::user("алло, слышишь меня?")), text(2, "[мол")];
        assert!(t.observe(Some(7), &journal).is_empty());
        journal[1] = text(2, nova_agent::wire::SILENT);
        journal.push(finished(3));
        assert!(said(&t.observe(Some(7), &journal)).is_empty());
        journal.push(text(4, "[Ссылка] на отчёт готова, посмотрите в чате."));
        journal.push(finished(5));
        assert_eq!(said(&t.observe(Some(7), &journal)).len(), 1, "a bracket alone is no silence");
    }

    #[test]
    fn a_phrase_is_sent_and_the_answer_streams_into_one_speech() {
        let mut t = talking();
        let now = Instant::now();
        t.heard(&hearing("Что занимает", " место"), false, now);
        assert_eq!(t.heard(&phrase("Что занимает место на диске?"), false, now), sent("Что занимает место на диске?"));
        assert_eq!(t.phase(false), Phase::Thinking);
        let mut journal = vec![entry(1, Item::user("Что занимает место на диске?")), text(2, "Больше всего места занимает папка Видео. Ещё")];
        let out = t.observe(Some(7), &journal);
        assert_eq!(out, [Do::Speak { ticket: 1, text: "Больше всего места занимает папка Видео.".into(), more: true }], "the first sentence opens the speech");
        assert_eq!(t.phase(true), Phase::Speaking);
        // The same entry grows: only what is new is added; the turn's end closes it.
        journal[1] = text(2, "Больше всего места занимает папка Видео. Ещё кэш браузера, его можно почистить.\n```\ndu -sh ~/*\n```");
        assert_eq!(said(&t.observe(Some(7), &journal)), [format!("+ Ещё кэш браузера, его можно почистить. {}", text::code_shown())], "sentences ready together go together");
        journal.push(finished(3));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["+|"]);
        assert!(t.observe(Some(7), &journal).is_empty(), "nothing twice");
        t.spoke(1, &Spoke::Started, now);
        assert_eq!(t.phase(false), Phase::Speaking);
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), now);
        assert_eq!(t.phase(false), Phase::Listening);
    }

    #[test]
    fn each_text_entry_is_a_speech_closed_when_anything_follows_it() {
        let mut t = talking();
        let tool = entry(2, Item::Agent { event: Event::ToolStarted { id: "c".into(), tool: Tool::Command { command: "ls".into(), cwd: None } } });
        let journal = [text(1, "Сейчас посмотрю, что лежит в папке проектов"), tool, text(3, "В папке четыре проекта, самый свежий — NovaOS.\n"), finished(4)];
        assert!(t.observe(Some(7), &journal[..1]).is_empty(), "no sentence ended yet");
        let out = t.observe(Some(7), &journal[..2]);
        assert_eq!(out, [Do::Speak { ticket: 1, text: "Сейчас посмотрю, что лежит в папке проектов".into(), more: false }], "a tool call ends the text before it");
        let out = t.observe(Some(7), &journal);
        assert_eq!(said(&out), ["В папке четыре проекта, самый свежий — NovaOS.", "+|"]);
        assert_eq!(tickets(&out), [2]);
    }

    #[test]
    fn history_and_other_sessions_are_not_spoken() {
        let mut t = talking();
        let old = Entry { seq: 1, at: 10, item: Item::Agent { event: Event::Text { id: "x".into(), delta: "Старый ответ, давно прочитанный.\n".into() } } };
        assert!(t.observe(Some(7), std::slice::from_ref(&old)).is_empty(), "before talk was on");
        let out = t.observe(Some(7), &[old.clone(), text(2, "Новый ответ на вопрос пользователя.\n")]);
        assert_eq!(tickets(&out), [1]);
        // Another session: what was queued is silenced, its journal starts afresh.
        let out = t.observe(Some(9), &[old]);
        assert_eq!(out, [Do::Hush(vec![1])]);
        assert!(!t.speaking());
    }

    #[test]
    fn updates_told_to_the_dispatcher_do_not_unmute_it() {
        let mut t = talking();
        t.observe(Some(7), &[text(1, "Запускаю две задачи, расскажу, как пойдут. ")]);
        assert!(t.escape().is_some());
        let update = entry(2, Item::said_by(crate::UPDATES, "[обновления задач]\nЗадача 2: готово"));
        let journal = [text(1, "Запускаю две задачи, расскажу, как пойдут. "), update, text(3, "Вторая задача готова, тесты прошли. ")];
        assert!(t.observe(Some(7), &journal).is_empty(), "silenced until the user speaks");
        let journal = [&journal[..], &[entry(4, Item::user("а первая?")), text(5, "Первая ещё работает, план два из пяти. ")]].concat();
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Первая ещё работает, план два из пяти."]);
    }

    #[test]
    fn speaking_over_the_answer_silences_it_and_the_phrase_goes() {
        let mut t = talking();
        let now = Instant::now();
        let out = t.observe(Some(7), &[text(1, "Я установил Docker и проверил его работу. Теперь запускаю контейнер с базой. ")]);
        let ids = tickets(&out);
        assert_eq!(said(&out), ["Я установил Docker и проверил его работу. Теперь запускаю контейнер с базой."]);
        t.spoke(ids[0], &Spoke::Started, now);
        // The speakers' echo is no interruption.
        assert!(t.heard(&hearing("", "установил Docker и проверил"), true, now).is_empty());
        assert!(t.heard(&phrase("установил docker и проверил"), true, now).is_empty(), "echo is not sent");
        // The user's own words are.
        assert_eq!(t.heard(&hearing("установил docker и проверил", " подожди отмени"), true, now), [Do::Pause(ids.clone())]);
        let out = t.heard(&phrase("Подожди, отмени это"), true, now);
        assert_eq!(voiced(out), [Do::Hush(ids.clone()), Do::Send("Подожди, отмени это".into())]);
        // The old turn goes on in the journal: not spoken; the next turn after the new message is.
        let journal = [text(1, "Я установил Docker и проверил его работу. Теперь запускаю контейнер с базой. И ещё одно. "), entry(2, Item::user("Подожди, отмени это")), text(3, "Хорошо, отменяю запуск контейнера.\n")];
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Хорошо, отменяю запуск контейнера."]);
    }

    /// #1452: the old answer still streams after the user's message is in
    /// the journal (seen in a later look): it was silenced by that message
    /// and stays so — 14.11 «кно пер» was said from «Окно пер…».
    #[test]
    fn the_old_answer_growing_after_the_users_message_is_not_said() {
        let mut t = talking();
        let now = Instant::now();
        assert!(said(&t.observe(Some(7), &[text(1, "О")])).is_empty(), "too short to say yet");
        let out = t.heard(&phrase("Судя по всему, перезапуск прошёл"), false, now);
        assert!(out.contains(&Do::Send("Судя по всему, перезапуск прошёл".into())), "{out:?}");
        let mut journal = vec![text(1, "О"), entry(2, Item::user("Судя по всему, перезапуск прошёл"))];
        assert!(said(&t.observe(Some(7), &journal)).is_empty());
        journal[0] = text(1, "Окно перезапущено, разговор восстановился. ");
        journal.push(text(3, "Да, окно перезапущено, всё в порядке. "));
        assert_eq!(said(&t.observe(Some(7), &journal)), ["Да, окно перезапущено, всё в порядке."]);
    }

    #[test]
    fn what_was_heard_before_the_voice_began_interrupts_nothing() {
        let mut t = talking();
        let now = Instant::now();
        // The user still finishes a phrase as the answer comes: it waits, and
        // once the phrase turns out to be echo it begins, past what was heard.
        let ids = tickets(&t.observe(Some(7), &[text(1, "Сейчас покажу список окон. ")]));
        t.spoke(ids[0], &Spoke::Ended(SpeechEnd::Done), now);
        t.heard(&hearing("покажи мне все открытые", ""), false, now);
        let journal = [text(1, "Сейчас покажу список окон. "), finished(2), text(3, "На столах четыре окна, два из них Файлы. ")];
        assert!(t.observe(Some(7), &journal).is_empty(), "withheld");
        let ids = tickets(&t.heard(&phrase("покажу список окон"), false, now));
        t.spoke(ids[0], &Spoke::Started, now);
        assert!(t.heard(&hearing("", "окна"), true, now).is_empty(), "the echo of the new speech");
        assert!(t.speaking());
    }

    #[test]
    fn a_hushed_speech_echoes_on_and_is_not_sent() {
        let mut t = talking();
        let now = Instant::now();
        let ids = tickets(&t.observe(Some(7), &[text(1, "Сейчас я расскажу про обновление пакетов подробно. ")]));
        t.spoke(ids[0], &Spoke::Started, now);
        // Esc cuts it off mid-air; its end never comes, its echo still does.
        assert_eq!(t.escape().map(voiced), Some(vec![Do::Hush(ids)]));
        // The voice never says how much was heard here: the note goes as reckoned.
        assert_eq!(t.owed_tick(Instant::now() + unheard::HEARD_WAIT).len(), 1);
        let soon = now + Duration::from_millis(500);
        assert!(t.heard(&phrase("расскажу про обновление пакетов"), false, soon).is_empty());
        assert_eq!(t.take_echoed().as_deref(), Some("расскажу про обновление пакетов"), "the window shows it was taken for echo (#1115)");
        assert_eq!(t.take_echoed(), None, "once");
        // Well after it, the same words are the user's.
        let later = now + ECHO_TAIL + Duration::from_millis(100);
        assert_eq!(t.heard(&phrase("расскажу про обновление пакетов"), false, later), sent("расскажу про обновление пакетов"));
    }

    #[test]
    fn a_short_or_echoing_interim_does_not_interrupt_and_a_long_own_one_does() {
        let mut t = talking();
        let now = Instant::now();
        let ids = tickets(&t.observe(Some(7), &[text(1, "Я установил Docker и проверил его работу. ")]));
        t.spoke(ids[0], &Spoke::Started, now);
        assert!(t.heard(&hearing("", "да нет"), true, now).is_empty(), "under 12 characters");
        assert!(t.heard(&hearing("", "docker удали проверил"), true, now).is_empty(), "two thirds the speech's words");
        assert!(t.speaking());
        assert_eq!(t.heard(&hearing("", "подожди минутку"), true, now), [Do::Pause(ids)]);
    }

    #[test]
    fn a_phrase_that_overlapped_the_speech_is_checked_for_echo_at_its_end() {
        let mut t = talking();
        let now = Instant::now();
        let ids = tickets(&t.observe(Some(7), &[text(1, "Сейчас я расскажу про обновление пакетов подробно. ")]));
        t.spoke(ids[0], &Spoke::Started, now);
        assert!(t.heard(&hearing("расскажу про обновление пакетов", ""), true, now).is_empty());
        assert_eq!(t.heard(&hearing("расскажу про обновление пакетов", " эй послушай меня"), true, now), [Do::Pause(ids.clone())]);
        // The finished phrase, long after the echo's tail, is mostly the speech: echo, not sent;
        // the interruption was false and the speech goes on where it was.
        let later = now + ECHO_TAIL * 3;
        let out = t.heard(&phrase("расскажу про обновление пакетов эй"), true, later);
        assert_eq!(out, [Do::Resume(ids.clone())]);
        t.spoke(ids[0], &Spoke::Ended(SpeechEnd::Done), later);
        // The next phrase began in silence: the same words are the user's.
        let after = later + ECHO_TAIL * 2;
        assert!(t.heard(&hearing("", "расскажу про обновление"), false, after).is_empty());
        assert_eq!(t.heard(&phrase("расскажу про обновление"), false, after), sent("расскажу про обновление"));
    }

    #[test]
    fn the_microphone_state_echo_and_level_reach_the_window() {
        let mut t = talking();
        let now = Instant::now();
        assert!(!t.echo_uncancelled(), "nothing said yet");
        t.heard(&Heard::Listening { state: ListenState::On, echo: Some(EchoStatus::TextOnly), reason: None }, false, now);
        assert!(t.echo_uncancelled());
        t.heard(&Heard::Level(0.6), false, now);
        assert!(t.listening() && (t.level - 0.6).abs() < 1e-6);
        // Dictation borrows the microphone: «Пауза».
        t.heard(&Heard::Listening { state: ListenState::Paused, echo: None, reason: None }, false, now);
        assert_eq!((t.phase(false), t.level, t.listening()), (Phase::Paused, 0.0, false));
        assert!(t.echo_uncancelled(), "a state without echo keeps what was said");
        t.heard(&on(), false, now);
        assert_eq!(t.phase(true), Phase::Thinking);
        // Off by itself while it listened: asked for again, the talk stays on (`again.rs`).
        assert!(t.heard(&Heard::Listening { state: ListenState::Off, echo: None, reason: Some("Нет сети".into()) }, false, now).is_empty());
        assert!(t.on() && t.status.as_deref().is_some_and(|s| s.contains("Нет сети")));
        assert_eq!(t.stop(None), [Do::Unheard { text: String::new(), cut: false, rest: true }, Do::Unlisten]);
        assert_eq!(t.toggle(2_000), [Do::Listen]);
        assert!(!t.echo_uncancelled(), "on again: forgotten");
        assert_eq!(t.heard(&Heard::Refused("another client listens to the user".into()), false, now), [Do::Unlisten]);
        assert!(!t.on());
    }

    #[test]
    fn a_stop_word_in_the_assistants_speech_does_not_stop_it() {
        let mut t = talking();
        let now = Instant::now();
        let ids = tickets(&t.observe(Some(7), &[text(1, "Отмена. Тихо закрываю все окна на столе. ")]));
        t.spoke(ids[0], &Spoke::Started, now);
        assert!(t.heard(&hearing("", "отмена"), true, now).is_empty());
        assert!(t.heard(&hearing("", "тихо"), true, now).is_empty());
        assert!(t.heard(&phrase("Отмена."), true, now).is_empty(), "neither stop nor message");
        assert!(t.speaking());
        assert_eq!(voiced(t.heard(&hearing("", "стоп"), true, now)), [Do::Hush(ids)]);
    }

    #[test]
    fn stop_over_the_speech_only_silences_it_and_esc_silences() {
        let mut t = talking();
        let now = Instant::now();
        let ids = tickets(&t.observe(Some(7), &[text(1, "Начинаю долгую установку пакетов, это займёт время. ")]));
        assert_eq!(voiced(t.heard(&hearing("", "стоп"), true, now)), [Do::Hush(ids)], "the agent's turn goes on");
        assert!(t.heard(&phrase("Стоп."), true, now).is_empty(), "already stopped; not sent, the agent not stopped");
        let journal = [text(1, "Начинаю долгую установку пакетов, это займёт время. "), entry(2, Item::user("ещё")), text(3, "Продолжаю установку пакетов, осталось немного. ")];
        let ids = tickets(&t.observe(Some(7), &journal));
        assert_eq!(t.escape().map(voiced), Some(vec![Do::Hush(ids)]));
        assert_eq!(t.escape(), None);
    }

    #[test]
    fn stop_in_silence_stops_the_agents_turn() {
        let mut t = talking();
        let now = Instant::now();
        assert_eq!(t.heard(&phrase("Сколько места на диске?"), false, now), sent("Сколько места на диске?"));
        let later = now + ECHO_TAIL * 2;
        assert_eq!(t.heard(&phrase("Стоп"), true, later), [Do::Interrupt]);
        assert!(t.heard(&phrase("Стоп"), false, later).is_empty(), "nothing to stop: nothing sent either");
    }

    /// 2026-11-04: «Остановить.» said to a long answer was sent to the
    /// dispatcher, which went looking for tasks to stop, and the answer to
    /// a task's news was spoken right after it.
    #[test]
    fn any_form_of_stop_over_a_long_answer_only_silences_it() {
        let mut t = talking();
        let now = Instant::now();
        t.heard(&Heard::Listening { state: ListenState::On, echo: Some(EchoStatus::Cancelled), reason: None }, false, now);
        let answer = text(1, "Файл пришёл не из репозитория. Скачанный установщик создаёт другой файл. ");
        let ids = tickets(&t.observe(Some(7), std::slice::from_ref(&answer)));
        t.spoke(ids[0], &Spoke::Started, now);
        // The canceller is on: «остано…» is enough, well before the phrase ends.
        assert!(voiced(t.heard(&hearing("", "оста"), true, now)).len() == 1, "a cut-off stop word stops the speech");
        assert!(!t.speaking());
        assert!(t.heard(&phrase("Остановить."), true, now).is_empty(), "not sent, the agent not stopped");
        // The task's news comes: it stays in the chat.
        let update = entry(2, Item::said_by(crate::UPDATES, "[обновления задач]\nЗадача 106: готово"));
        let journal = [answer, update, text(3, "Задача сто шесть закончила разбор. ")];
        assert!(t.observe(Some(7), &journal).is_empty());
    }

    #[test]
    fn with_the_echo_cancelled_a_word_over_the_answer_stops_it() {
        let mut t = talking();
        let now = Instant::now();
        t.heard(&Heard::Listening { state: ListenState::On, echo: Some(EchoStatus::Cancelled), reason: None }, false, now);
        let ids = tickets(&t.observe(Some(7), &[text(1, "Я установил Docker и проверил его работу. ")]));
        t.spoke(ids[0], &Spoke::Started, now);
        assert!(t.heard(&hearing("", "да да"), true, now).is_empty());
        assert_eq!(t.heard(&hearing("", "слушай"), true, now), [Do::Pause(ids)]);
    }

    #[test]
    fn with_the_echo_cancelled_the_users_word_stops_the_speech_whatever_it_is() {
        let mut t = talking();
        let now = Instant::now();
        t.heard(&Heard::Listening { state: ListenState::On, echo: Some(EchoStatus::Cancelled), reason: None }, false, now);
        let ids = tickets(&t.observe(Some(7), &[text(1, "Я установил Docker и проверил его работу. Теперь запускаю контейнер. ")]));
        t.spoke(ids[0], &Spoke::Started, now);
        // The voice alone stops nothing; its first word unlike the speech does.
        assert!(t.heard(&Heard::Voice(true), true, now).is_empty());
        assert_eq!(t.heard(&hearing("", "погоди-ка"), true, now), [Do::Pause(ids.clone())]);
        // A word the engine got wrong is still no message of a stop.
        assert!(t.heard(&hearing("", "астанавить"), true, now).is_empty());
        let out = t.heard(&phrase("Астанавить"), true, now);
        assert_eq!(voiced(out), [Do::Hush(ids), Do::Send("Астанавить".into())], "the dispatcher hears it as «stop talking»");
        assert!(!t.speaking());
    }

    /// Talk with the echo cancelled, speaking `answer` (still streaming)
    /// for `played`; the speech's ticket.
    fn speaking_for(answer: &str, played: Duration) -> (Talk, u64, Instant) {
        let mut t = talking();
        let start = Instant::now();
        t.heard(&Heard::Listening { state: ListenState::On, echo: Some(EchoStatus::Cancelled), reason: None }, false, start);
        let ids = tickets(&t.observe(Some(7), &[text(1, answer)]));
        t.spoke(ids[0], &Spoke::Started, start);
        (t, ids[0], start + played)
    }

    const LONG: &str = "Файл пришёл не из репозитория. Скачанный установщик создаёт другой файл. А у нас лежит другой. ";

    #[test]
    fn a_cough_over_the_speech_does_not_stop_it() {
        let (mut t, id, now) = speaking_for(LONG, Duration::from_millis(3500));
        assert!(t.heard(&Heard::Voice(true), true, now).is_empty(), "no words: nothing stops");
        // The answer goes on meanwhile, into the same speech.
        let journal = [text(1, LONG), text(2, "Это пока догадка. ")];
        assert_eq!(said(&t.observe(Some(7), &journal)), ["+ А у нас лежит другой.|"]);
        assert!(t.heard(&Heard::Voice(false), true, now + Duration::from_millis(500)).is_empty(), "nothing said again");
        assert!(t.speaking());
        assert_eq!(t.speeches.len(), 1);
        assert_eq!(t.speeches[0].ticket, id);
    }

    /// What the canceller leaves of the speakers sounds like a voice to the
    /// detector, again and again over a long answer: the assistant cut
    /// itself off and said the last words again each time — a stutter
    /// (2026-11-11). It must never hush its own speech or say it again.
    #[test]
    fn the_speakers_left_in_the_microphone_never_stop_the_speech() {
        let (mut t, _, start) = speaking_for(ANSWER, Duration::ZERO);
        for i in 0..8u64 {
            let at = start + Duration::from_millis(700 * i);
            assert!(t.heard(&Heard::Voice(true), true, at).is_empty(), "voice {i} hushed the speech");
            assert!(t.heard(&Heard::Voice(false), true, at + Duration::from_millis(300)).is_empty(), "voice {i} said words again");
        }
        assert!(t.speaking());
        // Its words too, heard back from the speakers, stop nothing.
        assert!(t.heard(&hearing("", "она поищет по сессиям"), true, start + Duration::from_secs(6)).is_empty());
    }

    /// The dispatcher's answer as it came (journal 84, seq 1716): one long
    /// first sentence, all of it at once.
    const ANSWER: &str = "Запустил задачу 135: она поищет по сессиям, веткам и пул-реквестам работу про картинки с превьюшками в диалоге \
                          и выяснит, на чём она остановилась и почему не влита. Ничего не меняет, только читает. Сообщу, что найдёт.";

    #[test]
    fn a_false_interruption_in_a_long_first_sentence_does_not_say_the_answer_again() {
        // Six seconds in, a voice over the speech that says nothing (a cough, the echo).
        let (mut t, id, now) = speaking_for(ANSWER, Duration::from_secs(6));
        assert_eq!(t.heard(&hearing("", "погоди-ка"), true, now), [Do::Pause(vec![id])]);
        // The recogniser takes it back: it was «ага». The speech goes on where it was.
        assert_eq!(t.heard(&phrase("Ага."), true, now + Duration::from_millis(500)), [Do::Resume(vec![id])]);
        // A desktop that cannot pause: said again from text, two words before the place reckoned.
        let (mut t, id, now) = speaking_for(ANSWER, Duration::from_secs(6));
        assert_eq!(t.heard(&hearing("", "погоди-ка"), true, now), [Do::Pause(vec![id])]);
        assert_eq!(t.unpaused(now), [Do::Hush(vec![id])]);
        let out = t.heard(&phrase("Ага."), true, now + Duration::from_millis(500));
        let again = said(&out);
        assert_eq!(again.len(), 1, "{again:?}");
        assert!(!again[0].starts_with("Запустил задачу"), "the answer is said again from its start: {again:?}");
        assert!(ANSWER.contains(&again[0]) && again[0].len() < ANSWER.len(), "what is left of it: {again:?}");
        assert!(again[0].starts_with("работу про картинки"), "two words before the one cut: {again:?}");
    }

    #[test]
    fn a_listening_word_over_the_speech_does_not_end_it() {
        let (mut t, id, now) = speaking_for(LONG, Duration::from_secs(1));
        assert!(t.heard(&Heard::Voice(true), true, now).is_empty());
        assert!(t.heard(&hearing("", "угу ну да"), true, now).is_empty(), "a «угу» never cuts the speech off");
        assert!(t.heard(&Heard::Voice(false), true, now).is_empty(), "words came: the phrase decides");
        assert!(t.heard(&phrase("Угу, ну да."), true, now).is_empty(), "not sent: the speech goes on");
        assert_eq!(t.speeches.iter().map(|s| s.ticket).collect::<Vec<_>>(), [id]);
    }

    /// 2026-11-11 13:53 (#1107): «Угу» over the answer, too short to cut it
    /// off, still hushed it at the phrase's end — its tail lost — and went
    /// to the agent as a request.
    #[test]
    fn a_short_listening_word_over_the_speech_is_neither_a_hush_nor_a_request() {
        let (mut t, id, now) = speaking_for(LONG, Duration::from_secs(1));
        assert!(t.heard(&Heard::Voice(true), true, now).is_empty());
        assert!(t.heard(&hearing("", "Угу"), true, now).is_empty());
        let later = now + Duration::from_secs(3);
        assert!(t.heard(&Heard::Voice(false), true, later).is_empty());
        let out = t.heard(&phrase("Угу."), true, later);
        assert!(out.is_empty(), "{out:?}");
        assert!(t.speaking());
        assert_eq!(t.speeches[0].ticket, id);
        // The answer goes on into the same speech, and the next one is not muted.
        let journal = [text(1, LONG), text(2, "Это пока догадка. ")];
        assert_eq!(said(&t.observe(Some(7), &journal)), ["+ А у нас лежит другой.|"]);
        // A short word of the user's own over the speech still stops it and goes.
        let out = t.heard(&phrase("Нет."), true, later);
        assert_eq!(voiced(out), [Do::Hush(vec![id]), Do::Send("Нет.".into())]);
    }

    /// 2026-11-11 13:59 (#1108): a question begun 0.7 s after the answer
    /// ended and going on for six seconds was dropped as the speakers' echo:
    /// half its words were in the last six answers.
    #[test]
    fn a_question_begun_just_after_the_answer_is_sent() {
        use judge::tests::{QUESTION, SIX};
        let mut t = talking();
        let start = Instant::now();
        t.heard(&Heard::Listening { state: ListenState::On, echo: Some(EchoStatus::Cancelled), reason: None }, false, start);
        let mut journal = Vec::new();
        let mut at = start;
        for (i, answer) in SIX.iter().enumerate() {
            journal.push(text(2 * i as u64 + 1, answer));
            journal.push(finished(2 * i as u64 + 2));
            let ids = tickets(&t.observe(Some(7), &journal));
            assert_eq!(ids.len(), 1, "answer {i} is spoken");
            t.spoke(ids[0], &Spoke::Started, at);
            at += Duration::from_secs(8);
            t.spoke(ids[0], &Spoke::Ended(SpeechEnd::Done), at);
            at += Duration::from_secs(30);
        }
        let ended = at - Duration::from_secs(30);
        let ms = |ms: u64| ended + Duration::from_millis(ms);
        assert!(t.heard(&Heard::Voice(true), false, ms(700)).is_empty());
        assert!(t.heard(&hearing("", "А что"), false, ms(1200)).is_empty());
        assert!(t.heard(&hearing("А что", " такое флак? Расскажи"), false, ms(2500)).is_empty());
        assert!(t.heard(&Heard::Voice(false), false, ms(5700)).is_empty());
        assert_eq!(t.heard(&phrase(QUESTION), false, ms(6700)), sent(QUESTION));
        // The speakers' own words just after it still are their echo.
        journal.extend([entry(13, Item::user(QUESTION)), text(14, "Флак — это нестабильный тест. ")]);
        let ids = tickets(&t.observe(Some(7), &journal));
        t.spoke(ids[0], &Spoke::Ended(SpeechEnd::Done), ms(9000));
        assert!(t.heard(&hearing("", "нестабильный тест"), false, ms(9500)).is_empty());
        assert!(t.heard(&phrase("Нестабильный тест."), false, ms(10_500)).is_empty(), "echo is not sent");
    }

    /// 2026-11-11 15:14:39: «Нет, я потом задал другой вопрос» over the
    /// answer; its words came a second later and the speech never stopped.
    /// The user's own voice, told from the speakers' by the double-talk
    /// detector, stops it at once.
    #[test]
    fn the_users_own_voice_over_the_speech_stops_it_at_once() {
        let (mut t, id, now) = speaking_for(LONG, Duration::from_secs(2));
        assert!(t.heard(&Heard::Voice(true), true, now).is_empty(), "a voice alone may be the speakers'");
        assert_eq!(t.heard(&Heard::Near(true), true, now + Duration::from_millis(150)), [Do::Pause(vec![id])]);
        // The voice detector's end comes before the words: nothing goes on yet.
        assert!(t.heard(&Heard::Voice(false), true, now + Duration::from_millis(700)).is_empty());
        assert!(t.heard(&hearing("", "Нет, я потом"), true, now + Duration::from_millis(1100)).is_empty());
        let asked = "Нет, я потом задал другой вопрос.";
        assert_eq!(voiced(t.heard(&phrase(asked), true, now + Duration::from_millis(3000))), [Do::Hush(vec![id]), Do::Send(asked.into())]);
        assert!(t.heard(&Heard::Near(false), true, now + Duration::from_millis(3200)).is_empty(), "nothing said again");
        assert!(!t.speaking());
    }

    /// The user's voice that said nothing (a cough loud enough, a word the
    /// recogniser did not make out) was a false interruption: once it ends,
    /// with its words' time over, the speech goes on from its clause.
    #[test]
    fn the_users_voice_that_said_nothing_lets_the_speech_go_on() {
        let (mut t, id, now) = speaking_for(ANSWER, Duration::from_secs(6));
        assert_eq!(t.heard(&Heard::Near(true), true, now), [Do::Pause(vec![id])]);
        assert!(t.heard(&Heard::Voice(false), true, now + Duration::from_millis(400)).is_empty(), "its words may still come");
        let out = t.heard(&Heard::Near(false), true, now + Duration::from_millis(1600));
        assert_eq!(out, [Do::Resume(vec![id])], "on where it was, nothing made into sound again");
        // A «угу» long enough to stop it also lets it go on.
        let (mut t, id, now) = speaking_for(ANSWER, Duration::from_secs(6));
        assert_eq!(t.heard(&Heard::Near(true), true, now), [Do::Pause(vec![id])]);
        assert!(t.heard(&hearing("", "угу"), true, now + Duration::from_millis(900)).is_empty());
        assert_eq!(t.heard(&phrase("Угу."), true, now + Duration::from_millis(1500)), [Do::Resume(vec![id])]);
        assert!(t.heard(&Heard::Near(false), true, now + Duration::from_millis(1700)).is_empty(), "on once");
    }

    #[test]
    fn the_users_voice_in_silence_or_on_hold_stops_nothing() {
        let mut t = talking();
        let now = Instant::now();
        assert!(t.heard(&Heard::Near(true), false, now).is_empty());
        let journal = [text(1, "Новость про задачи пришла. ")];
        assert!(t.observe(Some(7), &journal).is_empty(), "the answer waits for the user's phrase");
        assert_eq!(said(&t.heard(&Heard::Near(false), false, now + Duration::from_secs(2))), ["Новость про задачи пришла."]);
        // The microphone paused: nothing it hears stops the «Не слушаю» being said.
        let mut t = talking();
        assert_eq!(tickets(&t.mic_off(now)).len(), 1);
        assert!(t.mic_paused() && t.speaking());
        assert!(t.heard(&Heard::Near(true), false, now).is_empty());
        assert!(t.speaking());
    }

    /// 2026-11-11 15:13:06: the canceller's leftover over a long answer was
    /// heard as a voice with no words, and the phrase that began in its echo
    /// stayed marked; the user's question 40 s later was checked for echo
    /// against all the answers said and dropped.
    #[test]
    fn a_voice_with_no_words_leaves_nothing_for_the_next_phrase() {
        let (mut t, id, now) = speaking_for(LONG, Duration::from_secs(2));
        assert!(t.heard(&Heard::Voice(true), true, now).is_empty());
        assert!(t.heard(&Heard::Voice(false), true, now + Duration::from_millis(400)).is_empty());
        assert!(!t.phrase_in_echo && t.phrase_began.is_none() && t.echo_words == 0, "the voice ended with no words");
        t.spoke(id, &Spoke::Ended(SpeechEnd::Done), now + Duration::from_secs(5));
        let later = now + Duration::from_secs(40);
        assert!(t.heard(&Heard::Voice(true), false, later).is_empty());
        let asked = "Файл пришёл не из репозитория? А откуда другой файл?";
        assert_eq!(voiced(t.heard(&phrase(asked), false, later + Duration::from_secs(4))), [Do::Send(asked.into())]);
    }

    #[test]
    fn a_real_phrase_over_the_speech_drops_what_was_cut_and_goes() {
        let (mut t, id, now) = speaking_for(LONG, Duration::from_secs(1));
        assert!(t.heard(&Heard::Voice(true), true, now).is_empty());
        assert_eq!(t.heard(&hearing("", "а что за файл"), true, now), [Do::Pause(vec![id])]);
        assert_eq!(voiced(t.heard(&phrase("А что за файл?"), true, now)), [Do::Hush(vec![id]), Do::Send("А что за файл?".into())]);
        assert!(t.heard(&Heard::Voice(false), true, now).is_empty(), "nothing said again");
        assert!(!t.speaking());
    }

    #[test]
    fn without_the_canceller_the_voice_over_the_speakers_is_theirs() {
        let mut t = talking();
        let now = Instant::now();
        t.heard(&Heard::Listening { state: ListenState::On, echo: Some(EchoStatus::TextOnly), reason: None }, false, now);
        let ids = tickets(&t.observe(Some(7), &[text(1, "Я установил Docker и проверил его работу. ")]));
        t.spoke(ids[0], &Spoke::Started, now);
        assert!(t.heard(&Heard::Voice(true), true, now).is_empty(), "the microphone hears the speakers");
        assert!(t.speaking());
        // In silence the voice holds the next answer back, and gives it up once it said nothing.
        t.spoke(ids[0], &Spoke::Ended(SpeechEnd::Done), now);
        let later = now + ECHO_TAIL * 2;
        assert!(t.heard(&Heard::Voice(true), false, later).is_empty());
        let journal = [text(1, "Я установил Docker и проверил его работу. "), finished(2), text(3, "Ещё одна новость про задачи. ")];
        assert!(t.observe(Some(7), &journal).is_empty(), "withheld");
        assert_eq!(said(&t.heard(&Heard::Voice(false), false, later)), ["Ещё одна новость про задачи."]);
    }

    #[test]
    fn an_answer_waits_while_the_user_talks() {
        let mut t = talking();
        let now = Instant::now();
        // The user talks; the dispatcher tells a task's news meanwhile.
        assert!(t.heard(&hearing("а ещё запусти", " сборку"), false, now).is_empty());
        let mut journal = vec![text(1, "Задача три закончила, всё собрано. Ещё")];
        assert!(t.observe(Some(7), &journal).is_empty(), "not spoken over the user");
        assert!(!t.speaking());
        journal[0] = text(1, "Задача три закончила, всё собрано. Ещё она прогнала тесты.");
        journal.push(finished(2));
        assert!(t.observe(Some(7), &journal).is_empty());
        // Their phrase was a request: the news stays in the chat.
        assert_eq!(voiced(t.heard(&phrase("А ещё запусти сборку"), false, now)), [Do::Send("А ещё запусти сборку".into())]);
        assert!(!t.speaking());
        // Next time the phrase is the speakers' echo: the news is spoken whole once it ends.
        let mut t = talking();
        let ids = tickets(&t.observe(Some(7), &[text(1, "Сейчас проверю место на диске. ")]));
        t.spoke(ids[0], &Spoke::Ended(SpeechEnd::Done), now);
        assert!(t.heard(&hearing("проверю место", ""), false, now).is_empty(), "echo: nobody talks");
        t.heard(&hearing("проверю место", " эй послушай меня"), false, now);
        let journal = [text(1, "Сейчас проверю место на диске. "), entry(2, Item::Agent { event: Event::ToolStarted { id: "c".into(), tool: Tool::Command { command: "df".into(), cwd: None } } }), text(3, "Свободно сорок гигабайт. ")];
        assert!(said(&t.observe(Some(7), &journal)).is_empty(), "«эй, послушай меня» is the user's: withheld");
        assert_eq!(said(&t.heard(&phrase("проверю место"), false, now)), ["Свободно сорок гигабайт."]);
    }

    #[test]
    fn a_failing_voice_says_why_once_and_the_answer_stays_in_the_chat() {
        let mut t = talking();
        let now = Instant::now();
        let first = text(1, "Первое предложение ответа здесь. ");
        let ids = tickets(&t.observe(Some(7), std::slice::from_ref(&first)));
        let approval = entry(2, Item::Agent { event: Event::Approval(Approval { id: "a".into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None }) });
        let more = t.observe(Some(7), &[first.clone(), approval.clone()]);
        assert_eq!(said(&more), ["+|", super::approval()]);
        let out = t.spoke(ids[0], &Spoke::Failed("Нет ключа Soniox: добавьте его в «Голосовой ввод»".into()), now);
        assert_eq!(out, [Do::Hush(vec![2])]);
        assert!(t.status.as_deref().unwrap().starts_with("Голос: Нет ключа"));
        assert!(t.observe(Some(7), &[first, approval, text(3, "Ещё одно предложение потом. ")]).is_empty());
    }

    #[test]
    fn approvals_are_announced_once_and_off_is_silent() {
        let mut t = talking();
        let approval = entry(1, Item::Agent { event: Event::Approval(Approval { id: "a1".into(), tool: Tool::Command { command: "sudo apt install x".into(), cwd: None }, reason: None }) });
        assert_eq!(said(&t.observe(Some(7), std::slice::from_ref(&approval))), [super::approval()]);
        assert!(said(&t.observe(Some(7), &[approval])).is_empty());
        // The turn's rest is marked unheard (nothing of an answer was under way), the phrase silenced.
        assert_eq!(t.toggle(5_000), [Do::Unheard { text: String::new(), cut: false, rest: true }, Do::Hush(vec![1]), Do::Unlisten]);
        assert!(t.observe(Some(7), &[text(5, "Ответ после выключения разговора.\n")]).is_empty());
        assert!(t.heard(&phrase("привет"), false, Instant::now()).is_empty());
    }
}

