// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sessions on the left, as Claude Code's sidebar in NovaOS's frosted
//! glass: «Новая сессия», «Поиск», «Задачи», «Новый проект» at the top
//! ([`top`]), then the dispatcher first with its tasks under it, and the
//! chats by group under a quiet «Проекты» — a head with the project's
//! folder and its name that folds them (a project's has «⋯», its menu,
//! and «+», a new session in it, under the pointer), the chats set in under
//! it, a row of 30 px each ([`rows`]), under a hairline while scrolled —
//! and the account with «Профили» at the foot ([`foot`]). The open chat is tinted with the accent, the row
//! under the pointer a quiet grey. The order, the groups and what is
//! folded are the model's (`nova_brain::tree`).

mod archived;
pub(crate) mod arrange;
mod foot;
pub(crate) mod history;
mod rows;
mod top;

use crate::words::side as w;
use super::{BrainAction, ProjectAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::tree::{Clock, Fold, Group, Side};
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};
use nova_theme::Color;

/// Claude Code's rhythm: an item of the top, 32 px; a session's row, 30.
const ROW: f32 = 32.0;
const LINE: f32 = 30.0;
/// A group's head and the space above it.
const HEAD: f32 = 30.0;
const HEAD_GAP: f32 = 8.0;
/// The space above a project's head (a folder of the user's or another
/// computer's): wider than a day's, so projects do not run into each other;
/// a hairline ([`GROUP_LINE`]) stands in the middle of it, between two
/// projects (variant «Г» of the 2026-11-25 sidebar mock-up).
const GROUP_GAP: f32 = 14.0;
/// A project head's name: a size and a weight over the rows under it.
const HEAD_SIZE: f32 = 14.0;
const HEAD_WEIGHT: u16 = 700;
/// How far «Доска проекта» and the project's dispatcher stand in from its
/// head: icon and text both, so they read as the project's, one level down.
const STEP: f32 = 6.0;
/// The hairline between two projects: its inset from the list's edges.
const GROUP_LINE: f32 = 10.0;
/// «Проекты» over the first project's head.
const SECTION: f32 = 30.0;
/// The list's inset from the sidebar's edges.
const INSET: f32 = 8.0;
/// Where a group's name starts, past its folder; its chats' titles start
/// there too, so they read as its.
pub(crate) const TEXT: f32 = 34.0;
/// A project head's «⋯» and «+».
const TOOL: f32 = 22.0;

/// Now and the local time's offset, for the groups.
pub(crate) fn clock() -> Clock {
    let now = jiff::Timestamp::now();
    Clock { now_ms: now.as_millisecond(), offset_s: i64::from(nova_time::zone().to_offset(now).seconds()) }
}

/// The group the sidebar shows with `title` (the first such; projects
/// with no chats too): tests name groups as the user sees them.
#[cfg(test)]
pub(crate) fn titled(app: &BrainApp, title: &str) -> nova_brain::tree::GroupId {
    let heads = app.side(&clock()).into_iter().filter_map(|l| match l {
        Side::Head(h) | Side::HiddenHead(h) => Some(h),
        _ => None,
    });
    heads.chain(app.grouping.heads()).find(|h| h.title == title).unwrap_or_else(|| panic!("no head {title}")).id()
}

pub(super) fn sidebar(b: &mut B, app: &mut BrainApp, r: RectF, m: &mut dyn Measure) {
    b.hit(r, BrainAction::Sidebar);
    // The sidebar's glass: the window's with more of the desk through it
    // (`--side` of the layout), and a hairline at its right.
    let side = if b.dark { Color::hex(0x161828).with_alpha(0.48) } else { Color::hex(0xF0F2FF).with_alpha(0.42) };
    b.plate("side-glass", r, PlateStyle::fill(0.0, side, side));
    let hair = b.p.line;
    b.plate("side-line", RectF::new(r.x + r.w - 1.0, r.y, 1.0, r.h), PlateStyle::fill(0.0, hair, hair));
    let inner = RectF::new(r.x + INSET, r.y, r.w - 2.0 * INSET - 1.0, r.h);
    let top = top::top(b, app, inner, m);
    let foot = foot::foot(b, app, RectF::new(r.x, r.y, r.w - 1.0, r.h), m);
    let list = RectF::new(inner.x, top + 4.0, inner.w, foot - top - 8.0);
    list_of(b, app, list, m);
    // A list scrolled under the top gets a hairline at its edge, as the
    // foot has: a row cut there reads as scrolled, not as broken or as
    // «Новый проект»'s.
    if app.scroll.sidebar + app.scroll.sidebar_over > 0.5 {
        let hair = b.p.line;
        b.plate("side-top-line", RectF::new(r.x, list.y - 1.0, r.w - 1.0, 1.0), PlateStyle::fill(0.0, hair, hair));
    }
    // Inside the column so the transcript cannot cover the drag target.
    let grip = RectF::new(r.x + r.w - 8.0, r.y, 8.0, r.h);
    b.hit(grip, BrainAction::ResizeSidebar);
    if hovered(b, grip) {
        let color = b.theme.accent.nova.with_alpha(0.65);
        let line = RectF::new(r.x + r.w - 3.0, r.y, 3.0, r.h);
        b.plate("side-resize", line, PlateStyle::fill(1.5, color, color));
    }
}

/// The dispatcher with its tasks, then the chats by group, in `list`.
fn list_of(b: &mut B, app: &mut BrainApp, list: RectF, m: &mut dyn Measure) {
    let clock = clock();
    let lines = app.side(&clock);
    let chosen = app.search_chosen(&clock);
    // «Проекты» stands over the first head when it is a project's.
    let projects = |h: &Group| matches!(kind(h), Kind::Folder | Kind::Host);
    let section = lines.iter().position(|l| matches!(l, Side::Head(_))).filter(|&k| matches!(&lines[k], Side::Head(h) if projects(h)));
    // Whether line k stands in a group: past the first head.
    let first_head = lines.iter().position(|l| matches!(l, Side::Head(_) | Side::Hidden { .. } | Side::HiddenHead(_))).unwrap_or(lines.len());
    let heights: Vec<f32> = lines
        .iter()
        .enumerate()
        .map(|(k, l)| match l {
            Side::Head(h) => head_gap(h) + HEAD + if section == Some(k) { SECTION - head_gap(h) } else { 0.0 } + board_line(app, h),
            // A dispatcher on top keeps the top's height; a project's in its group is one of its rows.
            Side::Row(r) if is_dispatcher(app, r.index) && k < first_head => ROW,
            Side::Row(_) | Side::Archived(_) | Side::Cloud(_) => LINE,
            Side::Pasts { .. } | Side::Past(_) => history::height(l),
            Side::Hidden { .. } => arrange::HIDDEN_GAP + arrange::HIDDEN,
            Side::HiddenHead(_) => HEAD,
        })
        .collect();
    let total: f32 = heights.iter().sum();
    app.scroll.sidebar = app.scroll.sidebar.clamp(0.0, (total - list.h).max(0.0));
    if lines.is_empty() {
        let st = b.ts(13.0, 400, b.p.text_tertiary);
        let quiet = if app.search.is_some() { w::nothing_found() } else { w::no_sessions() };
        b.line(list.x + 10.0, list.y + 4.0, ROW, quiet, st);
        return;
    }
    let sessions = app.sessions.clone();
    let mut y = list.y - (app.scroll.sidebar + app.scroll.sidebar_over);
    // Rows the list's edges run through are drawn cut; those within the
    // window's viewer's reach are drawn too.
    let reach = nova_app::reach(list);
    let shows = |at: f32, h: f32| at + h > reach.y + 0.5 && at < reach.y + reach.h - 0.5;
    // The shown heads and where the last group ends, for a dragged head.
    let mut heads: Vec<(String, RectF)> = Vec::new();
    let mut end = y;
    b.clip(Some(list));
    let from = b.out.len();
    // The rail the next tasks hang on: their parent's, the row before them.
    let mut rail = rows::Rail::CHAT;
    // Whether a head was shown before: a project's after it has a hairline above.
    let mut after_head = false;
    for (k, line) in lines.iter().enumerate() {
        let h = heights[k];
        let at = y;
        y += h;
        match line {
            Side::Head(head) => {
                b.ids.item(Some(nova_paint::Ids::key(&head.key())));
                if shows(at, h) {
                    if section == Some(k) {
                        let st = b.ts(11.0, 600, b.p.text_tertiary);
                        b.line(list.x + 10.0, at + HEAD_GAP, SECTION - HEAD_GAP, w::projects_caps(), st);
                    } else if after_head && is_project(head) {
                        let line = RectF::new(list.x + GROUP_LINE, at + head_gap(head) / 2.0 - 0.5, list.w - 2.0 * GROUP_LINE, 1.0);
                        let hair = b.p.line;
                        b.plate("side-group-line", line, PlateStyle::fill(0.0, hair, hair));
                    }
                    let folded = app.sidebar.folds.is_folded(&Fold::Group(head.id()));
                    let board = board_line(app, head);
                    let r = RectF::new(list.x, at + h - HEAD - board, list.w, HEAD);
                    // The place the new chat shown runs in, as a chosen row is.
                    if app.is_chosen_head(head) {
                        let tint = b.p.hover;
                        b.plate("side-head-chosen", r, PlateStyle::fill(8.0, tint, tint));
                    }
                    group_head(b, head, folded, r, m);
                    if let (Some(project), true) = (&head.project, board > 0.0) {
                        board_row(b, app, project, RectF::new(list.x, at + h - board, list.w, board), m);
                    }
                }
                heads.push((head.key(), RectF::new(list.x, at + h - HEAD - board_line(app, head), list.w, HEAD)));
                after_head = true;
            }
            Side::Hidden { count, open, waiting } => {
                b.ids.item(None);
                if shows(at, h) {
                    arrange::hidden(b, *count, *open, *waiting, RectF::new(list.x, at + arrange::HIDDEN_GAP, list.w, arrange::HIDDEN), m);
                }
                continue;
            }
            Side::HiddenHead(head) => {
                b.ids.item(Some(nova_paint::Ids::key(&head.key())));
                if shows(at, h) {
                    arrange::hidden_head(b, head, RectF::new(list.x, at, list.w, h), m);
                }
                continue;
            }
            Side::Row(row) => {
                let s = &sessions[row.index];
                // A row's plates are named by its session, wherever it scrolls.
                b.ids.item(Some(nova_paint::Ids::key(&s.id)));
                if !row.task {
                    rail = rows::Rail::of(s.role, k > first_head);
                }
                if row.task {
                    let first = !matches!(k.checked_sub(1).and_then(|p| lines.get(p)), Some(Side::Row(n)) if n.task);
                    let last = !matches!(lines.get(k + 1), Some(Side::Row(n)) if n.task);
                    rows::thread(b, list.x, (at, h, k.checked_sub(1).map_or(LINE, |p| heights[p])), rail, (first, last));
                }
                if shows(at, h) {
                    let rect = RectF::new(list.x, at, list.w, h);
                    if chosen == Some(s.id) && app.current != Some(s.id) {
                        let tint = b.p.hover;
                        b.plate("side-chosen", rect, PlateStyle::fill(8.0, tint, tint));
                    }
                    rows::row(b, app, s, rect, row.task.then_some(rail), k > first_head, m);
                }
            }
            Side::Cloud(key) => {
                b.ids.item(Some(nova_paint::Ids::key(&format!("cloud-{key}"))));
                if let Some(t) = app.cloud().get(*key).filter(|_| shows(at, h)).cloned() {
                    crate::ui::cloud::row(b, app, &t, RectF::new(list.x, at, list.w, h), m);
                }
            }
            Side::Archived(i) => {
                b.ids.item(None);
                if shows(at, h) {
                    archived::row(b, app, *i, chosen, RectF::new(list.x, at, list.w, h), m);
                }
            }
            past => if shows(at, h) { history::line(b, app, past, RectF::new(list.x, at, list.w, h), m) },
        }
        end = y;
    }
    if let Some(group) = &app.sidebar.dragging {
        arrange::dragged(b, group, &heads, end, list, m);
    }
    b.scrolled(super::Part::Sidebar, from, list, (total - list.h).max(0.0));
    b.clip(None);
    b.ids.item(None);
}

/// The height of the board's row under a project's head: its first row
/// while something is written on the board and the group is open, else none.
fn board_line(app: &BrainApp, head: &Group) -> f32 {
    let open = !app.sidebar.folds.is_folded(&Fold::Group(head.id()));
    match &head.project {
        Some(id) if open && app.board_tally(id).is_some() => LINE,
        _ => 0.0,
    }
}

/// «Доска проекта» under project `project`'s head, with how far its plan has come («1/5»).
fn board_row(b: &mut B, app: &BrainApp, project: &str, r: RectF, m: &mut dyn Measure) {
    let shown = app.board().open && app.board().project == project;
    if shown {
        b.selfrost("side-board", r, 8.0);
    } else if b.hovered(r) {
        let tint = b.p.hover;
        b.plate("side-board-hover", r, PlateStyle::fill(8.0, tint, tint));
    }
    b.icon(RectF::new(r.x + 10.0 + STEP, r.y + (r.h - 15.0) / 2.0, 15.0, 15.0), Icon::Columns, b.theme.accent.nova);
    let tally = app.board_tally(project).unwrap_or_default();
    let qs = b.ts(12.0, 400, b.p.text_tertiary);
    let tw = m.text_width(&tally, &qs);
    b.line(r.x + r.w - 10.0 - tw, r.y, r.h, tally, qs);
    let ts = b.ts(13.5, if shown { 600 } else { 500 }, b.text1());
    let title = nova_brain::words::board::title();
    b.line(r.x + TEXT + STEP, r.y, r.h, m.ellipsize(title, r.w - TEXT - STEP - tw - 24.0, &ts), ts);
    b.hit(r, BrainAction::Board(crate::ui::board_page::BoardAct::Show(project.to_string())));
}

/// The space above `head`: a project's is wider.
fn head_gap(head: &Group) -> f32 {
    if is_project(head) { GROUP_GAP } else { HEAD_GAP }
}

/// Whether `head` is a project's (a folder of the user's or on another computer).
fn is_project(head: &Group) -> bool {
    matches!(kind(head), Kind::Folder | Kind::Host)
}

/// What a group is, by its head: a folder of the user's (a project), the
/// machine itself, or a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Folder,
    /// A folder on another computer.
    Host,
    System,
    /// The cloud sessions started here.
    Cloud,
    Day,
}

fn kind(head: &Group) -> Kind {
    match head {
        h if h.is_system() => Kind::System,
        h if nova_brain::cloud::is_head(h) => Kind::Cloud,
        h if h.remote => Kind::Host,
        h if h.project.is_some() || !h.detail.is_empty() => Kind::Folder,
        _ => Kind::Day,
    }
}

/// A head's glyph: the machine's screen, a server, a folder.
fn kind_icon(k: Kind) -> Icon {
    match k {
        Kind::System => Icon::Monitor,
        Kind::Host => Icon::Server,
        Kind::Cloud => Icon::Cloud,
        Kind::Folder | Kind::Day => Icon::Folder,
    }
}

/// Whether row `index` is the dispatcher's: it keeps the top's 32 px.
fn is_dispatcher(app: &BrainApp, index: usize) -> bool {
    app.sessions.get(index).is_some_and(|s| s.role == nova_brain::Role::Dispatcher)
}

/// Whether the pointer is over `r`.
pub(super) fn hovered(b: &B, r: RectF) -> bool {
    b.hover.is_some_and(|(x, y)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
}

/// What is open on the right — a chat, the tasks' page: a soft tint of
/// the accent, not a raised tile (a white tile read as a stray plate
/// against the violet glass).
pub(in crate::ui) fn open(b: &mut B, tag: &str, r: RectF) {
    let tint = b.theme.accent.nova.with_alpha(if b.dark { 0.30 } else { 0.17 });
    b.plate(tag, r, PlateStyle::fill(8.0, tint, tint));
}

/// The tint of the row under the pointer: a quiet grey, unlike the open
/// chat's accent.
pub(in crate::ui) fn lit(b: &mut B, tag: &str, r: RectF) {
    if hovered(b, r) {
        let tint = b.p.text.with_alpha(if b.dark { 0.06 } else { 0.05 });
        b.plate(tag, r, PlateStyle::fill(8.0, tint, tint));
    }
}

/// A group's head: its folder (the machine's screen for «Система»), its
/// name in bold and the triangle; a press folds the group or opens it. A
/// day's head is a quiet word. Where the folder is lives on the project's
/// page, not in the list.
fn group_head(b: &mut B, head: &Group, folded: bool, r: RectF, m: &mut dyn Measure) {
    let caret = 9.0;
    // A project's head: a right click on it opens its menu (under the fold).
    if let Some(id) = &head.project {
        b.hit(r, BrainAction::Project(ProjectAction::Head(id.clone())));
    }
    lit(b, "side-head-lit", r);
    let (x, st) = match kind(head) {
        Kind::Day => (r.x + 10.0, b.ts(12.0, 600, b.p.text_tertiary)),
        k => {
            let icon = kind_icon(k);
            b.icon(RectF::new(r.x + 10.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0), icon, b.text2());
            (r.x + TEXT, b.ts(HEAD_SIZE, HEAD_WEIGHT, b.text1()))
        }
    };
    let tools = match (&head.project, kind(head)) {
        (Some(_), _) => 2.0 * TOOL + 4.0,
        (None, Kind::Day) => 0.0,
        (None, Kind::Folder) => 2.0 * TOOL + 4.0,
        (None, _) => TOOL + 4.0,
    };
    let max = r.x + r.w - 8.0 - tools - caret - 6.0 - x;
    let title = m.ellipsize(&head.title, max, &st);
    let tw = m.text_width(&title, &st);
    b.line(x, r.y, r.h, title, st);
    let icon = if folded { Icon::ChevronRight } else { Icon::ChevronDown };
    b.icon(RectF::new(x + tw + 6.0, r.y + (r.h - caret) / 2.0, caret, caret), icon, b.p.text_tertiary);
    b.hit(r, BrainAction::Fold(Fold::Group(head.id())));
    if let Some(id) = &head.project {
        // «⋯» and «+» show under the pointer, as Claude Code's; they are
        // there to press (and to the accessibility tree) all the same.
        let shown = hovered(b, r);
        let more = RectF::new(r.x + r.w - 4.0 - 2.0 * TOOL, r.y + (r.h - TOOL) / 2.0, TOOL, TOOL);
        let plus = RectF::new(more.x + TOOL, more.y, TOOL, TOOL);
        if shown {
            let dots = b.ts(12.0, 700, b.p.text_tertiary);
            let w = m.text_width("···", &dots);
            b.line(more.x + (TOOL - w) / 2.0, more.y, TOOL, "···", dots);
            b.icon(RectF::new(plus.x + 5.0, plus.y + 5.0, TOOL - 10.0, TOOL - 10.0), Icon::Plus, b.p.text_tertiary);
        }
        b.hit(more, BrainAction::Project(ProjectAction::Menu(id.clone())));
        b.hit(plus, BrainAction::Project(ProjectAction::NewChat(id.clone())));
    } else if kind(head) != Kind::Day {
        // A group that is no project: its menu moves and hides it; a
        // folder's also has «+», a new task, the folder made a project.
        let plus = (kind(head) == Kind::Folder).then(|| RectF::new(r.x + r.w - 4.0 - TOOL, r.y + (r.h - TOOL) / 2.0, TOOL, TOOL));
        let more = RectF::new(plus.map_or(r.x + r.w - 4.0 - TOOL, |p| p.x - TOOL), r.y + (r.h - TOOL) / 2.0, TOOL, TOOL);
        if hovered(b, r) {
            let dots = b.ts(12.0, 700, b.p.text_tertiary);
            let w = m.text_width("···", &dots);
            b.line(more.x + (TOOL - w) / 2.0, more.y, TOOL, "···", dots);
            if let Some(plus) = plus {
                b.icon(RectF::new(plus.x + 5.0, plus.y + 5.0, TOOL - 10.0, TOOL - 10.0), Icon::Plus, b.p.text_tertiary);
            }
        }
        b.hit(more, BrainAction::Group(arrange::GroupAction::Menu(head.id())));
        if let Some(plus) = plus {
            b.hit(plus, BrainAction::Group(arrange::GroupAction::NewTask(head.id())));
        }
    }
}

#[cfg(test)]
mod tests;
