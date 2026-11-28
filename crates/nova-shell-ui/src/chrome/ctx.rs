// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The layout context every part of the chrome draws through: the shell
//! input, the prims and hits so far, and the plate styles of the prototype.

use super::*;

/// How much of what lies behind shows through pills and the dock without
/// backdrop blur, with no «Размытие» at all: a quarter, a tenth at the
/// designed 36 of 60 px, nothing at the most.
const UNBLURRED_THROUGH: f32 = 0.25;
/// The glass of the bars and the dock is bent at its edge like the
/// buttons' Liquid Glass (logical px).
const PANE_LENS: f32 = 5.0;

/// One CSS outer `box-shadow: 0 y blur spread color`.
pub(super) use nova_paint::recipe::Drop;

pub(super) struct Ctx<'a, 'b> {
    pub(super) input: &'a ShellInput<'b>,
    pub(super) prims: Vec<Prim>,
    pub(super) hits: Vec<Hit>,
    /// The chosen segments ([`Scene::slides`]).
    pub(super) slides: Vec<(String, usize)>,
    /// What wordless places are called ([`Scene::names`]).
    pub(super) names: Vec<(RectF, String)>,
    /// Whether each switch is on ([`Scene::checks`]).
    pub(super) checks: Vec<(RectF, bool)>,
    /// A pop-up menu drawn over a part that scrolls, put where it is seen
    /// once the part has ([`Popup`]).
    pub(super) popup: Option<Popup>,
    /// While a part that scrolls is drawn: the view it is seen through and
    /// how far it has scrolled, so a menu knows where its button will be.
    pub(super) seen: Option<(RectF, f32)>,
    /// What of a part that scrolls the user is at (the row the arrows
    /// chose), as drawn before it scrolled: the app scrolls it into sight.
    pub(super) keep: Option<RectF>,
    /// The text fields as laid out ([`Scene::fields`]).
    pub(super) fields: Vec<super::field::FieldLaid>,
}

impl<'a, 'b> Ctx<'a, 'b> {
    pub(super) fn new(input: &'a ShellInput<'b>) -> Self {
        let (prims, hits, slides, names, checks, fields) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        Ctx { input, prims, hits, slides, names, checks, popup: None, seen: None, keep: None, fields }
    }

    /// The scene drawn so far, its parts where `parts` says. Hits were
    /// pushed bottom to top, as drawn; the scene has them topmost first
    /// ([`Scene::hits`]), so every `build_*` finds a cross over its banner.
    pub(super) fn finish(self, parts: Parts) -> Scene {
        let Ctx { prims, mut hits, slides, names, checks, fields, .. } = self;
        hits.reverse();
        Scene { prims, hits, slides, names, checks, parts, fields, ..Scene::default() }
    }
}

impl Ctx<'_, '_> {
    pub(super) fn dark(&self) -> bool {
        self.input.mode == Mode::Dark
    }
    pub(super) fn text_color(&self) -> Color {
        self.input.theme.palette(self.input.mode).text
    }
    pub(super) fn text2(&self) -> Color {
        self.input.theme.palette(self.input.mode).text_secondary
    }
    pub(super) fn pal(&self) -> &Palette {
        self.input.theme.palette(self.input.mode)
    }
    pub(super) fn shell(&self) -> ShellMetrics {
        self.input.theme.shell
    }
    /// The user's accent, light end and deep end.
    pub(super) fn accent(&self) -> [Color; 2] {
        self.input.theme.accent.chosen
    }
    /// Violet gradient (`focusOn`).
    pub(super) fn violet(&self) -> [Color; 2] {
        self.input.theme.accent.focus_on
    }
    /// Text and icons on gradients.
    pub(super) fn on_accent(&self) -> Color {
        self.input.theme.accent.on_accent
    }
    /// Check marks: the accent's light end in the dark theme, its deep end
    /// (held 3 : 1 off the tile) in the light one.
    pub(super) fn tick(&self) -> Color {
        nova_paint::accent::mark(self.accent(), self.dark())
    }
    /// Window glass. Without backdrop blur the frame is opaque (text behind
    /// must not show through), tinted by the wallpaper's mean color the way
    /// blurred glass would be.
    pub(super) fn frosted(&self, fill: Color) -> Color {
        if self.input.blur {
            return fill;
        }
        self.pal().frosted(fill).with_alpha(FRAME_ALPHA_NO_BLUR)
    }
    pub(super) fn plate(&mut self, id: impl Into<String>, rect: RectF, style: PlateStyle) {
        self.prims.push(Prim::Plate { id: id.into(), rect, style });
    }
    /// A plate with outer CSS box-shadows, listed like in CSS: the first
    /// shadow is painted on top.
    pub(super) fn raised(&mut self, id: impl Into<String>, rect: RectF, style: PlateStyle, drops: &[Drop]) {
        let id = id.into();
        self.shadows(&id, rect, style.radius, drops);
        self.prims.push(Prim::Plate { id, rect, style });
    }
    pub(super) fn shadows(&mut self, id: &str, rect: RectF, radius: f32, drops: &[Drop]) {
        self.prims.extend(nova_paint::recipe::shadows(id, rect, radius, drops));
    }
    /// `0 1px 0 edge, 0 12px 26px -16px ws2`: large tiles.
    pub(super) fn tile_drops(&self) -> [Drop; 2] {
        [(1.0, 0.0, 0.0, self.pal().edge), (12.0, 26.0, -16.0, self.pal().shadow)]
    }
    /// `0 1px 0 edge, 0 6px 14px -8px ws2`: chips and selected rows.
    pub(super) fn chip_drops(&self) -> [Drop; 2] {
        [(1.0, 0.0, 0.0, self.pal().edge), (6.0, 14.0, -8.0, self.pal().shadow)]
    }
    /// Glass of pills and the dock (prototype `.glass`).
    pub(super) fn glass_drops(&self) -> [Drop; 3] {
        let p = self.pal();
        [(0.0, 0.0, 0.5, p.hair), (2.0, 6.0, 0.0, p.shadow_soft), (18.0, 44.0, -10.0, p.shadow)]
    }
    pub(super) fn insets(&self, radius: f32, top: Color, bottom: Color) -> PlateStyle {
        let p = self.pal();
        PlateStyle { radius, top, bottom, rim: p.rim, edge_in: p.edge_in, ring: p.hair_soft, ..PlateStyle::FLAT }
    }
    /// Translucent tile (`--tile`): matte glass with a 1.25 px light line on top.
    pub(super) fn tile(&self, radius: f32) -> PlateStyle {
        PlateStyle { rim_w: TILE_RIM, edge_w: TILE_RIM / 2.0, ..self.insets(radius, self.pal().tile_top, self.pal().tile_bottom) }
    }
    /// Solid white chip (`--tile-strong`).
    pub(super) fn chip(&self, radius: f32) -> PlateStyle {
        self.insets(radius, self.pal().tile_strong_top, self.pal().tile_strong_bottom)
    }
    /// Glass of the bars, the dock and the screenshot panel (prototype
    /// `.glass`) at `rect` under `drops` (CSS order): over what is under
    /// it when the renderer draws that again ([`ShellInput::blur`]), then
    /// its shadows and its plate.
    pub(super) fn glass_pane(&mut self, id: impl Into<String>, rect: RectF, radius: f32, drops: &[Drop]) {
        let id = id.into();
        if let Some(style) = self.pane_backdrop(radius) {
            self.prims.push(Prim::Backdrop { id: format!("{id}-backdrop"), rect, style });
        }
        self.raised(id, rect, self.glass(radius), drops);
    }
    /// What is under a pane: blurred as «Размытие» says, its colours
    /// richer, bent at the edge; `None` where it is not drawn again.
    fn pane_backdrop(&self, radius: f32) -> Option<BackdropStyle> {
        self.frost_backdrop(radius).map(|b| BackdropStyle { lens: PANE_LENS, ..b })
    }
    /// What is under frosted glass, blurred as «Размытие» says and richer;
    /// `None` without blur or with «Меньше прозрачности».
    fn frost_backdrop(&self, radius: f32) -> Option<BackdropStyle> {
        let g = &self.input.theme.glass;
        (self.input.blur && !self.input.solid).then(|| BackdropStyle::frosted(radius, g.frost(), g.saturate, self.pal().wallpaper_base))
    }
    /// What is under the frosted glass of a window frame, a menu or a
    /// panel at `rect`, corners `radius`, drawn again and blurred: it goes
    /// under the glass's shadows and plate ([`Ctx::frosted`]).
    pub(super) fn frost_under(&mut self, id: &str, rect: RectF, radius: f32) {
        self.frost_veiled(id, rect, radius, None);
    }
    /// [`Ctx::frost_under`], and with a `plate` of the same rect that will
    /// go over it, filled with one colour: the glass takes the plate's
    /// fill deeper than `inset` and the plate gives that middle up
    /// ([`BackdropStyle::veiled`]). Without glass the plate stays whole.
    pub(super) fn frost_veiled(&mut self, id: &str, rect: RectF, radius: f32, plate: Option<(&mut PlateStyle, f32)>) {
        if let Some(style) = self.frost_backdrop(radius) {
            let style = match plate {
                Some((plate, inset)) => style.veiled(plate, inset),
                None => style,
            };
            self.prims.push(Prim::Backdrop { id: format!("{id}-backdrop"), rect, style });
        }
    }
    /// Glass used by pills and the dock, as dense as «Прозрачность» says.
    pub(super) fn glass(&self, radius: f32) -> PlateStyle {
        let p = self.pal();
        let g = &self.input.theme.glass;
        let k = g.density();
        let (tile_top, tile_bottom) = (p.tile_top.with_alpha((p.tile_top.a * k).min(1.0)), p.tile_bottom.with_alpha((p.tile_bottom.a * k).min(1.0)));
        let (top, bottom) = if self.input.solid {
            (p.tile_top.with_alpha(p.tile_top.a.max(0.92)), p.tile_bottom.with_alpha(p.tile_bottom.a.max(0.88)))
        } else if !self.input.blur {
            // Without backdrop blur, sharp wave rims and stars would show
            // through: tint by the wallpaper and let only a little through,
            // the less the more «Размытие» frosts the glass.
            let through = UNBLURRED_THROUGH * (1.0 - g.blur / g.blur_max.max(1.0));
            (self.frosted(tile_top).with_alpha(1.0 - through), self.frosted(tile_bottom).with_alpha(1.0 - through))
        } else {
            (tile_top, tile_bottom)
        };
        PlateStyle { radius, top, bottom, rim: p.rim, edge_in: Color::TRANSPARENT, ring: Color::TRANSPARENT, ..PlateStyle::FLAT }
    }
    /// The kit's `.glass` panel (the control centre): the window tokens at
    /// 67 % fading to 55 % over what is under it blurred (frosted by the
    /// wallpaper while there is no blur), its `--shadow` under the hairline
    /// edge.
    pub(super) fn panel_glass(&mut self, id: &str, rect: RectF, radius: f32) {
        self.frost_under(id, rect, radius);
        self.panel_plate(id, rect, radius);
    }
    /// The same panel of Liquid Glass (the command bar): what is under it
    /// bent at its edge as well.
    pub(super) fn liquid_panel(&mut self, id: &str, rect: RectF, radius: f32) {
        if let Some(style) = self.pane_backdrop(radius) {
            self.prims.push(Prim::Backdrop { id: format!("{id}-backdrop"), rect, style });
        }
        self.panel_plate(id, rect, radius);
    }
    fn panel_plate(&mut self, id: &str, rect: RectF, radius: f32) {
        let p = self.pal().clone();
        let deep = if self.dark() { 0.5 } else { 0.18 };
        let soft = if self.dark() { 0.3 } else { 0.08 };
        let drops = [(0.0, 0.0, 0.5, p.hair), (2.0, 8.0, 0.0, p.shadow.with_alpha(soft)), (24.0, 60.0, 0.0, p.shadow.with_alpha(deep))];
        let (top, bottom) = if self.input.solid { (p.solid_window, p.solid_window) } else { (p.window, p.window_dim) };
        let fill = PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(radius, self.frosted(top), self.frosted(bottom)) };
        self.raised(id, rect, fill, &drops);
    }
    /// `--glass-strong` disc (dark theme dock buttons).
    pub(super) fn glass_strong(&self, radius: f32) -> PlateStyle {
        let fill = self.input.theme.chrome.glass_strong;
        PlateStyle::fill(radius, fill, fill)
    }
    /// Colored round button: gradient with an inset top highlight (`buttonRim`).
    pub(super) fn gradient(&self, radius: f32, [top, bottom]: [Color; 2]) -> PlateStyle {
        PlateStyle { rim: self.input.theme.chrome.button_rim, ..PlateStyle::fill(radius, top, bottom) }
    }
    /// Colored glow under a gradient button: `0 y blur spread` in `color`
    /// (the gradient's bottom) at the glow alpha.
    pub(super) fn glow(&self, (y, blur, spread): (f32, f32, f32), color: Color) -> [Drop; 1] {
        [(y, blur, spread, color.with_alpha(self.input.theme.glow.alpha))]
    }
    pub(super) fn text(&mut self, pos: (f32, f32), text: impl Into<String>, style: TextStyle) {
        self.prims.push(Prim::Text { pos, text: text.into(), style });
    }
    pub(super) fn icon(&mut self, rect: RectF, icon: Icon, color: Color) {
        self.prims.push(Prim::Icon { rect, icon, color });
    }
    pub(super) fn ts(&self, size: f32, weight: u16, color: Color) -> TextStyle {
        TextStyle { size, weight, color, mono: false, read: 0, tracking: 0.0, italic: false }
    }
    /// The place of a layer slot in the stack, for drawing and for the pointer.
    pub(super) fn layers(&mut self, slot: LayerSlot) {
        self.prims.push(Prim::Layers(slot));
        if slot != LayerSlot::Below {
            let (w, h) = self.input.output;
            self.hits.push(Hit { rect: RectF::new(0.0, 0.0, w, h), action: Action::Layers(slot) });
        }
    }
}

