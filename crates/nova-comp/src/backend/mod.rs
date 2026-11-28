// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Output backends. Each one owns a renderer and drives frames; the scene
//! itself comes from [`crate::render`], so all backends draw the same shell.
//! The core reaches the active one through the [`Backend`] trait.

mod api;
pub(crate) mod gpu_reset;
pub mod headless;
pub mod remote;
pub mod udev;
pub mod winit;

pub use api::{Backend, ReadBack};

/// Withdraw an output's wl_output global: disabled at once, so that no
/// client binds it any more, and destroyed a little later, once clients
/// had time to hear it went away (they may still be using it now).
fn withdraw_global(state: &crate::state::NovaState, global: smithay::reexports::wayland_server::backend::GlobalId) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    state.dh.disable_global::<crate::state::NovaState>(global.clone());
    let dh = state.dh.clone();
    let removal = state.loop_handle.insert_source(Timer::from_duration(std::time::Duration::from_secs(10)), move |_, _, _| {
        dh.remove_global::<crate::state::NovaState>(global.clone());
        TimeoutAction::Drop
    });
    if let Err(err) = removal {
        tracing::warn!(error = %err.error, "an output's global stays disabled");
    }
}
