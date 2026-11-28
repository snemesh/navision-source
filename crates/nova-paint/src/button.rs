// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Text buttons as prims, the same in the shell and in the apps: three
//! sizes whose padding is half the height, the label's colour and place,
//! on the Liquid Glass of [`crate::liquid`].

use crate::{accent::label_on, Glass, Ground, Icon, Measure, Press, Prim, TextStyle, Tint};
use nova_anim::RectF;
use nova_theme::Color;

/// Gap between buttons in a row, any size.
pub const ROW_GAP: f32 = 8.0;
/// Icons on buttons, round or beside a label.
pub const ICON: f32 = 16.0;
/// Button sizes. The inner padding is always half the height, the corner
/// radius: text starts where the rounding ends, whatever its length, and
/// there is no minimum width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    L,
    M,
    S,
}

impl Size {
    pub const fn height(self) -> f32 {
        match self {
            Size::L => 40.0,
            Size::M => 32.0,
            Size::S => 28.0,
        }
    }
    pub fn pad(self) -> f32 {
        self.height() / 2.0
    }
    /// Label size and weight.
    pub fn text(self) -> (f32, u16) {
        match self {
            Size::L => (14.0, 600),
            Size::M => (13.0, 600),
            Size::S => (12.0, 500),
        }
    }
    /// Gap between an icon and the label.
    pub fn gap(self) -> f32 {
        if self == Size::L { 8.0 } else { 6.0 }
    }
}

/// A text button: its label, size and glass, and how it is right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Button<'a> {
    pub label: &'a str,
    pub size: Size,
    pub tint: Tint,
    /// Drawn left of the label.
    pub icon: Option<Icon>,
    pub hovered: bool,
    /// Held down or springing back, and where its light comes from.
    pub press: Press,
    pub disabled: bool,
}

impl<'a> Button<'a> {
    /// A clear button.
    pub fn new(label: &'a str, size: Size) -> Self {
        Self { label, size, tint: Tint::Clear, icon: None, hovered: false, press: Press::REST, disabled: false }
    }
    pub fn tint(self, tint: Tint) -> Self {
        Self { tint, ..self }
    }
    pub fn icon(self, icon: Icon) -> Self {
        Self { icon: Some(icon), ..self }
    }
    pub fn hovered(self, hovered: bool) -> Self {
        Self { hovered, ..self }
    }
    pub fn pressed(self, press: Press) -> Self {
        Self { press, ..self }
    }
    pub fn disabled(self, disabled: bool) -> Self {
        Self { disabled, ..self }
    }

    fn font(&self) -> TextStyle {
        let (size, weight) = self.size.text();
        TextStyle { size, weight, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false }
    }

    /// The label's colour: ink on clear glass, white or ink on an accent.
    fn ink(&self, ground: &Ground) -> Color {
        let color = match self.tint {
            Tint::Clear => ground.ink,
            Tint::Accent(c) => label_on(c, ground),
        };
        if self.disabled { color.with_alpha(color.a * ground.liquid.disabled) } else { color }
    }

    fn icon_w(&self) -> f32 {
        if self.icon.is_some() { ICON + self.size.gap() } else { 0.0 }
    }

    /// The label plus padding of half the height (and the icon, if any).
    pub fn width(&self, m: &mut dyn Measure) -> f32 {
        m.text_width(self.label, &self.font()) + self.icon_w() + 2.0 * self.size.pad()
    }

    /// The glass as it looks right now.
    pub fn glass(&self, ground: &Ground) -> Glass {
        let g = Glass::button(self.size.height(), self.tint, ground);
        if self.disabled {
            g.disabled()
        } else if self.hovered {
            g.hovered().pressed(self.press)
        } else {
            g.pressed(self.press)
        }
    }

    /// Its prims with the top-left at (`x`, `y`); returns its rect. A
    /// pressed button's glass grows; its label and icon keep their size and
    /// place, sharp, in the middle of it (3.5 % of a label is half a pixel,
    /// and a size that changes every frame would be a new texture each time).
    pub fn draw(&self, out: &mut Vec<Prim>, id: &str, x: f32, y: f32, ground: &Ground, m: &mut dyn Measure) -> RectF {
        let h = self.size.height();
        let rect = RectF::new(x, y, self.width(m), h);
        out.extend(self.glass(ground).prims(id, rect));
        let style = TextStyle { color: self.ink(ground), ..self.font() };
        let mut tx = x + self.size.pad();
        if let Some(icon) = self.icon {
            out.push(Prim::Icon { rect: RectF::new(tx, y + (h - ICON) / 2.0, ICON, ICON), icon, color: style.color });
            tx += self.icon_w();
        }
        // Inter's capitals sit centred in the line; labels are mostly
        // lowercase, which sits 0.09 em lower, so the label goes up 0.5 px.
        let ty = y + (h - style.size * 1.3) / 2.0 - 0.5;
        out.push(Prim::Text { pos: (tx, ty), text: self.label.to_owned(), style });
        rect
    }
}

/// Where a row of buttons ending at `right`, [`ROW_GAP`] apart, puts each
/// one: a dialog's footer, the main action usually last.
pub fn row_rects(right: f32, y: f32, buttons: &[Button], m: &mut dyn Measure) -> Vec<RectF> {
    let widths: Vec<f32> = buttons.iter().map(|b| b.width(m)).collect();
    let mut x = right - widths.iter().sum::<f32>() - ROW_GAP * buttons.len().saturating_sub(1) as f32;
    widths
        .iter()
        .zip(buttons)
        .map(|(w, b)| {
            let r = RectF::new(x, y, *w, b.size.height());
            x += w + ROW_GAP;
            r
        })
        .collect()
}

/// The row of [`row_rects`] drawn. Returns the rects.
pub fn row(out: &mut Vec<Prim>, id: &str, right: f32, y: f32, buttons: &[Button], ground: &Ground, m: &mut dyn Measure) -> Vec<RectF> {
    let rects = row_rects(right, y, buttons, m);
    for (i, (b, r)) in buttons.iter().zip(&rects).enumerate() {
        b.draw(out, &format!("{id}-{i}"), r.x, y, ground, m);
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accent::INK;

    /// Every character 7 px wide.
    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 {
            7.0 * text.chars().count() as f32
        }
    }

    fn ground() -> Ground {
        Ground::designed(false, Color::WHITE, Color::WHITE, INK)
    }

    #[test]
    fn padding_is_half_the_height() {
        for s in [Size::L, Size::M, Size::S] {
            assert_eq!(s.pad() * 2.0, s.height());
            assert_eq!(Button::new("Ок", s).width(&mut Mono), 14.0 + s.height());
        }
    }

    #[test]
    fn an_icon_takes_its_gap() {
        let b = Button::new("Новое окно", Size::M).icon(Icon::Plus);
        assert_eq!(b.width(&mut Mono), 70.0 + ICON + 6.0 + 32.0);
        let mut out = Vec::new();
        b.draw(&mut out, "new", 0.0, 0.0, &ground(), &mut Mono);
        let text_x = out.iter().find_map(|p| if let Prim::Text { pos, .. } = p { Some(pos.0) } else { None });
        assert_eq!(text_x, Some(16.0 + ICON + 6.0));
    }

    #[test]
    fn a_row_ends_at_its_right_edge() {
        let mut out = Vec::new();
        let rects = row(&mut out, "dlg", 300.0, 0.0, &[Button::new("Отмена", Size::L), Button::new("Ок", Size::L).tint(Tint::Accent(Color::hex(0x4B5DDF)))], &ground(), &mut Mono);
        assert_eq!(rects[1].x + rects[1].w, 300.0);
        assert_eq!(rects[1].x - (rects[0].x + rects[0].w), ROW_GAP);
    }

    #[test]
    fn a_pressed_button_grows_its_glass_but_not_its_label() {
        let mut out = Vec::new();
        let press = Press { depth: 1.0, light: 1.0, at: (0.3, 0.5) };
        let rect = Button::new("Отмена", Size::L).pressed(press).draw(&mut out, "cancel", 0.0, 0.0, &ground(), &mut Mono);
        assert_eq!(rect, RectF::new(0.0, 0.0, 82.0, 40.0), "it takes the same room");
        assert!(out.iter().any(|p| matches!(p, Prim::Plate { style, .. } if style.grow > 1.0 && style.spot_at == (0.3, 0.5))));
        let size = out.iter().find_map(|p| if let Prim::Text { style, .. } = p { Some(style.size) } else { None });
        assert_eq!(size, Some(14.0));
    }

    #[test]
    fn a_dead_label_fades() {
        let mut out = Vec::new();
        Button::new("Копировать", Size::M).disabled(true).draw(&mut out, "copy", 0.0, 0.0, &ground(), &mut Mono);
        let a = out.iter().find_map(|p| if let Prim::Text { style, .. } = p { Some(style.color.a) } else { None });
        assert_eq!(a, Some(0.45));
    }
}
