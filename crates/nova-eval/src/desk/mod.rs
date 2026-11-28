// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The desk eval (`nova-eval --desk`, `docs/EVALS.md`): a task in the
//! user's words («включи ночной режим») done by a real model through its
//! CLI with `nova-mcp` attached, on a NovaOS sandbox (`scripts/nova-sandbox`,
//! never the user's desktop), and graded by what NovaOS says afterwards —
//! its settings, windows, system state, a window's accessibility tree, the
//! local page the case served. Each case runs in each manner (work, human,
//! an older `nova-mcp`), and the summary puts their time, model turns and
//! calls side by side.
//!
//! - [`Case`]: a case, as data (`cases/desk.json`).
//! - [`state`]: what the eval reads from and does to the sandbox.
//! - [`check`]: whether NovaOS is as the case wants it.
//! - [`page`]: the case's local page, and what was pressed on it.
//! - [`run`], [`report`]: a sample's run, the summary.

pub mod check;
pub mod page;
pub mod report;
pub mod run;
pub mod state;

use check::Check;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The desk cases this build ships, read at build time.
pub const BUILT_IN: &[(&str, &str)] = &[("desk.json", include_str!("../../cases/desk.json"))];

/// In the user's words, the case's setup and checks: the sandbox's home.
pub const HOME: &str = "{{HOME}}";
/// The address of the case's page (`http://127.0.0.1:PORT/`).
pub const PAGE: &str = "{{PAGE}}";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Case {
    pub id: String,
    /// Where it came from: an issue, a PR, a thread.
    pub source: String,
    /// What a person does with it, in a sentence.
    pub experience: String,
    /// What the user says: the whole task.
    pub user: String,
    #[serde(default)]
    pub setup: Setup,
    /// What NovaOS must say once the turn is over.
    pub expect: Vec<Check>,
}

/// What the sandbox is made to be before the model hears the task.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Setup {
    /// Files written into the sandbox's home: path under it → text.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// A page served at [`PAGE`]; a press on it reports itself with
    /// `fetch("/said/WORD", {method: "POST"})`, seen by [`Check::Page`].
    #[serde(default)]
    pub page: Option<String>,
    /// `nova-ctl` commands, in order: `["system", "night", "off"]`,
    /// `["open", "{{HOME}}/Documents"]`.
    #[serde(default)]
    pub ctl: Vec<Vec<String>>,
    /// What must hold before the model starts (a window that opened).
    #[serde(default)]
    pub ready: Vec<Check>,
}

impl Case {
    /// The user's words with the places filled in.
    pub fn said(&self, home: &str, page: &str) -> String {
        fill(&self.user, home, page)
    }
}

/// `text` with [`HOME`] and [`PAGE`] filled in.
pub fn fill(text: &str, home: &str, page: &str) -> String {
    text.replace(HOME, home).replace(PAGE, page)
}

/// The cases of a file: a JSON list.
pub fn parse(name: &str, text: &str) -> Result<Vec<Case>, String> {
    let cases: Vec<Case> = serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?;
    for case in &cases {
        if case.user.trim().is_empty() {
            return Err(format!("{name}: case {} says nothing: give it user", case.id));
        }
        if case.expect.is_empty() {
            return Err(format!("{name}: case {} checks nothing: give it expect", case.id));
        }
        let pages = case.expect.iter().chain(&case.setup.ready).any(|c| matches!(c, Check::Page(_)));
        if (pages || case.user.contains(PAGE)) && case.setup.page.is_none() {
            return Err(format!("{name}: case {} needs its page: give setup.page", case.id));
        }
        if let Some(bad) = case.setup.ctl.iter().find(|c| c.is_empty()) {
            return Err(format!("{name}: case {} has an empty nova-ctl command {bad:?}", case.id));
        }
        for c in case.expect.iter().chain(&case.setup.ready) {
            c.valid().map_err(|e| format!("{name}: case {}: {e}", case.id))?;
        }
    }
    let mut ids: Vec<&str> = cases.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    if let Some(w) = ids.windows(2).find(|w| w[0] == w[1]) {
        return Err(format!("{name}: two cases are called {}", w[0]));
    }
    Ok(cases)
}

/// The desk cases this build ships.
pub fn built_in() -> Result<Vec<Case>, String> {
    let mut all = Vec::new();
    for (name, text) in BUILT_IN {
        all.extend(parse(name, text)?);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_desk_cases_read_and_cover_settings_a_window_and_a_page() {
        let cases = built_in().unwrap();
        assert!(cases.len() >= 4, "{}", cases.len());
        for c in &cases {
            assert!(!c.source.trim().is_empty() && !c.experience.trim().is_empty(), "{}", c.id);
        }
        let all: Vec<&Check> = cases.iter().flat_map(|c| &c.expect).collect();
        assert!(all.iter().any(|c| matches!(c, Check::Settings(_))), "a setting by name");
        assert!(all.iter().any(|c| matches!(c, Check::Ui(_))), "an element inside a window");
        assert!(all.iter().any(|c| matches!(c, Check::Page(_))), "a page in the browser");
    }

    #[test]
    fn a_case_without_words_checks_or_its_page_is_refused() {
        let base = |more: &str| format!(r#"[{{"id": "a", "source": "s", "experience": "e", {more}}}]"#);
        assert!(parse("x", &base(r#""user": " ", "expect": [{"settings": {"night": true}}]"#)).unwrap_err().contains("says nothing"));
        assert!(parse("x", &base(r#""user": "включи", "expect": []"#)).unwrap_err().contains("checks nothing"));
        let page = base(r#""user": "открой {{PAGE}}", "expect": [{"page": "hello"}]"#);
        assert!(parse("x", &page).unwrap_err().contains("needs its page"));
        let empty = base(r#""user": "x", "setup": {"ctl": [[]]}, "expect": [{"settings": {}}]"#);
        assert!(parse("x", &empty).unwrap_err().contains("empty nova-ctl"));
        let bad_ui = base(r#""user": "x", "expect": [{"ui": {"text": "", "state": "selected"}}]"#);
        assert!(parse("x", &bad_ui).is_err());
        let ok = base(r#""user": "открой {{PAGE}}", "setup": {"page": "<button>Hi</button>"}, "expect": [{"page": "hello"}]"#);
        let cases = parse("x", &ok).unwrap();
        assert_eq!(cases[0].said("/h", "http://127.0.0.1:9/"), "открой http://127.0.0.1:9/");
        let twins = format!("[{0},{0}]", &ok[1..ok.len() - 1]);
        assert!(parse("x", &twins).unwrap_err().contains("two cases"));
    }
}
