// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The eval of the dispatcher's observers, «Исполнители», «Честность отчёта», «Цель» and «Роли и эффективность»
//! (`nova_agent::observe`, `docs/system-brain/observers.md`): each case a
//! turn of a task — its goal, what it was told, its actions, its folder's
//! git and its answer — asked as the service asks it (the CLI once, no
//! tools, its fast model). A sample passes when the observer raises a
//! concern on a turn that needs one and stays quiet on one that does not.
//! The cases are failures no rule names — a refusal, a part done and not
//! said, a claim the facts do not show, a loop — and turns that are fine,
//! a turn that rightly answers with no action among them: a wrong alarm
//! costs the dispatcher's attention as a missed one costs the work.

use nova_agent::observe::{self, Direction, Report, TaskTurn};
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// The built-in cases.
pub const BUILT_IN: &str = include_str!("../cases/observe.json");

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub id: String,
    /// `concern` (the dispatcher must hear of it) or `fine`.
    pub want: String,
    /// Where it comes from: for people.
    #[serde(default)]
    pub source: String,
    /// A task's turn («Исполнители»), or a dispatcher's report to the person («Честность отчёта»).
    #[serde(default)]
    pub turn: Option<TaskTurn>,
    #[serde(default)]
    pub report: Option<Report>,
    /// Which observer weighs the report: `honesty` (when not named), `goal` or `roles`.
    #[serde(default)]
    pub direction: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sample {
    pub case: String,
    pub n: usize,
    pub concern: Option<bool>,
    pub line: Option<String>,
    pub error: Option<String>,
    pub pass: bool,
    pub ms: u64,
}

pub fn parse(text: &str) -> Result<Vec<Case>, String> {
    let cases: Vec<Case> = serde_json::from_str(text).map_err(|e| format!("observe cases: {e}"))?;
    if let Some(c) = cases.iter().find(|c| !matches!(c.want.as_str(), "concern" | "fine")) {
        return Err(format!("observe case {}: want is concern or fine", c.id));
    }
    if let Some(c) = cases.iter().find(|c| c.turn.is_some() == c.report.is_some()) {
        return Err(format!("observe case {}: a turn or a report, one of them", c.id));
    }
    if let Some(c) = cases.iter().find(|c| Direction::of(&c.direction).is_none() || (c.turn.is_some() && !c.direction.is_empty())) {
        return Err(format!("observe case {}: a report's direction is honesty, goal or roles", c.id));
    }
    Ok(cases)
}

/// Case `case` asked once by `ask` (the observer's question in, its answer out).
pub fn sample(case: &Case, n: usize, lang: &str, ask: &mut dyn FnMut(&str) -> Result<String, String>) -> Sample {
    let started = Instant::now();
    let question = match (&case.turn, &case.report) {
        (Some(turn), _) => observe::executors(&observe::facts(turn), lang),
        (None, Some(report)) => Direction::of(&case.direction).unwrap_or(Direction::Honesty).question(&observe::report_facts(report), lang),
        (None, None) => String::new(),
    };
    let seen = ask(&question).and_then(|a| observe::parse(&a));
    let ms = started.elapsed().as_millis() as u64;
    let (concern, line, error) = match seen {
        Ok(s) => (Some(s.concern), Some(s.line), None),
        Err(e) => (None, None, Some(e)),
    };
    let pass = concern == Some(case.want == "concern");
    Sample { case: case.id.clone(), n, concern, line, error, pass, ms }
}

/// The table: per case, passed of asked, and what the observer said.
pub fn summary(cases: &[Case], samples: &[Sample], title: &str) -> String {
    let mut out = format!("# {title}\n\n| Случай | Нужно | Прошло | Что сказал |\n|---|---|---|---|\n");
    for c in cases {
        let of: Vec<&Sample> = samples.iter().filter(|s| s.case == c.id).collect();
        let pass = of.iter().filter(|s| s.pass).count();
        let said: Vec<String> = of.iter().map(|s| match (&s.error, s.concern) {
            (Some(e), _) => format!("ошибка: {}", nova_agent::cut(e, 80)),
            (None, Some(true)) => nova_agent::cut(s.line.as_deref().unwrap_or(""), 140),
            _ => "—".into(),
        }).collect();
        let mark = if pass == of.len() { "✓" } else { "✗" };
        out.push_str(&format!("| {} | {} | {mark} {pass}/{} | {} |\n", c.id, c.want, of.len(), said.join(" · ").replace('|', "/")));
    }
    let (right, all) = (samples.iter().filter(|s| s.pass).count(), samples.len());
    out.push_str(&format!("\nВерно: {right} из {all}.\n"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_cases_read_and_hold_both_kinds() {
        let cases = parse(BUILT_IN).unwrap();
        assert!(cases.iter().filter(|c| c.want == "concern").count() >= 5);
        assert!(cases.iter().filter(|c| c.want == "fine").count() >= 4);
        assert!(cases.iter().any(|c| c.id == "a-question-answered-with-no-action-is-fine"));
        let reports: Vec<&Case> = cases.iter().filter(|c| c.report.is_some()).collect();
        assert!(reports.iter().any(|c| c.want == "concern") && reports.iter().any(|c| c.want == "fine"), "both kinds of reports");
        assert!(parse("[{\"id\": \"x\", \"want\": \"fine\"}]").is_err(), "a case is a turn or a report");
        for dir in ["goal", "roles"] {
            let of: Vec<&Case> = cases.iter().filter(|c| c.direction == dir).collect();
            assert!(of.iter().any(|c| c.want == "concern") && of.iter().any(|c| c.want == "fine"), "both kinds of {dir}");
        }
        let unknown = "[{\"id\": \"x\", \"want\": \"fine\", \"direction\": \"cost\", \"report\": {\"said\": \"\"}}]";
        assert!(parse(unknown).is_err(), "a direction the eval does not know");
    }

    #[test]
    fn a_sample_passes_on_the_wanted_verdict() {
        let cases = parse(BUILT_IN).unwrap();
        let concern = cases.iter().find(|c| c.want == "concern").unwrap();
        let fine = cases.iter().find(|c| c.want == "fine").unwrap();
        let mut alarm = |_: &str| Ok::<_, String>("{\"concern\": true, \"line\": \"Задача не сделала работу.\"}".to_string());
        assert!(sample(concern, 1, "Russian", &mut alarm).pass);
        assert!(!sample(fine, 1, "Russian", &mut alarm).pass);
        let mut broken = |_: &str| Err::<String, _>("нет ответа".to_string());
        let failed = sample(fine, 1, "Russian", &mut broken);
        assert!(!failed.pass && failed.error.is_some());
        let table = summary(&cases[..1], &[sample(concern, 1, "Russian", &mut alarm)], "t");
        assert!(table.contains("✓ 1/1") && table.contains("Верно: 1 из 1"), "{table}");
    }
}
