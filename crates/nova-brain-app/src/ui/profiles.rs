// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Серверы моделей» page in place of the chat: the user's own model
//! servers, one row each with how it is doing (works, key not taken, no
//! answer — click to look again), «Изменить» and «Удалить»; and the form
//! that adds or edits one — its API, name, address, model, key, how many
//! tasks at once and what the dispatcher is told of it — with a line under
//! the fields that need one, how long the saved key is, and «Проверить
//! подключение» with what the server answered. Under the list «Sudo без
//! пароля» ([`super::sudo`]). The page scrolls when it is taller than the
//! window: on a low screen the form's «Сохранить» is under its fields (#1696).

use crate::words::pages as w;
use super::field::{field, FieldSpots, FIELD_H};
use super::{g, BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::profiles::{ApiKind, Form, FormField, Health, ProfilesPage};
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, TextStyle, Tint};
use nova_theme::Color;

const ROW: f32 = 58.0;
const WIDTH: f32 = 640.0;
/// A line under a field, and a line of the check's result.
const NOTE: f32 = 18.0;
const LABEL_W: f32 = 120.0;
/// The least a server's name keeps beside its buttons; less, and they go
/// under it.
const NAME_LEAST: f32 = 160.0;
/// A form narrower than this has each label over its field, not beside it
/// (#2121): beside, the fields would be too short to read and the row of
/// buttons would run past the card.
const SIDE_BY_SIDE: f32 = 520.0;
/// A label's line over its field.
const LABEL_LINE: f32 = 20.0;
/// Between two buttons or chips of a row, and between two rows of them.
const BETWEEN: f32 = 8.0;

/// The page in `main`, scrolled by `app.profiles.scroll` (kept between
/// its start and its end here); `focused`: the window has the keyboard.
pub(super) fn profiles(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, main: RectF, focused: bool, m: &mut dyn Measure) {
    spots.clear();
    b.hit(main, BrainAction::Transcript);
    let top = main.y + 14.0;
    let end = b.reach(|aside| page(aside, app, &mut FieldSpots::default(), main, top, focused, m));
    // The page ends a little past what it draws, as it starts a little under the top.
    let full = end - main.y + 14.0;
    app.profiles.scroll = app.profiles.scroll.clamp(0.0, (full - main.h).max(0.0));
    b.clip(Some(main));
    page(b, app, spots, main, top - app.profiles.scroll, focused, m);
    b.clip(None);
}

/// The page drawn from `y` down in `main`; returns where it ends.
fn page(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, main: RectF, mut y: f32, focused: bool, m: &mut dyn Measure) -> f32 {
    let page = &app.profiles;
    let w = (main.w - 2.0 * g::PAD).min(WIDTH);
    let x = main.x + (main.w - w) / 2.0;
    // The rest of Помощник's settings, and the voice, are the system's.
    let more = Button::new(w::assistant_settings(), Size::M).icon(Icon::Gear);
    let done = Button::new(w::done(), Size::M);
    let buttons = vec![("pf-settings", more, BrainAction::AssistantSettings), ("pf-done", done, BrainAction::CloseProfiles)];
    y = super::page_head::head(b, w::model_servers(), buttons, x, y, w, m);
    let ss = b.ts(12.5, 400, b.text2());
    for r in nova_paint::wrap::ranges(w::about_servers(), w, &ss, m) {
        b.line(x, y, 18.0, w::about_servers()[r].trim(), ss);
        y += 18.0;
    }
    y += 14.0;
    match &page.form {
        Some(form) => y = form_card(b, page, form, spots, RectF::new(x, y, w, 0.0), focused, m),
        None => {
            y = list(b, page, RectF::new(x, y, w, f32::INFINITY), m);
            y = super::sudo::row(b, &app.full_access, RectF::new(x, y + 16.0, w, f32::INFINITY), m);
        }
    }
    // What happened last on the page.
    if let Some(status) = page.status.as_ref() {
        let st = b.ts(12.5, 500, b.text2());
        b.line(x, y + 6.0, 20.0, m.ellipsize(status, w, &st), st);
        y += 26.0;
    }
    y
}

/// Green, red or grey: how a server is doing.
fn tone(b: &B, ok: Option<bool>) -> Color {
    match ok {
        Some(true) => b.theme.accent.success,
        Some(false) => b.theme.accent.danger,
        None => b.p.text_tertiary,
    }
}

/// The profiles, one row each, and «Добавить»; returns the y below.
fn list(b: &mut B, page: &ProfilesPage, r: RectF, m: &mut dyn Measure) -> f32 {
    let mut y = r.y;
    if page.loaded && page.list.is_empty() {
        let st = b.ts(13.5, 400, b.text2());
        b.line(r.x, y, 22.0, w::no_servers(), st);
        y += 32.0;
    }
    for p in &page.list {
        if y + ROW + Size::L.height() + 20.0 > r.y + r.h {
            break;
        }
        let buttons = [(w::delete(), BrainAction::DeleteProfile(p.name.clone())), (w::edit(), BrainAction::EditProfile(p.name.clone()))]
            .map(|(label, action)| (Button::new(label, Size::S).disabled(page.busy), action));
        let buttons_w: f32 = buttons.iter().map(|(button, _)| button.width(m) + 8.0).sum();
        // How it is doing: a dot and a word; a click looks again.
        let (ok, word) = page.looks.get(&p.name).map(|l| l.health.word()).unwrap_or((None, String::new()));
        let word = if word.is_empty() { w::check().to_string() } else { word };
        let ws = b.ts(12.5, 500, tone(b, ok));
        let pill_w = m.text_width(&word, &ws) + 30.0;
        let tx = r.x + 14.0 + 18.0 + 12.0;
        // Narrow: the buttons go under the name, not onto it (#2121).
        let under = r.x + r.w - 12.0 - buttons_w - pill_w - 8.0 - tx - 8.0 < NAME_LEAST;
        let h = if under { ROW + Size::S.height() + 6.0 } else { ROW };
        let row = RectF::new(r.x, y, r.w, h);
        b.frost("pf-row", row, 14.0);
        let icon = RectF::new(row.x + 14.0, row.y + (ROW - 18.0) / 2.0, 18.0, 18.0);
        b.icon(icon, Icon::Server, b.text2());
        // Buttons on the right, from the end: beside the name, or under it.
        let mut right = row.x + row.w - 12.0;
        let by = if under { row.y + ROW - 6.0 } else { row.y + (ROW - Size::S.height()) / 2.0 };
        for (button, action) in buttons {
            right -= button.width(m);
            b.button("pf-row-btn", right, by, button, action, m);
            right -= 8.0;
        }
        if under {
            right = row.x + row.w - 12.0;
        }
        let pill = RectF::new(right - pill_w, row.y + (ROW - 24.0) / 2.0, pill_w, 24.0);
        let color = tone(b, ok);
        b.plate("pf-health", pill, PlateStyle::fill(12.0, color.with_alpha(0.12), color.with_alpha(0.12)));
        b.plate("pf-health-dot", RectF::new(pill.x + 10.0, pill.y + 8.5, 7.0, 7.0), PlateStyle::fill(3.5, color, color));
        b.line(pill.x + 22.0, pill.y, pill.h, word, ws);
        b.hit(pill, BrainAction::LookProfile(p.name.clone()));
        right = pill.x - 8.0;
        let max = (right - tx - 8.0).max(40.0);
        let ns = b.ts(14.0, 600, b.text1());
        b.line(tx, row.y + 9.0, 20.0, m.ellipsize(&p.name, max, &ns), ns);
        let model = p.model.as_deref().unwrap_or(w::default_model());
        let slots = p.runner.slots.map_or(String::new(), w::slots);
        let sub = format!("{} · {} · {model}{slots}", short_kind(p.kind), p.base_url);
        let ss = b.mono(11.5, b.text2());
        b.line(tx, row.y + 31.0, 18.0, m.ellipsize(&sub, max, &ss), ss);
        y += h + 8.0;
    }
    y += 6.0;
    let add = Button::new(w::add_server(), Size::L).icon(Icon::Plus).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(page.busy && !page.loaded);
    b.button("pf-add", r.x, y, add, BrainAction::AddProfile, m);
    y + Size::L.height() + 8.0
}

/// «Claude Code» or «Codex»: who runs a profile of this API.
fn short_kind(kind: ApiKind) -> &'static str {
    match kind {
        ApiKind::Anthropic => "Anthropic · Claude Code",
        ApiKind::OpenAi => "OpenAI · Codex",
    }
}

/// The line under the key: whether one is saved and how long it is.
fn key_line(page: &ProfilesPage, form: &Form) -> Option<String> {
    let look = page.looks.get(form.editing.as_ref()?)?;
    Some(match look.key_len.as_ref()? {
        Ok(Some(n)) => w::key_saved(*n),
        Ok(None) => w::no_key().into(),
        Err(err) => w::keyring_silent(err),
    })
}

/// The lines under field `f`.
fn notes(page: &ProfilesPage, form: &Form, f: FormField) -> Vec<String> {
    let note = match f {
        FormField::Key => key_line(page, form).unwrap_or_else(|| form.note(f).to_string()),
        _ => form.note(f).to_string(),
    };
    if note.is_empty() {
        Vec::new()
    } else {
        vec![note]
    }
}

/// The check's lines: each step, then what the server said.
fn result_lines(health: &Health) -> Vec<(Option<bool>, String)> {
    match health {
        Health::Unknown => Vec::new(),
        Health::Checking => vec![(None, w::checking().into())],
        Health::Failed(err) => vec![(Some(false), err.clone())],
        Health::Checked(p) => {
            let mut lines: Vec<(Option<bool>, String)> = p.steps.iter().map(|s| (Some(s.ok), s.text.clone())).collect();
            if let Some(said) = &p.said {
                lines.push((None, w::server_said(said)));
            }
            lines
        }
    }
}

/// A server's answer runs on at most this many lines; the rest is cut.
const SAID_LINES: usize = 4;

/// `text` wrapped into lines `w` wide, at most `max` of them (the last cut).
fn wrapped(text: &str, w: f32, st: &TextStyle, max: usize, m: &mut dyn Measure) -> Vec<String> {
    nova_paint::wrap::lines(text, w, max, st, m).lines
}

/// Where items `widths` wide stand in rows `room` wide, [`BETWEEN`] apart:
/// each one's x from the row's start, its width and its row. One wider than
/// the room stands alone on its row.
fn flow(widths: &[f32], room: f32) -> Vec<(f32, f32, usize)> {
    let (mut x, mut row) = (0.0, 0);
    widths
        .iter()
        .map(|&w| {
            if x > 0.0 && x + w > room {
                (x, row) = (0.0, row + 1);
            }
            let at = (x, w, row);
            x += w + BETWEEN;
            at
        })
        .collect()
}

/// The form in a card at `r` (its height is the form's); returns the y below.
fn form_card(b: &mut B, page: &ProfilesPage, form: &Form, spots: &mut FieldSpots, r: RectF, focused: bool, m: &mut dyn Measure) -> f32 {
    let (x, w) = (r.x + 20.0, r.w - 40.0);
    // Where the fields start, and the line their labels take over them.
    let (inset, label_h) = if w >= SIDE_BY_SIDE { (LABEL_W, 0.0) } else { (0.0, LABEL_LINE) };
    let fw = w - inset;
    let ns = b.ts(11.5, 400, b.p.text_tertiary);
    let field_notes: Vec<Vec<String>> = FormField::ALL
        .iter()
        .map(|&f| notes(page, form, f).iter().flat_map(|n| wrapped(n, fw, &ns, 3, m)).collect())
        .collect();
    // The check's lines wrapped, each with its style.
    let mut result: Vec<(String, TextStyle)> = Vec::new();
    for (good, text) in result_lines(&page.checked) {
        let (mark, c) = match good {
            Some(true) => ("✓ ", b.theme.accent.success),
            Some(false) => ("✕ ", b.theme.accent.danger),
            None => ("", b.text2()),
        };
        let st = b.ts(12.5, if good.is_some() { 500 } else { 400 }, c);
        let max = if good.is_some() { 3 } else { SAID_LINES };
        for line in wrapped(&format!("{mark}{text}"), fw - 6.0, &st, max, m) {
            result.push((line, st));
        }
    }
    let models = page.found_models();
    let notes_n: usize = field_notes.iter().map(Vec::len).sum();
    // The API's chips and the buttons, each a row that wraps in the fields' width.
    let kinds: Vec<(ApiKind, String, TextStyle)> = ApiKind::ALL
        .into_iter()
        .map(|kind| (kind, format!("{} · {}", kind.label(), kind.provider().label()), b.ts(12.5, if kind == form.kind { 600 } else { 500 }, b.text1())))
        .collect();
    let kind_at = flow(&kinds.iter().map(|(_, label, st)| m.text_width(label, st) + 26.0).collect::<Vec<_>>(), fw);
    let kind_rows = kind_at.last().map_or(1, |&(_, _, row)| row + 1);
    let buttons = [
        ("pf-save", Button::new(w::save(), Size::M).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(page.busy), BrainAction::SaveProfile),
        ("pf-check", Button::new(w::check_connection(), Size::M).icon(Icon::Server).disabled(page.checked == Health::Checking), BrainAction::CheckProfile),
        ("pf-cancel", Button::new(w::cancel(), Size::M), BrainAction::CancelProfile),
    ];
    let button_at = flow(&buttons.iter().map(|(_, button, _)| button.width(m)).collect::<Vec<_>>(), fw);
    let button_rows = button_at.last().map_or(1, |&(_, _, row)| row + 1);
    let row_h = |n: usize, h: f32| n as f32 * h + (n - 1) as f32 * BETWEEN;
    let fields = FormField::ALL.len() as f32 * (label_h + FIELD_H + 10.0);
    let mut h = 20.0 + 34.0 + label_h + row_h(kind_rows, FIELD_H) + 10.0 + fields + notes_n as f32 * NOTE + 12.0 + row_h(button_rows, Size::M.height()) + 18.0;
    if !result.is_empty() {
        h += 12.0 + result.len() as f32 * NOTE + 10.0;
    }
    if models.len() > 1 {
        h += 10.0 + Size::S.height();
    }
    let card = RectF::new(r.x, r.y, r.w, h);
    b.frost("pf-card", card, 18.0);
    let mut y = card.y + 18.0;
    let ts = b.ts(15.0, 600, b.text1());
    let title = match &form.editing {
        Some(name) => w::server_named(name),
        None => w::new_server().into(),
    };
    b.line(x, y, 24.0, m.ellipsize(&title, w, &ts), ts);
    y += 36.0;
    let ls = b.ts(13.0, 500, b.text2());
    // The API: two chips, the chosen one lit.
    b.line(x, y, if label_h > 0.0 { label_h } else { FIELD_H }, w::kind(), ls);
    y += label_h;
    for ((kind, label, st), (dx, cw, row)) in kinds.into_iter().zip(kind_at) {
        let chip = RectF::new(x + inset + dx, y + 3.0 + row as f32 * (FIELD_H + BETWEEN), cw, FIELD_H - 6.0);
        if kind == form.kind {
            b.selfrost("pf-kind-on", chip, chip.h / 2.0);
        } else {
            b.raised("pf-kind", chip, chip.h / 2.0);
        }
        b.line(chip.x + 13.0, chip.y, chip.h, label, st);
        b.hit(chip, BrainAction::ProfileKind(kind));
    }
    y += row_h(kind_rows, FIELD_H) + 10.0;
    for (f, lines) in FormField::ALL.into_iter().zip(field_notes) {
        b.line(x, y, if label_h > 0.0 { label_h } else { FIELD_H }, f.label(), ls);
        y += label_h;
        let fr = RectF::new(x + inset, y, fw, FIELD_H);
        field(b, spots, form, f, fr, focused && form.focus == f, m);
        y += FIELD_H;
        for note in lines {
            b.line(x + inset + 2.0, y + 1.0, NOTE, note, ns);
            y += NOTE;
        }
        y += 10.0;
    }
    y += 12.0;
    for ((tag, button, action), (dx, _, row)) in buttons.into_iter().zip(button_at) {
        b.button(tag, x + inset + dx, y + row as f32 * (Size::M.height() + BETWEEN), button, action, m);
    }
    y += row_h(button_rows, Size::M.height());
    if !result.is_empty() {
        y += 12.0;
        let ok = match &page.checked {
            Health::Checked(p) => Some(p.ok()),
            Health::Failed(_) => Some(false),
            _ => None,
        };
        let color = tone(b, ok);
        let block = RectF::new(x + inset - 10.0, y - 6.0, fw + 10.0, result.len() as f32 * NOTE + 12.0);
        b.plate("pf-result", block, PlateStyle::fill(10.0, color.with_alpha(0.10), color.with_alpha(0.10)));
        for (line, st) in result {
            b.line(x + inset, y, NOTE, line, st);
            y += NOTE;
        }
        y += 10.0;
    }
    // More than one model on the server: pick one into the field.
    if models.len() > 1 {
        y += 10.0;
        let mut mx = x + inset;
        for name in models {
            let chip = Button::new(name, Size::S);
            let cw = chip.width(m);
            if mx + cw > x + w {
                break;
            }
            b.button("pf-model", mx, y, chip, BrainAction::ServerModel(name.clone()), m);
            mx += cw + 6.0;
        }
    }
    card.y + card.h + 4.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter 7 wide.
    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 {
            text.chars().count() as f32 * 7.0
        }
    }

    /// #1696: on a low screen (1700×1044 at 1.75) the form runs past the
    /// window's foot; the page scrolls, «Сохранить» comes into sight.
    #[test]
    fn a_form_taller_than_the_window_scrolls_to_its_buttons() {
        use super::super::tests::{app, marks, theme};
        use super::super::{brain_body, DraftView, Mode, Selection, TranscriptRows};
        let t = theme();
        let mut a = app();
        a.profiles.open = true;
        a.profiles.loaded = true;
        a.profiles.add();
        let size = (970.0, 520.0);
        let save = |a: &mut BrainApp| {
            let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
            let b = brain_body(a, marks(&mut sel, &mut draft, &mut spots, &mut rows), size, &t, Mode::Light, true, &mut Mono);
            b.hits.iter().find(|h| h.action == BrainAction::SaveProfile).map(|h| h.rect)
        };
        let at_top = save(&mut a);
        assert!(at_top.is_none_or(|r| r.y + r.h > size.1), "the form is taller than the window: {at_top:?}");
        a.profiles.scroll = 10_000.0;
        let r = save(&mut a).expect("«Сохранить» scrolled into sight");
        assert!(r.y >= 0.0 && r.y + r.h <= size.1, "inside the window: {r:?}");
        assert!(a.profiles.scroll < 10_000.0 && a.profiles.scroll > 0.0, "the scroll stops at the page's end: {}", a.profiles.scroll);
        a.profiles.cancel();
        assert_eq!(a.profiles.scroll, 0.0, "the list starts at its top again");
    }

    #[test]
    fn a_long_answer_of_the_server_runs_on_lines_and_only_a_very_long_one_is_cut() {
        let st = TextStyle { size: 12.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let said = r#"Ответ сервера: HTTP 401 · {"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        let lines = wrapped(said, 300.0, &st, SAID_LINES, &mut Mono);
        assert!(lines.len() > 1 && lines.concat().contains("authentication_error"), "{lines:?}");
        assert!(!lines.iter().any(|l| l.ends_with('…')), "all of it shows: {lines:?}");
        let long = said.repeat(10);
        let cut = wrapped(&long, 300.0, &st, SAID_LINES, &mut Mono);
        assert_eq!(cut.len(), SAID_LINES);
        assert!(cut.last().unwrap().ends_with('…'));
    }
}
