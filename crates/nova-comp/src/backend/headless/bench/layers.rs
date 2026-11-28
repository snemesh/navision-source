// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `BENCH layers`: the same frame drawn by both adapters of
//! [`render::compose`] — every element as built, and what moves over a
//! flat layer of what lies still — must be the same pixels, channel for
//! channel (`docs/FRAME-ARCHITECTURE-RESEARCH.md`, stage 3: frames compared
//! byte for byte while the adapters live side by side).

use super::{parts, Screen};
use crate::{
    render::{self, compose::Compose},
};
use smithay::backend::renderer::gles::GlesRenderer;

/// Frames of a still scene before its flat layer takes all of it: past
/// the calm the cut waits for.
const STILL_FRAMES: usize = 30;
/// What both are drawn over, as [`parts::pixels`] draws.
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

pub(super) fn run(renderer: &mut GlesRenderer, screen: &mut Screen, frame: &render::FrameElements) {
    let scale = screen.scale;
    let size = screen.phys;
    let mut layered = render::compose::Layered::default();
    let mut composed = None;
    for _ in 0..STILL_FRAMES {
        composed = Some(layered.compose(renderer, &frame.elements, frame.scene_start(), size.into(), scale, BLACK));
    }
    let Some(composed) = composed else { return };
    let flat = composed.elements.len() < frame.elements.len();
    match (parts::pixels(renderer, screen, &frame.elements), parts::pixels(renderer, screen, &composed.elements)) {
        (Ok(a), Ok(b)) => {
            let (n, most) = a.iter().zip(&b).filter(|(x, y)| x != y).fold((0, 0), |(n, most), (x, y)| (n + 1, most.max(x.abs_diff(*y))));
            println!("BENCH layers: {} of {} elements in the flat layer; {n} of {} channels differ from the frame as built, by at most {most}", frame.elements.len() + 1 - composed.elements.len(), frame.elements.len(), a.len());
            if !flat {
                println!("BENCH layers: no flat layer was made");
            }
        }
        (Err(err), _) | (_, Err(err)) => tracing::error!(%err, "bench: reading the frames failed"),
    }
}
