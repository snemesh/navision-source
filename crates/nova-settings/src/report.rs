// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → О системе: what runs here — Navision's build, this computer,
//! how updates come ([`About`]) — and, step by step, a report of the
//! hardware, drivers, resources and recent errors, made when asked
//! (`nova-report`, a program of its own), saved as one Markdown file the
//! user sends themselves, and a ready form for an issue on GitHub that they
//! publish themselves.

use serde::{Deserialize, Serialize};

/// The public repository of NovaOS's builds, where anyone who runs them
/// may file an issue (the source's own repository is private).
pub const REPO: &str = "snemesh/navision";
/// Another repository for the issue form, `owner/name` (a fork, a test copy).
pub const REPO_ENV: &str = "NOVA_REPORT_REPO";

/// The repository the issue form is for: [`REPO_ENV`] when it names one, else [`REPO`].
pub fn repo() -> String {
    std::env::var(REPO_ENV).ok().filter(|r| r.split('/').count() == 2 && !r.contains(char::is_whitespace)).unwrap_or_else(|| REPO.to_string())
}

/// A line of the summary.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportLine {
    pub text: String,
    pub sure: Sure,
}

/// How sure a line of the summary is: read on the machine (a fact), what
/// the facts point to (likely), or only worth knowing (a note).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sure {
    #[default]
    Fact,
    Likely,
    Note,
}

/// A report made: what `nova-report --json` prints as its last line, and
/// what the page shows of it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportDone {
    /// The file: absolute as the program prints it, with `~` in the page's model.
    pub path: String,
    /// When it was made, on the local clock.
    pub made: String,
    /// «Найдено: 2 факта, 1 вероятная причина; не проверено: 3 пункта».
    pub headline: String,
    pub lines: Vec<ReportLine>,
    /// Points not checked.
    pub gaps: usize,
    /// GitHub's form for a new issue with the title and summary filled in.
    pub issue_url: String,
}

/// The check at login (`nova-report --gpu-check --json`): what is wrong
/// with the graphics driver that `scripts/install-gpu` puts right. Empty
/// `key`: nothing is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuOffer {
    /// The problem changes, the key does: «nvidia-driver+sleep».
    pub key: String,
    /// The person did not turn this key down: show the offer.
    pub ask: bool,
    /// «NovaOS рисует процессором».
    pub problem: String,
    /// What «Починить» does, each in a few words.
    pub does: Vec<String>,
    /// A reboot is needed after it.
    pub reboot: bool,
}

/// Where making a report is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ReportState {
    #[default]
    Idle,
    /// Being made; `issue`: the form opens when it is.
    Making { issue: bool },
    Done(ReportDone),
    /// It could not be made: why, in words.
    Failed(String),
}

/// What runs here, as the top of О системе says it: read once a session
/// (the build cannot change under a running compositor), on a thread.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    /// Read: until then the rows say «Проверяю…».
    pub known: bool,
    /// «Сборка 0b8c13a4 от 15.11.2026»; a build from the working folder says «dev».
    pub build: String,
    /// The compositor runs from the working folder, not the installed release.
    pub dev: bool,
    /// «Ubuntu 26.04.1 LTS».
    pub os: String,
    /// «build-node · AMD Ryzen 9 9900X · 64 ГБ · AMD Radeon Graphics».
    pub computer: String,
    /// When the release now installed came: «сегодня, 13:14»; empty: none is installed.
    pub installed: String,
    /// A newer release is installed than the one running: it waits for a restart.
    pub waiting: bool,
    /// Where reports are saved, as shown (`~/Documents`).
    pub folder: String,
}

/// What О системе shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportModel {
    pub about: About,
    pub state: ReportState,
    /// `owner/name` of the repository the issue form is for.
    pub repo: String,
    /// The folder reports are saved to, as shown (`~/Documents`).
    pub folder: String,
}

/// What its buttons do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportAction {
    /// «Сформировать Markdown»: make a report and save it.
    Make,
    /// «Создать issue»: make one if none is, then open GitHub's form for it
    /// and Files at its file to attach.
    Issue,
    /// Files at the report's file.
    Show,
    /// The report opened to read.
    Open,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_program_prints_reads_back_and_older_lines_too() {
        let done = ReportDone { path: "/home/u/Documents/r.md".into(), headline: "Найдено".into(), lines: vec![ReportLine { sure: Sure::Likely, text: "x".into() }], ..Default::default() };
        let wire = serde_json::to_string(&done).unwrap();
        assert_eq!(serde_json::from_str::<ReportDone>(&wire).unwrap(), done);
        let old: ReportDone = serde_json::from_str(r#"{"path":"/r.md"}"#).unwrap();
        assert_eq!(old.path, "/r.md");
        let m = ReportModel { state: ReportState::Making { issue: true }, ..Default::default() };
        assert_eq!(serde_json::from_str::<ReportModel>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
    }
}
