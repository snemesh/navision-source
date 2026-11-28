// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a desk run found: a row per sample (`results.jsonl`) and, for a
//! person, `summary.md`: each case in each manner side by side — passed,
//! time, the model's turns and calls — the manners' totals, the calls each
//! made, and what went wrong.

use super::run::Sample;
use crate::report::{empty_summary, majority};
use std::{collections::{HashMap, HashSet}, fmt::Write as _, io::Write as _, path::Path};

/// A case in a manner, over its samples.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cell {
    pub passed: usize,
    pub failed: usize,
    pub errors: usize,
    /// Medians over the samples that ran to the end (passed or failed).
    pub seconds: Option<f64>,
    pub turns: Option<f64>,
    pub calls: Option<f64>,
    pub output: Option<f64>,
}

impl Cell {
    pub fn of(samples: &[&Sample]) -> Cell {
        let ran: Vec<&&Sample> = samples.iter().filter(|s| s.error.is_none()).collect();
        let median_of = |f: &dyn Fn(&Sample) -> Option<f64>| median(ran.iter().filter_map(|s| f(s)).collect());
        Cell {
            passed: ran.iter().filter(|s| s.pass).count(),
            failed: ran.iter().filter(|s| !s.pass).count(),
            errors: samples.len() - ran.len(),
            seconds: median_of(&|s| Some(s.seconds)),
            turns: median_of(&|s| s.steps.map(|t| t.turns as f64)),
            calls: median_of(&|s| Some(s.calls.len() as f64)),
            output: median_of(&|s| s.steps.map(|t| t.output as f64)),
        }
    }

    fn passes(&self) -> Option<bool> {
        majority(self.passed, self.failed)
    }

    fn line(&self) -> String {
        let graded = self.passed + self.failed;
        let mark = match self.passes() {
            Some(true) => "✓",
            Some(false) => "✗",
            None => "?",
        };
        let mut out = format!("{mark} {}/{graded}", self.passed);
        if let Some(s) = self.seconds {
            let _ = write!(out, " · {s:.1} с");
        }
        if let Some(t) = self.turns {
            let _ = write!(out, " · {} ход.", num(t));
        }
        if let Some(c) = self.calls {
            let _ = write!(out, " · {} выз.", num(c));
        }
        if self.errors > 0 {
            let _ = write!(out, " (+{} ошибок)", self.errors);
        }
        out
    }
}

fn num(x: f64) -> String {
    match x.fract() == 0.0 {
        true => format!("{x:.0}"),
        false => format!("{x:.1}"),
    }
}

pub fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let mid = v.len() / 2;
    Some(match v.len() % 2 {
        0 => (v[mid - 1] + v[mid]) / 2.0,
        _ => v[mid],
    })
}

/// `sample` added to `out/results.jsonl`.
pub fn append(out: &Path, sample: &Sample) -> Result<(), String> {
    let path = out.join("results.jsonl");
    let line = serde_json::to_string(sample).map_err(|e| e.to_string())?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    writeln!(file, "{line}").map_err(|e| format!("{}: {e}", path.display()))
}

/// The samples of a run's `results.jsonl`.
pub fn read(path: &Path) -> Result<Vec<Sample>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).map_err(|e| format!("{}: {e}", path.display()))).collect()
}

/// In the order they first come.
fn order<'a>(samples: &'a [Sample], key: impl Fn(&'a Sample) -> &'a str) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    samples.iter().map(key).filter(|value| seen.insert(*value)).collect()
}

struct Table<'a> {
    cases: Vec<&'a str>,
    manners: Vec<&'a str>,
    cells: HashMap<(&'a str, &'a str), (Cell, &'a Sample)>,
}

impl<'a> Table<'a> {
    fn new(samples: &'a [Sample]) -> Self {
        let mut groups: HashMap<_, Vec<_>> = HashMap::new();
        for s in samples {
            groups.entry((s.case.as_str(), s.manner.as_str())).or_default().push(s);
        }
        let cells = groups.into_iter().map(|(pair, rows)| (pair, (Cell::of(&rows), rows[0]))).collect();
        Self { cases: order(samples, |s| &s.case), manners: order(samples, |s| &s.manner), cells }
    }

    fn passes(&self) -> bool {
        !self.cells.is_empty()
            && self.cases.len().checked_mul(self.manners.len()) == Some(self.cells.len())
            && self.cells.values().all(|(cell, _)| cell.passes() == Some(true))
    }
}

/// Every displayed case must have a graded majority in every displayed manner.
pub fn all_pass(samples: &[Sample]) -> bool {
    Table::new(samples).passes()
}

/// The summary for a person.
pub fn summary(samples: &[Sample], title: &str) -> String {
    render(samples, title, &Table::new(samples))
}

/// The report and its exit verdict use the same cells.
pub fn summary_and_verdict(samples: &[Sample], title: &str) -> (String, bool) {
    let table = Table::new(samples);
    (render(samples, title, &table), table.passes())
}

fn render<'a>(samples: &[Sample], title: &str, table: &Table<'a>) -> String {
    if samples.is_empty() {
        return empty_summary(title);
    }
    let (cases, manners) = (&table.cases, &table.manners);
    let missing = Cell::default();
    let cell = |case: &'a str, manner: &'a str| table.cells.get(&(case, manner)).map_or(&missing, |(c, _)| c);
    let mut out = format!("# {title}\n\n");
    let _ = writeln!(
        out,
        "Случаев: {}, манеры: {}. В клетке: прошло из оценённых · время от слов пользователя до конца ответа · ходы модели \
         (её ответы, каждый со своими вызовами) · вызовы инструментов — медианы по сэмплам.\n",
        cases.len(),
        manners.join(", ")
    );
    let _ = writeln!(out, "| Случай | {} |\n|---|{}", manners.join(" | "), "---|".repeat(manners.len()));
    for case in cases {
        let cells: Vec<String> = manners.iter().map(|m| cell(case, m).line()).collect();
        let _ = writeln!(out, "| {case} | {} |", cells.join(" | "));
    }
    let head = "| Манера | Прошло | Время, сумма медиан | Ходы, сумма | Вызовы, сумма | Токены вывода, сумма |";
    let _ = writeln!(out, "\n## По манерам\n\n{head}\n|---|---|---|---|---|---|");
    for m in manners {
        let cells: Vec<&Cell> = cases.iter().map(|c| cell(c, m)).collect();
        let (passed, graded) = cells.iter().fold((0, 0), |(p, g), c| (p + c.passed, g + c.passed + c.failed));
        let sum = |f: &dyn Fn(&Cell) -> Option<f64>| cells.iter().copied().filter_map(f).sum::<f64>();
        let _ = writeln!(
            out,
            "| {m} | {passed}/{graded} | {:.1} с | {} | {} | {} |",
            sum(&|c| c.seconds),
            num(sum(&|c| c.turns)),
            num(sum(&|c| c.calls)),
            num(sum(&|c| c.output))
        );
    }
    let _ = writeln!(out, "\n## Вызовы\n\nПервый сэмпл каждого случая в каждой манере, по порядку.\n");
    for case in cases {
        let _ = writeln!(out, "### {case}\n");
        for m in manners {
            if let Some((_, s)) = table.cells.get(&(*case, *m)) {
                let calls: Vec<&str> = s.calls.iter().map(|c| c.tool.as_str()).collect();
                let shown = if calls.is_empty() { "—".to_string() } else { calls.join(" → ") };
                let _ = writeln!(out, "- {m}: {shown}");
            }
        }
        let _ = writeln!(out);
    }
    let wrong: Vec<&Sample> = samples.iter().filter(|s| !s.pass).collect();
    if !wrong.is_empty() {
        let _ = writeln!(out, "## Что не так\n");
    }
    for s in wrong {
        let _ = writeln!(out, "### {} · {} #{}\n", s.case, s.manner, s.n);
        if let Some(err) = &s.error {
            let _ = writeln!(out, "Ошибка запуска: {err}\n");
        }
        for f in &s.failures {
            let _ = writeln!(out, "- {f}");
        }
        if !s.text.trim().is_empty() {
            let _ = writeln!(out, "\n> {}\n", s.text.trim().replace('\n', "\n> "));
        }
        let calls: Vec<String> = s.calls.iter().map(|c| format!("{} {}", c.tool, nova_agent::cut(&c.input.to_string(), 160))).collect();
        if !calls.is_empty() {
            let _ = writeln!(out, "Вызовы: `{}`\n", calls.join("`, `"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Called;
    use crate::desk::run::Steps;
    use serde_json::json;

    fn s(case: &str, manner: &str, pass: bool, seconds: f64, turns: usize, calls: &[&str]) -> Sample {
        Sample {
            case: case.into(),
            manner: manner.into(),
            n: 1,
            model: "sonnet".into(),
            pass,
            error: None,
            failures: if pass { vec![] } else { vec!["settings are not {\"night\":true}".into()] },
            said: "включи ночной режим".into(),
            text: "Готово.".into(),
            calls: calls.iter().map(|t| Called { tool: (*t).into(), input: json!({}), ok: Some(true), output: String::new() }).collect(),
            seconds,
            start_seconds: 1.0,
            steps: Some(Steps { turns, input: 1000, output: 50 }),
        }
    }

    #[test]
    fn medians_leave_errors_out() {
        assert_eq!(median(vec![3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(vec![1.0, 4.0]), Some(2.5));
        assert_eq!(median(vec![]), None);
        let mut broken = s("a", "work", false, 100.0, 9, &[]);
        broken.error = Some("the CLI is gone".into());
        let (ok, slow) = (s("a", "work", true, 4.0, 2, &["how_to", "set_system"]), s("a", "work", true, 6.0, 4, &["how_to"]));
        let c = Cell::of(&[&ok, &slow, &broken]);
        assert_eq!((c.passed, c.failed, c.errors, c.seconds, c.turns, c.calls), (2, 0, 1, Some(5.0), Some(3.0), Some(1.5)));
        assert_eq!(c.line(), "✓ 2/2 · 5.0 с · 3 ход. · 1.5 выз. (+1 ошибок)");
    }

    #[test]
    fn the_summary_puts_the_manners_side_by_side() {
        let samples = [
            s("night", "work", true, 5.0, 2, &["how_to", "set_system"]),
            s("night", "human", true, 9.0, 3, &["how_to", "set_system", "screenshot"]),
            s("files", "work", true, 7.0, 3, &["ui_find", "ui_act"]),
            s("files", "human", false, 30.0, 8, &["screenshot", "click"]),
        ];
        let text = summary(&samples, "Стол");
        assert!(text.contains("| Случай | work | human |"), "{text}");
        assert!(text.contains("| night | ✓ 1/1 · 5.0 с · 2 ход. · 2 выз. | ✓ 1/1 · 9.0 с · 3 ход. · 3 выз. |"), "{text}");
        assert!(text.contains("| work | 2/2 | 12.0 с | 5 | 4 | 100 |") && text.contains("| human | 1/2 | 39.0 с | 11 | 5 | 100 |"), "{text}");
        assert!(text.contains("- human: screenshot → click"), "{text}");
        assert!(text.contains("### files · human #1") && text.contains("- settings are not"), "{text}");
        assert!(all_pass(&samples[..2]));
        assert!(!all_pass(&samples[..3]));
        assert!(!all_pass(&samples));
    }
}
