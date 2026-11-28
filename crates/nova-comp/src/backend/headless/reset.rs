// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The virtual monitors' renderer made anew after a GPU reset (#998,
//! [`crate::backend::gpu_reset`]), as a monitor's is (`backend/udev/reset.rs`):
//! a new context and renderer on the same display, and for every virtual
//! monitor a new canvas, a new buffer to draw in and a new damage tracker,
//! so its next frame is drawn whole. Software rendering is never reset; a
//! check stages one (`NOVA_TEST_GPU_RESET=PATH`, [`gpu_reset::Staged`]) to see
//! the desktop drawn again by the new renderer (`scripts/check-gpu-reset`).

use super::{draw, Screens};
use crate::backend::gpu_reset::{self, Now, Port, Probe, Watch};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{damage::OutputDamageTracker, gles::GlesRenderer, Offscreen},
    },
    utils::{Buffer, Size},
};
use std::time::Instant;

/// Before a pass of frames: whether they may be drawn.
pub(super) fn ready<S: Port>(watch: &mut Watch, renderer: &mut GlesRenderer, screens: &mut Screens, state: &mut S) -> bool {
    gpu_reset::ready(watch, state, Instant::now(), &mut |state| remake(renderer, screens, state))
}

/// After a pass of frames: the context asked, and a lost one replaced.
pub(super) fn after_pass<S: Port>(watch: &mut Watch, renderer: &mut GlesRenderer, screens: &mut Screens, state: &mut S) {
    let now = Instant::now();
    if watch.after_pass(renderer, now) == Now::Remake {
        gpu_reset::recover(watch, state, now, &mut |state| remake(renderer, screens, state));
    }
}

/// A new renderer on the old one's display, and every virtual monitor's
/// canvas and buffer on it; nothing changes unless all of it was made.
fn remake<S: Port>(renderer: &mut GlesRenderer, screens: &mut Screens, state: &mut S) -> anyhow::Result<Box<dyn Probe>> {
    let display = renderer.egl_context().display().clone();
    let (mut new, probe) = gpu_reset::renderer(&display)?;
    let mut made = Vec::with_capacity(screens.list.len());
    for screen in &screens.list {
        let size: Size<i32, Buffer> = screen.phys.into();
        let buffer = new.create_buffer(Fourcc::Abgr8888, size)?;
        made.push((state.chrome(&mut new)?, buffer));
    }
    for (screen, (chrome, buffer)) in screens.list.iter_mut().zip(made) {
        (screen.chrome, screen.buffer) = (chrome, buffer);
        screen.damage = OutputDamageTracker::from_output(&screen.output);
        (screen.age, screen.last) = (0, None);
        screen.frame.dirty = true;
    }
    draw::forget_gpu_timer();
    // The old renderer goes after the canvases that held its textures.
    *renderer = new;
    Ok(probe)
}
