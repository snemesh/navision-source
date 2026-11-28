// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the renderer keeps on the GPU between frames: its pipelines, the
//! instance buffers each frame fills and the canvas it draws on.

mod batch;
mod canvas;
mod pipelines;

pub(crate) use batch::Batch;
pub(crate) use canvas::{Blit, Canvas};
pub use canvas::Uncover;
pub(crate) use pipelines::{layout_of, linear, module, sampler_entry, Kind, Pipelines};
