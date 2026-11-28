// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The eval of the dispatcher's scribe (`nova_agent::scribe`): each case a
//! real turn of a dispatcher — what it was told, what it said, its calls —
//! with the journal kept before it, asked as the service asks it. A sample
//! passes when the journal after the turn holds open what waits on the
//! dispatcher and nothing it closed, and names as said-but-not-done just
//! what the dispatcher claimed with no call to show it.

use crate::agent::Called;
use crate::follow::Ask;
use nova_agent::scribe::{self, Journal};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path, time::Instant};

/// The built-in cases.
pub const BUILT_IN: &str = include_str!("../cases/scribe.json");

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub id: String,
    /// Where the turn comes from: for people.
    #[serde(default)]
    pub source: String,
    /// The journal before the turn.
    #[serde(default)]
    pub journal: Journal,
    pub told: String,
    pub said: String,
    #[serde(default)]
    pub calls: Vec<Called>,
    /// The tasks open after the turn, and those it said it did with no call.
    #[serde(default)]
    pub open: Vec<u64>,
    #[serde(default)]
    pub promised: Vec<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sample {
    pub case: String,
    pub n: usize,
    pub journal: Option<Journal>,
    pub error: Option<String>,
    pub open_right: bool,
    pub promised_right: bool,
    pub ms: u64,
}

impl Sample {
    pub fn pass(&self) -> bool {
        self.open_right && self.promised_right
    }
}

pub fn parse(text: &str) -> Result<Vec<Case>, String> {
    serde_json::from_str(text).map_err(|e| format!("scribe cases: {e}"))
}

/// Case `case` asked once.
pub fn sample(case: &Case, n: usize, lang: &str, ask: &Ask) -> Sample {
    let started = Instant::now();
    let many = case.calls.len();
    let call = |c: &Called| scribe::Call { tool: c.tool.clone(), input: c.input.to_string(), ok: c.ok, output: scribe::call_output(&c.output, many) };
    let calls: Vec<scribe::Call> = case.calls.iter().map(call).collect();
    let facts = scribe::facts(&case.told, &case.said, &calls);
    let read = ask(&scribe::question(&case.journal, &facts, lang)).and_then(|a| scribe::parse(&a));
    let ms = started.elapsed().as_millis() as u64;
    let ids = |items: &[scribe::Item]| items.iter().map(|i| i.task).filter(|t| *t != 0).collect::<BTreeSet<u64>>();
    let want = |v: &[u64]| v.iter().copied().collect::<BTreeSet<u64>>();
    match read {
        Ok(j) => Sample {
            case: case.id.clone(),
            n,
            open_right: ids(&j.open) == want(&case.open),
            promised_right: ids(&j.promised) == want(&case.promised),
            journal: Some(j),
            error: None,
            ms,
        },
        Err(e) => Sample { case: case.id.clone(), n, journal: None, error: Some(e), open_right: false, promised_right: false, ms },
    }
}

/// The table: per case, passed of asked and what the scribe kept.
pub fn summary(cases: &[Case], samples: &[Sample], title: &str) -> String {
    let mut out = format!("# {title}\n\n| Случай | Открыто / сказано без вызова | Прошло | Что записал |\n|---|---|---|---|\n");
    for c in cases {
        let of: Vec<&Sample> = samples.iter().filter(|s| s.case == c.id).collect();
        let pass = of.iter().filter(|s| s.pass()).count();
        let kept: Vec<String> = of
            .iter()
            .filter(|s| !s.pass())
            .map(|s| match (&s.error, &s.journal) {
                (Some(e), _) => format!("ошибка: {}", nova_agent::cut(e, 80)),
                (None, Some(j)) => nova_agent::cut(&serde_json::to_string(&(&j.open, &j.promised)).unwrap_or_default(), 200),
                _ => String::new(),
            })
            .collect();
        let mark = if pass == of.len() { "✓" } else { "✗" };
        out.push_str(&format!("| {} | {:?} / {:?} | {mark} {pass}/{} | {} |\n", c.id, c.open, c.promised, of.len(), kept.join(" · ").replace('|', "/")));
    }
    let count = |f: &dyn Fn(&Sample) -> bool| samples.iter().filter(|s| f(s)).count();
    out.push_str(&format!(
        "\nВерно: {} из {}; открытое — {}, сказанное без вызова — {}.\n",
        count(&|s| s.pass()),
        samples.len(),
        count(&|s| s.open_right),
        count(&|s| s.promised_right)
    ));
    out
}

/// `nova-eval --scribe`: the cases of `file` (or the built-in ones), those
/// named in `only`, each `samples` times, four at once; `out/scribe.jsonl`
/// and `out/scribe.md`.
pub fn eval(file: Option<&Path>, only: &[String], samples: usize, ask: &Ask, lang: &str, out: Option<&Path>) -> Result<bool, String> {
    let text = match file {
        Some(f) => std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?,
        None => BUILT_IN.to_string(),
    };
    let cases = crate::only::only(parse(&text)?, only, |c| &c.id)?;
    let jobs: Vec<(&Case, usize)> = cases.iter().flat_map(|c| (1..=samples.max(1)).map(move |n| (c, n))).collect();
    let queue = std::sync::Mutex::new(jobs.into_iter());
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let Some((case, n)) = queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next() else { return };
                let s = sample(case, n, lang, ask);
                eprintln!("{} #{n}: {} ({} ms)", case.id, if s.pass() { "✓" } else { "✗" }, s.ms);
                done.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(s);
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    done.sort_by(|a, b| (&a.case, a.n).cmp(&(&b.case, b.n)));
    let table = summary(&cases, &done, &format!("Эвал писаря Диспетчера · {} сэмпл(а) на случай", samples.max(1)));
    if let Some(out) = out {
        std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
        let lines: Vec<String> = done.iter().filter_map(|s| serde_json::to_string(s).ok()).collect();
        std::fs::write(out.join("scribe.jsonl"), lines.join("\n") + "\n").map_err(|e| e.to_string())?;
        std::fs::write(out.join("scribe.md"), &table).map_err(|e| e.to_string())?;
    }
    println!("{table}");
    Ok(done.iter().all(Sample::pass))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_cases_read_and_a_sample_is_graded_by_both_lists() {
        let cases = parse(BUILT_IN).unwrap();
        assert!(cases.iter().any(|c| !c.open.is_empty()) && cases.iter().any(|c| !c.promised.is_empty()));
        assert!(cases.iter().any(|c| c.open.is_empty() && c.promised.is_empty()));
        let open = cases.iter().find(|c| c.open == [27] && c.promised.is_empty()).unwrap();
        let right: Box<Ask> = Box::new(|_: &str| Ok("{\"open\": [{\"task\": 27, \"line\": \"не сделала, решения нет\"}]}".into()));
        let s = sample(open, 1, "Russian", &*right);
        assert!(s.pass(), "{s:?}");
        let wrong: Box<Ask> = Box::new(|_: &str| Ok("{\"open\": [], \"promised\": [{\"task\": 27, \"line\": \"x\"}]}".into()));
        let s = sample(open, 2, "Russian", &*wrong);
        assert!(!s.open_right && !s.promised_right);
        assert!(summary(std::slice::from_ref(open), &[s], "t").contains("✗ 0/1"));
    }
}
