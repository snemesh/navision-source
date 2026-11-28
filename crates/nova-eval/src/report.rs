// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a run found: a row per sample (`results.jsonl`) and, for a
//! person, a summary per case (`summary.md`) beside an earlier run's.
//! A case needs a strict majority among its graded samples. Launch errors
//! are counted separately and can leave a case without a grade.

use crate::case::Kind;
use crate::run::Sample;
use std::{collections::BTreeMap, fmt::Write as _, io::Write as _, path::Path};

/// One case over its samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally {
    pub case: String,
    pub kind: Kind,
    pub passed: usize,
    pub failed: usize,
    pub errors: usize,
}

/// The verdict for a case or desk cell with these graded samples.
pub(crate) fn majority(passed: usize, failed: usize) -> Option<bool> {
    (passed != 0 || failed != 0).then_some(passed > failed)
}

impl Tally {
    /// Whether the case passes: more than half of its graded samples did.
    pub fn passes(&self) -> Option<bool> {
        majority(self.passed, self.failed)
    }

    fn rate(&self) -> String {
        match self.passed + self.failed {
            0 => "—".into(),
            graded => format!("{}/{graded}", self.passed),
        }
    }
}

/// The tallies of `samples`, by case, in the order cases first come.
pub fn tally(samples: &[Sample]) -> Vec<Tally> {
    let mut order: Vec<String> = Vec::new();
    let mut by: BTreeMap<String, Tally> = BTreeMap::new();
    for s in samples {
        let t = by.entry(s.case.clone()).or_insert_with(|| {
            order.push(s.case.clone());
            Tally { case: s.case.clone(), kind: s.kind, passed: 0, failed: 0, errors: 0 }
        });
        match (&s.error, s.pass) {
            (Some(_), _) => t.errors += 1,
            (None, true) => t.passed += 1,
            (None, false) => t.failed += 1,
        }
    }
    order.into_iter().filter_map(|c| by.remove(&c)).collect()
}

/// Whether a case of `samples` so far needs one more: the first two
/// disagree and no third was taken yet.
pub fn needs_another(samples: &[&Sample], wanted: usize) -> bool {
    let graded: Vec<bool> = samples.iter().filter(|s| s.error.is_none()).map(|s| s.pass).collect();
    samples.len() == wanted && wanted == 2 && graded.len() == 2 && graded[0] != graded[1]
}

/// `sample` added to `out/results.jsonl`.
pub fn append(out: &Path, sample: &Sample) -> Result<(), String> {
    let path = out.join("results.jsonl");
    let line = serde_json::to_string(sample).map_err(|e| e.to_string())?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    writeln!(file, "{line}").map_err(|e| format!("{}: {e}", path.display()))
}

/// The samples of an earlier run's `results.jsonl`.
pub fn read(path: &Path) -> Result<Vec<Sample>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).map_err(|e| format!("{}: {e}", path.display()))).collect()
}

pub(crate) fn empty_summary(title: &str) -> String {
    format!("# {title}\n\nНет образцов для оценки.\n")
}

/// The summary for a person: a line per case, the baseline beside it, and
/// what each failed sample got wrong.
pub fn summary(samples: &[Sample], baseline: Option<&[Sample]>, title: &str) -> String {
    if samples.is_empty() {
        return empty_summary(title);
    }
    let now = tally(samples);
    let before: BTreeMap<String, Tally> = baseline.map(tally).unwrap_or_default().into_iter().map(|t| (t.case.clone(), t)).collect();
    let mut out = format!("# {title}\n\n");
    let failing = now.iter().filter(|t| t.passes() != Some(true)).count();
    let errors: usize = now.iter().map(|t| t.errors).sum();
    let _ = writeln!(out, "Случаев: {}, не проходят: {failing}, ошибок запуска: {errors}.\n", now.len());
    let head = if baseline.is_some() { "| Случай | Вид | Сейчас | База |\n|---|---|---|---|" } else { "| Случай | Вид | Сейчас |\n|---|---|---|" };
    let _ = writeln!(out, "{head}");
    for t in &now {
        let mark = match t.passes() {
            Some(true) => "✓",
            Some(false) => "✗",
            None => "?",
        };
        let errs = if t.errors > 0 { format!(" (+{} ошибок)", t.errors) } else { String::new() };
        let mut row = format!("| {} | {:?} | {mark} {}{errs} |", t.case, t.kind, t.rate());
        if baseline.is_some() {
            let _ = write!(row, " {} |", before.get(&t.case).map_or_else(|| "—".to_string(), Tally::rate));
        }
        let _ = writeln!(out, "{row}");
    }
    let wrong: Vec<&Sample> = samples.iter().filter(|s| !s.pass).collect();
    if !wrong.is_empty() {
        let _ = writeln!(out, "\n## Что не так\n");
    }
    for s in wrong {
        let _ = writeln!(out, "### {} #{}\n", s.case, s.n);
        if let Some(err) = &s.error {
            let _ = writeln!(out, "Ошибка запуска: {err}\n");
        }
        for (i, t) in s.turns.iter().enumerate().filter(|(_, t)| !t.failures.is_empty()) {
            let calls: Vec<String> = t.heard.calls.iter().map(|c| format!("{} {}", c.tool, c.input)).collect();
            let _ = writeln!(out, "Ход {}: {}", i + 1, t.failures.join("; "));
            let _ = writeln!(out, "> {}\n", t.heard.text.trim().replace('\n', "\n> "));
            if !calls.is_empty() {
                let _ = writeln!(out, "Вызовы: `{}`\n", calls.join("`, `"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(case: &str, n: usize, pass: bool, error: Option<&str>) -> Sample {
        Sample { case: case.into(), kind: Kind::Bad, n, model: "haiku".into(), pass, error: error.map(String::from), turns: vec![], seconds: 1.0 }
    }

    #[test]
    fn a_case_fails_when_half_its_graded_samples_fail_and_errors_count_apart() {
        let t = tally(&[s("a", 1, true, None), s("a", 2, false, None), s("b", 1, true, None), s("b", 2, false, Some("429")), s("a", 3, true, None)]);
        assert_eq!(t[0], Tally { case: "a".into(), kind: Kind::Bad, passed: 2, failed: 1, errors: 0 });
        assert_eq!((t[0].passes(), t[1].passes(), t[1].errors), (Some(true), Some(true), 1));
        assert_eq!(tally(&[s("c", 1, true, None), s("c", 2, false, None)])[0].passes(), Some(false), "half failed");
        assert_eq!(tally(&[s("d", 1, false, Some("x"))])[0].passes(), None, "nothing graded");
    }

    #[test]
    fn two_samples_that_disagree_take_a_third() {
        let (yes, no) = (s("a", 1, true, None), s("a", 2, false, None));
        assert!(needs_another(&[&yes, &no], 2));
        assert!(!needs_another(&[&yes, &yes], 2));
        assert!(!needs_another(&[&yes, &no], 5), "a count asked for is kept");
    }

    #[test]
    fn the_summary_puts_the_baseline_beside_and_says_what_went_wrong() {
        let mut bad = s("a", 1, false, None);
        bad.turns.push(crate::run::TurnRow { said: "x".into(), heard: crate::agent::Heard { text: "Закрыла задачу.".into(), calls: vec![], error: None }, failures: vec!["called close_task {}".into()], follow: None });
        let text = summary(&[bad], Some(&[s("a", 1, true, None)]), "Диспетчер");
        assert!(text.contains("| a | Bad | ✗ 0/1 | 1/1 |"), "{text}");
        assert!(text.contains("Ход 1: called close_task {}") && text.contains("> Закрыла задачу."), "{text}");
    }
}
