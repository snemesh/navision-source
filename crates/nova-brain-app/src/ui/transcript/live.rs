// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The line under the transcript while the agent works, in place of a bare
//! «Думает…»: what it does now — the step running, told in words
//! (`steps::label`), «Пишет ответ», «Думает над результатом», or «Нет вестей
//! от агента» once the service said the turn stalls (`Event::Stalled`) and
//! nothing of the agent's work came since — and how long
//! it has done it, the whole turn after it once that is longer: «••• Пишет
//! ответ · 12 с (всего 3 мин 5 с)», the dots in the
//! agent's colours (violet to cyan), the words quiet. It changes once a
//! second (the window asks for a frame at the next second, `redraw_at`),
//! never every frame: the bright dot moves on with the seconds.

use crate::words::transcript as w;
use super::super::B;
use super::steps;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{BrainApp, Entry, Event, Item};
use nova_paint::PlateStyle;

/// What the agent does now and since when (Unix ms, 0 when unknown): the
/// entry that set it — the step running, the first of the words being
/// written or thought, the step just finished. The agent's own bookkeeping
/// (`steps::hidden`) neither starts nor ends a state: a ToolSearch between
/// two thoughts leaves «Думает».
fn state(app: &BrainApp) -> (String, i64) {
    if app.starting {
        return (w::starting().into(), 0);
    }
    let start = app.transcript.iter().rposition(|e| matches!(e.item, Item::User { .. }));
    let turn = start.map_or(&app.transcript[..], |i| &app.transcript[i + 1..]);
    let began = start.map_or(0, |i| app.transcript[i].at);
    // The service's watch found no progress, and none came since: no step
    // runs and nothing is written, whatever the last step was (task 541,
    // 18.11: «Пишет ответ · 31 мин» over a stalled turn). Timed from the
    // agent's last step.
    let stalled = |e: &Entry| matches!(e.item, Item::Agent { event: Event::Stalled });
    let moved = |e: &Entry| matches!(&e.item, Item::Agent { event } if event.moves());
    if let Some(i) = turn.iter().rposition(|e| stalled(e) || moved(e)).filter(|&i| stalled(&turn[i])) {
        let since = turn[..i].iter().rev().find(|e| moved(e)).map_or(began, |e| e.at);
        return (w::no_progress().into(), since);
    }
    let finished = |id: &str| turn.iter().any(|e| matches!(&e.item, Item::Agent { event: Event::ToolFinished { id: f, .. } } if f == id));
    let hidden = |id: &str| turn.iter().any(|e| matches!(&e.item, Item::Agent { event: Event::ToolStarted { id: s, tool } } if s == id && steps::hidden(tool)));
    let running = turn.iter().rev().find_map(|e| match &e.item {
        Item::Agent { event: Event::ToolStarted { id, tool } } if !finished(id) && !steps::hidden(tool) => Some((steps::label(tool), e.at)),
        _ => None,
    });
    if let Some(running) = running {
        return running;
    }
    // The events that set a state, newest first.
    let mut states = turn.iter().rev().filter_map(|e| match &e.item {
        Item::Agent { event: Event::ToolFinished { id, .. } } if hidden(id) => None,
        // A stall between two pieces parts them: the words after it are a new run.
        Item::Agent { event: event @ (Event::Text { .. } | Event::Thinking { .. } | Event::ToolFinished { .. } | Event::Stalled) } => Some((event, e.at)),
        _ => None,
    });
    let Some((last, at)) = states.next() else { return (w::thinking().into(), began) };
    // It moved after the stall with a step that names no state (a plan, a subagent's step): it works on, from then.
    if matches!(last, Event::Stalled) {
        return (w::thinking().into(), turn.iter().rev().find(|e| moved(e)).map_or(at, |e| e.at));
    }
    // Words come in pieces: the state began with the first piece of this run.
    let same = |e: &Event| matches!((last, e), (Event::Text { .. }, Event::Text { .. }) | (Event::Thinking { .. }, Event::Thinking { .. }));
    let since = match last {
        Event::ToolFinished { .. } => at,
        _ => states.take_while(|(e, _)| same(e)).last().map_or(at, |(_, at)| at),
    };
    match last {
        Event::Text { .. } => (w::writing().into(), since),
        Event::ToolFinished { .. } => (w::weighing().into(), since),
        _ => (w::thinking().into(), since),
    }
}

/// The turn as long as `whole` is shown after the state's own time only
/// when it says something more: from a minute on.
const TURN_SHOWN_FROM_MS: i64 = 60_000;

/// «Думает над результатом · 8 с (всего 11 мин 21 с)»: the state, how long
/// it has gone, and how long the whole turn has, when that is much longer.
/// The time is the state's, not the turn's: a turn of eleven minutes is not
/// eleven minutes of thinking.
fn told(app: &BrainApp, now: i64) -> String {
    let (doing, since) = state(app);
    let Some(began) = began(app) else { return format!("{doing}…") };
    let since = if since > 0 { since.max(began) } else { began };
    let mut text = format!("{doing} · {}", elapsed(now - since));
    if since - began >= TURN_SHOWN_FROM_MS {
        text.push_str(&format!(" ({})", w::turn_total(&elapsed(now - began))));
    }
    text
}

/// When the turn began (Unix ms): the user's last message.
fn began(app: &BrainApp) -> Option<i64> {
    app.transcript.iter().rev().find(|e| matches!(e.item, Item::User { .. })).map(|e| e.at).filter(|&at| at > 0)
}

/// «42 с», «3 мин 7 с», «1 ч 5 мин»: how long the turn has gone.
pub(super) fn elapsed(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match s {
        s if s < 60 => w::secs(s),
        s if s < 3600 => w::min_secs(s / 60, s % 60),
        s => w::hours_min(s / 3600, s % 3600 / 60),
    }
}

/// The line in `r` as of `now` (Unix ms).
pub(super) fn line(b: &mut B, app: &BrainApp, r: RectF, now: i64, m: &mut dyn Measure) {
    let (from, to) = (b.theme.accent.agent_from, b.theme.accent.agent_to);
    let lit = (now / 1000).rem_euclid(3) as usize;
    for k in 0..3 {
        let c = from.mix(to, k as f32 / 2.0).with_alpha(if k == lit { 1.0 } else { 0.55 });
        b.plate("live-dot", RectF::new(r.x + 1.0 + k as f32 * 7.0, r.y + r.h / 2.0 - 2.5, 5.0, 5.0), PlateStyle::fill(2.5, c, c));
    }
    let st = b.ts(14.0, 400, b.text2());
    let text = told(app, now);
    let x = r.x + 30.0;
    b.line(x, r.y, r.h, m.ellipsize(&text, r.x + r.w - x, &st), st);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::{Autonomy, NewChat, Provider, Tool};

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-live-test.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    #[test]
    fn the_line_says_what_the_agent_does_now() {
        let mut a = app();
        let push = |a: &mut BrainApp, item| a.transcript.push(Entry { seq: 0, at: 1_000, item });
        let agent = |event| Item::Agent { event };
        push(&mut a, Item::user("сколько места на диске?"));
        assert_eq!(state(&a).0, w::thinking());
        push(&mut a, agent(Event::ToolStarted { id: "t".into(), tool: Tool::Command { command: "df -h".into(), cwd: None } }));
        assert_eq!(state(&a).0, "$ df -h", "the step running, in words");
        push(&mut a, agent(Event::ToolStarted { id: "s".into(), tool: Tool::Other { name: "ToolSearch".into(), input: serde_json::Value::Null } }));
        assert_eq!(state(&a).0, "$ df -h", "the agent's bookkeeping is not named");
        push(&mut a, agent(Event::ToolFinished { id: "t".into(), ok: true, output: String::new() }));
        assert_eq!(state(&a).0, w::weighing());
        push(&mut a, agent(Event::Text { id: "m".into(), delta: "Свободно".into() }));
        assert_eq!(state(&a).0, w::writing());
        assert_eq!(began(&a), Some(1_000));
        assert_eq!((elapsed(42_400), elapsed(187_000), elapsed(3_900_000)), ("42 с".into(), "3 мин 7 с".into(), "1 ч 5 мин".into()));
    }

    /// Chat 196, 2026-11-11: eleven minutes into a turn, a ToolSearch ended
    /// and the line said «Думает над результатом · 11 мин 21 с», as if the
    /// agent had hung there. The bookkeeping does not set a state, and the
    /// time is the state's, the turn's after it.
    #[test]
    fn a_long_turn_is_not_a_long_thought() {
        let mut a = app();
        let push = |a: &mut BrainApp, at, item| a.transcript.push(Entry { seq: 0, at, item });
        let agent = |event| Item::Agent { event };
        let t0 = 1_000_000;
        push(&mut a, t0, Item::user("разбери падения"));
        assert_eq!(told(&a, t0 + 5_000), "Думает · 5 с", "a short turn shows its time once");
        push(&mut a, t0 + 671_000, agent(Event::ToolStarted { id: "b".into(), tool: Tool::Command { command: "sleep 100".into(), cwd: None } }));
        push(&mut a, t0 + 671_500, agent(Event::ToolFinished { id: "b".into(), ok: false, output: "Blocked: sleep 100".into() }));
        assert_eq!(told(&a, t0 + 673_500), "Думает над результатом · 2 с (всего 11 мин 13 с)");
        push(&mut a, t0 + 672_000, agent(Event::Thinking { id: "k".into(), delta: "Значит, ".into() }));
        push(&mut a, t0 + 674_000, agent(Event::Thinking { id: "k".into(), delta: "в фоне.".into() }));
        push(&mut a, t0 + 680_000, agent(Event::ToolStarted { id: "s".into(), tool: Tool::Other { name: "ToolSearch".into(), input: serde_json::Value::Null } }));
        push(&mut a, t0 + 680_200, agent(Event::ToolFinished { id: "s".into(), ok: true, output: String::new() }));
        assert_eq!(state(&a).0, w::thinking(), "the bookkeeping's end is not a result to think over");
        assert_eq!(told(&a, t0 + 681_000), "Думает · 9 с (всего 11 мин 21 с)", "the thought is timed from its first piece");
        push(&mut a, t0 + 682_000, agent(Event::ToolStarted { id: "m".into(), tool: Tool::Command { command: "tail -f log".into(), cwd: None } }));
        assert_eq!(told(&a, t0 + 685_000), "$ tail -f log · 3 с (всего 11 мин 25 с)");
    }

    /// Task 541, 2026-11-18: the answer was written whole, the service said
    /// the turn stalled, and the line still said «Пишет ответ · 31 мин». The
    /// stall is the state, timed from the agent's last step; its next step
    /// takes it back. The window reads the typed event, never its words.
    #[test]
    fn a_stalled_turn_says_no_progress_until_the_agent_moves() {
        let mut a = app();
        let push = |a: &mut BrainApp, at, item| a.transcript.push(Entry { seq: 0, at, item });
        let agent = |event| Item::Agent { event };
        let t0 = 1_000_000;
        push(&mut a, t0, Item::user("сверь требования"));
        push(&mut a, t0 + 20_000, agent(Event::Text { id: "m".into(), delta: "Требования ".into() }));
        push(&mut a, t0 + 32_000, agent(Event::Text { id: "m".into(), delta: "переданы.".into() }));
        push(&mut a, t0 + 332_000, agent(Event::Stalled));
        push(&mut a, t0 + 400_000, agent(Event::Mcp { servers: Vec::new() }));
        assert_eq!(told(&a, t0 + 1_904_000), "Нет вестей от агента · 31 мин 12 с", "not «Пишет ответ»");
        push(&mut a, t0 + 1_905_000, agent(Event::Text { id: "m2".into(), delta: "И ещё.".into() }));
        assert_eq!(told(&a, t0 + 1_907_000), "Пишет ответ · 2 с (всего 31 мин 47 с)", "it moves again, timed from the new words");
        // A step left running when it stalled is not what it does now either.
        push(&mut a, t0 + 1_906_000, agent(Event::ToolStarted { id: "b".into(), tool: Tool::Other { name: "mcp__nova__screenshot".into(), input: serde_json::Value::Null } }));
        push(&mut a, t0 + 2_206_000, agent(Event::Stalled));
        assert_eq!(state(&a), (w::no_progress().into(), t0 + 1_906_000));
        // A step that names no state after it: it works on, timed from that step.
        let mut b = app();
        push(&mut b, t0, Item::user("сверь"));
        push(&mut b, t0 + 1_000, agent(Event::Text { id: "m".into(), delta: "Готово.".into() }));
        push(&mut b, t0 + 301_000, agent(Event::Stalled));
        push(&mut b, t0 + 400_000, agent(Event::Plan { items: Vec::new() }));
        assert_eq!(state(&b), (w::thinking().into(), t0 + 400_000));
    }
}
