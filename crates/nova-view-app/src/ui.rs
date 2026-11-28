// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The viewer's looks: the toolbar in the title strip (the name and what
//! the picture is at its left; ‹ › through the folder, − zoom +, and
//! «Разметка»), the picture on a soft shadow, a message, and the words
//! that stand for a picture that cannot be shown. Glass buttons light
//! up under the pointer and from within while held ([`nova_app::press`]).

use nova_anim::RectF;
use nova_app::{Measure, Prim};
use nova_paint::toast;
use nova_paint::button::Size;
use nova_paint::{recipe, Button, Glass, Ground, Icon, Ids, PlateStyle, Press, TextStyle, Tint};
use nova_theme::{Mode, Palette, Theme};

/// The title strip the viewer takes, logical px: a 36 px row and 8 around.
pub const STRIP: u32 = 52;
/// Round toolbar buttons.
const BTN: f32 = 36.0;
/// Between groups of buttons.
const GROUP: f32 = 14.0;
/// At most this wide, the title.
const TITLE_W: f32 = 260.0;

/// What a button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Prev,
    Next,
    ZoomOut,
    ZoomIn,
    /// The zoom's figure: fitted ↔ the picture's own pixels.
    Actual,
    Markup,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub rect: RectF,
    pub act: Act,
}

/// The toolbar as it is now.
pub struct Bar<'s> {
    pub name: &'s str,
    /// «4032 × 3024 · 3 из 12».
    pub detail: &'s str,
    /// The zoom in words: «По размеру», «100 %».
    pub zoom: &'s str,
    pub prev: bool,
    pub next: bool,
    pub zoom_out: bool,
    pub zoom_in: bool,
    /// A picture is shown: zoom and «Разметка» work.
    pub shown: bool,
    /// «Разметка» takes it (a PDF it does not).
    pub markup: bool,
}

pub struct Ui<'a> {
    pub out: &'a mut Vec<Prim>,
    pub hits: &'a mut Vec<Hit>,
    p: &'a Palette,
    dark: bool,
    hover: Option<(f32, f32)>,
    pressed: &'a [(Act, Press)],
    ids: Ids,
}

impl<'a> Ui<'a> {
    pub fn new(out: &'a mut Vec<Prim>, hits: &'a mut Vec<Hit>, theme: &'a Theme, mode: Mode, hover: Option<(f32, f32)>, pressed: &'a [(Act, Press)]) -> Self {
        Self { out, hits, p: theme.palette(mode), dark: mode == Mode::Dark, hover, pressed, ids: Ids::new("view") }
    }

    fn ts(&self, size: f32, weight: u16, color: nova_theme::Color) -> TextStyle {
        TextStyle { size, weight, color, mono: false, read: 0, tracking: 0.0, italic: false }
    }

    fn press(&self, act: Act) -> Press {
        self.pressed.iter().find(|(a, _)| *a == act).map_or(Press::REST, |(_, p)| *p)
    }

    fn lit(&self, r: RectF) -> bool {
        self.hover.is_some_and(|p| r.contains(p))
    }

    /// A round glass button with `icon` at `x`; dead when `!on`.
    fn round(&mut self, x: f32, y: f32, icon: Icon, act: Act, on: bool) -> f32 {
        let r = RectF::new(x, y, BTN, BTN);
        let id = self.ids.id("btn");
        let glass = Glass::button(BTN, Tint::Clear, &Ground::new(self.p, self.dark));
        let glass = if on && self.lit(r) { glass.hovered() } else { glass };
        let look = glass.pressed(self.press(act));
        // A dead button looks the same but takes no press: no [`Hint::Press`],
        // or the Mac would press what the server does not.
        let glass = if on {
            look
        } else {
            let mut dead = glass;
            (dead.plate, dead.shadow) = (look.plate, look.shadow);
            dead
        };
        self.out.extend(glass.prims(&id, r));
        let ink = if on { self.p.text } else { self.p.text_secondary.with_alpha(0.35) };
        self.out.push(Prim::Icon { rect: RectF::new(x + 10.0, y + 10.0, 16.0, 16.0), icon, color: ink });
        if on {
            self.hits.push(Hit { rect: r, act });
        }
        x + BTN
    }

    /// The toolbar in a strip `strip_h` high of a body `body_w` wide, clear
    /// of the window's controls (`controls` px at the right).
    pub fn toolbar(&mut self, bar: &Bar, body_w: f32, strip_h: f32, controls: f32, m: &mut dyn Measure) {
        let y = ((strip_h - BTN) / 2.0).round();
        let markup = Button::new("Разметка", Size::M).icon(Icon::Markup).disabled(!bar.markup);
        let zoom_st = self.ts(12.5, 600, self.p.text);
        let zoom_w = m.text_width(bar.zoom, &zoom_st).max(m.text_width("По размеру", &zoom_st)) + 20.0;
        let w = 2.0 * BTN + GROUP + 2.0 * BTN + zoom_w + GROUP + markup.width(m);
        let right = body_w - controls - 12.0;
        let x0 = ((body_w - w) / 2.0).round().min(right - w).max(12.0);
        // The title at the left where there is room for it.
        let name_st = self.ts(13.5, 650, self.p.text);
        let detail_st = self.ts(11.5, 500, self.p.text_secondary);
        let room = (x0 - 32.0).min(TITLE_W);
        if room > 80.0 {
            let top = (strip_h - (13.5 + 11.5) * 1.3 - 1.0) / 2.0;
            self.out.push(Prim::Text { pos: (16.0, top), text: m.ellipsize(bar.name, room, &name_st), style: name_st });
            self.out.push(Prim::Text { pos: (16.0, top + 13.5 * 1.3 + 1.0), text: m.ellipsize(bar.detail, room, &detail_st), style: detail_st });
        }
        let mut x = self.round(x0, y, Icon::ChevLeft, Act::Prev, bar.prev);
        x = self.round(x, y, Icon::ChevRight, Act::Next, bar.next) + GROUP;
        x = self.round(x, y, Icon::Min, Act::ZoomOut, bar.shown && bar.zoom_out);
        // The figure between − and +: a click fits, or shows its own pixels.
        let fig = RectF::new(x, y, zoom_w, BTN);
        if bar.shown && self.lit(fig) {
            let tint = self.p.hover;
            let id = self.ids.id("fig");
            self.out.push(Prim::Plate { id, rect: fig, style: PlateStyle::fill(BTN / 2.0, tint, tint) });
        }
        let tw = m.text_width(bar.zoom, &zoom_st);
        self.out.push(Prim::Text { pos: (fig.x + (fig.w - tw) / 2.0, y + (BTN - 12.5 * 1.3) / 2.0), text: bar.zoom.to_owned(), style: zoom_st });
        if bar.shown {
            self.hits.push(Hit { rect: fig, act: Act::Actual });
        }
        x = self.round(x + zoom_w, y, Icon::Plus, Act::ZoomIn, bar.shown && bar.zoom_in) + GROUP;
        let my = y + (BTN - Size::M.height()) / 2.0;
        let r = RectF::new(x, my, markup.width(m), Size::M.height());
        let markup = markup.hovered(bar.markup && self.lit(r)).pressed(self.press(Act::Markup));
        let id = self.ids.id("markup");
        markup.draw(self.out, &id, x, my, &Ground::new(self.p, self.dark), m);
        if bar.markup {
            self.hits.push(Hit { rect: r, act: Act::Markup });
        }
    }

    /// A soft shadow under the picture at `rect`.
    pub fn shadow(&mut self, rect: RectF) {
        let id = self.ids.id("pic");
        self.out.extend(recipe::shadows(&id, rect, 2.0, &[(0.0, 0.0, 0.5, self.p.hair), (8.0, 26.0, -8.0, self.p.shadow)]));
    }

    /// Words in the middle of `area`: why nothing is shown.
    pub fn words(&mut self, text: &str, area: RectF, m: &mut dyn Measure) {
        let st = self.ts(15.0, 500, self.p.text_secondary);
        let shown = m.ellipsize(text, area.w - 40.0, &st);
        let w = m.text_width(&shown, &st);
        self.out.push(Prim::Text { pos: (area.x + (area.w - w) / 2.0, area.y + area.h / 2.0 - 10.0), text: shown, style: st });
    }

    /// A short message over the bottom of `area`.
    pub fn toast(&mut self, text: &str, area: RectF, m: &mut dyn Measure) {
        let st = self.ts(toast::SIZE, toast::WEIGHT, self.p.text);
        let t = toast::lay(text, area, 20.0, 0.0, &st, m);
        let id = self.ids.id("toast");
        let style = recipe::strong(self.p, t.radius());
        self.out.extend(recipe::raised(&id, t.rect, style, &recipe::glass_drops(self.p)));
        self.out.push(Prim::Text { pos: (t.text_x, t.rect.y + (t.rect.h - toast::SIZE * 1.3) / 2.0), text: t.text, style: st });
    }
}
