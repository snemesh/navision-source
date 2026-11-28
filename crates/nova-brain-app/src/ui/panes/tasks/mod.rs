// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Фоновые задачи»: the work of the session that runs beside its turn, as Claude
//! Code's `/tasks` — every job (a command sent to the background, a
//! subagent) with its state, the running ones with «Остановить» (its
//! `stop_task`), and under them the agent's plan, its steps with theirs.
//! What it shows is the journal's ([`nova_brain::work::jobs`],
//! [`BrainApp::plan`]): nothing is read or asked while it is closed.

use crate::words::transcript as w;
use super::super::chips::GAP;
use super::{BrainAction, Pane, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::layout::PaneId;
use nova_brain::work::Act;
use nova_brain::{BrainApp, JobKind, JobState, PlanStatus};
use nova_brain::work::Job;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle};

pub(super) struct Tasks;

pub(crate) const ID: PaneId = PaneId("tasks");

/// A job's or a step's row.
const ROW: f32 = 36.0;
const LABEL: f32 = 28.0;
const PAD: f32 = 16.0;

impl Pane for Tasks {
    fn id(&self) -> PaneId {
        ID
    }
    // Not «Задачи»: that is the sidebar's page of all the agents' work, and
    // two controls of one name are one for a screen reader and `ui_tree`.
    fn title(&self) -> &'static str {
        w::background()
    }
    fn label(&self, app: &BrainApp) -> String {
        match app.jobs().iter().filter(|j| j.state.running()).count() {
            0 => self.title().to_string(),
            n => w::background_n(&crate::words::forge::PENDING.count(n)),
        }
    }
    fn icon(&self) -> Icon {
        Icon::List
    }
    fn draw(&self, b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
        b.hit(r, BrainAction::Pane(ID, String::new()));
        b.clip(Some(r));
        let mut y = r.y + 4.0;
        let x = r.x + PAD;
        let w = r.w - 2.0 * PAD;
        let label = b.ts(11.5, 600, b.text2());
        b.line(x, y, LABEL, w::jobs_label(), label);
        y += LABEL;
        let jobs = shown(app.jobs());
        if jobs.is_empty() {
            let q = b.ts(12.5, 400, b.text2());
            for l in [w::no_jobs_1(), w::no_jobs_2()] {
                b.line(x, y, 20.0, m.ellipsize(l, w, &q), q);
                y += 20.0;
            }
        }
        for job in &jobs {
            if y > r.y + r.h {
                break;
            }
            row(b, job, RectF::new(x, y, w, ROW), m);
            y += ROW + GAP;
        }
        if let Some(plan) = app.plan().filter(|p| !p.is_empty()) {
            y += 10.0;
            b.line(x, y, LABEL, w::agent_plan(), label);
            y += LABEL;
            for item in plan {
                if y > r.y + r.h {
                    break;
                }
                let (icon, color) = match item.status {
                    PlanStatus::Done => (Icon::Check, b.theme.accent.success),
                    PlanStatus::InProgress => (Icon::Spark, b.theme.accent.agent_from),
                    PlanStatus::Pending => (Icon::Ring, b.text2()),
                };
                b.icon(RectF::new(x + 2.0, y + 6.0, 13.0, 13.0), icon, color);
                let st = b.ts(13.0, if item.status == PlanStatus::InProgress { 600 } else { 400 }, if item.status == PlanStatus::Done { b.text2() } else { b.text1() });
                b.line(x + 22.0, y, 25.0, m.ellipsize(&item.text, w - 22.0, &st), st);
                y += 25.0;
            }
        }
        b.clip(None);
    }
}

/// The jobs in the order shown: running first, then the rest, each part
/// newest first.
fn shown(mut jobs: Vec<Job>) -> Vec<Job> {
    jobs.reverse();
    jobs.sort_by_key(|j| !j.state.running());
    jobs
}

/// What a job's state reads as.
fn state(job: &Job) -> String {
    let word = match job.state {
        JobState::Running => w::job_running(),
        JobState::Done => w::job_done(),
        JobState::Failed => w::job_failed(),
        JobState::Stopped => w::job_stopped(),
        JobState::Ended => w::job_ended(),
    };
    match job.steps {
        0 => word.to_string(),
        n => format!("{word} · {}", w::STEPS.count(n as usize)),
    }
}

/// A job's row: its glyph, what it does, its state, «Остановить» while it runs.
fn row(b: &mut B, job: &Job, r: RectF, m: &mut dyn Measure) {
    b.frost("task", r, 10.0);
    let icon = match job.kind {
        JobKind::Command => Icon::Terminal,
        JobKind::Agent => Icon::Spark,
        JobKind::Other => Icon::Clock,
    };
    b.icon(RectF::new(r.x + 10.0, r.y + (r.h - 15.0) / 2.0, 15.0, 15.0), icon, b.text2());
    let mut right = r.x + r.w - 8.0;
    if job.state.running() {
        let stop = Button::new(w::stop(), Size::S);
        let bw = stop.width(m);
        right -= bw;
        b.button("task-stop", right, r.y + (r.h - Size::S.height()) / 2.0, stop, BrainAction::Work(Act::StopJob(job.id.clone())), m);
        right -= 8.0;
    }
    let state = state(job);
    let ss = match job.state {
        JobState::Failed => b.ts(12.0, 500, b.theme.accent.danger),
        JobState::Running => b.ts(12.0, 500, b.theme.accent.agent_from),
        _ => b.ts(12.0, 400, b.text2()),
    };
    let sw = m.text_width(&state, &ss);
    right -= sw;
    b.line(right, r.y, r.h, state, ss);
    let ts = b.ts(13.0, 500, b.text1());
    let title = if job.title.is_empty() { job.id.as_str() } else { job.title.as_str() };
    b.line(r.x + 32.0, r.y, r.h, m.ellipsize(title, (right - 10.0 - r.x - 32.0).max(30.0), &ts), ts);
    if job.state.running() {
        let c = b.theme.accent.agent_from;
        b.plate("task-now", RectF::new(r.x + 3.0, r.y + r.h / 2.0 - 2.5, 5.0, 5.0), PlateStyle::fill(2.5, c, c));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: &str, state: JobState, steps: u32) -> Job {
        Job { id: id.into(), kind: JobKind::Command, title: id.into(), state, call: None, steps, output: None }
    }

    #[test]
    fn running_jobs_come_first_newest_first() {
        let order: Vec<String> = shown(vec![job("a", JobState::Done, 0), job("b", JobState::Running, 0), job("c", JobState::Stopped, 0), job("d", JobState::Running, 2)]).into_iter().map(|j| j.id).collect();
        assert_eq!(order, ["d", "b", "c", "a"]);
        assert_eq!(state(&job("d", JobState::Running, 2)), "идёт · 2 шага");
        assert_eq!(state(&job("x", JobState::Stopped, 0)), w::job_stopped());
    }
}
