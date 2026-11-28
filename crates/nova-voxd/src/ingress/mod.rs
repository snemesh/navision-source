// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session whose sound comes from its client, not from this machine's
//! microphone ([`nova_voice::Source::Client`]): the iPhone's «Пульт» talks
//! through `nova-agentd`, which sends the phone's frames here
//! (`audio`, `discontinuity`). The engines are the same
//! ([`crate::stt::Recognizer`]), and so are the events ([`crate::words`]);
//! what is the microphone's alone stays out — no capture program, no echo
//! canceller, no double-talk detector, no dozing, nothing lowered: the far
//! end has its own. This adapter never sees the [`crate::transport::Transport`],
//! so it cannot open a microphone. [`frames`] keeps the frames in order,
//! [`hear`] feeds them to the engine.
//!
//! The frames wait for the session's task in a channel of at most
//! [`IN_WINDOW`] (a second); a frame that finds it full ends the session
//! with an error instead of a queue that grows. The task takes each frame as
//! it comes, so only an engine stuck on its socket lets it fill.

pub mod frames;
mod hear;

use crate::engine::CONNECT_WAIT;
use crate::rt::{emit, emit_error};
use crate::stt::{Ear, Hints, Recognizers};
use crate::words::Words;
pub use frames::Ingress;
use nova_voice::{audio::IN_WINDOW, Dictionary, Event, SessionOptions};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use tokio::{sync::watch, time::timeout};

const _: () = assert!(nova_voice::audio::IN_RATE == crate::stt::RATE, "the client sends what every engine takes");

/// Said when the client sent faster than the engine took the sound.
const OVERFLOW: &str = "Звук приходил быстрее, чем его успевали распознать: распознавание остановлено";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    Record,
    /// No more sound: the rest is heard, then `final`.
    Stop,
    /// Dropped: only `exited`.
    Cancel,
    /// A frame found the window full.
    Overflow,
}

/// The handle of a running session; dropping it cancels the session.
pub struct Session {
    control: watch::Sender<Control>,
    frames: tokio::sync::mpsc::Sender<Ingress>,
}

impl Session {
    /// Hears the client's frames with `options.engine` of `recognizers`.
    pub fn start(tx: mpsc::Sender<Event>, options: SessionOptions, recognizers: &Recognizers) -> Self {
        let ear = recognizers.get(options.engine);
        // Read at every session: a word added in Settings counts from the next one.
        Self::start_with(tx, options, ear, Dictionary::load(&Dictionary::path()))
    }

    /// [`Session::start`] with the engine (or why there is none) and the words given.
    pub(crate) fn start_with(tx: mpsc::Sender<Event>, options: SessionOptions, ear: Result<Ear, String>, dictionary: Dictionary) -> Self {
        let (control, mut rx) = watch::channel(Control::Record);
        let (frames, mut inbox) = tokio::sync::mpsc::channel(IN_WINDOW);
        if options.wake || !options.echo.is_off() {
            // The microphone's own: the far end cancels its echo and has its own pause.
            tracing::info!(wake = options.wake, echo = ?options.echo, "vox: a session of the client's sound neither dozes nor cancels echo");
        }
        let failed = tx.clone();
        let task = async move {
            let ear = match ear {
                Ok(ear) => ear,
                Err(e) => {
                    emit_error(&tx, &e);
                    emit(&tx, Event::Exited);
                    return;
                }
            };
            let who = ear.recognizer.caps().name;
            let key_read = AtomicBool::new(false);
            let hints = Hints { dictionary: dictionary.clone(), agent_text: false };
            let connect = async {
                let key = ear.key().await?;
                key_read.store(true, Ordering::Relaxed);
                timeout(CONNECT_WAIT, ear.recognizer.open(key, hints)).await.map_err(|_| format!("{who} не ответил: проверьте сеть"))?
            };
            let words = Words::new(&dictionary, options.utterances, who);
            // Cancel and an overflow end it at once, even while the engine does not take its sound.
            let ended = ended(rx.clone());
            let result = tokio::select! {
                result = hear::hear(&mut rx, &mut inbox, &tx, connect, &key_read, &options, words) => result,
                result = ended => result,
            };
            if let Err(e) = result {
                emit_error(&tx, &e);
            }
            emit(&tx, Event::Exited);
        };
        if let Err(e) = crate::rt::spawn(task) {
            emit_error(&failed, e);
            emit(&failed, Event::Exited);
        }
        Self { control, frames }
    }

    pub fn stop(&self) {
        self.control.send_if_modified(|c| {
            if *c != Control::Record {
                return false;
            }
            *c = Control::Stop;
            true
        });
    }

    /// A frame or a gap from the client. After Stop nothing more is taken.
    pub fn feed(&self, ingress: Ingress) {
        if *self.control.borrow() != Control::Record {
            return;
        }
        if let Err(tokio::sync::mpsc::error::TrySendError::Full(_)) = self.frames.try_send(ingress) {
            tracing::warn!(window = IN_WINDOW, "vox: the client's sound came faster than the engine took it, the session ends");
            self.control.send_replace(Control::Overflow);
        }
    }
}

/// Resolves once the session is cancelled (`Ok`) or its window overflowed.
async fn ended(mut control: watch::Receiver<Control>) -> Result<(), String> {
    loop {
        match *control.borrow_and_update() {
            Control::Cancel => return Ok(()),
            Control::Overflow => return Err(OVERFLOW.into()),
            Control::Record | Control::Stop => {}
        }
        if control.changed().await.is_err() {
            return Ok(());
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.control.send_replace(Control::Cancel);
    }
}

#[cfg(test)]
mod tests;
