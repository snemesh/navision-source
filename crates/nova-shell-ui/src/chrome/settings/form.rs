// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Grouped lists of Settings, as in macOS System Settings: a group is one
//! rounded plate with its rows split by hairlines; a row is a title, maybe
//! a subtitle and an icon, and its control at the right — or under the
//! text, when the control is too wide to sit beside it.

use super::*;
use crate::chrome::hover::is_hit;

/// Geometry of groups and rows.
pub(super) mod row {
    /// Padding inside a row at its sides, where hairlines and controls end.
    pub const PAD: f32 = 16.0;
    /// A row with a title alone, and with a subtitle under it.
    pub const H: f32 = 44.0;
    pub const H_SUB: f32 = 56.0;
    /// Between the text and a control placed under it, and under the control.
    pub const BELOW_GAP: f32 = 2.0;
    pub const BELOW_PAD: f32 = 12.0;
    /// The text's column ends this far before a control beside it.
    pub const TRAIL_GAP: f32 = 20.0;
    /// A row's icon: a rounded square in its colour.
    pub const IC: f32 = 28.0;
    pub const IC_R: f32 = 7.5;
    pub const IC_GAP: f32 = 12.0;
    /// Title and subtitle: size and line.
    pub const TITLE: (f32, f32) = (14.0, 18.0);
    pub const SUB: (f32, f32) = (12.5, 16.0);
    /// Corner radius of a group.
    pub const GROUP_R: f32 = 14.0;
    /// A group's title: its line, and the gap to the group.
    pub const HEAD: (f32, f32) = (18.0, 8.0);
    /// Between one group and the next one's title.
    pub const GROUP_GAP: f32 = 22.0;
    /// Footnotes under a group: the gap above, and their line.
    pub const NOTE: (f32, f32) = (8.0, 17.0);
}

/// The «›» of a row that opens a page.
const LINK: f32 = 14.0;

/// What a row holds at its right.
pub(super) enum Trail<'x> {
    None,
    /// A switch, and what toggling it does.
    Switch(bool, Action),
    /// Segments; `checks` lets several be on, each with a tick.
    Segments { items: Vec<(&'x str, bool)>, tint: Tint, checks: bool, action: &'x dyn Fn(usize) -> Action },
    /// A tick when chosen: the row itself is the choice.
    Check(bool),
    /// «›»: the whole row opens a page under this one (macOS's drill-down).
    Link(Action),
    /// Room `w` × `h` the caller fills, at the right when it fits beside
    /// the text, else under it ([`Placed::control`]).
    Space(f32, f32),
}

/// A row: plates are named from `id`.
pub(super) struct Row<'x> {
    pub id: &'x str,
    pub icon: Option<(Icon, [Color; 2])>,
    pub title: &'x str,
    pub sub: &'x str,
    pub trail: Trail<'x>,
    /// The control under the text even where it would fit beside.
    pub under: bool,
}

impl<'x> Row<'x> {
    pub fn new(id: &'x str, title: &'x str, sub: &'x str, trail: Trail<'x>) -> Self {
        Self { id, icon: None, title, sub, trail, under: false }
    }
    pub fn icon(self, icon: Icon, colors: [Color; 2]) -> Self {
        Self { icon: Some((icon, colors)), ..self }
    }
    /// Lays the control under the text when `under`: a list of like rows
    /// goes all one way ([`Group::fits_beside`]), not each its own.
    pub fn under(self, under: bool) -> Self {
        Self { under, ..self }
    }
}

/// Where a row was laid: the whole row, and its control's rect.
#[derive(Debug, Clone, Copy)]
pub(super) struct Placed {
    pub rect: RectF,
    pub control: RectF,
}

/// How wide a row's text is: its title or its subtitle, the wider.
fn text_width(c: &Ctx, title: &str, sub: &str, m: &mut dyn Measure) -> f32 {
    let title_w = m.text_width(title, &c.ts(row::TITLE.0, 500, c.text_color()));
    if sub.is_empty() {
        return title_w;
    }
    title_w.max(m.text_width(sub, &c.ts(row::SUB.0, 400, c.text2())))
}

/// A group being laid out: rows go under each other from its top, and
/// [`Group::end`] puts its plate under them.
pub(super) struct Group {
    id: String,
    x: f32,
    w: f32,
    top: f32,
    y: f32,
    /// Where in the prims the plate goes, under every row.
    start: usize,
    rows: usize,
    /// Shadows under the plate, as [`Ctx::raised`] takes them.
    drops: Vec<Drop>,
}

impl Group {
    pub fn new(c: &Ctx, id: impl Into<String>, x: f32, y: f32, w: f32) -> Self {
        Self { id: id.into(), x, w, top: y, y, start: c.prims.len(), rows: 0, drops: Vec::new() }
    }

    /// The plate with these shadows under it (a ring around a group that
    /// waits for the user).
    pub fn ringed(self, drops: &[Drop]) -> Self {
        Self { drops: drops.to_vec(), ..self }
    }

    /// The width of the group.
    pub fn width(&self) -> f32 {
        self.w
    }

    /// A hairline over the next row, from where its text starts.
    fn split(&mut self, c: &mut Ctx, from: f32) {
        if self.rows > 0 {
            let line = c.pal().line;
            c.plate(format!("{}-line-{}", self.id, self.rows), RectF::new(from, self.y - 0.5, self.x + self.w - row::PAD - from, 1.0), PlateStyle::fill(0.0, line, line));
        }
        self.rows += 1;
    }

    /// A row of `h` the caller draws in; a hairline over it, from `inset`
    /// past the row's padding. Returns the row's rect.
    pub fn custom(&mut self, c: &mut Ctx, h: f32, inset: f32) -> RectF {
        self.split(c, self.x + row::PAD + inset);
        let r = RectF::new(self.x, self.y, self.w, h);
        self.y += h;
        r
    }

    /// Where the next row starts.
    pub fn y(&self) -> f32 {
        self.y
    }

    /// A row of `h` out of sight: it takes its place and draws nothing.
    pub fn skip(&mut self, h: f32) {
        self.rows += 1;
        self.y += h;
    }

    /// Whether a control `cw` wide fits beside a row's `title` and `sub`
    /// (one without an icon).
    pub fn fits_beside(&self, c: &Ctx, title: &str, sub: &str, cw: f32, m: &mut dyn Measure) -> bool {
        text_width(c, title, sub, m) + row::TRAIL_GAP + cw <= self.w - 2.0 * row::PAD
    }

    /// A row: icon, title and subtitle, its control at the right or under
    /// them; the control's hits too, except for [`Trail::Space`].
    pub fn row(&mut self, c: &mut Ctx, r: Row, m: &mut dyn Measure) -> Placed {
        let ts = c.ts(row::TITLE.0, 500, c.text_color());
        let ss = c.ts(row::SUB.0, 400, c.text2());
        let text_x = self.x + row::PAD + r.icon.map_or(0.0, |_| row::IC + row::IC_GAP);
        let inner = self.x + self.w - row::PAD - text_x;
        let (cw, ch) = match &r.trail {
            Trail::None => (0.0, 0.0),
            Trail::Switch(..) => (SWITCH_W, SWITCH_H),
            Trail::Segments { items, checks, .. } => (segments_width(c, items, *checks, m), Size::M.height()),
            Trail::Check(_) => (18.0, 18.0),
            Trail::Link(_) => (LINK, LINK),
            Trail::Space(w, h) => (*w, *h),
        };
        let text_w = text_width(c, r.title, r.sub, m);
        // Switches and ticks always sit at the right: the text gives way.
        let fits = !r.under && text_w + row::TRAIL_GAP + cw <= inner;
        let beside = cw == 0.0 || matches!(r.trail, Trail::Switch(..) | Trail::Check(_) | Trail::Link(_)) || fits;
        let base = if r.sub.is_empty() { row::H } else { row::H_SUB };
        let h = if beside { base.max(ch + 12.0) } else { base + row::BELOW_GAP + ch + row::BELOW_PAD };
        self.split(c, text_x);
        let rect = RectF::new(self.x, self.y, self.w, h);
        self.y += h;
        if let Trail::Link(action) = &r.trail {
            // Inside the group's rounded edge, as the row a search led to:
            // a square shade stuck out of its corners (developer, 2026-11-07).
            if c.hovered(rect, action) {
                let shade = c.pal().line;
                let lit = RectF::new(rect.x + 3.0, rect.y + 3.0, rect.w - 6.0, rect.h - 6.0);
                c.plate(format!("{}-hover", r.id), lit, PlateStyle::fill(row::GROUP_R - 3.0, shade, shade));
            }
        }

        // The text block is centred in the row's first `base` pixels.
        let block = row::TITLE.1 + if r.sub.is_empty() { 0.0 } else { row::SUB.1 };
        let ty = rect.y + (base - block) / 2.0;
        if let Some((icon, colors)) = r.icon {
            let ic = RectF::new(self.x + row::PAD, rect.y + (base - row::IC) / 2.0, row::IC, row::IC);
            c.squircle(&format!("{}-ic", r.id), ic, icon, colors);
        }
        let max = if beside && cw > 0.0 { inner - cw - row::TRAIL_GAP } else { inner };
        c.text((text_x, ty + (row::TITLE.1 - row::TITLE.0 * 1.3) / 2.0), m.ellipsize(r.title, max, &ts), ts);
        if !r.sub.is_empty() {
            c.text((text_x, ty + row::TITLE.1 + (row::SUB.1 - row::SUB.0 * 1.3) / 2.0), m.ellipsize(r.sub, max, &ss), ss);
        }

        let control = if beside {
            RectF::new(self.x + self.w - row::PAD - cw, rect.y + (base.max(ch + 12.0) - ch) / 2.0, cw, ch)
        } else {
            RectF::new(text_x, rect.y + base + row::BELOW_GAP, inner, ch)
        };
        match r.trail {
            Trail::None | Trail::Space(..) => {}
            Trail::Switch(on, action) => c.switch(&format!("{}-sw", r.id), r.title, control.x, control.y, on, action),
            Trail::Segments { items, tint, checks, action } => {
                let input = c.input;
                let hovered = |b: RectF, i: usize| input.hover.is_some_and(|h| is_hit(h, b, &action(i)));
                let rects = c.segments(&format!("{}-seg", r.id), control.x, control.y + ch / 2.0, control.w, &items, tint, checks, &hovered, m);
                for (i, b) in rects.into_iter().enumerate() {
                    c.hits.push(Hit { rect: b, action: action(i) });
                }
            }
            Trail::Check(on) => {
                if on {
                    let tick = c.tick();
                    c.icon(control, Icon::Check, tick);
                }
            }
            Trail::Link(action) => {
                c.icon(control, Icon::ChevronRight, c.text2());
                c.hits.push(Hit { rect, action });
            }
        }
        // The row a search led to, lit with the accent until the next press.
        if c.input.settings_nav.and_then(|n| n.highlight).is_some_and(|h| h == r.title) {
            let accent = c.accent()[1];
            let lit = RectF::new(rect.x + 3.0, rect.y + 3.0, rect.w - 6.0, rect.h - 6.0);
            c.shadows(&format!("{}-found", r.id), lit, row::GROUP_R - 3.0, &[(0.0, 0.0, 2.0, accent), (0.0, 0.0, 5.0, accent.with_alpha(0.2))]);
        }
        Placed { rect, control }
    }

    /// Puts the group's plate under its rows; returns its bottom.
    pub fn end(self, c: &mut Ctx) -> f32 {
        let rect = RectF::new(self.x, self.top, self.w, self.y - self.top);
        let fill = c.group_fill();
        let style = PlateStyle { ring: c.pal().hair_soft, ..PlateStyle::fill(row::GROUP_R, fill, fill) };
        // Laid like `Ctx::raised`: the shadows, the first on top, then the plate.
        let mut under = nova_paint::recipe::shadows(&self.id, rect, row::GROUP_R, &self.drops);
        under.push(Prim::Plate { id: self.id, rect, style });
        c.prims.splice(self.start..self.start, under);
        self.y
    }
}

/// The width of segments for `items` when they have room.
fn segments_width(c: &Ctx, items: &[(&str, bool)], checks: bool, m: &mut dyn Measure) -> f32 {
    const TICK: f32 = 14.0 + 6.0;
    c.segments_width(items, m) + if checks { TICK * items.len() as f32 } else { 0.0 }
}

impl Ctx<'_, '_> {
    /// Fill of a group: the tile's light end, flat.
    pub(super) fn group_fill(&self) -> Color {
        self.pal().tile_top
    }

    /// A rounded square in `colors` with a white glyph, as the icons of
    /// sections: no glow, a hairline and a close shadow hold its edge.
    pub(super) fn squircle(&mut self, id: &str, r: RectF, icon: Icon, colors: [Color; 2]) {
        let radius = r.w * (row::IC_R / row::IC);
        let style = PlateStyle { ring: self.pal().hair_soft, ..self.gradient(radius, colors) };
        self.raised(id, r, style, &[(1.0, 2.0, 0.0, self.pal().shadow_soft)]);
        let g = (r.w * 0.6).round();
        self.icon(RectF::new(r.x + (r.w - g) / 2.0, r.y + (r.h - g) / 2.0, g, g), icon, self.on_accent());
    }

    /// A group's title at `x`, `y`; returns where the group starts.
    /// The title a search led to ([`super::nav::Deep`]) is in the accent.
    pub(super) fn group_title(&mut self, x: f32, y: f32, text: &str) -> f32 {
        let found = self.input.settings_nav.and_then(|n| n.highlight).is_some_and(|h| h == text);
        let st = self.ts(13.0, 600, if found { self.accent()[1] } else { self.text_color() });
        self.text((x + 2.0, y + (row::HEAD.0 - 13.0 * 1.3) / 2.0), text, st);
        y + row::HEAD.0 + row::HEAD.1
    }

    /// Lines of small print under a group, from `y` while they stay above
    /// `bottom`; returns where they end.
    pub(super) fn footnotes(&mut self, x: f32, y: f32, w: f32, bottom: f32, lines: &[&str], m: &mut dyn Measure) -> f32 {
        let st = self.ts(12.0, 400, self.text2());
        let mut y = y + row::NOTE.0;
        for line in lines.iter().filter(|l| !l.is_empty()) {
            if y + row::NOTE.1 > bottom {
                break;
            }
            self.text((x + 2.0, y + (row::NOTE.1 - 12.0 * 1.3) / 2.0), m.ellipsize(line, w - 4.0, &st), st);
            y += row::NOTE.1;
        }
        y
    }

    /// Switch: a glass bead in a 44×26 groove, the groove in the accent when on;
    /// named `title` (its row's) for screen readers, as it has no words (#712).
    pub(super) fn switch(&mut self, id: &str, title: &str, x: f32, y: f32, on: bool, action: Action) {
        let accent = self.accent();
        self.toggle(id, x, y, on, accent);
        let rect = RectF::new(x - 4.0, y - 4.0, SWITCH_W + 8.0, SWITCH_H + 8.0);
        self.hits.push(Hit { rect, action });
        self.names.push((rect, title.to_owned()));
        self.checks.push((rect, on));
    }

    /// Buttons ending at `right` in a row titled `title`, each named with the
    /// title for screen readers: eight «Подключить» are eight networks (#712).
    #[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
    pub(super) fn row_buttons(&mut self, id: &str, title: &str, right: f32, y: f32, size: Size, buttons: &[(Tint, &str, Action)], m: &mut dyn Measure) {
        let rects = self.button_row(id, right, y, size, buttons, m);
        for (r, (_, label, _)) in rects.into_iter().zip(buttons) {
            self.names.push((r, format!("{title}: {label}")));
        }
    }

    /// Segments from `rect`'s left edge (at most its width), centred in its
    /// height, one of them chosen; their hits.
    #[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
    pub(super) fn segmented(&mut self, id: &str, rect: RectF, labels: &[&str], selected: usize, tint: Tint, action: impl Fn(usize) -> Action, m: &mut dyn Measure) {
        let items: Vec<(&str, bool)> = labels.iter().enumerate().map(|(i, l)| (*l, i == selected)).collect();
        let input = self.input;
        let hovered = |b: RectF, i: usize| input.hover.is_some_and(|h| is_hit(h, b, &action(i)));
        let rects = self.segments(id, rect.x, rect.y + rect.h / 2.0, rect.w, &items, tint, false, &hovered, m);
        for (i, b) in rects.into_iter().enumerate() {
            self.hits.push(Hit { rect: b, action: action(i) });
        }
    }
}

/// One of `labels` chosen at `selected`, as items for [`Trail::Segments`].
pub(super) fn one_of<'x>(labels: &[&'x str], selected: usize) -> Vec<(&'x str, bool)> {
    labels.iter().enumerate().map(|(i, l)| (*l, i == selected)).collect()
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    fn ctx<'a, 'b>(inp: &'a ShellInput<'b>) -> Ctx<'a, 'b> {
        Ctx::new(inp)
    }

    #[test]
    fn rows_stack_with_hairlines_between_and_the_plate_goes_under() {
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = ctx(&inp);
        let mut g = Group::new(&c, "g", 100.0, 50.0, 500.0);
        let a = g.row(&mut c, Row::new("a", "Первая", "", Trail::Switch(true, Action::Noop)), &mut Mono);
        let b = g.row(&mut c, Row::new("b", "Вторая", "С подписью", Trail::None), &mut Mono);
        let bottom = g.end(&mut c);
        assert_eq!((a.rect.y, a.rect.h), (50.0, row::H));
        assert_eq!((b.rect.y, b.rect.h), (50.0 + row::H, row::H_SUB));
        assert_eq!(bottom, 50.0 + row::H + row::H_SUB);
        assert!(matches!(&c.prims[0], Prim::Plate { id, .. } if id == "g"), "the plate under every row");
        let lines: Vec<&str> = c.prims.iter().filter_map(|p| match p { Prim::Plate { id, .. } if id.starts_with("g-line") => Some(id.as_str()), _ => None }).collect();
        assert_eq!(lines, ["g-line-1"], "one hairline, between the rows");
        assert_eq!(a.control.x + a.control.w, 100.0 + 500.0 - row::PAD, "the switch ends at the padding");
    }

    #[test]
    fn segments_too_wide_to_sit_beside_go_under_the_text() {
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = ctx(&inp);
        let pick = |i: usize| Action::SwitchWorkspace(i);
        let mut g = Group::new(&c, "g", 0.0, 0.0, 400.0);
        let short = g.row(&mut c, Row::new("s", "Док", "", Trail::Segments { items: one_of(&["A", "B"], 0), tint: Tint::Clear, checks: false, action: &pick }), &mut Mono);
        let labels = ["Длинный вариант", "Ещё один длинный", "И третий"];
        let long = g.row(&mut c, Row::new("l", "Разрешение", "", Trail::Segments { items: one_of(&labels, 1), tint: Tint::Clear, checks: false, action: &pick }), &mut Mono);
        assert_eq!(short.rect.h, row::H, "beside the title");
        assert!(short.control.x > 200.0);
        assert!(long.rect.h > row::H && long.control.y >= long.rect.y + row::H, "under it");
        assert_eq!(long.control.x, row::PAD, "from where the text starts");
        assert_eq!(c.hits.iter().filter(|h| matches!(h.action, Action::SwitchWorkspace(_))).count(), 5);
    }
}
