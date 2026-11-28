// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--fake`'s engine for a session of the client's sound: it hears no
//! words, it counts sound — every half second of it a tail «N мс», each
//! phrase closed (a pause, a gap, Stop) one committed «Фраза K: N мс.» — so
//! a check of a client (`nova-agentd`'s phone voice) sees its frames, gaps
//! and Stop arrive without a network or a key.

use crate::speech::provider::Pending;
use crate::stt::{done, Ear, Heard, Hints, Recognizer, Stream, Word, BYTES_PER_SEC};
use nova_voice::{SttCaps, SttEngine};
use std::sync::Arc;
use tokio::sync::mpsc;

/// A tail at most this often: every half second of sound.
const TAIL_EVERY: usize = BYTES_PER_SEC / 2;

pub fn ear() -> Ear {
    Ear { recognizer: Arc::new(Counting), keys: None }
}

struct Counting;

impl Recognizer for Counting {
    fn caps(&self) -> &'static SttCaps {
        SttEngine::Soniox.caps()
    }

    fn open<'a>(&'a self, _key: Option<String>, _hints: Hints) -> Pending<'a, Box<dyn Stream>> {
        let (said, heard) = mpsc::unbounded_channel();
        Box::pin(std::future::ready(Ok(Box::new(Counted { said, heard, bytes: 0, phrases: 0 }) as Box<dyn Stream>)))
    }
}

struct Counted {
    said: mpsc::UnboundedSender<Heard>,
    heard: mpsc::UnboundedReceiver<Heard>,
    /// Sound since the last phrase.
    bytes: usize,
    phrases: u32,
}

impl Counted {
    fn ms(&self) -> usize {
        self.bytes * 1000 / BYTES_PER_SEC
    }

    /// The phrase so far, committed: `None` when nothing was heard since the last.
    fn phrase(&mut self) -> Option<Word> {
        (self.bytes > 0).then(|| {
            self.phrases += 1;
            let word = Word::plain(format!("Фраза {}: {} мс. ", self.phrases, self.ms()));
            self.bytes = 0;
            word
        })
    }
}

impl Stream for Counted {
    fn audio<'a>(&'a mut self, pcm: &'a [u8]) -> Pending<'a, ()> {
        let before = self.bytes / TAIL_EVERY;
        self.bytes += pcm.len();
        if self.bytes / TAIL_EVERY > before {
            let _ = self.said.send(Heard { tail: vec![Word::plain(format!("{} мс", self.ms()))], ..Heard::default() });
        }
        done()
    }

    fn keepalive(&mut self) -> Pending<'_, ()> {
        done()
    }

    fn finalize(&mut self) -> Pending<'_, ()> {
        let words = self.phrase().into_iter().collect();
        let _ = self.said.send(Heard { words, phrase_end: true, ..Heard::default() });
        done()
    }

    fn finish(&mut self) -> Pending<'_, ()> {
        let words = self.phrase().into_iter().collect();
        let _ = self.said.send(Heard { words, finished: true, ..Heard::default() });
        done()
    }

    fn next(&mut self) -> Pending<'_, Heard> {
        Box::pin(async move { self.heard.recv().await.ok_or_else(|| "fake: the engine hung up".to_string()) })
    }
}
