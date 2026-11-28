// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The password dialog's body, laid out as the kit's auth sheet has it
//! (Диски, «Сценарий → Отформатировать том»): a round accent icon with a
//! lock, «Нужен пароль администратора» and what is asked, the password
//! field of dots, the hint that the system checks it, polkit's action id
//! in small mono text, and «Отмена» · «Разрешить». A command an agent
//! wants to run as root goes in a box under what is asked ([`super::command`]),
//! and the window is wider and as tall as the box needs. The window has
//! one size ([`size`]); its parts never move as the text changes.

use super::command::CommandBox;
use nova_anim::RectF;
use nova_app::{press::Buttons, Look, Measure, Prim};
use nova_paint::button::{self, Size};
use nova_paint::{recipe, wrap, Button, Ground, Icon, Ids, PlateStyle, ShadowStyle, TextStyle, Tint};
use nova_polkit::prompt::View;
use nova_theme::{Color, Mode, Palette};
use std::ops::Range;

/// What a region does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Cancel,
    Allow,
    Field,
}

mod g {
    pub const W: f32 = 460.0;
    /// With a command to show.
    pub const W_COMMAND: f32 = 600.0;
    pub const PAD: f32 = 22.0;
    pub const TOP: f32 = 20.0;
    pub const ICON: f32 = 40.0;
    pub const TITLE: f32 = 22.0;
    pub const LINE: f32 = 17.0;
    /// Lines the subtitle may take.
    pub const SUB_LINES: usize = 2;
    pub const LABEL: f32 = 16.0;
    pub const FIELD: f32 = 36.0;
    pub const MONO: f32 = 16.0;
    pub const BOTTOM: f32 = 20.0;
    /// The dots of the password.
    pub const DOT: f32 = 7.0;
    pub const GAP: f32 = 5.0;
    pub const INSET: f32 = 14.0;
}

/// The window body's size for `view`: room for two lines of subtitle, one
/// more for the drive when the details name it, and the command's box.
pub fn size(view: &View) -> (u32, u32) {
    let command = command_box(view).map_or(0.0, |b| 12.0 + b.height());
    // An ask has no password, nor polkit's action id under the hint.
    let (field, mono) = if view.words.password() { (g::LABEL + 6.0 + g::FIELD + 12.0, 4.0 + g::MONO) } else { (0.0, 0.0) };
    let h = header_h(view) + command + 16.0 + field + g::LINE + mono + 16.0 + Size::L.height() + g::BOTTOM;
    (width(view) as u32, (g::TOP + h).ceil() as u32)
}

fn width(view: &View) -> f32 {
    if view.text.command.is_some() {
        g::W_COMMAND
    } else {
        g::W
    }
}

/// The box for the command of a root request, laid out for this window.
pub fn command_box(view: &View) -> Option<CommandBox> {
    view.text.command.as_ref().map(|c| CommandBox::new(c, width(view) - 2.0 * g::PAD))
}

fn header_h(view: &View) -> f32 {
    let detail = if view.text.detail.is_some() { g::LINE } else { 0.0 };
    (g::TITLE + sub_lines(view) as f32 * g::LINE + detail).max(g::ICON)
}

/// Lines the subtitle may take: an ask's words are NovaOS's own, made to
/// fit one (the rest ellipsized), so its window is not half empty.
fn sub_lines(view: &View) -> usize {
    if view.words.password() {
        g::SUB_LINES
    } else {
        1
    }
}

/// The field as the dialog shows it this frame.
pub struct State<'a> {
    pub view: &'a View,
    /// The command of a root request, scrolled as the user left it.
    pub command: Option<&'a CommandBox>,
    /// Letters typed, the caret and the selection, in letters.
    pub len: usize,
    pub caret: usize,
    pub selection: Option<Range<usize>>,
    /// «Неверный пароль», in red beside the label, the field outlined red.
    pub error: Option<&'a str>,
    /// What PAM said, in place of the hint.
    pub info: Option<&'a str>,
    /// The password went to the system; the dialog waits for its answer.
    pub checking: bool,
    pub buttons: &'a Buttons<Act>,
}

/// Where the dots were drawn, to turn a click into a place between them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Dots {
    pub rect: RectF,
    x0: f32,
    first: usize,
    len: usize,
}

impl Dots {
    /// The place between letters nearest to `x`.
    pub fn at(&self, x: f32) -> usize {
        let pitch = g::DOT + g::GAP;
        let i = ((x - self.x0 + g::GAP / 2.0) / pitch).round().max(0.0) as usize;
        (self.first + i).min(self.len)
    }
}

/// A laid-out body.
pub struct Body {
    pub prims: Vec<Prim>,
    /// Bottom to top.
    pub hits: Vec<(RectF, Act)>,
    pub dots: Dots,
    /// The command box and the prims its lines were drawn as.
    pub command: Option<(RectF, (u32, u32))>,
}

/// Lays the dialog out for `look`.
pub fn body(st: &State, look: &Look, m: &mut dyn Measure) -> Body {
    let dark = look.mode == Mode::Dark;
    let mut d = Draw { out: Vec::new(), hits: Vec::new(), p: look.theme.palette(look.mode), dark, ids: Ids::new("pk") };
    let accent = look.theme.accent.chosen;
    let w = width(st.view);
    let (x, inner) = (g::PAD, w - 2.0 * g::PAD);
    let mut y = g::TOP;

    // The icon and what is asked.
    let ic = RectF::new(x, y, g::ICON, g::ICON);
    d.shadow("icon", ic, g::ICON / 2.0, (6.0, 14.0, -6.0, accent[1].with_alpha(0.6)));
    d.plate("icon", ic, PlateStyle { rim: Color::WHITE.with_alpha(0.45), ..PlateStyle::fill(g::ICON / 2.0, accent[0], accent[1]) });
    let icon = if st.view.words.password() { Icon::Lock } else { Icon::Spark };
    d.out.push(Prim::Icon { rect: RectF::new(ic.x + 10.0, ic.y + 10.0, 20.0, 20.0), icon, color: Color::WHITE });
    let tx = ic.x + g::ICON + 12.0;
    let tw = w - g::PAD - tx;
    let title = ts(17.0, 650, d.p.text);
    d.line(tx, y, g::TITLE, m.ellipsize(&st.view.words.heading, tw, &title), title);
    let sub = ts(12.5, 400, d.p.text_secondary);
    let mut ty = y + g::TITLE;
    for line in wrap::lines(&st.view.text.subtitle, tw, sub_lines(st.view), &sub, m).lines {
        d.line(tx, ty, g::LINE, line, sub);
        ty += g::LINE;
    }
    if let Some(drive) = &st.view.text.detail {
        let ds = ts(12.0, 400, d.p.text_secondary.with_alpha(0.75));
        // A password's drive keeps its place as the subtitle changes; an
        // ask's words are fixed, its detail follows them.
        let dy = if st.view.words.password() { y + g::TITLE + g::SUB_LINES as f32 * g::LINE } else { ty };
        d.line(tx, dy, g::LINE, m.ellipsize(drive, tw, &ds), ds);
    }
    y += header_h(st.view);
    let mut command = None;
    if let Some(cb) = st.command {
        y += 12.0;
        command = Some(cb.draw(x, y, inner, look, m, &mut d.out));
        y += cb.height();
    }
    y += 16.0;
    let dots = if st.view.words.password() { d.field(st, x, inner, &mut y, look, m) } else { Dots::default() };

    // The hint (or what PAM said) and the action id.
    let hint = ts(12.0, 400, d.p.text_secondary);
    let text = st.info.unwrap_or(&st.view.words.hint);
    d.line(x, y, g::LINE, m.ellipsize(text, inner, &hint), hint);
    y += g::LINE;
    if st.view.words.password() {
        let mono = TextStyle { size: 11.5, weight: 400, color: d.p.text_secondary.with_alpha(0.7), mono: true, read: 0, tracking: 0.0, italic: false };
        d.line(x, y + 4.0, g::MONO, m.ellipsize(&st.view.action_id, inner, &mono), mono);
        y += 4.0 + g::MONO;
    }
    y += 16.0;

    // «Отмена» · «Разрешить».
    let allow = if st.checking { "Проверяю…" } else { st.view.words.allow.as_str() };
    let row = [
        Button::new("Отмена", Size::L).pressed(st.buttons.look(&Act::Cancel)),
        Button::new(allow, Size::L).tint(Tint::Accent(accent[1])).disabled(st.checking).pressed(st.buttons.look(&Act::Allow)),
    ];
    let ground = Ground::new(d.p, dark);
    let rects = button::row(&mut d.out, "pk-btn", x + inner, y, &row, &ground, m);
    d.hits.push((rects[0], Act::Cancel));
    if !st.checking {
        d.hits.push((rects[1], Act::Allow));
    }
    Body { prims: d.out, hits: d.hits, dots, command }
}

impl Draw<'_> {
    /// The password's label (the error beside it) and its field of dots,
    /// from `y`, which it moves past them.
    fn field(&mut self, st: &State, x: f32, inner: f32, y: &mut f32, look: &Look, m: &mut dyn Measure) -> Dots {
        let (d, danger) = (self, look.theme.accent.danger);
        // The label, and the error beside it.
        let label = ts(12.5, 600, d.p.text);
        let mut label_w = inner;
        if let Some(err) = st.error {
            let es = ts(12.0, 600, danger);
            let ew = m.text_width(err, &es).min(inner / 2.0);
            d.line(x + inner - ew, *y, g::LABEL, m.ellipsize(err, ew, &es), es);
            label_w -= ew + 12.0;
        }
        d.line(x, *y, g::LABEL, m.ellipsize(&st.view.words.field, label_w, &label), label);
        *y += g::LABEL + 6.0;

        // The field.
        let field = RectF::new(x, *y, inner, g::FIELD);
        let ring = if st.error.is_some() { Some(danger) } else if look.focused { Some(look.theme.accent.nova) } else { None };
        if let Some(c) = ring {
            if st.error.is_none() {
                d.plate("glow", grow(field, 5.0), PlateStyle { ring: c.with_alpha(0.2), ring_w: 3.0, ..clear(17.0) });
            }
            d.plate("ring", grow(field, 2.0), PlateStyle { ring: c, ring_w: 2.0, ..clear(14.0) });
        }
        let strong = recipe::strong(d.p, 12.0);
        d.plate("field", field, strong);
        d.hits.push((field, Act::Field));
        let dots = d.dots(field, st, look, m);
        *y += g::FIELD + 12.0;
        dots
    }
}

/// Drawing context.
struct Draw<'a> {
    out: Vec<Prim>,
    hits: Vec<(RectF, Act)>,
    p: &'a Palette,
    dark: bool,
    /// Names the plates and shadows the same from frame to frame.
    ids: Ids,
}

impl Draw<'_> {
    fn id(&mut self, tag: &str) -> String {
        self.ids.id(tag)
    }

    fn plate(&mut self, tag: &str, rect: RectF, style: PlateStyle) {
        let id = self.id(tag);
        self.out.push(Prim::Plate { id, rect, style });
    }

    fn shadow(&mut self, tag: &str, frame: RectF, radius: f32, (offset_y, blur, spread, color): (f32, f32, f32, Color)) {
        let id = self.id(tag);
        self.out.push(Prim::Shadow { id, frame, style: ShadowStyle { radius, offset_y, blur, spread, color } });
    }

    /// Text vertically centred in a line box of height `h` at `y`.
    fn line(&mut self, x: f32, y: f32, h: f32, text: impl Into<String>, style: TextStyle) {
        self.out.push(Prim::Text { pos: (x, y + (h - style.size * 1.3) / 2.0), text: text.into(), style });
    }

    /// A dot per letter (as many as fit, the caret among them), the
    /// selection, the caret, or the placeholder.
    fn dots(&mut self, field: RectF, st: &State, look: &Look, m: &mut dyn Measure) -> Dots {
        let pitch = g::DOT + g::GAP;
        let x0 = field.x + g::INSET;
        let fit = ((field.w - 2.0 * g::INSET + g::GAP) / pitch).floor().max(1.0) as usize;
        let first = st.caret.saturating_sub(fit).min(st.len.saturating_sub(fit));
        let shown = st.len.saturating_sub(first).min(fit);
        let boundary = |i: usize| x0 + (i - first) as f32 * pitch - g::GAP / 2.0;
        if st.len == 0 {
            let ph = ts(14.0, 500, self.p.text_secondary.with_alpha(0.7));
            // Clear of the caret before it.
            self.line(x0 + 3.0, field.y, field.h, m.ellipsize("Пароль", field.w - 2.0 * g::INSET, &ph), ph);
        }
        if let Some(sel) = st.selection.as_ref().filter(|_| look.focused) {
            let (a, z) = (sel.start.clamp(first, first + shown), sel.end.clamp(first, first + shown));
            if a < z {
                let c = look.theme.accent.nova.with_alpha(if self.dark { 0.42 } else { 0.28 });
                self.plate("sel", RectF::new(boundary(a), field.y + 8.0, boundary(z) - boundary(a), field.h - 16.0), PlateStyle::fill(3.0, c, c));
            }
        }
        let ink = self.p.text;
        for i in 0..shown {
            let r = RectF::new(x0 + i as f32 * pitch, field.y + (field.h - g::DOT) / 2.0, g::DOT, g::DOT);
            self.plate("dot", r, PlateStyle::fill(g::DOT / 2.0, ink, ink));
        }
        if look.focused && st.selection.is_none() && !st.checking {
            let c = look.theme.accent.nova;
            let cx = if st.len == 0 { x0 - 1.0 } else { boundary(st.caret) - 1.0 };
            self.plate("caret", RectF::new(cx, field.y + 9.0, 2.0, field.h - 18.0), PlateStyle::fill(1.0, c, c));
        }
        Dots { rect: field, x0, first, len: st.len }
    }
}

fn ts(size: f32, weight: u16, color: Color) -> TextStyle {
    TextStyle { size, weight, color, mono: false, read: 0, tracking: 0.0, italic: false }
}

/// A plate with no fill (for rings).
fn clear(radius: f32) -> PlateStyle {
    PlateStyle::fill(radius, Color::TRANSPARENT, Color::TRANSPARENT)
}

fn grow(r: RectF, by: f32) -> RectF {
    RectF::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_polkit::{actions::Text, prompt::Words};

    /// Every character 7 px wide.
    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 {
            text.chars().count() as f32 * 7.0
        }
    }

    fn view(detail: bool) -> View {
        let text = Text { subtitle: "«Диски» хотят отформатировать /dev/nvme1n1".into(), detail: detail.then(|| "Samsung SSD 990 PRO".into()), command: None };
        View { id: 1, text, user: "demo".into(), action_id: "org.freedesktop.udisks2.modify-device".into(), words: Words::admin("demo") }
    }

    fn look(theme: &nova_theme::Theme) -> Look<'_> {
        Look { size: (460.0, 400.0), theme, mode: Mode::Light, focused: true, scale: 1.0, now: std::time::Instant::now(), motion: true, strip: None }
    }

    fn laid_out(st: &State) -> Body {
        let theme = nova_theme::Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        body(st, &look(&theme), &mut Mono)
    }

    fn state<'a>(view: &'a View, buttons: &'a Buttons<Act>) -> State<'a> {
        State { view, command: None, len: 0, caret: 0, selection: None, error: None, info: None, checking: false, buttons }
    }

    #[test]
    fn the_window_grows_a_line_for_the_drive() {
        let (w, h) = size(&view(false));
        assert_eq!(w, 460);
        assert_eq!(size(&view(true)).1, h + g::LINE as u32);
    }

    fn root(lines: usize) -> View {
        let line = (0..lines).map(|i| format!("echo {i}")).collect::<Vec<_>>().join("\n");
        let command = nova_polkit::root::Command { line, cwd: Some("/home/me".into()), program: None, warnings: vec!["Скрипт из интернета сразу запускается"] };
        let text = Text { subtitle: "«Claude Code» хочет выполнить команду от имени root".into(), detail: None, command: Some(command) };
        View { id: 2, text, user: "me".into(), action_id: "org.novaos.root.run".into(), words: Words::admin("me") }
    }

    #[test]
    fn a_command_widens_the_window_and_its_lines_make_it_taller() {
        let (w, h1) = size(&root(1));
        assert_eq!(w, g::W_COMMAND as u32);
        assert_eq!(size(&root(4)).1, h1 + 3 * 17);
        let (_, h12) = size(&root(super::super::command::ROWS));
        assert_eq!(size(&root(40)).1, h12 + 18, "capped at the box's rows; the hint row added");
        assert_eq!(size(&root(400)).1, size(&root(40)).1);
        assert!(size(&root(1)).1 > size(&view(false)).1);
    }

    #[test]
    fn a_command_fits_the_window_and_shows_its_lines() {
        let v = root(30);
        let mut cb = command_box(&v).unwrap();
        cb.scroll_by(100);
        let buttons = Buttons::default();
        let b = laid_out(&State { command: Some(&cb), ..state(&v, &buttons) });
        let (w, h) = size(&v);
        for (r, _) in &b.hits {
            assert!(r.y + r.h <= h as f32 && r.x + r.w <= w as f32, "{r:?}");
        }
        let texts: Vec<&str> = b.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"echo 29") && texts.contains(&"echo 18") && !texts.contains(&"echo 17"), "{texts:?}");
        assert!(texts.iter().any(|t| t.starts_with("↑ выше ещё 18 строк")));
        assert!(texts.contains(&"в папке /home/me") && texts.contains(&"Скрипт из интернета сразу запускается"));
    }

    #[test]
    fn everything_fits_the_window() {
        let v = view(true);
        let buttons = Buttons::default();
        let b = laid_out(&state(&v, &buttons));
        let (_, h) = size(&v);
        for (r, _) in &b.hits {
            assert!(r.y + r.h <= h as f32 && r.x + r.w <= 460.0, "{r:?}");
        }
        let acts: Vec<Act> = b.hits.iter().map(|(_, a)| *a).collect();
        assert_eq!(acts, [Act::Field, Act::Cancel, Act::Allow]);
    }

    #[test]
    fn an_ask_has_no_password_field_and_no_action_id() {
        let mut v = view(true);
        v.words = Words::ask();
        let buttons = Buttons::default();
        let b = laid_out(&state(&v, &buttons));
        let acts: Vec<Act> = b.hits.iter().map(|(_, a)| *a).collect();
        assert_eq!(acts, [Act::Cancel, Act::Allow], "no field to click");
        let texts: Vec<&str> = b.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
        assert!(!texts.contains(&v.action_id.as_str()) && texts.contains(&Words::ask().hint.as_str()), "{texts:?}");
        let (_, h) = size(&v);
        let password = g::LABEL + 6.0 + g::FIELD + 12.0 + 4.0 + g::MONO;
        assert_eq!(size(&view(true)).1, h + (password + g::LINE) as u32, "and one line of subtitle less");
        for (r, _) in &b.hits {
            assert!(r.y + r.h <= h as f32, "{r:?}");
        }
    }

    #[test]
    fn while_checking_allow_is_dead() {
        let v = view(false);
        let buttons = Buttons::default();
        let b = laid_out(&State { checking: true, ..state(&v, &buttons) });
        assert!(!b.hits.iter().any(|(_, a)| *a == Act::Allow));
    }

    #[test]
    fn a_selection_over_the_dots_leaves_their_ids_as_they_were() {
        let v = view(false);
        let buttons = Buttons::default();
        let typed = State { len: 6, caret: 6, ..state(&v, &buttons) };
        let plain = laid_out(&typed);
        let picked = laid_out(&State { selection: Some(1..3), ..typed });
        assert!(picked.prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("pk-sel-"))), "the selection is drawn");
        // The caret gives way to it; every dot keeps its id.
        let moved = nova_paint::churn(&plain.prims, &picked.prims);
        assert!(moved.iter().all(|id| id.starts_with("pk-caret")), "{moved:?}");
    }

    #[test]
    fn a_click_lands_between_dots() {
        let v = view(false);
        let buttons = Buttons::default();
        let b = laid_out(&State { len: 5, caret: 5, ..state(&v, &buttons) });
        let x0 = b.dots.rect.x + g::INSET;
        assert_eq!(b.dots.at(x0 - 20.0), 0);
        assert_eq!(b.dots.at(x0 + 2.0 * (g::DOT + g::GAP) + 1.0), 2);
        assert_eq!(b.dots.at(x0 + 400.0), 5, "past the last dot: the end");
    }

    #[test]
    fn long_subtitles_take_two_lines_then_ellipsis() {
        let s = TextStyle { size: 12.5, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        assert_eq!(wrap::lines("aa bb cc", 35.0, 2, &s, &mut Mono).lines, ["aa bb", "cc"]);
        let lines = wrap::lines("aa bb cc dd ee", 35.0, 2, &s, &mut Mono).lines;
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with('…'));
        assert!(wrap::lines("", 35.0, 2, &s, &mut Mono).lines.is_empty());
    }
}
