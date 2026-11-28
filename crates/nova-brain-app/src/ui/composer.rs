// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The message being typed, as Claude Code's composer: one box with «+»
//! (attach files) at its left, the lines of text, the selection under them
//! and the caret, then «Разговор»'s button and the round main button at its
//! right — «Отправить» once there is something to send, «Стоп» while the
//! agent works, in the focus gradient either way. The box keeps the
//! Помощник's violet outline. Under it, the chat's chips (`chips`: folder,
//! «Автономно», the model, the limit). The box grows with the lines up to
//! [`g::DRAFT_LINES`]; its buttons stay on its last line. While talking, the
//! first line says where talk is in place of the placeholder, after the
//! caret: the field takes typing, pastes and dropped files while talking.
//! The lines it draws, measured, go to the window's `DraftView` for the
//! pointer and the arrows.

use crate::words::ui as w;
use super::{aside, attachments, chips, g, note, queued, read_only, sign_in, talk, waiting, BrainAction, B, VIOLET};
use crate::draft::{measured, DraftView};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::{BrainApp, Lines};
use nova_paint::button::ICON;
use nova_paint::{Glass, Icon, PlateStyle, TextStyle, Tint};
use std::ops::Range;

/// Where the composer is drawn: the height it takes (with margins), the
/// text field, the box, the chips menus open over (the model's, the mode's,
/// the folder's) and the regions tooltips stand over: the limit,
/// «Разговор», the main button.
pub(super) struct Placed {
    pub height: f32,
    pub field: RectF,
    pub rect: RectF,
    pub model: RectF,
    pub mode: RectF,
    /// «+», its menu opens over it.
    pub add: RectF,
    pub folder: RectF,
    pub repeat: RectF,
    /// «Кто делает».
    pub who: RectF,
    pub limit: Option<RectF>,
    pub context: RectF,
    /// The chips shown as their glyph: where, what they do, their words.
    pub compact: Vec<(RectF, BrainAction, String)>,
    pub talk: RectF,
    pub main: RectF,
}

/// The box with one line, as the mockup's `.box`.
pub(super) const BOX: f32 = 52.0;
/// From the box's ends to its buttons.
pub(super) const INSET: f32 = 10.0;
/// Between the buttons, and between them and the text.
const BUTTON_GAP: f32 = 8.0;
/// The box's corners (`--radius-composer`).
const RADIUS: f32 = 14.0;
/// From the box to the chips under it.
const CHIPS_GAP: f32 = 8.0;
/// Before talk's line in the empty field: room for the caret.
const CARET_ROOM: f32 = 8.0;
/// Under the chips, to the window's bottom edge.
const MARGIN: f32 = 14.0;
/// Between the transcript and whatever is over the composer.
pub(super) const ABOVE: f32 = 16.0;

/// The buttons of the box `r`, on its last line: «+» at the left,
/// «Разговор» (`talk_w` wide) and the main button at the right.
pub(super) struct Buttons {
    pub attach: RectF,
    pub talk: RectF,
    pub send: RectF,
}

pub(super) fn buttons(r: RectF, talk_w: f32) -> Buttons {
    let y = r.y + r.h - (BOX + g::SEND) / 2.0;
    let send = RectF::new(r.x + r.w - INSET - g::SEND, y, g::SEND, g::SEND);
    let talk = RectF::new(send.x - BUTTON_GAP - talk_w, y, talk_w, g::SEND);
    let attach = RectF::new(r.x + INSET, y, g::SEND, g::SEND);
    Buttons { attach, talk, send }
}

/// The message being typed, at the bottom of `main`, with the chips of its
/// files and «Разговор»'s panel over it and the chat's chips under it.
pub(super) fn composer(b: &mut B, app: &mut BrainApp, view: &mut DraftView, main: RectF, focused: bool, m: &mut dyn Measure) -> Placed {
    let st = b.read.style(b.ts(14.0, 400, b.text1()));
    // A line of the draft, as much taller as «Размер текста» makes its text.
    let dl = g::DRAFT_LINE * b.read.k();
    let inner_w = (main.w - 2.0 * g::PAD).clamp(0.0, g::MAX_TEXT + 40.0);
    let talk_w = talk::button_width(b, app, m);
    let probe = buttons(RectF::new(0.0, 0.0, inner_w, BOX), talk_w);
    let text_x = probe.attach.x + probe.attach.w + BUTTON_GAP;
    let text_w = (probe.talk.x - BUTTON_GAP - text_x).max(20.0);
    // Dictated text still being recognised shows at the cursor.
    let preedit = !app.composer.preedit.is_empty();
    let d = &app.composer.draft;
    let (text, cursor) = if preedit {
        (format!("{}{}{}", &d.text()[..d.caret()], app.composer.preedit, &d.text()[d.caret()..]), d.caret() + app.composer.preedit.len())
    } else {
        (d.text().to_string(), d.caret())
    };
    let lines = draft_lines(&text, text_w, &st, m);
    let count = lines.len();
    let shown = count.clamp(1, g::DRAFT_LINES);
    let h = BOX + (shown - 1) as f32 * dl;
    let status_h = note::height(b, app, inner_w, m);
    let files = &app.composer.attachments;
    let chips_h = attachments::chips_height(b, files, inner_w - 12.0, m);
    let talk_h = talk::panel_height(b, app, inner_w, m);
    let sign_h = sign_in::height(app) + read_only::height(app);
    let aside_h = aside::height(b, app, inner_w, m);
    // The shown chat's own question in words stands with its subtasks' ([`super::asked`]).
    let (asked_h, waits_h, queue_h) = (super::asked::height(b, app, inner_w, m), waiting::height(b, app, inner_w, m), queued::height(app));
    let waits_h = waits_h + asked_h;
    let under = CHIPS_GAP + chips::H + MARGIN;
    let total = h + under + ABOVE + status_h + chips_h + queue_h + waits_h + talk_h + sign_h + aside_h;
    let r = RectF::new(main.x + (main.w - inner_w) / 2.0, main.y + main.h - under - h, inner_w, h);
    if chips_h > 0.0 {
        attachments::chips(b, files, r.x + 6.0, r.y - chips_h, inner_w - 12.0, m);
    }
    if status_h > 0.0 {
        note::draw(b, app, RectF::new(r.x, r.y - chips_h - status_h, r.w, status_h), m);
    }
    if queue_h > 0.0 {
        queued::card(b, app, RectF::new(r.x, r.y - chips_h - status_h - queue_h, r.w, queue_h), m);
    }
    // Subtasks that wait for the user, over the queue ([`waiting`]).
    let queue_h = queue_h + waits_h;
    if waits_h > asked_h {
        waiting::card(b, app, RectF::new(r.x, r.y - chips_h - status_h - queue_h + asked_h, r.w, waits_h - asked_h), m);
    }
    if asked_h > 0.0 {
        super::asked::card(b, app, RectF::new(r.x, r.y - chips_h - status_h - queue_h, r.w, asked_h), m);
    }
    // What stands over the queue (talk, «Войти», «/btw») stands over it by its height.
    let status_h = status_h + queue_h;
    if talk_h > 0.0 {
        talk::panel(b, app, RectF::new(r.x, r.y - chips_h - status_h - talk_h, r.w, talk_h), m);
    }
    if sign_h > 0.0 {
        // «Войти» and the note of a session only read never stand together (a read one starts no agent).
        let at = RectF::new(r.x, r.y - chips_h - status_h - talk_h - sign_h, r.w, sign_h);
        if app.read_only() {
            read_only::note(b, at, m);
        } else {
            sign_in::note(b, app, at, m);
        }
    }
    if aside_h > 0.0 {
        aside::card(b, app, RectF::new(r.x, r.y - chips_h - status_h - talk_h - sign_h - aside_h, r.w, aside_h), m);
    }
    frame(b, r);
    b.hit(r, BrainAction::Composer);
    let (tx, ty) = (r.x + text_x, r.y + (BOX - dl).max(0.0) / 2.0);
    // The view stays put and follows the caret when it moves.
    let cur_line = line_of(&lines, cursor);
    let first = view.first_line(cur_line, (cursor, app.composer.draft.revision()), count, shown);
    // Places on the lines in view and one either side (↑ and ↓ reach those).
    let mut stops = vec![Vec::new(); count];
    for n in measured(first, shown, count) {
        stops[n] = line_stops(&text, lines[n].clone(), &st, m);
    }
    let x_of = |n: usize, at: usize| stops[n].iter().rev().find(|s| s.0 <= at).map_or(0.0, |s| s.1);
    if text.is_empty() && app.talk.state.on() {
        // After the caret: the field is still the user's to type in.
        talk::status(b, app, tx + CARET_ROOM, ty, text_w - CARET_ROOM, dl, m);
    } else if let Some(next) = app.next_prompt().filter(|_| text.is_empty()) {
        aside::ghost(b, next, tx, ty, text_w, dl, m);
    } else if text.is_empty() {
        let ps = b.read.style(b.ts(14.0, 400, b.p.text_tertiary));
        // «Ответить своими словами» on a waiting task's card: the message is that task's ([`waiting`]).
        let to_task = app.task_replying().map(|s| crate::words::waits::to_task(&nova_brain::title::shown(&s.title)));
        let hint = match (app.current, app.cloud().open) {
            _ if to_task.is_some() => to_task.as_deref().unwrap_or_default(),
            (None, Some(_)) => nova_brain::words::cloud::hint(),
            (None, None) if app.cloud().next => nova_brain::words::cloud::new_hint(),
            (Some(_), _) => w::composer_open(),
            (None, None) => w::composer_new(),
        };
        b.line(tx, ty, dl, m.ellipsize(hint, text_w, &ps), ps);
    }
    let selection = if preedit { None } else { app.composer.draft.selection() };
    for (k, range) in lines.iter().enumerate().skip(first).take(shown) {
        let y = ty + (k - first) as f32 * dl;
        if let Some(sel) = &selection {
            let (from, to) = (sel.start.max(range.start), sel.end.min(range.end));
            let more = sel.end > range.end && k + 1 < count;
            let wrapped = lines.get(k + 1).is_some_and(|next| next.start == range.end);
            if from < to || (from == to && more && sel.start <= range.end) {
                let x0 = tx + x_of(k, from);
                let x1 = tx + x_of(k, to) + if more && !wrapped { 5.0 } else { 0.0 };
                b.highlight(RectF::new(x0, y, (x1 - x0).max(0.0), dl));
            }
        }
        b.line(tx, y, dl, text[range.clone()].to_string(), st);
    }
    // As on macOS, a selection stands in for the caret. While talking the
    // caret stays before talk's line: typing, pasting and dropping files
    // go on as ever.
    if focused && selection.is_none() {
        let y = ty + (cur_line.saturating_sub(first)) as f32 * dl + 1.0;
        let c = b.theme.accent.nova;
        b.plate("caret", RectF::new(tx + x_of(cur_line, cursor), y, 2.0, dl - 2.0), PlateStyle::fill(1.0, c, c));
    }
    // A wrapped line's last place is the next line's first: the caret
    // never stands there, so ↑, ↓ and clicks don't either.
    let places = stops
        .into_iter()
        .enumerate()
        .map(|(n, mut s)| {
            if lines.get(n + 1).is_some_and(|next| next.start == lines[n].end) && s.len() > 1 {
                s.pop();
            }
            s
        })
        .collect();
    view.laid(Lines::new(lines, places), (!preedit).then(|| app.composer.draft.revision()), first, shown, (tx, ty), dl);
    let row = buttons(r, talk_w);
    let add = row.attach;
    // The cloud's CLI takes words, not files.
    if app.current.is_some() || (!app.cloud().next && app.cloud().open.is_none()) {
        attach(b, add);
    }
    talk::button(b, app, row.talk, b.pulse, m);
    let (send, talk) = (row.send, row.talk);
    let icon = RectF::new(send.x + (g::SEND - ICON) / 2.0, send.y + (g::SEND - ICON) / 2.0, ICON, ICON);
    let editing = app.composer.follow.editing().is_some();
    if app.working() && app.composer.draft.is_blank() && app.current.is_some() && !editing {
        // The agent works: stopping it is the main action now.
        main_button(b, "stop", send, BrainAction::Stop);
        let o = (g::SEND - 10.0) / 2.0;
        let c = nova_theme::Color::WHITE;
        b.plate("stop-sq", RectF::new(send.x + o, send.y + o, 10.0, 10.0), PlateStyle::fill(2.5, c, c));
    } else if app.can_send() || editing {
        main_button(b, "send", send, BrainAction::Send);
        // Kept in the queue, queued, or sent (into the running turn too).
        let glyph = match (editing, app.working() && app.follow(false) == nova_brain::queue::Follow::Queue) {
            (true, _) => Icon::Check,
            (false, true) => Icon::Clock,
            (false, false) => Icon::ChevronUp,
        };
        b.icon(icon, glyph, nova_theme::Color::WHITE);
    } else {
        // Nothing to send yet: quiet glass, its arrow still legible (3 : 1
        // at least), and no press to light it.
        let (id, ground) = (b.id("send"), b.ground());
        b.out.extend(Glass::button(g::SEND, Tint::Clear, &ground).prims(&id, send));
        b.hit(send, BrainAction::Send);
        b.icon(icon, Icon::ChevronUp, dead_ink(b.p, b.dark));
    }
    let under = RectF::new(r.x + 4.0, r.y + r.h + CHIPS_GAP, r.w - 8.0, chips::H);
    let chips = chips::chips(b, app, under, m);
    Placed { height: total, field: r, rect: r, model: chips.model, mode: chips.mode, add, folder: chips.folder, repeat: chips.repeat, who: chips.who, limit: chips.limit, context: chips.context, compact: chips.compact, talk, main: send }
}

/// The box: solid as Claude Code's, ringed in the Помощник's violet with a
/// soft halo of it (the mockup's `.box` shadow).
fn frame(b: &mut B, r: RectF) {
    let violet = b.theme.accent.agent_from;
    let drops = [(0.0, 0.0, 5.0, violet.with_alpha(if b.dark { 0.14 } else { 0.08 })), (6.0, 18.0, 0.0, b.p.shadow_soft)];
    b.drops("composer", r, RADIUS, &drops);
    let style = PlateStyle { ring: violet.with_alpha(if b.dark { 0.60 } else { 0.45 }), ring_w: 1.5, ..b.strong(RADIUS) };
    b.plate("composer", r, style);
}

/// «+»: a clear round button that opens its menu, as Claude Code's: files
/// to attach, the commands, a file of the chat's folder.
fn attach(b: &mut B, r: RectF) {
    b.round("attach", r, Tint::Clear, false, BrainAction::ChipMenu(nova_brain::models::Chip::Add));
    let o = (r.h - ICON) / 2.0;
    b.icon(RectF::new(r.x + o, r.y + o, ICON, ICON), Icon::Plus, b.text2());
}

/// The round main button in the focus gradient, with its glow.
fn main_button(b: &mut B, tag: &str, r: RectF, action: BrainAction) {
    b.gradient(tag, r, VIOLET);
    b.hit(r, action);
}

/// The send button's arrow with nothing to send: the secondary text,
/// lifted towards the text in the dark theme to keep 3 : 1 on the composer.
fn dead_ink(p: &nova_theme::Palette, dark: bool) -> nova_theme::Color {
    if dark {
        p.text_secondary.mix(p.text, 0.5)
    } else {
        p.text_secondary
    }
}

/// The draft's lines as byte ranges: its own line breaks, then wrapping.
pub(super) fn draft_lines(text: &str, max: f32, st: &TextStyle, m: &mut dyn Measure) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        for r in nova_paint::wrap::ranges(line, max, st, m) {
            out.push(start + r.start..start + r.end);
        }
        start += line.len() + 1;
    }
    out
}

/// The line the cursor is on: the last starting at or before it (a wrapped
/// line ends where the next begins).
pub(super) fn line_of(lines: &[Range<usize>], cursor: usize) -> usize {
    lines.iter().rposition(|l| l.start <= cursor).unwrap_or(0)
}

/// Every place between letters of a line and its x from the line's start,
/// from one shaping of the line.
pub(super) fn line_stops(text: &str, line: Range<usize>, st: &TextStyle, m: &mut dyn Measure) -> Vec<(usize, f32)> {
    m.caret_stops(&text[line.clone()], st).into_iter().map(|(i, x)| (line.start + i, x)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::models::Chip;
    use nova_brain::Layout;
    use nova_theme::Color;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn style() -> TextStyle {
        TextStyle { size: 10.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false }
    }

    #[test]
    fn the_cursor_line_across_wrapped_lines() {
        let st = style();
        let text = "one two three\nfour";
        let lines = draft_lines(text, 60.0, &st, &mut Mono);
        assert_eq!(lines, [0..8, 8..13, 14..18]);
        assert_eq!(line_of(&lines, text.len()), 2);
        assert_eq!(line_of(&lines, 8), 1, "the wrap point is the next line's");
        assert_eq!(line_of(&lines, 0), 0);
        let stops = line_stops(text, lines[2].clone(), &st, &mut Mono);
        assert_eq!(stops.last(), Some(&(18, 4.0 * 5.5)));
    }

    #[test]
    fn the_drawn_lines_go_to_the_view() {
        use crate::ui::{brain_body, Marks};
        let theme = nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let chat = nova_brain::NewChat { provider: nova_brain::Provider::CLAUDE, model: None, autonomy: nova_brain::Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut app = BrainApp::new("/nonexistent/nova-brain-composer.sock".into(), chat, std::sync::Arc::new(|| {}));
        app.composer.draft = nova_brain::Draft::new("первая строка\nвторая");
        app.composer.draft.select(0.."первая".len());
        let (mut sel, mut view) = (Default::default(), DraftView::default());
        let mut spots = crate::ui::FieldSpots::default();
        let mut rows = crate::ui::TranscriptRows::default();
        let marks = Marks { selection: &mut sel, draft: &mut view, copied: None, form: &mut spots, rows: &mut rows, drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.0, tip: None, strip: None, keyed: None, read: Default::default() };
        let body = brain_body(&mut app, marks, (1000.0, 600.0), &theme, nova_theme::Mode::Light, true, &mut Mono);
        let lit: Vec<_> = body.prims.iter().filter(|p| matches!(p, nova_paint::Prim::Plate { id, .. } if id.contains("selection"))).collect();
        assert_eq!(lit.len(), 1, "one line is lit");
        let layout = view.layout(&app.composer.draft);
        assert_eq!(layout.lines().len(), 2);
        assert!(layout.x(1, "первая строка\nвто".len()) > 0.0, "measured");
    }

    #[test]
    fn a_short_models_chip_keeps_its_effort() {
        let mut a = app();
        a.new_chat.model = Some("opus".into());
        a.pick_effort(Some("low".into()));
        let b = body(&mut a, nova_theme::Mode::Light);
        let texts: Vec<&str> = b.prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"opus") && texts.contains(&"Низкое"), "«opus Низкое», as Claude Code's: {texts:?}");
    }

    fn theme() -> nova_theme::Theme {
        nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    fn app() -> BrainApp {
        let chat = nova_brain::NewChat { provider: nova_brain::Provider::CLAUDE, model: None, autonomy: nova_brain::Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-composer.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    fn body(app: &mut BrainApp, mode: nova_theme::Mode) -> crate::ui::Body {
        body_at(app, mode, (1100.0, 700.0))
    }

    fn body_at(app: &mut BrainApp, mode: nova_theme::Mode, size: (f32, f32)) -> crate::ui::Body {
        use crate::ui::{brain_body, Marks};
        let (mut sel, mut view) = (Default::default(), DraftView::default());
        let (mut spots, mut rows) = (crate::ui::FieldSpots::default(), crate::ui::TranscriptRows::default());
        let marks = Marks { selection: &mut sel, draft: &mut view, copied: None, form: &mut spots, rows: &mut rows, drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.0, tip: None, strip: None, keyed: None, read: Default::default() };
        brain_body(app, marks, size, &theme(), mode, true, &mut Mono)
    }

    fn hit(body: &crate::ui::Body, f: impl Fn(&BrainAction) -> bool) -> RectF {
        body.hits.iter().find(|h| f(&h.action)).map(|h| h.rect).expect("a hit")
    }

    #[test]
    fn the_box_holds_its_buttons_on_one_line_and_the_chips_go_under_it() {
        use crate::ui::TalkAction;
        for mode in [nova_theme::Mode::Light, nova_theme::Mode::Dark] {
            let mut a = app();
            let body = body(&mut a, mode);
            let composer = hit(&body, |a| *a == BrainAction::Composer);
            assert_eq!(composer.h, BOX, "{mode:?}: one line, one box");
            assert!(composer.w <= g::MAX_TEXT + 40.0);
            let buttons = [hit(&body, |a| *a == BrainAction::ChipMenu(Chip::Add)), hit(&body, |a| *a == BrainAction::Talk(TalkAction::Toggle)), hit(&body, |a| *a == BrainAction::Send)];
            for r in &buttons {
                assert_eq!((r.y, r.h), (composer.y + (BOX - g::SEND) / 2.0, g::SEND), "{mode:?}: centred in the box: {buttons:?}");
            }
            assert_eq!(buttons[0].x, composer.x + INSET, "«+» at the left");
            assert_eq!(buttons[2].x + buttons[2].w, composer.x + composer.w - INSET, "send at the right");
            assert_eq!(buttons[2].x - (buttons[1].x + buttons[1].w), BUTTON_GAP);
            // The placeholder and the caret start at one x, past «+».
            let hint = body.prims.iter().find_map(|p| match p {
                nova_paint::Prim::Text { pos, text, .. } if text.starts_with("Поставьте задачу") => Some(pos.0),
                _ => None,
            });
            let caret = body.prims.iter().find_map(|p| match p {
                nova_paint::Prim::Plate { id, rect, .. } if id.contains("caret") => Some(rect.x),
                _ => None,
            });
            assert_eq!(hint, Some(buttons[0].x + buttons[0].w + BUTTON_GAP));
            assert_eq!(caret, hint, "the caret where the text starts");
            // The chips: one row under the box, one height, inside its width.
            let chips = [hit(&body, |a| *a == BrainAction::ChipMenu(Chip::Folder)), hit(&body, |a| *a == BrainAction::ChipMenu(Chip::Mode)), hit(&body, |a| *a == BrainAction::ModelMenu)];
            for r in &chips {
                assert_eq!((r.y, r.h), (composer.y + composer.h + CHIPS_GAP, chips::H), "{mode:?}: under the box: {chips:?}");
                assert!(r.x >= composer.x && r.x + r.w <= composer.x + composer.w);
            }
            assert!(chips[0].x < chips[1].x && chips[1].x + chips[1].w < chips[2].x, "folder, the mode, then the model at the right");
            let who = hit(&body, |a| *a == BrainAction::ChipMenu(Chip::Who));
            assert!(chips[2].x + chips[2].w <= who.x, "«Кто делает» after the model: {chips:?} {who:?}");
            assert_eq!(who.x + who.w, composer.x + composer.w - 4.0, "no limit told: «Кто делает» ends the row");
            assert!(composer.y + composer.h + CHIPS_GAP + chips::H + MARGIN <= 700.0 + 0.5);
        }
    }

    #[test]
    fn a_long_draft_grows_the_box_and_keeps_the_buttons_on_its_last_line() {
        let mut a = app();
        a.composer.draft = nova_brain::Draft::new("1\n2\n3\n4\n5\n6\n7\n8");
        let body = body(&mut a, nova_theme::Mode::Light);
        let composer = hit(&body, |a| *a == BrainAction::Composer);
        assert_eq!(composer.h, BOX + (g::DRAFT_LINES - 1) as f32 * g::DRAFT_LINE, "as many lines as it shows");
        let send = hit(&body, |a| *a == BrainAction::Send);
        assert_eq!(send.y + send.h, composer.y + composer.h - (BOX - g::SEND) / 2.0);
    }

    #[test]
    fn the_transcript_scrolls_its_last_line_whole_above_the_composer() {
        use nova_brain::{Entry, Event, Item};
        let mut a = app();
        a.current = Some(1);
        for i in 0..40u64 {
            a.transcript.push(Entry { seq: 2 * i + 1, at: 0, item: Item::user(format!("вопрос {i}")) });
            let text = format!("Ответ {i}: первая строка ответа\n\nи последняя строка этого ответа");
            a.transcript.push(Entry { seq: 2 * i + 2, at: 0, item: Item::Agent { event: Event::Text { id: format!("t{i}"), delta: text } } });
        }
        let body = body(&mut a, nova_theme::Mode::Light);
        let composer = hit(&body, |a| *a == BrainAction::Composer);
        let inside = |x: f32, y: f32| x >= composer.x && x < composer.x + composer.w && y >= composer.y && y < composer.y + composer.h;
        let mut last = None;
        for p in &body.prims {
            if let nova_paint::Prim::Text { pos: (x, y), style, text } = p {
                let over = *x >= composer.x && *x < composer.x + composer.w && *y < composer.y + composer.h;
                if over && !inside(*x, *y) && *y > composer.y - 200.0 {
                    let bottom = y + style.size * 1.3;
                    assert!(bottom <= composer.y - ABOVE + 0.5, "«{text}» ends at {bottom}, the composer starts at {}", composer.y);
                    last = Some(text.clone());
                }
            }
        }
        assert_eq!(last.as_deref(), Some("и последняя строка этого ответа"), "the last line is drawn whole");
        assert!(a.scroll.stick, "at the bottom");
    }

    #[test]
    fn the_chips_words_and_the_dead_send_arrow_stand_off_their_ground() {
        let t = theme();
        let over = |under: nova_theme::Color, top: nova_theme::Color| under.mix(top.with_alpha(1.0), top.a).with_alpha(1.0);
        for mode in [nova_theme::Mode::Light, nova_theme::Mode::Dark] {
            let p = t.palette(mode);
            let composer = over(over(p.window, p.tile_strong_top), p.tile_strong_bottom);
            // The chips lie on the window, lit by the pointer.
            let chip = over(p.window.with_alpha(1.0), p.hover);
            assert!(p.text_secondary.contrast(chip) >= 4.5, "{mode:?}: chip words {}", p.text_secondary.contrast(chip));
            let dead = dead_ink(p, mode == nova_theme::Mode::Dark);
            assert!(dead.contrast(composer) >= 3.0, "{mode:?}: the dead arrow {}", dead.contrast(composer));
        }
    }

    #[test]
    fn a_wide_window_names_who_does_it() {
        let mut a = app();
        let body = body_at(&mut a, nova_theme::Mode::Light, (1640.0, 920.0));
        let who = hit(&body, |a| *a == BrainAction::ChipMenu(Chip::Who));
        let texts: Vec<&str> = body.prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(who.w > 60.0 && texts.contains(&"Claude"), "{who:?} {texts:?}");
    }

    #[test]
    fn a_narrow_composer_shortens_the_folder_and_keeps_the_mode_whole() {
        let mut a = app();
        a.new_chat.cwd = "/srv/data/projects/a-rather-long-project-folder-name".into();
        let body = body_at(&mut a, nova_theme::Mode::Light, (900.0, 600.0));
        let texts: Vec<&str> = body.prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&crate::ui::menu::mode_label(nova_brain::Autonomy::Ask)), "{texts:?}");
        assert!(texts.iter().any(|t| t.starts_with("…/proj") && t.ends_with('…')), "the folder is shortened: {texts:?}");
        let mode = hit(&body, |a| *a == BrainAction::ChipMenu(Chip::Mode));
        let model = hit(&body, |a| *a == BrainAction::ModelMenu);
        let composer = hit(&body, |a| *a == BrainAction::Composer);
        assert!(mode.x + mode.w <= model.x, "clear of the model: {mode:?} {model:?}");
        assert!(model.x + model.w <= composer.x + composer.w, "the row inside the box's width");
        let who = hit(&body, |a| *a == BrainAction::ChipMenu(Chip::Who));
        assert!(model.x + model.w <= who.x && who.x + who.w <= composer.x + composer.w, "«Кто делает» a glyph at the end: {model:?} {who:?}");
    }

    #[test]
    fn in_any_width_the_chips_stand_apart_and_the_mode_is_not_under_who_does_it() {
        use nova_brain::models::Chip;
        let mut a = app();
        a.new_chat.cwd = "/srv/data/projects/NovaOS".into();
        let tree = BrainAction::History(crate::ui::sidebar::history::HistoryAction::Isolate);
        let chips = [BrainAction::ChipMenu(Chip::Folder), tree, BrainAction::ChipMenu(Chip::Repeat), BrainAction::ChipMenu(Chip::Mode), BrainAction::ChipMenu(Chip::Who), BrainAction::ModelMenu];
        for sidebar in [false, true] {
            a.layout.sidebar = sidebar;
            for w in (420..=1200).step_by(10) {
                let body = body_at(&mut a, nova_theme::Mode::Light, (w as f32, 700.0));
                let mode = hit(&body, |x| *x == BrainAction::ChipMenu(Chip::Mode));
                let who = hit(&body, |x| *x == BrainAction::ChipMenu(Chip::Who));
                let model = hit(&body, |x| *x == BrainAction::ModelMenu);
                assert!(mode.x + mode.w <= model.x.min(who.x) + 0.5, "{w} {sidebar}: the mode clear of the model and «Кто делает» (#814): {mode:?} {model:?} {who:?}");
                // Its words end inside it, not under the glyph next to it.
                let words = body.prims.iter().find_map(|p| match p {
                    nova_paint::Prim::Text { pos, text, style } if (pos.0 - mode.x).abs() < 12.0 && (pos.1 - mode.y).abs() < chips::H => Some(pos.0 + Mono.text_width(text, style)),
                    _ => None,
                });
                assert!(words.is_some_and(|end| end <= mode.x + mode.w + 0.5), "{w} {sidebar}: the mode's words inside it: {words:?} {mode:?}");
                let rects: Vec<RectF> = chips.iter().filter_map(|c| body.hits.iter().find(|h| h.action == *c).map(|h| h.rect)).collect();
                for (i, r) in rects.iter().enumerate() {
                    for q in &rects[i + 1..] {
                        assert!(r.x + r.w <= q.x + 0.5 || q.x + q.w <= r.x + 0.5, "{w} {sidebar}: chips overlap: {r:?} {q:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_short_window_keeps_the_empty_chat_off_the_status_line() {
        let mut a = app();
        a.status = Some("Служба помощника не запущена. Запустите её: scripts/nova-agentd".into());
        a.layout.sidebar = false;
        for h in [320.0, 360.0, 420.0, 520.0, 700.0] {
            let body = body_at(&mut a, nova_theme::Mode::Light, (420.0, h));
            let texts: Vec<(f32, f32, &str)> = body.prims.iter().filter_map(|p| match p {
                nova_paint::Prim::Text { pos, text, style } => Some((pos.1, pos.1 + style.size * 1.3, text.as_str())),
                _ => None,
            }).collect();
            let status = texts.iter().find(|t| t.2.starts_with("Служба")).expect("the status line").0;
            for (top, bottom, text) in &texts {
                let empty = *text == "Помощник" || text.starts_with("/ —");
                assert!(!empty || *bottom <= status + 0.5, "{h}: «{text}» {top}–{bottom} over the status line at {status} (#814)");
            }
        }
    }

    #[test]
    fn the_mode_chip_names_the_mode_and_its_open_menu_stands_on_a_pill() {
        let mut a = app();
        a.new_chat.autonomy = nova_brain::Autonomy::Plan;
        let texts = |body: &crate::ui::Body| body.prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect::<Vec<_>>();
        let pill = |body: &crate::ui::Body| body.prims.iter().any(|p| matches!(p, nova_paint::Prim::Plate { id, .. } if id.contains("chip-open")));
        let shut = body(&mut a, nova_theme::Mode::Light);
        assert!(texts(&shut).contains(&"План".to_string()) && !pill(&shut), "{:?}", texts(&shut));
        a.toggle_chip(Chip::Mode);
        let open = body(&mut a, nova_theme::Mode::Light);
        assert!(pill(&open), "its menu open: the chip on a pill");
        let modes = open.hits.iter().filter(|h| matches!(h.action, BrainAction::PickAutonomy(_))).count();
        assert_eq!(modes, 5, "the five modes Claude's adapter offers");
        let mode = hit(&open, |a| *a == BrainAction::ChipMenu(Chip::Mode));
        let first = hit(&open, |a| matches!(a, BrainAction::PickAutonomy(_)));
        assert!(first.y + first.h <= mode.y && (first.x - mode.x).abs() <= 8.0, "over the chip, its left edge in line: {first:?} {mode:?}");
        let plate = |id: &str| open.prims.iter().find_map(|p| match p {
            nova_paint::Prim::Plate { id: i, rect, .. } if i.contains(id) => Some(*rect),
            _ => None,
        });
        let (menu, field) = (plate("menu").expect("the menu's card"), plate("composer").expect("the box"));
        assert!((menu.y + menu.h - (field.y + field.h)).abs() < 0.5, "the menu's foot on the box's: {menu:?} {field:?}");
    }

    /// Counts what drawing asks of the measurer.
    #[derive(Default)]
    struct Counting {
        widths: usize,
        stops: usize,
    }
    impl Measure for Counting {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            self.widths += 1;
            Mono.text_width(text, style)
        }
        fn caret_stops(&mut self, text: &str, style: &TextStyle) -> Vec<(usize, f32)> {
            self.stops += 1;
            nova_edit::grapheme::boundaries(text).map(|i| (i, Mono.text_width(&text[..i], style))).collect()
        }
    }

    #[test]
    fn a_long_pasted_draft_is_measured_once_a_line() {
        use crate::ui::{brain_body, Marks};
        let mut a = app();
        a.composer.draft = nova_brain::Draft::new(&"слово 👍🏽 ".repeat(3000));
        let (mut sel, mut view) = (Default::default(), DraftView::default());
        let (mut spots, mut rows) = (crate::ui::FieldSpots::default(), crate::ui::TranscriptRows::default());
        let marks = Marks { selection: &mut sel, draft: &mut view, copied: None, form: &mut spots, rows: &mut rows, drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.0, tip: None, strip: None, keyed: None, read: Default::default() };
        let mut m = Counting::default();
        brain_body(&mut a, marks, (1100.0, 700.0), &theme(), nova_theme::Mode::Light, true, &mut m);
        assert!(m.stops <= g::DRAFT_LINES + 2, "the lines in view and one either side: {}", m.stops);
        let letters = a.composer.draft.text().chars().count();
        assert!(m.widths < letters / 4, "no width for every start of a line: {} for {letters} letters", m.widths);
        let layout = view.layout(&a.composer.draft);
        let last = layout.lines().len() - 1;
        assert!(layout.x(last, a.composer.draft.text().len() - 1) > 0.0, "the caret's line is measured");
    }
}
