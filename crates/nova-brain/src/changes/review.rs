// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Ревью» over «Изменения», as Claude Code's code review: the session's
//! agent is asked to review the branch's changes and to answer with its
//! findings in a block of its own (```` ```nova-review ````), a line each —
//! `path:line | bug|risk|nit | what is wrong and why`. The findings become
//! comments on their lines ([`super::notes`]) marked with how much they
//! matter: the person drops the ones they disagree with, adds their own,
//! and «Отправить агенту» has them fixed. The agent changes nothing while
//! it reviews: it is asked not to, and the request is the user's message
//! in the chat, as the pane's other requests are ([`crate::forge::ask`]).

use super::notes::Note;
use crate::forge::Asked;
use crate::words::forge as w;
use crate::BrainApp;

/// The info string of the findings' block.
pub const REVIEW: &str = "nova-review";
/// The most findings taken from one review: a list to read, not a lint run.
const MOST: usize = 50;

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// It is wrong: it fails, loses data, breaks a promise.
    Bug,
    /// It may go wrong: an edge, a race, a missing check.
    Risk,
    /// Worth a look, not a fault.
    Nit,
}

impl Severity {
    /// As the comment's head says it.
    pub fn word(self) -> &'static str {
        match self {
            Severity::Bug => w::found_bug(),
            Severity::Risk => w::found_risk(),
            Severity::Nit => w::found_nit(),
        }
    }

    /// The agent's word for it, in any of the window's languages.
    fn of(word: &str) -> Option<Severity> {
        match word.trim().trim_matches(['*', '`', '[', ']']).to_lowercase().as_str() {
            "bug" | "error" | "ошибка" | "помилка" | "chyba" | "high" | "critical" => Some(Severity::Bug),
            "risk" | "риск" | "ризик" | "riziko" | "medium" | "warning" => Some(Severity::Risk),
            "nit" | "minor" | "мелочь" | "дрібниця" | "drobnosť" | "low" | "info" => Some(Severity::Nit),
            _ => None,
        }
    }
}

/// Ask for a review of the branch over `base` (or of the folder's changes).
pub fn request(base: Option<&str>) -> String {
    let what = base.map_or_else(|| w::review_folder().to_string(), w::review_branch);
    w::review_request(&what, REVIEW)
}

/// The findings of a `nova-review` block, by file and line. A line that
/// does not read as one is left out; «none» (or nothing) is no findings.
pub fn findings(block: &str) -> Vec<Note> {
    let mut out: Vec<Note> = block.lines().filter_map(finding).take(MOST).collect();
    out.sort_by(|a, b| (a.path.as_str(), a.line).cmp(&(b.path.as_str(), b.line)));
    out.dedup_by(|a, b| a.path == b.path && a.line == b.line);
    out
}

/// `path:line | severity | text`; the severity may be left out.
fn finding(line: &str) -> Option<Note> {
    let line = line.trim().trim_start_matches(['-', '*', ' ']);
    let mut parts = line.splitn(3, '|').map(str::trim);
    let place = parts.next()?.trim_matches('`');
    let (path, number) = place.rsplit_once(':')?;
    let number = number.split(['-', '–']).next()?.trim().parse::<u32>().ok().filter(|n| *n > 0)?;
    let path = path.trim().trim_start_matches("./");
    if path.is_empty() || path.contains(char::is_whitespace) {
        return None;
    }
    let (found, text) = match (parts.next(), parts.next()) {
        (Some(sev), Some(text)) => (Severity::of(sev).unwrap_or(Severity::Risk), text),
        (Some(text), None) => (Severity::Risk, text),
        _ => return None,
    };
    let text = text.trim();
    (!text.is_empty()).then(|| Note { path: path.into(), line: number, quote: String::new(), text: text.into(), found: Some(found) })
}

impl BrainApp {
    /// «Ревью»: ask the shown session's agent to review its changes.
    pub fn review_ask(&mut self) {
        let base = self.forge.shown(self.current).and_then(|s| s.repo.base.clone());
        self.ask_agent(Asked::Review, request(base.as_deref()));
    }

    /// The agent was asked for a review and has not answered yet.
    pub fn reviewing(&self) -> bool {
        self.forge.asked(self.current) == Some(Asked::Review)
    }

    /// The review came: its findings join the comments on their lines (the
    /// last review's are replaced, the person's own stay). True when taken.
    pub(crate) fn take_review(&mut self) -> bool {
        if !self.reviewing() || self.working() {
            return false;
        }
        let Some(block) = self.asked_block(Asked::Review, REVIEW) else {
            // Stopped, failed or answered without the block: no findings come;
            // «Ревью» is free again, and a later block is not taken for this one.
            if self.asked_turn_ended(Asked::Review) {
                self.forge_answered();
                self.forge.note = Some(w::review_missing().into());
                return true;
            }
            return false;
        };
        self.forge_answered();
        let found = findings(&block);
        let said = w::review_found(found.len());
        self.forge.note = Some(said.clone());
        self.changes.notes.said = Some(said);
        if let Some(id) = self.current {
            self.changes.notes.keep_for(id);
        }
        self.changes.notes.found(found);
        // The first finding's file is the one shown, its diff in view.
        if let Some(path) = self.changes.notes.list.iter().find(|n| n.found.is_some()).map(|n| n.path.clone()) {
            self.select_change(&path);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_reads_as_findings_on_their_lines() {
        let block = "`src/limits.rs:66` | bug | Пустой список даёт None, шапка покажет «0%».\n\
                     - crates/a.rs:12-14 | nit | Имя `x` ничего не говорит\n\
                     src/b.rs:7 | Окно не проверено\n\
                     нет находок\n\
                     src/b.rs:0 | bug | нулевой строки нет\n\
                     src/limits.rs:66 | risk | повтор той же строки";
        let f = findings(block);
        let got: Vec<_> = f.iter().map(|n| (n.path.as_str(), n.line, n.found)).collect();
        assert_eq!(got, [("crates/a.rs", 12, Some(Severity::Nit)), ("src/b.rs", 7, Some(Severity::Risk)), ("src/limits.rs", 66, Some(Severity::Bug))]);
        assert!(f[2].text.starts_with("Пустой список"));
        assert!(findings("none").is_empty());
        assert!(request(Some("main")).contains(REVIEW));
    }

    #[test]
    fn a_review_stopped_without_its_block_frees_the_button() {
        use crate::{Entry, Event, Item};
        let chat = crate::NewChat { provider: crate::Provider::CLAUDE, model: None, autonomy: crate::Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-review.sock".into(), chat, std::sync::Arc::new(|| {}));
        a.current = Some(4);
        a.review_ask();
        assert!(a.reviewing());
        assert!(!a.take_review(), "nothing yet");
        let agent = |seq, event| Entry { seq, at: 0, item: Item::Agent { event } };
        a.transcript.push(agent(1, Event::TurnFinished { ok: false, error: Some("error_during_execution".into()) }));
        assert!(a.take_review());
        assert!(!a.reviewing(), "«Ревью» is free again");
        let late = format!("```{REVIEW}\na.rs:3 | bug | late\n```");
        a.transcript.push(agent(2, Event::Text { id: "t".into(), delta: late }));
        a.take_review();
        assert!(a.changes.notes.list.is_empty(), "a later block is not taken for the stopped review");
    }
}
