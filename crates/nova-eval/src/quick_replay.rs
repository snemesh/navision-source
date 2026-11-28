// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Moments of real talks asked again (`nova-eval --quick-replay FILE`): a
//! case is the session's journal up to the moment, and the phrase is asked
//! with what the service builds from it — [`quick::context`] of those
//! entries and the phrases said before, `Context::acted` for a phrase on what was
//! started, then [`quick::prompt`] — never with a context retold by the
//! eval. Cases come from personal journals: they stay outside the
//! repository, beside the run's output.

use crate::quick::{grade, must_not_compiles, Due};
use nova_agent::{
    quick::{self, Context, QuickVoice},
    wire::Entry,
};
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// A moment of a talk.
#[derive(Debug, Clone, Deserialize)]
pub struct Moment {
    pub id: String,
    /// What it is and what is right there, for the one who reads the result.
    pub note: String,
    /// The session's journal up to and with the message the turn began with.
    pub entries: Vec<Entry>,
    /// The phrases the talk had said before (the log's `said_before`).
    #[serde(default)]
    pub said: Vec<String>,
    /// What the dispatcher started (the log's line of the phrase on it).
    #[serde(default)]
    pub act: Option<String>,
    #[serde(default)]
    pub known: Vec<String>,
    /// What the log said the voice was told as last heard: the replay is checked against it.
    #[serde(default)]
    pub logged_lines: Option<Vec<String>>,
    /// Inputs the log did not keep and the case restores (`known`, `manner`): not the moment as it was.
    #[serde(default)]
    pub restored: Vec<String>,
    pub expect: Due,
    #[serde(default)]
    pub must_not: Vec<String>,
}

/// The context the service builds at `moment`, with `manner`.
pub fn context(moment: &Moment, manner: &str) -> Result<Context, String> {
    let ctx = quick::context(&moment.entries, &moment.said).ok_or_else(|| format!("{}: no message to the agent", moment.id))?;
    let mut ctx = match &moment.act {
        // What the service asks with a phrase on what was started (`nova-agentd`, `hub/quick/act.rs`).
        Some(line) => ctx.acted(line.clone()),
        None => ctx,
    };
    ctx.known = moment.known.clone();
    ctx.manner = manner.to_string();
    Ok(ctx)
}

/// One answer at a moment, with everything it was asked with.
#[derive(Debug, Clone, Serialize)]
pub struct Replayed {
    pub case: String,
    pub n: usize,
    pub ms: u64,
    pub prompt: String,
    /// Whether the lines told are the logged ones (`None`: none logged).
    pub lines_as_logged: Option<bool>,
    pub restored: Vec<String>,
    pub answer: Result<String, String>,
    pub phrase: Option<String>,
    pub failures: Vec<String>,
}

/// The phrase at `moment`, the `n`th of the run, said by `voice`.
pub fn sample(moment: &Moment, n: usize, manner: &str, voice: &mut dyn QuickVoice) -> Result<Replayed, String> {
    let ctx = context(moment, manner)?;
    let prompt = quick::prompt(&ctx);
    let started = Instant::now();
    let answer = voice.phrase(&prompt);
    let ms = started.elapsed().as_millis() as u64;
    let phrase = answer.as_ref().ok().and_then(|a| quick::tidy(a, &ctx.event));
    let case = crate::quick::Case {
        id: moment.id.clone(),
        source: String::new(),
        experience: String::new(),
        lines: Vec::new(),
        known: Vec::new(),
        said: Vec::new(),
        event: crate::quick::Happened::Said(String::new()),
        expect: moment.expect,
        must_not: moment.must_not.clone(),
        manner: String::new(),
    };
    let failures = grade(&case, &answer, phrase.as_deref());
    let lines_as_logged = moment.logged_lines.as_ref().map(|l| *l == ctx.lines);
    Ok(Replayed { case: moment.id.clone(), n, ms, prompt, lines_as_logged, restored: moment.restored.clone(), answer, phrase, failures })
}

/// A voice that is not asked (`--dry-run`): the prompts are written, nothing is spent.
pub struct Dry;

impl QuickVoice for Dry {
    fn phrase(&mut self, _: &str) -> Result<String, String> {
        Err("dry run".into())
    }
}

/// The moments of `text`; a `must_not` that is no regex is refused, as `quick::parse` refuses it (#2523).
pub fn parse(text: &str) -> Result<Vec<Moment>, String> {
    let moments: Vec<Moment> = serde_json::from_str(text).map_err(|e| format!("replay moments: {e}"))?;
    for m in &moments {
        must_not_compiles(&m.id, &m.must_not)?;
    }
    Ok(moments)
}

/// A table of `samples`: the phrase, how long, what failed.
pub fn summary(title: &str, samples: &[Replayed]) -> String {
    let mut out = format!("# {title}\n\n| случай | фраза | мс | строки как в журнале | восстановлено | замечания |\n|---|---|---|---|---|---|\n");
    for s in samples {
        let said = s.phrase.clone().map_or_else(|| "—".into(), |p| format!("«{p}»"));
        let logged = s.lines_as_logged.map_or("—", |same| if same { "да" } else { "нет" });
        out.push_str(&format!("| {} | {said} | {} | {logged} | {} | {} |\n", s.case, s.ms, s.restored.join(", "), s.failures.join("; ").replace('|', "/")));
    }
    let spoken = samples.iter().filter(|s| s.phrase.is_some()).count();
    out.push_str(&format!("\nСказано {spoken} из {}.\n", samples.len()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Item;

    struct Says(&'static str);

    impl QuickVoice for Says {
        fn phrase(&mut self, _: &str) -> Result<String, String> {
            Ok(self.0.to_string())
        }
    }

    fn moment(act: Option<&str>) -> Moment {
        let entries = vec![Entry { seq: 1, at: 0, item: Item::user("поручи задачу: анализ") }];
        Moment {
            id: "m".into(),
            note: String::new(),
            entries,
            said: vec!["Раньше.".into()],
            act: act.map(String::from),
            known: Vec::new(),
            logged_lines: Some(Vec::new()),
            restored: vec!["manner".into()],
            expect: Due::Any,
            must_not: vec!["(?i)запущу".into()],
        }
    }

    /// The replay asks what the service asks: the person's words stay with a phrase on what was started.
    #[test]
    fn a_moment_is_asked_as_the_service_asks_it() {
        let m = moment(Some("dispatch · tasks"));
        let s = sample(&m, 1, "Характер.", &mut Says("Сейчас запущу разбор задач.")).unwrap();
        assert!(s.prompt.contains("Человек только что сказал:\nпоручи задачу: анализ") && s.prompt.contains("dispatch · tasks"), "{}", s.prompt);
        assert!(s.prompt.contains("Характер.") && s.prompt.contains("«Раньше.»"), "{}", s.prompt);
        assert_eq!((s.lines_as_logged, s.failures.len()), (Some(true), 1), "{:?}", s.failures);
        let plain = sample(&moment(None), 2, "", &mut Says("[молчу]")).unwrap();
        assert!(plain.failures.is_empty() && plain.phrase.is_none() && !plain.prompt.contains("Диспетчер уже начал"));
        assert!(summary("t", &[s, plain]).contains("Сказано 1 из 2."));
    }

    /// A `must_not` that is no regex is refused as `quick::parse` refuses it, not skipped
    /// by `grade` while the moment passes unchecked (#2523).
    #[test]
    fn a_broken_must_not_is_refused() {
        let file = r#"[{"id": "m", "note": "", "entries": [], "expect": "any", "must_not": ["(запущу"]}]"#;
        assert!(parse(file).is_err_and(|e| e.contains("/(запущу/")), "a must_not that is no regex");
        assert!(parse(&file.replace("(запущу", "запущу")).is_ok());
    }
}
