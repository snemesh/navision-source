// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new tab's screen opening in a circle over the tab before it
//! (`nova_shell_ui::TabDrop`): from the top of the window's content under
//! the new tab, the circle grows until it covers all of it. Inside it is
//! the new screen, outside it the one before, dimming; neither shows
//! through the other, so a terminal with a see-through background opens
//! as plainly as an opaque one. Both are the apps' own surfaces, drawn
//! where the window's content goes. The circle and the dimming are the
//! ones Remote Navision's client draws (`nova_shell_live::windows::tab_reveal`).

use super::content::Look;
use super::NovaElement;
use nova_anim::RectF;
use nova_render::{CircleSide, Painter};
use nova_shell_live::windows::tab_reveal;
use nova_shell_ui::WinInfo;
use smithay::{
    backend::renderer::{
        element::{surface::WaylandSurfaceRenderElement, AsRenderElements, Element, Id},
        gles::GlesRenderer,
    },
    desktop::Window,
    utils::{Logical, Point, Scale},
    wayland::seat::WaylandFocus,
};

/// The screen opening and what it opens over.
pub struct Reveal<'a> {
    /// The tab shown before, its window.
    pub under: Option<&'a Window>,
    /// How far it has opened, 0 to 1.
    pub k: f32,
    /// Where on the top of the content it opens from (x, logical).
    pub x: f32,
}

/// The content of `w`, shown as `p`, opening as `r` says over the tab
/// before it, onto `back` (bottom to top).
#[allow(clippy::too_many_arguments)] // a drawing step: the renderer, its painter, the two windows, how and where, the scale and the list it adds to
pub fn elements(renderer: &mut GlesRenderer, painter: &mut Painter, w: &Window, r: &Reveal, p: &WinInfo, look: Look, scale: f64, back: &mut Vec<NovaElement>) {
    let (x, y) = crate::windows::decor::content_origin(p.frame, crate::windows::decor::Decor::of(p.decorated, p.strip.is_some()));
    let k = r.k.clamp(0.0, 1.0);
    let corner = if p.decorated { look.radius } else { 0.0 };
    let geo = w.geometry();
    let radius = tab_reveal::circle(RectF::new(x, y, geo.size.w as f32, geo.size.h as f32), r.x, k).radius * scale as f32;
    // The circle's centre on the output, physical px.
    let centre = (r.x as f64 * scale, y as f64 * scale);
    let mut cut = |win: &Window, side, alpha: f32, back: &mut Vec<NovaElement>| {
        let geo = win.geometry();
        let loc = Point::<f64, Logical>::from((x as f64 - geo.loc.x as f64, y as f64 - geo.loc.y as f64)).to_physical(scale).to_i32_round();
        let root = win.wl_surface().map(|s| Id::from_wayland_resource(s.as_ref()));
        let elems: Vec<WaylandSurfaceRenderElement<GlesRenderer>> = win.render_elements(renderer, loc, Scale::from(scale), alpha);
        for e in elems.into_iter().rev() {
            let at = e.geometry(Scale::from(scale)).loc;
            let own = ((centre.0 - at.x as f64) as f32, (centre.1 - at.y as f64) as f32);
            let round = if root.as_ref() == Some(e.id()) { corner } else { 0.0 };
            // The edge moves as the buffer stays: redrawn each frame.
            back.push(painter.circle(e, own, radius, side, round, scale).restless().into());
        }
    };
    if let Some(under) = r.under {
        cut(under, CircleSide::Outside, tab_reveal::dim(k), back);
    }
    cut(w, CircleSide::Inside, 1.0, back);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_circle_grows_until_it_covers_the_far_corner() {
        // T61: the radius is the shared one (`nova_shell_live::windows::tab_reveal`).
        use nova_shell_live::windows::tab_reveal::covering;
        let content = nova_anim::RectF::new(100.0, 50.0, 800.0, 600.0);
        assert_eq!(covering(100.0, content), 800.0f32.hypot(600.0) + 1.0, "from the left end: the far right corner");
        assert_eq!(covering(500.0, content), 400.0f32.hypot(600.0) + 1.0, "from the middle");
        assert_eq!(covering(700.0, content), 600.0f32.hypot(600.0) + 1.0);
    }

    // T61: NovaOS draws the circle with the code the Mac draws it with
    // (`nova_shell_live::windows::tab_reveal`), and draws it as before:
    // the old numbers are written out here.

    /// `covering` as it was before T61, `content` as (x, y, w, h).
    fn old_covering(cx: f32, (x, _, w, h): (f32, f32, f32, f32)) -> f32 {
        (cx - x).abs().max((x + w - cx).abs()).hypot(h) + 1.0
    }

    #[test]
    fn t61_tab_reveal_the_shared_circle_is_the_one_novaos_drew() {
        use nova_shell_live::windows::tab_reveal;
        let content = (100.0, 50.0, 800.0, 600.0);
        let rect = nova_anim::RectF::new(content.0, content.1, content.2, content.3);
        for cx in [100.0, 333.0, 500.0, 700.0, 900.0] {
            assert_eq!(tab_reveal::covering(cx, rect), old_covering(cx, content), "from {cx}");
            for k in [0.0, 0.3, 0.5, 1.0] {
                let c = tab_reveal::circle(rect, cx, k);
                assert_eq!((c.x, c.y), (cx, content.1), "about the top of the content under the tab");
                assert!((c.radius - old_covering(cx, content) * k).abs() < 1e-3, "from {cx} opened {k}: {}", c.radius);
            }
        }
        for k in [0.0, 0.5, 1.0] {
            assert!((tab_reveal::dim(k) - (1.0 - 0.6 * k)).abs() < 1e-6, "the tab before dims as it did");
        }
        // The growth NovaOS times (the tab bar's `TabDrop::reveal`) is the shared one.
        let theme = nova_theme::Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap();
        let frame = nova_anim::RectF::new(0.0, 0.0, 1000.0, 600.0);
        for i in 0..=30 {
            let s = i as f32 / 50.0;
            let drop = nova_shell_ui::TabDrop { from: 0, to: 2, from_id: nova_core::WindowId(1), at: 10.0, shown: Some(s) };
            let (k, _) = drop.reveal(&theme, frame, 3).expect("shown: it opens");
            assert!((k - tab_reveal::open(s)).abs() < 1e-6, "at {s} s: the tab bar's {k}, the shared {}", tab_reveal::open(s));
        }
    }

    #[test]
    fn t61_tab_reveal_drawn_here_with_the_shared_code() {
        let file = include_str!("tab_reveal.rs");
        let code = &file[..file.find("#[cfg(test)]").expect("the tests")];
        let code: String = code.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
        assert!(code.contains("nova_shell_live::windows::tab_reveal"), "the circle is the shared one");
        assert!(!code.contains("const DIM"), "no dimming of its own");
        assert!(!code.contains("fn covering("), "no radius of its own");
    }
}
