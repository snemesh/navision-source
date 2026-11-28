// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Shared grouped form controls, using the Settings field/button and wrapping primitives.
use super::*;
use crate::chrome::field::FieldView;
use nova_settings::dispatcher::{Banner, Line, Tone};

pub(super) fn paragraph(c: &mut Ctx, x: f32, mut y: f32, w: f32, text: &str, m: &mut dyn Measure) -> f32 {
    let st = c.ts(12.5, 400, c.text2());
    for line in text.split('\n') {
        for range in nova_paint::wrap::ranges(line, w - 8.0, &st, m) {
            c.text((x + 4.0, y), line[range].to_string(), st);
            y += 17.0;
        }
    }
    y + 10.0
}

/// The most lines a multiline field of the form grows to before it scrolls.
const GROW: usize = 16;

/// A field under its own title, with what it is for in plain words between them.
#[allow(clippy::too_many_arguments)] // form position, width, visible line count and the words above
pub(super) fn field(c: &mut Ctx, model: &DispatcherModel, input: Input, (x, y, w): (f32, f32, f32), lines: usize, explain: &str,
    m: &mut dyn Measure) -> f32 {
    let mut y = c.group_title(x, y, input.title());
    if !explain.is_empty() { y = paragraph(c, x, y - 4.0, w, explain, m) - 4.0; }
    let value = model.fields.get(input.index()).cloned().unwrap_or_default();
    let height = crate::chrome::field::geo::height(lines);
    // A multiline field grows with its text up to GROW lines, then scrolls.
    let most = if lines > 1 { GROW } else { 1 };
    let r = c.field_sized(&format!("dispatcher-field-{}", input.index()), RectF::new(x, y, w, height), &FieldView::of(&value), (lines, most),
        &|byte| A::Caret(input, byte).into(), m);
    r.y + r.h + 16.0
}

/// Buttons laid from the left and wrapped onto new lines in a narrow window; the first may be the main one.
pub(super) fn flow(c: &mut Ctx, (x, y, w): (f32, f32, f32), id: &str, values: &[(&str, A)], main: bool, size: Size, m: &mut dyn Measure) -> f32 {
    let (mut cx, mut cy) = (x, y);
    for (i, (text, action)) in values.iter().enumerate() {
        let bw = c.button_width(size, text, m);
        if cx > x && cx + bw > x + w { cx = x; cy += size.height() + 8.0; }
        let tint = if main && i == 0 { Tint::Accent(c.accent()[1]) } else { Tint::Clear };
        c.button_row(&format!("dispatcher-{id}-{i}"), cx + bw, cy, size, &[(tint, text, (*action).into())], m);
        cx += bw + 8.0;
    }
    cy + size.height() + 14.0
}

/// `toggle` builds the action from the switch's next state.
pub(super) fn switch(c: &mut Ctx, (x, y, w): (f32, f32, f32), (label, sub): (&str, &str), on: bool, toggle: fn(bool) -> A,
    m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(c, format!("dispatcher-switch-{label}"), x, y, w);
    g.row(c, Row::new(label, label, sub, Trail::Switch(on, toggle(!on).into())), m);
    g.end(c) + 14.0
}

/// The icon and colours of a state: a tick, a clock, a cross or a quiet ring.
pub(super) fn tone(c: &Ctx, tone: Tone) -> (Icon, [Color; 2]) {
    let a = &c.input.theme.accent;
    match tone {
        Tone::Ok => (Icon::Check, [a.success, a.success]),
        Tone::Warn => (Icon::Clock, [a.warning, a.warning]),
        Tone::Bad => (Icon::Close, [a.danger, a.danger]),
        Tone::Off => (Icon::Ring, a.slate),
    }
}

/// A row whose subtitle wraps onto as many lines as it needs (a plain row cuts it to one).
/// `trail`: room at the right the caller fills (buttons); returns that room.
#[allow(clippy::too_many_arguments)] // the group, the row's words, its icon and the room at its right
pub(super) fn long_row(c: &mut Ctx, g: &mut Group, id: &str, (title, sub): (&str, &str), icon: Option<(Icon, [Color; 2])>,
    trail: f32, m: &mut dyn Measure) -> RectF {
    use super::super::form::row;
    let lead = row::PAD + icon.map_or(0.0, |_| row::IC + row::IC_GAP);
    let room = g.width() - lead - row::PAD - if trail > 0.0 { trail + row::TRAIL_GAP } else { 0.0 };
    let ss = c.ts(row::SUB.0, 400, c.text2());
    let lines: Vec<String> = sub.split('\n').filter(|l| !l.is_empty())
        .flat_map(|l| nova_paint::wrap::ranges(l, room, &ss, m).into_iter().map(|r| l[r].to_string()).collect::<Vec<_>>()).collect();
    let top = 11.0;
    let h = (top * 2.0 + row::TITLE.1 + lines.len() as f32 * row::SUB.1).max(if lines.is_empty() { row::H } else { row::H_SUB });
    let rect = g.custom(c, h, icon.map_or(0.0, |_| row::IC + row::IC_GAP));
    let y = if lines.is_empty() { rect.y + (row::H - row::TITLE.1) / 2.0 } else { rect.y + top };
    if let Some((icon, colors)) = icon {
        c.squircle(&format!("{id}-ic"), RectF::new(rect.x + row::PAD, y + (row::TITLE.1 - row::IC) / 2.0 + 4.0, row::IC, row::IC), icon, colors);
    }
    let ts = c.ts(row::TITLE.0, 500, c.text_color());
    let x = rect.x + lead;
    c.text((x, y + (row::TITLE.1 - row::TITLE.0 * 1.3) / 2.0), m.ellipsize(title, room, &ts), ts);
    for (i, line) in lines.into_iter().enumerate() {
        c.text((x, y + row::TITLE.1 + i as f32 * row::SUB.1 + (row::SUB.1 - row::SUB.0 * 1.3) / 2.0), line, ss);
    }
    RectF::new(rect.x + rect.w - row::PAD - trail, y - 2.0, trail, Size::S.height())
}

pub(super) fn state_row(c: &mut Ctx, g: &mut Group, id: &str, line: &Line, m: &mut dyn Measure) {
    let (icon, colors) = tone(c, line.tone);
    g.row(c, Row::new(id, &line.title, &line.sub, Trail::None).icon(icon, colors), m);
}

/// The service's state when it is not ready: what happened, what it means for the text, what can be done.
pub(super) fn banner(c: &mut Ctx, (x, y, w): (f32, f32, f32), banner: &Banner, m: &mut dyn Measure) -> f32 {
    let (icon, colors) = tone(c, banner.tone);
    let mut g = Group::new(c, "dispatcher-banner", x, y, w);
    long_row(c, &mut g, "dispatcher-banner-row", (&banner.title, &banner.lines.join("\n")), Some((icon, colors)), 0.0, m);
    let y = g.end(c) + 8.0;
    if banner.actions.is_empty() { return y + 6.0; }
    let actions: Vec<(&str, A)> = banner.actions.iter().map(|(t, a)| (t.as_str(), *a)).collect();
    flow(c, (x, y, w), "banner-act", &actions, banner.tone == Tone::Bad && actions.len() == 2, Size::S, m) + 8.0
}

pub(super) fn paths(c: &mut Ctx, x: f32, y: f32, w: f32, rows: &[nova_settings::dispatcher::PathRow], manual: bool,
    m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(c, format!("dispatcher-paths-{manual}"), x, y, w);
    if rows.is_empty() {
        let empty = if manual { "Список пуст: Диспетчер не получит файлов знаний" } else { "Ничего не найдено в корне проекта" };
        g.row(c, Row::new("dispatcher-paths-empty", empty, "", Trail::None), m);
    }
    for (i, row) in rows.iter().enumerate() {
        let (icon, colors) = tone(c, if row.found { Tone::Ok } else { Tone::Bad });
        let width = if manual { 170.0 } else { 90.0 };
        let at = long_row(c, &mut g, &format!("dispatcher-path-{manual}-{i}"), (&row.path, &row.detail), Some((icon, colors)), width, m);
        let mut acts: Vec<(Tint, &str, Action)> = vec![];
        if row.found { acts.push((Tint::Clear, "Открыть", A::OpenPath(i).into())); }
        if manual { acts.push((Tint::Clear, "Убрать", A::RemoveKnowledge(i).into())); }
        c.button_row(&format!("dispatcher-path-act-{manual}-{i}"), at.x + at.w, at.y, Size::S, &acts, m);
    }
    g.end(c) + 14.0
}

pub(super) fn roots(c: &mut Ctx, x: f32, y: f32, w: f32, values: &[String], m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(c, "dispatcher-roots", x, y, w);
    if values.is_empty() { g.row(c, Row::new("dispatcher-roots-empty", "Дополнительных папок нет", "", Trail::None), m); }
    for (i, value) in values.iter().enumerate() {
        let at = g.row(c, Row::new(&format!("dispatcher-root-{i}"), value, "", Trail::Space(90.0, Size::S.height())), m).control;
        c.button_row(&format!("dispatcher-root-remove-{i}"), at.x + at.w, at.y, Size::S, &[(Tint::Clear, "Убрать", A::RemoveRoot(i).into())], m);
    }
    g.end(c) + 14.0
}
