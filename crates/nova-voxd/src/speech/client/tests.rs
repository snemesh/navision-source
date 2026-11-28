// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Speech for the client on a voice of the test's: chunks in order with
//! their offsets, spans of the text, Stop that ends the telling, and
//! nothing of the speakers touched.

use super::*;
use crate::speech::{heard::Mark, provider::{Pending, VoiceProvider}, route::Route, Pcm, Speaker};
use nova_voice::{audio::OUT_CHUNK_SAMPLES, Caps, Chunk, Priority, Provider, Sink, Span, Voice, VoiceInfo};
use std::{sync::Arc, time::Duration};

/// A guard against a hang, not a pace (#1212).
const WAIT: Duration = Duration::from_secs(60);
/// Samples each character sounds for, at 24 kHz mono.
const PER_CHAR: usize = 600;
const PCM: Pcm = Pcm { rate: 24_000, channels: 1 };

/// A voice of samples that count up, [`PER_CHAR`] a character, that
/// streams; with `marks` it says where each character sounds; with
/// `stall` it makes the first piece and then never ends.
struct Counting {
    marks: bool,
    stall: bool,
}

impl VoiceProvider for Counting {
    fn caps(&self) -> &'static Caps {
        Provider::Soniox.caps()
    }
    fn voices<'a>(&'a self, _: &'a Voice) -> Pending<'a, Vec<VoiceInfo>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn sound(from: usize, chars: usize) -> Vec<u8> {
    (from * PER_CHAR..(from + chars) * PER_CHAR).flat_map(|i| (i as i16).to_le_bytes()).collect()
}

impl Speaker for Counting {
    fn open(&self, text: &str, voice: &Voice) -> Audio {
        let (feed, audio) = self.stream(voice).expect("streams");
        let _ = feed.send(text.to_string());
        audio
    }

    fn stream(&self, _: &Voice) -> Option<(Feed, Audio)> {
        let (feed, mut text) = tokio::sync::mpsc::unbounded_channel::<String>();
        let (marks_tx, marks) = tokio::sync::mpsc::unbounded_channel::<Vec<Mark>>();
        let (with_marks, stall) = (self.marks, self.stall);
        let audio = Audio::spawn(PCM, move |tx| async move {
            let mut at = 0;
            while let Some(piece) = text.recv().await {
                let n = piece.chars().count();
                if with_marks {
                    let secs = |i: usize| (i * PER_CHAR) as f32 / 24_000.0;
                    let _ = marks_tx.send(piece.chars().enumerate().map(|(i, ch)| Mark { ch, start: secs(at + i), end: secs(at + i + 1) }).collect());
                }
                if tx.send(Ok(sound(at, n))).await.is_err() {
                    return;
                }
                at += n;
                if stall {
                    std::future::pending::<()>().await;
                }
            }
        });
        Some((feed, if self.marks { audio.marked(marks) } else { audio }))
    }
}

fn client(marks: bool, stall: bool) -> ToClient {
    ToClient::new(Providers::all(Arc::new(Counting { marks, stall })))
}

fn asked(id: u64, text: &str, more: bool) -> (Ask, mpsc::Receiver<Event>) {
    let (events, rx) = mpsc::channel();
    (Ask { id, text: text.into(), voice: Voice::default(), priority: Priority::Normal, more, sink: Sink::Client, ahead: None, events }, rx)
}

fn until(events: &mpsc::Receiver<Event>, done: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut got = Vec::new();
    loop {
        let event = events.recv_timeout(WAIT).expect("an event in time");
        let end = done(&event);
        got.push(event);
        if end {
            return got;
        }
    }
}

fn chunks(events: &[Event]) -> Vec<&Chunk> {
    events.iter().filter_map(|e| if let Event::Chunk(c) = e { Some(c) } else { None }).collect()
}

fn spans(events: &[Event]) -> Vec<Span> {
    events.iter().filter_map(|e| if let Event::Spans(s) = e { Some(s.clone()) } else { None }).flatten().collect()
}

#[test]
fn a_speech_comes_as_chunks_in_order_with_its_offsets_and_its_end() {
    let mut out = client(false, false);
    let text = "Сорок знаков текста, чтобы было три куска";
    let n = text.chars().count();
    let (ask, events) = asked(1, text, false);
    out.ask(ask);
    let got = until(&events, |e| matches!(e, Event::Spoken | Event::Failed(_)));
    assert_eq!(got.first(), Some(&Event::Speaking), "{got:?}");
    assert_eq!(got.last(), Some(&Event::Spoken));
    let chunks = chunks(&got);
    let total = n * PER_CHAR;
    assert_eq!(chunks.len(), total.div_ceil(OUT_CHUNK_SAMPLES));
    let mut offset = 0;
    for (i, c) in chunks.iter().enumerate() {
        assert_eq!((c.chunk as usize, c.offset as usize), (i, offset), "numbered in a row, each where the last ended");
        offset += c.pcm.len();
    }
    assert_eq!(offset, total);
    let all: Vec<u8> = chunks.iter().flat_map(|c| c.pcm.0.clone()).collect();
    assert_eq!(all, sound(0, n), "the voice's sound as it made it");
    assert_eq!(spans(&got), [Span { chars: n as u32, sample: total as u64, exact: false }], "without marks: all of it at its end");
}

#[test]
fn a_voice_with_marks_gives_a_span_at_each_word_end_and_appends_go_on() {
    let mut out = client(true, false);
    let (ask, events) = asked(2, "Раз два", true);
    out.ask(ask);
    let mut got = until(&events, |e| matches!(e, Event::Chunk(_)));
    out.append(2, " три.".into(), false);
    got.extend(until(&events, |e| matches!(e, Event::Spoken | Event::Failed(_))));
    let spans = spans(&got);
    let at = |chars: usize| Span { chars: chars as u32, sample: (chars * PER_CHAR) as u64, exact: true };
    assert_eq!(spans, [at(3), at(7), at(12)], "«Раз», «два» once « три.» came, «три.» at the end");
}

#[test]
fn stop_ends_the_telling_at_once() {
    let mut out = client(false, true);
    let (ask, events) = asked(3, "Длинный ответ, который прервут", false);
    out.ask(ask);
    until(&events, |e| matches!(e, Event::Chunk(_)));
    assert!(out.has(3));
    out.hush(3);
    // The task ends: its events' sender goes with it, and nothing more came.
    let mut after = Vec::new();
    loop {
        match events.recv_timeout(WAIT) {
            Ok(event) => after.push(event),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("the speech still runs after stop"),
        }
    }
    assert!(!after.iter().any(|e| matches!(e, Event::Spoken | Event::Spans(_))), "{after:?}");
    assert!(!out.has(3));
}

#[test]
fn speech_to_the_client_never_starts_the_speakers() {
    let providers = Providers::all(Arc::new(Counting { marks: false, stall: false }));
    let mut route = Route::new(providers, Box::new(|| panic!("the speakers' queue, player and ducking are not touched")));
    let (ask, events) = asked(4, "Только клиенту.", false);
    route.speak(ask);
    route.hold(4, true);
    let got = until(&events, |e| matches!(e, Event::Spoken | Event::Failed(_)));
    assert_eq!(got.last(), Some(&Event::Spoken), "{got:?}");
    // Its id is over: a late stop finds no speakers to start either.
    route.hush(4);
}

#[test]
fn too_many_at_once_are_refused() {
    let mut out = client(false, true);
    let mut held = Vec::new();
    for id in 0..MOST as u64 {
        let (ask, events) = asked(id, "Жду.", false);
        out.ask(ask);
        until(&events, |e| matches!(e, Event::Chunk(_)));
        held.push(events);
    }
    let (ask, events) = asked(99, "Ещё одна.", false);
    out.ask(ask);
    assert!(matches!(events.recv_timeout(WAIT), Ok(Event::Failed(_))));
    // A stopped one frees its place.
    out.hush(0);
    let (ask, events) = asked(100, "Теперь можно.", false);
    out.ask(ask);
    assert!(matches!(events.recv_timeout(WAIT), Ok(Event::Speaking)));
}

/// A voice that makes [`FLOOD_PIECES`] pieces of a chunk's sound each, as
/// fast as its channel takes them, and counts what it made: how far ahead
/// of the client the voice itself runs.
struct Flood {
    made: Arc<std::sync::atomic::AtomicUsize>,
}
const FLOOD_PIECES: usize = 1000;

impl VoiceProvider for Flood {
    fn caps(&self) -> &'static Caps {
        Provider::Soniox.caps()
    }
    fn voices<'a>(&'a self, _: &'a Voice) -> Pending<'a, Vec<VoiceInfo>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

impl Speaker for Flood {
    fn open(&self, _: &str, _: &Voice) -> Audio {
        let made = self.made.clone();
        Audio::spawn(PCM, move |tx| async move {
            for i in 0..FLOOD_PIECES {
                if tx.send(Ok(sound(i * OUT_CHUNK_SAMPLES / PER_CHAR, OUT_CHUNK_SAMPLES / PER_CHAR))).await.is_err() {
                    return;
                }
                made.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        })
    }
}

/// #1558: a speech asked with a window gives no more than it until the
/// client takes, and its voice waits too — a long answer to the phone holds
/// the window and the voice's channel, not its whole sound.
#[test]
fn a_speech_within_a_window_waits_for_the_client_and_so_does_its_voice() {
    use std::sync::atomic::Ordering;
    let made = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut out = ToClient::new(Providers::all(Arc::new(Flood { made: made.clone() })));
    let ahead = 10 * OUT_CHUNK_SAMPLES as u64;
    let (mut ask, events) = asked(5, "Длинный ответ.", false);
    ask.ahead = Some(ahead);
    out.ask(ask);
    let given = |got: &[Event]| chunks(got).iter().map(|c| c.pcm.len() as u64).sum::<u64>();
    let got = until(&events, |e| matches!(e, Event::Chunk(c) if c.offset + c.pcm.len() as u64 >= ahead));
    assert_eq!(given(&got), ahead, "the window, chunk by chunk");
    // The voice fills its channel and stops; nothing more is given.
    std::thread::sleep(Duration::from_millis(300));
    let late: Vec<Event> = events.try_iter().collect();
    assert!(late.is_empty(), "given beyond the window: {} samples", given(&late));
    let ran = made.load(Ordering::SeqCst);
    assert!(ran <= 10 + 64 + 1, "the voice ran {ran} pieces ahead of a window of 10");
    // The client takes: the speech goes on, a window at a time, to its end.
    let mut taken = ahead;
    let mut all = got;
    loop {
        out.took(5, taken);
        let window_end = taken + ahead;
        let more = until(&events, |e| match e {
            Event::Chunk(c) => c.offset + c.pcm.len() as u64 >= window_end,
            e => matches!(e, Event::Spoken | Event::Failed(_)),
        });
        let done = more.iter().any(|e| matches!(e, Event::Spoken | Event::Failed(_)));
        assert!(given(&more) <= ahead, "at most the window beyond what was taken");
        taken += given(&more);
        all.extend(more);
        if done {
            break;
        }
    }
    assert_eq!(all.last(), Some(&Event::Spoken));
    assert_eq!(given(&all), (FLOOD_PIECES * OUT_CHUNK_SAMPLES) as u64, "all of it in the end");
}

/// Without a window a speech is given as fast as its voice makes it (the
/// window's own clients, and an older one).
#[test]
fn a_speech_without_a_window_is_given_as_fast_as_made() {
    let made = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut out = ToClient::new(Providers::all(Arc::new(Flood { made })));
    let (ask, events) = asked(6, "Длинный ответ.", false);
    out.ask(ask);
    let got = until(&events, |e| matches!(e, Event::Spoken | Event::Failed(_)));
    assert_eq!(chunks(&got).len(), FLOOD_PIECES);
}
