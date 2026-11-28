// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The monitors' renderer made anew after a GPU reset (#998,
//! [`crate::backend::gpu_reset`]). After every pass of frames the context
//! is asked whether it was lost; a lost one is replaced at once, as sway
//! does: a new context and renderer on the same display, a new canvas
//! (shaders, glass, text) for every monitor, their kept scenes dropped and
//! their buffers' ages forgotten, so the next frame of each is drawn whole.
//! Client buffers are imported again by themselves: Smithay keeps a
//! surface's textures by the renderer's context id, which is new. The
//! buffers the monitors scan out are the kernel's (GBM) and stay.

use super::{Head, Udev};
use crate::backend::gpu_reset::{self, Now, Port, Probe};
use anyhow::anyhow;
use smithay::backend::renderer::gles::GlesRenderer;
use std::time::Instant;

/// Before a pass of frames: whether they may be drawn.
pub(super) fn ready<S: Port>(d: &mut Udev, state: &mut S) -> bool {
    let Udev { reset, renderer, heads, .. } = d;
    gpu_reset::ready(reset, state, Instant::now(), &mut |state| remake(renderer, heads, state))
}

/// After a pass of frames: the context asked, and a lost one replaced.
pub(super) fn after_pass<S: Port>(d: &mut Udev, state: &mut S) {
    let Udev { reset, renderer, heads, .. } = d;
    let now = Instant::now();
    if reset.after_pass(renderer, now) == Now::Remake {
        gpu_reset::recover(reset, state, now, &mut |state| remake(renderer, heads, state));
    }
}

/// A new renderer on the old one's display, and every monitor's canvas on
/// it; nothing changes unless all of it was made.
fn remake<S: Port>(renderer: &mut GlesRenderer, heads: &mut [Head], state: &mut S) -> anyhow::Result<Box<dyn Probe>> {
    // A frame parked for its GPU work holds the old context's elements:
    // its fence ends with the reset, and the try after it goes on.
    if heads.iter().any(|h| h.parked.is_some()) {
        return Err(anyhow!("a frame still waits for the old context's work"));
    }
    let display = renderer.egl_context().display().clone();
    let (mut new, probe) = gpu_reset::renderer(&display)?;
    let mut chromes = Vec::with_capacity(heads.len());
    for _ in heads.iter() {
        chromes.push(state.chrome(&mut new)?);
    }
    for (head, chrome) in heads.iter_mut().zip(chromes) {
        head.chrome = chrome;
        head.last = None;
        head.frame.dirty = true;
        head.surface.with_compositor(|c| c.reset_buffer_ages());
    }
    // The old renderer goes after the canvases that held its textures.
    *renderer = new;
    Ok(probe)
}
