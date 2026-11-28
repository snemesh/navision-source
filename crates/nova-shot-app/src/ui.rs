// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The editor's looks: the toolbar (a glass capsule like macOS Markup's),
//! the stage under the picture, and what goes over the picture — the
//! selection's handles, the crop, the caret, a short message. What the
//! pointer is over lights up; a glass button held down lights up from
//! within ([`Act::glass`]).

use crate::{
    style_menu::Popover,
    view::{View, STAGE},
};
use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_paint::toast;
use nova_paint::button::Size;
use nova_paint::recipe::{self, Drop};
use nova_paint::{Button, Icon, Ids, PlateStyle, Press, Tint};
use nova_shot::{mark::Shape, Document, Head, TextFrame, ToolKind, Width};
use nova_theme::{Color, Mode, Palette, Theme};

/// What a toolbar button does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Tool(ToolKind),
    /// Index into [`nova_shot::PALETTE`].
    Color(usize),
    Width(Width),
    Undo,
    Redo,
    /// The screenshot as it was before Разметка wrote over it.
    Revert,
    Copy,
    Done,
    /// «»»: the menu of what did not fit the toolbar.
    More,
    /// The toolbar itself: a click goes nowhere.
    Bar,
    // The menu of arrow styles.
    /// A head for new arrows and the selected one.
    Head(Head),
    /// New arrows bend, or not.
    Curved,
    /// The colour well and the weight's button: their popovers.
    Colors,
    Widths,
    /// What new text and the selected one stand on.
    TextFrame(TextFrame),
    // The AI arrow's card.
    /// The prompt's name: opens the menu of prompts.
    Preset,
    /// A prompt of the menu: an index into the presets, or past them the own.
    Prompt(usize),
    /// Beside an open menu: it closes.
    MenuAway,
    /// A new Помощник chat with the answer and the picture's path typed in.
    AiSend,
    /// The picture and the answer to the clipboard.
    AiCopy,
    /// The answer alone.
    AiText,
    AiAgain,
    /// The card folds to its header, or unfolds.
    AiFold,
    AiClose,
    EditPrompt,
    /// The card itself.
    Card,
    // The sheet of the user's own prompt.
    /// Its text: a press places the caret, a drag selects.
    SheetField,
    SheetSave,
    SheetCancel,
    Sheet,
}

impl Act {
    /// A button of Liquid Glass: it lights up while held and acts when let
    /// go over it ([`nova_app::press`]); the toolbar's tools, swatches and
    /// the card's rows act on press.
    pub fn glass(self) -> bool {
        matches!(self, Act::Done | Act::AiSend | Act::AiCopy | Act::AiText | Act::AiAgain | Act::AiFold | Act::AiClose | Act::SheetSave | Act::SheetCancel)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub rect: RectF,
    pub act: Act,
}

const BAR_H: f32 = 48.0;
pub(crate) const BTN: f32 = 36.0;
pub(crate) const SEP: f32 = 13.0;

pub(crate) fn tool_icon(t: ToolKind) -> Icon {
    match t {
        ToolKind::Arrow => Icon::MarkArrow,
        ToolKind::AiArrow => Icon::Spark,
        ToolKind::Oval => Icon::MarkOval,
        ToolKind::Box => Icon::MarkBox,
        ToolKind::Line => Icon::MarkLine,
        ToolKind::Marker => Icon::MarkPen,
        ToolKind::Text => Icon::MarkText,
        ToolKind::Step => Icon::MarkStep,
        ToolKind::Blur => Icon::MarkBlur,
        ToolKind::Spot => Icon::MarkSpot,
        ToolKind::Crop => Icon::MarkCrop,
    }
}

fn rgb(c: nova_shot::Rgba) -> Color {
    let [r, g, b, a] = c.0;
    Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0)
}

/// Drawing context.
pub struct Ui<'a> {
    pub out: &'a mut Vec<Prim>,
    pub hits: &'a mut Vec<Hit>,
    pub(crate) p: &'a Palette,
    pub(crate) theme: &'a Theme,
    pub(crate) dark: bool,
    /// Where the pointer is over the window.
    hover: Option<(f32, f32)>,
    /// Glass buttons held down or springing back.
    pressed: &'a [(Act, Press)],
    /// Names the plates and shadows the same from frame to frame.
    ids: Ids,
}

// What every app's context draws with: the names, plates, text and icons.
nova_paint::draw_kit!(Ui<'_>: core, buttons, lit);

impl<'a> Ui<'a> {
    pub fn new(out: &'a mut Vec<Prim>, hits: &'a mut Vec<Hit>, theme: &'a Theme, mode: Mode) -> Self {
        Self { out, hits, p: theme.palette(mode), theme, dark: mode == Mode::Dark, hover: None, pressed: &[], ids: Ids::new("shot") }
    }

    /// Glass buttons held down or springing back, and how.
    pub fn pressing(mut self, pressed: &'a [(Act, Press)]) -> Self {
        self.pressed = pressed;
        self
    }

    /// How the glass button doing `act` is pressed.
    pub(crate) fn press(&self, act: Act) -> Press {
        self.pressed.iter().find(|(a, _)| *a == act).map_or(Press::REST, |(_, p)| *p)
    }

    /// The pointer is at `pos` (`None`: not over the window).
    pub fn hovering(mut self, pos: Option<(f32, f32)>) -> Self {
        self.hover = pos;
        self
    }

    pub(crate) fn hovered(&self, r: RectF) -> bool {
        self.hover.is_some_and(|p| nova_shot::geom::contains(r, p))
    }

    /// The tint of a hovered button over `r`, as the bars light theirs.
    pub(crate) fn lit(&mut self, r: RectF, radius: f32) {
        if self.hovered(r) {
            let tint = self.p.hover;
            self.plate("lit", r, PlateStyle::fill(radius, tint, tint));
        }
    }


    /// Ticks in the user's accent, held legible on this ground.
    pub(crate) fn tick(&self) -> Color {
        nova_paint::accent::mark(self.theme.accent.chosen, self.dark)
    }

    /// A Liquid Glass button at (`x`, `y`) that does `act` unless it is
    /// dead; its glass brightens under the pointer.
    pub(crate) fn button(&mut self, tag: &str, x: f32, y: f32, button: Button, act: Act, m: &mut dyn Measure) -> RectF {
        let (press, dead) = (self.press(act), button.disabled);
        let r = self.button_lit(tag, x, y, button, press, m);
        if !dead {
            self.hit(r, act);
        }
        r
    }

    /// A round glass button `rect` that does `act`, its icon drawn by the
    /// caller; it brightens under the pointer.
    pub(crate) fn round(&mut self, tag: &str, rect: RectF, tint: Tint, act: Act) {
        let press = self.press(act);
        self.round_lit(tag, rect, tint, press, false);
        self.hit(rect, act);
    }



    pub(crate) fn raised(&mut self, tag: &str, rect: RectF, style: PlateStyle, drops: &[(f32, f32, f32, Color)]) {
        let id = self.id(tag);
        self.out.extend(recipe::raised(&id, rect, style, drops));
    }

    pub(crate) fn chip(&self, radius: f32) -> PlateStyle {
        recipe::strong(self.p, radius)
    }

    pub(crate) fn chip_drops(&self) -> [Drop; 2] {
        recipe::chip_drops(self.p)
    }

    pub(crate) fn glass(&self, radius: f32) -> PlateStyle {
        PlateStyle { radius, top: self.p.tile_top, bottom: self.p.tile_bottom, rim: self.p.rim, edge_in: Color::TRANSPARENT, ring: self.p.hair_soft, ..PlateStyle::FLAT }
    }

    pub(crate) fn glass_drops(&self) -> [Drop; 3] {
        recipe::glass_drops(self.p)
    }



    pub(crate) fn hit(&mut self, rect: RectF, act: Act) {
        self.hits.push(Hit { rect, act });
    }

    fn separator(&mut self, x: f32, mid: f32) -> f32 {
        let line = self.p.line;
        self.plate("sep", RectF::new(x + (SEP - 1.0) / 2.0, mid - 14.0, 1.0, 28.0), PlateStyle::fill(0.5, line, line));
        x + SEP
    }

    /// A toolbar icon; `on`: the current tool, blue as the shell's toggles
    /// are (the AI arrow violet, its own colour); `off`: greyed and dead.
    fn tool(&mut self, x: f32, mid: f32, icon: Icon, on: bool, off: bool, act: Act) -> f32 {
        let b = RectF::new(x, mid - BTN / 2.0, BTN, BTN);
        let ai = icon == Icon::Spark;
        if on {
            let [top, bottom] = if ai { self.theme.accent.focus_on } else { self.theme.accent.chosen };
            let glow = self.theme.glow.pill;
            let style = PlateStyle { rim: self.theme.chrome.button_rim, ..PlateStyle::fill(11.0, top, bottom) };
            self.raised("on", b, style, &[(glow.0, glow.1, glow.2, bottom.with_alpha(self.theme.glow.alpha))]);
        } else if !off {
            self.lit(b, 11.0);
        }
        let violet = self.theme.accent.focus_on[1];
        let color = if on { self.theme.accent.on_accent } else if ai { violet } else if off { self.p.text_secondary.with_alpha(0.35) } else { self.p.text_secondary };
        self.icon(RectF::new(b.x + 8.0, b.y + 8.0, 20.0, 20.0), icon, color);
        if !off {
            self.hit(b, act);
        }
        x + BTN
    }

    /// The toolbar at the top of the body: tools, colours, weight, undo
    /// and redo, copy, «Готово»; what does not fit goes into «»»
    /// ([`crate::overflow`]), returned. `busy`: saving (the buttons that save wait).
    /// `original`: one is kept, «Вернуть исходный снимок» shows.
    /// In the window's title strip when it took one (`strip`), with
    /// `title` at its left where there is room.
    #[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
    pub fn toolbar(&mut self, doc: &Document, open: Option<Popover>, body: (f32, f32), strip: Option<nova_app::Strip>, title: &crate::strip::Title, busy: bool, original: bool, m: &mut dyn Measure) -> Vec<crate::overflow::Part> {
        // «Готово»: the main action, accent glass of size M; dead while saving.
        let done = Button::new("Готово", Size::M).tint(Tint::Accent(self.theme.accent.chosen[1])).disabled(busy);
        let done_w = done.width(m);
        // What fits beside «Готово», clear of the window's controls; the rest in «»».
        let room = body.0 - strip.map_or(0.0, |s| s.controls) - 16.0;
        let (shown, tucked) = crate::overflow::fit(&crate::overflow::parts(original), room, done_w);
        let w = crate::overflow::bar_width(&shown, !tucked.is_empty(), done_w);
        let title_w = self.title_width(title, m);
        let (bar, title_x) = crate::strip::place(body.0, w, BAR_H, strip, title_w);
        if let (Some(x), Some(s)) = (title_x, strip) {
            self.title(title, x, s.height, m);
        }
        let (style, drops) = (self.glass(BAR_H / 2.0), self.glass_drops());
        self.raised("bar", bar, style, &drops);
        self.hit(bar, Act::Bar);
        let mid = bar.y + BAR_H / 2.0;
        let mut x = bar.x + 8.0;
        // The colour and weight of the selected mark, else of new ones.
        let color = doc.selected().map_or(doc.color, |m| m.color);
        let width = doc.selected().map_or(doc.width, |m| m.width);
        let mut group = None;
        for part in &shown {
            use crate::overflow::Part;
            if group.is_some_and(|g| g != part.group()) {
                x = self.separator(x, mid);
            }
            group = Some(part.group());
            x = match *part {
                Part::Tool(t) => {
                    let on = doc.tool == t;
                    let at = x;
                    let next = self.tool(x, mid, tool_icon(t), on, false, Act::Tool(t));
                    if on && crate::style_menu::has_menu(t) {
                        // Another click opens the menu of styles: a chevron says so.
                        let ink = self.theme.accent.on_accent;
                        self.icon(RectF::new(at + BTN - 12.0, mid + BTN / 2.0 - 12.0, 9.0, 9.0), Icon::ChevronDown, ink);
                    }
                    next
                }
                Part::Color => self.color_well(x, mid, color, open == Some(Popover::Colors)),
                Part::Width => self.width_well(x, mid, width, color, open == Some(Popover::Widths)),
                Part::Undo => self.tool(x, mid, Icon::Undo, false, !doc.can_undo(), Act::Undo),
                Part::Redo => self.tool(x, mid, Icon::Redo, false, !doc.can_redo(), Act::Redo),
                Part::Revert => self.tool(x, mid, Icon::Restart, false, busy, Act::Revert),
                Part::Copy => self.tool(x, mid, Icon::Copy, false, busy, Act::Copy),
            };
        }
        if !tucked.is_empty() {
            if group.is_some() {
                x = self.separator(x, mid);
            }
            x = self.more_button(x, mid, open == Some(Popover::More));
        }
        x += 8.0;
        self.button("done", x, mid - Size::M.height() / 2.0, done, Act::Done, m);
        tucked
    }

    /// The stage the picture stands on: a well a shade off the window, so
    /// a light screenshot's edges show on a light window and a dark one's
    /// on a dark window.
    pub fn stage(&mut self, room: RectF) {
        let well = if self.dark { Color::rgba(0.0, 0.0, 0.0, 0.20) } else { Color::rgba(0.12, 0.13, 0.30, 0.07) };
        let r = RectF::new(room.x - STAGE, room.y - STAGE, room.w + 2.0 * STAGE, room.h + 2.0 * STAGE);
        let line = self.p.hair_soft;
        self.plate("stage", r, PlateStyle { ring: line, ..PlateStyle::fill(16.0, well, well) });
    }

    /// The picture's frame: a soft shadow under it.
    pub fn picture_shadow(&mut self, rect: RectF) {
        let shadow = self.p.shadow;
        let id = self.id("pic");
        self.out.extend(recipe::shadows(&id, rect, 3.0, &[(0.0, 0.0, 0.5, self.p.hair), (10.0, 30.0, -8.0, shadow)]));
    }

    /// The selection: its handles, or a frame around a mark that has none.
    pub fn selection(&mut self, doc: &Document, view: &View) {
        let Some(m) = doc.selected() else { return };
        if doc.editing().is_some() {
            return;
        }
        let accent = self.theme.accent.chosen[1];
        let handles = m.handles();
        // Text on a plate: a frame around the plate (a callout's tail has its handle).
        if let Some((plate, _)) = m.plate(doc.unit) {
            let r = view.window_rect(plate);
            frame(self, RectF::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0), 1.5, accent.with_alpha(0.9));
        } else if handles.is_empty() {
            let r = view.window_rect(m.bounds(doc.unit));
            let r = RectF::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0);
            frame(self, r, 1.5, accent.with_alpha(0.9));
        }
        // A curved arrow's third handle bends it: smaller, without a dot.
        let bends = matches!(m.shape, Shape::Arrow { .. }) && handles.len() == 3;
        for (i, h) in handles.into_iter().enumerate() {
            let (x, y) = view.to_window(h);
            if bends && i == 2 {
                let r = RectF::new(x - 5.0, y - 5.0, 10.0, 10.0);
                self.raised("handle-bend", r, PlateStyle { ring: accent, ..PlateStyle::fill(5.0, Color::WHITE, Color::WHITE) }, &[(1.0, 3.0, 0.0, self.p.shadow)]);
                continue;
            }
            let r = RectF::new(x - 6.0, y - 6.0, 12.0, 12.0);
            self.raised("handle", r, PlateStyle { ring: accent, ..PlateStyle::fill(6.0, Color::WHITE, Color::WHITE) }, &[(1.0, 3.0, 0.0, self.p.shadow)]);
            let dot = RectF::new(x - 3.0, y - 3.0, 6.0, 6.0);
            self.plate("handle-dot", dot, PlateStyle::fill(3.0, accent, accent));
        }
    }

    /// Cropping: what is cut away dims, the crop has a frame and corners.
    pub fn crop(&mut self, doc: &Document, view: &View) {
        let c = view.window_rect(doc.crop());
        let pic = view.rect;
        let dim = Color::rgba(0.02, 0.03, 0.08, 0.55);
        let (x0, y0, x1, y1) = (c.x.max(pic.x), c.y.max(pic.y), (c.x + c.w).min(pic.x + pic.w), (c.y + c.h).min(pic.y + pic.h));
        for r in [
            RectF::new(pic.x, pic.y, pic.w, y0 - pic.y),
            RectF::new(pic.x, y1, pic.w, pic.y + pic.h - y1),
            RectF::new(pic.x, y0, x0 - pic.x, y1 - y0),
            RectF::new(x1, y0, pic.x + pic.w - x1, y1 - y0),
        ] {
            if r.w > 0.0 && r.h > 0.0 {
                self.plate("crop-dim", r, PlateStyle::fill(0.0, dim, dim));
            }
        }
        frame(self, c, 1.5, Color::WHITE);
        // Thirds, as macOS draws them while cropping.
        let third = Color::rgba(1.0, 1.0, 1.0, 0.35);
        for i in 1..3 {
            let f = i as f32 / 3.0;
            self.plate("crop-third", RectF::new(c.x + c.w * f, c.y, 1.0, c.h), PlateStyle::fill(0.0, third, third));
            self.plate("crop-third", RectF::new(c.x, c.y + c.h * f, c.w, 1.0), PlateStyle::fill(0.0, third, third));
        }
        for (x, y) in [(c.x, c.y), (c.x + c.w, c.y), (c.x + c.w, c.y + c.h), (c.x, c.y + c.h)] {
            let r = RectF::new(x - 7.0, y - 7.0, 14.0, 14.0);
            self.raised("crop-corner", r, PlateStyle::fill(3.0, Color::WHITE, Color::WHITE), &[(1.0, 4.0, 0.0, self.p.shadow)]);
        }
    }

    /// The caret of the text being typed, or what is selected in it (as
    /// on macOS, a selection stands in for the caret).
    pub fn caret(&mut self, doc: &Document, view: &View) {
        let (Some(c), Some(m)) = (doc.caret(), doc.editing()) else { return };
        let lit = doc.text_selection();
        let tint = self.theme.accent.chosen[1].with_alpha(if self.dark { 0.42 } else { 0.32 });
        for r in &lit {
            self.plate("text-sel", view.window_rect(*r), PlateStyle::fill(2.0, tint, tint));
        }
        let r = view.window_rect(c);
        let r = RectF::new(r.x, r.y, r.w.max(1.5), r.h.max(10.0));
        let ink = rgb(m.color);
        if lit.is_empty() {
            self.plate("caret", r, PlateStyle::fill(r.w / 2.0, ink, ink));
        }
        // An empty text shows where it will be.
        if matches!(&m.shape, Shape::Text { text, .. } if text.is_empty()) {
            let hint = self.ts((r.h * 0.8).clamp(11.0, 22.0), 500, self.p.text_secondary);
            self.out.push(Prim::Text { pos: (r.x + 6.0, r.y + (r.h - hint.size * 1.3) / 2.0), text: "Текст".into(), style: hint });
        }
    }

    /// A short message (copied, saved, an error), centred on `cx` above `bottom`.
    pub fn toast(&mut self, text: &str, (cx, bottom): (f32, f32), m: &mut dyn Measure) {
        let st = self.ts(toast::SIZE, toast::WEIGHT, self.p.text);
        // As wide an area as the window, centred where the caller says.
        let t = toast::lay(text, RectF::new(0.0, 0.0, 2.0 * cx, bottom), 20.0, 0.0, &st, m);
        let (style, drops) = (self.glass(t.radius()), self.glass_drops());
        self.raised("toast", t.rect, style, &drops);
        self.out.push(Prim::Text { pos: (t.text_x, t.rect.y + (t.rect.h - toast::SIZE * 1.3) / 2.0), text: t.text, style: st });
    }

    /// The window when the picture cannot be read.
    pub fn failure(&mut self, text: &str, body: (f32, f32), m: &mut dyn Measure) {
        let st = self.ts(15.0, 500, self.p.text);
        let w = m.text_width(text, &st).min(body.0 - 40.0);
        let shown = m.ellipsize(text, body.0 - 40.0, &st);
        self.out.push(Prim::Text { pos: ((body.0 - w) / 2.0, body.1 / 2.0 - 10.0), text: shown, style: st });
    }
}

/// A frame of `width` around `r`, inside it.
fn frame(ui: &mut Ui, r: RectF, width: f32, color: Color) {
    for l in [
        RectF::new(r.x, r.y, r.w, width),
        RectF::new(r.x, r.y + r.h - width, r.w, width),
        RectF::new(r.x, r.y, width, r.h),
        RectF::new(r.x + r.w - width, r.y, width, r.h),
    ] {
        ui.plate("frame", l, PlateStyle::fill(0.0, color, color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_shot::Image;

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../design/tokens.json")).unwrap()
    }

    #[test]
    fn the_toolbar_fits_the_smallest_window_and_offers_everything() {
        let t = theme();
        let doc = Document::new(Image { width: 10, height: 10, rgba: vec![255; 400] }, "Inter");
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        let body = (crate::view::MIN_SIZE.0 as f32, crate::view::MIN_SIZE.1 as f32);
        let title = crate::strip::Title { name: "Снимок".into(), detail: "10 × 10".into() };
        Ui::new(&mut out, &mut hits, &t, Mode::Light).toolbar(&doc, None, body, None, &title, false, false, &mut Mono);
        let bar = hits.iter().find(|h| h.act == Act::Bar).unwrap().rect;
        assert!(bar.x >= 8.0 && bar.x + bar.w <= body.0 - 8.0, "{bar:?}");
        for t in ToolKind::ALL {
            assert!(hits.iter().any(|h| h.act == Act::Tool(t)), "{t:?}");
        }
        assert!(hits.iter().any(|h| h.act == Act::Colors) && hits.iter().any(|h| h.act == Act::Widths), "a colour well and the weight");
        assert!(hits.iter().any(|h| h.act == Act::Done) && hits.iter().any(|h| h.act == Act::Copy));
        assert!(!hits.iter().any(|h| h.act == Act::Undo), "nothing to undo yet");
        assert!(!hits.iter().any(|h| h.act == Act::Revert), "no original kept: nothing to put back");
        // The current tool stands out in the accent, as the shell's toggles.
        let accent = t.accent.chosen[0];
        assert!(out.iter().any(|p| matches!(p, Prim::Plate { id, style, .. } if id.starts_with("shot-on-") && style.top == accent)));
        // While saving, nothing saves again.
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        Ui::new(&mut out, &mut hits, &t, Mode::Dark).toolbar(&doc, None, body, None, &title, true, true, &mut Mono);
        assert!(!hits.iter().any(|h| h.act == Act::Done || h.act == Act::Copy || h.act == Act::Revert));
        // With the original kept, it can be put back, and the bar still fits.
        assert!(!out.is_empty());
        let (mut out, mut hits) = (Vec::new(), Vec::new());
        Ui::new(&mut out, &mut hits, &t, Mode::Light).toolbar(&doc, None, body, None, &title, false, true, &mut Mono);
        assert!(hits.iter().any(|h| h.act == Act::Revert));
        let bar = hits.iter().find(|h| h.act == Act::Bar).unwrap().rect;
        assert!(bar.x >= 8.0 && bar.x + bar.w <= body.0 - 8.0, "{bar:?}");
    }

    #[test]
    fn a_lit_button_leaves_the_other_ids_as_they_were() {
        let t = theme();
        let doc = Document::new(Image { width: 10, height: 10, rgba: vec![255; 400] }, "Inter");
        let title = crate::strip::Title { name: "Снимок".into(), detail: "10 × 10".into() };
        let frame = |hover| {
            let (mut out, mut hits) = (Vec::new(), Vec::new());
            Ui::new(&mut out, &mut hits, &t, Mode::Light).hovering(hover).toolbar(&doc, None, (900.0, 600.0), None, &title, false, false, &mut Mono);
            (out, hits)
        };
        let (rest, hits) = frame(None);
        // A tool near the start: with a running count, every button after it
        // would have been renumbered.
        let first = hits.iter().find(|h| h.act == Act::Tool(ToolKind::ALL[1])).unwrap().rect;
        let (lit, _) = frame(Some((first.x + first.w / 2.0, first.y + first.h / 2.0)));
        assert!(lit.len() > rest.len(), "the button lights up");
        assert_eq!(nova_paint::churn(&rest, &lit), Vec::<String>::new());
    }
}
