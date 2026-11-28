// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Задачи» page in place of the chat, as Claude Code's agent view:
//! the dispatcher on a card (its last word, «Открыть разговор», a line to
//! give it a task), the groups to filter by, and all the agents' work in
//! its group — the dispatchers' tasks and the user's own chats, on any
//! model, and the archive — what it waits for, how far it got, what it
//! answered, where it came from and who does it, with what can be done to
//! it without opening it. What it lists is [`nova_brain::tasks`]; nothing
//! here moves, so it draws only when the list, the archive, a brief or the
//! wheel changes it. A page taller than the window scrolls (#2152).

use crate::words::pages as w;
use super::header::{rests, watches};
use super::{g, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::tasks::board::{self, Filter, Group, Row, Tone};
use nova_brain::words::snooze as snooze_words;
use nova_brain::{BrainApp, Decision};
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint};
use nova_theme::Color;

/// What a press on the page does.
#[derive(Debug, Clone, PartialEq)]
pub enum TasksAction {
    /// «Готово»: back to the chat.
    Close,
    /// The dispatcher's conversation (started now if there is none).
    Talk,
    /// A task's row: its conversation.
    Open(u64),
    /// Answer a task's lone permission: the task, the approval.
    Answer(u64, String, Decision),
    Stop(u64),
    Archive(u64),
    /// Bring an archived session back.
    Reopen(u64),
    /// «Удалить навсегда…» of an archived one: the card that asks first.
    Delete(u64),
    Filter(Filter),
    /// Dispatcher `.0` rests (`true`) or follows its tasks.
    Rest(u64, bool),
    /// «Отложить»: the menu of times for the task, at its button.
    Snooze(u64),
    /// «Вернуть»: a snoozed task is back now.
    Unsnooze(u64),
}

const WIDTH: f32 = 720.0;
const CARD: f32 = 112.0;
const ROW: f32 = 58.0;
const GAP: f32 = 6.0;
const HEAD: f32 = 26.0;
/// How far a subtask stands right of the task that started it.
const SUB: f32 = 28.0;
/// The least a task's name keeps beside its buttons and time (a few
/// words): with less, the buttons go under it (#2166).
const NAME_LEAST: f32 = 160.0;
/// From a row's left edge to its name, past the mark.
const TEXT: f32 = 42.0;

/// The page in `main`, scrolled by `app.tasks.scroll` (kept between its
/// start and its end here); `now`: Unix ms, for «5 мин».
pub(super) fn page(b: &mut B, app: &mut BrainApp, main: RectF, now: i64, m: &mut dyn Measure) {
    b.hit(main, BrainAction::Transcript);
    let top = main.y + 14.0;
    let end = b.reach(|aside| draw(aside, app, main, top, now, m));
    // The page ends a little past what it draws, as it starts a little under the top.
    let full = end - main.y + 16.0;
    app.tasks.scroll = app.tasks.scroll.clamp(0.0, (full - main.h).max(0.0));
    b.clip(Some(main));
    draw(b, app, main, top - app.tasks.scroll, now, m);
    b.clip(None);
}

/// The page drawn from `y` down in `main`; returns where it ends. Rows out
/// of `main` are only counted: a long list costs what the window shows.
fn draw(b: &mut B, app: &BrainApp, main: RectF, mut y: f32, now: i64, m: &mut dyn Measure) -> f32 {
    let w = (main.w - 2.0 * g::PAD).min(WIDTH);
    let x = main.x + (main.w - w) / 2.0;
    // What the tasks leave on the disk: their worktrees, builds, branches.
    let free = Button::new(nova_brain::words::reclaim::title(), Size::M).icon(Icon::Hdd);
    let mut buttons = vec![("tp-free", free, BrainAction::Reclaim(super::reclaim_page::ReclaimAct::Show))];
    if let Some(d) = app.system_dispatcher() {
        let (word, icon) = if d.rest { (rests(), Icon::Moon) } else { (watches(), Icon::Eye) };
        buttons.push(("tp-rest", Button::new(word, Size::M).icon(icon), BrainAction::Tasks(TasksAction::Rest(d.id, !d.rest))));
    }
    buttons.push(("tp-done", Button::new(w::done(), Size::M), BrainAction::Tasks(TasksAction::Close)));
    y = super::page_head::head(b, w::tasks(), buttons, x, y, w, m);
    let ss = b.ts(12.5, 400, b.text2());
    for r in nova_paint::wrap::ranges(w::about_tasks(), w, &ss, m) {
        b.line(x, y, 18.0, w::about_tasks()[r].trim(), ss);
        y += 18.0;
    }
    y += 14.0;
    card(b, app, RectF::new(x, y, w, CARD), m);
    y += CARD + 14.0;
    let rows = app.task_rows(now);
    let counts = board::counts(&rows);
    y = chips(b, app.tasks.filter, counts, RectF::new(x, y, w, 0.0), m) + 14.0;
    if rows.is_empty() {
        let st = b.ts(13.5, 400, b.text2());
        b.said(RectF::new(x, y, w - 4.0, 22.0), w::no_work(), w::no_work(), st);
        return y + 22.0;
    }
    let shown = shown_rows(rows, app.tasks.filter);
    // The chosen group emptied (its last one archived or brought back): say so.
    if shown.is_empty() {
        let st = b.ts(13.5, 400, b.text2());
        b.said(RectF::new(x, y, w - 4.0, 22.0), w::none_in_group(), w::none_in_group(), st);
        return y + 22.0;
    }
    let seen = |y: f32, h: f32| y + h > main.y && y < main.y + main.h;
    for group in Group::ALL {
        let of: Vec<&Row> = shown.iter().filter(|r| r.place == group).collect();
        if of.is_empty() {
            continue;
        }
        let hs = b.ts(12.0, 600, b.p.text_tertiary);
        let (mut prev, mut prev_h) = (0, ROW);
        b.line(x + 2.0, y, HEAD, format!("{} · {}", group.label(), of.iter().filter(|r| r.group == group).count()), hs);
        y += HEAD;
        for r in of {
            let indent = SUB * r.depth as f32;
            let fit = Fit::new(b, app, r, w - indent, now, m);
            if seen(y, fit.height) {
                if r.depth > 0 {
                    // From the row above: its task's foot, or its sibling's mark.
                    let from = if prev >= r.depth { prev_h - ROW / 2.0 + GAP } else { GAP };
                    thread(b, x + indent - SUB / 2.0, y - from, from + ROW / 2.0);
                }
                row(b, app, r, &fit, RectF::new(x + indent, y, w - indent, fit.height), m);
            }
            (prev, prev_h) = (r.depth, fit.height);
            y += fit.height + GAP;
        }
        y += 8.0;
    }
    y
}

fn shown_rows(rows: Vec<Row<'_>>, filter: Filter) -> Vec<Row<'_>> {
    // In tree order, each level records how many visible ancestors it has.
    let mut depths = Vec::new();
    let mut shown = Vec::new();
    for mut row in rows {
        depths.truncate(row.depth);
        let depth = depths.last().copied().unwrap_or(0);
        let visible = filter.shows(row.group);
        depths.push(depth + usize::from(visible));
        if visible {
            row.depth = depth;
            if let Filter::Only(group) = filter {
                row.place = group;
            }
            shown.push(row);
        }
    }
    shown
}

/// The dispatcher's card: its spark, name and model, its last word, the
/// way to its conversation, and the line that gives it a task.
fn card(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    b.frost("tp-card", r, 16.0);
    let d = app.system_dispatcher();
    let orb = RectF::new(r.x + 16.0, r.y + 14.0, 34.0, 34.0);
    b.gradient("tp-orb", orb, (0xA890F2, 0x7255D8));
    b.icon(RectF::new(orb.x + 9.0, orb.y + 9.0, 16.0, 16.0), Icon::Spark, Color::WHITE);
    let open = Button::new(if d.is_some() { w::open_talk() } else { w::start_dispatcher() }, Size::M);
    let bw = open.width(m);
    let open = if d.is_none() { open.tint(Tint::Accent(b.theme.accent.chosen[1])) } else { open };
    b.button("tp-talk", r.x + r.w - 14.0 - bw, orb.y + (orb.h - Size::M.height()) / 2.0, open, BrainAction::Tasks(TasksAction::Talk), m);
    let tx = orb.x + orb.w + 12.0;
    let room = (r.x + r.w - 14.0 - bw - 12.0 - tx).max(40.0);
    let ns = b.ts(14.5, 600, b.text1());
    b.line(tx, orb.y - 1.0, 20.0, nova_brain::words::chat::dispatcher(), ns);
    let nw = m.text_width(nova_brain::words::chat::dispatcher(), &ns);
    if let Some(model) = d.and_then(|d| d.model.as_deref()).filter(|m| !m.is_empty()) {
        let ms = b.ts(12.0, 400, b.p.text_tertiary);
        b.line(tx + nw + 8.0, orb.y - 1.0, 20.0, m.ellipsize(model, (room - nw - 8.0).max(0.0), &ms), ms);
    }
    let said = d.and_then(|d| app.tasks.brief(d.id)).map(board::said).filter(|s| !s.is_empty());
    let line = match (d, said) {
        (Some(_), Some(said)) => format!("«{said}»"),
        (Some(_), None) => w::dispatcher_about().into(),
        (None, _) => w::no_dispatcher().into(),
    };
    let ls = b.ts(12.5, 400, b.text2());
    b.line(tx, orb.y + 19.0, 18.0, m.ellipsize(&line, room, &ls), ls);
    // A line like the composer's: it opens the conversation to type or speak in.
    let ask = RectF::new(r.x + 14.0, r.y + r.h - 14.0 - 38.0, r.w - 28.0, 38.0);
    let fill = if b.dark { Color::WHITE.with_alpha(0.06) } else { Color::WHITE.with_alpha(0.70) };
    b.plate("tp-ask", ask, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(12.0, fill, fill) });
    b.hit(ask, BrainAction::Tasks(TasksAction::Talk));
    let ps = b.ts(13.5, 400, b.p.text_tertiary);
    b.line(ask.x + 14.0, ask.y, ask.h, w::give_task(), ps);
    b.icon(RectF::new(ask.x + ask.w - 28.0, ask.y + (ask.h - 16.0) / 2.0, 16.0, 16.0), Icon::ChevronRight, b.text2());
}

/// The groups to filter by, with their counts; returns the y below.
/// The filters from `at`'s corner, wrapping in its width (#2121); returns the y below.
fn chips(b: &mut B, filter: Filter, counts: [usize; Group::ALL.len()], at: RectF, m: &mut dyn Measure) -> f32 {
    let (x, mut y) = (at.x, at.y);
    // «Все» counts what is open: the archive is apart.
    let total: usize = Group::ALL.into_iter().filter(|g| !g.apart()).map(|g| counts[g as usize]).sum();
    let mut cx = x;
    let all = std::iter::once((Filter::All, w::all(total)));
    // «С ошибкой» and «Отложено» only when there is one (or it is chosen): the row stays short.
    let rare = |g: Group| matches!(g, Group::Failed | Group::Snoozed);
    let groups = Group::ALL.into_iter().filter(|g| !rare(*g) || counts[*g as usize] > 0 || filter == Filter::Only(*g));
    let groups = groups.map(|g| (Filter::Only(g), format!("{} · {}", g.label(), counts[g as usize])));
    for (f, label) in all.chain(groups) {
        let chip = Button::new(&label, Size::S);
        let chip = if f == filter { chip.tint(Tint::Accent(b.theme.accent.chosen[1])) } else { chip };
        if cx > x && cx + chip.width(m) > x + at.w {
            (cx, y) = (x, y + Size::S.height() + 6.0);
        }
        cx += b.button("tp-chip", cx, y, chip, BrainAction::Tasks(TasksAction::Filter(f)), m) + 6.0;
    }
    y + Size::S.height()
}

/// How a task's row is laid out in its width: its buttons, how long ago,
/// and whether the buttons stand beside the name or under it — the name
/// keeps [`NAME_LEAST`] (or all of itself) beside them, never a stump like
/// «Исп…» (#2166).
struct Fit {
    buttons: Vec<(&'static str, TasksAction, bool)>,
    when: String,
    under: bool,
    height: f32,
}

impl Fit {
    fn new(b: &B, app: &BrainApp, r: &Row, width: f32, now: i64, m: &mut dyn Measure) -> Fit {
        let buttons = buttons(app, r);
        let when = board::ago(now, r.info.updated);
        let ww = m.text_width(&when, &b.ts(12.0, 400, b.p.text_tertiary));
        let bw: f32 = buttons.iter().map(|(label, ..)| Button::new(label, Size::S).width(m) + 6.0).sum();
        let name = m.text_width(&name(r), &b.ts(14.0, 500, b.text1()));
        // Half a pixel of slack: a name exactly as wide as its room keeps its last letter.
        let under = width - 12.0 - bw - ww - 16.0 - TEXT < name.min(NAME_LEAST) + 0.5;
        let height = if under { ROW + Size::S.height() + 2.0 } else { ROW };
        Fit { buttons, when, under, height }
    }
}

/// What can be done to a task from its row, right to left; `true`: the main one.
fn buttons(app: &BrainApp, r: &Row) -> Vec<(&'static str, TasksAction, bool)> {
    let id = r.info.id;
    let approval = r.approval().filter(|a| !app.tasks.answered(a));
    match r.group {
        Group::Waiting => match approval {
            Some(a) => vec![(w::refuse(), TasksAction::Answer(id, a.to_string(), Decision::Deny), false), (w::allow(), TasksAction::Answer(id, a.to_string(), Decision::Allow), true)],
            None => vec![(w::open(), TasksAction::Open(id), true)],
        },
        Group::Working => vec![(w::stop(), TasksAction::Stop(id), false), (snooze_words::snooze(), TasksAction::Snooze(id), false)],
        Group::Failed | Group::Done => vec![(w::archive(), TasksAction::Archive(id), false), (snooze_words::snooze(), TasksAction::Snooze(id), false)],
        Group::Snoozed => vec![(w::reopen(), TasksAction::Unsnooze(id), false)],
        Group::Archived => vec![(nova_brain::words::erase::delete_forever(), TasksAction::Delete(id), false), (w::reopen(), TasksAction::Reopen(id), false)],
    }
}

/// A task's name as its row shows it.
fn name(r: &Row) -> String {
    if r.info.title.trim().is_empty() { w::new_task().to_string() } else { nova_brain::title::shown(&r.info.title) }
}

/// A task's row: its mark, name and where it runs, its line, how long
/// ago, and its buttons (beside the name, or under it in a narrow window:
/// [`Fit`]); a press elsewhere on it opens it.
fn row(b: &mut B, app: &BrainApp, r: &Row, fit: &Fit, at: RectF, m: &mut dyn Measure) {
    b.frost("tp-row", at, 14.0);
    // An archived one is not in the list to open: «Вернуть» brings it back.
    if r.group != Group::Archived {
        b.hit(at, BrainAction::Tasks(TasksAction::Open(r.info.id)));
    }
    mark(b, r.group, RectF::new(at.x + 14.0, at.y + (ROW - 16.0) / 2.0, 16.0, 16.0));
    let mut right = at.x + at.w - 12.0;
    let by = if fit.under { at.y + ROW - 6.0 } else { at.y + (ROW - Size::S.height()) / 2.0 };
    for (label, action, main) in &fit.buttons {
        let button = Button::new(label, Size::S);
        let button = if *main { button.tint(Tint::Accent(b.theme.accent.chosen[1])) } else { button };
        right -= button.width(m);
        b.button("tp-row-btn", right, by, button, BrainAction::Tasks(action.clone()), m);
        right -= 6.0;
    }
    if fit.under {
        right = at.x + at.w - 12.0;
    }
    let ws = b.ts(12.0, 400, b.p.text_tertiary);
    let ww = m.text_width(&fit.when, &ws);
    b.line(right - 4.0 - ww, at.y, ROW, fit.when.clone(), ws);
    right -= ww + 16.0;
    let tx = at.x + TEXT;
    let room = (right - tx).max(40.0);
    let name = name(r);
    let ns = b.ts(14.0, 500, b.text1());
    let name = m.ellipsize(&name, room, &ns);
    let nw = m.text_width(&name, &ns);
    // The archive has no brief: it says what it was.
    let line = if r.group == Group::Archived { w::archived_line().to_string() } else { r.line.0.clone() };
    // Without a line under it, the name stands in the middle.
    let ny = if line.is_empty() { at.y + (ROW - 20.0) / 2.0 } else { at.y + 9.0 };
    b.line(tx, ny, 20.0, name, ns);
    // Where it came from (a task that repeats: how often), who does it, where.
    let from = match &r.info.repeat {
        Some(rep) if rep.paused => w::repeat_paused().to_string(),
        Some(rep) => rep.said().to_lowercase(),
        None => r.source.label().to_string(),
    };
    let tag = format!("{from} · {} · {}", board::who(r.info), where_runs(app, r.info));
    let gs = b.ts(11.5, 400, b.p.text_tertiary);
    if room - nw > 40.0 {
        b.line(tx + nw + 8.0, ny + 1.0, 20.0, m.ellipsize(&tag, room - nw - 8.0, &gs), gs);
    }
    let color = match r.line.1 {
        Tone::Plain => b.text2(),
        Tone::Warn => b.theme.accent.warning,
        Tone::Error => b.theme.accent.danger,
    };
    let ls = b.ts(12.5, 400, color);
    b.line(tx, at.y + 29.0, 18.0, m.ellipsize(&line, room, &ls), ls);
}

/// The line down to a subtask's row at `x`, from `y` down `h` (the row's
/// middle), with the twig to the row.
fn thread(b: &mut B, x: f32, y: f32, h: f32) {
    let c = b.p.line;
    b.plate("tp-thread", RectF::new(x, y, 1.0, h + 0.5), PlateStyle::fill(0.0, c, c));
    b.plate("tp-twig", RectF::new(x, y + h, SUB / 2.0 - 2.0, 1.0), PlateStyle::fill(0.0, c, c));
}

/// Where a task runs: its project, else its folder.
fn where_runs(app: &BrainApp, s: &nova_brain::SessionInfo) -> String {
    if let Some(p) = s.project.as_deref().and_then(|id| app.known_project(id)) {
        return p.name;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    match s.cwd.strip_prefix(&home) {
        Some("") | Some("/") => nova_brain::tree::system().into(),
        Some(rest) => format!("~{rest}"),
        None => s.cwd.clone(),
    }
}

/// What the task needs, at `r`: an amber dot waiting, the agent's ring at
/// work (still: no frame a second for it), a red dot failed, a check
/// done, a grey dot archived.
fn mark(b: &mut B, group: Group, r: RectF) {
    let a = &b.theme.accent;
    let (from, to, warning, success, danger) = (a.agent_from, a.agent_to, a.warning, a.success, a.danger);
    match group {
        Group::Working => {
            let ring = RectF::new(r.x + 2.0, r.y + 2.0, 12.0, 12.0);
            b.icon(ring, Icon::Ring, to.with_alpha(0.35));
            b.icon(ring, Icon::Arc(200), from);
        }
        Group::Waiting | Group::Failed => {
            let c = if group == Group::Failed { danger } else { warning };
            let soft = c.with_alpha(0.18);
            b.plate("tp-halo", RectF::new(r.x + 1.5, r.y + 1.5, 13.0, 13.0), PlateStyle::fill(6.5, soft, soft));
            b.plate("tp-dot", RectF::new(r.x + 4.5, r.y + 4.5, 7.0, 7.0), PlateStyle::fill(3.5, c, c));
        }
        // Put away: the clock it comes back by, quiet.
        Group::Snoozed => b.icon(RectF::new(r.x + 1.0, r.y + 1.0, 14.0, 14.0), Icon::Clock, b.p.text_tertiary),
        Group::Archived => {
            let c = b.p.text_tertiary;
            b.plate("tp-dot", RectF::new(r.x + 4.5, r.y + 4.5, 7.0, 7.0), PlateStyle::fill(3.5, c, c));
        }
        Group::Done => b.icon(RectF::new(r.x + 1.0, r.y + 1.0, 14.0, 14.0), Icon::Check, success),
    }
}
