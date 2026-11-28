// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The check of a skill or a plugin before it is installed: a package is a
//! folder on disk (staged, not yet where Claude Code loads it from), and
//! each [`Checker`] reads it and says what it found. [`vet`] runs them and
//! gives a [`Report`]: the findings, each with its file and line, and a
//! [`Verdict`] — «Безопасно», «Есть вопросы» or «Опасно».
//!
//! Checkers are adapters behind one trait, so one can be replaced or added
//! (a rule set, a prompt-injection reader, an outside scanner, a model) and
//! callers never change. All of it blocks (disk, processes): run it on a
//! thread of its own, never on a window's.

pub mod files;
pub mod inject;
pub mod ledger;
pub mod needs;
pub mod model;
pub mod outside;
pub mod rules;
mod scan;
pub mod stop;
mod words;

pub use stop::Stop;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What is checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    /// Its folder: a skill's (with `SKILL.md`), a plugin's (with
    /// `.claude-plugin/plugin.json`), or a marketplace entry's.
    pub root: PathBuf,
    pub kind: Kind,
    /// Its name, as the user will see it and must type to confirm a
    /// dangerous one.
    pub name: String,
    /// Where it came from (an address, a marketplace, a path): told in the
    /// report, and whether it is somebody else's.
    pub origin: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Skill,
    Plugin,
}

/// How bad one finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Severity {
    /// Worth knowing (a script is there at all).
    Note,
    /// Worth asking about before it is installed.
    Question,
    /// Harm: not installed without the user typing its name.
    Danger,
}

/// One thing a checker found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// The checker's rule, as a short stable id (`net.pipe-to-shell`).
    pub rule: String,
    pub severity: Severity,
    /// The file, relative to the package's root.
    pub file: PathBuf,
    /// Its line, from 1; none for a finding about the whole file.
    pub line: Option<u32>,
    /// The text that was found, cut to a line.
    pub excerpt: String,
    /// Why it matters, in the user's language.
    pub why: String,
}

/// The whole of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verdict {
    Safe,
    Questions,
    Danger,
}

/// What one checker did: ran, or was skipped and why (an outside scanner
/// that is not installed, a model that could not be reached).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    pub checker: String,
    pub skipped: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub verdict: Verdict,
    /// Worst first.
    pub findings: Vec<Finding>,
    pub ran: Vec<Ran>,
}

impl Report {
    /// The verdict the findings make: any danger is «Опасно», any question
    /// «Есть вопросы», notes alone are safe.
    pub fn of(mut findings: Vec<Finding>, ran: Vec<Ran>) -> Report {
        findings.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| a.file.cmp(&b.file)).then(a.line.cmp(&b.line)));
        let verdict = match findings.first().map(|f| f.severity) {
            Some(Severity::Danger) => Verdict::Danger,
            Some(Severity::Question) => Verdict::Questions,
            _ => Verdict::Safe,
        };
        Report { verdict, findings, ran }
    }

    /// This report with what more checkers found (a model's reading after
    /// the quick checks): the verdict made anew from all of it.
    pub fn with(self, findings: Vec<Finding>, ran: Vec<Ran>) -> Report {
        let mut all = self.findings;
        all.extend(findings);
        let mut done = self.ran;
        done.extend(ran);
        Report::of(all, done)
    }
}

/// One way of checking a package.
pub trait Checker: Send + Sync {
    /// Its name in the report.
    fn name(&self) -> &'static str;
    /// What it found; `Err`: it could not check (said in the report as skipped).
    fn check(&self, package: &Package) -> Result<Vec<Finding>, String>;
}

/// Run `checkers` over `package`, one after another.
pub fn vet(package: &Package, checkers: &[Box<dyn Checker>]) -> Report {
    let mut findings = Vec::new();
    let mut ran = Vec::new();
    for c in checkers {
        match c.check(package) {
            Ok(found) => {
                findings.extend(found);
                ran.push(Ran { checker: c.name().into(), skipped: None });
            }
            Err(why) => ran.push(Ran { checker: c.name().into(), skipped: Some(why) }),
        }
    }
    Report::of(findings, ran)
}

/// The checkers that need nothing but the disk: they run at once, with no
/// network. The slower ones (a model's reading) come as their own step.
pub fn offline() -> Vec<Box<dyn Checker>> {
    offline_with(Stop::new())
}

/// [`offline`], with the outside scanners they run called off by `stop`:
/// the static rules ([`rules`]), the prompt-injection reader ([`inject`]),
/// Claude Code's plugin validation and, when it is installed, Cisco's
/// skill-scanner ([`outside`]). One the user never installed is not a gap
/// of this check: it is not in the list, not a «skipped» on every card.
pub fn offline_with(stop: Stop) -> Vec<Box<dyn Checker>> {
    let mut out: Vec<Box<dyn Checker>> =
        vec![Box::new(rules::Rules), Box::new(inject::Inject), Box::new(outside::validate::Validate { stop: stop.clone() })];
    if outside::cisco::installed() {
        out.push(Box::new(outside::cisco::Cisco { stop }));
    }
    out
}

/// The model's reading ([`model()`](fn@model)): the service model Settings chose,
/// called off by `stop`. It reads the settings: build it off a window's thread.
pub fn model(stop: Stop) -> Box<dyn Checker> {
    Box::new(model::Model::chosen(stop))
}

/// A file of `package`, relative to its root (for a [`Finding`]).
pub fn relative(package: &Package, file: &Path) -> PathBuf {
    file.strip_prefix(&package.root).map(Path::to_path_buf).unwrap_or_else(|_| file.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scanner the user never installed is no gap of every check (seen
    /// live 2026-11-13: «Cisco skill-scanner не установлен» on each card).
    #[test]
    fn an_outside_scanner_not_installed_is_not_in_the_list() {
        let names: Vec<&str> = offline().iter().map(|c| c.name()).collect();
        assert!(names.contains(&"rules") && names.contains(&"inject"), "{names:?}");
        assert_eq!(names.contains(&"cisco skill-scanner"), outside::cisco::installed(), "{names:?}");
    }

    struct Says(Severity);
    impl Checker for Says {
        fn name(&self) -> &'static str {
            "says"
        }
        fn check(&self, _: &Package) -> Result<Vec<Finding>, String> {
            Ok(vec![Finding { rule: "r".into(), severity: self.0, file: "SKILL.md".into(), line: Some(1), excerpt: String::new(), why: String::new() }])
        }
    }

    #[test]
    fn the_worst_finding_makes_the_verdict() {
        let p = Package { root: "/p".into(), kind: Kind::Skill, name: "x".into(), origin: "/p".into() };
        let checkers: Vec<Box<dyn Checker>> = vec![Box::new(Says(Severity::Note)), Box::new(Says(Severity::Danger))];
        let r = vet(&p, &checkers);
        assert_eq!(r.verdict, Verdict::Danger);
        assert_eq!(r.findings[0].severity, Severity::Danger);
        assert_eq!(vet(&p, &[Box::new(Says(Severity::Note)) as Box<dyn Checker>]).verdict, Verdict::Safe);
    }
}
