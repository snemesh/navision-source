// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A subagent in the transcript, as Claude Code shows one (and Zed's
//! agent panel, #46188): one line for the call — ✦, its type and what it
//! was asked, its state, how many steps and how long — with ▸ that opens
//! it to its steps and the last thing it said, set in under the line.
//! Built from [`nova_brain::work::subagents`], the same for every CLI.

use crate::words::transcript as w;
use super::super::{BrainAction, B};
use super::{cards, live, steps};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{work::Subagent, JobState};
use nova_paint::{Icon, PlateStyle};

/// How far a subagent's steps are set in under its line.
pub(super) const INDENT: f32 = 24.0;

/// What opens and folds subagent `call` in `BrainApp::expanded`.
pub(super) fn key(call: &str) -> String {
    format!("agent:{call}")
}

/// «Подагент · Explore: Найти тесты».
fn title(sub: &Subagent) -> String {
    let what = if sub.description.is_empty() { w::no_description() } else { sub.description.as_str() };
    match sub.kind.as_str() {
        "" => w::subagent(what),
        kind => w::subagent_kind(kind, what),
    }
}

/// «работает · 3 шага», «готово · 5 шагов · 12 с», «ошибка», «остановлен».
pub(super) fn state(sub: &Subagent) -> String {
    let word = match sub.state {
        JobState::Running => w::sub_working(),
        JobState::Done => w::job_done(),
        JobState::Failed => w::job_failed(),
        JobState::Stopped => w::sub_stopped(),
        JobState::Ended => w::sub_ended(),
    };
    let mut parts = vec![word.to_string()];
    let n = sub.step_count();
    if n > 0 {
        parts.push(w::STEPS.count(n));
    }
    if let Some(ended) = sub.ended {
        parts.push(live::elapsed(ended - sub.started));
    }
    parts.join(" · ")
}

/// The subagent's line in `r`: a frosted card like a tool's, a dot of the
/// agent's colours while it works.
pub(super) fn line(b: &mut B, sub: &Subagent, open: bool, r: RectF, m: &mut dyn Measure) {
    b.frost("subagent", r, 12.0);
    let ic = RectF::new(r.x + 10.0, r.y + (r.h - 22.0) / 2.0, 22.0, 22.0);
    b.icon(RectF::new(ic.x + 3.0, ic.y + 3.0, 16.0, 16.0), Icon::Spark, b.theme.accent.agent_from);
    let state = state(sub);
    let ss = match sub.state {
        JobState::Failed => b.ts(12.5, 500, b.theme.accent.danger),
        _ => b.ts(12.5, 400, b.text2()),
    };
    let state_w = m.text_width(&state, &ss);
    let right = r.x + r.w - 12.0;
    b.line(right - state_w, r.y, r.h, state, ss);
    let mut x = right - state_w - 8.0;
    if sub.state.running() {
        let c = b.theme.accent.agent_from;
        b.plate("subagent-now", RectF::new(x - 7.0, r.y + r.h / 2.0 - 3.5, 7.0, 7.0), PlateStyle::fill(3.5, c, c));
        x -= 15.0;
    }
    let chevron = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    let ts = b.ts(13.0, 500, b.text1());
    let text = m.ellipsize(&title(sub), (x - ic.x - 30.0 - 18.0).max(40.0), &ts);
    let w = m.text_width(&text, &ts);
    b.line(ic.x + 30.0, r.y, r.h, text, ts);
    let c2 = b.text2();
    b.icon(RectF::new(ic.x + 30.0 + w + 6.0, r.y + (r.h - 11.0) / 2.0, 11.0, 11.0), chevron, c2);
    b.hit(r, BrainAction::Expand(key(&sub.call)));
}

/// A step of an open subagent: a tool's card, set in.
pub(super) fn step(b: &mut B, tool: &nova_brain::Tool, done: Option<bool>, local: bool, r: RectF, m: &mut dyn Measure) {
    let line = b.text2().with_alpha(0.3);
    b.plate("subagent-rail", RectF::new(r.x + 10.0, r.y, 2.0, r.h), PlateStyle::fill(1.0, line, line));
    cards::tool(b, tool, done, local, RectF::new(r.x + INDENT, r.y, r.w - INDENT, r.h), m);
}

/// Whether a step is the subagent's own bookkeeping, not shown.
pub(super) fn hidden(tool: &nova_brain::Tool) -> bool {
    steps::hidden(tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(state: JobState, ended: Option<i64>, steps: u32) -> Subagent {
        Subagent { call: "c1".into(), kind: "Explore".into(), description: "Найти тесты".into(), state, steps: Vec::new(), counted: steps, said: String::new(), started: 1_000, ended }
    }

    #[test]
    fn a_subagent_says_what_it_does_and_how_it_went() {
        assert_eq!(title(&sub(JobState::Running, None, 0)), "Подагент · Explore: Найти тесты");
        assert_eq!(state(&sub(JobState::Running, None, 3)), "работает · 3 шага");
        assert_eq!(state(&sub(JobState::Done, Some(13_000), 5)), "готово · 5 шагов · 12 с");
        assert_eq!(state(&sub(JobState::Stopped, Some(2_000), 0)), "остановлен · 1 с");
        let plain = Subagent { kind: String::new(), description: String::new(), ..sub(JobState::Failed, None, 1) };
        assert_eq!((title(&plain), state(&plain)), ("Подагент: без описания".to_string(), "ошибка · 1 шаг".to_string()));
    }
}
