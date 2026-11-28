// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One output's frame as every backend draws it: the pointer, then the
//! overlay, then the scene (first = topmost), and where each part starts.
//!
//! The order and the bookkeeping live here, once: a capture takes the
//! pointer and the scene but never the overlay, a monitor keeps the scene
//! for its next frame, and the shell keeps the scene's hit areas. In the
//! frame the wallpaper's damage stops at what is opaque over it
//! ([`nova_render::Occluded`]); the kept scene has it as it is, for the glass.

use super::{
    cursor::cursor_elements_at,
    overlay_elements, scene_elements, Chrome, Kept, Marks, NovaElement,
};
use crate::state::NovaState;
use nova_core::OutputId;
use nova_render::{opaque_over, Occluded};
use nova_shell_ui::Scene;
use smithay::{
    backend::renderer::gles::GlesRenderer,
    utils::{Logical, Point, Scale},
};
use std::ops::{Range, RangeFrom};

/// A frame of one output ([`frame_elements`]): its elements, first =
/// topmost, in three parts — the pointer, the overlay, the scene.
pub struct FrameElements {
    /// Everything the frame draws, first = topmost.
    pub elements: Vec<NovaElement>,
    parts: Parts,
    /// The shell scene built for this frame, for hit testing; `None` when
    /// an earlier frame's was drawn again.
    pub fresh: Option<Scene>,
    /// Where the parts of the scene stand among its elements.
    marks: Marks,
}

impl FrameElements {
    /// The pointer's elements: what a capture draws when it asks for it.
    pub fn cursor(&self) -> &[NovaElement] {
        &self.elements[self.parts.cursor()]
    }

    /// Where the scene starts among the elements, under the pointer and
    /// the overlay.
    pub fn scene_start(&self) -> usize {
        self.parts.overlay
    }

    /// The scene's elements: what every capture draws, without the overlay.
    pub fn scene(&self) -> &[NovaElement] {
        &self.elements[self.parts.scene()]
    }

    /// The scene alone, to draw again under a later pointer and overlay.
    pub fn into_kept(mut self) -> Kept {
        self.elements.drain(..self.parts.overlay);
        let elements = self.elements.into_iter().map(|e| if let NovaElement::Wall(w) = e { NovaElement::Texture(w.into_inner()) } else { e }).collect();
        Kept { elements, marks: self.marks }
    }
}

/// Where the parts of a frame start: `cursor` elements of the pointer,
/// then the overlay up to `overlay`, then the scene to the end.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Parts {
    cursor: usize,
    overlay: usize,
}

impl Parts {
    fn cursor(self) -> Range<usize> {
        0..self.cursor
    }

    fn scene(self) -> RangeFrom<usize> {
        self.overlay..
    }
}

/// The frame of `output`: the scene (built, or `last` — the scene of an
/// earlier frame, maybe brought up to date — drawn again), the pointer
/// over it when `pointer`, and
/// the overlay between them ([`overlay_elements`]), built every frame.
/// The parts are built in that order: the scene, the pointer, the overlay.
pub fn frame_elements(
    renderer: &mut GlesRenderer,
    chrome: &mut Chrome,
    state: &NovaState,
    output: OutputId,
    scale: f64,
    pointer: bool,
    last: Option<Kept>,
) -> FrameElements {
    frame_elements_at(renderer, chrome, state, output, scale, pointer.then_some(None), last)
}

/// [`frame_elements`] with the pointer `Some(at)`: where it is (`None`),
/// or drawn at a position of its own (`backend/udev/cursor_move.rs`).
pub fn frame_elements_at(
    renderer: &mut GlesRenderer,
    chrome: &mut Chrome,
    state: &NovaState,
    output: OutputId,
    scale: f64,
    pointer: Option<Option<Point<f64, Logical>>>,
    last: Option<Kept>,
) -> FrameElements {
    let (scene, fresh, marks) = match last {
        Some(kept) => (kept.elements, None, kept.marks),
        None => {
            let frame = scene_elements(renderer, chrome, state, output, scale);
            (frame.elements, Some(frame.scene), frame.marks)
        }
    };
    let mut elements = match pointer {
        Some(at) => cursor_elements_at(renderer, chrome, state, output, scale, at),
        None => Vec::new(),
    };
    let cursor = elements.len();
    elements.extend(overlay_elements(renderer, chrome, state, output, scale, &scene));
    let overlay = elements.len();
    elements.extend(hide_under(scene, &marks, Scale::from(scale)));
    FrameElements { elements, parts: Parts { cursor, overlay }, fresh, marks }
}

/// `scene` (first = topmost, the wallpaper last and its twinkling stars
/// first among it: `marks`) with the wallpaper telling damage only where
/// nothing opaque of the scene lies over it.
fn hide_under(mut scene: Vec<NovaElement>, marks: &Marks, scale: Scale<f64>) -> Vec<NovaElement> {
    let Some((count, stars)) = marks.wallpaper.filter(|(count, _)| *count <= scene.len()) else { return scene };
    let wall = scene.split_off(scene.len() - count);
    let opaque = opaque_over(&scene, scale);
    scene.extend(wall.into_iter().enumerate().map(|(i, e)| match e {
        NovaElement::Texture(t) if i >= stars => NovaElement::Wall(Occluded::new(t, &opaque, scale)),
        e => e,
    }));
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_comes_first_and_the_scene_after_the_overlay() {
        let parts = Parts { cursor: 2, overlay: 5 };
        assert_eq!(parts.cursor(), 0..2);
        assert_eq!(parts.scene(), 5..);
        let none = Parts { cursor: 0, overlay: 0 };
        assert_eq!(none.cursor(), 0..0, "no pointer, no overlay: the scene is the whole frame");
        assert_eq!(none.scene(), 0..);
    }
}
