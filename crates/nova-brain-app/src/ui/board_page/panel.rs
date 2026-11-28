// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The one place a work is looked at and changed, beside the plan: its
//! id and title with ×, where it stands and who does it (with «Открыть
//! задачу» or «Ответить»), its fields — the title, what it is for and when
//! it is done (its task's once it started: said, not typed), what it
//! changes (with the other open work that changes the same, if any), what
//! it comes after (a chip per work) — «Сохранить» and «Отмена», and
//! «Убрать из плана…», which asks why in place. «Добавить работу» opens it
//! empty.

use super::{act, toggle_chip, BoardAct};
use crate::ui::field::{field_of, FieldKey, FieldSpots, Shown, FIELD_H};
use crate::ui::B;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::board::{Field, Tone};
use nova_brain::words::board as w;
use nova_brain::{BrainApp, Draft};
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint};

const PAD: f32 = 16.0;
const LABEL: f32 = 22.0;
const FIELD_GAP: f32 = 12.0;

/// The panel in `r` (its height is the room there; it is drawn as tall as it needs).
pub(super) fn panel(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, r: RectF, focused: bool, m: &mut dyn Measure) {
    let page = app.board();
    let Some(p) = &page.panel else { return };
    let work = page.panel_work();
    let inner = r.w - 2.0 * PAD;
    let h = height(b, app, inner, m).min(r.h.max(200.0));
    let card = RectF::new(r.x, r.y, r.w, h);
    b.frost("bd-panel", card, 14.0);
    b.hit(card, act(BoardAct::Page));
    let x = r.x + PAD;
    let mut y = r.y + 14.0;
    let head = match work {
        Some(work) => format!("{} · {}", work.item.id, work.item.title),
        None => w::new_work().to_string(),
    };
    let close = RectF::new(r.x + r.w - PAD - 24.0, y, 24.0, 24.0);
    b.icon(RectF::new(close.x + 5.0, close.y + 5.0, 14.0, 14.0), Icon::Close, b.text2());
    b.hit(close, act(BoardAct::ClosePanel));
    let hs = b.ts(15.0, 600, b.text1());
    b.line(x, y, 24.0, m.ellipsize(&head, close.x - 8.0 - x, &hs), hs);
    y += 36.0;
    if let Some(nova_brain::board::PanelLine { said: line, tone, task }) = app.board_panel_line() {
        let color = if tone == Tone::Waits { b.theme.accent.warning } else { b.text2() };
        let st = b.ts(13.0, 400, color);
        let button = task.map(|(_, answer)| Button::new(if answer { w::answer() } else { w::open_task() }, Size::S));
        let bw = button.as_ref().map_or(0.0, |bt| bt.width(m) + 10.0);
        let lines = nova_paint::wrap::ranges(&line, inner - 20.0 - bw, &st, m);
        let lh = lines.len().max(1) as f32 * 18.0 + 16.0;
        let tint = b.p.hover;
        b.plate("bd-panel-state", RectF::new(x, y, inner, lh), PlateStyle::fill(10.0, tint, tint));
        for (k, range) in lines.into_iter().enumerate() {
            b.line(x + 10.0, y + 8.0 + k as f32 * 18.0, 18.0, line[range].trim().to_string(), st);
        }
        if let (Some(button), Some((id, _))) = (button, task) {
            b.button("bd-panel-task", x + inner - bw + 4.0, y + (lh - Size::S.height()) / 2.0, button, act(BoardAct::OpenTask(id)), m);
        }
        y += lh + FIELD_GAP;
    }
    let shows = |f: Field| p.draft(f).is_some();
    let caret = |f: Field| focused && page.focus == Some(f);
    if p.ended {
        // An ended work is only looked at: its words, and nothing to press.
        let (goal, done) = app.board_panel_goal().unwrap_or_else(|| (p.why.text().into(), p.done.text().into()));
        said(b, (x, &mut y, inner), w::work_goal_locked(), &locked(&goal, &done), m);
        return;
    }
    labeled(b, spots, (x, &mut y, inner), Field::Title, (w::work_title(), w::work_title_hint(), &p.title), caret(Field::Title), m);
    if shows(Field::Why) {
        labeled(b, spots, (x, &mut y, inner), Field::Why, (w::work_why(), "", &p.why), caret(Field::Why), m);
        labeled(b, spots, (x, &mut y, inner), Field::Done, (w::work_done(), "", &p.done), caret(Field::Done), m);
    } else {
        let (goal, done) = app.board_panel_goal().unwrap_or_default();
        said(b, (x, &mut y, inner), w::work_goal_locked(), &locked(&goal, &done), m);
        let qs = b.ts(12.0, 400, b.p.text_tertiary);
        for range in nova_paint::wrap::ranges(w::goal_is_tasks(), inner, &qs, m) {
            b.line(x, y, 17.0, w::goal_is_tasks()[range].trim(), qs);
            y += 17.0;
        }
        y += FIELD_GAP;
    }
    labeled(b, spots, (x, &mut y, inner), Field::Owns, (w::work_owns(), "crates/…, docs/…", &p.owns), caret(Field::Owns), m);
    y -= FIELD_GAP - 6.0;
    let (help, color) = match app.board_overlap() {
        Some(o) => (o, b.theme.accent.warning),
        None => (w::owns_help().to_string(), b.p.text_tertiary),
    };
    let hs = b.ts(12.0, 400, color);
    for range in nova_paint::wrap::ranges(&help, inner, &hs, m) {
        b.line(x, y, 17.0, help[range].trim().to_string(), hs);
        y += 17.0;
    }
    y += FIELD_GAP;
    let ls = b.ts(12.0, 500, b.text2());
    b.line(x, y, LABEL - 4.0, w::after(), ls);
    y += LABEL;
    y = after_chips(b, app, (x, y, inner), m) + FIELD_GAP + 4.0;
    let hair = b.p.hair_soft;
    b.plate("bd-panel-line", RectF::new(x, y, inner, 1.0), PlateStyle::fill(0.0, hair, hair));
    y += 14.0;
    let label = if p.work.is_some() { w::save() } else { w::add_to_plan() };
    let save = Button::new(label, Size::M).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(page.busy());
    let sw = b.button("bd-panel-save", x, y, save, act(BoardAct::SaveWork), m);
    b.button("bd-panel-cancel", x + sw + 8.0, y, Button::new(w::cancel(), Size::M), act(BoardAct::ClosePanel), m);
    y += Size::M.height() + 12.0;
    match &p.dropping {
        Some(draft) => {
            labeled(b, spots, (x, &mut y, inner), Field::DropWhy, (w::why_drop(), w::why_remove_hint(), draft), caret(Field::DropWhy), m);
            let yes = Button::new(w::drop_yes(), Size::M).tint(Tint::Accent(b.theme.accent.danger)).disabled(page.busy());
            let yw = b.button("bd-drop-yes", x, y, yes, act(BoardAct::Drop), m);
            b.button("bd-drop-no", x + yw + 8.0, y, Button::new(w::cancel(), Size::M), act(BoardAct::DropCancel), m);
            y += Size::M.height() + 12.0;
        }
        None if p.work.is_some() => {
            let drop = Button::new(w::drop_work(), Size::S).icon(Icon::Trash);
            b.button("bd-drop", x - 6.0, y, drop, act(BoardAct::DropAsk), m);
            y += Size::S.height() + 10.0;
        }
        None => {}
    }
    let qs = b.ts(12.0, 400, b.p.text_tertiary);
    b.line(x, y, 17.0, m.ellipsize(w::told_dispatcher(), inner, &qs), qs);
}

/// A field with its label over it at (`x`, `y`), `w` wide; `y` moves past it.
fn labeled(b: &mut B, spots: &mut FieldSpots, (x, y, w): (f32, &mut f32, f32), f: Field, (label, hint, draft): (&str, &str, &Draft), caret: bool,
    m: &mut dyn Measure) {
    let ls = b.ts(12.0, 500, b.text2());
    b.line(x, *y, LABEL - 4.0, label.to_string(), ls);
    *y += LABEL;
    let shown = Shown { key: FieldKey::Board(f), action: act(BoardAct::Field(f)), draft, shown: draft.text().to_string(), hint };
    field_of(b, spots, shown, RectF::new(x, *y, w, FIELD_H), caret, m);
    *y += FIELD_H + FIELD_GAP;
}

/// A started work's goal and when it is done, as one text: «Цель. Готово, когда: …».
fn locked(goal: &str, done: &str) -> String {
    let goal = goal.trim().trim_end_matches('.');
    match done.trim() {
        "" => goal.to_string(),
        done => format!("{goal}. {}: {done}", w::work_done()),
    }
}

/// A label and words under it that are not typed.
fn said(b: &mut B, (x, y, w): (f32, &mut f32, f32), label: &str, text: &str, m: &mut dyn Measure) {
    let ls = b.ts(12.0, 500, b.text2());
    b.line(x, *y, LABEL - 4.0, label.to_string(), ls);
    *y += LABEL;
    let ts = b.ts(13.0, 400, b.text1());
    for range in nova_paint::wrap::ranges(text.trim(), w, &ts, m) {
        b.line(x, *y, 19.0, text.trim()[range].trim().to_string(), ts);
        *y += 19.0;
    }
    *y += 4.0;
}

/// The chips of the works it may come after, wrapping; returns where they end.
fn after_chips(b: &mut B, app: &BrainApp, (x, mut y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let page = app.board();
    let Some(p) = &page.panel else { return y };
    let others: Vec<_> = page.plan_works().into_iter().filter(|o| Some(&o.item.id) != p.work.as_ref()).collect();
    if others.is_empty() {
        let qs = b.ts(12.5, 400, b.p.text_tertiary);
        b.line(x, y, 28.0, w::nothing_before(), qs);
        return y + 28.0;
    }
    let mut cx = x;
    let st = b.ts(12.5, 500, b.text2());
    for o in others {
        let id = &o.item.id;
        if cx > x && cx + m.text_width(id, &st) + 22.0 > x + w {
            (cx, y) = (x, y + 34.0);
        }
        cx += toggle_chip(b, &format!("bd-after-{id}"), (cx, y), id, p.after.contains(id), act(BoardAct::After(id.clone())), m) + 6.0;
    }
    y + 28.0
}

/// The panel's height at inside width `w`, as [`panel`] draws it.
fn height(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> f32 {
    let page = app.board();
    let Some(p) = &page.panel else { return 0.0 };
    let one = LABEL + FIELD_H + FIELD_GAP;
    let mut h = 14.0 + 36.0 + 70.0;
    if p.ended {
        return h + LABEL + 80.0;
    }
    h += one * if p.draft(Field::Why).is_some() { 4.0 } else { 2.0 };
    if p.draft(Field::Why).is_none() {
        let ts = b.ts(13.0, 400, b.text1());
        let (goal, done) = app.board_panel_goal().unwrap_or_default();
        h += LABEL + nova_paint::wrap::ranges(&locked(&goal, &done), w, &ts, m).len() as f32 * 19.0 + 4.0 + 34.0 + FIELD_GAP;
    }
    let rows = (page.plan_works().len() as f32 * 44.0 / w).ceil().max(1.0);
    h += 34.0 + LABEL + rows * 34.0 + FIELD_GAP + 18.0 + Size::M.height() + 12.0;
    h += if p.dropping.is_some() { one + Size::M.height() + 12.0 } else { Size::S.height() + 10.0 };
    h + 17.0 + 16.0
}
