// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar under the top bar's centre pill (the kit's `#cmd`): a
//! search field over the rows found, the selected one on an accent plate,
//! «Ничего не найдено» when there are none; once Nova is asked, its answer
//! under the question ([`answer`]). What the rows are and what they do is
//! the compositor's; a [`CommandRow`] only says how one looks.

mod answer;
mod live;
mod motion;
mod question;

use super::*;
use control::{coverage, shift, Entrance};
use nova_edit::grapheme::floor;
pub use answer::{AnswerPhase, AnswerStep, AnswerView, NovaAction};
pub use question::{AskFocus, AskOption, AskView};
pub use live::CommandLive;
pub use motion::{CommandMotion, CommandPose};

/// The kit's numbers (`.cmd`, `.c-search`, `.c-list`, `.crow`, `.c-hi`).
pub mod cmd {
    pub const W: f32 = 560.0;
    pub const RADIUS: f32 = 22.0;
    /// Below the top bar's bottom edge: the kit's `CMF.y` 92 under its 42 px bar.
    pub const DROP: f32 = 50.0;
    /// The search row, the line at its foot (the kit's 56 px are
    /// `border-box`: the line is inside); the head and its pad take 57.
    pub const SEARCH: f32 = 55.0;
    pub const HEAD: f32 = 57.0;
    /// Around the rows, and inside a row before its icon.
    pub const PAD: f32 = 8.0;
    pub const ROW_PAD: f32 = 12.0;
    pub const ROW: f32 = 44.0;
    /// The selection's plate: 40 high, 2 px into its row.
    pub const HI: f32 = 40.0;
    pub const ICON: f32 = 28.0;
    /// Rows shown at most: the kit's seven.
    pub const ROWS: usize = 7;
}

/// How a row's icon looks.
#[derive(Debug, Clone, PartialEq)]
pub enum CommandFace {
    /// The face windows of this app id wear in the top bar.
    App(String),
    /// An installed program: its own icon, else the face of its app id when
    /// NovaOS knows it, else its first letter.
    Program { icon: Option<Bitmap>, app_id: String },
    /// A Settings section, by index into [`SECTIONS`]: its sidebar icon.
    Section(usize),
    /// A shell command: a glyph on a plain disc.
    Glyph(Icon),
    /// «Спросить Nova»: the spark on the Помощник's violet. Its tag is the
    /// key that gets there: Tab, or Enter once it is selected.
    Nova,
}

/// One row of the command bar.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandRow {
    pub title: String,
    /// Right-aligned: «Приложение», «Окно», «Настройки», a shortcut.
    pub tag: String,
    pub face: CommandFace,
}

/// What the command bar shows.
#[derive(Debug, Clone, Copy)]
pub struct CommandBarView<'a> {
    /// The query, the caret in it and what is selected of it (byte offsets).
    pub text: &'a str,
    pub caret: usize,
    pub selection: Option<(usize, usize)>,
    /// At most [`cmd::ROWS`] are drawn.
    pub rows: &'a [CommandRow],
    pub selected: usize,
    /// Nova was asked: its answer takes the rows' place, the field shows
    /// the question and takes no more keys.
    pub answer: Option<AnswerView<'a>>,
    /// Where it is in its motion; `None`: at rest.
    pub pose: Option<&'a CommandPose>,
}

impl CommandBarView<'_> {
    /// Nova is what Enter does now: asked, or its row selected.
    fn nova(&self) -> bool {
        self.answer.is_some() || self.rows.get(self.selected).is_some_and(|r| r.face == CommandFace::Nova)
    }
}

/// The caret's width, as a browser draws it.
const CARET: f32 = 1.0;

/// What the field says while it is empty.
pub const PLACEHOLDER: &str = "Приложение, окно или команда";

/// The bar with `rows` rows (at least room for one): under the top bar, in
/// the middle of the zone.
pub fn bar_rect(zone: RectF, shell: &ShellMetrics, rows: usize) -> RectF {
    let n = rows.clamp(1, cmd::ROWS) as f32;
    bar_of(zone, shell, cmd::HEAD + 2.0 * cmd::PAD + n * cmd::ROW)
}

/// The bar `h` high, in its place.
fn bar_of(zone: RectF, shell: &ShellMetrics, h: f32) -> RectF {
    let x = (zone.x + (zone.w - cmd::W) / 2.0).round().max(zone.x);
    RectF::new(x, zone.y + shell.top_bar_inset + shell.top_bar_height + cmd::DROP, cmd::W.min(zone.w), h)
}

/// The rect of row `i` of a bar at `bar`: under the line and the pad.
pub fn row_rect(bar: RectF, i: usize) -> RectF {
    RectF::new(bar.x + cmd::PAD, bar.y + cmd::SEARCH + 1.0 + cmd::PAD + i as f32 * cmd::ROW, bar.w - 2.0 * cmd::PAD, cmd::ROW)
}

/// How the parts of the bar are drawn now: the shape and the opacity
/// every part starts from (the panel's and its content's).
pub(super) struct Frame {
    pub shape: RectF,
    pub base: f32,
}

impl Frame {
    /// The opacity of a part at `r` coming in as `e`: only where the shape
    /// has grown over it (the renderer has no clip).
    pub fn alpha(&self, r: RectF, e: Entrance) -> f32 {
        self.base * e.alpha * coverage(RectF { y: r.y + e.dy, ..r }, self.shape)
    }
}

const REST: Entrance = Entrance::REST;

pub(super) fn command_bar(c: &mut Ctx, view: &CommandBarView, m: &mut dyn Measure) {
    let rows = &view.rows[..view.rows.len().min(cmd::ROWS)];
    let laid = view.answer.as_ref().map(|a| answer::lay_out(c, a, m));
    let bar = match &laid {
        Some(laid) => bar_of(c.input.zone, &c.shell(), cmd::SEARCH + 1.0 + laid.h),
        None => bar_rect(c.input.zone, &c.shell(), rows.len()),
    };
    let pose = view.pose;
    let (shape, radius) = pose.map_or((bar, cmd::RADIUS), |p| p.shape(bar));
    let alpha = pose.map_or(1.0, |p| p.alpha);
    if alpha <= 0.0 {
        return;
    }
    let (hits_from, prims_from) = (c.hits.len(), c.prims.len());
    let (ow, oh) = c.input.output;
    // A click outside closes it.
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, ow, oh), action: Action::CloseCommandBar });
    c.prims.push(Prim::Opacity(alpha));
    c.liquid_panel("cmd", shape, radius);
    c.hits.push(Hit { rect: bar, action: Action::Noop });
    // The content keeps its place while the shape grows around it.
    let f = Frame { shape, base: alpha * pose.map_or(1.0, |p| p.content) };
    let head = RectF::new(bar.x, bar.y, bar.w, cmd::SEARCH + 1.0);
    c.prims.push(Prim::Opacity(f.alpha(head, pose.map_or(REST, |p| p.field))));
    field(c, bar, view, m);
    let line = c.pal().line;
    c.plate("cmd-line", RectF::new(bar.x, bar.y + cmd::SEARCH, bar.w, 1.0), PlateStyle::fill(0.0, line, line));
    match (&view.answer, laid) {
        (Some(a), Some(laid)) => answer::draw(c, RectF::new(bar.x, bar.y + cmd::SEARCH + 1.0, bar.w, laid.h), a, laid, &f, m),
        _ => draw_rows(c, bar, rows, view.selected, pose, &f, m),
    }
    c.prims.push(Prim::Opacity(1.0));
    // A launch grows it as it fades.
    if let Some(p) = pose.filter(|p| p.grow != 1.0) {
        c.shrink_from(prims_from, (shape.x + shape.w / 2.0, shape.y + shape.h / 2.0), p.grow);
    }
    if pose.is_some_and(|p| p.ending) {
        c.hits.truncate(hits_from);
    }
}

/// The rows, the selection's plate under the selected one, and the rows
/// that went fading where they were.
fn draw_rows(c: &mut Ctx, bar: RectF, rows: &[CommandRow], selected: usize, pose: Option<&CommandPose>, f: &Frame, m: &mut dyn Measure) {
    if rows.is_empty() {
        let r = row_rect(bar, 0);
        c.prims.push(Prim::Opacity(f.alpha(r, pose.map_or(REST, |p| p.field))));
        let st = c.ts(14.0, 400, c.text2());
        c.text((r.x + cmd::ROW_PAD, r.y + (cmd::ROW - 14.0 * 1.3) / 2.0), "Ничего не найдено", st);
        return;
    }
    if let Some(p) = pose {
        for (i, (row, at, a)) in p.gone.iter().enumerate() {
            let r = row_rect(bar, *at);
            c.prims.push(Prim::Opacity(f.alpha(r, Entrance { alpha: *a, ..REST })));
            draw_row(c, 100 + i, r, row, false, 0.0, m);
        }
    }
    let selected = selected.min(rows.len() - 1);
    let plate = pose.map_or(REST, |p| p.plate);
    let hr = row_rect(bar, selected);
    c.prims.push(Prim::Opacity(f.alpha(hr, plate)));
    let from = c.prims.len();
    highlight(c, hr);
    shift(&mut c.prims[from..], plate.dy);
    for (i, row) in rows.iter().enumerate() {
        let r = row_rect(bar, i);
        let e = pose.and_then(|p| p.rows.get(i).copied()).unwrap_or(REST);
        c.prims.push(Prim::Opacity(f.alpha(r, e)));
        let from = c.prims.len();
        // White only where the plate is under it: on its way to a row the
        // plate lights the rows it crosses, not the one it goes to at once.
        let lit = (1.0 - (r.y + e.dy - hr.y - plate.dy).abs() / cmd::ROW).clamp(0.0, 1.0) * plate.alpha;
        draw_row(c, i, r, row, i == selected, lit, m);
        shift(&mut c.prims[from..], e.dy);
        c.hits.push(Hit { rect: r, action: Action::CommandRow(i) });
    }
}

/// `.c-hi`: the accent across, light on its top edge, its glow under it.
fn highlight(c: &mut Ctx, row: RectF) {
    let [light, deep] = c.accent();
    let r = RectF::new(row.x, row.y + (cmd::ROW - cmd::HI) / 2.0, row.w, cmd::HI);
    let style = PlateStyle { across: true, rim: Color::WHITE.with_alpha(0.3), ..PlateStyle::fill(12.0, deep, light) };
    c.raised("cmd-hi", r, style, &[(8.0, 18.0, -8.0, deep.with_alpha(0.85))]);
}

/// The search row: the glyph, then the query (or the placeholder) with
/// its selection and the caret; a query wider than the field shows the
/// part around the caret.
fn field(c: &mut Ctx, bar: RectF, view: &CommandBarView, m: &mut dyn Measure) {
    let mid = bar.y + cmd::SEARCH / 2.0;
    // The glyph turns into Nova's spark when Enter asks her (the prototype's `.ask`).
    // On the dark glass the violet's light end, as the caret takes the accent's.
    let violet = if c.dark() { c.violet()[0] } else { c.violet()[1] };
    let (glyph, tint) = if view.nova() { (Icon::Spark, violet) } else { (Icon::Search, c.text2()) };
    c.icon(RectF::new(bar.x + 20.0, mid - 9.0, 18.0, 18.0), glyph, tint);
    // After the glyph's 12 px gap, the input's own 2 px: the caret stands
    // just before the first letter, not on it.
    let x = bar.x + 20.0 + 18.0 + 12.0 + 2.0;
    let w = bar.x + bar.w - 20.0 - x;
    let text_y = mid - 18.0 * 1.3 / 2.0;
    let caret_color = if c.dark() { c.accent()[0] } else { c.accent()[1] };
    if view.text.is_empty() {
        c.text((x, text_y), PLACEHOLDER, c.ts(18.0, 500, c.pal().text_tertiary));
        c.plate("cmd-caret", RectF::new(x, mid - 11.0, CARET, 22.0), PlateStyle::fill(0.5, caret_color, caret_color));
        return;
    }
    let style = c.ts(18.0, 500, c.text_color());
    if view.answer.is_some() {
        // The question asked: no caret, no editing.
        let shown = m.ellipsize(view.text, w, &style);
        c.text((x, text_y), shown, style);
        return;
    }
    let text = view.text;
    let caret = floor(text, view.caret);
    // Every place between letters and its x, from one shaping of the query.
    let stops = m.caret_stops(text, &style);
    let (from, to) = visible(&stops, caret, w - 2.0);
    let x_of = |i: usize| stops.iter().rev().find(|s| s.0 <= i).map_or(0.0, |s| s.1);
    let at = |i: usize| x + x_of(i.clamp(from, to)) - x_of(from);
    if let Some((start, end)) = view.selection.filter(|(s, e)| s < e) {
        let (a, b) = (at(floor(text, start)), at(floor(text, end)));
        let tint = caret_color.with_alpha(if c.dark() { 0.38 } else { 0.24 });
        c.plate("cmd-sel", RectF::new(a, mid - 12.0, b - a, 24.0), PlateStyle::fill(3.0, tint, tint));
    }
    c.text((x, text_y), &text[from..to], style);
    if view.selection.is_none_or(|(s, e)| s == e) {
        let cx = at(caret);
        c.plate("cmd-caret", RectF::new(cx, mid - 11.0, CARET, 22.0), PlateStyle::fill(0.5, caret_color, caret_color));
    }
}

/// The byte range of a text drawn in `width`, from its `stops` (places
/// between letters and their x): all of it when it fits, else as much as
/// fits with the caret in view.
fn visible(stops: &[(usize, f32)], caret: usize, width: f32) -> (usize, usize) {
    let k = stops.iter().rposition(|s| s.0 <= caret).unwrap_or(0);
    let (a, z) = nova_paint::field_span(stops, k, width);
    stops.get(a).zip(stops.get(z)).map_or((0, 0), |(a, z)| (a.0, z.0))
}

/// `.crow`: the icon, the title and the tag on the right; white as far as
/// the selection's plate is under it (`lit`, 0 to 1).
fn draw_row(c: &mut Ctx, i: usize, r: RectF, row: &CommandRow, selected: bool, lit: f32, m: &mut dyn Measure) {
    let icon = RectF::new(r.x + cmd::ROW_PAD, r.y + (cmd::ROW - cmd::ICON) / 2.0, cmd::ICON, cmd::ICON);
    face(c, &format!("cmd-row-{i}"), icon, &row.face, &row.title, m);
    let on = c.on_accent();
    let tag_style = c.ts(12.0, 400, c.text2().mix(on.with_alpha(0.82), lit));
    let tag = match (&row.face, selected) {
        (CommandFace::Nova, true) => "Enter",
        (CommandFace::Nova, false) => "Tab",
        _ => row.tag.as_str(),
    };
    let tag_w = m.text_width(tag, &tag_style);
    let right = r.x + r.w - cmd::ROW_PAD;
    c.text((right - tag_w, r.y + (cmd::ROW - 12.0 * 1.3) / 2.0), tag, tag_style);
    // Nova's row reads as hers: her violet (the light end on dark glass).
    let ink = match &row.face {
        CommandFace::Nova => if c.dark() { c.violet()[0] } else { c.violet()[1] },
        _ => c.text_color(),
    };
    let title_style = c.ts(15.0, 500, ink.mix(on, lit));
    let tx = icon.x + cmd::ICON + 12.0;
    let title = m.ellipsize(&row.title, right - tag_w - 16.0 - tx, &title_style);
    c.text((tx, r.y + (cmd::ROW - 15.0 * 1.3) / 2.0), title, title_style);
}

/// A row's 28 px disc: `.crow .app`, light along its top edge.
fn face(c: &mut Ctx, id: &str, r: RectF, face: &CommandFace, title: &str, m: &mut dyn Measure) {
    const GLYPH: f32 = 15.0;
    let rim = Color::WHITE.with_alpha(0.3);
    let disc = |c: &mut Ctx, [top, bottom]: [Color; 2], icon: Icon, fg: Color| {
        c.plate(id, r, PlateStyle { rim, ..PlateStyle::fill(r.w / 2.0, top, bottom) });
        c.icon(RectF::new(r.x + (r.w - GLYPH) / 2.0, r.y + (r.h - GLYPH) / 2.0, GLYPH, GLYPH), icon, fg);
    };
    match face {
        CommandFace::App(app_id) => top_bar::face_of(c, Some(app_id)).disc(c, id, r, GLYPH),
        CommandFace::Program { icon: Some(bitmap), .. } => c.prims.push(Prim::Bitmap { rect: r, bitmap: bitmap.clone(), src: None }),
        CommandFace::Program { icon: None, app_id } => {
            let known = top_bar::face_of(c, Some(app_id));
            if known.known() {
                return known.disc(c, id, r, GLYPH);
            }
            // No icon of its own: the first letter on one of the app colors.
            let [top, bottom] = letter_fill(c.input.theme, title);
            c.plate(id, r, PlateStyle { rim, ..PlateStyle::fill(r.w / 2.0, top, bottom) });
            let letter: String = title.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
            let st = c.ts(13.0, 600, c.on_accent());
            let lw = m.text_width(&letter, &st);
            c.text((r.x + (r.w - lw) / 2.0, r.y + (r.h - 13.0 * 1.3) / 2.0), letter, st);
        }
        CommandFace::Section(i) => {
            let (icon, fill) = settings::SECTIONS.get(*i).map_or((Icon::Gear, c.accent()), |s| s.icon(&c.input.theme.accent));
            disc(c, fill, icon, c.on_accent());
        }
        CommandFace::Glyph(icon) => {
            // `.app`: the button gradient, the ink glyph.
            let (top, bottom) = (c.pal().tile_strong_top, c.pal().tile_strong_bottom);
            disc(c, [top, bottom], *icon, c.text_color());
        }
        // `.ai-nova`: the dock's Nova button.
        CommandFace::Nova => disc(c, c.violet(), Icon::Spark, c.on_accent()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn rows(n: usize) -> Vec<CommandRow> {
        (0..n).map(|i| CommandRow { title: format!("Строка {i}"), tag: "Приложение".into(), face: CommandFace::Glyph(Icon::Grid) }).collect()
    }

    #[test]
    fn it_hangs_under_the_centre_pill_as_in_the_kit() {
        let t = theme();
        // The kit's 1080 px screen: `CMF` = { x: 260, y: 92, w: 560 }; seven rows.
        let r = bar_rect(RectF::new(0.0, 0.0, 1080.0, 675.0), &t.shell, 7);
        assert_eq!((r.x, r.y, r.w, r.h), (260.0, 92.0, 560.0, 57.0 + 16.0 + 7.0 * 44.0));
        assert_eq!(bar_rect(RectF::new(0.0, 0.0, 1080.0, 675.0), &t.shell, 0).h, 57.0 + 16.0 + 44.0, "room for «Ничего не найдено»");
        assert_eq!(bar_rect(RectF::new(0.0, 0.0, 1080.0, 675.0), &t.shell, 30).h, r.h, "never more than seven rows");
    }

    #[test]
    fn rows_answer_clicks_and_a_click_outside_closes_it() {
        let t = theme();
        let list = rows(3);
        let view = CommandBarView { text: "", caret: 0, selection: None, rows: &list, selected: 1, answer: None, pose: None };
        let mut input = input(&t, &[]);
        input.command_bar = Some(view);
        let scene = build(&input, &mut Mono);
        let bar = bar_rect(input.zone, &t.shell, 3);
        let r = row_rect(bar, 2);
        assert_eq!(scene.hit_test(r.x + 40.0, r.y + 20.0), Some(&Action::CommandRow(2)));
        assert_eq!(scene.hit_test(bar.x + 100.0, bar.y + 20.0), Some(&Action::Noop), "the field keeps it open");
        assert_eq!(scene.hit_test(5.0, input.output.1 - 5.0), Some(&Action::CloseCommandBar));
        assert!(texts(&scene).contains(&PLACEHOLDER));
        let hi = plate(&scene, "cmd-hi").expect("the selection's plate");
        assert_eq!(hi.y, row_rect(bar, 1).y + 2.0, "on the selected row");
        assert_eq!(row_rect(bar, 0).y - bar.y, 64.0, "the kit's rows start 64 px down");
        let line = plate(&scene, "cmd-line").unwrap();
        assert_eq!(line.y - bar.y, 55.0, "the line inside the field's 56 px");
        let caret = plate(&scene, "cmd-caret").unwrap();
        assert_eq!((caret.x - bar.x, caret.w), (52.0, 1.0), "just before the first letter, as thin as a browser's");
    }

    #[test]
    fn a_row_turns_white_as_the_plate_gets_to_it_not_before() {
        let t = theme();
        let list = rows(5);
        let color = |scene: &Scene, title: &str| {
            scene.prims.iter().find_map(|p| match p {
                Prim::Text { text, style, .. } if text == title => Some(style.color),
                _ => None,
            })
        };
        let mut motion = CommandMotion::rest(RectF::new(500.0, 8.0, 40.0, 34.0));
        motion.rows(&[0, 1, 2, 3, 4], &list);
        motion.select(3);
        let pose = motion.pose();
        let mut input = input(&t, &[]);
        input.command_bar = Some(CommandBarView { text: "", caret: 0, selection: None, rows: &list, selected: 3, answer: None, pose: Some(&pose) });
        let scene = build(&input, &mut Mono);
        let on = t.accent.on_accent;
        let ink = color(&scene, "Строка 1").unwrap();
        assert_ne!(ink, on, "a row the plate is not on keeps its ink");
        assert_eq!(color(&scene, "Строка 3"), Some(ink), "the row picked: the plate is still on row 0");
        assert_eq!(color(&scene, "Строка 0"), Some(on), "the plate's row is white");
        for _ in 0..120 {
            motion.step(1.0 / 120.0);
        }
        let pose = motion.pose();
        input.command_bar = Some(CommandBarView { pose: Some(&pose), ..input.command_bar.unwrap() });
        let scene = build(&input, &mut Mono);
        assert_eq!(color(&scene, "Строка 3"), Some(on), "arrived: white");
        assert_eq!(color(&scene, "Строка 0"), Some(ink), "and the row it left has its ink back");
    }

    #[test]
    fn nothing_found_says_so() {
        let t = theme();
        let mut input = input(&t, &[]);
        input.command_bar = Some(CommandBarView { text: "zzz", caret: 3, selection: None, rows: &[], selected: 0, answer: None, pose: None });
        let scene = build(&input, &mut Mono);
        assert!(texts(&scene).contains(&"Ничего не найдено"));
        assert!(plate(&scene, "cmd-hi").is_none());
    }

    #[test]
    fn a_long_query_keeps_the_caret_in_view() {
        // Ten px a letter, a field of 50.
        let stops = |s: &str| floor_stops(s);
        assert_eq!(visible(&stops("короткий"), 4, 100.0), (0, "короткий".len()));
        let text = "abcdefghij";
        assert_eq!(visible(&stops(text), 10, 50.0), (5, 10), "the end, where the caret is");
        assert_eq!(visible(&stops(text), 2, 50.0), (0, 5), "the start, the caret in it");
        let thumbs = "👍🏽".repeat(10);
        assert_eq!(visible(&stops(&thumbs), thumbs.len(), 50.0), (5 * "👍🏽".len(), thumbs.len()), "whole emoji");
        assert_eq!(floor("тер", 3), 2, "inside «е» goes back to its start");
    }

    fn floor_stops(s: &str) -> Vec<(usize, f32)> {
        nova_edit::grapheme::boundaries(s).enumerate().map(|(n, i)| (i, n as f32 * 10.0)).collect()
    }
}
