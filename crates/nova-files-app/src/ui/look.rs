// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The glass of the Files window, light and clear like the menus'
//! frosted glass ([`Frost`]): panels floating over the content blur what
//! is under them; on the window itself everything is thin glass lit along
//! its edge, with no shadows of its own — text fields, chosen items, the
//! lit row, the panes of the columns and dual views, the wells inside a
//! panel, etched hairlines, and the veil over items that were cut.

use super::F;
use nova_anim::RectF;
use nova_paint::{Frost, Icon, PlateStyle};
use nova_theme::Color;

/// Light and dark values of one glass: the fill top and bottom (white, or
/// the accent for what is chosen), the lit edge and the light blurred
/// inward from it.
struct Pane {
    top: f32,
    bottom: f32,
    lit: f32,
    bloom: f32,
}

const FIELD: [Pane; 2] = [Pane { top: 0.58, bottom: 0.46, lit: 0.9, bloom: 0.3 }, Pane { top: 0.075, bottom: 0.045, lit: 0.18, bloom: 0.08 }];
const CHOSEN: [Pane; 2] = [Pane { top: 0.18, bottom: 0.12, lit: 0.75, bloom: 0.25 }, Pane { top: 0.32, bottom: 0.22, lit: 0.16, bloom: 0.06 }];
const SHEET: [Pane; 2] = [Pane { top: 0.30, bottom: 0.16, lit: 0.85, bloom: 0.25 }, Pane { top: 0.055, bottom: 0.02, lit: 0.14, bloom: 0.05 }];
const WELL: [Pane; 2] = [Pane { top: 0.32, bottom: 0.20, lit: 0.6, bloom: 0.0 }, Pane { top: 0.045, bottom: 0.02, lit: 0.10, bloom: 0.0 }];
/// The outline just outside thin glass: the palette's edge this dense.
const OUTLINE: [f32; 2] = [0.14, 0.45];

impl F<'_> {
    fn pane(&self, panes: &[Pane; 2], fill: Color, radius: f32) -> PlateStyle {
        let p = &panes[self.dark as usize];
        let white = Color::WHITE;
        PlateStyle {
            lit: white.with_alpha(p.lit),
            bloom: white.with_alpha(p.bloom),
            outline: self.p.edge.with_alpha(OUTLINE[self.dark as usize]),
            ..PlateStyle::fill(radius, fill.with_alpha(p.top), fill.with_alpha(p.bottom))
        }
    }

    /// The frosted glass floating panels are made of (with the blur under
    /// them: inside the window the renderer sees what is there).
    pub(super) fn frost(&self, radius: f32) -> Frost {
        Frost::panel(radius, self.p, &self.theme.glass, self.dark, true)
    }

    /// A panel floating over the content (a menu, Quick Look, «Свойства»,
    /// a question, a toast) at `rect`; its glass, for the rows on it.
    pub(super) fn panel(&mut self, tag: &str, rect: RectF, radius: f32) -> Frost {
        let glass = self.frost(radius);
        self.out.extend(glass.prims(&format!("f-{tag}"), rect));
        glass
    }

    /// A text field (search, address, a name): clear glass, outlined in
    /// the accent while it has the keyboard.
    pub(super) fn field_glass(&mut self, tag: &str, rect: RectF, radius: f32, focused: bool) {
        let mut style = self.pane(&FIELD, Color::WHITE, radius);
        if focused {
            style.ring = self.accent[1].with_alpha(0.6);
            style.ring_w = 1.5;
        }
        self.plate(tag, rect, style);
    }

    /// Selected items: glass tinted by the accent.
    pub(super) fn chosen(&mut self, tag: &str, rect: RectF, radius: f32) {
        let a = self.accent[1];
        let style = PlateStyle { outline: a.with_alpha(if self.dark { 0.45 } else { 0.32 }), ..self.pane(&CHOSEN, a, radius) };
        self.plate(tag, rect, style);
    }

    /// Where the window is (the sidebar's place) or what is pointed at: the
    /// soft glass of a menu's lit row.
    pub(super) fn lit(&mut self, tag: &str, rect: RectF, radius: f32) {
        let style = self.frost(radius).row(radius);
        self.plate(tag, rect, style);
    }

    /// A pane of the columns and dual views; `on`: the dual view's active
    /// one, ringed in the accent.
    pub(super) fn sheet(&mut self, tag: &str, rect: RectF, radius: f32, on: bool) {
        let mut style = self.pane(&SHEET, Color::WHITE, radius);
        if on {
            style.ring = self.accent[0].with_alpha(0.7);
            style.ring_w = 1.5;
        }
        self.plate(tag, rect, style);
    }

    /// A part of a floating panel (Quick Look's body, a group of
    /// «Свойства»): barely there, parting it from the rest.
    pub(super) fn well(&mut self, tag: &str, rect: RectF, radius: f32) {
        let style = self.pane(&WELL, Color::WHITE, radius);
        self.plate(tag, rect, style);
    }

    /// An etched hairline `w` wide at `(x, y)`.
    pub(super) fn rule(&mut self, tag: &str, x: f32, y: f32, w: f32) {
        let id = self.id(tag);
        let rule = self.frost(0.0).rule(&id, x, y, w);
        self.out.extend(rule);
    }

    /// An icon on the window as it is, with no holder under it.
    pub(super) fn glyph(&mut self, rect: RectF, icon: Icon, color: Color, size: f32) {
        let o = ((rect.w - size) / 2.0, (rect.h - size) / 2.0);
        self.icon(RectF::new(rect.x + o.0, rect.y + o.1, size, size), icon, color);
    }

    /// Over the art of an item that was cut: it looks faded until pasted.
    pub(super) fn veil(&mut self, r: RectF) {
        let c = self.p.solid_window.with_alpha(0.55);
        self.plate("cut", r, PlateStyle::fill(6.0, c, c));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{body, theme, Mono};
    use super::super::{files_body, FileAction};
    use crate::field::FieldViews;
    use nova_app::{look::Looks, slide::Plates, Prim};
    use nova_files::FilesApp;
    use nova_theme::{Mode, Theme};

    #[test]
    fn nothing_on_the_window_casts_a_shadow_and_panels_blur() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("folder")).unwrap();
        std::fs::write(d.join("notes.txt"), "text").unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.panes[0].select_only(1);
        let b = body(&mut app);
        let shadows: Vec<_> = b.prims.iter().filter_map(|p| if let Prim::Shadow { id, .. } = p { Some(id.clone()) } else { None }).collect();
        // Only the Liquid Glass buttons and the views' groove keep their short shadow.
        assert!(shadows.iter().all(|id| ["nav", "ask", "more", "sort", "views", "view-on"].iter().any(|b| id.contains(b))), "{shadows:?}");
        assert!(!b.prims.iter().any(|p| matches!(p, Prim::Backdrop { .. })), "nothing floats yet");
        app.open_props();
        app.wait_idle();
        let b = body(&mut app);
        assert!(b.prims.iter().any(|p| matches!(p, Prim::Backdrop { id, .. } if id.starts_with("f-props"))), "«Свойства» float on frosted glass");
        assert!(b.hits.iter().any(|h| h.action == FileAction::CloseProps));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn panels_blur_as_much_as_the_slider_says_once_it_moves() {
        // The way a move of «Размытие» takes: settings.json, the app's look
        // read again, the backdrop under «Свойства».
        let d = std::env::temp_dir().join(format!("nova-files-ui-blur-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("notes.txt"), "text").unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.panes[0].select_only(0);
        app.open_props();
        app.wait_idle();
        let mut blur = |theme: &Theme| {
            let b = files_body(&mut app, &mut FieldViews::default(), (1200.0, 700.0), None, theme, Mode::Light, "", &[], &mut Plates::default(), &mut Mono);
            b.prims.iter().find_map(|p| if let Prim::Backdrop { id, style, .. } = p { id.starts_with("f-props").then_some(style.blur) } else { None }).expect("«Свойства» float on frosted glass")
        };
        let mut looks = Looks::new(theme(), r#"{"theme":"light","glass":{"blur":0}}"#, 12);
        assert_eq!(blur(&looks.theme), 8.0, "at nought, the least blur");
        assert!(looks.reread(r#"{"theme":"light","glass":{"blur":60}}"#, 12), "the window draws again");
        assert_eq!(blur(&looks.theme), 60.0, "at the most, all of it");
        assert!(looks.reread(r#"{"theme":"light","glass":{"blur":24}}"#, 12));
        assert_eq!(blur(&looks.theme), 24.0);
        std::fs::remove_dir_all(d).unwrap();
    }
}
