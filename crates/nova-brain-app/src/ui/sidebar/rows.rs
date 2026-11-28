// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session's row, one line of 30 px as Claude Code's: its name, set in
//! under its group's, and at the right what it is doing — the agent's ring
//! at work, an amber dot waiting for the user, a green check done while no
//! one looked, a violet ↶ back from «Отложено» — or, idle, how long ago it was last touched. The open
//! chat's row is tinted with the accent, the one under the pointer is a
//! quiet grey; a task that repeats has ↻ before its name. The dispatcher's row carries its spark and how its tasks
//! go, and folds them; a task's row, set in under it on a thread, shows
//! how far its own plan has got.

use crate::words::side as w;
use super::{BrainAction, STEP, TEXT};
use crate::ui::B;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::tree::{tasks_of, Fold};
use nova_brain::{title, BrainApp, Role, SessionInfo, State};
use nova_paint::{Icon, PlateStyle};
use nova_theme::Color;

/// The dispatcher's spark: a disc this big, in the middle of its row.
const SPARK: f32 = 18.0;
/// The thread runs under the middle of the dispatcher's spark.
const THREAD_X: f32 = 16.0;

/// Where a parent's tasks hang: the thread's x from the list's left and how
/// far their rows are set in. A chat's subtasks hang from under the middle of
/// its triangle, in the gutter left of its name, and start at its row's
/// bottom edge, not in its tint; a dispatcher's hang from its spark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rail {
    thread: f32,
    indent: f32,
    /// Whether the first task's thread reaches up into its parent's row, to
    /// the dispatcher's spark; a chat's tint the thread must not enter.
    hang: bool,
}

impl Rail {
    /// Under the dispatcher's spark.
    pub(super) const DISPATCHER: Rail = Rail { thread: THREAD_X, indent: THREAD_X + 12.0, hang: true };
    /// Under the spark of a project's dispatcher in its group: a `STEP` in
    /// from the top's, as it stands in from its project's head.
    pub(super) const HOME: Rail = Rail { thread: THREAD_X + STEP, indent: THREAD_X + STEP + 12.0, hang: true };
    /// Under the middle of a chat's triangle (`CARET_X`).
    pub(super) const CHAT: Rail = Rail { thread: CARET_X, indent: CARET_X + 18.0, hang: false };

    /// The rail for the tasks of a session in `role`; `home`: it stands in
    /// a project's group, not on top.
    pub(super) fn of(role: Role, home: bool) -> Rail {
        match (role == Role::Dispatcher, home) {
            (true, true) => Rail::HOME,
            (true, false) => Rail::DISPATCHER,
            (false, _) => Rail::CHAT,
        }
    }
}
/// The middle of a chat's triangle that folds its subtasks, in the gutter
/// left of its name (`TEXT`): where a project head's folder stands.
const CARET_X: f32 = 18.0;
/// The mark at a row's right.
const MARK: f32 = 16.0;

/// A raised tile (`--lift`): `fill` with a hairline and a soft drop.
pub(super) fn lift(b: &mut B, tag: &str, r: RectF, fill: Color) {
    let (border, drop) = if b.dark { (Color::WHITE.with_alpha(0.10), Color::hex(0x000000).with_alpha(0.30)) } else { (Color::hex(0x28286E).with_alpha(0.12), Color::hex(0x1E1E50).with_alpha(0.07)) };
    b.drops(tag, r, 8.0, &[(1.0, 2.0, 0.0, drop)]);
    b.plate(tag, r, PlateStyle { ring: border, ring_w: 0.5, ..PlateStyle::fill(8.0, fill, fill) });
}

/// The thread from the parent down to the task whose row is at `y`, `row`
/// high, on `rail`; `first`: it starts at the parent, `last`: it ends in
/// this one's twig. The twig leaves the thread on a rounded bend, as Claude
/// Code's tree does: thread, bend and twig are one picture (`Icon::Branch`,
/// drawn for a row of `BRANCH` px), so they meet without a seam.
pub(super) fn thread(b: &mut B, x: f32, (y, row, parent): (f32, f32, f32), rail: Rail, (first, last): (bool, bool)) {
    // Stronger than a hairline: it is what says whose task this is.
    let c = b.p.text_tertiary.with_alpha(0.7);
    let tx = x + rail.thread;
    if first && rail.hang {
        // From the spark's bottom edge, wherever the parent's row (`parent`
        // high, the spark in its middle) puts it; a pixel under the spark's
        // round bottom, so no seam shows at a fractional scale.
        let hang = (parent - SPARK) / 2.0 + 1.0;
        b.plate("side-thread", RectF::new(tx - 0.5, y - hang, 1.0, hang), PlateStyle::fill(0.0, c, c));
    }
    // The picture's thread is 2 px in from its left.
    b.icon(RectF::new(tx - 2.0, y + (row - BRANCH) / 2.0, BRANCH, BRANCH), Icon::Branch(last), c);
}

/// The row `Icon::Branch` is drawn for: a task's (`LINE`). Its twig ends
/// 10 px past the thread, so a task's row starts 12 px past it.
const BRANCH: f32 = 30.0;

/// Session `s`'s row in `r` (the list's width); `task`: the rail it hangs
/// on under its parent; `grouped`: it stands in a group, under its head.
pub(super) fn row(b: &mut B, app: &BrainApp, s: &SessionInfo, r: RectF, task: Option<Rail>, grouped: bool, m: &mut dyn Measure) {
    let r = match task {
        Some(rail) => RectF::new(r.x + rail.indent, r.y, r.w - rail.indent, r.h),
        None => r,
    };
    let task = task.is_some();
    // The tasks' page in place of the chat: it is what is open, not the chat.
    let selected = app.current == Some(s.id) && !app.tasks_page_open() && !app.kit_open();
    if selected {
        super::open(b, "side-sel", r);
    } else {
        super::lit(b, "side-lit", r);
    }
    b.hit(r, BrainAction::Select(s.id));
    let done = app.sidebar.unseen.has(s.id) && !selected;
    let failed = done && app.sidebar.unseen.failed(s.id);
    let back = app.sidebar.unseen.back(s.id) && !selected;
    let mut right = r.x + r.w - 10.0;
    let at = RectF::new(right - MARK, r.y + (r.h - MARK) / 2.0, MARK, MARK);
    // Stopped by the limit, going on by itself: a clock, not «не получилось».
    let planned = s.resume_at.is_some() && !matches!(s.state, State::Working | State::Waiting);
    let marked = match planned {
        true => {
            b.icon(RectF::new(at.x + 2.0, at.y + 2.0, MARK - 4.0, MARK - 4.0), Icon::Clock, b.p.text_tertiary);
            true
        }
        // Its subtasks folded away: one that waits for the user marks it.
        false => {
            let hidden = !task && app.sidebar.folds.is_folded(&Fold::Tasks(s.id)) && tasks_of(&app.sessions, s.id).waiting > 0;
            // A question asked in words waits as a card does (#1280).
            mark(b, if hidden || s.waits_for_user() { State::Waiting } else { s.state }, (done, failed, back), at)
        }
    };
    if marked {
        right -= MARK + 6.0;
    }
    if selected {
        let x = RectF::new(right - 20.0, r.y + (r.h - 20.0) / 2.0, 20.0, 20.0);
        b.icon(RectF::new(x.x + 4.0, x.y + 4.0, 12.0, 12.0), Icon::Close, b.text2());
        b.hit(x, BrainAction::Close(s.id));
        right -= 26.0;
    }
    if s.role == Role::Dispatcher {
        return dispatcher(b, app, s, (r, right), grouped, m);
    }
    // A chat's subtasks fold under it, as a dispatcher's tasks.
    if !task && tasks_of(&app.sessions, s.id).total > 0 {
        caret(b, app, s.id, r);
    }
    // How far the agent's own plan has got: «3/7».
    if let Some(p) = app.progress(s) {
        let ps = b.mono(11.5, if p.done == p.total { b.theme.accent.success } else { b.p.text_tertiary });
        let label = format!("{}/{}", p.done, p.total);
        let w = m.text_width(&label, &ps);
        b.line(right - w, r.y, r.h, label, ps);
        right -= w + 8.0;
    }
    // Idle, how long ago it was touched, quietly: the list reads by time.
    if !marked && !selected && s.updated > 0 {
        let ts = b.ts(11.5, 400, b.p.text_tertiary);
        let ago = super::history::ago(super::clock().now_ms - s.updated);
        let w = m.text_width(&ago, &ts);
        b.line(right - w, r.y, r.h, ago, ts);
        right -= w + 8.0;
    }
    let name = if s.title.trim().is_empty() { w::new_session().to_string() } else { title::shown(&s.title) };
    // A task reads a step below its parent: a size smaller, a shade softer.
    let ts = match task {
        true => b.ts(13.0, if selected { 600 } else { 400 }, if selected { b.text1() } else { b.text2() }),
        false => b.ts(13.5, if selected { 600 } else { 400 }, b.text1()),
    };
    let mut x = if task { r.x + 10.0 } else { r.x + TEXT };
    // A task that repeats: ↻ before its name, faint while paused.
    if let Some(rep) = &s.repeat {
        let c = b.p.text_tertiary.with_alpha(if rep.paused { 0.5 } else { 1.0 });
        b.icon(RectF::new(x, r.y + (r.h - 12.0) / 2.0, 12.0, 12.0), Icon::Restart, c);
        x += 18.0;
    }
    b.line(x, r.y, r.h, m.ellipsize(&name, right - x, &ts), ts);
}

/// The dispatcher's row in `r`, its text up to `right`: its spark,
/// «Диспетчер», how its tasks go, and the triangle that folds them. In its
/// project's group (`grouped`) its tasks are the group's chats: no triangle,
/// and the head already names the project.
fn dispatcher(b: &mut B, app: &BrainApp, s: &SessionInfo, (r, mut right): (RectF, f32), grouped: bool, m: &mut dyn Measure) {
    // The dispatcher's mark: the spark of the voice of NovaOS.
    let rail = if grouped { Rail::HOME } else { Rail::DISPATCHER };
    let orb = RectF::new(r.x + rail.thread - SPARK / 2.0, r.y + (r.h - SPARK) / 2.0, SPARK, SPARK);
    b.gradient("side-orb", orb, (0xA890F2, 0x7255D8));
    b.icon(RectF::new(orb.x + 4.0, orb.y + 4.0, 10.0, 10.0), Icon::Spark, Color::WHITE);
    let tasks = tasks_of(&app.sessions, s.id);
    if tasks.total > 0 && !grouped {
        right -= folder(b, app, s.id, r, right);
    }
    let x = orb.x + orb.w + 9.0;
    let ts = b.ts(14.0, 600, b.text1());
    // A project's dispatcher on top names its project.
    let name = match s.project.as_deref().and_then(|id| app.known_project(id)).filter(|_| !grouped) {
        Some(p) => w::dispatcher_of(&p.name),
        None => nova_brain::words::chat::dispatcher().to_string(),
    };
    let color = if tasks.waiting > 0 { b.theme.accent.warning } else { b.p.text_tertiary };
    let ls = b.ts(12.0, 400, color);
    // The name stays readable (#2233): the count gives way, shorter and shorter
    // («3 · 1», «1»). The name is whole when it can be; else «Диспетчер» is
    // (a project's long name after it is cut); else the count is left out.
    let room = (right - x).max(24.0);
    let word = m.text_width(nova_brain::words::chat::dispatcher(), &ts);
    let full = m.text_width(&name, &ts);
    let options: Vec<String> = std::iter::once(tasks.label()).chain(tasks.shorter()).filter(|l| !l.is_empty()).collect();
    let mut fits = |keep: f32| options.iter().find(|l| keep + 8.0 + m.text_width(l, &ls) <= room).cloned();
    let label = fits(full).or_else(|| fits(full.min(word)));
    let label = label.unwrap_or_default();
    let gap = if label.is_empty() { 0.0 } else { m.text_width(&label, &ls) + 8.0 };
    let name = m.ellipsize(&name, (room - gap).max(24.0), &ts);
    let w = m.text_width(&name, &ts);
    b.line(x, r.y, r.h, name, ts);
    if !label.is_empty() {
        b.line(x + w + 8.0, r.y, r.h, label, ls);
    }
}

/// The triangle that folds the tasks under session `id`, its right edge at
/// `right` in row `r`; the room it took.
fn folder(b: &mut B, app: &BrainApp, id: u64, r: RectF, right: f32) -> f32 {
    let fold = Fold::Tasks(id);
    let folded = app.sidebar.folds.is_folded(&fold);
    let at = RectF::new(right - 18.0, r.y + (r.h - 18.0) / 2.0, 18.0, 18.0);
    let icon = if folded { Icon::ChevronRight } else { Icon::ChevronDown };
    b.icon(RectF::new(at.x + 4.5, at.y + 4.5, 9.0, 9.0), icon, b.p.text_tertiary);
    b.hit(at, BrainAction::Fold(fold));
    22.0
}

/// The triangle that folds a chat's subtasks, in the gutter left of its
/// name in row `r`: the thread of its tasks hangs from its middle.
fn caret(b: &mut B, app: &BrainApp, id: u64, r: RectF) {
    let fold = Fold::Tasks(id);
    let icon = if app.sidebar.folds.is_folded(&fold) { Icon::ChevronRight } else { Icon::ChevronDown };
    let (cx, cy) = (r.x + CARET_X, r.y + r.h / 2.0);
    b.icon(RectF::new(cx - 5.0, cy - 5.0, 10.0, 10.0), icon, b.text2());
    b.hit(RectF::new(cx - 11.0, cy - 11.0, 22.0, 22.0), BrainAction::Fold(fold));
}

/// What the session is doing, at `r`; false when there is nothing to show.
/// `done`: it stopped unwatched, and whether its turn went wrong; `back`:
/// it came back from «Отложено» unwatched.
fn mark(b: &mut B, state: State, (done, failed, back): (bool, bool, bool), r: RectF) -> bool {
    let a = &b.theme.accent;
    let (from, to, warning, success, danger, nova) = (a.agent_from, a.agent_to, a.warning, a.success, a.danger, a.nova);
    match state {
        State::Working => {
            // The agent's ring, still: it says «at work» without a frame a second.
            let ring = RectF::new(r.x + 2.0, r.y + 2.0, 12.0, 12.0);
            b.icon(ring, Icon::Ring, to.with_alpha(0.35));
            b.icon(ring, Icon::Arc(200), from);
        }
        State::Waiting => {
            let halo = RectF::new(r.x + 1.5, r.y + 1.5, 13.0, 13.0);
            let soft = warning.with_alpha(0.18);
            b.plate("side-halo", halo, PlateStyle::fill(6.5, soft, soft));
            b.plate("side-wait", RectF::new(r.x + 4.5, r.y + 4.5, 7.0, 7.0), PlateStyle::fill(3.5, warning, warning));
        }
        // Not «готово»: a mark of its own shape, not only of its colour.
        _ if failed => b.icon(RectF::new(r.x + 1.0, r.y + 1.0, 14.0, 14.0), Icon::Alert, danger),
        _ if done => b.icon(RectF::new(r.x + 1.0, r.y + 1.0, 14.0, 14.0), Icon::Check, success),
        // As «Вернуть сейчас» in its menu: the accent's ↶.
        _ if back => b.icon(RectF::new(r.x + 1.0, r.y + 1.0, 14.0, 14.0), Icon::Undo, nova),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Variant «Г» of the 2026-11-25 mock-up: a project's dispatcher a `STEP` in from the top's.
    #[test]
    fn the_rails_of_a_dispatcher_on_top_and_in_its_group_differ_by_a_step() {
        assert_eq!(Rail::of(Role::Dispatcher, false), Rail::DISPATCHER);
        assert_eq!(Rail::of(Role::Dispatcher, true), Rail::HOME);
        assert_eq!(Rail::of(Role::Chat, true), Rail::CHAT);
        // The thread under the spark at 22, the task's tile from 34, its text from 44.
        assert_eq!((Rail::HOME.thread, Rail::HOME.indent), (22.0, 34.0));
        assert_eq!((Rail::HOME.thread - Rail::DISPATCHER.thread, Rail::HOME.indent - Rail::DISPATCHER.indent), (STEP, STEP));
        assert_eq!(Rail::HOME.indent + 10.0, 44.0);
    }
}
