// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Speech for the client to play ([`nova_voice::Sink::Client`]): the same
//! voices ([`super::Providers`]) make the sound, and instead of a player it
//! goes back as `chunk` events ([`super::chunks`]) with `spans` of how far
//! the text has sounded ([`super::spans`]). Nothing plays here: the
//! speakers' queue does not wait for it, nothing is lowered, no output is
//! chosen, and the conversation's recognizer is not told what it says (the
//! client's own end hears it). Each speech is a task of its own, made as
//! fast as its voice makes it — or, asked with `ahead`, given at most that
//! many samples beyond what the client `took`: while the window is full the
//! speech reads no more of its voice, whose bounded channel then holds the
//! voice too (a REST answer is read no further, Soniox opens no next
//! stream), so a long speech costs the window, not its whole sound (#1558).
//! `stop` ends it at once and nothing more of it is told. Its text may come
//! in pieces (`more`, `append`) as for the speakers, closed after
//! [`OPEN_WAIT`] of silence.

use super::{chunks::Chunker, queue::{Ask, OPEN_WAIT}, spans::Spans, wav::Decoder, Aloud, Audio, Feed, Providers, MAX_TEXT};
use crate::rt::emit;
use nova_voice::Event;
use std::{collections::HashMap, sync::mpsc};
use tokio::{sync::mpsc::UnboundedSender, time::Instant};

/// Speeches to the client made at once, at most. Why: each holds a
/// provider's connection and its sound until the client has read it; a
/// client asks for one answer at a time, and a few that overlap (one ending
/// as the next begins) are plenty. What it refuses: the one more, with
/// `failed` — its client hears why at once.
const MOST: usize = 8;

enum Order {
    Append { text: String, more: bool },
    /// The client took the sound before this sample.
    Took(u64),
    Hush,
}

/// The speeches being made for the client, by id.
pub struct ToClient {
    providers: Providers,
    speeches: HashMap<u64, UnboundedSender<Order>>,
}

impl ToClient {
    pub fn new(providers: Providers) -> Self {
        Self { providers, speeches: HashMap::new() }
    }

    /// The client took speech `id`'s sound before sample `through`.
    pub fn took(&mut self, id: u64, through: u64) {
        if let Some(orders) = self.speeches.get(&id) {
            let _ = orders.send(Order::Took(through));
        }
    }

    /// Speech `id` is one of these and still being made.
    pub fn has(&self, id: u64) -> bool {
        self.speeches.get(&id).is_some_and(|orders| !orders.is_closed())
    }
}

impl Aloud for ToClient {
    fn ask(&mut self, ask: Ask) {
        self.speeches.retain(|_, orders| !orders.is_closed());
        if self.speeches.len() >= MOST {
            tracing::warn!(id = ask.id, most = MOST, "speech: too many speeches for the client at once, refused");
            emit(&ask.events, Event::Failed(format!("Служба голоса уже готовит {MOST} речей для этого клиента: дождитесь их")));
            return;
        }
        let (orders, inbox) = tokio::sync::mpsc::unbounded_channel();
        let (id, events) = (ask.id, ask.events.clone());
        if let Err(why) = crate::rt::spawn(speak(ask, inbox, self.providers.clone())) {
            emit(&events, Event::Failed(why.into()));
            return;
        }
        self.speeches.insert(id, orders);
    }

    fn append(&mut self, id: u64, text: String, more: bool) {
        if let Some(orders) = self.speeches.get(&id) {
            let _ = orders.send(Order::Append { text, more });
        }
    }

    fn hush(&mut self, id: u64) {
        if let Some(orders) = self.speeches.remove(&id) {
            let _ = orders.send(Order::Hush);
        }
    }

    fn hold(&mut self, id: u64, paused: bool) {
        // The client plays it: pausing is the client's.
        tracing::debug!(id, paused, "speech: a pause for speech the client plays, nothing to do");
    }
}

/// A speech's text: all of it so far, and what the voice has not been given.
struct Text {
    all: String,
    pending: String,
    /// More may come, until this moment.
    open: Option<Instant>,
}

impl Text {
    fn take(&mut self, id: u64, mut text: String, more: bool, feed: &mut Option<Feed>) {
        if self.open.is_none() {
            tracing::warn!(id, bytes = text.len(), "speech: text for a speech to the client already closed, dropped");
            return;
        }
        let room = MAX_TEXT.saturating_sub(self.all.len());
        if text.len() > room {
            tracing::warn!(id, bytes = text.len(), room, "speech: a speech to the client is full, the rest of its text is dropped");
            let mut end = room;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
        }
        self.all.push_str(&text);
        match feed {
            Some(feed) if !text.is_empty() => drop(feed.send(text)),
            Some(_) => {}
            None => self.pending.push_str(&text),
        }
        if more {
            self.open = Some(Instant::now() + OPEN_WAIT);
        } else {
            self.close(feed);
        }
    }

    /// No more text: a stream hears its end, a whole voice may start.
    fn close(&mut self, feed: &mut Option<Feed>) {
        self.open = None;
        *feed = None;
    }
}

/// Makes speech `ask` and tells its sound until it ends, fails or is hushed.
async fn speak(ask: Ask, mut inbox: tokio::sync::mpsc::UnboundedReceiver<Order>, providers: Providers) {
    let Ask { id, text, voice, more, events, ahead, .. } = ask;
    tracing::info!(id, provider = ?voice.provider, chars = text.chars().count(), more, ?ahead, "speech: to the client, asked");
    if text.len() > MAX_TEXT {
        emit(&events, Event::Failed(format!("Текст слишком длинный, чтобы прочесть его вслух: {} КБ, можно до {} КБ", text.len() >> 10, MAX_TEXT >> 10)));
        return;
    }
    let mut text = Text { all: text.clone(), pending: text, open: more.then(|| Instant::now() + OPEN_WAIT) };
    let (mut feed, mut audio): (Option<Feed>, Option<Audio>) = (None, None);
    let (mut decoder, mut chunker, mut spans) = (None::<Decoder>, Chunker::default(), Spans::default());
    let mut began = false;
    let mut window = Window { ahead, took: 0 };
    loop {
        if audio.is_none() {
            if text.open.is_none() {
                audio = Some(providers.open(&std::mem::take(&mut text.pending), &voice));
            } else if let Some((stream, made)) = providers.stream(&voice) {
                // A voice that reads text still being written: the first words sound at once.
                let first = std::mem::take(&mut text.pending);
                if !first.is_empty() {
                    let _ = stream.send(first);
                }
                (feed, audio) = (Some(stream), Some(made));
            }
            if let Some(a) = &audio {
                decoder = Some(Decoder::new(a.fallback));
            }
        }
        // The sound and the marks are read side by side: two parts of one audio.
        let (chunks, marks) = match audio.as_mut() {
            Some(a) => (Some(&mut a.chunks), a.marks.as_mut()),
            None => (None, None),
        };
        // A full window reads none of the voice: it waits for the client.
        let open = !window.full(chunker.given());
        let (made, marked) = (chunks.is_some() && open, marks.is_some() && open);
        tokio::select! {
            biased;
            order = inbox.recv() => match order {
                Some(Order::Append { text: more_text, more }) => text.take(id, more_text, more, &mut feed),
                Some(Order::Took(through)) => window.took(through),
                Some(Order::Hush) | None => {
                    tracing::info!(id, given = chunker.given(), "speech: to the client, hushed");
                    return;
                }
            },
            _ = tokio::time::sleep_until(text.open.unwrap_or_else(Instant::now)), if text.open.is_some() => {
                tracing::info!(id, wait_s = OPEN_WAIT.as_secs(), "speech: a speech to the client heard nothing more for the wait, closing it");
                text.close(&mut feed);
            }
            more = async { marks.expect("marked").recv().await }, if marked => match more {
                Some(more) => tell_spans(&events, spans.marks(&text.all, more, text.open.is_none())),
                None => audio.as_mut().expect("marked").marks = None,
            },
            chunk = async { chunks.expect("made").recv().await }, if made => {
                let decoder = decoder.as_mut().expect("with its audio");
                let samples = match chunk.map(|c| c.and_then(|bytes| decoder.feed(&bytes))) {
                    Some(Ok(samples)) => samples,
                    Some(Err(why)) => return failed(id, &events, why),
                    None => {
                        let rest = match decoder.finish() {
                            Ok(true) => decoder.feed(&[]),
                            Ok(false) => Err("Голос не прислал звука".into()),
                            Err(why) => Err(why),
                        };
                        let rest = match rest {
                            Ok(rest) => rest,
                            Err(why) => return failed(id, &events, why),
                        };
                        let a = audio.as_mut().expect("made");
                        let late: Vec<_> = std::iter::from_fn(|| a.marks.as_mut().and_then(|m| m.try_recv().ok())).flatten().collect();
                        tell_spans(&events, spans.marks(&text.all, late, true));
                        let mut last: Vec<_> = decoder.format().map(|pcm| chunker.push(pcm, &rest)).unwrap_or_default();
                        last.extend(chunker.finish());
                        tell_chunks(&events, &mut began, last);
                        let exact = spans.marked();
                        tell_spans(&events, spans.end(&text.all, chunker.given(), exact).into_iter().collect());
                        tracing::info!(id, samples = chunker.given(), "speech: to the client, all of it given");
                        emit(&events, Event::Spoken);
                        return;
                    }
                };
                if let Some(pcm) = decoder.format().filter(|_| !samples.is_empty()) {
                    tell_chunks(&events, &mut began, chunker.push(pcm, &samples));
                }
            }
        }
    }
}

/// How far ahead of the client a speech may give its sound.
struct Window {
    /// Samples beyond `took`; `None`: no window, as fast as the voice.
    ahead: Option<u64>,
    /// The client took the sound before this sample.
    took: u64,
}

impl Window {
    fn took(&mut self, through: u64) {
        self.took = self.took.max(through);
    }

    /// Nothing more is read of the voice once `given` reaches the window's
    /// end. What one piece of the voice decodes to is given whole, so the
    /// client holds at most the window and one piece. A window of 0 still
    /// gives a piece whenever the client took all: the speech never stalls.
    fn full(&self, given: u64) -> bool {
        self.ahead.is_some_and(|ahead| given >= self.took.saturating_add(ahead.max(1)))
    }
}

fn tell_chunks(events: &mpsc::Sender<Event>, began: &mut bool, chunks: Vec<nova_voice::Chunk>) {
    for chunk in chunks {
        if !std::mem::replace(began, true) {
            emit(events, Event::Speaking);
        }
        emit(events, Event::Chunk(chunk));
    }
}

fn tell_spans(events: &mpsc::Sender<Event>, spans: Vec<nova_voice::Span>) {
    if !spans.is_empty() {
        emit(events, Event::Spans(spans));
    }
}

fn failed(id: u64, events: &mpsc::Sender<Event>, why: String) {
    tracing::warn!(id, error = %why, "speech: to the client, failed");
    emit(events, Event::Failed(why));
}

#[cfg(test)]
mod tests;
