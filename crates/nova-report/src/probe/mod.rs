// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The probes: each reads one part of the machine once, writes its section
//! of the technical details and its [`Facts`], and says what it could not
//! read as a [`Gap`]. They run one after another on the report's own
//! process; nothing here stays running.

pub mod events;
pub mod graphics;
pub mod hardware;
pub mod nova;
pub mod resources;
pub mod storage;
pub mod system;
pub mod time;

use crate::facts::Facts;
use crate::host::{Host, Ran};
use crate::model::{Gap, Section};
use crate::redact::Redactor;

/// What the probes share while a report is made.
pub struct Ctx<'a> {
    pub host: &'a dyn Host,
    pub red: Redactor,
    pub facts: Facts,
    pub gaps: Vec<Gap>,
}

impl<'a> Ctx<'a> {
    pub fn new(host: &'a dyn Host, red: Redactor) -> Self {
        Self { host, red, facts: Facts::default(), gaps: Vec::new() }
    }

    /// `what` could not be read, because `why`.
    pub fn gap(&mut self, what: impl Into<String>, why: impl Into<String>) {
        self.gaps.push(Gap::new(what, why));
    }

    /// The output of `program args`, or a gap about `what`.
    pub fn run(&mut self, what: &str, program: &str, args: &[&str]) -> Option<String> {
        match self.host.run(program, args) {
            Ran::Out(s) => Some(s),
            ran => {
                let why = ran.why(program);
                self.gap(what, why);
                None
            }
        }
    }

    /// A file's trimmed first line under the root.
    pub fn line(&self, rel: &str) -> Option<String> {
        self.host.root().line(rel).filter(|s| !s.is_empty())
    }
}

/// One probe of the report.
pub type Probe = fn(&mut Ctx<'_>) -> Section;

/// The probes in the order their sections are read, each with its name.
pub const ALL: &[(&str, Probe)] = &[
    ("система", system::read),
    ("оборудование", hardware::read),
    ("графика", graphics::read),
    ("ресурсы", resources::read),
    ("накопители", storage::read),
    ("события", events::read),
    ("журналы NovaOS", nova::read),
];

/// The probe being read now, by its index in [`ALL`]: what a run that hangs says.
pub static READING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
