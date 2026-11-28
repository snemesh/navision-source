// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sound of a video: one or two PipeWire sources ([`capture`]), mixed
//! ([`mix`]) and encoded ([`aac`]) for a second track of the file. It
//! starts with the video's first frame and keeps to the wall clock.
//! Sound that fails ends only the sound: the video goes on.

mod aac;
mod capture;
pub mod mix;

use crate::encode::av::Packet;
use aac::Aac;
use capture::{Capture, Source};
use ffmpeg_sys_next as ff;
use mix::{Mix, RATE};
use nova_record::video::Audio;
use std::time::Instant;

pub struct Track {
    sources: Vec<Capture>,
    mix: Mix,
    aac: Aac,
    /// When the sound started: the video's first frame.
    began: Option<Instant>,
    samples: Vec<i16>,
    /// The encoder failed: no more sound.
    broken: bool,
    /// What went wrong with the sound, if anything.
    pub error: Option<String>,
}

impl Track {
    pub fn new(audio: Audio) -> Result<Self, String> {
        let sources = match audio {
            Audio::Mic => vec![Source::Mic],
            Audio::System => vec![Source::System],
            Audio::Both => vec![Source::Mic, Source::System],
        };
        let aac = Aac::new()?;
        let sources = sources.into_iter().map(Capture::start).collect::<Result<Vec<_>, _>>()?;
        Ok(Self { mix: Mix::new(sources.len()), sources, aac, began: None, samples: Vec::new(), broken: false, error: None })
    }

    /// The encoder, for the file's second stream.
    pub fn codec(&self) -> *const ff::AVCodecContext {
        self.aac.codec
    }

    /// The video's first frame: the sound starts with it.
    pub fn begin(&mut self) {
        self.take();
        self.mix.restart();
        self.began = Some(Instant::now());
    }

    /// What came since the last time, encoded into `out`.
    pub fn pump(&mut self, out: &mut dyn FnMut(&Packet) -> Result<(), String>) {
        let Some(began) = self.began else { return };
        if self.broken {
            return;
        }
        self.take();
        self.mix.keep_up((began.elapsed().as_secs_f64() * RATE as f64) as u64);
        let mixed = self.mix.take();
        if let Err(e) = self.aac.push(&mixed, out) {
            self.fail(e);
        }
    }

    /// The end: the sources stop, the rest goes into `out`.
    pub fn finish(&mut self, out: &mut dyn FnMut(&Packet) -> Result<(), String>) {
        if self.began.is_none() || self.broken {
            return;
        }
        self.pump(out);
        self.take();
        self.sources.clear();
        let rest = self.mix.take_all();
        if let Err(e) = self.aac.push(&rest, out).and_then(|()| self.aac.finish(out)) {
            self.fail(e);
        }
    }

    fn take(&mut self) {
        for (i, source) in self.sources.iter_mut().enumerate() {
            self.samples.clear();
            source.take(&mut self.samples);
            self.mix.push(i, &self.samples);
            // Silence stands in for it from now on (`Mix::keep_up`).
            if source.ended && self.error.is_none() {
                tracing::warn!(source = ?source.source, "a source of the sound stopped");
                self.error = Some(format!("{:?}: pw-record stopped", source.source));
            }
        }
    }

    fn fail(&mut self, error: String) {
        tracing::warn!(%error, "the sound stops");
        self.error = Some(error);
        self.broken = true;
        self.sources.clear();
    }
}
