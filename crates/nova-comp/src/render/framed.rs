// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window as NovaOS shows it, alone: its frame, what its app shows and
//! the shadow it casts, on transparency. A screenshot of a window
//! (⇧⊞4, then Space) is this, as on a Mac. Its frame's glass is the one on
//! the screen, what was under the window blurred into it; a window not on
//! the screen gets the frame as «Меньше прозрачности» draws it.

use super::{content_elements, draws_no_shadow, Chrome, NovaElement};
use crate::state::NovaState;
use nova_core::{Rect, WindowId};
use nova_shell_ui::{Prim, ShellInput, WinInfo};
use smithay::{
    backend::renderer::gles::GlesRenderer,
    utils::{Physical, Size},
};

/// A window placed for a picture of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Framed {
    /// The window, focused, its frame moved in from the picture's top
    /// left by the room its shadow takes.
    pub info: WinInfo,
    /// The picture's size, logical px.
    pub size: (f32, f32),
    /// Where the picture's top left would be on the desktop: the frame's
    /// place less the shadow's room (the pointer is drawn from it).
    pub origin: (f64, f64),
}

impl Framed {
    /// The picture's size at `scale`.
    pub fn physical(&self, scale: f64) -> Size<i32, Physical> {
        ((self.size.0 as f64 * scale).round() as i32, (self.size.1 as f64 * scale).round() as i32).into()
    }

    /// The desktop point (`x`, `y`) lies on the picture.
    pub fn shows(&self, x: f64, y: f64) -> bool {
        let (dx, dy) = (x - self.origin.0, y - self.origin.1);
        dx >= 0.0 && dy >= 0.0 && dx < self.size.0 as f64 && dy < self.size.1 as f64
    }
}

/// App window `id` as it is shown now, placed for a picture of it with its
/// frame; `shadow`: and with the shadow it casts. `None` when it is not
/// shown (on another desktop) or is not an app's window.
pub fn framed(state: &NovaState, id: WindowId, shadow: bool) -> Option<Framed> {
    let p = state.wm.shown(state.wm.desktop().placements().into_iter().find(|p| p.id == id)?);
    framed_at(state, id, &p, shadow)
}

/// App window `id` as `p` places it (where it was drawn before it was
/// minimized, say), for a picture of it; see [`framed`].
pub fn framed_at(state: &NovaState, id: WindowId, p: &nova_core::Placement, shadow: bool) -> Option<Framed> {
    let w = state.wm.window(id)?;
    // As the screen shows it: a client that draws its own shadow keeps it
    // (outside the picture), a fullscreen window has none.
    let dialog = p.parent.is_some();
    let shadow = shadow && !p.fullscreen && (p.framed || dialog || draws_no_shadow(w));
    let [left, top, right, bottom] = if shadow { nova_shell_ui::shadow_reach(state.shell.theme(), state.shell.mode()) } else { [0.0; 4] };
    let frame = Rect::new(left, top, p.frame.w, p.frame.h);
    let info = WinInfo {
        id,
        frame,
        title: state.wm.desktop().window(id).map(|w| w.title.clone()).unwrap_or_default(),
        app_id: state.wm.app_id(id).to_owned(),
        focused: true,
        maximized: p.maximized,
        fullscreen: p.fullscreen,
        decorated: p.framed,
        strip: state.wm.strip(id).filter(|_| p.framed),
        clear: p.framed && crate::windows::see_through::shows_through(w),
        shadow,
        input: frame,
        // Drawn as on the screen at rest, without the scrim over it.
        dialog,
        alpha: 1.0,
        shade: 0.0,
        scale: 1.0,
        lit: 1.0,
        picture: false,
        spark: None,
        tabs: super::windows::tab_infos(state, id),
        tab_drop: None,
    };
    let origin = ((p.frame.x - left) as f64, (p.frame.y - top) as f64);
    Some(Framed { info, size: (left + p.frame.w + right, top + p.frame.h + bottom), origin })
}

/// The elements of `f` at `scale` (first = topmost), for a picture of
/// [`Framed::physical`] size with nothing under them.
pub fn framed_elements(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, f: &Framed, scale: f64) -> Vec<NovaElement> {
    let zone = Rect::new(0.0, 0.0, f.size.0, f.size.1);
    let mut input = ShellInput::bare(f.size, zone, state.shell.theme(), state.shell.mode(), state.settings.solid());
    input.windows = std::slice::from_ref(&f.info);
    input.blur = super::glass_blur(state);
    let mut prims = nova_shell_ui::windows_alone(&input, &mut chrome.canvas.text);
    // Glass the screen has none of to show: the frame is drawn solid.
    if prims.iter().any(|p| matches!(p, Prim::Backdrop { id, rect, .. } if !chrome.glass.fits(id, *rect, scale))) {
        input.blur = false;
        prims = nova_shell_ui::windows_alone(&input, &mut chrome.canvas.text);
    }
    // Ids of their own: the frame on the screen keeps its baked shapes.
    for prim in &mut prims {
        if let Prim::Shadow { id, .. } | Prim::Plate { id, .. } = prim {
            id.insert_str(0, "shot-");
        }
    }
    let look = super::content::Look::of(&state.shell);
    let window = state.wm.window(f.info.id);
    let mut back: Vec<NovaElement> = Vec::new();
    let Chrome { canvas, glass, .. } = chrome;
    canvas.draw(renderer, &prims, scale, &mut back, &mut |renderer, painter, prim, back| match prim {
        Prim::Content { window: id } if *id == f.info.id => {
            if let Some(w) = window {
                content_elements(renderer, painter, w, &f.info, None, look, scale, back);
            }
        }
        Prim::Backdrop { id, rect, style } => back.extend(glass.again(renderer, id, *rect, style, scale)),
        _ => {}
    });
    back.reverse();
    back
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_is_on_a_window_picture_only_over_it() {
        // A 100×80 frame at (300, 200) on the desktop, 20 of shadow each side.
        let info = WinInfo { id: WindowId(1), frame: Rect::new(20.0, 20.0, 100.0, 80.0), title: String::new(), app_id: String::new(), focused: true, maximized: false, fullscreen: false, decorated: true, strip: None, clear: false, shadow: true, input: Rect::new(20.0, 20.0, 100.0, 80.0), dialog: false, alpha: 1.0, shade: 0.0, scale: 1.0, lit: 1.0, picture: false, spark: None, tabs: Vec::new(), tab_drop: None };
        let f = Framed { info, size: (140.0, 120.0), origin: (280.0, 180.0) };
        assert!(f.shows(350.0, 240.0), "over the window");
        assert!(f.shows(285.0, 185.0), "in its shadow, still on the picture");
        assert!(!f.shows(279.0, 240.0) && !f.shows(350.0, 300.0), "beside it");
    }
}
