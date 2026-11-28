// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpaper under a scene ([`super::keep`] brings it up to date when
//! nothing else of the scene changed).

use super::{Chrome, NovaElement};
use crate::state::NovaState;
use nova_core::OutputId;
use nova_theme::Mode;
use smithay::backend::renderer::gles::GlesRenderer;

/// The wallpaper of an output: its elements, first = topmost, the first
/// `stars` of them its twinkling stars.
pub(super) struct Wall {
    pub elements: Vec<NovaElement>,
    pub stars: usize,
}

impl Wall {
    /// What glass sees of it: the wallpaper without its twinkling stars,
    /// so their ticks never make glass again.
    pub fn under_glass(&self) -> &[NovaElement] {
        &self.elements[self.stars..]
    }
}

/// Whose wallpaper a frame shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WallOf {
    /// The desktop's: the one the user chose.
    Desktop,
    /// The lock and login screens': the theme's own for them, whatever the
    /// desktop's ([`nova_theme::Theme::lock_screen_wallpaper`]).
    Lock,
}

/// The wallpaper of `output` and its twinkling stars; `None` where another
/// program's wallpaper replaces the desktop's. The waves drift only while
/// nothing else moves on screen ([`crate::chrome::ambient`]), and a drift step is
/// baked a strip per frame, so its re-bake never costs a frame.
pub(super) fn wallpaper_elements(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64, of: WallOf) -> Option<Wall> {
    if of == WallOf::Desktop && state.wallpaper_covered_on(output) {
        return None;
    }
    let screen = state.wm.screen(output);
    let size = (screen.w, screen.h);
    let mode = state.shell.mode();
    let theme = state.shell.theme();
    let palette = theme.palette(mode);
    let dark = mode == Mode::Dark;
    let (look, alpha) = match of {
        // The palette's colors: the chosen wallpaper's, as the look styled them.
        WallOf::Desktop => (nova_render::WallpaperLook::new(theme.chosen_wallpaper().style, palette.wallpaper_base, &palette.wallpaper, dark), state.shell.dissolve().alpha()),
        // A change of the desktop's wallpaper never dissolves here.
        WallOf::Lock => (nova_render::WallpaperLook::of(theme.lock_screen_wallpaper(), palette.wallpaper_base, mode), 1.0),
    };
    let ambient = &state.shell.ambient();
    // The painter lists the chosen wallpaper over the one it dissolves from.
    let mut elements: Vec<NovaElement> = Vec::new();
    if state.settings.dust() {
        elements.extend(chrome.painter.stars(size, dark, ambient.time(), scale).into_iter().rev().map(Into::into));
    }
    let stars = elements.len();
    elements.extend(chrome.painter.wallpaper(renderer, size, &look, ambient.phase(), state.settings.dust(), scale, alpha).into_iter().map(Into::into));
    Some(Wall { elements, stars })
}
