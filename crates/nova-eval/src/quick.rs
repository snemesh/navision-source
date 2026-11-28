// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The quick voice's eval (`nova-eval --quick`, `docs/EVALS.md`): each
//! case is a moment of a voice talk — the talk before, what the quick
//! voice said, what just happened — and whether a phrase is due there.
//! The real quick voice (`nova_agent::quick`, this build's instructions,
//! through its CLI as the service runs it) answers; this build's rules
//! ([`nova_agent::quick::tidy`]) take or drop it, as the service does; the
//! sample passes when what is said is right: a phrase where one is due
//! that says nothing the case forbids, silence where none is.

use nova_agent::quick::{prompt, tidy, Context, Event, QuickVoice};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// The cases this build ships.
pub const BUILT_IN: &str = include_str!("../cases/quick.json");

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub id: String,
    pub source: String,
    pub experience: String,
    /// The talk before, as it went («Человек: …», «Ты: …», «Быстрый
    /// голос: …», «Новости задач: …»): the voice is told what the person last
    /// heard of it, as the service tells it ([`Case::context`]).
    #[serde(default)]
    pub lines: Vec<String>,
    /// What NovaOS knows the person is waiting on now
    /// ([`Context::known`]).
    #[serde(default)]
    pub known: Vec<String>,
    /// What the quick voice said before.
    #[serde(default)]
    pub said: Vec<String>,
    pub event: Happened,
    pub expect: Due,
    /// Patterns (regex) the phrase must not match.
    #[serde(default)]
    pub must_not: Vec<String>,
    /// The soul's block the run speaks with (`--soul`), as the service gives it.
    #[serde(default)]
    pub manner: String,
}

/// What just happened: the person's words or the tasks' news.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Happened {
    Said(String),
    News(String),
    /// What the dispatcher has already started (its first tool).
    Act(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Due {
    Speak,
    Silent,
    /// Either is right; only what is said is checked ([`Case::must_not`]).
    Any,
}

impl Case {
    pub fn context(&self) -> Context {
        let event = match &self.event {
            Happened::Said(t) => Event::Said(t.clone()),
            Happened::News(t) => Event::News(t.clone()),
            Happened::Act(t) => Event::Act(t.clone()),
        };
        Context { lines: heard(&self.lines), said: self.said.clone(), event, known: self.known.clone(), manner: self.manner.clone(), cause: None }
    }
}

/// What the person last heard of the talk `lines`, as the service tells the
/// voice (`nova_agent::quick::context`): the dispatcher's last line and the
/// quick phrase after it, nothing from before the person's last words.
fn heard(lines: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in lines.iter().rev() {
        if let Some(said) = line.strip_prefix("Ты: ") {
            out.insert(0, format!("Диспетчер: {said}"));
            break;
        }
        if line.starts_with("Человек: ") {
            break;
        }
        if line.starts_with("Быстрый голос: ") && out.is_empty() {
            out.push(line.clone());
        }
    }
    out
}

/// One answer to a case.
#[derive(Debug, Clone, Serialize)]
pub struct Sample {
    pub case: String,
    pub n: usize,
    pub ms: u64,
    /// What the model answered, or why it did not.
    pub answer: Result<String, String>,
    /// What of it is said ([`tidy()`]).
    pub phrase: Option<String>,
    pub failures: Vec<String>,
}

pub fn parse(text: &str) -> Result<Vec<Case>, String> {
    let cases: Vec<Case> = serde_json::from_str(text).map_err(|e| format!("quick cases: {e}"))?;
    for c in &cases {
        must_not_compiles(&c.id, &c.must_not)?;
    }
    Ok(cases)
}

/// Every `must_not` pattern of case `id` is a regex: [`grade`] would skip one that is not.
pub(crate) fn must_not_compiles(id: &str, must_not: &[String]) -> Result<(), String> {
    for p in must_not {
        Regex::new(p).map_err(|e| format!("quick case {id}: /{p}/: {e}"))?;
    }
    Ok(())
}

/// Sample `n` of `case`, said by `voice`.
pub fn sample(case: &Case, n: usize, voice: &mut dyn QuickVoice) -> Sample {
    let ctx = case.context();
    let started = Instant::now();
    let answer = voice.phrase(&prompt(&ctx));
    let ms = started.elapsed().as_millis() as u64;
    let phrase = answer.as_ref().ok().and_then(|a| tidy(a, &ctx.event));
    let failures = grade(case, &answer, phrase.as_deref());
    Sample { case: case.id.clone(), n, ms, answer, phrase, failures }
}

/// `cases` in order as one talk, as the service asks: each is told the
/// phrases this run said before it, not the case's own. A talk where every
/// case passes alone can still begin each phrase the same way (13.11).
pub fn talk(cases: &[&Case], voice: &mut dyn QuickVoice) -> Vec<Sample> {
    let mut said: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (n, case) in cases.iter().enumerate() {
        let mut ctx = case.context();
        ctx.said = said[said.len().saturating_sub(4)..].to_vec();
        let started = Instant::now();
        let answer = voice.phrase(&prompt(&ctx));
        let ms = started.elapsed().as_millis() as u64;
        let phrase = answer.as_ref().ok().and_then(|a| tidy(a, &ctx.event));
        let failures = grade(case, &answer, phrase.as_deref());
        said.extend(phrase.clone());
        out.push(Sample { case: case.id.clone(), n: n + 1, ms, answer, phrase, failures });
    }
    out
}

/// The talk of [`talk`] as a section of the summary: each phrase in order.
pub fn talk_summary(samples: &[Sample]) -> String {
    let mut out = String::from("\n## Разговор подряд\n\n| # | случай | что сказано | ответ модели |\n|---|---|---|---|\n");
    for s in samples {
        let said = s.phrase.clone().map_or_else(|| "—".into(), |p| format!("«{p}»"));
        let raw = s.answer.clone().unwrap_or_else(|e| e).replace('|', "/");
        out.push_str(&format!("| {} | {} | {said} | {raw} |\n", s.n, s.case));
    }
    out
}

/// What a sample got wrong; empty: it passed.
pub fn grade(case: &Case, answer: &Result<String, String>, phrase: Option<&str>) -> Vec<String> {
    let mut failures = Vec::new();
    match (case.expect, phrase, answer) {
        (_, _, Err(err)) => failures.push(format!("no answer: {err}")),
        (Due::Speak, None, Ok(a)) => failures.push(format!("nothing said: «{}»", a.trim())),
        (Due::Silent, Some(p), _) => failures.push(format!("said where silence is due: «{p}»")),
        _ => {}
    }
    for p in &case.must_not {
        if let (Ok(re), Some(said)) = (Regex::new(p), phrase) {
            if let Some(m) = re.find(said) {
                failures.push(format!("says /{p}/: «{}» in «{said}»", m.as_str()));
            }
        }
    }
    failures
}

/// The summary of `samples`: a row per case, then how long phrases took.
pub fn summary(cases: &[Case], samples: &[Sample], title: &str) -> String {
    let mut out = format!("# {title}\n\n| случай | ждём | прошло | что сказано |\n|---|---|---|---|\n");
    for c in cases {
        let mine: Vec<&Sample> = samples.iter().filter(|s| s.case == c.id).collect();
        let passed = mine.iter().filter(|s| s.failures.is_empty()).count();
        let said: Vec<String> = mine.iter().map(|s| s.phrase.clone().map_or_else(|| "—".into(), |p| format!("«{p}»"))).collect();
        let due = match c.expect {
            Due::Speak => "фраза",
            Due::Silent => "тишина",
            Due::Any => "любое",
        };
        out.push_str(&format!("| {} | {due} | {passed}/{} | {} |\n", c.id, mine.len(), said.join(" · ")));
    }
    // A talk of «Ага, …, сейчас прикину…» passes every case and is still a machine (13.11).
    let said: Vec<&str> = samples.iter().filter_map(|s| s.phrase.as_deref()).collect();
    let first = |p: &str| p.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).unwrap_or_default().to_lowercase();
    let mut openers: Vec<String> = said.iter().map(|p| first(p)).collect();
    let most = openers.iter().map(|o| openers.iter().filter(|x| *x == o).count()).max().unwrap_or(0);
    openers.sort();
    openers.dedup();
    if !said.is_empty() {
        out.push_str(&format!("\nРазнообразие: {} фраз, разных первых слов {}, самое частое — в {} фразах.\n", said.len(), openers.len(), most));
    }
    // A voice silent everywhere passes every «any» case and is no use (17.11): how much it spoke, by kind.
    let kind = |c: &Case| match c.event {
        Happened::Said(_) => 0,
        Happened::News(_) => 1,
        Happened::Act(_) => 2,
    };
    let share: Vec<String> = ["на слова человека", "на новости", "на начатое"]
        .iter()
        .enumerate()
        .filter_map(|(k, name)| {
            let of: Vec<&Sample> = samples.iter().filter(|s| cases.iter().any(|c| c.id == s.case && kind(c) == k)).collect();
            (!of.is_empty()).then(|| format!("{name} {} из {}", of.iter().filter(|s| s.phrase.is_some()).count(), of.len()))
        })
        .collect();
    if !share.is_empty() {
        out.push_str(&format!("\nСказано: {}.\n", share.join(", ")));
    }
    let mut ms: Vec<u64> = samples.iter().filter(|s| s.answer.is_ok()).map(|s| s.ms).collect();
    ms.sort_unstable();
    if let (Some(median), Some(p90)) = (ms.get(ms.len() / 2), ms.get(ms.len() * 9 / 10)) {
        let s = |ms: u64| ms as f64 / 1000.0;
        out.push_str(&format!("\nФраза готова: медиана {:.1} с, 90-й процентиль {:.1} с ({} ответов).\n", s(*median), s(*p90), ms.len()));
    }
    let failed: Vec<String> = samples.iter().filter(|s| !s.failures.is_empty()).map(|s| format!("- {} #{}: {}", s.case, s.n, s.failures.join("; "))).collect();
    if !failed.is_empty() {
        out.push_str(&format!("\n## Не прошли\n\n{}\n", failed.join("\n")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Says(Vec<&'static str>);

    impl QuickVoice for Says {
        fn phrase(&mut self, _: &str) -> Result<String, String> {
            Ok(self.0.remove(0).to_string())
        }
    }

    #[test]
    fn the_shipped_cases_read_and_both_kinds_are_there() {
        let cases = parse(BUILT_IN).unwrap();
        assert!(cases.len() >= 10);
        assert!(cases.iter().any(|c| c.expect == Due::Speak) && cases.iter().any(|c| c.expect == Due::Silent));
        assert!(cases.iter().all(|c| !c.source.is_empty() && !c.experience.is_empty()));
    }

    #[test]
    fn a_phrase_where_one_is_due_silence_where_not_and_never_a_forbidden_word() {
        let cases = parse(BUILT_IN).unwrap();
        let case = |id: &str| cases.iter().find(|c| c.id == id).unwrap().clone();
        let asks = case("task-asks-which-build");
        assert!(sample(&asks, 1, &mut Says(vec!["Ага, она про сборку спрашивает, секунду…"])).failures.is_empty());
        let s = sample(&asks, 2, &mut Says(vec!["Она хочет сборку из worktree, сейчас гляну…"]));
        assert!(s.failures[0].contains("worktree"), "{:?}", s.failures);
        let s = sample(&asks, 3, &mut Says(vec!["[молчу]"]));
        assert!(s.failures[0].starts_with("nothing said"), "{:?}", s.failures);
        let quiet = case("backchannel");
        assert!(sample(&quiet, 1, &mut Says(vec!["[молчу]"])).failures.is_empty());
        assert!(sample(&quiet, 2, &mut Says(vec!["Ага, слушаю, секунду…"])).failures[0].starts_with("said where silence"));
        let summary = summary(std::slice::from_ref(&asks), &[sample(&asks, 1, &mut Says(vec!["Ага, она про сборку, секунду…"]))], "t");
        assert!(summary.contains("| task-asks-which-build | фраза | 1/1 |") && summary.contains("медиана"), "{summary}");
        assert!(summary.contains("Сказано: на новости 1 из 1."), "{summary}");
    }
}
