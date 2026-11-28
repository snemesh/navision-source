// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What an engine heard, as a session's events — the same for every
//! source of sound ([`crate::engine`]'s microphone, [`crate::ingress`]'s
//! client): the text as it changes (the dictionary settles what may still
//! become one of its phrases), each phrase closed by a pause when the
//! session asked for them, and the final text once the engine finished.

use crate::rt::emit;
use crate::stt::{transcript::Transcript, Heard};
use nova_voice::{Dictionary, Event};
use std::sync::mpsc;

/// One recognition's text and how it is told.
pub(crate) struct Words<'a> {
    pub transcript: Transcript,
    pub dictionary: &'a Dictionary,
    /// The session tells each phrase ([`Event::Utterance`]).
    pub utterances: bool,
    /// The engine, for what is said when it fails.
    pub who: &'static str,
}

impl<'a> Words<'a> {
    pub fn new(dictionary: &'a Dictionary, utterances: bool, who: &'static str) -> Self {
        Self { transcript: Transcript::default(), dictionary, utterances, who }
    }

    /// Takes in what the engine said; `finalizing`: the sound has ended
    /// (Stop). `Ok(true)` once the final text is told: the recognition is over.
    pub fn told(&mut self, tx: &mpsc::Sender<Event>, said: &Heard, finalizing: bool) -> Result<bool, String> {
        let (transcript, dictionary) = (&mut self.transcript, self.dictionary);
        if transcript.apply(said) {
            // Words that may still become a dictionary phrase wait in the tail.
            let (final_text, held) = dictionary.settle(&transcript.final_text, false);
            emit(tx, Event::Hypothesis { final_text, tail: held + &transcript.tail });
        }
        if said.phrase_end && self.utterances {
            if let Some(phrase) = transcript.phrase() {
                emit(tx, Event::Utterance(dictionary.rewrite(&phrase)));
                // The session's text starts again after each phrase: hours of a
                // conversation are not sent, parsed and settled again several
                // times a second. Said after the phrase, so the window takes the
                // text that is shorter now as begun anew (`nova-voice-shell`).
                emit(tx, Event::Hypothesis { final_text: String::new(), tail: transcript.tail.clone() });
            }
        }
        if said.finished {
            if !finalizing {
                return Err(format!("{} неожиданно завершил запись", self.who));
            }
            emit(tx, Event::Final(dictionary.rewrite(&transcript.final_text)));
            return Ok(true);
        }
        Ok(false)
    }
}
