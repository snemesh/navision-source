// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A client's commit of a GPU buffer applies once the GPU is done drawing
//! it. Without this the commit applied at once, and the next frame sampled
//! a buffer still being rendered: the kernel's implicit sync made our frame
//! wait on the GPU for the client's work — the frame's time was the
//! client's. Live (2026-10-29, `nova-predict-log.csv`): frames alike in
//! content took 5.0 ms at the median when drawn right after the clients'
//! callbacks (every frame capped) and 2.5 ms when drawn late; the control
//! centre missed 124 vblanks in 5 s.
//!
//! As Mutter and KWin do, and Smithay's anvil and niri: a pre-commit hook
//! asks the dmabuf for a blocker; the commit is held until its fences
//! signal, and the loop wakes on the buffer's fd then (no polling). A
//! buffer already done (most) applies at once. Shared memory, single-pixel
//! and other buffers have nothing to wait for.
//!
//! A client using explicit sync (linux-drm-syncobj, [`super::syncobj`])
//! says when its buffer is drawn with an acquire point instead: the commit
//! waits for that point. NVIDIA's driver needs this — its buffers carry no
//! implicit fences, so the dmabuf's blocker would apply them at once, mid
//! drawing (stale or torn windows until a full redraw).

use crate::state::NovaState;
use smithay::{
    reexports::{
        calloop::Interest,
        wayland_server::{protocol::wl_surface::WlSurface, Resource},
    },
    wayland::{
        compositor::{add_blocker, add_pre_commit_hook, with_states, BufferAssignment, Blocker, CompositorHandler, SurfaceAttributes},
        dmabuf::get_dmabuf,
        drm_syncobj::DrmSyncobjCachedState,
    },
};

/// Every commit of `surface` waits for its new dmabuf, if any, to be drawn.
pub(super) fn wait_for_buffers(surface: &WlSurface) {
    add_pre_commit_hook::<NovaState, _>(surface, |state, _, surface| {
        let (dmabuf, acquire) = with_states(surface, |states| {
            let dmabuf = match states.cached_state.get::<SurfaceAttributes>().pending().buffer.as_ref() {
                Some(BufferAssignment::NewBuffer(buffer)) => get_dmabuf(buffer).ok().cloned(),
                _ => None,
            };
            let acquire = states.cached_state.get::<DrmSyncobjCachedState>().pending().acquire_point.clone();
            (dmabuf, acquire)
        });
        let Some(dmabuf) = dmabuf else { return };
        let Some(client) = surface.client() else { return };
        let wake = move |state: &mut NovaState| {
            let dh = state.dh.clone();
            state.client_compositor_state(&client).blocker_cleared(state, &dh);
        };
        if let Some(acquire) = acquire {
            // Explicit sync: the acquire point, not the dmabuf's fences.
            match acquire.generate_blocker() {
                Ok((blocker, source)) => hold(state, surface, blocker, source, wake),
                // Not held: drawn as before. The protocol's own errors are Smithay's.
                Err(err) => tracing::debug!(%err, "cannot wait for a client's acquire point"),
            }
            return;
        }
        // Already drawn: nothing to wait for.
        let Ok((blocker, source)) = dmabuf.generate_blocker(Interest::READ) else { return };
        hold(state, surface, blocker, source, wake);
    });
}

/// Hold `surface`'s commit on `blocker` until `source` fires, then `wake`.
fn hold<B, S>(state: &mut NovaState, surface: &WlSurface, blocker: B, source: S, wake: impl Fn(&mut NovaState) + 'static)
where
    B: Blocker + Send + 'static,
    S: smithay::reexports::calloop::EventSource<Event = (), Ret = Result<(), std::io::Error>> + 'static,
{
    let inserted = state.loop_handle.insert_source(source, move |_, _, state| {
        wake(state);
        Ok(())
    });
    match inserted {
        Ok(_) => add_blocker(surface, blocker),
        // Not held, then: drawn as before, the frame waiting for it.
        Err(err) => tracing::debug!(error = %err.error, "cannot wait for a client's buffer"),
    }
}
