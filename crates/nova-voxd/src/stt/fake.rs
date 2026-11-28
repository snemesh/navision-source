// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A fake engine for tests: what the dictation sends comes out of [`Far`],
//! and what the test puts into it is what the engine "heard". It proves the
//! dictation needs nothing of a real engine but the [`Recognizer`] trait.

use super::{Heard, Hints, Recognizer, Stream};
use crate::speech::provider::{KeySource, Pending};
use nova_voice::{SttCaps, SttEngine};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// What the dictation sent.
#[derive(Debug, Clone, PartialEq)]
pub enum Sent {
    Audio(Vec<u8>),
    Keepalive,
    Finalize,
    Finish,
    /// The assistant's words, and whether its speech ended there.
    Agent(String, bool),
}

/// The engine's side of a fake stream.
pub struct Far {
    pub sent: mpsc::UnboundedReceiver<Sent>,
    pub heard: mpsc::UnboundedSender<Result<Heard, String>>,
}

impl Far {
    pub fn say(&self, heard: Heard) {
        let _ = self.heard.send(Ok(heard));
    }

    /// What was sent up to [`Sent::Finish`]: the audio, joined, and the rest in order.
    pub async fn until_finish(&mut self) -> (Vec<u8>, Vec<Sent>) {
        let (mut audio, mut other) = (Vec::new(), Vec::new());
        loop {
            match self.sent.recv().await.expect("the stream was dropped before finish") {
                Sent::Audio(pcm) => audio.extend(pcm),
                Sent::Finish => return (audio, other),
                sent => other.push(sent),
            }
        }
    }
}

pub struct FakeStream {
    sent: mpsc::UnboundedSender<Sent>,
    heard: mpsc::UnboundedReceiver<Result<Heard, String>>,
}

pub fn pair() -> (Box<dyn Stream>, Far) {
    let (sent, sent_rx) = mpsc::unbounded_channel();
    let (heard_tx, heard) = mpsc::unbounded_channel();
    (Box::new(FakeStream { sent, heard }), Far { sent: sent_rx, heard: heard_tx })
}

impl FakeStream {
    fn put(&self, sent: Sent) -> Pending<'_, ()> {
        let result = self.sent.send(sent).map_err(|_| "fake: the engine is gone".to_string());
        Box::pin(std::future::ready(result))
    }
}

impl Stream for FakeStream {
    fn audio<'a>(&'a mut self, pcm: &'a [u8]) -> Pending<'a, ()> {
        assert_eq!(pcm.len() % 2, 0, "audio splits a sample: {} bytes", pcm.len());
        self.put(Sent::Audio(pcm.to_vec()))
    }
    fn keepalive(&mut self) -> Pending<'_, ()> {
        self.put(Sent::Keepalive)
    }
    fn finalize(&mut self) -> Pending<'_, ()> {
        self.put(Sent::Finalize)
    }
    fn finish(&mut self) -> Pending<'_, ()> {
        self.put(Sent::Finish)
    }
    fn next(&mut self) -> Pending<'_, Heard> {
        Box::pin(async move { self.heard.recv().await.unwrap_or_else(|| Err("fake: the engine hung up".into())) })
    }
    fn hears_agent(&self) -> bool {
        true
    }
    fn agent_text<'a>(&'a mut self, text: &'a str, end: bool) -> Pending<'a, ()> {
        self.put(Sent::Agent(text.into(), end))
    }
}

/// What an [`Recognizer::open`] was given: the key and the hints.
pub type Opened = Arc<Mutex<Vec<(Option<String>, Hints)>>>;

/// An engine whose one [`Recognizer::open`] gives the stream of a [`pair`]
/// and remembers the key and hints it was given.
pub struct FakeRecognizer {
    engine: SttEngine,
    stream: Mutex<Option<Box<dyn Stream>>>,
    pub opened: Opened,
}

impl FakeRecognizer {
    pub fn new(engine: SttEngine) -> (Self, Far) {
        let (stream, far) = pair();
        (Self { engine, stream: Mutex::new(Some(stream)), opened: Arc::default() }, far)
    }
}

impl Recognizer for FakeRecognizer {
    fn caps(&self) -> &'static SttCaps {
        self.engine.caps()
    }
    fn open<'a>(&'a self, key: Option<String>, hints: Hints) -> Pending<'a, Box<dyn Stream>> {
        self.opened.lock().unwrap().push((key, hints));
        let stream = self.stream.lock().unwrap().take().ok_or_else(|| "fake: opened twice".to_string());
        Box::pin(std::future::ready(stream))
    }
}

/// A fixed key.
pub struct Key(pub Option<String>);

impl KeySource for Key {
    fn key(&self) -> Pending<'_, Option<String>> {
        Box::pin(std::future::ready(Ok(self.0.clone())))
    }
}
