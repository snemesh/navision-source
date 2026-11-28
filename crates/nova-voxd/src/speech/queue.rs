// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The speech queue: pieces are read aloud one at a time, the more urgent
//! first ([`Priority`]) and in the order they were given within one
//! priority. The next piece is already being made while the current one
//! plays, so sentences follow each other without a wait for the server. A
//! hushed piece stops at once (its player and its maker are killed) or
//! leaves the queue before it starts, and says only how many characters of
//! its speech were heard ([`Event::Heard`], [`super::heard`]); a
//! conversation's piece cuts off a notification being read (`cut`). A
//! paused piece is silent and keeps its sound until it goes on from where
//! it was heard ([`super::playing`]) or is hushed; nothing after it starts
//! meanwhile.
//!
//! A piece may be open: its text comes in pieces ([`Queue::append`]) until
//! the last one. A provider that streams ([`super::Speaker::stream`]) reads
//! the first words while the rest is still being written; one that needs
//! the whole text waits for it. An open piece that hears nothing for
//! [`OPEN_WAIT`] is closed as it is. Text its writer sends after that —
//! sent before the writer could know — is not lost (#1389): while the piece
//! is still here it goes on in a piece of its own right after it, under the
//! same id, as one speech (one `speaking`, one `spoken`); once it is over,
//! the last few such ids are kept ([`ENDED_KEPT`]) and the text is read as
//! a speech of its own.
//!
//! Each piece played is followed for the conversation's recognizer while
//! one listens ([`crate::said`]): its text goes there in step with its sound.
//!
//! The queue is a task on the service's runtime ([`crate::rt`], shared by
//! all voice work); it ends when the [`Queue`] is dropped.

use super::{
    heard::Place,
    play::Player,
    playing::{play, Air},
    trace::Timing,
    Audio, Feed, Providers,
};
use crate::duck::OnAir;
use crate::said::{Said, Script};
use nova_voice::{Event, Priority, Sink, Voice};
use std::sync::Arc;
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::Instant,
};

/// How many pieces are being made at once: the one playing and the next.
const AHEAD: usize = 2;
/// How long the next piece waits after one was silenced.
const HUSH_HOLD: std::time::Duration = std::time::Duration::from_millis(60);
/// How long an open piece waits for more text before it is closed as it is:
/// silence since the last text, not the length of the speech. An open piece
/// holds the speaker, so one whose writer went quiet (an agent busy with a
/// long tool) must not keep every other speech waiting; text after that is
/// dropped with a warning.
pub const OPEN_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
/// The most text an open piece takes in all, what a provider reads at
/// most; the rest is dropped with a warning.
const MAX_OPEN: usize = super::MAX_TEXT;
/// Pieces closed for [`OPEN_WAIT`] and over, kept so that text already on
/// its way to them is read, not dropped: the last this many. Text comes
/// within moments of their end (it was sent before the writer heard of
/// it), so a few are plenty; a count, not a clock.
const ENDED_KEPT: usize = 8;

/// A piece to read: what a `speak` asks for.
pub struct Ask {
    pub id: u64,
    pub text: String,
    pub voice: Voice,
    pub priority: Priority,
    /// More text follows ([`Queue::append`]).
    pub more: bool,
    /// Played here, or made for the client ([`super::route`] sends it).
    pub sink: Sink,
    /// With [`Sink::Client`]: samples given at most beyond what the client
    /// took ([`super::client`]); the speakers' queue plays at its own pace.
    pub ahead: Option<u64>,
    pub events: std::sync::mpsc::Sender<Event>,
}

enum Order {
    Speak(Ask),
    Append { id: u64, text: String, more: bool },
    Hush(u64),
    /// Pause piece `id` (`true`) or let it go on.
    Hold(u64, bool),
}

/// The client's handle.
pub struct Queue {
    orders: mpsc::UnboundedSender<Order>,
}

impl Queue {
    pub fn start(speakers: Providers, player: Arc<dyn Player>, on_air: Arc<dyn OnAir>, said: Said) -> Self {
        let (orders, inbox) = mpsc::unbounded_channel();
        // Without a runtime the task and its inbox are gone: `ask` then says
        // each speech failed (`spawn` logged why).
        let _ = crate::rt::spawn(run(inbox, speakers, player, on_air, said));
        Self { orders }
    }

    /// A whole piece of normal priority.
    #[cfg(test)]
    pub fn speak(&self, id: u64, text: String, voice: Voice, events: std::sync::mpsc::Sender<Event>) {
        self.ask(Ask { id, text, voice, priority: Priority::Normal, more: false, sink: Sink::Speakers, ahead: None, events });
    }

    pub fn ask(&self, ask: Ask) {
        if let Err(mpsc::error::SendError(Order::Speak(ask))) = self.orders.send(Order::Speak(ask)) {
            let _ = ask.events.send(Event::Failed("Очередь речи остановилась".into()));
        }
    }

    /// More text of open piece `id`; `more: false` closes it.
    pub fn append(&self, id: u64, text: String, more: bool) {
        let _ = self.orders.send(Order::Append { id, text, more });
    }

    pub fn hush(&self, id: u64) {
        let _ = self.orders.send(Order::Hush(id));
    }

    /// Pauses piece `id` (`paused`) or lets it go on from where it was heard.
    pub fn hold(&self, id: u64, paused: bool) {
        let _ = self.orders.send(Order::Hold(id, paused));
    }
}

impl super::Aloud for Queue {
    fn ask(&mut self, ask: Ask) {
        Queue::ask(self, ask);
    }
    fn append(&mut self, id: u64, text: String, more: bool) {
        Queue::append(self, id, text, more);
    }
    fn hush(&mut self, id: u64) {
        Queue::hush(self, id);
    }
    fn hold(&mut self, id: u64, paused: bool) {
        Queue::hold(self, id, paused);
    }
}

/// A piece waiting its turn or being played; its audio is made ahead.
struct Piece {
    id: u64,
    voice: Voice,
    priority: Priority,
    events: std::sync::mpsc::Sender<Event>,
    /// The text not yet handed to the engine: all of it for one that needs
    /// it whole, what came before the stream opened for one that streams.
    text: String,
    /// Bytes taken in all, against [`MAX_OPEN`].
    taken: usize,
    /// More text may come, until this moment.
    open: Option<Instant>,
    /// Where more text goes, once a streaming engine reads it.
    feed: Option<Feed>,
    /// The engine needs the whole text: nothing is made while it is open.
    whole: bool,
    audio: Option<Audio>,
    /// All its text given so far, for the recognizer ([`crate::said`]).
    script: Script,
    /// Paused while it says `true`; its player hears it.
    hold: watch::Sender<bool>,
    /// When it was asked for, and its voice began making its sound: for the journal.
    asked: Instant,
    making: Option<Instant>,
    /// Closed for [`OPEN_WAIT`], not by its writer: text that still comes goes on after it.
    expired: bool,
    /// It goes on after a piece of the same id closed for the wait: one
    /// speech with it, which said `speaking` already and says `spoken` after this.
    continues: bool,
    /// How far it has been heard, as its player moves ([`super::playing`]).
    place: Place,
    /// Characters of its speech said by the pieces before it.
    before: usize,
}

impl Piece {
    fn new(ask: Ask) -> Self {
        let taken = ask.text.len();
        let open = ask.more.then(|| Instant::now() + OPEN_WAIT);
        let script = Script::new(&ask.text);
        let (id, voice, priority, events) = (ask.id, ask.voice, ask.priority, ask.events);
        let hold = watch::Sender::new(false);
        let asked = Instant::now();
        // Counts, never the words: the client's own journal has them.
        tracing::info!(id, provider = ?voice.provider, ?priority, chars = ask.text.chars().count(), more = ask.more, "speech: asked");
        Self {
            id,
            voice,
            priority,
            events,
            text: ask.text,
            taken,
            open,
            feed: None,
            whole: false,
            audio: None,
            script,
            hold,
            asked,
            making: None,
            expired: false,
            continues: false,
            place: Place::default(),
            before: 0,
        }
    }

    /// Starts making the audio when it can be made.
    fn make(&mut self, speakers: &Providers) {
        if self.audio.is_some() || (self.open.is_some() && self.whole) {
            return;
        }
        if self.open.is_none() {
            self.audio = Some(speakers.open(&std::mem::take(&mut self.text), &self.voice));
            self.making = Some(Instant::now());
            return;
        }
        match speakers.stream(&self.voice) {
            Some((feed, audio)) => {
                let text = std::mem::take(&mut self.text);
                if !text.is_empty() {
                    let _ = feed.send(text);
                }
                self.feed = Some(feed);
                self.audio = Some(audio);
                self.making = Some(Instant::now());
            }
            None => self.whole = true,
        }
    }

    fn append(&mut self, mut text: String, more: bool) {
        if self.open.is_none() {
            // Text only: its length, never its words.
            tracing::warn!(id = self.id, bytes = text.len(), wait_s = OPEN_WAIT.as_secs(), "speech: text for a piece already closed (nothing came for the wait), dropped");
            return;
        }
        let room = MAX_OPEN.saturating_sub(self.taken);
        if text.len() > room {
            tracing::warn!(id = self.id, bytes = text.len(), room, max = MAX_OPEN, "speech: an open piece is full, the rest of its text is dropped");
            let mut end = room;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        self.taken += text.len();
        self.script.push(&text);
        match &self.feed {
            Some(feed) if !text.is_empty() => drop(feed.send(text)),
            Some(_) => {}
            None => self.text.push_str(&text),
        }
        if more {
            self.open = Some(Instant::now() + OPEN_WAIT);
        } else {
            self.close();
        }
    }

    /// Text after it was closed for the wait: a piece of the same id that
    /// goes on after it.
    fn continuation(&self, text: String, more: bool) -> Piece {
        let (voice, events) = (self.voice.clone(), self.events.clone());
        let ask = Ask { id: self.id, text, voice, priority: self.priority, more, sink: Sink::Speakers, ahead: None, events };
        Piece { continues: true, before: self.said_with_it(), ..Piece::new(ask) }
    }

    /// Characters of its speech said once it is heard to its end.
    fn said_with_it(&self) -> usize {
        self.before + self.script.text().chars().count()
    }

    /// No more text: the stream hears its end, a whole engine may start.
    fn close(&mut self) {
        self.open = None;
        self.feed = None;
    }
}

/// The piece being played and its playback.
struct Playing {
    piece: Piece,
    task: JoinHandle<Result<(), String>>,
}

#[derive(Default)]
struct Lineup {
    /// By priority, then in order given.
    waiting: Vec<Piece>,
    playing: Option<Playing>,
    /// After a hush the next piece waits a moment: the hushes of the pieces
    /// after it are usually on their way (a client silences all it queued).
    held: Option<Instant>,
    /// Pieces closed for the wait and over, the latest last ([`ENDED_KEPT`]).
    ended: std::collections::VecDeque<Ended>,
    /// The voice's pace: how far a piece without marks was heard.
    said: Said,
}

/// A piece closed for the wait and over: what text still on its way needs
/// to be read as a speech of its own.
struct Ended {
    id: u64,
    voice: Voice,
    priority: Priority,
    events: std::sync::mpsc::Sender<Event>,
    /// Characters of the speech it said, with the pieces before it.
    said: usize,
}

impl Lineup {
    /// Takes one order in.
    fn take(&mut self, order: Order) {
        match order {
            Order::Speak(ask) => {
                let piece = Piece::new(ask);
                if piece.priority == Priority::Conversation && self.playing.as_ref().is_some_and(|p| p.piece.priority == Priority::Notification) {
                    if let Some(cut) = self.playing.take() {
                        tracing::info!(id = cut.piece.id, by = piece.id, "speech: a notification cut off by the conversation");
                        self.waiting.retain(|p| p.id != cut.piece.id);
                        cut.task.abort();
                        let _ = cut.piece.events.send(Event::Cut);
                    }
                }
                let at = self.waiting.iter().position(|w| w.priority < piece.priority).unwrap_or(self.waiting.len());
                self.waiting.insert(at, piece);
            }
            Order::Append { id, text, more } => self.append(id, text, more),
            Order::Hush(id) => {
                // Of what waits, the first: its speech was heard as far as the pieces before it.
                let waited = self.waiting.iter().find(|p| p.id == id).map(|p| (p.events.clone(), p.before, true));
                self.waiting.retain(|p| p.id != id);
                let played = self.playing.take_if(|p| p.piece.id == id).map(|p| {
                    // Aborting drops the player and the maker: both are killed.
                    p.task.abort();
                    let (chars, exact) = p.piece.place.chars(&p.piece.script.text(), Instant::now(), self.said.rate());
                    (p.piece.events.clone(), p.piece.before + chars, exact)
                });
                if played.is_some() {
                    self.held = Some(Instant::now() + HUSH_HOLD);
                }
                let (playing, waiting) = (played.is_some(), waited.is_some());
                // How much of it was heard: what its client tells whoever wrote the text.
                let heard = played.or(waited);
                let (chars, exact) = (heard.as_ref().map(|h| h.1), heard.as_ref().map(|h| h.2));
                tracing::info!(id, playing, waiting, ?chars, ?exact, "speech: hushed");
                if let Some((events, chars, exact)) = heard {
                    let _ = events.send(Event::Heard { chars: chars as u32, exact });
                }
            }
            Order::Hold(id, paused) => {
                // The piece and what goes on after it: one speech.
                let playing = self.playing.as_ref().map(|p| &p.piece).filter(|p| p.id == id);
                let pieces: Vec<&Piece> = playing.into_iter().chain(self.waiting.iter().filter(|p| p.id == id)).collect();
                if pieces.is_empty() {
                    tracing::info!(id, paused, "speech: a pause for a piece that is over, nothing to do");
                }
                for piece in pieces {
                    piece.hold.send_replace(paused);
                }
            }
        }
    }

    /// More text of piece `id`: to its last piece (the one going on after
    /// it, if any) while that is open; after the wait closed it, to a piece
    /// that goes on after it; after it is over, to a speech of its own.
    fn append(&mut self, id: u64, text: String, more: bool) {
        let at = self.waiting.iter().rposition(|p| p.id == id);
        let last = match at {
            Some(i) => Some(&mut self.waiting[i]),
            None => self.playing.as_mut().map(|p| &mut p.piece).filter(|p| p.id == id),
        };
        let Some(last) = last else {
            // The latest of that id: a speech of its own that ended too counts on from all before it.
            if let Some(e) = self.ended.iter().rev().find(|e| e.id == id).filter(|_| !text.trim().is_empty()) {
                tracing::info!(id, chars = text.chars().count(), "speech: text for a piece over after the wait: read as a speech of its own");
                let ask = Ask { id, text, voice: e.voice.clone(), priority: e.priority, more, sink: Sink::Speakers, ahead: None, events: e.events.clone() };
                let before = e.said;
                self.take(Order::Speak(ask));
                // One speech with what was said: its characters count on from there.
                if let Some(piece) = self.waiting.iter_mut().rev().find(|p| p.id == id) {
                    piece.before = before;
                }
            }
            return;
        };
        if !last.expired {
            return last.append(text, more);
        }
        if text.trim().is_empty() {
            // Its writer closing it: closed already.
            return;
        }
        tracing::info!(id, chars = text.chars().count(), more, "speech: text after the wait closed a piece goes on after it");
        let next = last.continuation(text, more);
        self.waiting.insert(at.map_or(0, |i| i + 1), next);
    }

    /// Piece `piece` has ended (`result`): what its client is told, if
    /// anything — a piece that goes on after it says `spoken` for both.
    fn ended(&mut self, piece: Piece, result: Result<(), String>) -> Option<Event> {
        let goes_on = self.waiting.iter().any(|p| p.id == piece.id && p.continues);
        match result {
            Ok(()) if goes_on => None,
            Ok(()) => {
                if piece.expired || piece.continues {
                    if self.ended.len() == ENDED_KEPT {
                        self.ended.pop_front();
                    }
                    let said = piece.said_with_it();
                    self.ended.push_back(Ended { id: piece.id, voice: piece.voice.clone(), priority: piece.priority, events: piece.events.clone(), said });
                }
                Some(Event::Spoken)
            }
            Err(reason) => {
                self.waiting.retain(|p| p.id != piece.id);
                Some(Event::Failed(reason))
            }
        }
    }

    /// Open pieces that waited too long are closed as they are.
    fn expire(&mut self, now: Instant) {
        let pieces = self.waiting.iter_mut().chain(self.playing.as_mut().map(|p| &mut p.piece));
        for piece in pieces.filter(|p| p.open.is_some_and(|until| until <= now)) {
            tracing::info!(id = piece.id, wait_s = OPEN_WAIT.as_secs(), "speech: an open piece heard nothing more for the wait, closing it");
            piece.close();
            piece.expired = true;
        }
    }

    /// The earliest moment an open piece is given up.
    fn next_expiry(&self) -> Option<Instant> {
        self.waiting.iter().chain(self.playing.as_ref().map(|p| &p.piece)).filter_map(|p| p.open).min()
    }
}

async fn run(mut inbox: mpsc::UnboundedReceiver<Order>, speakers: Providers, player: Arc<dyn Player>, on_air: Arc<dyn OnAir>, said: Said) {
    let mut line = Lineup { said: said.clone(), ..Lineup::default() };
    loop {
        // Orders already here go first: a hush must not let the next piece start.
        loop {
            match inbox.try_recv() {
                Ok(order) => line.take(order),
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => return finish(line.playing),
            }
        }
        line.expire(Instant::now());
        // Make the next pieces ahead.
        let busy = usize::from(line.playing.is_some());
        for piece in line.waiting.iter_mut().take(AHEAD.saturating_sub(busy)) {
            piece.make(&speakers);
        }
        let free = line.held.is_none_or(|until| Instant::now() >= until);
        if line.playing.is_none() && free {
            line.held = None;
            // A paused piece keeps its place: what follows it waits too.
            if line.waiting.first().is_some_and(|p| p.audio.is_some() && !*p.hold.borrow()) {
                let mut piece = line.waiting.remove(0);
                let audio = piece.audio.take().expect("checked");
                let follow = said.follow(piece.script.clone());
                let script = piece.script.clone();
                let (announce, place, before) = (!piece.continues, piece.place.clone(), piece.before);
                let air = Air { on_air: on_air.clone(), duck: piece.voice.duck, guard: None, follow, script, said: said.clone(), announce, place, before };
                let timing = Timing { provider: piece.voice.provider, asked: piece.asked, making: piece.making };
                let task = tokio::spawn(play(piece.id, audio, player.clone(), air, piece.events.clone(), piece.hold.subscribe(), timing));
                line.playing = Some(Playing { piece, task });
                continue;
            }
        }
        let hold = line.held.filter(|_| !line.waiting.is_empty());
        let expiry = line.next_expiry();
        tokio::select! {
            order = inbox.recv() => match order {
                None => break,
                Some(order) => line.take(order),
            },
            _ = tokio::time::sleep_until(hold.unwrap_or_else(Instant::now)), if hold.is_some() => line.held = None,
            _ = tokio::time::sleep_until(expiry.unwrap_or_else(Instant::now)), if expiry.is_some() => {}
            ended = async { (&mut line.playing.as_mut().expect("guarded").task).await }, if line.playing.is_some() => {
                if let Some(Playing { piece, .. }) = line.playing.take() {
                    let events = piece.events.clone();
                    let result = ended.unwrap_or_else(|_| Err("Чтение вслух оборвалось".into()));
                    if let Some(event) = line.ended(piece, result) {
                        let _ = events.send(event);
                    }
                }
            }
        }
    }
    finish(line.playing);
}

/// The client is gone: whatever plays stops.
fn finish(playing: Option<Playing>) {
    if let Some(p) = playing {
        p.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::{play, provider::{Pending, VoiceProvider}, Pcm, Speaker, OPENAI_PCM};
    use nova_voice::{Caps, Provider, VoiceInfo};
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };

    /// Makes "audio" of the text itself (raw), slowly when the text says so.
    struct Echo {
        opened: Arc<Mutex<Vec<String>>>,
        /// Streams like Soniox: the text comes through a feed.
        streams: bool,
    }

    fn sound(text: String) -> Vec<u8> {
        let mut bytes = text.into_bytes();
        if bytes.len() % 2 == 1 {
            bytes.push(b' ');
        }
        bytes
    }

    impl Speaker for Echo {
        fn open(&self, text: &str, _: &Voice) -> Audio {
            self.opened.lock().unwrap().push(text.to_string());
            let text = text.to_string();
            Audio::spawn(OPENAI_PCM, move |tx| async move {
                if text.contains("сбой") {
                    let _ = tx.send(Err("Сервер голоса ответил HTTP 500".into())).await;
                    return;
                }
                if text.contains("долго") {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                let _ = tx.send(Ok(sound(text))).await;
            })
        }

        fn stream(&self, _: &Voice) -> Option<(Feed, Audio)> {
            if !self.streams {
                return None;
            }
            let opened = self.opened.clone();
            opened.lock().unwrap().push("<stream>".into());
            let (feed, mut text) = mpsc::unbounded_channel::<String>();
            let audio = Audio::spawn(OPENAI_PCM, move |tx| async move {
                // Each piece is "heard" as it comes; the feed's end ends the audio.
                while let Some(piece) = text.recv().await {
                    opened.lock().unwrap().push(format!("+{piece}"));
                    if piece.contains("долго") {
                        tokio::time::sleep(Duration::from_secs(30)).await;
                    }
                    if tx.send(Ok(sound(piece))).await.is_err() {
                        return;
                    }
                }
            });
            Some((feed, audio))
        }
    }

    impl VoiceProvider for Echo {
        fn caps(&self) -> &'static Caps {
            Provider::Soniox.caps()
        }
        fn voices<'a>(&'a self, _: &'a Voice) -> Pending<'a, Vec<VoiceInfo>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    /// Plays into memory: what each piece wrote, in order.
    struct Tape(Arc<Mutex<Vec<String>>>);
    impl play::Player for Tape {
        fn open(&self, _: Pcm) -> Result<play::Playback, String> {
            let (input, mut output) = tokio::io::duplex(1 << 16);
            let tape = self.0.clone();
            let done = Box::pin(async move {
                use tokio::io::AsyncReadExt;
                let mut heard = Vec::new();
                output.read_to_end(&mut heard).await.map_err(|e| e.to_string())?;
                tape.lock().unwrap().push(String::from_utf8_lossy(&heard).trim_end().to_string());
                Ok(())
            });
            Ok(play::Playback { input: Box::new(input), done })
        }
    }

    type Log = Arc<Mutex<Vec<String>>>;

    fn speakers(opened: &Log, streams: bool) -> Providers {
        Providers::all(Arc::new(Echo { opened: opened.clone(), streams }))
    }

    fn rig_with(streams: bool) -> (Queue, Log, Log) {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let tape = Arc::new(Mutex::new(Vec::new()));
        (Queue::start(speakers(&opened, streams), Arc::new(Tape(tape.clone())), Arc::new(crate::duck::Nothing), Said::default()), opened, tape)
    }

    fn rig() -> (Queue, Log, Log) {
        rig_with(false)
    }

    #[test]
    fn what_plays_is_told_to_a_listening_recognizer_and_its_segment_ends() {
        let said = Said::default();
        let (_listening, mut agent) = said.listen();
        let opened = Arc::new(Mutex::new(Vec::new()));
        let queue = Queue::start(speakers(&opened, true), Arc::new(Tape(Arc::default())), Arc::new(crate::duck::Nothing), said);
        let (piece, rx) = ask(1, "Сейчас ", Priority::Conversation, true);
        queue.ask(piece);
        queue.append(1, "посмотрю.".into(), false);
        until(&rx, |e| *e == Event::Spoken);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut told = Vec::new();
        while !told.last().is_some_and(|t: &crate::said::AgentText| t.end) {
            assert!(Instant::now() < deadline, "timed out with {told:?}");
            told.extend(std::iter::from_fn(|| agent.try_recv().ok()));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(told.iter().map(|t| t.text.as_str()).collect::<String>(), "Сейчас посмотрю.", "all of it, once, in order");
    }

    fn voice() -> Voice {
        Voice { provider: Provider::OpenAi, ..Default::default() }
    }

    fn until(events: &std::sync::mpsc::Receiver<Event>, last: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut got = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = events.recv_timeout(left).unwrap_or_else(|_| panic!("timed out with {got:?}"));
            let end = last(&event);
            got.push(event);
            if end {
                return got;
            }
        }
    }

    fn ask(id: u64, text: &str, priority: Priority, more: bool) -> (Ask, std::sync::mpsc::Receiver<Event>) {
        let (events, rx) = std::sync::mpsc::channel();
        (Ask { id, text: text.into(), voice: voice(), priority, more, sink: Sink::Speakers, ahead: None, events }, rx)
    }

    fn wait_for(log: &Log, what: impl Fn(&[String]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !what(&log.lock().unwrap()) {
            assert!(Instant::now() < deadline, "timed out with {:?}", log.lock().unwrap());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn pieces_are_read_in_order_and_each_reports() {
        let (queue, _, tape) = rig();
        let (tx1, rx1) = std::sync::mpsc::channel();
        let (tx2, rx2) = std::sync::mpsc::channel();
        queue.speak(1, "Раз.".into(), voice(), tx1);
        queue.speak(2, "Два.".into(), voice(), tx2);
        assert_eq!(until(&rx1, |e| *e == Event::Spoken), [Event::Speaking, Event::Spoken]);
        assert_eq!(until(&rx2, |e| *e == Event::Spoken), [Event::Speaking, Event::Spoken]);
        assert_eq!(*tape.lock().unwrap(), ["Раз.", "Два."]);
    }

    #[test]
    fn a_failure_is_reported_and_the_queue_goes_on() {
        let (queue, _, tape) = rig();
        let (tx1, rx1) = std::sync::mpsc::channel();
        let (tx2, rx2) = std::sync::mpsc::channel();
        queue.speak(1, "сбой".into(), voice(), tx1);
        queue.speak(2, "Дальше.".into(), voice(), tx2);
        assert_eq!(until(&rx1, |e| matches!(e, Event::Failed(_))), [Event::Failed("Сервер голоса ответил HTTP 500".into())]);
        assert_eq!(until(&rx2, |e| *e == Event::Spoken).last(), Some(&Event::Spoken));
        assert_eq!(*tape.lock().unwrap(), ["Дальше."]);
        // A provider this build has no adapter for: the voice says so.
        let (tx3, rx3) = std::sync::mpsc::channel();
        let lone = Queue::start(Providers::of(Vec::new()), Arc::new(Tape(Arc::default())), Arc::new(crate::duck::Nothing), Said::default());
        lone.speak(3, "Привет.".into(), Voice::default(), tx3);
        assert!(matches!(until(&rx3, |e| matches!(e, Event::Failed(_))).as_slice(), [Event::Failed(why)] if why.contains("Soniox")));
    }

    #[test]
    fn a_hushed_piece_stops_or_never_starts_and_says_only_what_was_heard() {
        let (queue, opened, tape) = rig();
        let (tx1, rx1) = std::sync::mpsc::channel();
        let (tx2, rx2) = std::sync::mpsc::channel();
        let (tx3, rx3) = std::sync::mpsc::channel();
        // The first takes long to make; the second is made ahead meanwhile.
        queue.speak(1, "долго".into(), voice(), tx1);
        queue.speak(2, "Второй.".into(), voice(), tx2);
        queue.speak(3, "Третий.".into(), voice(), tx3);
        wait_for(&opened, |o| o.len() >= 2);
        assert_eq!(*opened.lock().unwrap(), ["долго", "Второй."], "two at once, no more");
        queue.hush(1);
        queue.hush(2);
        assert_eq!(until(&rx3, |e| *e == Event::Spoken), [Event::Speaking, Event::Spoken]);
        // Neither sounded: nothing of them was heard, and nothing else is said.
        let nothing = [Event::Heard { chars: 0, exact: true }];
        assert_eq!((rx1.try_iter().collect::<Vec<_>>(), rx2.try_iter().collect::<Vec<_>>()), (nothing.to_vec(), nothing.to_vec()));
        assert_eq!(*tape.lock().unwrap(), ["Третий."]);
    }

    #[test]
    fn a_paused_piece_holds_its_place_until_it_goes_on_or_is_hushed() {
        let (queue, _, tape) = rig();
        // An open piece first holds the line (its engine needs the whole text):
        // the pause is taken before the piece can start, whenever the queue's
        // task wakes between the orders (#1560, #1563, #1569).
        let (block, rx0) = ask(9, "Ждём", Priority::Conversation, true);
        let (one, rx1) = ask(1, "Раз.", Priority::Conversation, false);
        let (two, rx2) = ask(2, "Два.", Priority::Conversation, false);
        queue.ask(block);
        queue.ask(one);
        queue.hold(1, true);
        queue.ask(two);
        queue.hush(9);
        assert_eq!(until(&rx0, |e| matches!(e, Event::Heard { .. })), [Event::Heard { chars: 0, exact: true }]);
        std::thread::sleep(Duration::from_millis(200)); // not a wait: time for a piece that must not start
        assert!(tape.lock().unwrap().is_empty() && rx1.try_recv().is_err() && rx2.try_recv().is_err(), "nothing while the first is paused");
        queue.hold(1, false);
        assert_eq!(until(&rx1, |e| *e == Event::Spoken), [Event::Speaking, Event::Spoken]);
        assert_eq!(until(&rx2, |e| *e == Event::Spoken), [Event::Speaking, Event::Spoken]);
        assert_eq!(*tape.lock().unwrap(), ["Раз.", "Два."]);
        // Paused and then hushed: it says nothing, and the next one goes.
        let (block, rx0) = ask(9, "Ждём", Priority::Conversation, true);
        let (three, rx3) = ask(3, "Три.", Priority::Conversation, false);
        let (four, rx4) = ask(4, "Четыре.", Priority::Conversation, false);
        queue.ask(block);
        queue.ask(three);
        queue.hold(3, true);
        queue.ask(four);
        queue.hush(9);
        until(&rx0, |e| matches!(e, Event::Heard { .. }));
        queue.hush(3);
        assert_eq!(until(&rx4, |e| *e == Event::Spoken), [Event::Speaking, Event::Spoken]);
        assert_eq!(rx3.try_iter().collect::<Vec<_>>(), [Event::Heard { chars: 0, exact: true }], "only that nothing of it was heard");
        assert_eq!(*tape.lock().unwrap(), ["Раз.", "Два.", "Четыре."]);
        // A pause for a piece that is over changes nothing.
        queue.hold(1, true);
    }

    /// The pieces of one speech count its characters on from each other
    /// through the queue itself: closed for the wait, text still on its way
    /// goes on after it; over, as a speech of its own — and a hush says how
    /// much of the whole speech was heard.
    #[test]
    fn what_was_heard_counts_on_through_the_pieces_of_a_speech() {
        let first = "Запускаю сборку.";
        let mut line = Lineup::default();
        let (open, rx) = ask(1, first, Priority::Conversation, true);
        line.take(Order::Speak(open));
        line.expire(line.next_expiry().expect("open"));
        line.take(Order::Append { id: 1, text: " Готово.".into(), more: false });
        assert_eq!(line.waiting[1].before, first.chars().count(), "it goes on after the first");
        // The first heard to its end; the one that goes on is hushed before its sound.
        let piece = line.waiting.remove(0);
        assert_eq!(line.ended(piece, Ok(())), None);
        line.take(Order::Hush(1));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Event::Heard { chars: 16, exact: true }], "all of the first, none of the second");

        // Both heard to their end, then text still on its way: a speech of its own, counted on from both.
        let mut line = Lineup::default();
        let (open, rx) = ask(2, first, Priority::Conversation, true);
        line.take(Order::Speak(open));
        line.expire(line.next_expiry().expect("open"));
        line.take(Order::Append { id: 2, text: " Готово.".into(), more: false });
        for _ in 0..2 {
            let piece = line.waiting.remove(0);
            line.ended(piece, Ok(()));
        }
        line.take(Order::Append { id: 2, text: " И ещё.".into(), more: false });
        assert_eq!(line.waiting[0].before, "Запускаю сборку. Готово.".chars().count());
        // That one over too, and more text: on from the latest record of the id, not the first.
        let mut piece = line.waiting.remove(0);
        piece.expired = true;
        line.ended(piece, Ok(()));
        line.take(Order::Append { id: 2, text: " Всё.".into(), more: false });
        assert_eq!(line.waiting[0].before, "Запускаю сборку. Готово. И ещё.".chars().count());
        line.take(Order::Hush(2));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Event::Heard { chars: 31, exact: true }]);
    }

    /// A piece hushed while it plays is killed at once, and its client still
    /// hears how many characters of the speech were heard: by the voice's
    /// marks, counted on from the pieces of the speech before it.
    #[tokio::test]
    async fn a_piece_hushed_while_it_plays_says_how_much_of_its_speech_was_heard() {
        use crate::speech::heard::Mark;
        let mut line = Lineup::default();
        let (first, rx) = ask(7, "Раз два три.", Priority::Conversation, false);
        let mut piece = Piece::new(first);
        // It goes on after a piece of the same speech that said twenty characters.
        piece.before = 20;
        let again = piece.continuation("Четыре.".into(), false);
        assert_eq!(again.before, 20 + "Раз два три.".chars().count(), "the next one counts on from both");
        // «Раз два» sounded in the first 700 ms; the player was stopped 750 ms into the sound.
        piece.place.marks("Раз два три.".chars().enumerate().map(|(i, ch)| Mark { ch, start: 0.1 * i as f32, end: 0.1 * (i + 1) as f32 }));
        piece.place.stopped(Duration::from_millis(750));
        let task = tokio::spawn(std::future::pending::<Result<(), String>>());
        line.playing = Some(Playing { piece, task });
        line.waiting.push(again);
        line.take(Order::Hush(7));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Event::Heard { chars: 20 + 7, exact: true }], "once, for the speech");
        assert!(line.playing.is_none() && line.waiting.is_empty() && line.held.is_some());
        // Hushed again, or a piece that is over: nothing to say.
        line.take(Order::Hush(7));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn the_more_urgent_go_first_and_a_conversation_cuts_a_notification() {
        let (queue, opened, tape) = rig();
        // A slow notification plays; a normal piece and another notification wait.
        let (n1, rn1) = ask(1, "долго", Priority::Notification, false);
        queue.ask(n1);
        wait_for(&opened, |o| o.len() == 1);
        let (n2, rn2) = ask(2, "Уведомление.", Priority::Notification, false);
        let (p3, rp3) = ask(3, "Обычный.", Priority::Normal, false);
        queue.ask(n2);
        queue.ask(p3);
        // A conversation's answer cuts the notification off and goes first.
        let (c4, rc4) = ask(4, "Ответ.", Priority::Conversation, false);
        queue.ask(c4);
        assert_eq!(until(&rn1, |e| *e == Event::Cut), [Event::Cut]);
        assert_eq!(until(&rc4, |e| *e == Event::Spoken), [Event::Speaking, Event::Spoken]);
        assert_eq!(until(&rp3, |e| *e == Event::Spoken).last(), Some(&Event::Spoken));
        assert_eq!(until(&rn2, |e| *e == Event::Spoken).last(), Some(&Event::Spoken));
        assert_eq!(*tape.lock().unwrap(), ["Ответ.", "Обычный.", "Уведомление."]);
        // A normal piece does not cut a notification; it waits its turn.
        let (n5, rn5) = ask(5, "Ещё уведомление.", Priority::Notification, false);
        let (p6, rp6) = ask(6, "Потом.", Priority::Normal, false);
        queue.ask(n5);
        queue.ask(p6);
        assert_eq!(until(&rn5, |e| *e == Event::Spoken).last(), Some(&Event::Spoken));
        assert_eq!(until(&rp6, |e| *e == Event::Spoken).last(), Some(&Event::Spoken));
    }

    #[test]
    fn an_open_piece_streams_its_text_as_it_comes() {
        let (queue, opened, tape) = rig_with(true);
        let (open, rx) = ask(1, "Сейчас", Priority::Conversation, true);
        queue.ask(open);
        // The first words are being read before the rest is written.
        assert_eq!(until(&rx, |e| *e == Event::Speaking), [Event::Speaking]);
        queue.append(1, " посмотрю".into(), true);
        queue.append(1, ".".into(), false);
        assert_eq!(until(&rx, |e| *e == Event::Spoken), [Event::Spoken]);
        assert_eq!(*opened.lock().unwrap(), ["<stream>", "+Сейчас", "+ посмотрю", "+."]);
        assert_eq!(tape.lock().unwrap().len(), 1, "one piece");
        // A closed piece takes nothing more.
        queue.append(1, "поздно".into(), false);
        let (next, rx2) = ask(2, "Дальше.", Priority::Normal, false);
        queue.ask(next);
        until(&rx2, |e| *e == Event::Spoken);
        assert!(!opened.lock().unwrap().iter().any(|o| o.contains("поздно")));
    }

    #[test]
    fn an_engine_that_needs_the_whole_text_waits_for_it_and_others_go_first() {
        let (queue, opened, tape) = rig();
        let (open, rx1) = ask(1, "Часть", Priority::Normal, true);
        queue.ask(open);
        // Nothing is made while it is open: a more urgent piece is read meanwhile.
        let (urgent, rx2) = ask(2, "Срочно.", Priority::Conversation, false);
        queue.ask(urgent);
        assert_eq!(until(&rx2, |e| *e == Event::Spoken).last(), Some(&Event::Spoken));
        assert!(rx1.try_recv().is_err(), "still waiting for its text");
        queue.append(1, " и конец.".into(), false);
        assert_eq!(until(&rx1, |e| *e == Event::Spoken), [Event::Speaking, Event::Spoken]);
        assert_eq!(*opened.lock().unwrap(), ["Срочно.", "Часть и конец."]);
        assert_eq!(*tape.lock().unwrap(), ["Срочно.", "Часть и конец."]);
    }

    /// Counts the pieces on air and keeps how each asked to lower the others.
    #[derive(Default)]
    struct OnAirLog {
        live: Arc<Mutex<usize>>,
        asked: Mutex<Vec<nova_voice::Duck>>,
    }
    struct Held(Arc<Mutex<usize>>);
    impl Drop for Held {
        fn drop(&mut self) {
            *self.0.lock().unwrap() -= 1;
        }
    }
    impl OnAir for OnAirLog {
        fn on(&self, duck: nova_voice::Duck) -> Box<dyn Send> {
            *self.live.lock().unwrap() += 1;
            self.asked.lock().unwrap().push(duck);
            Box::new(Held(self.live.clone()))
        }
    }

    #[test]
    fn a_piece_is_on_air_from_its_first_sound_until_it_ends_or_is_hushed() {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let air = Arc::new(OnAirLog::default());
        let queue = Queue::start(speakers(&opened, true), Arc::new(Tape(Arc::default())), air.clone(), Said::default());
        let live = || *air.live.lock().unwrap();
        let (open, rx) = ask(1, "Сейчас", Priority::Conversation, true);
        assert_eq!(live(), 0);
        queue.ask(Ask { voice: Voice { duck: nova_voice::Duck::Light, ..voice() }, ..open });
        until(&rx, |e| *e == Event::Speaking);
        assert_eq!((live(), air.asked.lock().unwrap().clone()), (1, vec![nova_voice::Duck::Light]));
        queue.hush(1);
        let deadline = Instant::now() + Duration::from_secs(5);
        while live() != 0 {
            assert!(Instant::now() < deadline, "the hushed piece lets go");
            std::thread::sleep(Duration::from_millis(5));
        }
        let (whole, rx2) = ask(2, "Готово.", Priority::Normal, false);
        queue.ask(whole);
        until(&rx2, |e| *e == Event::Spoken);
        let deadline = Instant::now() + Duration::from_secs(5);
        while live() != 0 {
            assert!(Instant::now() < deadline, "a piece heard to its end lets go");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(air.asked.lock().unwrap().len(), 2);
    }

    #[test]
    fn an_open_piece_that_hears_nothing_more_is_closed_as_it_is() {
        let mut line = Lineup::default();
        let (open, _rx) = ask(1, "Часть", Priority::Normal, true);
        line.take(Order::Speak(open));
        let due = line.next_expiry().expect("open");
        line.expire(due - std::time::Duration::from_millis(1));
        assert!(line.waiting[0].open.is_some());
        line.take(Order::Append { id: 1, text: " ещё".into(), more: true });
        assert!(line.next_expiry().unwrap() >= due, "an append waits anew");
        line.expire(line.next_expiry().unwrap());
        assert!(line.waiting[0].open.is_none() && line.next_expiry().is_none());
        assert_eq!(line.waiting[0].text, "Часть ещё");
    }

    /// #1389: text sent before its writer knew the wait closed the piece
    /// goes on after it as one speech; once it is over, as a speech of its
    /// own; nothing is dropped.
    #[test]
    fn text_after_the_wait_closed_a_piece_is_read_not_dropped() {
        let mut line = Lineup::default();
        let (open, _rx) = ask(1, "Запускаю сборку.", Priority::Conversation, true);
        line.take(Order::Speak(open));
        line.expire(line.next_expiry().expect("open"));
        assert!(line.waiting[0].expired && line.waiting[0].open.is_none());
        // On its way before the writer knew: goes on after it, as the same speech.
        line.take(Order::Append { id: 1, text: " Готово.".into(), more: true });
        line.take(Order::Append { id: 1, text: " Всё зелёное.".into(), more: false });
        line.take(Order::Append { id: 1, text: String::new(), more: false });
        let texts: Vec<(&str, bool)> = line.waiting.iter().map(|p| (p.text.as_str(), p.continues)).collect();
        assert_eq!(texts, [("Запускаю сборку.", false), (" Готово. Всё зелёное.", true)]);
        // One speech: the first piece's end is not told, the last one's is.
        let first = line.waiting.remove(0);
        assert_eq!(line.ended(first, Ok(())), None, "it goes on");
        let second = line.waiting.remove(0);
        assert_eq!(line.ended(second, Ok(())), Some(Event::Spoken));
        // Over: text still on its way is a speech of its own.
        line.take(Order::Append { id: 1, text: "И ещё.".into(), more: false });
        assert_eq!(line.waiting.iter().map(|p| (p.id, p.text.as_str(), p.continues)).collect::<Vec<_>>(), [(1, "И ещё.", false)]);
        // A piece its writer closed takes nothing more, as before.
        let mut line = Lineup::default();
        line.take(Order::Speak(ask(2, "Раз.", Priority::Conversation, true).0));
        line.take(Order::Append { id: 2, text: " Два.".into(), more: false });
        line.take(Order::Append { id: 2, text: " Поздно.".into(), more: false });
        assert_eq!(line.waiting.len(), 1);
        assert_eq!(line.waiting[0].text, "Раз. Два.");
    }

    #[test]
    fn a_piece_that_fails_takes_what_goes_on_after_it_and_few_ended_are_kept() {
        let mut line = Lineup::default();
        line.take(Order::Speak(ask(1, "Раз.", Priority::Conversation, true).0));
        line.expire(line.next_expiry().unwrap());
        line.take(Order::Append { id: 1, text: " Два.".into(), more: false });
        let first = line.waiting.remove(0);
        assert_eq!(line.ended(first, Err("сбой".into())), Some(Event::Failed("сбой".into())));
        assert!(line.waiting.is_empty(), "nothing of a failed speech goes on");
        for id in 10..10 + ENDED_KEPT as u64 + 3 {
            line.take(Order::Speak(ask(id, "Раз.", Priority::Normal, true).0));
            line.expire(line.next_expiry().unwrap());
            let piece = line.waiting.remove(0);
            line.ended(piece, Ok(()));
        }
        assert_eq!(line.ended.len(), ENDED_KEPT, "bounded");
        assert_eq!(line.ended.front().map(|e| e.id), Some(13), "the oldest let go");
    }

    #[test]
    fn an_open_piece_takes_at_most_its_share_of_text() {
        let mut piece = Piece::new(ask(1, "", Priority::Normal, true).0);
        piece.append("я".repeat(MAX_OPEN), true);
        assert!(piece.text.len() <= MAX_OPEN && piece.text.chars().all(|c| c == 'я'));
        piece.append("ещё".into(), false);
        assert!(piece.text.len() <= MAX_OPEN && !piece.text.ends_with("ещё"));
    }
}
