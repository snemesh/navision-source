// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Known bugs: what a repeating bug hunt is told before it looks, so it
//! does not bring back what is already filed as new. A run of a repeating
//! task whose words are about bugs ([`about_bugs`]) gets the issues of its
//! folder's GitHub repository — the open ones and the latest closed — as a
//! short list of numbers and titles, with the rule: a finding that is one
//! of them is «уже есть: #N», a closed one seen again is «регрессия #N»
//! ([`told`]). A local model answers one request at a time and reads every
//! word, so the list is numbers and titles only, bounded ([`OPEN_MAX`],
//! [`CLOSED_MAX`], [`TITLE_CHARS`]).
//!
//! Where the issues come from is behind [`IssueSource`]; [`Gh`] asks `gh`
//! in the task's folder with the GitHub the user chose for agents
//! ([`crate::github::Source`]). It may wait on the network: callers keep it
//! off threads that must answer (`nova-agentd`'s `hub/known.rs`).

use crate::words::hunt as w;
use crate::github;
use crate::run::{output_within, Waited};
use serde::Deserialize;
use std::{io, path::Path, time::Duration};

/// The most open issues listed: more than NovaOS has had open at once.
pub const OPEN_MAX: usize = 300;
/// The latest closed issues listed: fixed lately, so a hunt that sees one
/// again tells a regression rather than a new bug.
pub const CLOSED_MAX: usize = 60;
/// A title is cut to this many letters: enough to know the bug by.
pub const TITLE_CHARS: usize = 100;

/// How long one `gh issue list` may take. It is one request to GitHub's
/// API and answers in a second or two; one that has not answered in this
/// time means GitHub or the network is down, and the hunt then runs
/// without the list (told so) rather than waiting for it. `gh` is killed.
const WAIT: Duration = Duration::from_secs(30);

/// An issue of the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub number: u32,
    pub title: String,
    pub open: bool,
}

/// Gives the issues of the repository a folder is a checkout of.
pub trait IssueSource: Send + Sync {
    /// The open issues and the latest closed ones, or why there are none
    /// (in words for the model: «GitHub для агентов выключен»).
    fn issues(&self, dir: &Path) -> Result<Vec<Issue>, String>;
}

/// Whether a task's words are about bugs: a bug hunt, which the list of
/// known issues keeps from bringing back what is already filed.
pub fn about_bugs(prompt: &str) -> bool {
    let words = prompt.to_lowercase();
    ["баг", "bug", "chyb"].iter().any(|w| words.contains(w))
}

/// What a run of a bug hunt is told about the known issues, after its
/// task: the list and the rule, or that there is no list and why.
pub fn told(issues: Result<&[Issue], &str>) -> String {
    let issues = match issues {
        Ok(issues) if !issues.is_empty() => issues,
        Ok(_) => return w::no_issues().into(),
        Err(why) => return w::no_list(why),
    };
    let mut text = String::from(w::known_rule());
    for (open, head) in [(true, w::open_ones()), (false, w::closed_ones())] {
        let mut part = issues.iter().filter(|i| i.open == open).peekable();
        if part.peek().is_none() {
            continue;
        }
        text.push_str(head);
        for issue in part {
            text.push_str(&format!("\n#{} {}", issue.number, issue.title));
        }
    }
    text
}

#[derive(Deserialize)]
struct Listed {
    number: u32,
    #[serde(default)]
    title: String,
}

/// `gh issue list --json number,title`'s output as issues, at most `max`,
/// each title on one line and cut to [`TITLE_CHARS`].
pub fn parse(json: &[u8], open: bool, max: usize) -> Result<Vec<Issue>, String> {
    let listed: Vec<Listed> = serde_json::from_slice(json).map_err(|e| format!("gh answered what is not a list of issues: {e}"))?;
    Ok(listed.into_iter().take(max).map(|l| Issue { number: l.number, title: one_line(&l.title), open }).collect())
}

/// A title on one line, cut by letters (never inside one) to [`TITLE_CHARS`].
fn one_line(title: &str) -> String {
    let line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TITLE_CHARS {
        return line;
    }
    let mut cut: String = line.chars().take(TITLE_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// The issues as `gh` lists them, logged in as the user chose for agents.
pub struct Gh;

impl Gh {
    /// `gh issue list` in `dir`, of issues in `state`, at most `max`.
    fn list(dir: &Path, token: Option<&str>, state: &str, max: usize) -> Result<Vec<Issue>, String> {
        let mut gh = github::gh_in(dir, token, &["issue", "list", "--state", state, "--limit", &max.to_string(), "--json", "number,title"]);
        match output_within(&mut gh, WAIT) {
            Ok((true, out)) => parse(&out, state == "open", max),
            Ok((false, _)) => Err(w::gh_no_list().into()),
            Err(Waited::Spawn(e)) if e.kind() == io::ErrorKind::NotFound => Err(w::gh_missing().into()),
            Err(Waited::Spawn(e)) => Err(w::gh_failed(&e.to_string())),
            Err(Waited::TooLong) => Err(w::gh_silent(WAIT.as_secs())),
        }
    }
}

impl IssueSource for Gh {
    fn issues(&self, dir: &Path) -> Result<Vec<Issue>, String> {
        let token = github::for_gh()?;
        let mut issues = Gh::list(dir, token.as_deref(), "open", OPEN_MAX)?;
        // Closed ones help, but a hunt is not refused for want of them.
        match Gh::list(dir, token.as_deref(), "closed", CLOSED_MAX) {
            Ok(closed) => issues.extend(closed),
            Err(why) => tracing::info!(%why, "no closed issues for a bug hunt"),
        }
        Ok(issues)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(number: u32, title: &str, open: bool) -> Issue {
        Issue { number, title: title.into(), open }
    }

    #[test]
    fn a_task_about_bugs_is_known_by_its_words() {
        assert!(about_bugs("А ты можешь найти баги у нас в системе?"));
        assert!(about_bugs("Ты — фоновый охотник за багами NovaOS."));
        assert!(about_bugs("Hunt for BUGS in the compositor"));
        assert!(!about_bugs("Проверь почту и напиши сводку"));
    }

    #[test]
    fn gh_output_becomes_issues_on_one_line_cut_by_letters() {
        let json = r#"[{"number":712,"title":"Dock: пункт\n  исчезает","url":"x"},{"number":704,"title":"sandbox"}]"#.as_bytes();
        assert_eq!(parse(json, true, 10).unwrap(), [issue(712, "Dock: пункт исчезает", true), issue(704, "sandbox", true)]);
        assert_eq!(parse(json, false, 1).unwrap().len(), 1, "no more than asked for");
        assert!(parse(b"not json", true, 10).is_err());
        let long = "ж".repeat(TITLE_CHARS + 20);
        let cut = one_line(&long);
        assert_eq!(cut.chars().count(), TITLE_CHARS);
        assert!(cut.ends_with('…'), "multi-byte letters are cut whole: {cut}");
    }

    #[test]
    fn a_hunt_is_told_the_known_issues_and_what_to_do_with_a_duplicate() {
        let issues = [issue(612, "Pin label", true), issue(613, "Tray", true), issue(621, "a11y pin", false)];
        let text = told(Ok(&issues));
        assert!(text.contains("уже есть: #N") && text.contains("регрессия #N"), "{text}");
        let open = text.find("Открытые:").unwrap();
        let closed = text.find("Закрыты недавно").unwrap();
        assert!(open < text.find("#612 Pin label").unwrap() && text.find("#613 Tray").unwrap() < closed);
        assert!(closed < text.find("#621 a11y pin").unwrap());
        assert!(!told(Ok(&issues[..2])).contains("Закрыты"), "no heading without issues under it");
        assert!(told(Ok(&[])).contains("нет ни открытых"));
        let none = told(Err("GitHub для агентов выключен"));
        assert!(none.contains("выключен") && none.contains("gh issue list"), "{none}");
    }
}
