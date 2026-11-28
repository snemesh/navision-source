// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The voice orb as buffers of the renderer: `nova-raster` rasterizes it on
//! its worker thread and hands each frame on as a [`MemoryRenderBuffer`].
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::Transform,
};

/// The orb's frames as buffers, made on the worker's thread.
pub struct Buffers;

impl nova_raster::orb::Pixels for Buffers {
    type Out = MemoryRenderBuffer;
    fn convert(pixmap: resvg::tiny_skia::Pixmap) -> MemoryRenderBuffer {
        let px = pixmap.width() as i32;
        MemoryRenderBuffer::from_slice(pixmap.data(), Fourcc::Abgr8888, (px, px), 1, Transform::Normal, None)
    }
}

/// Rasterizes the orb off the compositor's thread, the latest frame only.
pub type OrbRasterizer = nova_raster::orb::OrbRasterizer<Buffers>;
