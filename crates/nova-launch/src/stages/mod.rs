// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a long start is doing, read from the lines its program writes:
//! Lutris and umu download a new Proton, unpack it and upgrade the Wine
//! prefix for tens of seconds before a game shows a window, and say so on
//! their output. A [`Reader`] knows one kind of starter's lines; the steps
//! it saw make the start's [`Progress`], which `nova-launch-tee` hands the
//! compositor as [`Progress::encode`]d lines and the launch card shows.

mod umu;

pub use umu::Umu;

use std::path::PathBuf;

/// The steps a start went through, the last one under way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    /// In Russian, as the card says them («Загрузка GE-Proton11-12»).
    pub steps: Vec<String>,
    /// Bytes a download under way has written so far.
    pub bytes: Option<u64>,
}

impl Progress {
    /// Begin `step`, unless it is the one under way. True when it is new.
    pub fn begin(&mut self, step: impl Into<String>) -> bool {
        let step = step.into();
        if self.steps.last() == Some(&step) {
            return false;
        }
        self.steps.push(step);
        self.bytes = None;
        true
    }

    /// One line for the pipe to the compositor: the steps, then the bytes.
    pub fn encode(&self) -> String {
        let steps: Vec<String> = self.steps.iter().map(|s| s.replace(['\t', '\n', SEP], " ")).collect();
        format!("{PROGRESS}\t{}\t{}", steps.join(&SEP.to_string()), self.bytes.map_or(String::new(), |b| b.to_string()))
    }
}

/// What the starter tells the compositor on its pipe, a line each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Progress(Progress),
    /// The program it started exited, with this code (a signal: 128 + it).
    Exited(i32),
}

/// Starts a [`Progress`] line.
const PROGRESS: &str = "P";
/// Starts an [`Event::Exited`] line.
const EXITED: &str = "X";
/// Between steps in a line.
const SEP: char = '\u{1f}';

impl Event {
    /// The line for `Exited`; a progress line is [`Progress::encode`].
    pub fn exited(code: i32) -> String {
        format!("{EXITED}\t{code}")
    }

    /// A line of the pipe; `None` for one this version does not know.
    pub fn decode(line: &str) -> Option<Event> {
        let mut words = line.trim_end_matches('\n').split('\t');
        match words.next()? {
            PROGRESS => {
                let steps = words.next()?;
                let steps = if steps.is_empty() { Vec::new() } else { steps.split(SEP).map(str::to_owned).collect() };
                let bytes = words.next().and_then(|b| b.parse().ok());
                Some(Event::Progress(Progress { steps, bytes }))
            }
            EXITED => words.next()?.parse().ok().map(Event::Exited),
            _ => None,
        }
    }
}

/// A reader of one kind of starter's output.
pub trait Reader: Send {
    /// Take one line of the output; true when `progress` changed.
    fn line(&mut self, line: &str, progress: &mut Progress) -> bool;

    /// The file a download under way is written to, whose size tells how
    /// far it is.
    fn download(&self) -> Option<PathBuf> {
        None
    }
}

/// Every reader there is: each line goes to all of them.
pub fn readers() -> Vec<Box<dyn Reader>> {
    vec![Box::new(Umu::default())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_and_exits_cross_the_pipe() {
        let p = Progress { steps: vec!["Загрузка GE-Proton11-12".into(), "Распаковка\tGE".into()], bytes: Some(312) };
        let Some(Event::Progress(back)) = Event::decode(&p.encode()) else { panic!("not progress") };
        assert_eq!(back.steps, vec!["Загрузка GE-Proton11-12".to_string(), "Распаковка GE".into()], "a tab in a step is a space");
        assert_eq!(back.bytes, Some(312));
        assert_eq!(Event::decode(&Progress::default().encode()), Some(Event::Progress(Progress::default())));
        assert_eq!(Event::decode(&Event::exited(-1)), Some(Event::Exited(-1)));
        assert_eq!(Event::decode("Z\tlater"), None, "a newer kind of line is skipped");
    }

    #[test]
    fn a_step_begins_once() {
        let mut p = Progress { steps: vec![], bytes: None };
        assert!(p.begin("Загрузка"));
        p.bytes = Some(5);
        assert!(!p.begin("Загрузка"), "the same step again changes nothing");
        assert_eq!(p.bytes, Some(5));
        assert!(p.begin("Распаковка"));
        assert_eq!(p.bytes, None, "a new step has downloaded nothing yet");
    }
}
