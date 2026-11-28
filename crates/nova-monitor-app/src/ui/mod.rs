// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Мониторинг» window body, laid out from its mockup. The window has
//! a desktop of its own and no frame: it covers the screen, the top bar
//! over it and the dock hidden, so it draws the desktop's own wallpaper
//! where the screen's is and lays itself out under the bar — a header with
//! the machine and the two tabs, then the tab. «Обзор» (`overview`) fills
//! the screen with `tiles` (processor, graphics, power, memory), `system`
//! (the load chart, temperatures, network, drives) and `lists` (the
//! busiest programs, the journal); «Процессы» is `procs`, whose list
//! scrolls, with the chosen program's card in `detail`. A window too small
//! for that scrolls whole. `chart` makes their pictures. This module holds
//! what they share: what regions do, and the drawing context with the
//! kit's recipes.

pub mod chart;
mod detail;
pub use detail::question;
mod lists;
pub mod look;
mod overview;
mod procs;
mod system;
mod tiles;

use crate::acts::{Acts, Verb};
use crate::feed::Feed;
use chart::Pixels;
use nova_anim::RectF;
use nova_app::{slide::Plates, Measure, Prim};
use nova_monitor::procs::Kind;
use nova_paint::toast;
use nova_paint::button::Size;
use nova_paint::{Button, Frost, Glass, Icon, Ids, PlateStyle, Press, TextStyle, Thin, Tint, WallpaperLook, GROOVE_INSET};
use nova_theme::{Color, Mode, Palette, Theme};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Processes,
}

/// How the program list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Cpu,
    Memory,
    Disk,
}

/// What Помощник is asked about a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    What,
    Why,
    Close,
    /// The user's own: Помощник opens with the program described and the question left to them.
    Own,
}

/// What a region of the window does.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Tab(Tab),
    Filter(Option<Kind>),
    Sort(Sort),
    /// A program's row: its card.
    Select(String),
    /// Its chevron: its processes.
    Expand(String),
    Verb(String, Verb),
    Ask(String, Question),
    /// The quiet programs folded at the list's end: shown, or folded again.
    ShowAll,
    /// A dead button, clicked: says why it is dead.
    Why(String),
    /// «Виджеты»: the desktop's widgets with their gallery open.
    Widgets,
    /// Takes the click and does nothing (a tile).
    Nothing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub rect: RectF,
    pub act: Act,
    /// A Liquid Glass button: it goes in when pressed and acts on release.
    pub glass: bool,
}

/// What the window shows this frame.
pub struct View<'a> {
    pub feed: &'a Feed,
    pub tab: Tab,
    pub filter: Option<Kind>,
    pub sort: Sort,
    pub selected: Option<&'a str>,
    pub expanded: &'a [String],
    /// The quiet programs are shown too.
    pub show_all: bool,
    pub acts: &'a Acts,
    /// A line at the bottom of the window (why a button is dead).
    pub note: Option<&'a str>,
    pub scroll: f32,
    pub now: Instant,
}

/// What the window keeps between frames for drawing.
pub struct Marks<'a> {
    pub hover: Option<(f32, f32)>,
    pub pressed: &'a [(Act, Press)],
    pub plates: &'a mut Plates<&'static str>,
    pub pixels: &'a mut Pixels,
    pub scale: f64,
}

/// The mockup's geometry (CSS px).
pub(crate) mod g {
    pub const PAD: f32 = 32.0;
    pub const PAD_NARROW: f32 = 16.0;
    pub const GAP: f32 = 18.0;
    pub const HEADER: f32 = 52.0;
    /// Under the top bar's room before the header.
    pub const UNDER_BAR: f32 = 14.0;
    /// Left at the screen's bottom, where the hidden dock comes out.
    pub const BOTTOM: f32 = 24.0;
    pub const RADIUS: f32 = 22.0;
    /// From here up, four tiles a row.
    pub const WIDE: f32 = 1240.0;
    pub const TAB_W: f32 = 240.0;
    pub const SEG_H: f32 = 34.0;
}

/// Drawing context with the kit's recipes.
pub(crate) struct D<'a> {
    pub out: &'a mut Vec<Prim>,
    pub hits: &'a mut Vec<Hit>,
    pub p: &'a Palette,
    pub theme: &'a Theme,
    pub dark: bool,
    pub hover: Option<(f32, f32)>,
    pub pressed: &'a [(Act, Press)],
    pub plates: &'a mut Plates<&'static str>,
    pub pixels: &'a mut Pixels,
    pub scale: f64,
    /// The scrolled part being drawn: what is clicked in it is cut to it.
    view: Option<RectF>,
    /// The scrolled part drawn: its prims in `out` and its view, what the
    /// window's viewer moves when it scrolls the part itself.
    part: Option<((u32, u32), RectF)>,
    ids: Ids,
}

// What every app's context draws with: the names, plates, text and icons.
nova_paint::draw_kit!(D<'_>: core, text, fill, buttons, lit);

impl<'a> D<'a> {
    /// A context drawing into `out`, its ids starting with `prefix`.
    pub fn new(out: &'a mut Vec<Prim>, hits: &'a mut Vec<Hit>, theme: &'a Theme, mode: Mode, marks: Marks<'a>, prefix: &'static str) -> Self {
        D {
            out,
            hits,
            p: theme.palette(mode),
            theme,
            dark: mode == Mode::Dark,
            hover: marks.hover,
            pressed: marks.pressed,
            plates: marks.plates,
            pixels: marks.pixels,
            scale: marks.scale,
            view: None,
            part: None,
            ids: Ids::new(prefix),
        }
    }
    /// What `rect` does when clicked, cut to the scrolled part being drawn.
    fn add_hit(&mut self, rect: RectF, act: Act, glass: bool) {
        let shown = self.view.map_or(Some(rect), |v| nova_app::within(rect, v));
        self.hits.extend(shown.map(|rect| Hit { rect, act, glass }));
    }
    pub fn hit(&mut self, rect: RectF, act: Act) {
        self.add_hit(rect, act, false);
    }
    /// A Liquid Glass button's place: pressed, it goes in, and acts on release.
    pub fn glass_hit(&mut self, rect: RectF, act: Act) {
        self.add_hit(rect, act, true);
    }
    /// The pointer is over `r`, and over the part of it the scrolled view shows.
    pub fn hovered(&self, r: RectF) -> bool {
        let Some(h) = self.hover else { return false };
        r.contains(h) && self.view.is_none_or(|v| v.contains(h))
    }
    pub fn press(&self, act: &Act) -> Press {
        self.pressed.iter().find(|(a, _)| a == act).map_or(Press::REST, |(_, p)| *p)
    }
    /// `text` in a line box ending at `right`.
    pub fn line_right(&mut self, right: f32, y: f32, line: f32, text: &str, style: TextStyle, m: &mut dyn Measure) -> f32 {
        let w = m.text_width(text, &style);
        self.line(right - w, y, line, text, style);
        w
    }
    /// `text` cut with «…» to `max` wide.
    #[allow(clippy::too_many_arguments)] // a drawing step: where, how wide, the text, its style and the measure; each is used once
    pub fn line_cut(&mut self, x: f32, y: f32, line: f32, text: &str, max: f32, style: TextStyle, m: &mut dyn Measure) {
        let cut = m.ellipsize(text, max.max(0.0), &style);
        self.line(x, y, line, cut, style);
    }
    /// `text` in lines `max` wide from `y`, at most four; the y under it.
    pub fn wrap(&mut self, x: f32, y: f32, max: f32, text: &str, style: TextStyle, m: &mut dyn Measure) -> f32 {
        let step = (style.size * 1.45).round();
        let lines = nova_paint::wrap::lines(text, max.max(0.0), 4, &style, m);
        let mut y = y;
        for l in lines.lines {
            self.line(x, y, step, l, style);
            y += step;
        }
        y
    }
    pub fn mono(&self, size: f32, weight: u16, color: Color) -> TextStyle {
        TextStyle { size, weight, color, mono: true, read: 0, tracking: 0.0, italic: false }
    }
    pub fn ink(&self) -> Color {
        self.p.text
    }
    pub fn ink2(&self) -> Color {
        self.p.text_secondary
    }
    /// Text in a reading's colour: as it is on dark glass; on light glass the
    /// light pastels would not read, so 45 % darker.
    pub fn hue(&self, c: Color) -> Color {
        if self.dark { c } else { Color::rgba(c.r * 0.55, c.g * 0.55, c.b * 0.55, c.a) }
    }
    pub fn ink3(&self) -> Color {
        self.p.text_tertiary
    }
    /// The faint track under a bar or a ring.
    pub fn track(&self) -> Color {
        if self.dark { Color::WHITE.with_alpha(0.09) } else { Color::rgba(40.0 / 255.0, 40.0 / 255.0, 110.0 / 255.0, 0.08) }
    }
    /// A hairline between rows.
    pub fn rule(&self) -> Color {
        if self.dark { Color::WHITE.with_alpha(0.07) } else { Color::rgba(40.0 / 255.0, 40.0 / 255.0, 110.0 / 255.0, 0.08) }
    }
    /// `.tile`: frosted glass over the wallpaper, lighter than a menu's so its colours show.
    pub fn tile(&mut self, tag: &str, r: RectF) {
        let mut f = Frost::panel(g::RADIUS, self.p, &self.theme.glass, self.dark, true);
        let k = self.theme.glass.density();
        let (top, bottom) = if self.dark { (0.34, 0.44) } else { (0.40, 0.28) };
        let base = if self.dark { self.p.solid_window } else { Color::WHITE };
        f.plate.top = base.with_alpha((top * k).min(1.0));
        f.plate.bottom = base.with_alpha((bottom * k).min(1.0));
        let id = self.id(tag);
        self.out.extend(f.prims(&id, r));
        self.hit(r, Act::Nothing);
    }
    /// A round icon in a reading's gradient, with a glow of its colour.
    pub fn badge(&mut self, r: RectF, fill: look::Pair, icon: Icon) {
        let id = self.id("badge");
        self.out.extend(nova_paint::recipe::shadows(&id, r, r.w / 2.0, &[(6.0, 14.0, -6.0, fill[1].with_alpha(0.7))]));
        let style = PlateStyle { rim: Color::WHITE.with_alpha(0.45), ..PlateStyle::fill(r.w / 2.0, fill[0], fill[1]) };
        self.out.push(Prim::Plate { id, rect: r, style });
        let s = r.w * 0.52;
        self.icon(RectF::new(r.x + (r.w - s) / 2.0, r.y + (r.w - s) / 2.0, s, s), icon, Color::WHITE);
    }
    /// A tile's head: its badge, title and a line under it. Returns the y under it.
    pub fn head(&mut self, r: RectF, fill: look::Pair, icon: Icon, title: &str, sub: &str, m: &mut dyn Measure) -> f32 {
        self.badge(RectF::new(r.x + 20.0, r.y + 18.0, 34.0, 34.0), fill, icon);
        let x = r.x + 66.0;
        let (ink, ink2) = (self.ink(), self.ink2());
        self.line(x, r.y + 16.0, 20.0, title, self.ts(15.0, 650, ink));
        self.line_cut(x, r.y + 35.0, 18.0, sub, r.w - 86.0, self.ts(12.0, 450, ink2), m);
        r.y + 66.0
    }
    /// A bar `share` full in a gradient over its track.
    pub fn bar(&mut self, r: RectF, share: f32, fill: look::Pair) {
        let t = self.track();
        self.fill("bar-t", r, r.h / 2.0, t);
        let w = (r.w * share.clamp(0.0, 1.0)).max(if share > 0.0 { r.h } else { 0.0 });
        if w > 0.0 {
            let style = PlateStyle { across: true, ..PlateStyle::fill(r.h / 2.0, fill[0], fill[1]) };
            self.plate("bar", RectF::new(r.x, r.y, w, r.h), style);
        }
    }
    /// A label and its value on one line, the value at the right edge.
    #[allow(clippy::too_many_arguments)] // a drawing step: where, the two texts, the value's colour and the measure; each is used once
    pub fn fact(&mut self, x: f32, right: f32, y: f32, label: &str, value: &str, color: Option<Color>, m: &mut dyn Measure) {
        let (ink, ink2) = (self.ink(), self.ink2());
        let vs = self.ts(13.0, 600, color.map_or(ink, |c| self.hue(c)));
        let vw = self.line_right(right, y, 20.0, value, vs, m);
        self.line_cut(x, y, 20.0, label, right - x - vw - 8.0, self.ts(13.0, 450, ink2), m);
    }
    /// A picture of `chart`, kept while `digest` stays the same.
    pub fn pic(&mut self, tag: &str, digest: u64, rect: RectF, make: impl FnOnce(u32, u32, f32) -> Option<nova_paint::Bitmap>) {
        let (w, h, k) = (chart::px(rect.w, self.scale), chart::px(rect.h, self.scale), self.scale as f32);
        self.pixels.draw(self.out, tag, digest ^ ((w as u64) << 32 | h as u64), rect, || make(w, h, k));
    }
    /// A Liquid Glass button at (`x`, `y`); dead for the reason `dead`:
    /// drawn faded, and a click on it says why. Returns its rect.
    #[allow(clippy::too_many_arguments)] // a drawing step: where, what it shows, what it does and the measure; each is used once
    pub fn button(&mut self, x: f32, y: f32, label: &str, icon: Option<Icon>, tint: Tint, act: Act, dead: Option<&str>, m: &mut dyn Measure) -> RectF {
        let mut b = Button::new(label, Size::M).tint(tint).disabled(dead.is_some());
        if let Some(i) = icon {
            b = b.icon(i);
        }
        let press = self.press(&act);
        let r = self.button_lit("btn", x, y, b, press, m);
        match dead {
            None => self.glass_hit(r, act),
            Some(why) => self.hit(r, Act::Why(why.to_string())),
        }
        r
    }
    pub fn button_w(&self, label: &str, icon: bool, m: &mut dyn Measure) -> f32 {
        let b = Button::new(label, Size::M);
        if icon { b.icon(Icon::Plus).width(m) } else { b.width(m) }
    }
    /// Segments `key` filling `r`, one per label, `chosen` chosen, the glass
    /// plate sliding under the labels to a new choice.
    pub fn segments(&mut self, key: &'static str, r: RectF, labels: &[String], chosen: usize, act: impl Fn(usize) -> Act, m: &mut dyn Measure) {
        let ground = self.ground();
        self.out.extend(Thin::groove(g::SEG_H, None, &ground).prims(&format!("seg-{key}"), RectF::new(r.x, r.y, r.w, g::SEG_H)));
        let ph = g::SEG_H - 2.0 * GROOVE_INSET;
        let widths: Vec<f32> = labels.iter().map(|l| m.text_width(l, &self.ts(13.0, 600, self.ink())) + 28.0).collect();
        let total: f32 = widths.iter().sum();
        let spare = ((r.w - 2.0 * GROOVE_INSET - total) / labels.len().max(1) as f32).max(0.0);
        let mut x = r.x + GROOVE_INSET;
        let segs: Vec<RectF> = widths
            .iter()
            .map(|w| {
                let s = RectF::new(x, r.y + GROOVE_INSET, w + spare, ph);
                x += w + spare;
                s
            })
            .collect();
        let plate = self.plates.lay(key, chosen, &segs);
        self.out.extend(plate.prims(&format!("seg-{key}-on"), Glass::in_groove(ph, Tint::Clear, &ground)));
        for ((i, label), &s) in labels.iter().enumerate().zip(&segs) {
            let st = self.ts(13.0, 600, if i == chosen { self.ink() } else { self.ink2() });
            let tw = m.text_width(label, &st);
            self.line(s.x + (s.w - tw) / 2.0, s.y - 0.5, ph, label.as_str(), st);
            self.hit(s, act(i));
        }
    }
}

/// Columns of a 12-column grid `w` wide from `x`: the x and width of each span.
pub(crate) fn columns(x: f32, w: f32, spans: &[usize]) -> Vec<(f32, f32)> {
    let col = (w - 11.0 * g::GAP) / 12.0;
    let mut at = x;
    spans
        .iter()
        .map(|&n| {
            let cw = col * n as f32 + g::GAP * (n.max(1) - 1) as f32;
            let c = (at, cw);
            at += cw + g::GAP;
            c
        })
        .collect()
}

/// Where a tab's drawing ended: its bottom, and how far what scrolls in
/// it (the program list) can go.
pub(crate) struct Laid {
    pub bottom: f32,
    pub scroll_max: f32,
}

/// A laid out window body.
pub struct Body {
    pub prims: Vec<Prim>,
    /// What regions do when clicked, bottom to top.
    pub hits: Vec<Hit>,
    /// How far it scrolls: the whole body, or the program list of «Процессы».
    pub scroll_max: f32,
    /// What scrolls of `prims` and its view, if anything does.
    pub part: Option<((u32, u32), RectF)>,
}

/// Where the header starts: under the top bar's room (the work area's top,
/// [`nova_theme::ShellMetrics::work_area_top`]), which the window is under.
pub(crate) fn content_top(work_area_top: f32) -> f32 {
    work_area_top + g::UNDER_BAR
}

/// Lay out the window body, `size` logical px.
pub fn body(v: &View, marks: Marks, size: (f32, f32), theme: &Theme, mode: Mode, m: &mut dyn Measure) -> Body {
    let (mut out, mut hits) = (Vec::new(), Vec::new());
    let mut d = D::new(&mut out, &mut hits, theme, mode, marks, "mon");
    let p = d.p;
    let (w, h) = size;
    let look = WallpaperLook::of(theme.chosen_wallpaper(), p.wallpaper_base, mode);
    d.out.push(Prim::Wallpaper { id: "mon-wall".into(), rect: RectF::new(0.0, 0.0, w, h), radius: 0.0, look });
    let pad = if w < 760.0 { g::PAD_NARROW } else { g::PAD };
    let top = content_top(theme.shell.work_area_top);
    header(&mut d, v, RectF::new(pad, top, w - 2.0 * pad, g::HEADER), m);
    let below = top + g::HEADER + g::GAP;
    let room = RectF::new(pad, below, w - 2.0 * pad, (h - below - g::BOTTOM).max(0.0));
    let wide = room.w + 2.0 * pad >= g::WIDE;
    // On a screen of its own each tab fits it; else the body scrolls under the header.
    let fixed = match v.tab {
        Tab::Overview => overview::fits(room),
        Tab::Processes => wide,
    };
    let scroll_max = if fixed {
        match v.tab {
            Tab::Overview => overview::tab(&mut d, v, room, m).scroll_max,
            Tab::Processes => procs::tab(&mut d, v, room, Some(v.scroll), m).scroll_max,
        }
    } else {
        let view = RectF::new(0.0, below - g::GAP / 2.0, w, (h - below + g::GAP / 2.0).max(0.0));
        d.view = Some(view);
        d.out.push(Prim::Clip(Some(view)));
        let first = d.out.len() as u32;
        let r = RectF::new(pad, below - v.scroll, w - 2.0 * pad, 0.0);
        let laid = match v.tab {
            Tab::Overview => overview::tab(&mut d, v, r, m),
            Tab::Processes => procs::tab(&mut d, v, r, None, m),
        };
        d.part = Some(((first, d.out.len() as u32), view));
        d.out.push(Prim::Clip(None));
        d.view = None;
        (laid.bottom + v.scroll + g::BOTTOM - h).max(0.0)
    };
    if let Some(note) = v.note {
        toast(&mut d, note, (w, h), m);
    }
    d.pixels.frame_done();
    let part = d.part;
    Body { prims: out, hits, scroll_max, part }
}

/// The title and the machine in a line at the left; at the right the tabs,
/// the state of things (the one thing that needs an eye, by name) and «Виджеты».
fn header(d: &mut D, v: &View, r: RectF, m: &mut dyn Measure) {
    let ink = d.ink();
    d.line(r.x, r.y, 30.0, "Мониторинг", d.ts(24.0, 750, ink));
    let tabs_w = g::TAB_W;
    let tab = RectF::new(r.x + r.w - tabs_w, r.y + (r.h - g::SEG_H) / 2.0, tabs_w, g::SEG_H);
    let mut left = tab.x;
    let chosen = usize::from(v.tab == Tab::Processes);
    d.segments("tab", tab, &["Обзор".into(), "Процессы".into()], chosen, |i| Act::Tab(if i == 0 { Tab::Overview } else { Tab::Processes }), m);
    if let Some(s) = &v.feed.snap {
        let issues = tiles::issues(s);
        let (dot, text) = match issues.as_slice() {
            [] => (look::OK, "Всё работает".to_string()),
            [(title, _)] => (look::WARN, title.clone()),
            all => (look::WARN, nova_words::count(all.len(), ["замечание", "замечания", "замечаний"])),
        };
        let st = d.ts(13.0, 600, ink);
        let tw = m.text_width(&text, &st).min(420.0);
        let pill = RectF::new(tab.x - tw - 52.0, tab.y, tw + 38.0, g::SEG_H);
        left = pill.x;
        let ground = d.ground();
        let id = d.id("state");
        d.out.extend(Thin::groove(g::SEG_H, None, &ground).prims(&id, pill));
        d.fill("state-dot", RectF::new(pill.x + 14.0, pill.y + 13.0, 8.0, 8.0), 4.0, dot);
        d.line_cut(pill.x + 28.0, pill.y, g::SEG_H, &text, tw, st, m);
    }
    let bw = d.button_w("Виджеты", true, m);
    let widgets = left - 14.0 - bw;
    d.button(widgets, tab.y, "Виджеты", Some(Icon::Plus), Tint::Clear, Act::Widgets, None, m);
    let ink2 = d.ink2();
    let sub = v.feed.snap.as_ref().map_or_else(|| "читаю…".to_string(), |s| tiles::machine_line(s, v.tab));
    d.line_cut(r.x, r.y + 30.0, 20.0, &sub, widgets - 24.0 - r.x, d.ts(13.0, 450, ink2), m);
}

/// A line at the bottom of the window, on dense glass.
fn toast(d: &mut D, text: &str, (w, h): (f32, f32), m: &mut dyn Measure) {
    let ink = d.ink();
    let st = d.ts(toast::SIZE, toast::WEIGHT, ink);
    let t = toast::lay(text, RectF::new(0.0, 0.0, w, h), 30.0, 0.0, &st, m);
    let f = Frost::panel(t.radius(), d.p, &d.theme.glass, d.dark, true);
    let id = d.id("toast");
    d.out.extend(f.prims(&id, t.rect));
    d.line(t.text_x, t.rect.y, t.rect.h, t.text, st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_fill_the_row() {
        let c = columns(0.0, 1180.0, &[3, 3, 3, 3]);
        assert_eq!(c.len(), 4);
        let last = c[3];
        assert!((last.0 + last.1 - 1180.0).abs() < 0.01, "{c:?}");
        let half = columns(10.0, 600.0, &[6, 6]);
        assert!((half[0].1 - half[1].1).abs() < 0.01 && (half[1].0 - (10.0 + half[0].1 + g::GAP)).abs() < 0.01);
    }
}
