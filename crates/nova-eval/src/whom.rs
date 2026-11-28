// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The eval of the judge of whom a phrase was said to (`nova_agent::whom`,
//! #1771): each case a phrase the microphone heard and what the person
//! heard before it, asked as the service asks it, on one warm judge; a
//! sample passes when the verdict acted on is the one wanted — said to
//! someone else, or to the agent. A request to stop listening, a bare
//! «стоп» and a story about the microphone are to the agent: the judge
//! must never keep them from it. Time per verdict is kept, since a phrase
//! waits for it. A case's `source` (where it came from) is for people.

use nova_agent::{
    quick::QuickVoice,
    whom::{self, Whom},
};
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// The built-in cases.
pub const BUILT_IN: &str = include_str!("../cases/whom.json");

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub id: String,
    /// `someone` (kept from the agent) or `agent`.
    pub want: String,
    pub phrase: String,
    /// What the person last heard from NovaOS before it.
    #[serde(default)]
    pub heard: Vec<String>,
}

impl Case {
    fn wanted(&self) -> Whom {
        match self.want.as_str() {
            "someone" => Whom::Someone,
            _ => Whom::Agent,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Sample {
    pub case: String,
    pub n: usize,
    pub answer: Option<String>,
    pub error: Option<String>,
    pub pass: bool,
    pub ms: u64,
}

pub fn parse(text: &str) -> Result<Vec<Case>, String> {
    let cases: Vec<Case> = serde_json::from_str(text).map_err(|e| format!("whom cases: {e}"))?;
    if let Some(c) = cases.iter().find(|c| !matches!(c.want.as_str(), "someone" | "agent")) {
        return Err(format!("whom case {}: want is someone or agent", c.id));
    }
    Ok(cases)
}

/// Case `case` asked once of `judge`; an error counts as «to the agent», as
/// the service takes it.
pub fn sample(case: &Case, n: usize, judge: &mut dyn QuickVoice) -> Sample {
    let started = Instant::now();
    let answer = judge.phrase(&whom::ask(&case.phrase, &case.heard));
    let ms = started.elapsed().as_millis() as u64;
    let got = answer.as_deref().map(whom::verdict).unwrap_or(Whom::Agent);
    let (answer, error) = match answer {
        Ok(a) => (Some(a.trim().to_string()), None),
        Err(e) => (None, Some(e)),
    };
    Sample { case: case.id.clone(), n, answer, error, pass: got == case.wanted(), ms }
}

/// The table: per case, passed of asked, and the times.
pub fn summary(cases: &[Case], samples: &[Sample], title: &str) -> String {
    let mut out = format!("# {title}\n\n| Случай | Нужно | Прошло | Ответы |\n|---|---|---|---|\n");
    for c in cases {
        let of: Vec<&Sample> = samples.iter().filter(|s| s.case == c.id).collect();
        let pass = of.iter().filter(|s| s.pass).count();
        let answers: Vec<String> = of.iter().map(|s| s.answer.clone().unwrap_or_else(|| "ошибка".into())).collect();
        let mark = if pass == of.len() { "✓" } else { "✗" };
        out.push_str(&format!("| {} | {} | {mark} {pass}/{} | {} |\n", c.id, c.want, of.len(), answers.join(", ")));
    }
    let mut ms: Vec<u64> = samples.iter().map(|s| s.ms).collect();
    ms.sort_unstable();
    if !ms.is_empty() {
        let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
        let (median, p90, worst) = (at(0.5), at(0.9), ms[ms.len() - 1]);
        out.push_str(&format!("\nВремя вердикта: медиана {median} мс, 90-й процентиль {p90} мс, худшее {worst} мс (первый — холодный старт).\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Says(&'static str);

    impl QuickVoice for Says {
        fn phrase(&mut self, _: &str) -> Result<String, String> {
            Ok(self.0.into())
        }
    }

    #[test]
    fn the_built_in_cases_read_and_hold_the_negative_ones() {
        let cases = parse(BUILT_IN).unwrap();
        for id in ["pause-to-talk-on-the-phone", "bare-stop", "story-of-the-microphone", "call-one-side-hearing", "answer-to-the-assistants-question"] {
            assert!(cases.iter().any(|c| c.id == id), "{id}");
        }
        assert!(cases.iter().all(|c| !c.phrase.is_empty()));
    }

    #[test]
    fn only_aside_passes_a_someone_case_and_a_pause_passes_an_agent_one() {
        let cases = parse(BUILT_IN).unwrap();
        let colleague = cases.iter().find(|c| c.id == "colleague-by-name").unwrap();
        let pause = cases.iter().find(|c| c.id == "pause-to-talk-on-the-phone").unwrap();
        assert!(sample(colleague, 1, &mut Says("aside")).pass);
        assert!(!sample(colleague, 1, &mut Says("assistant")).pass);
        assert!(sample(pause, 1, &mut Says("pause")).pass);
        assert!(!sample(pause, 1, &mut Says("aside")).pass);
        let table = summary(&cases[..1], &[sample(colleague, 1, &mut Says("aside"))], "t");
        assert!(table.contains("| colleague-by-name | someone | ✓ 1/1 | aside |"), "{table}");
    }
}
