// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's own pages, drawn as NovaOS draws its panels: prims of
//! `nova-paint` (glass, buttons, text) from the theme's tokens, so the app
//! looks like the system it opens. A page is laid out from what the app
//! knows ([`list`], [`add`], [`connect`], [`deploy`]) into a [`Page`]: its prims and
//! where a press does what ([`Act`]). The prims go to the same renderer as
//! the server's scene.

pub mod add;
pub mod connect;
pub mod deploy;
pub mod field;
pub mod list;

use nova_anim::RectF;
use nova_paint::button::{Button, Size};
use nova_paint::{recipe, Ground, Measure, PlateStyle, Prim, TextStyle, Tint};
use nova_theme::{Color, Mode, Palette, Theme};

/// What a press on a place does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Open the sheet that adds a server.
    Add,
    Connect(String),
    Remove(String),
    /// A field of the sheet takes the keys.
    Focus(add::Input),
    /// The password field of «Развернуть» was pressed.
    Password,
    /// Open the sheet that changes this server.
    Edit(String),
    Save,
    /// Open «Развернуть» for this server: the password sheet, or the page
    /// of its install while one runs.
    Deploy(String),
    /// The sheet's «Развернуть»: start installing.
    StartDeploy,
    Cancel,
    Disconnect,
}

/// A page as laid out.
#[derive(Debug, Default)]
pub struct Page {
    pub prims: Vec<Prim>,
    /// Topmost last.
    pub hits: Vec<(RectF, Act)>,
}

impl Page {
    /// What a press at `pos` does.
    pub fn hit(&self, pos: (f32, f32)) -> Option<&Act> {
        self.hit_at(pos).map(|(_, a)| a)
    }

    /// What a press at `pos` does, and the place that does it.
    pub fn hit_at(&self, pos: (f32, f32)) -> Option<(RectF, &Act)> {
        self.hits.iter().rev().find(|(r, _)| inside(r, pos)).map(|(r, a)| (*r, a))
    }
}

fn inside(r: &RectF, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// The theme in one mode: what every page draws with.
pub struct Look<'a> {
    pub theme: &'a Theme,
    pub mode: Mode,
}

impl Look<'_> {
    pub fn p(&self) -> &Palette {
        self.theme.palette(self.mode)
    }

    pub fn dark(&self) -> bool {
        self.mode == Mode::Dark
    }

    pub fn ground(&self) -> Ground {
        Ground::new(self.p(), self.dark())
    }

    pub fn accent(&self) -> Color {
        self.theme.accent.nova
    }

    pub fn text(&self, size: f32, weight: u16, color: Color) -> TextStyle {
        TextStyle { size, weight, color, mono: false, read: 0, tracking: 0.0, italic: false }
    }

    pub fn mono(&self, size: f32, color: Color) -> TextStyle {
        TextStyle { size, weight: 500, color, mono: true, read: 0, tracking: 0.0, italic: false }
    }

    /// A raised tile: a card of the list, the sheet.
    pub fn tile(&self, out: &mut Vec<Prim>, id: &str, rect: RectF, radius: f32) {
        let p = self.p();
        out.extend(recipe::raised(id, rect, recipe::strong(p, radius), &recipe::chip_drops(p)));
    }

    /// A filled shape with no edges.
    pub fn fill(&self, out: &mut Vec<Prim>, id: &str, rect: RectF, radius: f32, color: Color) {
        out.push(Prim::Plate { id: id.to_owned(), rect, style: PlateStyle::fill(radius, color, color) });
    }

    /// A button at (`x`, `y`) that does `act`.
    #[allow(clippy::too_many_arguments)] // a button's place, its look and its deed, each needed
    pub fn button(&self, page: &mut Page, id: &str, label: &str, main: bool, at: (f32, f32), act: Act, m: &mut dyn Measure) -> RectF {
        let tint = if main { Tint::Accent(self.accent()) } else { Tint::Clear };
        let rect = Button::new(label, Size::M).tint(tint).draw(&mut page.prims, id, at.0, at.1, &self.ground(), m);
        page.hits.push((rect, act));
        rect
    }

    /// A round button with `icon` whose box is `r`; it does `act`.
    pub fn icon_button(&self, page: &mut Page, id: &str, icon: nova_paint::Icon, r: RectF, act: Act) {
        let p = self.p();
        self.fill(&mut page.prims, id, r, r.h / 2.0, p.sheet);
        let g = 16.0;
        let glyph = RectF::new(r.x + (r.w - g) / 2.0, r.y + (r.h - g) / 2.0, g, g);
        page.prims.push(Prim::Icon { rect: glyph, icon, color: p.text_secondary });
        page.hits.push((r, act));
    }

    /// How wide `label` makes a button.
    pub fn button_w(&self, label: &str, m: &mut dyn Measure) -> f32 {
        Button::new(label, Size::M).width(m)
    }
}

/// Text at (`x`, `y`), its top.
pub fn text(out: &mut Vec<Prim>, x: f32, y: f32, s: &str, style: TextStyle) {
    out.push(Prim::Text { pos: (x, y), text: s.to_owned(), style });
}

#[cfg(test)]
pub(crate) mod testkit {
    use super::*;

    pub struct Mono;

    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    pub fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    /// The texts a page shows, in order.
    pub fn texts(page: &Page) -> Vec<&str> {
        page.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect()
    }

    /// The middle of the place that does `act`.
    pub fn press(page: &Page, act: &Act) -> (f32, f32) {
        let (r, _) = page.hits.iter().find(|(_, a)| a == act).unwrap_or_else(|| panic!("no {act:?} on the page"));
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }
}
