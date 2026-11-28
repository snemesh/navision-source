// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A frame as the GPU draws it: each thing an instance of one pipeline,
//! where it may touch and what cuts it, in the order of the prims.

use crate::geom::Px;
use bytemuck::{Pod, Zeroable};
use wgpu::BindGroup;

/// A texture drawn into a rect, as `image.wgsl` reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub(crate) struct ImageData {
    pub dst: [f32; 4],
    pub src: [f32; 4],
    pub ink: [f32; 4],
    pub p0: [f32; 4],
    /// A circle that cuts it ([`crate::mask::data`]).
    pub cut: [f32; 4],
}

impl ImageData {
    /// All of a texture at `dst`, in its own colours, at `alpha`.
    pub fn whole(dst: Px, alpha: f32) -> Self {
        Self { dst: dst.f32x4(), src: [0.0, 0.0, 1.0, 1.0], ink: [0.0, 0.0, 0.0, -1.0], p0: [alpha, 0.0, 0.0, 0.0], cut: [0.0; 4] }
    }
}

/// A pane of glass, as `glass.wgsl` reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub(crate) struct GlassData {
    pub dst: [f32; 4],
    pub inner: [f32; 4],
    pub veil: [f32; 4],
    pub veil_box: [f32; 4],
    pub p0: [f32; 4],
}

/// A rect filled with one colour, replacing what was there (`fill.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub(crate) struct FillData {
    pub dst: [f32; 4],
    pub color: [f32; 4],
}

/// Which pipeline draws a thing, and its instance there.
#[derive(Clone)]
pub(crate) enum Draw {
    Plate(u32),
    Shadow(u32),
    Image(u32, BindGroup),
    /// The pane `.0` of the frame's glass (`Renderer::panes`), instance
    /// `.1`, sampling its blur through `.2`.
    Glass(usize, u32, BindGroup),
    /// A twinkling star of the wallpaper's dust.
    Star(u32),
}

#[derive(Clone)]
pub(crate) struct Item {
    pub draw: Draw,
    /// Every pixel it may touch.
    pub bounds: Px,
    pub clip: Option<Px>,
}

impl Item {
    /// Where it may draw inside `damage`, as a scissor; `None`: nowhere.
    pub fn scissor(&self, damage: Px) -> Option<Px> {
        let r = self.bounds.intersect(damage)?;
        match self.clip {
            Some(c) => r.intersect(c),
            None => Some(r),
        }
    }
}
