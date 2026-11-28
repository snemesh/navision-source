// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Buttons in the chrome: the Liquid Glass buttons of `nova-paint` laid
//! out on the shell's ground — text buttons, dialog footers, round ones.

use super::{Action, Ctx, Hit, Measure};
use nova_anim::RectF;
use nova_paint::button::{self, Size};
use nova_paint::{Button, Glass, Ground, Press, Tint};
use nova_theme::Mode;

impl Ctx<'_, '_> {
    /// What the glass lies on; `on_dark` is a dark ground whatever the
    /// theme (a terminal's title bar).
    pub(super) fn ground(&self, on_dark: bool) -> Ground {
        let dark = on_dark || self.dark();
        let p = if dark { self.input.theme.palette(Mode::Dark) } else { self.pal() };
        Ground::new(p, dark)
    }

    /// Glass at `rect`: its shadows, then the plate.
    pub(super) fn lay(&mut self, id: impl Into<String>, rect: RectF, glass: &Glass) {
        self.prims.extend(glass.prims(&id.into(), rect));
    }

    /// A round glass button `rect` (a square), icon drawn by the caller.
    pub(super) fn glass_round(&mut self, id: impl Into<String>, rect: RectF, on_dark: bool, hovered: bool, press: Press) {
        let g = Glass::button(rect.h, Tint::Clear, &self.ground(on_dark));
        let g = if hovered { g.hovered() } else { g };
        self.lay(id, rect, &g.pressed(press));
    }

    /// A round glass button floating over what an app shows (`glass_round`
    /// over content): what is under it bends at its edge.
    pub(super) fn glass_floating(&mut self, id: impl Into<String>, rect: RectF, on_dark: bool, hovered: bool, press: Press) {
        let g = Glass::button(rect.h, Tint::Clear, &self.ground(on_dark));
        let g = if hovered { g.hovered() } else { g };
        let ground = self.pal().wallpaper_base;
        let g = self.lensed(g.pressed(press).over_content(ground));
        self.lay(id, rect, &g);
    }

    /// `glass` with its lens over what is under it only where the renderer
    /// draws that again ([`ShellInput::blur`](super::ShellInput)): without
    /// blur (a virtual machine's GPU, «Меньше прозрачности») three buttons
    /// a window would each have their backdrop made anew while what is
    /// under them moves (an agent's light round the window), for nothing.
    pub(super) fn lensed(&self, mut glass: Glass) -> Glass {
        if !self.input.blur || self.input.solid {
            glass.backdrop = None;
        }
        glass
    }

    /// Width of a text button: its label plus padding of half its height.
    pub(super) fn button_width(&self, size: Size, label: &str, m: &mut dyn Measure) -> f32 {
        Button::new(label, size).width(m)
    }

    /// A text button at (`x`, `y`), sized by its label. Returns its rect.
    pub(super) fn button(&mut self, id: impl Into<String>, x: f32, y: f32, b: Button, m: &mut dyn Measure) -> RectF {
        let ground = self.ground(false);
        b.draw(&mut self.prims, &id.into(), x, y, &ground, m)
    }

    /// A row of buttons ending at `right`, and their hits: the dialog
    /// footer, the main action usually last. Each lights up and presses
    /// as the pointer does ([`Self::touch`]). Returns their rects.
    pub(super) fn button_row(&mut self, id: &str, right: f32, y: f32, size: Size, buttons: &[(Tint, &str, Action)], m: &mut dyn Measure) -> Vec<RectF> {
        let ground = self.ground(false);
        let plain: Vec<Button> = buttons.iter().map(|(tint, label, _)| Button::new(label, size).tint(*tint)).collect();
        let rects = button::row_rects(right, y, &plain, m);
        for (i, ((b, r), (_, _, action))) in plain.iter().zip(&rects).zip(buttons).enumerate() {
            let (hovered, press) = self.touch(*r, action);
            b.hovered(hovered).pressed(press).draw(&mut self.prims, &format!("{id}-{i}"), r.x, y, &ground, m);
            self.hits.push(Hit { rect: *r, action: action.clone() });
        }
        rects
    }
}
