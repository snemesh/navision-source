// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Доска проекта» in place of the chat ([`nova_brain::board`], approved
//! mockup 2026-11-21): three blocks down the page — the project's goal (a
//! press writes it), the plan (a row per work: its ring, its id, its title
//! and where it stands in plain words, as Claude Code's task list), the
//! notes (one field and «Записать», what it is and who it is for, who
//! hears it; each note with «Убрать») — and one panel beside them where a
//! work is looked at and changed, or a new one is added (`panel`). The
//! content scrolls; the panel stays. A narrow window shows the panel in
//! place of the blocks.

mod notes;
mod panel;
#[cfg(test)]
mod tests;

use super::field::{field_of, FieldKey, FieldSpots, Shown, FIELD_H};
use super::{g, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::board::{Field, Kind, Line, Stand, Tone};
use nova_brain::words::board as w;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint};

/// A press on the page, or one that opens it.
#[derive(Debug, Clone, PartialEq)]
pub enum BoardAct {
    /// Open project `id`'s board (the sidebar's row, the project's menu).
    Show(String),
    /// «Чат с Диспетчером»: the project's dispatcher, made on first use.
    Dispatcher,
    EditGoal,
    SaveGoal,
    CancelGoal,
    /// A work's row: its panel opens, or closes.
    Pick(String),
    NewWork,
    ClosePanel,
    SaveWork,
    /// A work's chip under «Начинать после».
    After(String),
    DropAsk,
    Drop,
    DropCancel,
    /// The panel's «Открыть задачу» / «Ответить»: session `id`.
    OpenTask(u64),
    /// «Показать завершённые» / «Скрыть завершённые».
    Ended,
    Kind(Kind),
    /// The note's «для»: a work, or `None` — all.
    For(Option<String>),
    Write,
    /// A note's «Убрать»: it asks why.
    Remove(u64),
    RemoveYes,
    RemoveNo,
    Field(Field),
    /// The page's background: the wheel scrolls it.
    Page,
}

fn act(a: BoardAct) -> BrainAction {
    BrainAction::Board(a)
}

/// Claude Code's reading width, for the blocks.
const WIDTH: f32 = 720.0;
/// The panel beside them.
const PANEL: f32 = 360.0;
const GAP: f32 = 20.0;
/// The narrowest the blocks are beside the panel; narrower, the panel takes their place.
const BLOCKS_MIN: f32 = 440.0;
const ROW: f32 = 44.0;
const CARD_PAD: f32 = 16.0;
const RING: f32 = 16.0;

/// The page in `main`.
pub(super) fn page(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, main: RectF, focused: bool, m: &mut dyn Measure) {
    spots.clear();
    b.hit(main, act(BoardAct::Page));
    let room = main.w - 2.0 * g::PAD;
    let open = app.board().panel.is_some();
    let beside = open && room >= BLOCKS_MIN + GAP + PANEL;
    let blocks_w = if beside { (room - GAP - PANEL).min(WIDTH) } else { room.clamp(200.0, WIDTH) };
    let whole = if beside { blocks_w + GAP + PANEL } else { blocks_w };
    let x = main.x + (main.w - whole) / 2.0;
    let top = main.y + 18.0;
    if open && !beside {
        panel::panel(b, app, spots, RectF::new(x, top, blocks_w, main.h - 36.0), focused, m);
        return;
    }
    let full = height(b, app, blocks_w, m);
    let page = app.board_mut();
    page.scroll = page.scroll.clamp(0.0, (full - (main.h - 18.0)).max(0.0));
    let y = top - page.scroll;
    b.clip(Some(main));
    blocks(b, app, spots, (x, y, blocks_w), focused, m);
    b.clip(None);
    if beside {
        panel::panel(b, app, spots, RectF::new(x + blocks_w + GAP, top, PANEL, main.h - 36.0), focused, m);
    }
}

/// The page's whole height at width `w`, for its scroll.
fn height(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> f32 {
    let page = app.board();
    let goal = goal_h(b, app, w, m);
    let status = page.status.as_ref().map_or(0.0, |s| wrapped(b, s, w, m) + 8.0);
    let rows = page.shown().len().max(1) as f32 * ROW;
    let plan = 52.0 + rows + 40.0;
    let notes = notes::height(b, app, w - 2.0 * CARD_PAD, m);
    40.0 + goal + status + 16.0 + plan + 16.0 + notes + 24.0
}

/// How tall `text` wraps at width `w`, in 18 px lines.
fn wrapped(b: &B, text: &str, w: f32, m: &mut dyn Measure) -> f32 {
    let st = b.ts(12.5, 500, b.text2());
    nova_paint::wrap::ranges(text, w, &st, m).len() as f32 * 18.0
}

/// The goal, the plan and the notes from (`x`, `y`), `w` wide.
fn blocks(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, (x, mut y, w): (f32, f32, f32), focused: bool, m: &mut dyn Measure) {
    let page = app.board();
    // The head: the page's name, the plan's progress, the way to the dispatcher.
    let ts = b.ts(13.0, 500, b.text2());
    b.line(x, y, 24.0, w::goal_label(), ts);
    let chat = Button::new(w::to_dispatcher(), Size::M);
    let cw = chat.width(m);
    b.button("bd-chat", x + w - cw, y - 4.0, chat, act(BoardAct::Dispatcher), m);
    let (done, all) = page.progress();
    if all > 0 {
        let ps = b.ts(13.0, 400, b.text2());
        let said = w::done_of(done, all);
        let pw = m.text_width(&said, &ps);
        b.line(x + w - cw - 16.0 - pw, y, 24.0, said, ps);
    }
    y += 32.0;
    y = goal(b, app, spots, (x, y, w), focused, m) + 8.0;
    if let Some(status) = &page.status {
        let color = if page.pending.is_some() { b.text2() } else { b.theme.accent.danger };
        let st = b.ts(12.5, 500, color);
        for r in nova_paint::wrap::ranges(status, w, &st, m) {
            b.line(x, y, 18.0, status[r].trim().to_string(), st);
            y += 18.0;
        }
        y += 8.0;
    }
    y += 8.0;
    y = plan(b, app, (x, y, w), m) + 16.0;
    notes::card(b, app, spots, RectF::new(x, y, w, notes::height(b, app, w - 2.0 * CARD_PAD, m)), focused, m);
}

fn goal_h(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> f32 {
    let page = app.board();
    if page.goal.is_some() {
        return FIELD_H + 12.0 + Size::M.height();
    }
    let gs = b.ts(20.0, 600, b.text1());
    let goal = page.view.as_ref().map(|v| v.goal.as_str()).unwrap_or_default();
    nova_paint::wrap::ranges(if goal.is_empty() { w::no_goal() } else { goal }, w - 28.0, &gs, m).len().max(1) as f32 * 28.0
}

/// The project's goal, or its field while it is written; returns where the block ends.
fn goal(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, (x, y, w): (f32, f32, f32), focused: bool, m: &mut dyn Measure) -> f32 {
    let page = app.board();
    if let Some(draft) = &page.goal {
        let shown = Shown { key: FieldKey::Board(Field::Goal), action: act(BoardAct::Field(Field::Goal)), draft, shown: draft.text().to_string(),
            hint: w::goal_hint() };
        field_of(b, spots, shown, RectF::new(x, y, w, FIELD_H), focused && page.focus == Some(Field::Goal), m);
        let by = y + FIELD_H + 12.0;
        let save = Button::new(w::save(), Size::M).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(page.busy());
        let sw = b.button("bd-goal-save", x, by, save, act(BoardAct::SaveGoal), m);
        b.button("bd-goal-cancel", x + sw + 8.0, by, Button::new(w::cancel(), Size::M), act(BoardAct::CancelGoal), m);
        return by + Size::M.height();
    }
    let goal = page.view.as_ref().map(|v| v.goal.as_str()).unwrap_or_default();
    let (text, gs) = match goal.is_empty() {
        true => (w::no_goal(), b.ts(20.0, 500, b.p.text_tertiary)),
        false => (goal, b.ts(20.0, 600, b.text1())),
    };
    let lines = nova_paint::wrap::ranges(text, w - 28.0, &gs, m);
    let h = lines.len().max(1) as f32 * 28.0;
    let r = RectF::new(x - 8.0, y - 2.0, w + 16.0, h + 4.0);
    if b.hovered(r) {
        let tint = b.p.hover;
        b.plate("bd-goal-hover", r, PlateStyle::fill(8.0, tint, tint));
    }
    for (k, range) in lines.into_iter().enumerate() {
        b.line(x, y + k as f32 * 28.0, 28.0, text[range].trim().to_string(), gs);
    }
    b.icon(RectF::new(x + w - 16.0, y + 6.0, 16.0, 16.0), Icon::Edit, b.p.text_tertiary);
    b.hit(r, act(BoardAct::EditGoal));
    y + h
}

/// «План»: its head with «Добавить работу», a row per work, «Показать
/// завершённые»; returns where the card ends.
fn plan(b: &mut B, app: &BrainApp, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let page = app.board();
    let lines = app.board_lines();
    let ended = page.ended_count();
    let rows = lines.len().max(1) as f32 * ROW;
    let foot = if ended > 0 { 40.0 } else { 12.0 };
    let card = RectF::new(x, y, w, 52.0 + rows + foot);
    b.frost("bd-plan", card, 14.0);
    let hs = b.ts(15.0, 600, b.text1());
    b.line(x + CARD_PAD, y + 12.0, 24.0, w::plan(), hs);
    let add = Button::new(w::add_work(), Size::M).icon(Icon::Plus);
    let aw = add.width(m);
    b.button("bd-add", x + w - CARD_PAD - aw, y + 8.0, add, act(BoardAct::NewWork), m);
    let mut ry = y + 52.0;
    if lines.is_empty() {
        let st = b.ts(13.0, 400, b.text2());
        let quiet = match (&page.view, ended) {
            (None, _) => w::reading(),
            (Some(_), 0) => w::no_works(),
            // Works there were, and every one ended: «пока нет» would deny the count on the button below.
            (Some(_), _) => w::no_open_works(),
        };
        let room = w - 2.0 * CARD_PAD;
        b.said(RectF::new(x + CARD_PAD, ry, room, ROW), m.ellipsize(quiet, room, &st), quiet, st);
        // The words take the row the card kept for them (`rows`): what comes after — the button — goes under.
        ry += ROW;
    }
    let chosen = page.panel.as_ref().and_then(|p| p.work.clone());
    for line in &lines {
        row(b, line, chosen.as_deref() == Some(line.work.item.id.as_str()), RectF::new(x, ry, w, ROW), m);
        ry += ROW;
    }
    if ended > 0 {
        let label = if page.ended { w::hide_ended().to_string() } else { w::show_ended(ended) };
        let more = Button::new(&label, Size::S);
        b.button("bd-ended", x + 8.0, ry + 6.0, more, act(BoardAct::Ended), m);
    }
    card.y + card.h
}

/// A work's row: its ring, its id, its title, where it stands.
fn row(b: &mut B, line: &Line, chosen: bool, r: RectF, m: &mut dyn Measure) {
    let work = line.work;
    b.ids.item(Some(nova_paint::Ids::key(&work.item.id)));
    let hair = b.p.hair_soft;
    b.plate("bd-row-line", RectF::new(r.x + CARD_PAD, r.y, r.w - 2.0 * CARD_PAD, 1.0), PlateStyle::fill(0.0, hair, hair));
    if chosen || b.hovered(r) {
        let tint = if chosen { b.theme.accent.nova.with_alpha(if b.dark { 0.16 } else { 0.10 }) } else { b.p.hover };
        b.plate("bd-row", RectF::new(r.x + 4.0, r.y + 2.0, r.w - 8.0, r.h - 4.0), PlateStyle::fill(10.0, tint, tint));
    }
    let ring = RectF::new(r.x + CARD_PAD, r.y + (r.h - RING) / 2.0, RING, RING);
    self::ring(b, work.stand, ring);
    let ids = b.mono(12.0, b.p.text_tertiary);
    let ix = ring.x + RING + 12.0;
    b.line(ix, r.y, r.h, work.item.id.clone(), ids);
    let color = match line.tone {
        Tone::Doing => b.theme.accent.agent_from,
        Tone::Waits => b.theme.accent.warning,
        Tone::Ready => b.theme.accent.nova,
        Tone::Quiet => b.text2(),
    };
    let ss = b.ts(13.0, 400, color);
    let chev = RectF::new(r.x + r.w - CARD_PAD - 14.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0);
    b.icon(chev, Icon::ChevronRight, b.p.text_tertiary);
    let said = m.ellipsize(&line.said, (r.w * 0.42).min(260.0), &ss);
    let sw = m.text_width(&said, &ss);
    let sx = chev.x - 10.0 - sw;
    b.line(sx, r.y, r.h, said, ss);
    let done = matches!(work.stand, Stand::Reached | Stand::Dropped);
    let tx = ix + 34.0;
    let ts = b.ts(14.0, 500, if done { b.p.text_tertiary } else { b.text1() });
    b.line(tx, r.y, r.h, m.ellipsize(&work.item.title, sx - 12.0 - tx, &ts), ts);
    b.hit(r, act(BoardAct::Pick(work.item.id.clone())));
    b.ids.item(None);
}

/// A work's ring: done — the focus gradient with a tick; at work — the
/// agent's spinner; waiting for the user — amber with «!»; the rest — dashed.
pub(super) fn ring(b: &mut B, stand: Stand, r: RectF) {
    match stand {
        Stand::Reached => {
            let [top, bottom] = b.theme.accent.focus_on;
            b.plate("bd-ring-done", r, PlateStyle::fill(r.w / 2.0, top, bottom));
            b.icon(RectF::new(r.x + 3.0, r.y + 3.0, r.w - 6.0, r.h - 6.0), Icon::Check, nova_theme::Color::WHITE);
        }
        Stand::AtWork => {
            let turn = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            super::plan::spinner(b, r, turn);
        }
        Stand::Waits => {
            let c = b.theme.accent.warning;
            b.plate("bd-ring-waits", r, PlateStyle::fill(r.w / 2.0, c, c));
            let mark = b.ts(11.0, 700, nova_theme::Color::WHITE);
            b.line(r.x + r.w / 2.0 - 2.0, r.y, r.h, "!", mark);
        }
        Stand::Ready => super::plan::dashed(b, r, b.theme.accent.nova),
        _ => super::plan::dashed(b, r, b.text2().with_alpha(0.45)),
    }
}

/// A chip that is on or off: its label, the accent when on; returns its width.
pub(super) fn toggle_chip(b: &mut B, tag: &str, (x, y): (f32, f32), label: &str, on: bool, action: BrainAction, m: &mut dyn Measure) -> f32 {
    let st = b.ts(12.5, 500, if on { b.theme.accent.nova } else { b.text2() });
    let cw = m.text_width(label, &st) + 22.0;
    let r = RectF::new(x, y, cw, 28.0);
    if on {
        let tint = b.theme.accent.nova.with_alpha(if b.dark { 0.18 } else { 0.12 });
        let rim = b.theme.accent.nova.with_alpha(0.6);
        b.plate(tag, r, PlateStyle { ring: rim, ..PlateStyle::fill(14.0, tint, tint) });
    } else {
        b.raised(tag, r, 14.0);
    }
    b.line(x + 11.0, y, r.h, label, st);
    b.hit(r, action);
    cw
}
