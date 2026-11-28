// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The steps of making a voice from a recording, as data: where the user
//! is (choosing a source, recording, hearing the take, naming it and
//! agreeing, the voice being sent off and processed), the jobs of
//! `nova-voxd` each step waits for, and what a step may go to. No Wayland,
//! no service: `super::glue` turns presses into these transitions and
//! the transitions into requests.

use nova_voice::ClonedVoice;
use std::time::Instant;

/// Levels kept for the meter.
const LEVELS: usize = 64;

/// Where the take comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Recorded here, this long.
    Recorded { ms: u64 },
    /// A file the user picked.
    File { name: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Record, or pick a file.
    Source,
    /// Recording: the job, since when, the levels so far.
    Recording { job: u64, since: Instant, levels: Vec<f32> },
    /// A take at `path`: heard back by `playing`.
    Take { source: Source, path: String, playing: Option<u64> },
    /// Sent off (`job`); the voice once the provider made it.
    Working { job: u64, voice: Option<ClonedVoice> },
    /// It ended: the voice ready or failed.
    Done { voice: ClonedVoice },
}

/// A new voice being made.
#[derive(Debug, Clone, PartialEq)]
pub struct Wizard {
    pub step: Step,
    pub consent: bool,
    /// What went wrong last, in plain words.
    pub error: String,
    /// The take of the step before a new recording, to go back to if it fails.
    previous: Option<(Source, String)>,
}

impl Default for Wizard {
    fn default() -> Self {
        Self { step: Step::Source, consent: false, error: String::new(), previous: None }
    }
}

impl Wizard {
    /// Recording started as job `job`.
    pub fn recording(&mut self, job: u64, now: Instant) {
        if let Step::Take { source, path, .. } = &self.step {
            self.previous = Some((source.clone(), path.clone()));
        }
        self.error.clear();
        self.step = Step::Recording { job, since: now, levels: Vec::new() };
    }

    /// The job recording now.
    pub fn recording_job(&self) -> Option<u64> {
        match self.step {
            Step::Recording { job, .. } => Some(job),
            _ => None,
        }
    }

    /// A level of the recording.
    pub fn level(&mut self, job: u64, level: f32) -> bool {
        match &mut self.step {
            Step::Recording { job: j, levels, .. } if *j == job => {
                if levels.len() == LEVELS {
                    levels.remove(0);
                }
                levels.push(level);
                true
            }
            _ => false,
        }
    }

    /// The recording ended: `ms` long at `path`, or `failed`.
    pub fn recorded(&mut self, job: u64, path: &str, result: Result<u64, String>) {
        if self.recording_job() != Some(job) {
            return;
        }
        match result {
            Ok(ms) => {
                self.previous = None;
                self.step = Step::Take { source: Source::Recorded { ms }, path: path.into(), playing: None };
            }
            Err(why) => {
                self.error = why;
                self.step = match self.previous.take() {
                    Some((source, path)) => Step::Take { source, path, playing: None },
                    None => Step::Source,
                };
            }
        }
    }

    /// A file was picked.
    pub fn picked(&mut self, path: &str) {
        let name = std::path::Path::new(path).file_name().map_or(path.to_string(), |n| n.to_string_lossy().into_owned());
        self.error.clear();
        self.step = Step::Take { source: Source::File { name }, path: path.into(), playing: None };
    }

    /// The take plays as job `job` (`None`: stopped).
    pub fn playing(&mut self, job: Option<u64>) {
        if let Step::Take { playing, .. } = &mut self.step {
            *playing = job;
        }
    }

    pub fn take_playing(&self) -> Option<u64> {
        match self.step {
            Step::Take { playing, .. } => playing,
            _ => None,
        }
    }

    /// The take: where it is and how long, if known.
    pub fn take(&self) -> Option<(&str, Option<u64>)> {
        match &self.step {
            Step::Take { source, path, .. } => Some((path.as_str(), if let Source::Recorded { ms } = source { Some(*ms) } else { None })),
            _ => None,
        }
    }

    /// The take may go: it is there, named, agreed to and long enough (a
    /// file's length is the provider's to judge).
    pub fn ready(&self, name: &str, min_ms: u32) -> bool {
        self.consent && !name.trim().is_empty() && self.take().is_some_and(|(_, ms)| ms.is_none_or(|ms| ms >= u64::from(min_ms)))
    }

    /// Sent off as job `job`; the take is kept to go back to if refused.
    pub fn sending(&mut self, job: u64) {
        if let Step::Take { source, path, .. } = &self.step {
            self.previous = Some((source.clone(), path.clone()));
        }
        self.error.clear();
        self.step = Step::Working { job, voice: None };
    }

    pub fn working_job(&self) -> Option<u64> {
        match self.step {
            Step::Working { job, .. } => Some(job),
            _ => None,
        }
    }

    /// The provider made the voice and processes it.
    pub fn progress(&mut self, job: u64, voice: ClonedVoice) {
        if let Step::Working { job: j, voice: v } = &mut self.step {
            if *j == job {
                *v = Some(voice);
            }
        }
    }

    /// It ended; a voice still processing ends the steps too (the list
    /// follows it).
    pub fn made(&mut self, job: u64, voice: ClonedVoice) {
        if self.working_job() == Some(job) {
            self.step = Step::Done { voice };
        }
    }

    /// It was refused: back to the take, with why.
    pub fn refused(&mut self, job: u64, why: String) {
        if self.working_job() == Some(job) {
            self.error = why;
            self.step = match self.previous.take() {
                Some((source, path)) => Step::Take { source, path, playing: None },
                None => Step::Source,
            };
        }
    }

    /// The voice that came out, if it is ready.
    #[cfg(test)]
    pub fn ready_voice(&self) -> Option<&ClonedVoice> {
        match &self.step {
            Step::Done { voice } if voice.status == nova_voice::CloneStatus::Ready => Some(voice),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_voice::CloneStatus;

    fn voice(status: CloneStatus) -> ClonedVoice {
        ClonedVoice { id: "v-1".into(), name: "Мой".into(), status, error: String::new() }
    }

    #[test]
    fn a_recording_becomes_a_take_that_goes_off_once_named_and_agreed() {
        let mut w = Wizard::default();
        w.recording(7, Instant::now());
        assert!(w.level(7, 0.5) && !w.level(8, 0.5), "levels of its own job only");
        for _ in 0..100 {
            w.level(7, 0.1);
        }
        assert!(matches!(&w.step, Step::Recording { levels, .. } if levels.len() == LEVELS), "the meter keeps the last few");
        w.recorded(8, "/x", Ok(9000));
        assert_eq!(w.recording_job(), Some(7), "another job's end changes nothing");
        w.recorded(7, "/r/s.wav", Ok(14_000));
        assert_eq!(w.take(), Some(("/r/s.wav", Some(14_000))));
        assert!(!w.ready("Мой", 5000), "no consent yet");
        w.consent = true;
        assert!(!w.ready("  ", 5000), "no name");
        assert!(w.ready("Мой", 5000));
        assert!(!w.ready("Мой", 20_000), "too short");
        w.sending(9);
        w.progress(9, voice(CloneStatus::Processing));
        assert!(matches!(&w.step, Step::Working { voice: Some(_), .. }));
        w.made(9, voice(CloneStatus::Ready));
        assert_eq!(w.ready_voice().map(|v| v.id.as_str()), Some("v-1"));
    }

    #[test]
    fn a_failed_recording_goes_back_and_a_refusal_keeps_the_take() {
        let mut w = Wizard::default();
        w.recording(1, Instant::now());
        w.recorded(1, "/r/s.wav", Err("Микрофон не дал звука".into()));
        assert_eq!((w.step.clone(), w.error.as_str()), (Step::Source, "Микрофон не дал звука"));
        w.picked("/home/u/Голос.mp3");
        assert!(matches!(&w.step, Step::Take { source: Source::File { name }, .. } if name == "Голос.mp3"));
        w.consent = true;
        assert!(w.ready("Мой", 5000), "a file's length is the provider's to judge");
        // A new recording that fails returns to the file picked before.
        w.recording(2, Instant::now());
        w.recorded(2, "/r/s.wav", Err("нет".into()));
        assert!(matches!(&w.step, Step::Take { source: Source::File { .. }, .. }));
        w.sending(3);
        w.refused(3, "Голос с таким именем уже есть".into());
        assert!(matches!(&w.step, Step::Take { source: Source::File { name }, .. } if name == "Голос.mp3") && w.error.contains("именем"), "back to the same take");
        w.playing(Some(5));
        assert_eq!(w.take_playing(), Some(5));
    }
}
