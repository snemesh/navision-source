// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What an app shows of a window inside its frame: its surfaces, popups
//! included. A window in NovaOS's frame gets its bottom corners rounded, all
//! four when it took the title strip and runs under it; a window coming in
//! is drawn scaled about its middle and faded; a dialog too, rounded to its
//! window geometry (its own shadow cut away: the shell draws one); a window
//! that draws its own frame is darkened under the scrim of a modal dialog,
//! where it has pixels.

use super::NovaElement;
use crate::chrome::shell::Shell;
use nova_render::Painter;
use nova_shell_ui::WinInfo;
use smithay::{
    backend::renderer::{
        element::{surface::WaylandSurfaceRenderElement, utils::RescaleRenderElement, AsRenderElements, Element, Id},
        gles::GlesRenderer,
    },
    desktop::Window,
    utils::{Logical, Physical, Point, Rectangle, Scale, Size},
    wayland::seat::WaylandFocus,
};

/// What of the shell's look a window's content takes: the corners of
/// NovaOS's frames and the scrim of a modal dialog.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub radius: f32,
    pub scrim: nova_theme::Color,
}

impl Look {
    /// As the shell's theme and mode have it now.
    pub fn of(shell: &Shell) -> Self {
        Self { radius: shell.theme().radius.outer, scrim: shell.theme().palette(shell.mode()).scrim }
    }
}

/// The content of `w`, shown as `p`, onto `back` (which runs bottom to top);
/// `reveal`: a new tab's screen opening over the one before.
#[allow(clippy::too_many_arguments)] // a drawing step: the renderer, its painter, the window, how and where, the scale and the list it adds to
pub fn content_elements(
    renderer: &mut GlesRenderer,
    painter: &mut Painter,
    w: &Window,
    p: &WinInfo,
    reveal: Option<&super::tab_reveal::Reveal>,
    look: Look,
    scale: f64,
    back: &mut Vec<NovaElement>,
) {
    let Look { radius, scrim } = look;
    if let Some(r) = reveal.filter(|_| !p.dialog && p.scale == 1.0) {
        return super::tab_reveal::elements(renderer, painter, w, r, p, look, scale, back);
    }
    if p.dialog {
        return dialog_elements(renderer, painter, w, p, radius, scale, back);
    }
    if p.scale != 1.0 || p.alpha < 1.0 {
        return coming_elements(renderer, painter, w, p, look, scale, back);
    }
    let (x, y) = crate::windows::decor::content_origin(p.frame, crate::windows::decor::Decor::of(p.decorated, p.strip.is_some()));
    let geo = w.geometry();
    let loc = Point::<f64, Logical>::from((x as f64 - geo.loc.x as f64, y as f64 - geo.loc.y as f64))
        .to_physical(scale)
        .to_i32_round();
    let content: Size<i32, Physical> = geo.size.to_f64().to_physical(scale).to_i32_round();
    let elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = w.render_elements(renderer, loc, Scale::from(scale), 1.0);
    let shaded = p.shade > 0.0 && !p.decorated;
    // Window elements come front-to-back; we collect back-to-front.
    for e in elems.into_iter().rev() {
        if shaded {
            back.push(painter.shade(e, scrim, p.shade).into());
        } else if p.decorated && e.geometry(Scale::from(scale)).size == content {
            // Only the main surface in our frame gets rounded corners;
            // popups, subsurfaces, fullscreen and client-side decorated
            // windows stay plain surfaces, which DRM can scan out directly.
            if p.strip.is_some() {
                back.push(painter.round_inside(e, Rectangle::from_size(content), radius, scale).into());
            } else {
                back.push(painter.clip(e, radius, scale).into());
            }
        } else {
            back.push(e.into());
        }
    }
}

/// A dialog: `p.frame` is where it is drawn, scaled about its middle by its
/// pose; its window geometry is rounded like NovaOS's frames, and what the
/// client draws around it (its own shadow) is cut away.
fn dialog_elements(renderer: &mut GlesRenderer, painter: &mut Painter, w: &Window, p: &WinInfo, radius: f32, scale: f64, back: &mut Vec<NovaElement>) {
    let geo = w.geometry();
    let k = f64::from(p.scale);
    // Laid out at full size around the middle of the frame, then scaled about it.
    let middle = Point::<f64, Logical>::from((f64::from(p.frame.x + p.frame.w / 2.0), f64::from(p.frame.y + p.frame.h / 2.0)));
    let origin = middle - geo.size.to_f64().downscale(2.0).to_point();
    let loc = (origin - geo.loc.to_f64()).to_physical(scale).to_i32_round();
    let centre = middle.to_physical(scale).to_i32_round();
    let inner = Rectangle::<i32, Physical>::new(geo.loc.to_f64().to_physical(scale * k).to_i32_round(), geo.size.to_f64().to_physical(scale * k).to_i32_round());
    let elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = w.render_elements(renderer, loc, Scale::from(scale), p.alpha.clamp(0.0, 1.0));
    let root = w.wl_surface().map(|s| Id::from_wayland_resource(s.as_ref()));
    for e in elems.into_iter().rev() {
        let own = root.as_ref() == Some(e.id());
        let e = RescaleRenderElement::from_element(e, centre, k);
        if own {
            back.push(painter.round_inside(e, inner, radius * k as f32, scale).into());
        } else {
            back.push(e.into());
        }
    }
}

/// A window coming in: `p.frame` is where it is drawn, `p.scale` of its
/// size about its middle. What it shows is laid out in its frame at full
/// size there, then scaled with it and faded; in NovaOS's frame its corners
/// are rounded as they will be.
fn coming_elements(renderer: &mut GlesRenderer, painter: &mut Painter, w: &Window, p: &WinInfo, look: Look, scale: f64, back: &mut Vec<NovaElement>) {
    let Look { radius, scrim } = look;
    let geo = w.geometry();
    let k = p.scale.max(0.01);
    let (cx, cy) = (p.frame.x + p.frame.w / 2.0, p.frame.y + p.frame.h / 2.0);
    let (fw, fh) = (p.frame.w / k, p.frame.h / k);
    let decor = crate::windows::decor::Decor::of(p.decorated, p.strip.is_some());
    let (x, y) = crate::windows::decor::content_origin(nova_core::Rect::new(cx - fw / 2.0, cy - fh / 2.0, fw, fh), decor);
    let loc = Point::<f64, Logical>::from((x as f64 - geo.loc.x as f64, y as f64 - geo.loc.y as f64)).to_physical(scale).to_i32_round();
    let centre = Point::<f64, Logical>::from((f64::from(cx), f64::from(cy))).to_physical(scale).to_i32_round();
    let elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = w.render_elements(renderer, loc, Scale::from(scale), p.alpha.clamp(0.0, 1.0));
    let root = w.wl_surface().map(|s| Id::from_wayland_resource(s.as_ref()));
    for e in elems.into_iter().rev() {
        let own = root.as_ref() == Some(e.id());
        let e = RescaleRenderElement::from_element(e, centre, f64::from(k));
        if p.shade > 0.0 && !p.decorated {
            back.push(painter.shade(e, scrim, p.shade).into());
        } else if p.decorated && own && p.strip.is_some() {
            let inner = Rectangle::<i32, Physical>::from_size(geo.size.to_f64().to_physical(scale * f64::from(k)).to_i32_round());
            back.push(painter.round_inside(e, inner, radius * k, scale).into());
        } else if p.decorated && own {
            back.push(painter.clip(e, radius * k, scale).into());
        } else {
            back.push(e.into());
        }
    }
}
